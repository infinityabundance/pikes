#![cfg(feature = "lab-hooks")]
//! Executable P0 session-supervisor contract court (simplified D60 policy).
//!
//! Explicitly a **labeled contract test**: the fallback command is the POSIX
//! sh lab fixture `lab/session-supervisor-fixture.sh`, not real Hyprland.
//! Real Hyprland execution is NOT RUN in this bounded lab (no DRM/input/seat/
//! logind in the unprivileged container; see docs/evidence.md and D60).
//!
//! Scenarios:
//! 1. healthy authority -> monitor, no fallback, clean shutdown.
//! 2. freshly-authenticated startup fallback (no Pikes session begun) with
//!    production environment preservation/cleanup; refused without the
//!    explicit startup proof (env spoofing ignored).
//! 3. authority locks and dies between supervisor polls -> reauthentication
//!    required, no restart, no fallback (cached unlocked state not trusted).
//! 4. missed probe preserves the session (health temporarily_unresponsive ->
//!    degraded), never kills/restarts/falls back; clean quit still works.
//! 5. authority exits leaving a stubborn child in its process group ->
//!    retirement unproven blocks startup fallback (fail closed) and terminal
//!    authorized cleanup bounded-retires the group.
//! 6. fallback start failure and health timeout fail closed bounded (no
//!    rollback, no loop).
//! 7. explicitly authorized termination of a genuinely hung authority fails
//!    closed with `authorized_termination` and no replacement.
//! 8. spawn-failed startup taxonomy (no authority process created) permits a
//!    configured fallback only with trusted fresh-auth proof; refusal cases.
//! 9. repeated/concurrent production launches create unique private per-launch
//!    namespaces while preserving the user's XDG_RUNTIME_DIR and services.
//!
//! `#[ignore]` in the default suite; run with
//! `./lab/run session-fallback-court` (offline, bounded, pinned image).

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::{FixtureClient, LockFixtureClient};
use pikes::ctl;
use pikes::supervisor::{parse_receipt, EXIT_AUTH_REQUIRED, EXIT_OK};
use rustix::process::{kill_process, kill_process_group, Pid, Signal};

const T: Duration = Duration::from_secs(10);
const RUN_TIMEOUT: Duration = Duration::from_secs(15);
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

fn pikes_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_pikes"))
}

fn fixture_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lab/session-supervisor-fixture.sh")
}

fn add_flag(args: &mut Vec<String>, flag: &str, value: &str) {
    args.push(flag.to_string());
    args.push(value.to_string());
}

fn base_supervisor_args() -> Vec<String> {
    let mut args = Vec::new();
    add_flag(&mut args, "--probe-interval-ms", "25");
    add_flag(&mut args, "--probe-timeout-ms", "150");
    add_flag(&mut args, "--fallback-start-timeout-ms", "800");
    args
}

fn isolated_supervisor_args() -> Vec<String> {
    let mut args = base_supervisor_args();
    args.push("--isolated-test-env".to_string());
    args
}

fn authority_pikes(args: &mut Vec<String>, extra: &[&str]) {
    add_flag(args, "--authority", &pikes_bin().to_string_lossy());
    add_flag(args, "--authority-arg", "session");
    add_flag(args, "--authority-arg", "--runtime-dir");
    add_flag(args, "--authority-arg", "{runtime-dir}");
    for value in extra {
        add_flag(args, "--authority-arg", value);
    }
}

fn pre_admission_authority_fixture(args: &mut Vec<String>, extra: &[&str]) {
    add_flag(args, "--authority", "/bin/sh");
    add_flag(args, "--authority-arg", &fixture_script().to_string_lossy());
    add_flag(args, "--authority-arg", "authority-pre-admission-exit");
    add_flag(args, "--authority-arg", "--runtime-dir");
    add_flag(args, "--authority-arg", "{runtime-dir}");
    for value in extra {
        add_flag(args, "--authority-arg", value);
    }
}

fn fallback_fixture(args: &mut Vec<String>, mode: &str, proof_dir: &Path, extra: &[&str]) {
    add_flag(args, "--fallback", "/bin/sh");
    add_flag(args, "--fallback-arg", &fixture_script().to_string_lossy());
    add_flag(args, "--fallback-arg", mode);
    add_flag(args, "--fallback-arg", "--runtime-dir");
    add_flag(args, "--fallback-arg", "{runtime-dir}");
    add_flag(args, "--fallback-arg", "--proof-dir");
    add_flag(args, "--fallback-arg", &proof_dir.to_string_lossy());
    for value in extra {
        add_flag(args, "--fallback-arg", value);
    }
}

fn proof_files(proof_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(proof_dir) {
        for entry in entries.flatten() {
            out.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

fn proof_map(path: &Path) -> (BTreeMap<String, String>, String) {
    let proof = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut map = BTreeMap::new();
    for line in proof.lines() {
        if let Some(rest) = line.strip_prefix("env:") {
            if let Some((k, v)) = rest.split_once('=') {
                map.insert(k.to_string(), v.to_string());
            }
            continue;
        }
        for key in ["mode", "pid", "ppid", "pgrp", "runtime_dir", "home", "cwd"] {
            if let Some(value) = line.strip_prefix(&format!("{key}=")) {
                map.insert(key.to_string(), value.to_string());
            }
        }
    }
    (map, proof)
}

fn launch_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.is_dir()
                        && path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("l-"))
                })
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

fn only_launch_dir(root: &Path) -> PathBuf {
    let dirs = launch_dirs(root);
    assert_eq!(
        dirs.len(),
        1,
        "expected exactly one per-launch dir under {}: {dirs:?}",
        root.display()
    );
    dirs.into_iter().next().expect("launch dir")
}

fn wait_child_exit(child: &mut Child, timeout: Duration) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("child did not exit within {timeout:?}");
            }
            Err(e) => panic!("try_wait child: {e}"),
        }
    }
}

fn read_pid_file(root: &Path, label: &str) -> u32 {
    let path = only_launch_dir(root).join(format!("{label}.pid"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    text.lines()
        .find_map(|line| line.trim().strip_prefix("pid="))
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or_else(|| panic!("no pid in {}", path.display()))
}

fn group_members(pgid: u32) -> u32 {
    let Ok(entries) = fs::read_dir("/proc") else {
        return 0;
    };
    let mut count = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{name}/stat")) else {
            continue;
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            continue;
        };
        let mut fields = rest.split_whitespace();
        let state = fields.next();
        let _ppid = fields.next();
        let pgrp = fields.next().and_then(|v| v.parse::<u32>().ok());
        if matches!(state, Some("Z") | Some("X")) {
            continue;
        }
        if pgrp == Some(pgid) {
            count += 1;
        }
    }
    count
}

