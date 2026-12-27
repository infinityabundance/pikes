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
    add_flag(args, "--fallback-arg", "--runtime-dir");
    add_flag(args, "--fallback-arg", "{runtime-dir}");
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
    add_flag(args, "--authority-arg", "--runtime-dir");
    add_flag(args, "--authority-arg", "{runtime-dir}");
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

fn launch_path(root: &Path, rel: &str) -> PathBuf {
    only_launch_dir(root).join(rel)
}

fn read_receipt(root: &Path) -> BTreeMap<String, String> {
    let receipt = only_launch_dir(root).join("supervisor-receipt.txt");
    parse_receipt(&fs::read_to_string(&receipt).expect("receipt"))
}

fn wait_receipt<F: FnMut(&BTreeMap<String, String>) -> bool>(
    root: &Path,
    mut pred: F,
    timeout: Duration,
) -> BTreeMap<String, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut seen = String::new();
        for dir in launch_dirs(root) {
            let raw = fs::read_to_string(dir.join("supervisor-receipt.txt")).unwrap_or_default();
            let map = parse_receipt(&raw);
            if !map.is_empty() && pred(&map) {
                return map;
            }
            seen.push_str(&raw);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for receipt predicate; raw:\n{seen}");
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
    let path = launch_path(root, &format!("{label}.pid"));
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
    // Unconfirmed pre-admission death (authority started but never confirmed
    // pre-admission) is ambiguous: never a startup fallback.
    for (name, authority) in [("false", "/bin/false"), ("true", "/bin/true")] {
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
        let map = read_receipt(root.path());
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
        assert!(!launch_path(root.path(), "fallback-1").exists());
        assert!(!proof_dir.join("fallback-ran.txt").exists());
    }
    // Spawn failure (no process started) is distinct from Unknown and still
    // requires the explicit trusted fresh-auth proof.
    let root = Root::new("spawn-unproven");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    add_flag(&mut args, "--authority", "/nonexistent/pikes-authority");
    fallback_fixture(&mut args, "fallback-healthy", &proof_dir, &[]);
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("startup_unproven")
    );
    assert_eq!(
        map.get("admission").map(String::as_str),
        Some("spawn_failed")
    );
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
    assert!(!proof_dir.join("fallback-ran.txt").exists());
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
    let map = read_receipt(root.path());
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
    assert!(!launch_path(root.path(), "fallback-1").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
}

