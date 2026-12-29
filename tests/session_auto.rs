//! Automatic `pikes session` runtime namespace creation and its interaction
//! with bounded unambiguous client discovery. Explicit `--runtime-dir` and
//! `PIKES_RUNTIME_DIR` behavior stays bounded and unchanged.

use std::fs;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use pikes::core::control::{parse_json, JsonValue};

const T: Duration = Duration::from_secs(10);
static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "pikes-session-auto-{name}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("create temp xdg");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("private temp xdg");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct SessionChild {
    child: Child,
}

impl SessionChild {
    fn spawn_auto(xdg: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_pikes"));
        command
            .args([
                "session",
                "--wm",
                "--worker-stall-ms",
                "1000",
                "--worker-retire-grace-ms",
                "3000",
            ])
            .env("XDG_RUNTIME_DIR", xdg)
            .env_remove("PIKES_RUNTIME_DIR")
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        Self {
            child: command.spawn().expect("spawn auto session"),
        }
    }

    fn spawn_with_env(runtime_dir: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_pikes"));
        command
            .args([
                "session",
                "--wm",
                "--worker-stall-ms",
                "1000",
                "--worker-retire-grace-ms",
                "3000",
            ])
            .env("PIKES_RUNTIME_DIR", runtime_dir)
            .env_remove("XDG_RUNTIME_DIR")
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        Self {
            child: command.spawn().expect("spawn env session"),
        }
    }

