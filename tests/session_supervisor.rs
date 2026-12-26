//! Default-suite deterministic regressions for the simplified session
//! supervisor (D60). The executable contract court is
//! `tests/session_fallback_court.rs` (`./lab/run session-fallback-court`).

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use pikes::ctl;
use pikes::supervisor::{parse_receipt, EXIT_AUTH_REQUIRED, EXIT_OK};
use rustix::process::{kill_process, Pid, Signal};

static NEXT_DIR: AtomicU64 = AtomicU64::new(1);

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let dir = base.join(format!(
            "pikes-supervisor-test-{}-{}-{}",
            std::process::id(),
            name,
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .expect("create supervisor test root");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture_script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lab/session-supervisor-fixture.sh")
}

fn add_flag(args: &mut Vec<String>, flag: &str, value: &str) {
    args.push(flag.to_string());
    args.push(value.to_string());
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

fn base_args() -> Vec<String> {
    let mut args = Vec::new();
    add_flag(&mut args, "--probe-interval-ms", "20");
    add_flag(&mut args, "--probe-timeout-ms", "500");
    add_flag(&mut args, "--fallback-start-timeout-ms", "2000");
    args
}

fn isolated_args() -> Vec<String> {
    let mut args = base_args();
    args.push("--isolated-test-env".to_string());
    args
}

fn pre_admission_authority_fixture(args: &mut Vec<String>, extra: &[&str]) {
    add_flag(args, "--authority", "/bin/sh");
    add_flag(args, "--authority-arg", &fixture_script().to_string_lossy());
    add_flag(args, "--authority-arg", "authority-pre-admission-exit");
    for value in extra {
        add_flag(args, "--authority-arg", value);
    }
}

fn spawn_supervisor(
    root: &Path,
    args: &[String],
    envs: &[(&str, &str)],
    removes: &[&str],
) -> Child {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
    cmd.arg("session-supervisor")
        .arg("--runtime-root")
        .arg(root)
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
    cmd.spawn().expect("spawn pikes session-supervisor")
}

fn wait_exit(child: &mut Child, timeout: Duration) -> ExitStatus {
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let status = child.wait().expect("reap timed-out supervisor");
                panic!("supervisor did not exit within {timeout:?}: {status:?}");
            }
            Err(e) => panic!("try_wait supervisor: {e}"),
        }
    }
}