#[test]
fn spawn_failure_allows_startup_fallback_with_fresh_proof_and_config() {
    let root = Root::new("spawn-fallback");
    let proof_dir = root.path().join("proof");
    fs::create_dir_all(&proof_dir).expect("proof dir");
    let mut args = isolated_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", "/nonexistent/pikes-authority");
    fallback_fixture(
        &mut args,
        "fallback-healthy",
        &proof_dir,
        &["--lifetime-ms", "150"],
    );
    add_flag(&mut args, "--fallback-ready-file", "ready");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_OK)));
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("fallback_exited_clean")
    );
    assert_eq!(
        map.get("admission").map(String::as_str),
        Some("spawn_failed")
    );
    assert_eq!(map.get("session_begun").map(String::as_str), Some("0"));
    assert_eq!(
        map.get("retirement_check").map(String::as_str),
        Some("proven")
    );
    assert_eq!(map.get("fallback_attempts").map(String::as_str), Some("1"));
    assert_eq!(
        map.get("startup_fallback_proof").map(String::as_str),
        Some("spawn_failed")
    );
    assert!(proof_dir.join("fallback-ran.txt").is_file());
    let text = fs::read_to_string(only_launch_dir(root.path()).join("supervisor-receipt.txt"))
        .expect("receipt raw");
    assert!(text.contains("kind=authority_terminated"), "{text}");
    assert!(!launch_path(root.path(), "authority-2").exists());

    // Spawn failure without a configured fallback fails closed.
    let root = Root::new("spawn-nofallback");
    let mut args = isolated_args();
    args.push("--freshly-authenticated-startup".to_string());
    add_flag(&mut args, "--authority", "/nonexistent/pikes-authority");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("last_auth_reason").map(String::as_str),
        Some("fallback_not_configured")
    );
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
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
    let map = read_receipt(root.path());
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
        map.get("startup_fallback_proof").map(String::as_str),
        Some("pre_admission_unreleased")
    );
    assert_eq!(
        map.get("cleanup_retirement").map(String::as_str),
        Some("proven")
    );
    assert_eq!(
        map.get("env_policy").map(String::as_str),
        Some("production")
    );
    let launch_dir = only_launch_dir(root.path());
    let authority_dir = launch_dir.join("authority-1");
    let fallback_dir = launch_dir.join("fallback-1");
    assert!(fallback_dir.is_dir());
    assert!(authority_dir.is_dir());
    assert_ne!(authority_dir, fallback_dir);
    assert_eq!(
        map.get("launch_dir").map(String::as_str),
        Some(launch_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        map.get("last_authority_runtime_dir").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        map.get("fallback_runtime_dir").map(String::as_str),
        Some(fallback_dir.to_string_lossy().as_ref())
    );
    assert!(launch_dir.join("authority-1.log").is_file());
    assert!(launch_dir.join("fallback-1.log").is_file());
    assert_eq!(
        launch_dirs(root.path()).len(),
        1,
        "one unique per-launch namespace"
    );
    for dir in [&launch_dir, &authority_dir, &fallback_dir] {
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
        Some(stale_runtime_s.as_str()),
        "user XDG_RUNTIME_DIR must be preserved for applications/services"
    );
    assert!(
        !proof.contains_key("WAYLAND_DISPLAY"),
        "native fallback compositor role must not inherit WAYLAND_DISPLAY: {raw_proof}"
    );
    assert!(
        !fallback_dir.join("wayland-0").exists(),
        "fallback role must not point at a private Pikes wayland socket"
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
        stale_runtime.join("wayland-99").exists()
            && !fallback_dir.join("wayland-99").exists()
            && !authority_dir.join("wayland-99").exists(),
        "stale compositor socket stays outside the private per-launch namespace"
    );
    assert!(
        !stale_runtime.join("pikes").exists(),
        "production policy must not create deterministic runtime subdirs in the user runtime dir"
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
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("env_policy").map(String::as_str),
        Some("production")
    );
    let launch_dir = only_launch_dir(root.path());
    let authority_dir = launch_dir.join("authority-1");
    assert_eq!(
        map.get("last_authority_runtime_dir").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    for dir in [&launch_dir, &authority_dir] {
        let mode = fs::metadata(dir).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "{} must be private 0700", dir.display());
    }
    let (proof, raw_proof) = proof_map(&proof_dir.join("authority-ran.txt"));
    assert_eq!(
        proof.get("runtime_dir").map(String::as_str),
        Some(authority_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        proof.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(runtime_s.as_str()),
        "user XDG_RUNTIME_DIR must be preserved (not replaced by the private dir)"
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
        Some(authority_dir.join("wayland-0").to_string_lossy().as_ref())
    );
    assert_eq!(proof.get("cwd").map(String::as_str), Some(home_s.as_str()));
    assert!(!runtime_base.join("pikes").exists());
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
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("env_policy").map(String::as_str),
        Some("isolated_test_fixture")
    );
    let launch_dir = only_launch_dir(root.path());
    let run_dir = launch_dir.join("authority-1");
    let home_dir = launch_dir.join("home-authority-1");
    let (proof, raw_proof) = proof_map(&proof_dir.join("authority-ran.txt"));
    assert_eq!(
        proof.get("runtime_dir").map(String::as_str),
        Some(run_dir.to_string_lossy().as_ref())
    );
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
    let map = read_receipt(root.path());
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
    assert!(!launch_path(root.path(), "fallback-1").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
    assert!(!launch_path(root.path(), "authority-2").exists());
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
    let map = read_receipt(root.path());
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
    assert!(!launch_path(root.path(), "fallback-1").exists());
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
    let map = read_receipt(root.path());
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
    assert!(!launch_path(root.path(), "fallback-2").exists());
}

fn fake_launch_dir(root: &Path, name: &str, marker: Option<&str>, mode: u32) -> PathBuf {
    let dir = root.join(name);
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .expect("create fake launch dir");
    fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).expect("fake launch dir mode");
    if let Some(content) = marker {
        let file = dir.join("supervisor-retired.txt");
        fs::write(&file, content).expect("write fake retired marker");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).expect("fake marker mode");
    }
    dir
}