    fn wait_exit(&mut self, what: &str) {
        let deadline = Instant::now() + T;
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                assert!(status.success(), "{what}: session exit {status:?}");
                return;
            }
            assert!(Instant::now() < deadline, "{what}: session did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for SessionChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn run_with_xdg(xdg: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(args)
        .env("XDG_RUNTIME_DIR", xdg)
        .env_remove("PIKES_RUNTIME_DIR")
        .env("TERM", "xterm-256color")
        .output()
        .expect("run pikes with xdg")
}

fn run_with_runtime(runtime: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(args)
        .env("PIKES_RUNTIME_DIR", runtime)
        .env_remove("XDG_RUNTIME_DIR")
        .env("TERM", "xterm-256color")
        .output()
        .expect("run pikes with runtime")
}

fn session_dirs(xdg: &Path) -> Vec<PathBuf> {
    let root = xdg.join("pikes");
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn wait_for_sessions(xdg: &Path, count: usize) -> Vec<PathBuf> {
    let deadline = Instant::now() + T;
    loop {
        let dirs = session_dirs(xdg);
        if dirs.len() == count && dirs.iter().all(|dir| dir.join("ready").is_file()) {
            return dirs;
        }
        assert!(
            Instant::now() < deadline,
            "expected {count} ready sessions under {}, found {dirs:?}",
            xdg.join("pikes").display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("utf8 path")
}

fn parse_json_output(output: &Output) -> JsonValue {
    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_json(stdout.trim_end(), 64 * 1024).expect("valid JSON output")
}

#[test]
fn auto_session_creates_unique_private_namespace_and_cli_discovery_works() {
    let xdg = TempRoot::new("auto-single");
    let mut session = SessionChild::spawn_auto(xdg.path());
    let dirs = wait_for_sessions(xdg.path(), 1);
    let dir = dirs[0].clone();
    let name = dir.file_name().expect("dir name").to_string_lossy();
    assert!(name.starts_with("l-"), "unexpected namespace name {name}");
    let meta = fs::symlink_metadata(&dir).expect("session dir metadata");
    assert!(meta.is_dir() && !meta.file_type().is_symlink());
    assert_eq!(meta.permissions().mode() & 0o777, 0o700);
    let root_meta = fs::symlink_metadata(xdg.path().join("pikes")).expect("pikes root metadata");
    assert_eq!(root_meta.permissions().mode() & 0o777, 0o700);
    assert!(dir.join("ctl.sock").exists());

    let status = run_with_xdg(xdg.path(), &["status"]);
    assert!(
        status.status.success(),
        "auto-discovered status failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let plain = String::from_utf8_lossy(&status.stdout);
    assert!(plain.starts_with("status ok=true"), "{plain}");
    assert!(plain.contains("phase=running"), "{plain}");

    let inspect = run_with_xdg(xdg.path(), &["inspect", "workspace", "--json"]);
    assert!(
        inspect.status.success(),
        "auto-discovered inspect failed: {}",
        String::from_utf8_lossy(&inspect.stderr)
    );
    let value = parse_json_output(&inspect);
    assert_eq!(value.field("ok").and_then(JsonValue::as_bool), Some(true));
    assert_eq!(
        value.field("target").and_then(JsonValue::as_str),
        Some("workspace")
    );

    let watch = run_with_xdg(xdg.path(), &["watch", "--once", "--json"]);
    assert!(
        watch.status.success(),
        "auto-discovered watch failed: {}",
        String::from_utf8_lossy(&watch.stderr)
    );
    let value = parse_json_output(&watch);
    assert_eq!(value.field("op").and_then(JsonValue::as_str), Some("watch"));
    assert_eq!(
        value.field("phase").and_then(JsonValue::as_str),
        Some("running")
    );

    let quit = run_with_xdg(xdg.path(), &["ctl", "quit"]);
    assert!(
        quit.status.success(),
        "auto-discovered quit failed: {}",
        String::from_utf8_lossy(&quit.stderr)
    );
    session.wait_exit("auto session quit");
    assert!(
        !dir.exists(),
        "auto-created runtime namespace must be cleaned up on exit"
    );
    assert!(session_dirs(xdg.path()).is_empty());
}

#[test]
fn concurrent_auto_sessions_are_unique_and_discovery_rejects_ambiguity() {
    let xdg = TempRoot::new("auto-many");
    let mut first = SessionChild::spawn_auto(xdg.path());
    let dir_a = wait_for_sessions(xdg.path(), 1)[0].clone();
    let mut second = SessionChild::spawn_auto(xdg.path());
    let dirs = wait_for_sessions(xdg.path(), 2);
    let dir_b = dirs
        .iter()
        .find(|dir| **dir != dir_a)
        .expect("second unique namespace")
        .clone();
    assert_ne!(
        dir_a, dir_b,
        "concurrent sessions must not share a namespace"
    );

    let ambiguous = run_with_xdg(xdg.path(), &["status"]);
    assert_eq!(ambiguous.status.code(), Some(1));
    assert!(ambiguous.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&ambiguous.stderr);
    assert!(stderr.contains("2 live Pikes sessions"), "{stderr}");
    assert!(stderr.contains("ambiguous"), "{stderr}");
    assert!(stderr.contains("--runtime-dir DIR"), "{stderr}");

    for dir in [&dir_a, &dir_b] {
        let explicit = run_with_xdg(xdg.path(), &["status", "--runtime-dir", path_str(dir)]);
        assert!(
            explicit.status.success(),
            "explicit status {} failed: {}",
            dir.display(),
            String::from_utf8_lossy(&explicit.stderr)
        );
        let quit = run_with_xdg(xdg.path(), &["ctl", "--runtime-dir", path_str(dir), "quit"]);
        assert!(
            quit.status.success(),
            "explicit quit {} failed: {}",
            dir.display(),
            String::from_utf8_lossy(&quit.stderr)
        );
    }
    first.wait_exit("first auto session quit");
    second.wait_exit("second auto session quit");
    assert!(!dir_a.exists() && !dir_b.exists());
    assert!(session_dirs(xdg.path()).is_empty());
}

#[test]
fn session_uses_pikes_runtime_dir_env_without_auto_namespace() {
    let root = TempRoot::new("env-runtime");
    let runtime = root.path().join("named-runtime");
    let mut session = SessionChild::spawn_with_env(&runtime);
    let deadline = Instant::now() + T;
    while !runtime.join("ready").is_file() {
        assert!(Instant::now() < deadline, "env session not ready");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(fs::symlink_metadata(runtime.join("ctl.sock"))
        .expect("ctl socket metadata")
        .file_type()
        .is_socket());
    assert!(
        session_dirs(root.path()).is_empty(),
        "explicit env runtime must not create an auto namespace"
    );
    let status = run_with_runtime(&runtime, &["status"]);
    assert!(
        status.status.success(),
        "env status failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    let quit = run_with_runtime(&runtime, &["ctl", "quit"]);
    assert!(quit.status.success());
    session.wait_exit("env session quit");
    assert!(
        runtime.exists(),
        "explicitly selected runtime directory is user-managed"
    );
}

#[test]
fn automatic_session_creation_fails_closed_on_invalid_environment() {
    let no_xdg = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("session")
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("PIKES_RUNTIME_DIR")
        .output()
        .expect("run session without xdg");
    assert_eq!(no_xdg.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&no_xdg.stderr);
    assert!(stderr.contains("XDG_RUNTIME_DIR"), "{stderr}");
    assert!(stderr.contains("--runtime-dir DIR"), "{stderr}");

    let bad_env = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("session")
        .env("PIKES_RUNTIME_DIR", "relative/runtime")
        .env_remove("XDG_RUNTIME_DIR")
        .output()
        .expect("run session with invalid env");
    assert_eq!(bad_env.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&bad_env.stderr);
    assert!(stderr.contains("invalid PIKES_RUNTIME_DIR"), "{stderr}");
    assert!(stderr.contains("absolute"), "{stderr}");

    let public_xdg = TempRoot::new("public-xdg");
    fs::set_permissions(public_xdg.path(), fs::Permissions::from_mode(0o755)).expect("public xdg");
    let public = run_with_xdg(public_xdg.path(), &["session"]);
    assert_eq!(public.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&public.stderr);
    assert!(stderr.contains("private"), "{stderr}");
    assert!(!public_xdg.path().join("pikes").exists());

    let public_root = TempRoot::new("public-root");
    fs::create_dir_all(public_root.path().join("pikes")).expect("pikes root");
    fs::set_permissions(
        public_root.path().join("pikes"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("public root");
    let root = run_with_xdg(public_root.path(), &["session"]);
    assert_eq!(root.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&root.stderr);
    assert!(stderr.contains("private"), "{stderr}");
    assert!(session_dirs(public_root.path()).is_empty());
}