fn wait_receipt<F: FnMut(&BTreeMap<String, String>) -> bool>(
    root: &Path,
    mut pred: F,
    timeout: Duration,
) -> BTreeMap<String, String> {
    let receipt = root.join("supervisor-receipt.txt");
    let deadline = Instant::now() + timeout;
    loop {
        let raw = fs::read_to_string(&receipt).unwrap_or_default();
        let map = parse_receipt(&raw);
        if !map.is_empty() && pred(&map) {
            return map;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for receipt predicate; raw:\n{raw}");
        }
        thread::sleep(Duration::from_millis(10));
    }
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

fn read_pid_file(root: &Path, label: &str) -> u32 {
    let path = root.join(format!("{label}.pid"));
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

#[test]
fn startup_failure_without_fresh_auth_proof_is_fail_closed() {
    // Unconfirmed pre-admission state is ambiguous: never startup fallback,
    // even with the fresh-auth proof flag and fallback configured.
    for (name, authority) in [
        ("false", "/bin/false"),
        ("true", "/bin/true"),
        ("missing", "/nonexistent/pikes-authority"),
    ] {
        let root = Root::new(name);
        let proof_dir = root.path().join("proof");
        fs::create_dir_all(&proof_dir).expect("proof dir");
        let mut args = isolated_args();
        args.push("--freshly-authenticated-startup".to_string());
        add_flag(&mut args, "--authority", authority);
        fallback_fixture(&mut args, "fallback-healthy", &proof_dir, &[]);
        let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
        let status = wait_exit(&mut child, Duration::from_secs(10));
        assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
        let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
        let map = parse_receipt(&text);
        assert_eq!(
            map.get("outcome").map(String::as_str),
            Some("auth_required")
        );
        assert_eq!(
            map.get("last_auth_reason").map(String::as_str),
            Some("admission_ambiguous")
        );
        assert_eq!(map.get("admission").map(String::as_str), Some("ambiguous"));
        assert_eq!(map.get("session_begun").map(String::as_str), Some("0"));
        assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
        assert!(!root.path().join("fallback-1").exists());
        assert!(!proof_dir.join("fallback-ran.txt").exists());
    }
    // Confirmed pre-admission death still requires the explicit fresh-auth
    // proof; env spoofing never replaces the argv proof.
    let root = Root::new("unproven");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    pre_admission_authority_fixture(&mut args, &[]);
    fallback_fixture(&mut args, "fallback-healthy", &proof_dir, &[]);
    let mut child = spawn_supervisor(
        root.path(),
        &args,
        &[("PIKES_FRESHLY_AUTHENTICATED", "1")],
        &[],
    );
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("startup_unproven")
    );
    assert_eq!(
        map.get("admission").map(String::as_str),
        Some("pre_admission")
    );
    assert_eq!(
        map.get("freshly_authenticated_startup").map(String::as_str),
        Some("0")
    );
    assert_eq!(map.get("session_begun").map(String::as_str), Some("0"));
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!root.path().join("fallback-1").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
}

#[test]
fn startup_fallback_requires_fresh_auth_and_preserves_production_environment() {
    let root = Root::new("env");
    let home = root.path().join("user-home");
    let config = home.join("user-config");
    let data = home.join("user-data");
    let cache = home.join("user-cache");
    let state = home.join("user-state");
    for dir in [&config, &data, &cache, &state] {
        fs::create_dir_all(dir).expect("user xdg dir");
    }
    fs::write(home.join("theme-marker"), "theme").expect("theme marker");
    let stale_runtime = root.path().join("stale-runtime");
    fs::create_dir_all(&stale_runtime).expect("stale runtime");
    fs::write(stale_runtime.join("wayland-99"), "").expect("stale socket");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = base_args();
    args.push("--freshly-authenticated-startup".to_string());
    pre_admission_authority_fixture(&mut args, &[]);
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &proof_dir,
        &["--lifetime-ms", "150"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    let home_s = home.to_string_lossy().into_owned();
    let config_s = config.to_string_lossy().into_owned();
    let data_s = data.to_string_lossy().into_owned();
    let cache_s = cache.to_string_lossy().into_owned();
    let state_s = state.to_string_lossy().into_owned();
    let stale_runtime_s = stale_runtime.to_string_lossy().into_owned();
    let mut child = spawn_supervisor(
        root.path(),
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
            ("PIKES_STALE", "1"),
            ("LANG", "en_US.UTF-8"),
        ],
        &[],
    );
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_OK)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("fallback_exited_clean")
    );
    assert_eq!(
        map.get("freshly_authenticated_startup").map(String::as_str),
        Some("1")
    );
    assert_eq!(map.get("session_begun").map(String::as_str), Some("0"));
    assert_eq!(
        map.get("retirement_check").map(String::as_str),
        Some("proven")
    );
    assert_eq!(map.get("fallback_attempts").map(String::as_str), Some("1"));
    assert_eq!(
        map.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    assert_eq!(
        map.get("env_policy").map(String::as_str),
        Some("production")
    );
    let generation_root = stale_runtime.join("pikes");
    let authority_dir = generation_root.join("authority-1");
    let fallback_dir = generation_root.join("fallback-1");
    assert!(fallback_dir.is_dir());
    assert!(authority_dir.is_dir());
    assert_ne!(authority_dir, fallback_dir);
    assert_eq!(
        map.get("last_authority_runtime_dir").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    for dir in [&generation_root, &authority_dir, &fallback_dir] {
        let mode = fs::metadata(dir).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "{} must be private 0700", dir.display());
    }
    let (proof, raw_proof) = proof_map(&proof_dir.join("fallback-ran.txt"));
    assert_eq!(
        proof.get("runtime_dir").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    assert_ne!(
        proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(stale_runtime_s.as_str())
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
        "PIKES_STALE",
    ] {
        assert!(
            !proof.contains_key(stale),
            "stale compositor env {stale} leaked into fallback: {raw_proof}"
        );
    }
    assert!(
        fallback_dir.join("theme-seen").is_file(),
        "preserved HOME/theme config must be visible to the fallback"
    );
    assert!(
        stale_runtime.join("wayland-99").exists() && !fallback_dir.join("wayland-99").exists(),
        "stale compositor socket stays outside the generation runtime subdir"
    );
}

#[test]
fn production_authority_preserves_env_strips_stale_and_isolates_generation_subdir() {
    let root = Root::new("prod-authority");
    let home = root.path().join("user-home");
    let config = home.join("config");
    fs::create_dir_all(&config).expect("user config");
    let runtime_base = root.path().join("runtime-base");
    fs::create_dir_all(&runtime_base).expect("runtime base");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = base_args();
    let proof_s = proof_dir.to_string_lossy().into_owned();
    pre_admission_authority_fixture(&mut args, &["--proof-dir", &proof_s]);
    let home_s = home.to_string_lossy().into_owned();
    let config_s = config.to_string_lossy().into_owned();
    let runtime_s = runtime_base.to_string_lossy().into_owned();
    let mut child = spawn_supervisor(
        root.path(),
        &args,
        &[
            ("HOME", &home_s),
            ("XDG_CONFIG_HOME", &config_s),
            ("XDG_RUNTIME_DIR", &runtime_s),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("PIPEWIRE_REMOTE", "pipewire-0"),
            ("LANG", "en_US.UTF-8"),
            ("WAYLAND_DISPLAY", "wayland-99"),
            ("HYPRLAND_INSTANCE_SIGNATURE", "stale-hyprland"),
            ("PIKES_STALE", "1"),
            ("DISPLAY", ":99"),
            ("XAUTHORITY", "/stale/xauthority"),
            ("XDG_CURRENT_DESKTOP", "Hyprland"),
        ],
        &[],
    );
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("env_policy").map(String::as_str),
        Some("production")
    );
    let authority_dir = runtime_base.join("pikes").join("authority-1");
    assert_eq!(
        map.get("last_authority_runtime_dir").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    for dir in [runtime_base.join("pikes"), authority_dir.clone()] {
        let mode = fs::metadata(&dir).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "{} must be private 0700", dir.display());
    }
    let (proof, raw_proof) = proof_map(&proof_dir.join("authority-ran.txt"));
    assert_eq!(
        proof.get("runtime_dir").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    assert_eq!(proof.get("HOME").map(String::as_str), Some(home_s.as_str()));
    assert_eq!(
        proof.get("XDG_CONFIG_HOME").map(String::as_str),
        Some(config_s.as_str())
    );
    assert_eq!(
        proof.get("DBUS_SESSION_BUS_ADDRESS").map(String::as_str),
        Some("unix:path=/run/user/1000/bus")
    );
    assert_eq!(
        proof.get("PIPEWIRE_REMOTE").map(String::as_str),
        Some("pipewire-0")
    );
    assert_eq!(proof.get("LANG").map(String::as_str), Some("en_US.UTF-8"));
    assert_eq!(
        proof.get("WAYLAND_DISPLAY").map(String::as_str),
        Some("wayland-0")
    );
    assert_eq!(proof.get("cwd").map(String::as_str), Some(home_s.as_str()));
    for stale in [
        "DISPLAY",
        "XAUTHORITY",
        "XDG_CURRENT_DESKTOP",
        "HYPRLAND_INSTANCE_SIGNATURE",
        "PIKES_STALE",
    ] {
        assert!(
            !proof.contains_key(stale),
            "stale compositor env {stale} leaked into authority: {raw_proof}"
        );
    }
}

#[test]
fn isolated_test_env_clears_env_and_uses_private_fixture_home_runtime() {
    let root = Root::new("isolated-env");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    let proof_s = proof_dir.to_string_lossy().into_owned();
    pre_admission_authority_fixture(&mut args, &["--proof-dir", &proof_s]);
    let mut child = spawn_supervisor(
        root.path(),
        &args,
        &[
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/stale/bus"),
            ("WAYLAND_DISPLAY", "wayland-99"),
            ("LANG", "en_US.UTF-8"),
        ],
        &[],
    );
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("env_policy").map(String::as_str),
        Some("isolated_test_fixture")
    );
    let run_dir = root.path().join("authority-1");
    let home_dir = root.path().join("home-authority-1");
    let (proof, raw_proof) = proof_map(&proof_dir.join("authority-ran.txt"));
    assert_eq!(
        proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(run_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof.get("HOME").map(String::as_str),
        Some(home_dir.to_string_lossy().as_ref())
    );
    assert_eq!(proof.get("LANG").map(String::as_str), Some("C"));
    assert_eq!(proof.get("LC_ALL").map(String::as_str), Some("C"));
    assert_eq!(proof.get("PATH").map(String::as_str), Some("/usr/bin:/bin"));
    for cleared in ["DBUS_SESSION_BUS_ADDRESS", "WAYLAND_DISPLAY"] {
        assert!(
            !proof.contains_key(cleared),
            "isolated fixture leaked {cleared}: {raw_proof}"
        );
    }
}

#[test]
fn authority_death_after_session_begun_requires_reauth_even_with_startup_proof() {
    let root = Root::new("reauth");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    add_flag(&mut args, "--probe-interval-ms", "20");
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", env!("CARGO_BIN_EXE_pikes"));
    add_flag(&mut args, "--authority-arg", "session");
    add_flag(&mut args, "--authority-arg", "--runtime-dir");
    add_flag(&mut args, "--authority-arg", "{runtime-dir}");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &proof_dir,
        &["--lifetime-ms", "150"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    wait_receipt(
        root.path(),
        |m| {
            m.get("phase").map(String::as_str) == Some("authority_running")
                && m.get("health").map(String::as_str) == Some("healthy")
                && m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
        },
        Duration::from_secs(10),
    );
    let pid = read_pid_file(root.path(), "authority-1");
    kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL).expect("kill authority");
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("reauthentication_required")
    );
    assert_eq!(
        map.get("reauthentication_required").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        map.get("health").map(String::as_str),
        Some("confirmed_terminated")
    );
    assert_eq!(map.get("admission").map(String::as_str), Some("admitted"));
    assert_eq!(map.get("session_begun").map(String::as_str), Some("1"));
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!root.path().join("fallback-1").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
    assert!(!root.path().join("authority-2").exists());
}

