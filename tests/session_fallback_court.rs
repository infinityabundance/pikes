#![cfg(feature = "lab-hooks")]
//! Executable P0 session-supervisor contract court.
//!
//! This court exercises the separate `pikes session-supervisor` process and
//! pure decision policy with configured fixture commands/authority hooks. It
//! is explicitly a **labeled contract test**: the fallback command is a POSIX
//! sh lab fixture (`lab/session-supervisor-fixture.sh`), not real Hyprland.
//! Real Hyprland execution is NOT RUN in this lab (no DRM/input/seat/logind in
//! the unprivileged container; see docs/evidence.md and D56).
//!
//! Scenarios:
//! 1. healthy authority -> monitor, no fallback, clean shutdown.
//! 2. startup failure before status (unknown state) -> fail-closed auth
//!    required, fallback never launched.
//! 3. crash-loop confirmed-unlocked authority -> fresh-session fallback
//!    launched with isolated env/runtime, health passes, clean report.
//! 4. locked and lost sessions then authority unrecoverable -> fallback
//!    refused, trusted authentication required, no fresh unlocked session.
//! 5. fallback start failure and fallback health timeout -> bounded rollback
//!    to a fresh Pikes authority, then clean shutdown.
//! 6. both fallback and rollback fail -> bounded explicit auth-required
//!    termination, no loop.
//! 7. authority lock state becomes unknown mid-run (second instance dies
//!    before status) -> fail closed.
//!
//! `#[ignore]` in the default suite; run with
//! `./lab/run session-fallback-court` (offline, bounded, pinned image).

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use common::LockFixtureClient;
use pikes::ctl;
use pikes::supervisor::{parse_receipt, EXIT_AUTH_REQUIRED, EXIT_OK};
use rustix::process::{kill_process, Pid, Signal};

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
    add_flag(&mut args, "--probe-timeout-ms", "500");
    add_flag(&mut args, "--authority-start-timeout-ms", "4000");
    add_flag(&mut args, "--fallback-start-timeout-ms", "800");
    add_flag(&mut args, "--fallback-health-grace-ms", "150");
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

