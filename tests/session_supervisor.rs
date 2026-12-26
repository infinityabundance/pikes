//! Small default-suite integration tests for the separate session-supervisor
//! process: fail-closed trusted-authentication handoff and argv0 alias. These
//! never spawn a long-lived server; the executable process-supervision court
//! is `tests/session_fallback_court.rs` (`./lab/run session-fallback-court`).

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use pikes::supervisor::{parse_receipt, EXIT_AUTH_REQUIRED};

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

fn wait_exit(child: &mut Child, timeout: Duration) -> std::process::ExitStatus {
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

fn run_supervisor(root: &Path, args: &[&str]) -> std::process::ExitStatus {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pikes"));
    cmd.arg("session-supervisor")
        .arg("--runtime-root")
        .arg(root)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().expect("spawn pikes session-supervisor");
    wait_exit(&mut child, Duration::from_secs(10))
}

#[test]
fn startup_failure_before_status_is_fail_closed_auth_required() {
    let root = Root::new("startup");
    let receipt = root.path().join("supervisor-receipt.txt");
    let status = run_supervisor(
        root.path(),
        &[
            "--authority",
            "/bin/false",
            "--fallback",
            "/bin/true",
            "--probe-interval-ms",
            "20",
            "--authority-start-timeout-ms",
            "2000",
        ],
    );
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    let text = fs::read_to_string(&receipt).expect("read supervisor receipt");
    let map = parse_receipt(&text);
    assert_eq!(
        map.get("outcome").map(String::as_str),
        Some("auth_required")
    );
    assert_eq!(
        map.get("last_lock_state").map(String::as_str),
        Some("unknown")
    );
    assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
    assert_eq!(map.get("authority_attempts").map(String::as_str), Some("1"));
    assert!(
        text.contains("kind=auth_required") && text.contains("auth_reason=startup_uncertain"),
        "receipt must record fail-closed startup uncertainty: {text}"
    );
    assert!(
        !root.path().join("fallback-1").exists(),
        "fallback must not be launched for an unknown startup state"
    );
}

#[test]
fn spawn_failure_and_clean_exit_before_status_are_also_unknown() {
    for authority in ["/nonexistent/pikes-authority", "/bin/true"] {
        let root = Root::new("unknown");
        let receipt = root.path().join("supervisor-receipt.txt");
        let status = run_supervisor(
            root.path(),
            &[
                "--authority",
                authority,
                "--fallback",
                "/bin/true",
                "--probe-interval-ms",
                "20",
                "--authority-start-timeout-ms",
                "1000",
            ],
        );
        assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
        let text = fs::read_to_string(&receipt).expect("read receipt");
        let map = parse_receipt(&text);
        assert_eq!(
            map.get("outcome").map(String::as_str),
            Some("auth_required")
        );
        assert_eq!(map.get("fallback_used").map(String::as_str), Some("0"));
        assert_eq!(
            map.get("last_lock_state").map(String::as_str),
            Some("unknown")
        );
        assert!(!root.path().join("fallback-1").exists());
    }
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
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = cmd.spawn().expect("spawn pikes-session alias");
    let status = wait_exit(&mut child, Duration::from_secs(10));
    assert_eq!(status.code(), Some(i32::from(EXIT_AUTH_REQUIRED)));
    assert!(root.path().join("supervisor-receipt.txt").is_file());
}