fn marker_retired_dirs(root: &Path) -> Vec<PathBuf> {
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

#[test]
fn early_exit_fallback_requires_positive_unreleased_pre_admission_proof() {
    for mode in [
        "authority-pre-admission-exit-listener",
        "authority-pre-admission-exit-admit-marker",
        "authority-pre-admission-exit-admitted-marker",
        "authority-pre-admission-exit-malformed-gate",
    ] {
        let root = Root::new(mode);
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
        add_flag(&mut args, "--authority-arg", mode);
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
        let status = wait_exit(&mut child, Duration::from_secs(10));
        assert_eq!(
            status.code(),
            Some(i32::from(EXIT_AUTH_REQUIRED)),
            "contradictory pre-admission evidence must fail closed for {mode}"
        );
        let map = read_receipt(root.path());
        assert_eq!(
            map.get("outcome").map(String::as_str),
            Some("auth_required"),
            "{mode}"
        );
        assert_eq!(
            map.get("admission").map(String::as_str),
            Some("ambiguous"),
            "{mode}"
        );
        assert_eq!(
            map.get("last_auth_reason").map(String::as_str),
            Some("admission_ambiguous"),
            "{mode}"
        );
        assert_eq!(
            map.get("startup_fallback_proof").map(String::as_str),
            Some("none"),
            "{mode}"
        );
        assert_eq!(
            map.get("fallback_used").map(String::as_str),
            Some("0"),
            "{mode}"
        );
        assert!(
            !launch_path(root.path(), "fallback-1").exists(),
            "{mode}: contradictory early exit must not launch fallback"
        );
        assert!(!proof_dir.join("fallback-ran.txt").exists(), "{mode}");
    }
}

#[test]
fn delayed_pre_admission_exit_without_control_endpoint_never_releases_gate() {
    let root = Root::new("early-exit-delayed");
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
    add_flag(
        &mut args,
        "--authority-arg",
        "authority-pre-admission-exit-delayed",
    );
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
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_OK)));
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("fallback_exited_clean")
    );
    assert_eq!(
        map.get("admission").map(String::as_str),
        Some("pre_admission")
    );
    assert_eq!(
        map.get("startup_fallback_proof").map(String::as_str),
        Some("pre_admission_unreleased")
    );
    assert_eq!(map.get("session_begun").map(String::as_str), Some("0"));
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("1"));
    let gate = only_launch_dir(root.path()).join("authority-1/gate");
    assert!(gate.join("pre_admission").is_file());
    assert!(!gate.join("admit").exists(), "gate must never be released");
    assert!(!gate.join("admitted").exists());
    assert!(proof_dir.join("fallback-ran.txt").is_file());
}