fn fallback_fixture(args: &mut Vec<String>, mode: &str, proof_dir: &Path, extra: &[&str]) {
    add_flag(args, "--fallback", "/bin/sh");
    add_flag(args, "--fallback-arg", &fixture_script().to_string_lossy());
    add_flag(args, "--fallback-arg", mode);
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

fn read_pid_file(root: &Path, label: &str) -> u32 {
    let path = root.join(format!("{label}.pid"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    text.lines()
        .find_map(|line| line.trim().strip_prefix("pid="))
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or_else(|| panic!("no pid in {}", path.display()))
}

fn cleanup_root_processes(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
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
                            let _ = kill_process(pid, Signal::KILL);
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
    receipt_path: PathBuf,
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
            receipt_path: root.join("supervisor-receipt.txt"),
            root,
            proof_dir,
            child: None,
        }
    }

    fn spawn(&mut self, args: &[String]) {
        let mut cmd = Command::new(pikes_bin());
        cmd.arg("session-supervisor")
            .arg("--runtime-root")
            .arg(&self.root)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let child = cmd.spawn().expect("spawn pikes session-supervisor");
        self.child = Some(child);
    }

    fn receipt_raw(&self) -> String {
        fs::read_to_string(&self.receipt_path).unwrap_or_default()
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
        self.root.join(label)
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

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_healthy_authority_no_fallback() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("healthy");
    let args = base_supervisor_args();
    run.spawn(&args);
    let running = run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("last_lock_state").map(String::as_str) == Some("unlocked")
        },
        T,
        "healthy authority running unlocked",
    );
    assert_eq!(running.get("fallback_used").map(String::as_str), Some("0"));
    assert_eq!(
        running.get("authority_attempts").map(String::as_str),
        Some("1")
    );
    assert!(run.dir("authority-1").is_dir());
    assert!(!run.dir("fallback-1").exists());
    assert!(proof_files(&run.proof_dir).is_empty());
    // Stay healthy under monitoring; no fallback appears.
    thread::sleep(Duration::from_millis(250));
    assert!(!run.dir("fallback-1").exists());
    assert!(proof_files(&run.proof_dir).is_empty());
    let status = ctl::status(&run.dir("authority-1")).expect("authority-1 status");
    assert_eq!(
        status.get("lock_phase").map(String::as_str),
        Some("unlocked")
    );
    assert_eq!(
        run.receipt_map().get("phase").map(String::as_str),
        Some("authority_running")
    );
    // Clean shutdown through the authority's production quit command.
    run.quit_runtime(&run.dir("authority-1"));
    let final_receipt = run.final_receipt(T, EXIT_OK);
    assert_eq!(
        final_receipt.get("outcome").map(String::as_str),
        Some("authority_exited_clean")
    );
    assert_eq!(
        final_receipt.get("authority_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        final_receipt.get("failures_in_window").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        final_receipt.get("fallback_attempts").map(String::as_str),
        Some("0")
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

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_startup_failure_unknown_is_auth_required() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=startup-failure-unknown-auth-required\n");
    summary.push_str("court_kind=contract-test fixture_job=no-fallback-on-unknown\n");
    for (label, authority) in [
        ("early_exit", "/bin/false"),
        ("invalid_command", "/nonexistent/pikes-authority"),
    ] {
        let mut run = SupervisorRun::new(&format!("startup-{label}"));
        let mut args = base_supervisor_args();
        add_flag(&mut args, "--authority", authority);
        fallback_fixture(
            &mut args,
            "fallback-healthy",
            &run.proof_dir,
            &["--lifetime-ms", "300"],
        );
        add_flag(&mut args, "--fallback-ready-file", "ready");
        run.spawn(&args);
        let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
        assert_eq!(
            receipt.get("outcome").map(String::as_str),
            Some("auth_required")
        );
        assert_eq!(
            receipt.get("last_lock_state").map(String::as_str),
            Some("unknown")
        );
        assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
        assert_eq!(
            receipt.get("fallback_attempts").map(String::as_str),
            Some("0")
        );
        assert_eq!(
            receipt.get("authority_attempts").map(String::as_str),
            Some("1")
        );
        assert_eq!(receipt.get("rollback_used").map(String::as_str), Some("0"));
        assert!(!run.dir("fallback-1").exists(), "fallback must not launch");
        assert!(
            !run.dir("authority-2").exists(),
            "no retry for unknown state"
        );
        assert!(
            proof_files(&run.proof_dir).is_empty(),
            "fixture fallback must never run"
        );
        let raw = run.receipt_raw();
        assert!(raw.contains("auth_reason=startup_uncertain"), "{raw}");
        summary.push_str(&format!("case={label} authority={authority}\n"));
        summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
        summary.push_str(&raw);
    }
    write_artifact("startup-unknown", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_crash_loop_unlocked_launches_fresh_fallback() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("fallback-fresh");
    let mut args = base_supervisor_args();
    authority_pikes(&mut args, &["--test-session-exit-after-status", "1"]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "700"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    let receipt = run.final_receipt(RUN_TIMEOUT, EXIT_OK);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("fallback_exited_clean")
    );
    assert_eq!(
        receipt.get("authority_attempts").map(String::as_str),
        Some("3")
    );
    assert_eq!(
        receipt.get("failures_in_window").map(String::as_str),
        Some("3")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("1"));
    assert_eq!(
        receipt.get("fallback_healthy").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(receipt.get("rollback_used").map(String::as_str), Some("0"));
    let fallback_dir = run.dir("fallback-1");
    assert!(fallback_dir.is_dir());
    assert_eq!(
        receipt
            .get("fallback_runtime_dir")
            .map(String::as_str)
            .unwrap_or("-"),
        fallback_dir.to_string_lossy()
    );
    for n in 1..=3 {
        assert!(run.dir(&format!("authority-{n}")).is_dir());
    }
    assert!(!run.dir("authority-4").exists());
    assert!(!run.dir("fallback-2").exists());
    assert!(!run.dir("rollback-1").exists());

    // Fresh-session isolation proof from the fixture itself.
    let proof_path = run.proof_dir.join("fallback-ran.txt");
    let proof = fs::read_to_string(&proof_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", proof_path.display()));
    let mut proof_map = BTreeMap::new();
    for line in proof.lines() {
        if let Some(rest) = line.strip_prefix("env:") {
            if let Some((k, v)) = rest.split_once('=') {
                proof_map.insert(k.to_string(), v.to_string());
            }
            continue;
        }
        for key in ["mode", "pid", "ppid", "runtime_dir", "home", "cwd"] {
            if let Some(value) = line.strip_prefix(&format!("{key}=")) {
                proof_map.insert(key.to_string(), value.to_string());
            }
        }
    }
    assert_eq!(
        proof_map.get("runtime_dir").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof_map.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    let expected_home = run.root.join("home-fallback-1");
    assert_eq!(
        proof_map.get("HOME").map(String::as_str),
        Some(expected_home.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof_map.get("cwd").map(String::as_str),
        Some(expected_home.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof_map.get("WAYLAND_DISPLAY").map(String::as_str),
        Some("wayland-0")
    );
    for forbidden_key in [
        "DBUS_SESSION_BUS_ADDRESS",
        "WAYLAND_SOCKET",
        "DISPLAY",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "PAM_RHOST",
        "SSH_AUTH_SOCK",
    ] {
        assert!(
            !proof_map.contains_key(forbidden_key),
            "fallback env leaked {forbidden_key}: {proof}"
        );
    }
    for line in proof.lines() {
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
    for (key, value) in &proof_map {
        let allowed_key = matches!(
            key.as_str(),
            "PATH"
                | "HOME"
                | "XDG_RUNTIME_DIR"
                | "XDG_CONFIG_HOME"
                | "XDG_CACHE_HOME"
                | "XDG_DATA_HOME"
                | "TMPDIR"
                | "LANG"
                | "LC_ALL"
                | "WAYLAND_DISPLAY"
                | "PWD"
                | "OLDPWD"
                | "SHLVL"
                | "_"
                | "mode"
                | "pid"
                | "ppid"
                | "cwd"
                | "home"
                | "runtime_dir"
        );
        assert!(
            allowed_key,
            "unexpected fallback environment key {key}={value}; proof:\n{proof}"
        );
    }
    let fresh_entries = runtime_entries(&fallback_dir);
    assert!(fresh_entries.contains(&"ready".to_string()));
    assert!(fresh_entries.contains(&"fixture-session".to_string()));
    for forbidden in [
        "ctl.sock",
        "wayland-0",
        "wayland-0-lock",
        "headless-0.frame",
        "input.sock",
    ] {
        assert!(
            !fresh_entries.contains(&forbidden.to_string()),
            "fallback runtime dir must be fresh, found {forbidden}"
        );
    }
    let raw = run.receipt_raw();
    let mut summary = String::new();
    summary.push_str("scenario=crash-loop-unlocked-fresh-fallback\n");
    summary.push_str("court_kind=contract-test fixture_job=posix-sh-fallback\n");
    summary.push_str("real_hyprland=NOT_RUN\n");
    let mut proof_snapshot = String::new();
    for line in proof.lines() {
        proof_snapshot.push_str(line);
        proof_snapshot.push('\n');
    }
    summary.push_str(&format!(
        "fallback_proof_begin\n{proof_snapshot}fallback_proof_end\n"
    ));
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("crash-loop-fallback", &summary);
}

fn lock_then_kill_authority(run: &mut SupervisorRun, expect_lost: bool, summary: &mut String) {
    run.spawn(&run.args_with_trusted_lock());
    run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("last_lock_state").map(String::as_str) == Some("unlocked")
        },
        T,
        "authority running unlocked before lock",
    );
    let lock_socket = run.dir("authority-1").join("wayland-0-lock");
    let mut lock = LockFixtureClient::connect(&lock_socket, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    run.wait_receipt(
        |m| m.get("last_lock_state").map(String::as_str) == Some("locked"),
        T,
        "supervisor observes locked state",
    );
    if expect_lost {
        drop(lock);
        run.wait_receipt(
            |m| m.get("last_lock_state").map(String::as_str) == Some("lost"),
            T,
            "supervisor observes lost state",
        );
    }
    let pid = read_pid_file(&run.root, "authority-1");
    let target = Pid::from_raw(pid as i32).expect("pid");
    kill_process(target, Signal::KILL).expect("kill authority");
    let receipt = run.final_receipt(T, EXIT_AUTH_REQUIRED);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("0")
    );
    assert_eq!(receipt.get("rollback_used").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("authority_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("last_lock_state").map(String::as_str),
        Some(if expect_lost { "lost" } else { "locked" })
    );
    assert!(
        !run.dir("authority-2").exists(),
        "no fresh unlocked authority"
    );
    assert!(!run.dir("fallback-1").exists(), "no fallback session");
    assert!(
        proof_files(&run.proof_dir).is_empty(),
        "fixture not launched"
    );
    let raw = run.receipt_raw();
    let expected_reason = if expect_lost {
        "auth_reason=session_lost"
    } else {
        "auth_reason=session_locked"
    };
    assert!(
        raw.contains(expected_reason),
        "receipt missing {expected_reason}: {raw}"
    );
    summary.push_str(&format!(
        "case={} locked_killed_order=observed-before-kill\n",
        if expect_lost { "lost" } else { "locked" }
    ));
    summary.push_str(&raw);
}

impl SupervisorRun {
    fn args_with_trusted_lock(&self) -> Vec<String> {
        let exe = std::env::current_exe()
            .expect("current exe")
            .to_string_lossy()
            .into_owned();
        let mut args = base_supervisor_args();
        authority_pikes(&mut args, &["--trusted-locker", &exe]);
        fallback_fixture(
            &mut args,
            "fallback-healthy",
            &self.proof_dir,
            &["--lifetime-ms", "300"],
        );
        add_flag(&mut args, "--fallback-ready-file", "ready");
        args
    }
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_locked_and_lost_refuse_fallback() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=locked-lost-refuse-fallback-auth-required\n");
    summary.push_str("court_kind=contract-test fixture_job=no-unlocked-fallback\n");
    for (name, expect_lost) in [("locked", false), ("lost", true)] {
        let mut run = SupervisorRun::new(&format!("lock-{name}"));
        lock_then_kill_authority(&mut run, expect_lost, &mut summary);
        summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    }
    write_artifact("locked-lost-refused", &summary);
}

fn rollback_scenario(
    label: &str,
    fallback_mode: &str,
    extra_fallback: &[&str],
    extra_supervisor: &[&str],
    summary: &mut String,
) {
    let mut run = SupervisorRun::new(label);
    let mut args = base_supervisor_args();
    for pair in extra_supervisor.chunks(2) {
        args.push(pair[0].to_string());
        args.push(pair[1].to_string());
    }
    authority_pikes(&mut args, &["--test-session-exit-after-status", "1"]);
    fallback_fixture(&mut args, fallback_mode, &run.proof_dir, extra_fallback);
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    let running = run.wait_receipt(
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("authority_role").map(String::as_str) == Some("rollback")
                && m.get("last_lock_state").map(String::as_str) == Some("unlocked")
        },
        RUN_TIMEOUT,
        "rollback fresh Pikes authority running unlocked",
    );
    assert_eq!(running.get("fallback_used").map(String::as_str), Some("1"));
    assert_eq!(
        running.get("fallback_healthy").map(String::as_str),
        Some("0")
    );
    assert_eq!(
        running.get("fallback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(running.get("rollback_used").map(String::as_str), Some("1"));
    assert_eq!(
        running.get("rollback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        running.get("authority_attempts").map(String::as_str),
        Some("3")
    );
    assert!(run.dir("fallback-1").is_dir());
    assert!(proof_files(&run.proof_dir).contains(&"fallback-attempted.txt".to_string()));
    let rollback_dir = run.dir("rollback-1");
    assert!(rollback_dir.is_dir());
    assert_eq!(
        running
            .get("rollback_runtime_dir")
            .map(String::as_str)
            .unwrap_or("-"),
        rollback_dir.to_string_lossy()
    );
    for n in 1..=3 {
        assert!(run.dir(&format!("authority-{n}")).is_dir());
        assert!(!runtime_entries(&run.dir(&format!("authority-{n}")))
            .iter()
            .any(|e| e == "fixture-session"));
    }
    let entries = runtime_entries(&rollback_dir);
    assert!(entries.contains(&"ctl.sock".to_string()));
    assert!(entries.contains(&"wayland-0".to_string()));
    assert!(!run.dir("fallback-2").exists());
    assert!(!run.dir("rollback-2").exists());
    assert!(!run.dir("authority-4").exists());
    let rollback_pid = read_pid_file(&run.root, "rollback-1");
    for n in 1..=3 {
        let authority_pid = read_pid_file(&run.root, &format!("authority-{n}"));
        assert_ne!(rollback_pid, authority_pid);
    }
    // Clean shutdown of the fresh rollback Pikes session.
    run.quit_runtime(&rollback_dir);
    let receipt = run.final_receipt(T, EXIT_OK);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("rollback_exited_clean")
    );
    assert_eq!(receipt.get("rollback_used").map(String::as_str), Some("1"));
    assert_eq!(
        receipt.get("rollback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("authority_attempts").map(String::as_str),
        Some("3")
    );
    let raw = run.receipt_raw();
    summary.push_str(&format!("case={label} fallback_mode={fallback_mode}\n"));
    summary.push_str(&raw);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_fallback_failure_rolls_back_bounded() {
    let started = Instant::now();
    let mut summary = String::new();
    summary.push_str("scenario=fallback-failure-rollback-fresh-pikes\n");
    summary.push_str("court_kind=contract-test fixture_job=posix-sh-fallback-failure\n");
    rollback_scenario(
        "fallback-start-fail",
        "fallback-fail-exit",
        &[],
        &[],
        &mut summary,
    );
    rollback_scenario(
        "fallback-health-timeout",
        "fallback-fail-timeout",
        &[],
        &["--fallback-start-timeout-ms", "600"],
        &mut summary,
    );

    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    write_artifact("fallback-rollback", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_both_fail_bounded_auth_required() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("both-fail");
    let mut args = base_supervisor_args();
    authority_pikes(&mut args, &["--test-session-exit-after-status", "1"]);
    fallback_fixture(&mut args, "fallback-fail-exit", &run.proof_dir, &[]);
    add_flag(&mut args, "--fallback-ready-file", "ready");
    add_flag(&mut args, "--rollback", "/bin/false");
    run.spawn(&args);
    let receipt = run.final_receipt(RUN_TIMEOUT, EXIT_AUTH_REQUIRED);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("1"));
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(receipt.get("rollback_used").map(String::as_str), Some("1"));
    assert_eq!(
        receipt.get("rollback_attempts").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("authority_attempts").map(String::as_str),
        Some("3")
    );
    assert_eq!(
        receipt.get("last_lock_state").map(String::as_str),
        Some("unknown")
    );
    assert_eq!(receipt.get("exit_code").map(String::as_str), Some("3"));
    assert!(run.dir("fallback-1").is_dir());
    assert!(run.dir("rollback-1").is_dir());
    assert!(!run.dir("fallback-2").exists());
    assert!(!run.dir("rollback-2").exists());
    assert!(!run.dir("authority-4").exists());
    let entries = runtime_entries(&run.dir("rollback-1"));
    assert!(!entries.contains(&"ctl.sock".to_string()));
    assert!(proof_files(&run.proof_dir).contains(&"fallback-attempted.txt".to_string()));
    let raw = run.receipt_raw();
    assert!(raw.contains("auth_reason=rollback_failed"), "{raw}");
    let transitions: usize = receipt
        .get("transitions")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    assert!(
        transitions <= 64,
        "transition/receipt bound violated: {transitions}"
    );
    let mut summary = String::new();
    summary.push_str("scenario=both-fail-bounded-auth-required\n");
    summary.push_str(
        "court_kind=contract-test fixture_job=posix-sh-fallback-and-/bin/false-rollback\n",
    );
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("both-fail", &summary);
}

#[ignore = "run via ./lab/run session-fallback-court (contract court)"]
#[test]
fn session_fallback_court_unknown_mid_run_fails_closed() {
    let started = Instant::now();
    let mut run = SupervisorRun::new("unknown-midrun");
    let marker = run.root.join("authority-once.marker");
    let script = fixture_script();
    let mut args = base_supervisor_args();
    add_flag(&mut args, "--authority", "/bin/sh");
    for value in [
        script.to_string_lossy().into_owned(),
        "authority-unknown-once".to_string(),
        "--pikes".to_string(),
        pikes_bin().to_string_lossy().into_owned(),
        "--runtime-dir".to_string(),
        "{runtime-dir}".to_string(),
        "--marker".to_string(),
        marker.to_string_lossy().into_owned(),
    ] {
        add_flag(&mut args, "--authority-arg", &value);
    }
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &run.proof_dir,
        &["--lifetime-ms", "300"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    run.spawn(&args);
    let receipt = run.final_receipt(RUN_TIMEOUT, EXIT_AUTH_REQUIRED);
    assert_eq!(
        receipt.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        receipt.get("authority_attempts").map(String::as_str),
        Some("2")
    );
    assert_eq!(
        receipt.get("failures_in_window").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        receipt.get("last_lock_state").map(String::as_str),
        Some("unknown")
    );
    assert_eq!(receipt.get("fallback_used").map(String::as_str), Some("0"));
    assert_eq!(
        receipt.get("fallback_attempts").map(String::as_str),
        Some("0")
    );
    assert_eq!(receipt.get("rollback_used").map(String::as_str), Some("0"));
    assert!(marker.is_file(), "first instance ran and set marker");
    assert!(run.dir("authority-1").is_dir());
    assert!(run.dir("authority-2").is_dir());
    assert!(!run.dir("authority-3").exists());
    assert!(!run.dir("fallback-1").exists());
    assert!(proof_files(&run.proof_dir).is_empty());
    let raw = run.receipt_raw();
    assert!(raw.contains("auth_reason=session_state_unknown"), "{raw}");
    assert!(raw.contains("kind=authority_restart"), "{raw}");
    let mut summary = String::new();
    summary.push_str("scenario=unknown-mid-run-fail-closed\n");
    summary.push_str("court_kind=contract-test fixture_job=authority-dies-before-status\n");
    summary.push_str(&format!("wall_ms={}\n", started.elapsed().as_millis()));
    summary.push_str(&raw);
    write_artifact("unknown-midrun", &summary);
}