#[test]
fn surviving_child_blocks_startup_fallback_until_retired_fail_closed() {
    let root = Root::new("survivor");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", "/bin/sh");
    add_flag(
        &mut args,
        "--authority-arg",
        &fixture_script().to_string_lossy(),
    );
    add_flag(&mut args, "--authority-arg", "authority-leave-survivor");
    add_flag(&mut args, "--authority-arg", "--proof-dir");
    add_flag(&mut args, "--authority-arg", &proof_dir.to_string_lossy());
    add_flag(&mut args, "--authority-arg", "--child-seconds");
    add_flag(&mut args, "--authority-arg", "5");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &proof_dir,
        &["--lifetime-ms", "150"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("retirement_unproven")
    );
    assert_eq!(
        map.get("retirement_check").map(String::as_str),
        Some("unproven")
    );
    assert_eq!(
        map.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!root.path().join("fallback-1").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
    let survivor_text =
        fs::read_to_string(proof_dir.join("survivor-pid.txt")).expect("survivor pid proof");
    let survivor_pid: u32 = survivor_text
        .trim()
        .strip_prefix("pid=")
        .and_then(|v| v.parse().ok())
        .expect("survivor pid");
    assert!(
        !Path::new(&format!("/proc/{survivor_pid}")).exists(),
        "authorized terminal cleanup must bounded-retire the stubborn process group"
    );
    let authority_pgid = read_pid_file(root.path(), "authority-1");
    assert_eq!(
        group_members(authority_pgid),
        0,
        "no surviving processes may remain in the authority process group"
    );
}

#[test]
fn fallback_failure_is_bounded_auth_required_no_rollback() {
    let root = Root::new("fallback-fail");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    args.push("--freshly-authenticated-startup".to_string());
    pre_admission_authority_fixture(&mut args, &[]);
    fallback_fixture(&mut args, "fallback-fail-exit", &proof_dir, &[]);
    add_flag(&mut args, "--fallback-ready-file", "ready");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("fallback_failed")
    );
    assert_eq!(map.get("fallback_attempts").map(String::as_str), Some("1"));
    assert!(proof_dir.join("fallback-attempted.txt").is_file());
    assert!(!root.path().join("fallback-2").exists());
}