fn cleanup_root_processes(root: &Path) {
    let mut pid_dirs = vec![root.to_path_buf()];
    pid_dirs.extend(launch_dirs(root));
    for dir in pid_dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("pid") {
                continue;
            }
            let Ok(text) = fs::read_to_string(&path) else {
                continue;
            };
            for line in text.lines() {
                if let Some(value) = line.trim().strip_prefix("pid=") {
                    if let Ok(raw) = value.trim().parse::<i32>() {
                        if raw > 1 {
                            if let Some(pid) = Pid::from_raw(raw) {
                                let _ = kill_process_group(pid, Signal::KILL);
                                let _ = kill_process(pid, Signal::KILL);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn write_artifact(name: &str, summary: &str) {
    for line in summary.lines() {
        println!("session-fallback-court: {line}");
    }
    if let Some(dir) = std::env::var_os("PIKES_ARTIFACT_DIR") {
        let dir = PathBuf::from(dir);
        fs::create_dir_all(&dir).expect("create artifact dir");
        let path = dir.join(format!("session-fallback-court-{name}.txt"));
        fs::write(&path, summary).expect("write session fallback artifact");
        println!("session-fallback-court artifact: {}", path.display());
    }
}

struct SupervisorRun {
    root: PathBuf,
    proof_dir: PathBuf,
    child: Option<Child>,
}

impl SupervisorRun {
    fn new(name: &str) -> Self {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let root = base.join(format!(
            "pikes-sf-court-{}-{}-{}",
            std::process::id(),
            name,
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&root)
            .expect("create supervisor court root");
        let proof_dir = root.join("proof");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&proof_dir)
            .expect("create proof dir");
        Self {
            root,
            proof_dir,
            child: None,
        }
    }

    fn spawn(&mut self, args: &[String]) {
        self.spawn_env(args, &[], &[]);
    }

    fn spawn_env(&mut self, args: &[String], envs: &[(&str, &str)], removes: &[&str]) {
        let mut cmd = Command::new(pikes_bin());
        cmd.arg("session-supervisor")
            .arg("--runtime-root")
            .arg(&self.root)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for key in removes {
            cmd.env_remove(key);
        }
        for (key, value) in envs {
            cmd.env(key, value);
        }
        let child = cmd.spawn().expect("spawn pikes session-supervisor");
        self.child = Some(child);
    }

    fn receipt_raw(&self) -> String {
        for dir in launch_dirs(&self.root) {
            if let Ok(raw) = fs::read_to_string(dir.join("supervisor-receipt.txt")) {
                return raw;
            }
        }
        String::new()
    }

    fn receipt_map(&self) -> BTreeMap<String, String> {
        parse_receipt(&self.receipt_raw())
    }

    fn wait_receipt<F: FnMut(&BTreeMap<String, String>) -> bool>(
        &self,
        mut pred: F,
        timeout: Duration,
        what: &str,
    ) -> BTreeMap<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let map = self.receipt_map();
            if !map.is_empty() && pred(&map) {
                return map;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timeout waiting for {what}; receipt:\n{}",
                    self.receipt_raw()
                );
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_exit(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        let child = self.child.as_mut().expect("supervisor child");
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
                Ok(None) => {
                    let _ = child.kill();
                    let status = child.wait().expect("reap timed-out supervisor");
                    panic!(
                        "supervisor did not exit within {timeout:?} ({status:?}); receipt:\n{}",
                        self.receipt_raw()
                    );
                }
                Err(e) => panic!("try_wait supervisor: {e}"),
            }
        }
    }

    fn final_receipt(&mut self, timeout: Duration, expected_code: u8) -> BTreeMap<String, String> {
        let status = self.wait_exit(timeout);
        assert_eq!(
            status.code(),
            Some(i32::from(expected_code)),
            "unexpected supervisor exit {status:?}; receipt:\n{}",
            self.receipt_raw()
        );
        let map = self.receipt_map();
        assert!(!map.is_empty(), "supervisor receipt missing");
        map
    }

    fn quit_runtime(&self, dir: &Path) {
        let response = ctl::ctl_request(dir, "quit").expect("ctl quit");
        assert!(response.starts_with("ok"), "ctl quit failed: {response}");
    }

    fn dir(&self, label: &str) -> PathBuf {
        only_launch_dir(&self.root).join(label)
    }
}

impl Drop for SupervisorRun {
    fn drop(&mut self) {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) => {}
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
        }
        cleanup_root_processes(&self.root);
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn runtime_entries(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            out.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

fn assert_reauth_fail_closed(
    run: &SupervisorRun,
    receipt: &BTreeMap<String, String>,
    expect_between_polls: bool,
) {
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        receipt.get("last_auth_reason").map(String::as_str),
        Some("reauthentication_required")
    );
    assert_eq!(
        receipt.get("reauthentication_required").map(String::as_str),
        Some("1")
    );
    assert_eq!(receipt.get("session_begun").map(String::as_str), Some("1"));
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("0")
    );
    if expect_between_polls {
        // The test observed unlocked before acquiring the lock between polls;
        // the receipt must still show that last observed diagnostic label
        // while the decision fails closed on the session-start latch.
        let lock_state = receipt
            .get("last_lock_state")
            .map(String::as_str)
            .unwrap_or("-");
        assert_eq!(
            lock_state, "unlocked",
            "last observed lock label should remain unlocked (cached unlocked state is never trusted)"
        );
    }
    assert!(!run.dir("authority-2").exists(), "no automatic restart");
    assert!(!run.dir("fallback-1").exists(), "no automatic fallback");
    assert!(
        proof_files(&run.proof_dir).is_empty(),
        "fallback fixture must not run"
    );
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_healthy_authority_no_fallback() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("healthy");
    let args = isolated_supervisor_args();
    run.spawn(&args);
    let running = run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("health").map(String::as_str) == Some("healthy")
                && m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
                && m.get("last_lock_state").map(String::as_str) == Some("unlocked")
        },
        T,
        "healthy authority running unlocked",
    );
    assert_eq!(running.get("fallback_used").map(String::as_str), Some("0"));
    assert!(run.dir("authority-1").is_dir());
    assert!(!run.dir("fallback-1").exists());
    assert!(proof_files(&run.proof_dir).is_empty());
    self_assert_bounded_transitions(&running);
    thread::sleep(Duration::from_millis(200));
    assert!(!run.dir("fallback-1").exists());
    let status = ctl::status(&run.dir("authority-1")).expect("authority-1 status");
    assert_eq!(
        status.get("lock_phase").map(String::as_str),
        Some("unlocked")
    );
    run.quit_runtime(&run.dir("authority-1"));
    let final_receipt = run.final_receipt(T, EXIT_OK);
    assert_eq!(
        final_receipt.get("outcome").map(String::as_str),
        Some("authority_exited_clean")
    );
    assert_eq!(
        final_receipt.get("fallback_attempts").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        final_receipt.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    assert!(!run.dir("authority-2").exists());
    let raw = run.receipt_raw();
    let mut summary = String::new();
    summary.push_str("scenario=healthy-authority-no-fallback\n");
    summary.push_str("court_kind=contract-test fixture_job=monitor+clean-shutdown\n");
    summary.push_str("backend=software-headless authority=real-pikes-session\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("healthy-authority", &summary);
}

fn self_assert_bounded_transitions(receipt: &BTreeMap<String, String>) {
    let transitions: usize = receipt
        .get("transitions")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let entries: usize = receipt
        .get("receipt_entries")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    assert!(
        transitions <= 64 && entries <= 64,
        "bounded receipt/transition violated: transitions={transitions} entries={entries}"
    );
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_startup_fresh_auth_fallback_env_preserved() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=startup-fresh-auth-fallback-env-preserved\n");
    summary.push_str("court_kind=contract-test fixture_job=posix-sh-fallback\n");
    summary.push_str("real_hyprland=NOT_RUN\n");

    // Allowed: explicit freshly-authenticated startup proof, no session begun.
    let mut run = SupervisorRun::new("startup-fresh");
    let home = run.root.join("user-home");
    let config = home.join(".config");
    let data = home.join(".local/share");
    let cache = home.join(".cache");
    let state = home.join(".local/state");
    for dir in [&config, &data, &cache, &state] {
        fs::create_dir_all(dir).expect("user xdg dir");
    }
    fs::write(home.join("theme-marker"), "theme").expect("theme marker");
    let stale_runtime = run.root.join("stale-runtime");
    fs::create_dir_all(&stale_runtime).expect("stale runtime");
    fs::write(stale_runtime.join("wayland-99"), "").expect("stale compositor socket");
    let home_s = home.to_string_lossy().into_owned();
    let config_s = config.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let cache_s = cache.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    let stale_runtime_s = stale_runtime.to_string_lossy().into_owned();
    let mut args = base_supervisor_args();
    args.push("--freshly-authenticated-startup".to_string());
    let proof_s = run.proof_dir.to_string_lossy().into_owned();
    pre_admission_authority_fixture(&mut args, &["--proof-dir", &proof_s]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "250"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn_env(
        &args,
        &[
            ("HOME", &home_s),
            ("XDG_CONFIG_HOME", &config_s),
            ("XDG_DATA_HOME", &data_s),
            ("XDG_CACHE_HOME", &cache_s),
            ("XDG_STATE_HOME", &state_s),
            ("XDG_RUNTIME_DIR", &stale_runtime_s),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("PIPEWIRE_REMOTE", "pipewire-0"),
            ("WAYLAND_DISPLAY", "wayland-99"),
            ("WAYLAND_SOCKET", "99"),
            ("DISPLAY", ":99"),
            ("XAUTHORITY", "/stale/xauthority"),
            ("XDG_CURRENT_DESKTOP", "Hyprland"),
            ("XDG_SESSION_DESKTOP", "hyprland"),
            ("DESKTOP_STARTUP_ID", "stale-token"),
            ("XDG_ACTIVATION_TOKEN", "stale-activation"),
            ("HYPRLAND_INSTANCE_SIGNATURE", "stale-hyprland"),
            ("PIKES_STALE_TOKEN", "stale-pikes"),
            ("LANG", "en_US.UTF-8"),
        ],
        &[],
    );
    let receipt = run.final_receipt(RUN_TIMEOUT, EXIT_OK);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("fallback_exited_clean")
    );
    assert_eq!(
        receipt
            .get("freshly_authenticated_startup")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(receipt.get("session_begun").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("admission").map(String::as_str),
        Some("pre_admission")
    );
    assert_eq!(
        receipt.get("retirement_check").map(String::as_str),
        Some("proven")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("1"));
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("startup_fallback_proof").map(String::as_str),
        Some("pre_admission_unreleased")
    );
    assert_eq!(
        receipt.get("fallback_healthy").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    self_assert_bounded_transitions(&receipt);
    assert_eq!(
        receipt.get("env_policy").map(String::as_str),
        Some("production")
    );
    let launch_dir = only_launch_dir(&run.root);
    let authority_dir = launch_dir.join("authority-1");
    let fallback_dir = launch_dir.join("fallback-1");
    assert!(fallback_dir.is_dir());
    assert!(authority_dir.is_dir());
    assert_ne!(authority_dir, fallback_dir);
    assert_eq!(
        receipt.get("launch_dir").map(String::as_str),
        Some(launch_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        receipt
            .get("last_authority_runtime_dir")
            .map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        receipt.get("fallback_runtime_dir").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    for dir in [&launch_dir, &authority_dir, &fallback_dir] {
        let mode = fs::metadata(dir).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "{} must be private 0700", dir.display());
    }
    assert!(!run.dir("authority-2").exists());
    assert!(!run.dir("fallback-2").exists());
    let (proof, raw_proof) = proof_map(&run.proof_dir.join("fallback-ran.txt"));
    assert_eq!(
        proof.get("runtime_dir").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(stale_runtime_s.as_str()),
        "user XDG_RUNTIME_DIR must stay preserved for applications/services"
    );
    assert!(
        !proof.contains_key("WAYLAND_DISPLAY"),
        "native fallback compositor role must not inherit WAYLAND_DISPLAY: {raw_proof}"
    );
    assert!(!fallback_dir.join("wayland-0").exists());
    let (authority_proof, authority_raw) = proof_map(&run.proof_dir.join("authority-ran.txt"));
    assert_eq!(
        authority_proof.get("WAYLAND_DISPLAY").map(String::as_str),
        Some(authority_dir.join("wayland-0").to_string_lossy().as_ref()),
        "authority role keeps absolute WAYLAND_DISPLAY into its private namespace"
    );
    assert_eq!(
        authority_proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(stale_runtime_s.as_str()),
        "authority preserves the user's real XDG_RUNTIME_DIR"
    );
    for stale in [
        "WAYLAND_SOCKET",
        "DISPLAY",
        "XAUTHORITY",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "PIKES_STALE_TOKEN",
    ] {
        assert!(
            !authority_proof.contains_key(stale),
            "stale compositor env {stale} leaked into production authority: {authority_raw}"
        );
    }
    assert!(
        !stale_runtime.join("pikes").exists(),
        "no deterministic runtime subdirs in the user runtime dir"
    );
    assert_eq!(proof.get("HOME").map(String::as_str), Some(home_s.as_str()));
    assert_eq!(
        proof.get("XDG_CONFIG_HOME").map(String::as_str),
        Some(config_s.as_str())
    );
    assert_eq!(
        proof.get("XDG_DATA_HOME").map(String::as_str),
        Some(data_s.as_str())
    );
    assert_eq!(
        proof.get("XDG_CACHE_HOME").map(String::as_str),
        Some(cache_s.as_str())
    );
    assert_eq!(
        proof.get("XDG_STATE_HOME").map(String::as_str),
        Some(state_s.as_str())
    );
    assert_eq!(
        proof.get("DBUS_SESSION_BUS_ADDRESS").map(String::as_str),
        Some("unix:path=/run/user/1000/bus")
    );
    assert_eq!(
        proof.get("PIPEWIRE_REMOTE").map(String::as_str),
        Some("pipewire-0")
    );
    assert_eq!(proof.get("cwd").map(String::as_str), Some(home_s.as_str()));
    assert_eq!(proof.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
    for stale in [
        "WAYLAND_DISPLAY",
        "WAYLAND_SOCKET",
        "DISPLAY",
        "XAUTHORITY",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_DESKTOP",
        "DESKTOP_STARTUP_ID",
        "XDG_ACTIVATION_TOKEN",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "PIKES_STALE_TOKEN",
    ] {
        assert!(
            !proof.contains_key(stale),
            "stale compositor env {stale} leaked into production fallback: {raw_proof}"
        );
    }
    for line in raw_proof.lines() {
        if let Some(rest) = line.strip_prefix("env:") {
            let key = rest.split('=').next().unwrap_or("");
            assert!(
                !(key.starts_with("WAYLAND_")
                    || key.starts_with("HYPRLAND_")
                    || key.starts_with("PIKES_")),
                "parent compositor env leaked into fallback role: {line}"
            );
        }
    }
    assert!(
        fallback_dir.join("theme-seen").is_file(),
        "preserved HOME theme/config must be visible to fallback"
    );
    assert!(
        stale_runtime.join("wayland-99").exists()
            && !fallback_dir.join("wayland-99").exists()
            && !authority_dir.join("wayland-99").exists(),
        "stale compositor socket must stay outside the private namespace"
    );
    let entries = runtime_entries(&fallback_dir);
    assert!(entries.contains(&"ready".to_string()));
    assert!(entries.contains(&"fixture-session".to_string()));
    for forbidden in [
        "ctl.sock",
        "wayland-0",
        "wayland-0-lock",
        "headless-0.frame",
        "input.sock",
    ] {
        assert!(
            !entries.contains(&forbidden.to_string()),
            "fresh fallback runtime must not contain {forbidden}"
        );
    }
    for line in raw_proof.lines() {
        if line.starts_with("env:")
            || line.starts_with("fd=")
            || line.starts_with("cwd=")
            || line.starts_with("home=")
            || line.starts_with("runtime_dir=")
        {
            for token in [
                "authority-",
                "ctl.sock",
                "wayland-0-lock",
                "headless-0",
                "input.sock",
            ] {
                assert!(
                    !line.contains(token),
                    "fallback leaked authority state token {token:?}: {line}"
                );
            }
        }
    }
    summary.push_str(&format!(
        "fallback_proof_begin\n{raw_proof}fallback_proof_end\n"
    ));
    let raw = run.receipt_raw();

    // Refused: without explicit fresh-auth startup proof (even with env spoof).
    let mut refused = SupervisorRun::new("startup-refused");
    let mut refused_args = isolated_supervisor_args();
    pre_admission_authority_fixture(&mut refused_args, &[]);
    fallback_fixture(
        &mut refused_args,
        "fallback-healthy",
        &refused.proof_dir,
        &["--lifetime-ms", "150"],
    );
    add_flag(&mut refused_args, "--fallback-ready-file", "ready");
    refused.spawn_env(&refused_args, &[("PIKES_FRESHLY_AUTHENTICATED", "1")], &[]);
    let refused_receipt = refused.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        refused_receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        refused_receipt.get("last_auth_reason").map(String::as_str),
        Some("startup_unproven")
    );
    assert_eq!(
        refused_receipt
            .get("freshly_authenticated_startup")
            .map(String::as_str),
        Some("0")
    );
    assert_eq!(
        refused_receipt.get("fallback_used").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        refused_receipt.get("admission").map(String::as_str),
        Some("pre_admission")
    );
    assert!(!refused.dir("fallback-1").exists());
    assert!(proof_files(&refused.proof_dir).is_empty());
    self_assert_bounded_transitions(&refused_receipt);

    // Refused: unconfirmed pre-admission death is ambiguous, never fallback.
    let mut ambiguous = SupervisorRun::new("startup-ambiguous");
    let mut ambiguous_args = isolated_supervisor_args();
    ambiguous_args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut ambiguous_args, "--authority", "/bin/false");
    fallback_fixture(
        &mut ambiguous_args,
        "fallback-healthy",
        &ambiguous.proof_dir,
        &["--lifetime-ms", "150"],
    );
    ambiguous.spawn(&ambiguous_args);
    let ambiguous_receipt = ambiguous.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        ambiguous_receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        ambiguous_receipt
            .get("last_auth_reason")
            .map(String::as_str),
        Some("admission_ambiguous")
    );
    assert_eq!(
        ambiguous_receipt.get("admission").map(String::as_str),
        Some("ambiguous")
    );
    assert_eq!(
        ambiguous_receipt.get("fallback_used").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        ambiguous_receipt
            .get("retirement_check")
            .map(String::as_str),
        Some("not_required")
    );
    assert!(!ambiguous.dir("fallback-1").exists());
    assert!(proof_files(&ambiguous.proof_dir).is_empty());
    self_assert_bounded_transitions(&ambiguous_receipt);

    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("startup-fresh-fallback", &summary);
}

fn args_with_trusted_lock(run: &SupervisorRun) -> Vec<String> {
    let exe = std::env::current_exe()
        .expect("current exe")
        .to_string_lossy()
        .into_owned();
    let mut args = isolated_supervisor_args();
    // Long probe interval so lock acquisition and authority death both happen
    // between supervisor status polls.
    add_flag(&mut args, "--probe-interval-ms", "5000");
    args.push("--freshly-authenticated-startup".to_string());
    authority_pikes(&mut args, &["--trusted-locker", &exe]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "200"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    args
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_authority_death_after_lock_requires_reauth() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("lock-between-polls");
    let args = args_with_trusted_lock(&run);
    run.spawn(&args);
    run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
                && m.get("last_lock_state").map(String::as_str) == Some("unlocked")
        },
        T,
        "authority running unlocked before unseen lock",
    );
    // Acquire the lock with the trusted locker and wait for the locked event,
    // but kill the authority before the supervisor's next status poll.
    let lock_socket = run.dir("authority-1").join("wayland-0-lock");
    let mut lock = LockFixtureClient::connect(&lock_socket, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let pid = read_pid_file(&run.root, "authority-1");
    kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL).expect("kill authority");
    let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_reauth_fail_closed(&run, &receipt, true);
    assert_eq!(receipt.get("exit_code").map(String::as_str), Some("3"));
    self_assert_bounded_transitions(&receipt);
    let raw = run.receipt_raw();
    assert!(
        raw.contains("kind=authority_terminated"),
        "receipt missing termination transition: {raw}"
    );
    let mut summary = String::new();
    summary.push_str("scenario=authority-death-after-lock-between-polls\n");
    summary.push_str("court_kind=contract-test fixture_job=no-unlocked-restart-or-fallback\n");
    summary.push_str("lock_observed_by_supervisor=no\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("death-after-lock", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_missed_probe_preserves_session() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("missed-probe");
    let mut args = isolated_supervisor_args();
    args.push("--freshly-authenticated-startup".to_string());
    authority_pikes(&mut args, &["--test-session-stall-status-after", "1"]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "200"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("health").map(String::as_str) == Some("healthy")
                && m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
        },
        T,
        "authority healthy before probe stall",
    );
    let degraded = run.wait_receipt(
        |m| m.get("health").map(String::as_str) == Some("degraded"),
        T,
        "health degraded after missed probes",
    );
    assert_eq!(
        degraded.get("phase").map(String::as_str),
        Some("authority_running")
    );
    assert_eq!(degraded.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!run.dir("fallback-1").exists());
    assert!(proof_files(&run.proof_dir).is_empty());
    let pid = read_pid_file(&run.root, "authority-1");
    assert!(
        Path::new(&format!("/proc/{pid}")).exists(),
        "missed probes must not kill the authority process"
    );
    // The authority is still alive and serving its control interface; quit is
    // clean and the supervisor completes cleanly without any replacement.
    run.quit_runtime(&run.dir("authority-1"));
    let receipt = run.final_receipt(T, EXIT_OK);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("authority_exited_clean")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!run.dir("authority-2").exists());
    assert!(!run.dir("fallback-1").exists());
    let raw = run.receipt_raw();
    assert!(raw.contains("kind=health_unresponsive"), "{raw}");
    assert!(raw.contains("kind=health_degraded"), "{raw}");
    assert!(!raw.contains("kind=fallback_start"), "{raw}");
    self_assert_bounded_transitions(&receipt);
    let mut summary = String::new();
    summary.push_str("scenario=missed-probe-preserves-session\n");
    summary.push_str("court_kind=contract-test fixture_job=non-destructive-health-probe\n");
    summary.push_str("authority_killed_by_supervisor=no\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("missed-probe", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_surviving_child_blocks_fallback_and_cleans_up() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("survivor");
    let mut args = isolated_supervisor_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", "/bin/sh");
    add_flag(
        &mut args,
        "--authority-arg",
        &fixture_script().to_string_lossy(),
    );
    add_flag(&mut args, "--authority-arg", "authority-leave-survivor");
    add_flag(&mut args, "--authority-arg", "--proof-dir");
    add_flag(
        &mut args,
        "--authority-arg",
        &run.proof_dir.to_string_lossy(),
    );
    add_flag(&mut args, "--authority-arg", "--child-seconds");
    add_flag(&mut args, "--authority-arg", "5");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "200"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        receipt.get("last_auth_reason").map(String::as_str),
        Some("retirement_unproven")
    );
    assert_eq!(
        receipt.get("retirement_check").map(String::as_str),
        Some("unproven")
    );
    assert!(
        receipt
            .get("retirement_survivors")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(0)
            >= 1
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        receipt.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    assert!(!run.dir("fallback-1").exists());
    assert!(!run.dir("authority-2").exists());
    assert!(!run.proof_dir.join("fallback-ran.txt").exists());
    let survivor_text =
        fs::read_to_string(run.proof_dir.join("survivor-pid.txt")).expect("survivor proof");
    let survivor_pid: u32 = survivor_text
        .trim()
        .strip_prefix("pid=")
        .and_then(|v| v.parse().ok())
        .expect("survivor pid");
    assert!(
        !Path::new(&format!("/proc/{survivor_pid}")).exists(),
        "authorized terminal cleanup must bounded-retire the stubborn child"
    );
    let authority_pgid = read_pid_file(&run.root, "authority-1");
    assert_eq!(
        group_members(authority_pgid),
        0,
        "no surviving processes may remain in the authority process group"
    );
    self_assert_bounded_transitions(&receipt);
    let raw = run.receipt_raw();
    assert!(raw.contains("kind=retirement_unproven"), "{raw}");
    let mut summary = String::new();
    summary.push_str("scenario=surviving-child-blocks-fallback-fail-closed\n");
    summary.push_str("court_kind=contract-test fixture_job=stubborn-grandchild-process-group\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("surviving-child", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_fallback_failure_bounded_auth_no_loop() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=fallback-failure-bounded-auth-no-loop\n");
    summary.push_str("court_kind=contract-test fixture_job=posix-sh-fallback-failure\n");
    for (name, mode, extra, extra_supervisor) in [
        (
            "fallback-start-fail",
            "fallback-fail-exit",
            Vec::<&str>::new(),
            Vec::<(&str, &str)>::new(),
        ),
        (
            "fallback-health-timeout",
            "fallback-fail-timeout",
            vec!["--lifetime-ms", "5000"],
            vec![("--fallback-start-timeout-ms", "500")],
        ),
    ] {
        let mut run = SupervisorRun::new(name);
        let mut args = isolated_supervisor_args();
        args.push("--freshly-authenticated-startup".to_string());
        for (flag, value) in extra_supervisor {
            add_flag(&mut args, flag, value);
        }
        pre_admission_authority_fixture(&mut args, &[]);
        fallback_fixture(&mut args, mode, &run.proof_dir, &extra);
        add_flag(&mut args, "--fallback-ready-file", "ready");
        run.spawn(&args);
        let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
        assert_eq!(
            receipt.get("outcome").map(String::as_str),
            Some("auth_required")
        );
        assert_eq!(
            receipt.get("last_auth_reason").map(String::as_str),
            Some("fallback_failed")
        );
        assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("1"));
        assert_eq!(
            receipt.get("fallback_attempts").map(String::as_str),
            Some("1")
        );
        assert_eq!(
            receipt.get("cleanup_retirement").map(String::as_str),
            Some("proven")
        );
        assert!(run.dir("fallback-1").is_dir());
        assert!(!run.dir("fallback-2").exists());
        assert!(!run.dir("authority-2").exists());
        assert!(!run.dir("rollback-1").exists());
        assert!(run.proof_dir.join("fallback-attempted.txt").is_file());
        self_assert_bounded_transitions(&receipt);
        let raw = run.receipt_raw();
        assert!(raw.contains("kind=fallback_failed"), "{raw}");
        summary.push_str(&format!("case={name} fallback_mode={mode}\n"));
        summary.push_str(&raw);
    }
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    write_artifact("fallback-failure-bounded", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_authorized_hung_termination_fail_closed() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("authorized-hung");
    let mut args = isolated_supervisor_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authorized-terminate-unresponsive-ms", "300");
    authority_pikes(&mut args, &["--test-session-stall-status-after", "1"]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "200"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
        },
        T,
        "authority running before authorized hung termination",
    );
    let pid = read_pid_file(&run.root, "authority-1");
    let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        receipt.get("last_auth_reason").map(String::as_str),
        Some("authorized_termination")
    );
    assert_eq!(
        receipt.get("health").map(String::as_str),
        Some("confirmed_terminated")
    );
    assert_eq!(
        receipt.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!run.dir("fallback-1").exists());
    assert!(!run.dir("authority-2").exists());
    assert!(proof_files(&run.proof_dir).is_empty());
    assert!(!Path::new(&format!("/proc/{pid}")).exists());
    assert_eq!(group_members(pid), 0);
    self_assert_bounded_transitions(&receipt);
    let raw = run.receipt_raw();
    assert!(raw.contains("kind=health_degraded"), "{raw}");
    assert!(raw.contains("kind=authority_terminated"), "{raw}");
    let mut summary = String::new();
    summary.push_str("scenario=authorized-hung-termination-fail-closed\n");
    summary.push_str("court_kind=contract-test fixture_job=explicit-authorized-termination\n");
    summary.push_str("automatic_kill_on_timeout=no\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("authorized-hung", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_client_after_admission_death_before_status_poll() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("client-after-admit");
    let mut args = isolated_supervisor_args();
    add_flag(&mut args, "--probe-interval-ms", "5000");
    args.push("--freshly-authenticated-startup".to_string());
    authority_pikes(&mut args, &[]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "200"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    run.wait_receipt(
        |m| {
            m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
                && m.get("last_lock_state").map(String::as_str) == Some("unknown")
        },
        T,
        "admitted authority before any status poll",
    );
    let wayland_path = run.dir("authority-1").join("wayland-0");
    let client =
        FixtureClient::connect(&wayland_path).expect("real wayland client after admission");
    drop(client);
    let pid = read_pid_file(&run.root, "authority-1");
    kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL).expect("kill authority");
    let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_reauth_fail_closed(&run, &receipt, false);
    assert_eq!(
        receipt.get("admission").map(String::as_str),
        Some("admitted")
    );
    assert_eq!(
        receipt.get("last_lock_state").map(String::as_str),
        Some("unknown"),
        "death must occur before any status poll"
    );
    self_assert_bounded_transitions(&receipt);
    let raw = run.receipt_raw();
    assert!(raw.contains("kind=admission_admitted"), "{raw}");
    let mut summary = String::new();
    summary.push_str("scenario=client-after-admission-death-before-status-poll\n");
    summary.push_str("court_kind=contract-test fixture_job=real-wayland-client-connection\n");
    summary.push_str("status_polled_before_death=no\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("client-after-admission", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_trusted_locker_after_admission_death_before_status_poll() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("locker-after-admit");
    let args = args_with_trusted_lock(&run);
    run.spawn(&args);
    run.wait_receipt(
        |m| {
            m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
                && m.get("last_lock_state").map(String::as_str) == Some("unknown")
        },
        T,
        "admitted authority before any status poll",
    );
    let lock_socket = run.dir("authority-1").join("wayland-0-lock");
    let mut lock = LockFixtureClient::connect(&lock_socket, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    let pid = read_pid_file(&run.root, "authority-1");
    kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL).expect("kill authority");
    let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_reauth_fail_closed(&run, &receipt, false);
    assert_eq!(
        receipt.get("admission").map(String::as_str),
        Some("admitted")
    );
    assert_eq!(
        receipt.get("last_lock_state").map(String::as_str),
        Some("unknown"),
        "locker acquisition must be protected without any status poll"
    );
    self_assert_bounded_transitions(&receipt);
    let raw = run.receipt_raw();
    assert!(raw.contains("kind=admission_admitted"), "{raw}");
    let mut summary = String::new();
    summary.push_str("scenario=trusted-locker-after-admission-death-before-status-poll\n");
    summary.push_str("court_kind=contract-test fixture_job=trusted-locker-acquisition\n");
    summary.push_str("status_polled_before_death=no\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("locker-after-admission", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_spawn_failed_startup_fallback() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=spawn-failed-startup-fallback\n");
    summary.push_str("court_kind=contract-test fixture_job=posix-sh-fallback\n");
    summary.push_str("real_hyprland=NOT_RUN\n");

    let mut run = SupervisorRun::new("spawn-failed-ok");
    let mut args = isolated_supervisor_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", "/nonexistent/pikes-authority");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "200"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    let receipt = run.final_receipt(RUN_TIMEOUT, EXIT_OK);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("fallback_exited_clean")
    );
    assert_eq!(
        receipt.get("admission").map(String::as_str),
        Some("spawn_failed")
    );
    assert_eq!(receipt.get("session_begun").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("retirement_check").map(String::as_str),
        Some("proven")
    );
    assert_eq!(
        receipt.get("startup_fallback_proof").map(String::as_str),
        Some("spawn_failed")
    );
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("1")
    );
    assert!(run.proof_dir.join("fallback-ran.txt").is_file());
    assert!(!run.dir("authority-2").exists());
    self_assert_bounded_transitions(&receipt);
    let raw = run.receipt_raw();
    assert!(raw.contains("kind=authority_terminated"), "{raw}");
    assert!(raw.contains("admission=spawn_failed"), "{raw}");
    summary.push_str(&raw);

    let mut refused = SupervisorRun::new("spawn-failed-unproven");
    let mut args = isolated_supervisor_args();
    add_flag(&mut args, "--authority", "/nonexistent/pikes-authority");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &refused.proof_dir,
        &["--lifetime-ms", "200"],
    );
    refused.spawn(&args);
    let refused_receipt = refused.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        refused_receipt.get("last_auth_reason").map(String::as_str),
        Some("startup_unproven")
    );
    assert_eq!(
        refused_receipt.get("admission").map(String::as_str),
        Some("spawn_failed")
    );
    assert_eq!(
        refused_receipt.get("fallback_used").map(String::as_str),
        Some("0")
    );
    assert!(proof_files(&refused.proof_dir).is_empty());
    self_assert_bounded_transitions(&refused_receipt);

    let mut nofallback = SupervisorRun::new("spawn-failed-nofallback");
    let mut args = isolated_supervisor_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", "/nonexistent/pikes-authority");
    nofallback.spawn(&args);
    let nf_receipt = nofallback.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        nf_receipt.get("last_auth_reason").map(String::as_str),
        Some("fallback_not_configured")
    );
    assert_eq!(
        nf_receipt.get("fallback_used").map(String::as_str),
        Some("0")
    );
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    write_artifact("spawn-failed", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_unique_per_launch_runtime_namespace() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=unique-per-launch-runtime-namespace\n");
    summary.push_str("court_kind=contract-test fixture_job=concurrent-supervisors\n");
    let run = SupervisorRun::new("runtime-namespace");
    let home = run.root.join("user-home");
    let user_runtime = run.root.join("user-runtime");
    fs::create_dir_all(&home).expect("user home");
    fs::create_dir_all(&user_runtime).expect("user runtime dir");
    fs::write(user_runtime.join("pipewire-0"), "").expect("existing user service");
    let home_s = home.to_string_lossy().into_owned();
    let runtime_s = user_runtime.to_string_lossy().into_owned();
    let mut args = base_supervisor_args();
    add_flag(&mut args, "--authority", "/bin/false");
    let spawn = |root: &Path| -> Child {
        Command::new(pikes_bin())
            .arg("session-supervisor")
            .arg("--runtime-root")
            .arg(root)
            .args(&args)
            .env("HOME", &home_s)
            .env("XDG_RUNTIME_DIR", &runtime_s)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn concurrent supervisor")
    };
    let mut first = spawn(&run.root);
    let mut second = spawn(&run.root);
    assert_eq!(
        wait_child_exit(&mut first, T).code(),
        Some(i32::from(EXIT_AUTH_REQUIRED))
    );
    assert_eq!(
        wait_child_exit(&mut second, T).code(),
        Some(i32::from(EXIT_AUTH_REQUIRED))
    );
    let dirs = launch_dirs(&run.root);
    assert_eq!(
        dirs.len(),
        2,
        "concurrent launches need distinct namespaces"
    );
    let mut launch_ids = Vec::new();
    let mut runtime_ids = Vec::new();
    for dir in &dirs {
        assert_eq!(
            fs::metadata(dir).expect("metadata").permissions().mode() & 0o777,
            0o700
        );
        assert!(dir.join("authority-1").is_dir());
        assert!(dir.join("authority-1.log").is_file());
        assert!(dir.join("authority-1.pid").is_file());
        let map = parse_receipt(
            &fs::read_to_string(dir.join("supervisor-receipt.txt")).expect("receipt"),
        );
        assert_eq!(
            map.get("launch_dir").map(String::as_str),
            Some(dir.to_string_lossy().as_ref())
        );
        launch_ids.push(map.get("launch_dir").cloned().unwrap_or_default());
        runtime_ids.push(
            map.get("last_authority_runtime_dir")
                .cloned()
                .unwrap_or_default(),
        );
    }
    assert_ne!(launch_ids[0], launch_ids[1]);
    assert_ne!(runtime_ids[0], runtime_ids[1]);
    let mut third = spawn(&run.root);
    assert_eq!(
        wait_child_exit(&mut third, T).code(),
        Some(i32::from(EXIT_AUTH_REQUIRED))
    );
    assert_eq!(launch_dirs(&run.root).len(), 3);
    assert!(!user_runtime.join("pikes").exists());
    assert!(user_runtime.join("pipewire-0").exists());
    let entries = runtime_entries(&user_runtime);
    assert_eq!(entries, vec!["pipewire-0".to_string()]);
    summary.push_str(&format!(
        "launch_dirs={}\nuser_runtime_entries={}\nwall_ms={}\n",
        launch_dirs(&run.root)
            .iter()
            .map(|d| d.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(","),
        entries.join(","),
        started.elapsed().as_millis()
    ));
    write_artifact("runtime-namespace", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_early_exit_requires_positive_pre_admission_proof() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=early-exit-positive-pre-admission-proof\n");
    summary.push_str("court_kind=contract-test fixture_job=contradictory-early-exit\n");
    summary.push_str("real_hyprland=NOT_RUN\n");
    for mode in [
        "authority-pre-admission-exit-listener",
        "authority-pre-admission-exit-admit-marker",
        "authority-pre-admission-exit-admitted-marker",
        "authority-pre-admission-exit-malformed-gate",
    ] {
        let mut run = SupervisorRun::new(mode);
        let mut args = isolated_supervisor_args();
        args.push("--freshly-authenticated-startup".to_string());
        add_flag(&mut args, "--authority", "/bin/sh");
        add_flag(
            &mut args,
            "--authority-arg",
            &fixture_script().to_string_lossy(),
        );
        add_flag(&mut args, "--authority-arg", mode);
        add_flag(&mut args, "--authority-arg", "--runtime-dir");
        add_flag(&mut args, "--authority-arg", "{runtime-dir}");
        fallback_fixture(
            &mut args,
            "fallback-healthy",
            &run.proof_dir,
            &["--lifetime-ms", "150"],
        );
        add_flag(&mut args, "--fallback-ready-file", "ready");
        run.spawn(&args);
        let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
        assert_eq!(
            receipt.get("outcome").map(String::as_str),
            Some("auth_required"),
            "{mode}"
        );
        assert_eq!(
            receipt.get("admission").map(String::as_str),
            Some("ambiguous"),
            "{mode}"
        );
        assert_eq!(
            receipt.get("last_auth_reason").map(String::as_str),
            Some("admission_ambiguous"),
            "{mode}"
        );
        assert_eq!(
            receipt.get("startup_fallback_proof").map(String::as_str),
            Some("none"),
            "{mode}"
        );
        assert_eq!(
            receipt.get("fallback_used").map(String::as_str),
            Some("0"),
            "{mode}"
        );
        assert!(!run.dir("fallback-1").exists(), "{mode}");
        assert!(proof_files(&run.proof_dir).is_empty(), "{mode}");
        self_assert_bounded_transitions(&receipt);
        summary.push_str(&format!(
            "case={mode} result=auth_required_admission_ambiguous\n"
        ));
    }
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    write_artifact("early-exit-proof", &summary);
}

fn fake_retired_launch_dir(root: &Path, name: &str, marker: Option<&str>, mode: u32) -> PathBuf {
    let dir = root.join(name);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .expect("create fake launch dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).expect("fake launch mode");
    if let Some(content) = marker {
        let file = dir.join("supervisor-retired.txt");
        fs::write(&file, content).expect("write fake retired marker");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("fake marker mode");
    }
    dir
}

fn retired_marker_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    let meta = match fs::symlink_metadata(path) {
                        Ok(meta) => meta,
                        Err(_) => return false,
                    };
                    if !meta.file_type().is_dir()
                        || meta.file_type().is_symlink()
                        || meta.permissions().mode() & 0o077 != 0
                    {
                        return false;
                    }
                    let marker = path.join("supervisor-retired.txt");
                    let marker_meta = match fs::symlink_metadata(&marker) {
                        Ok(meta) => meta,
                        Err(_) => return false,
                    };
                    marker_meta.file_type().is_file()
                        && !marker_meta.file_type().is_symlink()
                        && fs::read_to_string(&marker).is_ok_and(|c| c == "retirement=proven\n")
                })
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_retired_launch_retention_bounded() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=retired-launch-directory-bounded-retention\n");
    summary.push_str("court_kind=contract-test fixture_job=synthetic+real-launches\n");
    let run = SupervisorRun::new("retention");
    let names: Vec<String> = (1..=12).map(|i| format!("l-{i:012x}")).collect();
    for name in &names {
        fake_retired_launch_dir(&run.root, name, Some("retirement=proven\n"), 0o700);
        thread::sleep(Duration::from_millis(5));
    }
    let active = fake_retired_launch_dir(&run.root, "l-0000000000a1", None, 0o700);
    let unproven = fake_retired_launch_dir(
        &run.root,
        "l-0000000000b1",
        Some("retirement=unproven\n"),
        0o700,
    );
    let wrong_mode = fake_retired_launch_dir(
        &run.root,
        "l-0000000000c1",
        Some("retirement=proven\n"),
        0o755,
    );
    let unrelated = run.root.join("authority-1");
    fs::create_dir_all(&unrelated).expect("unrelated dir");
    fs::write(unrelated.join("keep"), "keep").expect("unrelated file");
    let outside = run.root.join("outside-target");
    fs::create_dir_all(&outside).expect("outside target");
    fs::write(outside.join("keep"), "keep").expect("outside file");
    let symlink = run.root.join("l-0000000000d1");
    std::os::unix::fs::symlink(&outside, &symlink).expect("symlink candidate");
    let mut args = isolated_supervisor_args();
    add_flag(&mut args, "--authority", "/bin/false");
    let mut child = Command::new(pikes_bin())
        .arg("session-supervisor")
        .arg("--runtime-root")
        .arg(&run.root)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn retention supervisor");
    assert_eq!(
        wait_child_exit(&mut child, T).code(),
        Some(i32::from(EXIT_AUTH_REQUIRED))
    );
    assert_eq!(retired_marker_dirs(&run.root).len(), 8);
    for (index, name) in names.iter().enumerate() {
        let exists = run.root.join(name).is_dir();
        assert_eq!(exists, index >= 5, "retired dir {name} retention mismatch");
    }
    assert!(active.is_dir() && !active.join("supervisor-retired.txt").exists());
    assert!(unproven.is_dir());
    assert!(wrong_mode.is_dir());
    assert!(unrelated.join("keep").is_file());
    assert!(outside.join("keep").is_file());
    assert!(fs::symlink_metadata(&symlink)
        .expect("symlink preserved")
        .file_type()
        .is_symlink());

    // Concurrent + repeated launches remain bounded and preserve unproven/active.
    let concurrent = SupervisorRun::new("retention-concurrent");
    for name in &names {
        fake_retired_launch_dir(&concurrent.root, name, Some("retirement=proven\n"), 0o700);
        thread::sleep(Duration::from_millis(5));
    }
    let c_active = fake_retired_launch_dir(&concurrent.root, "l-0000000000a1", None, 0o700);
    let c_unproven = fake_retired_launch_dir(
        &concurrent.root,
        "l-0000000000b1",
        Some("retirement=unproven\n"),
        0o700,
    );
    let c_unrelated = concurrent.root.join("authority-1");
    fs::create_dir_all(&c_unrelated).expect("unrelated dir");
    let mut children = Vec::new();
    for _ in 0..3 {
        let mut args = isolated_supervisor_args();
        add_flag(&mut args, "--authority", "/bin/false");
        children.push(
            Command::new(pikes_bin())
                .arg("session-supervisor")
                .arg("--runtime-root")
                .arg(&concurrent.root)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("spawn concurrent retention supervisor"),
        );
    }
    for child in &mut children {
        assert_eq!(
            wait_child_exit(child, T).code(),
            Some(i32::from(EXIT_AUTH_REQUIRED))
        );
    }
    assert!(retired_marker_dirs(&concurrent.root).len() <= 8);
    assert!(c_active.is_dir() && c_unproven.is_dir() && c_unrelated.is_dir());
    summary.push_str(&format!(
        "fixture_retired=12 retained_retired={}\n",
        retired_marker_dirs(&run.root).len()
    ));
    summary.push_str("active_preserved=yes unproven_preserved=yes wrong_mode_preserved=yes unrelated_preserved=yes symlink_not_followed=yes\n");
    summary.push_str(&format!(
        "concurrent_retired_max=<=8 concurrent_retired={}\n",
        retired_marker_dirs(&concurrent.root).len()
    ));
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    write_artifact("retention", &summary);
}