#[test]
fn retired_launch_dirs_have_bounded_retention_and_preserve_active_unproven_unrelated() {
    let root = Root::new("retention");
    let retired_names: Vec<String> = (1..=12).map(|i| format!("l-{i:012x}")).collect();
    for name in &retired_names {
        fake_launch_dir(root.path(), name, Some("retirement=proven\n"), 0o700);
        thread::sleep(Duration::from_millis(5));
    }
    let active = fake_launch_dir(root.path(), "l-0000000000a1", None, 0o700);
    let unproven = fake_launch_dir(
        root.path(),
        "l-0000000000b1",
        Some("retirement=unproven\n"),
        0o700,
    );
    let wrong_mode = fake_launch_dir(
        root.path(),
        "l-0000000000c1",
        Some("retirement=proven\n"),
        0o755,
    );
    let unrelated = root.path().join("authority-1");
    fs::create_dir_all(&unrelated).expect("unrelated dir");
    fs::write(unrelated.join("keep"), "keep").expect("unrelated file");
    let outside = root.path().join("outside-target");
    fs::create_dir_all(&outside).expect("outside target");
    fs::write(outside.join("keep"), "keep").expect("outside file");
    let symlink = root.path().join("l-0000000000d1");
    std::os::unix::fs::symlink(&outside, &symlink).expect("symlink candidate");
    fs::write(root.path().join("stale.txt"), "keep").expect("unrelated file");

    let mut args = isolated_args();
    add_flag(&mut args, "--authority", "/bin/false");
    let mut child = spawn_supervisor(root.path(), &args, &[], &[]);
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));

    // Keep the current retired dir plus the 7 newest synthetic retired dirs.
    assert_eq!(marker_retired_dirs(root.path()).len(), 8);
    for name in &retired_names[..5] {
        assert!(
            !root.path().join(name).exists(),
            "oldest retired dir {name} should be pruned"
        );
    }
    for name in &retired_names[5..] {
        assert!(
            root.path().join(name).is_dir(),
            "newest retired dir {name} must be retained"
        );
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
    assert_eq!(
        fs::read_to_string(root.path().join("stale.txt")).expect("stale"),
        "keep"
    );

    // Repeated/concurrent launches stay bounded and never touch unproven or
    // unrelated entries.
    let concurrent = Root::new("retention-concurrent");
    let concurrent_names: Vec<String> = (1..=12).map(|i| format!("l-{i:012x}")).collect();
    for name in &concurrent_names {
        fake_launch_dir(concurrent.path(), name, Some("retirement=proven\n"), 0o700);
        thread::sleep(Duration::from_millis(5));
    }
    let c_active = fake_launch_dir(concurrent.path(), "l-0000000000a1", None, 0o700);
    let c_unproven = fake_launch_dir(
        concurrent.path(),
        "l-0000000000b1",
        Some("retirement=unproven\n"),
        0o700,
    );
    let c_unrelated = concurrent.path().join("authority-1");
    fs::create_dir_all(&c_unrelated).expect("unrelated dir");
    let mut children = Vec::new();
    for _ in 0..3 {
        let mut args = isolated_args();
        add_flag(&mut args, "--authority", "/bin/false");
        children.push(spawn_supervisor(concurrent.path(), &args, &[], &[]));
    }
    for child in &mut children {
        let status = wait_exit(child, Duration::from_secs(10));
        assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    }
    assert!(marker_retired_dirs(concurrent.path()).len() <= 8);
    assert!(c_active.is_dir() && c_unproven.is_dir() && c_unrelated.is_dir());
    // One more sequential launch still stays bounded.
    let mut args = isolated_args();
    add_flag(&mut args, "--authority", "/bin/false");
    let mut child = spawn_supervisor(concurrent.path(), &args, &[], &[]);
    assert_eq!(
        wait_exit(&mut child, Duration::from_secs(10)).code(),
        Some(i32::from(EXIT_AUTH_REQUIRED))
    );
    assert!(marker_retired_dirs(concurrent.path()).len() <= 8);
    assert!(c_active.is_dir() && c_unproven.is_dir() && c_unrelated.is_dir());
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
    let map = read_receipt(root.path());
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
    let stream = UnixStream::connect(launch_path(root.path(), "authority-1").join("wayland-0"))
        .expect("admitted wayland listener accepts connection");
    drop(stream);
    let pid = read_pid_file(root.path(), "authority-1");
    kill_process(Pid::from_raw(pid as i32).expect("pid"), Signal::KILL).expect("kill authority");
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let map = read_receipt(root.path());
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
    assert!(!launch_path(root.path(), "fallback-1").exists());
    assert!(!launch_path(root.path(), "authority-2").exists());
    assert!(!proof_dir.join("fallback-ran.txt").exists());
}