#[test]
fn argv0_alias_pikes_session_routes_to_supervisor() {
    let root = Root::new("alias");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
    cmd.arg0("pikes-session")
        .arg("--runtime-root")
        .arg(root.path())
        .arg("--authority")
        .arg("/bin/false")
        .arg("--probe-interval-ms")
        .arg("20")
        .arg("--isolated-test-env")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().expect("spawn pikes-session alias");
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text =
        fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("alias receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("admission_ambiguous")
    );
}

#[test]
fn client_connection_after_admission_then_death_before_status_requires_reauth() {
    let root = Root::new("client-death");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    add_flag(&mut args, "--probe-interval-ms", "5000");
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", env!("CARGO_BIN_EXE_pikes"));
    add_flag(&mut args, "--authority-arg", "session");
    add_flag(&mut args, "--authority-arg", "--runtime-dir");
    add_flag(&mut args, "--authority-arg", "{runtime-dir}");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &proof_dir,
        &["--lifetime-ms", "150"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    wait_receipt(
        root.path(),
        |m| {
            m.get("admission").map(String::as_str) == Some("admitted")
                && m.get("session_begun").map(String::as_str) == Some("1")
                && m.get("last_lock_state").map(String::as_str) == Some("unknown")
        },
        Duration::from_secs(10),
    );
    // Connect through the admitted Wayland listener before any status poll.
    let stream = UnixStream::connect(root.path().join("authority-1").join("wayland-0"))
        .expect("admitted wayland listener accepts connection");
    drop(stream);
    let pid = read_pid_file(root.path(), "authority-1");
    kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL).expect("kill authority");
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(root.path().join("supervisor-receipt.txt")).expect("receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("reauthentication_required")
    );
    assert_eq!(map.get("admission").map(String::as_str), Some("admitted"));
    assert_eq!(map.get("session_begun").map(String::as_str), Some("1"));
    assert_eq!(
        map.get("last_lock_state").map(String::as_str),
        Some("unknown"),
        "this regression must kill before any status poll"
    );
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!root.path().join("fallback-1").exists());
    assert!(!root.path().join("authority-2").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
}

struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn pre_admission_authority_refuses_client_listeners_until_admitted() {
    let root = Root::new("gate-listeners");
    let run_dir = root.path().join("run");
    let gate_dir = root.path().join("gate");
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&gate_dir)
        .expect("gate dir");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
    cmd.arg("session")
        .arg("--runtime-dir")
        .arg(&run_dir)
        .arg("--input-source")
        .env("PIKES_ADMISSION_GATE_DIR", &gate_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = KillOnDrop(cmd.spawn().expect("spawn gated authority"));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(status) = ctl::status(&run_dir) {
            if status.get("admission").map(String::as_str) == Some("pre_admission") {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "authority never reported pre_admission"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        !run_dir.join("ready").exists(),
        "ready marker must not exist pre-admission"
    );
    for name in ["wayland-0", "wayland-0-lock", "input.sock"] {
        assert!(
            UnixStream::connect(run_dir.join(name)).is_err(),
            "pre-admission client-facing listener {name} must not exist"
        );
    }
    fs::write(gate_dir.join("admit"), "admit\n").expect("write admit marker");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(status) = ctl::status(&run_dir) {
            if status.get("admission").map(String::as_str) == Some("admitted")
                && run_dir.join("ready").exists()
            {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "authority never admitted after gate release"
        );
        thread::sleep(Duration::from_millis(5));
    }
    for name in ["wayland-0", "wayland-0-lock", "input.sock"] {
        assert!(
            UnixStream::connect(run_dir.join(name)).is_ok(),
            "admitted listener {name} must be connectable"
        );
    }
    let response = ctl::ctl_request(&run_dir, "quit").expect("ctl quit");
    assert!(response.starts_with("ok"), "ctl quit failed: {response}");
    let status = wait_exit(&mut child.0, Duration::from_secs(5));
    assert_eq!(status.code(), Some(0));
}