#[test]
fn repeated_and_concurrent_production_launches_use_unique_private_namespaces() {
    let root = Root::new("launch-unique");
    let home = root.path().join("user-home");
    let user_runtime = root.path().join("user-runtime");
    fs::create_dir_all(&home).expect("user home");
    fs::create_dir_all(&user_runtime).expect("user runtime dir");
    fs::write(user_runtime.join("existing-service.sock"), "")
        .expect("pre-existing user session service");
    let home_s = home.to_string_lossy().into_owned();
    let runtime_s = user_runtime.to_string_lossy().into_owned();
    let mut args = base_args();
    add_flag(&mut args, "--authority", "/bin/false");
    let mut first = spawn_supervisor(
        root.path(),
        &args,
        &[("HOME", &home_s), ("XDG_RUNTIME_DIR", &runtime_s)],
        &[],
    );
    let mut second = spawn_supervisor(
        root.path(),
        &args,
        &[("HOME", &home_s), ("XDG_RUNTIME_DIR", &runtime_s)],
        &[],
    );
    for child in [&mut first, &mut second] {
        let status = wait_exit(child, Duration::from_secs(10));
        assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    }
    let dirs = launch_dirs(root.path());
    assert_eq!(dirs.len(), 2, "concurrent launches must get distinct dirs");
    let mut launch_receipts = Vec::new();
    let mut authority_dirs = Vec::new();
    for dir in &dirs {
        let mode = fs::metadata(dir).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o700, "{} must be private 0700", dir.display());
        assert!(dir.join("authority-1.log").is_file());
        assert!(dir.join("authority-1.pid").is_file());
        let authority = dir.join("authority-1");
        assert!(authority.is_dir());
        let map = parse_receipt(
            &fs::read_to_string(dir.join("supervisor-receipt.txt")).expect("receipt"),
        );
        launch_receipts.push(map.get("launch_dir").cloned().unwrap_or_default());
        authority_dirs.push(
            map.get("last_authority_runtime_dir")
                .cloned()
                .unwrap_or_default(),
        );
    }
    assert_eq!(launch_receipts.len(), 2);
    assert_ne!(launch_receipts[0], launch_receipts[1]);
    assert_ne!(authority_dirs[0], authority_dirs[1]);
    assert!(!launch_receipts[0].is_empty() && !authority_dirs[0].is_empty());
    // A subsequent launch with the same runtime root and stale siblings present
    // gets another distinct private namespace.
    fs::create_dir_all(root.path().join("authority-1")).expect("stale dir");
    fs::write(root.path().join("stale.txt"), "keep").expect("stale file");
    let mut third = spawn_supervisor(
        root.path(),
        &args,
        &[("HOME", &home_s), ("XDG_RUNTIME_DIR", &runtime_s)],
        &[],
    );
    let status = wait_exit(&mut third, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    assert_eq!(launch_dirs(root.path()).len(), 3);
    assert!(root.path().join("authority-1").is_dir());
    assert_eq!(
        fs::read_to_string(root.path().join("stale.txt")).expect("stale file"),
        "keep"
    );
    // The user's real XDG_RUNTIME_DIR is preserved and never receives Pikes'
    // deterministic runtime subdirs; only the pre-existing service remains.
    assert!(!user_runtime.join("pikes").exists());
    assert!(user_runtime.join("existing-service.sock").exists());
}

#[test]
fn production_authority_exposes_absolute_wayland_display_and_preserves_user_runtime() {
    let root = Root::new("prod-wayland");
    let home = root.path().join("user-home");
    let user_runtime = root.path().join("user-runtime");
    fs::create_dir_all(&home).expect("user home");
    fs::create_dir_all(&user_runtime).expect("user runtime dir");
    let home_s = home.to_string_lossy().into_owned();
    let runtime_s = user_runtime.to_string_lossy().into_owned();
    let mut args = base_args();
    add_flag(&mut args, "--authority", env!("CARGO_BIN_EXE_pikes"));
    add_flag(&mut args, "--authority-arg", "session");
    add_flag(&mut args, "--authority-arg", "--runtime-dir");
    add_flag(&mut args, "--authority-arg", "{runtime-dir}");
    let mut child = spawn_supervisor(
        root.path(),
        &args,
        &[("HOME", &home_s), ("XDG_RUNTIME_DIR", &runtime_s)],
        &[],
    );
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
    let authority_dir = launch_path(root.path(), "authority-1");
    let pid = read_pid_file(root.path(), "authority-1");
    let environ = fs::read(format!("/proc/{pid}/environ")).expect("read authority environ");
    let env: BTreeMap<String, String> = environ
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let text = String::from_utf8_lossy(entry);
            let (key, value) = text.split_once('=')?;
            Some((key.to_string(), value.to_string()))
        })
        .collect();
    assert_eq!(
        env.get("XDG_RUNTIME_DIR").map(String::as_str),
        Some(runtime_s.as_str()),
        "the authority/applications keep the real user XDG_RUNTIME_DIR"
    );
    assert_eq!(env.get("HOME").map(String::as_str), Some(home_s.as_str()));
    let expected_display = authority_dir.join("wayland-0");
    assert_eq!(
        env.get("WAYLAND_DISPLAY").map(String::as_str),
        Some(expected_display.to_string_lossy().as_ref())
    );
    assert_ne!(authority_dir, user_runtime);
    assert_eq!(
        fs::metadata(&authority_dir)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let client = UnixStream::connect(&expected_display)
        .expect("absolute WAYLAND_DISPLAY must resolve to the live socket");
    drop(client);
    assert!(expected_display.exists());
    let response = ctl::ctl_request(&authority_dir, "quit").expect("ctl quit");
    assert!(response.starts_with("ok"), "ctl quit failed: {response}");
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_OK)));
    let map = read_receipt(root.path());
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("authority_exited_clean")
    );
    assert!(!launch_path(root.path(), "fallback-1").exists());
    assert!(!user_runtime.join("pikes").exists());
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
