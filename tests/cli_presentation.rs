//! Default-suite tests for the binary-only client presentation CLI (`pikes
//! status`): plain key=value machine output, client-derived JSON envelope,
//! terminal/colour precedence, help/error handling, lock visibility and worker
//! recovery visibility through a real bounded authority session.

mod common;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::{wait_until, LockFixtureClient, SessionProc, WmFixtureClient};
use pikes::core::control::{parse_json, ControlAction, ControlCommand, InspectTarget, JsonValue};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn status_command(runtime: Option<&Path>, extra: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pikes"));
    command.arg("status");
    if let Some(runtime) = runtime {
        command.arg("--runtime-dir").arg(runtime);
    }
    command.args(extra);
    command.env("TERM", "xterm-256color");
    command.env_remove("NO_COLOR");
    command
}

fn run_status_ok(runtime: &Path, extra: &[&str]) -> Output {
    let output = status_command(Some(runtime), extra)
        .output()
        .expect("run pikes status");
    assert!(
        output.status.success(),
        "status {extra:?} failed: stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn parse_plain_fields(stdout: &str) -> BTreeMap<String, String> {
    assert_eq!(
        stdout.lines().count(),
        1,
        "plain status must be one line: {stdout:?}"
    );
    stdout
        .split_whitespace()
        .filter_map(|token| {
            token
                .split_once('=')
                .map(|(key, value)| (key.to_string(), value.to_string()))
        })
        .collect()
}

fn success_fields(runtime: &Path, extra: &[&str]) -> BTreeMap<String, String> {
    let output = run_status_ok(runtime, extra);
    let stdout = stdout_of(&output);
    assert!(
        stdout.starts_with("status ok=true "),
        "plain status prefix missing: {stdout:?}"
    );
    assert!(
        !stdout.contains('\x1b'),
        "plain output contains ANSI escape: {stdout:?}"
    );
    assert!(stderr_of(&output).is_empty(), "unexpected stderr");
    parse_plain_fields(&stdout)
}

fn field<'a>(fields: &'a BTreeMap<String, String>, key: &str) -> &'a str {
    fields
        .get(key)
        .unwrap_or_else(|| panic!("missing status field {key}: {fields:?}"))
}

#[test]
fn status_plain_reports_live_session_fields() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let fields = success_fields(&sess.runtime_dir, &[]);
    assert_eq!(field(&fields, "health"), "operational");
    assert_eq!(field(&fields, "phase"), "running");
    assert_eq!(field(&fields, "workspace"), "1");
    assert_eq!(field(&fields, "wm_enabled"), "1");
    assert_eq!(field(&fields, "lock_phase"), "unlocked");
    assert_eq!(field(&fields, "locked"), "0");
    assert_eq!(field(&fields, "worker_epoch"), "1");
    assert_eq!(field(&fields, "presenter"), "worker");
    assert_eq!(field(&fields, "worker_presenter"), "software");
    assert!(fields.contains_key("presenter_preferred"));
    assert!(fields.contains_key("authority_session_id"));
    assert!(fields.contains_key("scene_generation"));
}

#[test]
fn status_json_matches_plain_and_is_clean_single_line() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let plain = success_fields(&sess.runtime_dir, &[]);
    let output = run_status_ok(&sess.runtime_dir, &["--json"]);
    let stdout = stdout_of(&output);
    assert!(!stdout.contains('\x1b'), "JSON must not contain ANSI");
    assert!(stdout.ends_with('\n'), "JSON must end with one newline");
    assert_eq!(
        stdout.trim_end().lines().count(),
        1,
        "JSON must be one compact line: {stdout:?}"
    );
    let value = parse_json(stdout.trim_end(), 64 * 1024).expect("valid status JSON");
    assert_eq!(value.field("ok").and_then(JsonValue::as_bool), Some(true));
    assert_eq!(
        value.field("op").and_then(JsonValue::as_str),
        Some("status")
    );
    assert_eq!(
        value.field("schema").and_then(JsonValue::as_str),
        Some("pikes-status/1")
    );
    assert_eq!(
        value.field("health").and_then(JsonValue::as_str),
        plain.get("health").map(String::as_str)
    );
    assert_eq!(
        value.field("phase").and_then(JsonValue::as_str),
        plain.get("phase").map(String::as_str)
    );
    assert_eq!(
        value.field("workspace").and_then(JsonValue::as_u64),
        plain
            .get("workspace")
            .and_then(|raw| raw.parse::<u64>().ok())
    );
    assert_eq!(
        value.field("worker_epoch").and_then(JsonValue::as_u64),
        plain
            .get("worker_epoch")
            .and_then(|raw| raw.parse::<u64>().ok())
    );
    assert_eq!(
        value.field("lock_phase").and_then(JsonValue::as_str),
        plain.get("lock_phase").map(String::as_str)
    );

    let forced_colour = run_status_ok(&sess.runtime_dir, &["--json", "--color", "always"]);
    assert!(
        !stdout_of(&forced_colour).contains('\x1b'),
        "--json must stay decoration-free even with --color always"
    );
}

#[test]
fn status_colour_precedence_and_no_animation() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let always = stdout_of(&run_status_ok(&sess.runtime_dir, &["--color", "always"]));
    assert!(
        always.contains("\x1b["),
        "--color always must force ANSI even when piped: {always:?}"
    );
    assert!(always.contains("PIKES"));

    let never = stdout_of(&run_status_ok(&sess.runtime_dir, &["--color", "never"]));
    assert!(
        !never.contains('\x1b'),
        "--color never must not emit ANSI: {never:?}"
    );

    let no_color = status_command(Some(&sess.runtime_dir), &[])
        .env("NO_COLOR", "1")
        .output()
        .expect("run status with NO_COLOR");
    assert!(no_color.status.success());
    let no_color_stdout = stdout_of(&no_color);
    assert!(!no_color_stdout.contains('\x1b'));
    assert!(no_color_stdout.starts_with("status ok=true "));

    let no_color_always = status_command(Some(&sess.runtime_dir), &["--color", "always"])
        .env("NO_COLOR", "1")
        .output()
        .expect("run status --color always with NO_COLOR");
    assert!(no_color_always.status.success());
    assert!(
        stdout_of(&no_color_always).contains("\x1b["),
        "explicit --color always takes precedence over NO_COLOR"
    );

    let dumb_default = status_command(Some(&sess.runtime_dir), &[])
        .env("TERM", "dumb")
        .output()
        .expect("run status with TERM=dumb");
    assert!(dumb_default.status.success());
    let dumb_stdout = stdout_of(&dumb_default);
    assert!(!dumb_stdout.contains('\x1b'));
    assert!(dumb_stdout.starts_with("status ok=true "));

    let dumb_always = status_command(Some(&sess.runtime_dir), &["--color", "always"])
        .env("TERM", "dumb")
        .output()
        .expect("run status --color always with TERM=dumb");
    assert!(dumb_always.status.success());
    assert!(
        stdout_of(&dumb_always).contains("\x1b["),
        "explicit --color always takes precedence over TERM=dumb"
    );

    let no_animation = run_status_ok(&sess.runtime_dir, &["--no-animation"]);
    assert!(!stdout_of(&no_animation).contains('\x1b'));
    let no_animation_always =
        run_status_ok(&sess.runtime_dir, &["--no-animation", "--color", "always"]);
    assert!(stdout_of(&no_animation_always).contains("\x1b["));
}

#[test]
fn status_help_and_errors_are_clear_and_non_panicking() {
    let help = status_command(None, &["--help"])
        .output()
        .expect("run status --help");
    assert!(help.status.success());
    let help_stdout = stdout_of(&help);
    assert!(help_stdout.contains("usage: pikes status"));
    assert!(help_stdout.contains("--color auto|always|never"));
    assert!(stderr_of(&help).is_empty());

    let short_help = status_command(None, &["-h"])
        .output()
        .expect("run status -h");
    assert!(short_help.status.success());
    assert!(stdout_of(&short_help).contains("usage: pikes status"));

    let unknown = status_command(None, &["--bogus"])
        .output()
        .expect("run status --bogus");
    assert_eq!(unknown.status.code(), Some(1));
    assert!(stderr_of(&unknown).contains("unknown argument: --bogus"));
    assert!(stdout_of(&unknown).is_empty());
    assert!(!stderr_of(&unknown).contains("panicked"));

    let missing_runtime = status_command(None, &[])
        .output()
        .expect("run status without runtime dir");
    assert_eq!(missing_runtime.status.code(), Some(1));
    assert!(stderr_of(&missing_runtime).contains("--runtime-dir"));
    assert!(stdout_of(&missing_runtime).is_empty());
    assert!(!stderr_of(&missing_runtime).contains("panicked"));

    let missing_dir =
        std::env::temp_dir().join(format!("pikes-cli-missing-runtime-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&missing_dir);
    let bad_runtime = status_command(Some(&missing_dir), &[])
        .output()
        .expect("run status with missing runtime dir");
    assert_eq!(bad_runtime.status.code(), Some(1));
    assert!(stderr_of(&bad_runtime).contains("status failed"));
    assert!(stdout_of(&bad_runtime).is_empty());
    assert!(!stderr_of(&bad_runtime).contains("panicked"));

    let positional = status_command(None, &["extra"])
        .output()
        .expect("run status with positional");
    assert_eq!(positional.status.code(), Some(1));
    assert!(stderr_of(&positional).contains("unexpected positional argument: extra"));
    assert!(stdout_of(&positional).is_empty());
    assert!(!stderr_of(&positional).contains("panicked"));

    let duplicate = status_command(None, &["--json", "--json"])
        .output()
        .expect("run status with duplicate flag");
    assert_eq!(duplicate.status.code(), Some(1));
    assert!(stderr_of(&duplicate).contains("duplicate flag: --json"));
    assert!(stdout_of(&duplicate).is_empty());
    assert!(!stderr_of(&duplicate).contains("panicked"));
}

#[test]
fn status_reports_lock_and_unlock_without_state_regression() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.cli-lock");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    sess.wait_status(
        |status| {
            status
                .get("scene_generation")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
                >= 1
        },
        T,
        "committed scene",
    );
    let before = success_fields(&sess.runtime_dir, &[]);
    assert_eq!(field(&before, "health"), "operational");
    assert_eq!(field(&before, "phase"), "running");
    assert_eq!(field(&before, "lock_phase"), "unlocked");
    assert_eq!(field(&before, "locked"), "0");
    let authority_session = field(&before, "authority_session_id").to_string();
    let workspace = field(&before, "workspace").to_string();
    let wm_windows = field(&before, "wm_windows").to_string();
    let worker_epoch = field(&before, "worker_epoch").to_string();
    let layout_before = field(&before, "layout_generation")
        .parse::<u64>()
        .expect("layout generation");
    let scene_before = field(&before, "scene_generation")
        .parse::<u64>()
        .expect("scene generation");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |status| {
            status.get("lock_phase").map(String::as_str) == Some("locked")
                && status.get("locked").map(String::as_str) == Some("1")
        },
        T,
        "session locked",
    );

    let locked = success_fields(&sess.runtime_dir, &[]);
    assert_eq!(field(&locked, "health"), "locked");
    assert_eq!(field(&locked, "lock_phase"), "locked");
    assert_eq!(field(&locked, "locked"), "1");
    assert!(
        matches!(
            field(&locked, "presentation_confirmation_level"),
            "unavailable" | "accepted" | "worker_confirmed" | "parent_acknowledged"
        ),
        "unexpected confirmation level: {:?}",
        field(&locked, "presentation_confirmation_level")
    );
    for key in [
        "presentation_worker_confirmed",
        "presentation_parent_acknowledged",
        "presentation_physical_presentation_confirmed",
    ] {
        let value = field(&locked, key);
        assert!(
            value == "0" || value == "1",
            "invalid {key}={value} while locked"
        );
    }
    assert_eq!(
        field(&locked, "presentation_physical_presentation_confirmed"),
        "0"
    );

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |status| {
            status.get("lock_phase").map(String::as_str) == Some("unlocked")
                && status.get("locked").map(String::as_str) == Some("0")
        },
        T,
        "session unlocked",
    );
    let after = success_fields(&sess.runtime_dir, &[]);
    assert_eq!(field(&after, "health"), "operational");
    assert_eq!(field(&after, "phase"), "running");
    assert_eq!(field(&after, "lock_phase"), "unlocked");
    assert_eq!(field(&after, "locked"), "0");
    assert_eq!(
        field(&after, "authority_session_id"),
        authority_session.as_str()
    );
    assert_eq!(field(&after, "workspace"), workspace.as_str());
    assert_eq!(field(&after, "wm_windows"), wm_windows.as_str());
    assert_eq!(field(&after, "worker_epoch"), worker_epoch.as_str());
    assert!(
        field(&after, "layout_generation")
            .parse::<u64>()
            .expect("layout generation after unlock")
            >= layout_before
    );
    assert!(
        field(&after, "scene_generation")
            .parse::<u64>()
            .expect("scene generation after unlock")
            >= scene_before
    );
    assert_eq!(
        sess.status().get("lock_phase").map(String::as_str),
        Some("unlocked")
    );
}

#[test]
fn status_reports_worker_recovery_epoch_and_restarts() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.cli-recovery");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    sess.wait_status(
        |status| {
            status
                .get("scene_generation")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
                >= 1
        },
        T,
        "committed scene",
    );
    let before = success_fields(&sess.runtime_dir, &[]);
    assert_eq!(field(&before, "worker_epoch"), "1");
    let restarts_before = field(&before, "restarts")
        .parse::<u64>()
        .expect("restarts before");
    let scene_before = field(&before, "scene_generation")
        .parse::<u64>()
        .expect("scene generation before");

    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);

    let after = success_fields(&sess.runtime_dir, &[]);
    assert_eq!(field(&after, "worker_epoch"), "2");
    assert_eq!(field(&after, "phase"), "running");
    assert_eq!(field(&after, "health"), "operational");
    assert_eq!(field(&after, "presenter"), "worker");
    assert_eq!(field(&after, "worker_presenter"), "software");
    assert_eq!(field(&after, "workspace"), "1");
    assert_eq!(field(&after, "wm_enabled"), "1");
    assert_eq!(field(&after, "lock_phase"), "unlocked");
    assert_eq!(field(&after, "locked"), "0");
    let restarts_after = field(&after, "restarts")
        .parse::<u64>()
        .expect("restarts after");
    assert!(
        restarts_after >= 1 && restarts_after > restarts_before,
        "restarts {restarts_before} -> {restarts_after}"
    );
    assert!(
        field(&after, "scene_generation")
            .parse::<u64>()
            .expect("scene generation after")
            >= scene_before
    );
}

static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);

struct TempPath(PathBuf);

impl TempPath {
    fn new(name: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "pikes-cli-{name}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        )))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct ChildProc {
    child: Child,
}

impl ChildProc {
    fn spawn_to_file(mut command: Command, path: &Path) -> Self {
        let file = File::create(path).expect("create child stdout file");
        command.stdout(Stdio::from(file));
        command.stderr(Stdio::piped());
        command.stdin(Stdio::null());
        Self {
            child: command.spawn().expect("spawn pikes child"),
        }
    }

    fn wait_exit(&mut self, timeout: Duration) -> std::process::ExitStatus {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for pikes child exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn stderr_text(&mut self) -> String {
        let mut text = String::new();
        if let Some(mut pipe) = self.child.stderr.take() {
            let _ = pipe.read_to_string(&mut text);
        }
        text
    }
}

impl Drop for ChildProc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "pikes-cli-{name}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("private temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn session_dir(&self, id: &str, mode: u32) -> PathBuf {
        let dir = self.0.join("pikes").join(id);
        std::fs::create_dir_all(&dir).expect("create mock session dir");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode))
            .expect("set mock session mode");
        dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MOCK_STATUS_RESPONSE: &str = "ok\nphase=running\npresenter=worker\nworker_presenter=software\npresenter_preferred=software\nepoch=3\nworkspace=7\nworkspace_count=10\nwm_enabled=1\nwm_windows=2\nlock_phase=unlocked\nlocked=0\nrestarts=0\nrestoring=0\nlayout_generation=4\nscene_generation=5\nscene_acked_generation=5\n";

struct MockStatusServer {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MockStatusServer {
    fn start(dir: &Path) -> Self {
        let socket = dir.join("ctl.sock");
        let listener = UnixListener::bind(&socket).expect("bind mock ctl.sock");
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                if thread_stop.load(Ordering::SeqCst) {
                    break;
                }
                let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                let mut buf = [0u8; 256];
                let mut count = 0usize;
                loop {
                    match stream.read(&mut buf[count..]) {
                        Ok(0) => break,
                        Ok(read) => {
                            count += read;
                            if buf[..count].contains(&b'\n') || count == buf.len() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                if buf[..count].starts_with(b"status") {
                    let _ = stream.write_all(MOCK_STATUS_RESPONSE.as_bytes());
                    let _ = stream.flush();
                }
                let _ = stream.shutdown(Shutdown::Write);
            }
        });
        Self {
            socket,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for MockStatusServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.socket);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run_raw_pikes(args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pikes"));
    command.args(args);
    command.env("TERM", "xterm-256color");
    command.env_remove("NO_COLOR");
    command.output().expect("run pikes")
}

fn env_pikes(
    name: &str,
    runtime: Option<&Path>,
    extra: &[&str],
    xdg: Option<&Path>,
    pikes_env: Option<&str>,
) -> Command {
    let mut command = pikes_command(name, runtime, extra);
    match xdg {
        Some(path) => {
            command.env("XDG_RUNTIME_DIR", path);
        }
        None => {
            command.env_remove("XDG_RUNTIME_DIR");
        }
    }
    match pikes_env {
        Some(value) => {
            command.env("PIKES_RUNTIME_DIR", value);
        }
        None => {
            command.env_remove("PIKES_RUNTIME_DIR");
        }
    }
    command
}

fn pikes_command(name: &str, runtime: Option<&Path>, extra: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pikes"));
    command.arg(name);
    if let Some(runtime) = runtime {
        command.arg("--runtime-dir").arg(runtime);
    }
    command.args(extra);
    command.env("TERM", "xterm-256color");
    command.env_remove("NO_COLOR");
    command
}

fn run_pikes(name: &str, runtime: Option<&Path>, extra: &[&str]) -> Output {
    pikes_command(name, runtime, extra)
        .output()
        .expect("run pikes")
}

fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn parse_json_line(stdout: &str) -> JsonValue {
    assert!(
        !stdout.contains('\x1b'),
        "JSON output must not contain ANSI: {stdout:?}"
    );
    assert_eq!(
        stdout.trim_end().lines().count(),
        1,
        "JSON output must be one line: {stdout:?}"
    );
    parse_json(stdout.trim_end(), 64 * 1024).expect("valid JSON line")
}

fn json_u64(value: &JsonValue, key: &str) -> u64 {
    value
        .field(key)
        .and_then(JsonValue::as_u64)
        .unwrap_or_else(|| panic!("missing numeric JSON field {key}: {value:?}"))
}

fn json_str(value: &JsonValue, key: &str) -> String {
    value
        .field(key)
        .and_then(JsonValue::as_str)
        .unwrap_or_else(|| panic!("missing string JSON field {key}: {value:?}"))
        .to_string()
}

fn first_window(workspace: &JsonValue) -> &JsonValue {
    workspace
        .field("windows")
        .and_then(JsonValue::as_array)
        .and_then(|windows| windows.first())
        .unwrap_or_else(|| panic!("no window entry in workspace inspect: {workspace:?}"))
}

fn wait_quiet_session(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |status| {
            status.get("phase").map(String::as_str) == Some("running")
                && status.get("restoring").map(String::as_str) == Some("0")
                && status.get("in_flight").map(String::as_str) == Some("0")
                && status.get("pending_callbacks").map(String::as_str) == Some("0")
        },
        T,
        what,
    );
    wait_until(
        || {
            let scene = sess.control_cmd(&ControlCommand::Inspect {
                target: InspectTarget::Scene,
            });
            json_u64(&scene, "scene_acked_generation") >= json_u64(&scene, "scene_generation")
        },
        T,
        "scene ack watermark",
    )
    .unwrap_or_else(|error| panic!("{what}: {error}"));
}

fn apply_action(sess: &SessionProc, action: ControlAction, workspace: &JsonValue) -> JsonValue {
    let response = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: json_u64(workspace, "layout_generation"),
        expected_session_id: json_str(workspace, "authority_session_id"),
    });
    assert!(
        response.field("ok").and_then(JsonValue::as_bool) == Some(true),
        "apply failed: {response:?}"
    );
    response
}

#[test]
fn wait_help_errors_and_duration_validation() {
    let help = run_pikes("wait", None, &["--help"]);
    assert!(help.status.success());
    let help_stdout = stdout_of(&help);
    assert!(help_stdout.contains("usage: pikes wait"));
    assert!(help_stdout.contains("--for worker-confirmed --transaction TXN"));
    assert!(stderr_of(&help).is_empty());
    let short = run_pikes("wait", None, &["-h"]);
    assert!(short.status.success());
    assert!(stdout_of(&short).contains("usage: pikes wait"));

    let missing_runtime = run_pikes("wait", None, &["--for", "locked"]);
    assert_eq!(missing_runtime.status.code(), Some(1));
    assert!(stderr_of(&missing_runtime).contains("--runtime-dir DIR required"));
    assert!(stdout_of(&missing_runtime).is_empty());

    let missing_condition = run_pikes("wait", Some(Path::new("/tmp/pikes-wait-missing")), &[]);
    assert_eq!(missing_condition.status.code(), Some(1));
    assert!(stderr_of(&missing_condition).contains("--for CONDITION required"));
    assert!(stdout_of(&missing_condition).is_empty());

    for (extra, needle) in [
        (&["--for", "bogus"][..], "invalid --for"),
        (
            &["--for", "worker-confirmed"][..],
            "--transaction TXN required",
        ),
        (
            &["--for", "worker-confirmed", "--transaction", "0"][..],
            "invalid --transaction",
        ),
        (
            &[
                "--for",
                "worker-confirmed",
                "--transaction",
                "1",
                "--epoch",
                "2",
            ][..],
            "accepts only --transaction",
        ),
        (
            &["--for", "renderer-running", "--epoch", "0"][..],
            "invalid --epoch",
        ),
        (
            &["--for", "locked", "--transaction", "1"][..],
            "accepts no condition flags",
        ),
        (
            &["--for", "content-changed", "--window", "1"][..],
            "--after GEN required",
        ),
        (
            &["--for", "locked", "--timeout", "0ms"][..],
            "invalid --timeout",
        ),
        (
            &["--for", "locked", "--timeout", "301s"][..],
            "exceeds maximum 300000ms",
        ),
        (
            &["--for", "locked", "--timeout", "1h"][..],
            "invalid --timeout",
        ),
        (
            &["--for", "locked", "--for", "locked"][..],
            "duplicate flag: --for",
        ),
        (
            &["--for", "locked", "--bogus"][..],
            "unknown argument: --bogus",
        ),
        (
            &["--for", "locked", "extra"][..],
            "unexpected positional argument: extra",
        ),
    ] {
        let output = run_pikes("wait", Some(Path::new("/tmp/pikes-wait-missing")), extra);
        assert_eq!(output.status.code(), Some(1), "args {extra:?}");
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains(needle),
            "args {extra:?}: stderr {stderr:?} missing {needle:?}"
        );
        assert!(stdout_of(&output).is_empty(), "args {extra:?} wrote stdout");
        assert!(!stderr.contains("panicked"));
    }

    let missing_dir = TempPath::new("wait-missing");
    let transport = run_pikes(
        "wait",
        Some(missing_dir.path()),
        &["--for", "locked", "--timeout", "1s"],
    );
    assert_eq!(transport.status.code(), Some(1));
    let stderr = stderr_of(&transport);
    assert!(stderr.contains("wait failed"));
    assert!(!stderr.contains("panicked"));
    assert!(stdout_of(&transport).is_empty());
}

#[test]
fn wait_renderer_lock_and_unlock_conditions() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let renderer = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "renderer-running",
            "--epoch",
            "1",
            "--timeout",
            "2s",
        ],
    );
    assert_eq!(
        renderer.status.code(),
        Some(0),
        "stderr={}",
        stderr_of(&renderer)
    );
    let fields = parse_plain_fields(&stdout_of(&renderer));
    assert_eq!(field(&fields, "ok"), "true");
    assert_eq!(field(&fields, "outcome"), "renderer-running");
    assert_eq!(field(&fields, "worker_phase"), "running");
    assert_eq!(field(&fields, "worker_epoch"), "1");
    assert_eq!(field(&fields, "worker_presenter"), "software");
    assert!(fields.contains_key("elapsed_ms"));
    assert!(stderr_of(&renderer).is_empty());

    let renderer_json = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "renderer-running",
            "--epoch",
            "1",
            "--json",
            "--color",
            "always",
            "--timeout",
            "2s",
        ],
    );
    assert_eq!(renderer_json.status.code(), Some(0));
    let parsed = parse_json_line(&stdout_of(&renderer_json));
    assert_eq!(parsed.field("ok").and_then(JsonValue::as_bool), Some(true));
    assert_eq!(parsed.field("op").and_then(JsonValue::as_str), Some("wait"));
    assert_eq!(
        parsed.field("schema").and_then(JsonValue::as_str),
        Some("pikes-wait/1")
    );
    assert_eq!(
        parsed.field("outcome").and_then(JsonValue::as_str),
        Some("renderer-running")
    );
    assert_eq!(
        parsed.field("worker_phase").and_then(JsonValue::as_str),
        Some("running")
    );
    assert_eq!(json_u64(&parsed, "worker_epoch"), 1);
    assert!(parsed
        .field("elapsed_ms")
        .and_then(JsonValue::as_u64)
        .is_some());

    let timeout = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &["--for", "locked", "--timeout", "100ms"],
    );
    assert_eq!(
        timeout.status.code(),
        Some(124),
        "stderr={}",
        stderr_of(&timeout)
    );
    let timeout_fields = parse_plain_fields(&stdout_of(&timeout));
    assert_eq!(field(&timeout_fields, "ok"), "false");
    assert_eq!(field(&timeout_fields, "outcome"), "timeout");
    assert_eq!(field(&timeout_fields, "lock_phase"), "unlocked");
    assert_eq!(field(&timeout_fields, "locked"), "0");
    assert_eq!(field(&timeout_fields, "reason"), "deadline");
    assert!(timeout_fields.contains_key("elapsed_ms"));
    assert!(stderr_of(&timeout).is_empty());
    assert!(!stdout_of(&timeout).contains('\x1b'));

    let timeout_json = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &["--for", "locked", "--json", "--timeout", "100ms"],
    );
    assert_eq!(timeout_json.status.code(), Some(124));
    let parsed = parse_json_line(&stdout_of(&timeout_json));
    assert_eq!(parsed.field("ok").and_then(JsonValue::as_bool), Some(false));
    assert_eq!(
        parsed.field("outcome").and_then(JsonValue::as_str),
        Some("timeout")
    );
    assert_eq!(
        parsed.field("reason").and_then(JsonValue::as_str),
        Some("deadline")
    );

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |status| {
            status.get("lock_phase").map(String::as_str) == Some("locked")
                && status.get("locked").map(String::as_str) == Some("1")
        },
        T,
        "session locked",
    );
    let locked = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &["--for", "locked", "--timeout", "2s"],
    );
    assert_eq!(
        locked.status.code(),
        Some(0),
        "stderr={}",
        stderr_of(&locked)
    );
    let locked_fields = parse_plain_fields(&stdout_of(&locked));
    assert_eq!(field(&locked_fields, "ok"), "true");
    assert_eq!(field(&locked_fields, "outcome"), "locked");
    assert_eq!(field(&locked_fields, "lock_phase"), "locked");
    assert_eq!(field(&locked_fields, "locked"), "1");

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |status| {
            status.get("lock_phase").map(String::as_str) == Some("unlocked")
                && status.get("locked").map(String::as_str) == Some("0")
        },
        T,
        "session unlocked",
    );
    let unlocked = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &["--for", "unlocked", "--timeout", "2s"],
    );
    assert_eq!(
        unlocked.status.code(),
        Some(0),
        "stderr={}",
        stderr_of(&unlocked)
    );
    let unlocked_fields = parse_plain_fields(&stdout_of(&unlocked));
    assert_eq!(field(&unlocked_fields, "ok"), "true");
    assert_eq!(field(&unlocked_fields, "outcome"), "unlocked");
    assert_eq!(field(&unlocked_fields, "lock_phase"), "unlocked");
    assert_eq!(field(&unlocked_fields, "locked"), "0");
}

#[test]
fn wait_worker_confirmed_reports_presented_and_timeout() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.cli-wait");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    sess.wait_status(
        |status| {
            status
                .get("scene_generation")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
                >= 1
        },
        T,
        "committed scene",
    );
    wait_quiet_session(&sess, "wait presented quiet");
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let window_id = json_u64(first_window(&workspace), "window_id");
    let apply = apply_action(
        &sess,
        ControlAction::MoveWindow {
            window_id,
            target_workspace: 2,
            follow: false,
        },
        &workspace,
    );
    let txn = json_u64(&apply, "txn");
    let txn_text = txn.to_string();
    let scene_generation = json_u64(&apply, "scene_generation");
    let scene_text = scene_generation.to_string();
    assert!(txn > 0);

    let waited = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "worker-confirmed",
            "--transaction",
            &txn_text,
            "--timeout",
            "3s",
        ],
    );
    assert_eq!(
        waited.status.code(),
        Some(0),
        "stderr={}",
        stderr_of(&waited)
    );
    let fields = parse_plain_fields(&stdout_of(&waited));
    assert_eq!(field(&fields, "ok"), "true");
    assert_eq!(field(&fields, "outcome"), "worker-confirmed");
    assert_eq!(field(&fields, "txn"), txn_text.as_str());
    assert_eq!(field(&fields, "confirmation_level"), "worker_confirmed");
    assert_eq!(field(&fields, "scene_generation"), scene_text.as_str());
    assert!(
        field(&fields, "acked_scene_generation")
            .parse::<u64>()
            .expect("acked")
            >= scene_generation
    );
    assert!(field(&fields, "seq").parse::<u64>().expect("seq") > 0);
    assert!(stderr_of(&waited).is_empty());

    let json = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "worker-confirmed",
            "--transaction",
            &txn_text,
            "--json",
            "--color",
            "always",
            "--timeout",
            "3s",
        ],
    );
    assert_eq!(json.status.code(), Some(0));
    let parsed = parse_json_line(&stdout_of(&json));
    assert_eq!(parsed.field("ok").and_then(JsonValue::as_bool), Some(true));
    assert_eq!(
        parsed.field("outcome").and_then(JsonValue::as_str),
        Some("worker-confirmed")
    );
    assert_eq!(json_u64(&parsed, "txn"), txn);
    assert_eq!(
        parsed
            .field("confirmation_level")
            .and_then(JsonValue::as_str),
        Some("worker_confirmed")
    );
    assert!(json_u64(&parsed, "acked_scene_generation") >= scene_generation);

    let missing_txn = (txn + 1000).to_string();
    let timeout = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "worker-confirmed",
            "--transaction",
            &missing_txn,
            "--timeout",
            "100ms",
        ],
    );
    assert_eq!(
        timeout.status.code(),
        Some(124),
        "stderr={}",
        stderr_of(&timeout)
    );
    let timeout_fields = parse_plain_fields(&stdout_of(&timeout));
    assert_eq!(field(&timeout_fields, "ok"), "false");
    assert_eq!(field(&timeout_fields, "outcome"), "timeout");
    assert_eq!(field(&timeout_fields, "txn"), missing_txn.as_str());
    assert_eq!(field(&timeout_fields, "reason"), "deadline");
    assert!(timeout_fields.contains_key("elapsed_ms"));
    assert!(stderr_of(&timeout).is_empty());
    assert!(!stdout_of(&timeout).contains('\x1b'));
    drop(client);
}

#[test]
fn wait_worker_confirmed_reports_superseded() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.cli-wait-superseded");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    sess.wait_status(
        |status| {
            status
                .get("scene_generation")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
                >= 1
        },
        T,
        "committed scene",
    );
    wait_quiet_session(&sess, "superseded quiet");

    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    wait_until(
        || {
            let status = sess.status();
            status.get("phase").map(String::as_str) == Some("running")
                && status
                    .get("epoch")
                    .and_then(|value| value.parse::<u64>().ok())
                    .is_some_and(|epoch| epoch > epoch_before)
                && status.get("restoring").map(String::as_str) == Some("0")
        },
        T,
        "paused replacement worker",
    )
    .expect("paused replacement worker");
    wait_quiet_session(&sess, "paused worker quiet");

    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let window_id = json_u64(first_window(&workspace), "window_id");
    let apply_a = apply_action(
        &sess,
        ControlAction::MoveWindow {
            window_id,
            target_workspace: 2,
            follow: false,
        },
        &workspace,
    );
    let txn_a = json_u64(&apply_a, "txn");
    let txn_text = txn_a.to_string();
    let scene_a = json_u64(&apply_a, "scene_generation");
    let scene_text = scene_a.to_string();
    let g_a = json_u64(&apply_a, "committed_layout_generation");
    let g_a_text = g_a.to_string();
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "paused worker marker missing");
    let apply_b = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id,
            target_workspace: 1,
            follow: false,
        },
        expected_layout_generation: g_a,
        expected_session_id: json_str(&workspace, "authority_session_id"),
    });
    assert_eq!(
        apply_b.field("ok").and_then(JsonValue::as_bool),
        Some(true),
        "apply_b: {apply_b:?}"
    );
    let g_b_text = json_u64(&apply_b, "committed_layout_generation").to_string();

    let waited = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "worker-confirmed",
            "--transaction",
            &txn_text,
            "--timeout",
            "2s",
        ],
    );
    assert_eq!(
        waited.status.code(),
        Some(2),
        "stderr={}",
        stderr_of(&waited)
    );
    let fields = parse_plain_fields(&stdout_of(&waited));
    assert_eq!(field(&fields, "ok"), "false");
    assert_eq!(field(&fields, "outcome"), "superseded");
    assert_eq!(field(&fields, "txn"), txn_text.as_str());
    assert_eq!(field(&fields, "scene_generation"), scene_text.as_str());
    assert_eq!(
        field(&fields, "committed_layout_generation"),
        g_a_text.as_str()
    );
    assert_eq!(
        field(&fields, "current_layout_generation"),
        g_b_text.as_str()
    );
    assert!(field(&fields, "seq").parse::<u64>().expect("seq") > 0);
    assert!(stderr_of(&waited).is_empty());
    assert!(!stdout_of(&waited).contains('\x1b'));
    sess.release_fault();
    drop(client);
    sess.quit();
}

#[test]
fn wait_content_changed_tracks_per_window_generation() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.cli-wait-content");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    sess.wait_status(
        |status| {
            status
                .get("scene_generation")
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(0)
                >= 1
        },
        T,
        "committed scene",
    );
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let window = first_window(&workspace);
    let window_id = json_u64(window, "window_id");
    let before = json_u64(window, "scene_generation");
    let window_text = window_id.to_string();
    let before_text = before.to_string();
    let temp = TempPath::new("wait-content");
    let mut child = ChildProc::spawn_to_file(
        pikes_command(
            "wait",
            Some(&sess.runtime_dir),
            &[
                "--for",
                "content-changed",
                "--window",
                &window_text,
                "--after",
                &before_text,
                "--timeout",
                "5s",
            ],
        ),
        temp.path(),
    );
    client
        .commit_solid(COL_B, 320, 240, T)
        .expect("commit second solid");
    let status = child.wait_exit(T);
    let stderr = child.stderr_text();
    assert_eq!(status.code(), Some(0), "stderr={stderr}");
    assert!(stderr.is_empty(), "unexpected stderr: {stderr}");
    let fields = parse_plain_fields(&read_text(temp.path()));
    assert_eq!(field(&fields, "ok"), "true");
    assert_eq!(field(&fields, "outcome"), "content-changed");
    assert_eq!(field(&fields, "window_id"), window_text.as_str());
    assert_eq!(field(&fields, "after"), before_text.as_str());
    assert!(
        field(&fields, "scene_generation")
            .parse::<u64>()
            .expect("scene_generation")
            > before
    );
    assert!(fields.contains_key("elapsed_ms"));

    let absent = run_pikes(
        "wait",
        Some(&sess.runtime_dir),
        &[
            "--for",
            "content-changed",
            "--window",
            "999999",
            "--after",
            "0",
            "--timeout",
            "100ms",
        ],
    );
    assert_eq!(absent.status.code(), Some(124));
    let fields = parse_plain_fields(&stdout_of(&absent));
    assert_eq!(field(&fields, "ok"), "false");
    assert_eq!(field(&fields, "outcome"), "timeout");
    assert_eq!(field(&fields, "window_id"), "999999");
    assert_eq!(field(&fields, "after"), "0");
    assert_eq!(field(&fields, "last_scene_generation"), "-");
    assert_eq!(field(&fields, "reason"), "deadline");
    assert!(stderr_of(&absent).is_empty());
    drop(client);
}

#[test]
fn events_help_errors_and_invalid_combinations_are_rejected() {
    let help = run_pikes("events", None, &["--follow", "--help"]);
    assert!(help.status.success());
    assert!(stdout_of(&help).contains("usage: pikes events"));
    assert!(stderr_of(&help).is_empty());
    let jsonl_help = run_pikes("events", None, &["--jsonl", "--help"]);
    assert!(jsonl_help.status.success());
    assert!(stdout_of(&jsonl_help).contains("usage: pikes events"));

    for (extra, needle) in [
        (
            &["--follow", "--json"][..],
            "cannot combine --follow and --json",
        ),
        (
            &["--jsonl", "--json"][..],
            "cannot combine --jsonl and --json",
        ),
        (&["--follow", "--follow"][..], "duplicate flag: --follow"),
        (&["--jsonl", "--jsonl"][..], "duplicate flag: --jsonl"),
        (
            &["--follow", "--interval-ms", "19"][..],
            "invalid --interval-ms",
        ),
        (
            &["--follow", "--interval-ms", "1001"][..],
            "invalid --interval-ms",
        ),
        (&["--follow", "--bogus"][..], "unknown argument: --bogus"),
        (
            &["--follow", "extra"][..],
            "unexpected positional argument: extra",
        ),
        (&["--jsonl", "--since"][..], "missing value for --since"),
    ] {
        let output = run_pikes(
            "events",
            Some(Path::new("/tmp/pikes-events-missing")),
            extra,
        );
        assert_eq!(output.status.code(), Some(1), "args {extra:?}");
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains(needle),
            "args {extra:?}: stderr={stderr:?} missing {needle:?}"
        );
        assert!(stdout_of(&output).is_empty(), "args {extra:?} wrote stdout");
        assert!(!stderr.contains("panicked"));
    }
    let missing_runtime = run_pikes("events", None, &["--follow"]);
    assert_eq!(missing_runtime.status.code(), Some(1));
    assert!(stderr_of(&missing_runtime).contains("--runtime-dir DIR required"));
}

#[test]
fn events_jsonl_modes_match_canonical_and_follow_streams_new_events() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet_session(&sess, "events quiet");
    let follow_temp = TempPath::new("events-follow");
    let mut follow = ChildProc::spawn_to_file(
        pikes_command(
            "events",
            Some(&sess.runtime_dir),
            &[
                "--since",
                "0",
                "--follow",
                "--jsonl",
                "--color",
                "always",
                "--interval-ms",
                "20",
            ],
        ),
        follow_temp.path(),
    );
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    let apply = apply_action(
        &sess,
        ControlAction::SwitchWorkspace {
            target_workspace: 2,
        },
        &workspace,
    );
    let txn = json_u64(&apply, "txn");
    wait_until(
        || {
            let text = read_text(follow_temp.path());
            text.lines().any(|line| {
                parse_json(line, 64 * 1024).ok().is_some_and(|value| {
                    value.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                        && value.field("txn").and_then(JsonValue::as_u64) == Some(txn)
                })
            })
        },
        T,
        "follow control_transaction event",
    )
    .expect("follow new event");
    follow.kill();
    let follow_stderr = follow.stderr_text();
    assert!(follow_stderr.is_empty(), "follow stderr: {follow_stderr:?}");
    let follow_text = read_text(follow_temp.path());
    assert!(!follow_text.contains('\x1b'), "JSONL must not contain ANSI");
    let mut previous_seq = 0u64;
    let mut saw_transaction = false;
    for line in follow_text.lines().filter(|line| !line.trim().is_empty()) {
        let value = parse_json(line, 64 * 1024).expect("follow JSONL line");
        assert_ne!(
            value.field("type").and_then(JsonValue::as_str),
            Some("resync"),
            "unexpected resync line on fresh session: {line:?}"
        );
        let seq = json_u64(&value, "seq");
        assert!(
            seq > previous_seq,
            "seq {seq} not advancing after {previous_seq}"
        );
        previous_seq = seq;
        if value.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
            && value.field("txn").and_then(JsonValue::as_u64) == Some(txn)
        {
            saw_transaction = true;
        }
    }
    assert!(
        saw_transaction,
        "follow output missing txn {txn}: {follow_text:?}"
    );

    let canonical_output = run_pikes(
        "events",
        Some(&sess.runtime_dir),
        &["--since", "0", "--json"],
    );
    assert!(canonical_output.status.success());
    let canonical = parse_json_line(&stdout_of(&canonical_output));
    let canonical_events = canonical
        .field("events")
        .and_then(JsonValue::as_array)
        .expect("canonical events array");
    let once_output = run_pikes(
        "events",
        Some(&sess.runtime_dir),
        &["--since", "0", "--jsonl", "--color", "always"],
    );
    assert!(
        once_output.status.success(),
        "stderr={}",
        stderr_of(&once_output)
    );
    let once_stdout = stdout_of(&once_output);
    assert!(
        !once_stdout.contains('\x1b'),
        "one-shot JSONL must not contain ANSI"
    );
    let once_lines: Vec<&str> = once_stdout
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert_eq!(
        once_lines.len(),
        canonical_events.len(),
        "one-shot JSONL count mismatch: {once_stdout:?}"
    );
    for (index, (line, expected)) in once_lines.iter().zip(canonical_events.iter()).enumerate() {
        let parsed = parse_json(line, 64 * 1024)
            .unwrap_or_else(|error| panic!("one-shot line {index}: {error}: {line:?}"));
        assert_eq!(
            &parsed, expected,
            "one-shot line {index} diverges from canonical"
        );
    }
}

#[test]
fn watch_once_and_continuous_dedupe_follow_workspace_changes() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet_session(&sess, "watch quiet");

    let once = run_pikes("watch", Some(&sess.runtime_dir), &["--once"]);
    assert!(once.status.success(), "stderr={}", stderr_of(&once));
    let once_stdout = stdout_of(&once);
    assert!(once_stdout.starts_with("status ok=true "));
    assert!(!once_stdout.contains('\x1b'));
    assert!(stderr_of(&once).is_empty());
    let fields = parse_plain_fields(&once_stdout);
    assert_eq!(field(&fields, "health"), "operational");
    assert_eq!(field(&fields, "phase"), "running");
    assert_eq!(field(&fields, "workspace"), "1");
    assert_eq!(field(&fields, "lock_phase"), "unlocked");

    let once_json = run_pikes(
        "watch",
        Some(&sess.runtime_dir),
        &["--once", "--json", "--color", "always"],
    );
    assert!(
        once_json.status.success(),
        "stderr={}",
        stderr_of(&once_json)
    );
    let parsed = parse_json_line(&stdout_of(&once_json));
    assert_eq!(parsed.field("ok").and_then(JsonValue::as_bool), Some(true));
    assert_eq!(
        parsed.field("op").and_then(JsonValue::as_str),
        Some("watch")
    );
    assert_eq!(
        parsed.field("schema").and_then(JsonValue::as_str),
        Some("pikes-watch/1")
    );
    assert_eq!(
        parsed.field("health").and_then(JsonValue::as_str),
        Some("operational")
    );
    assert_eq!(json_u64(&parsed, "workspace"), 1);

    let temp = TempPath::new("watch-continuous");
    let mut child = ChildProc::spawn_to_file(
        pikes_command("watch", Some(&sess.runtime_dir), &["--interval-ms", "50"]),
        temp.path(),
    );
    wait_until(
        || !read_text(temp.path()).trim().is_empty(),
        T,
        "watch first frame",
    )
    .expect("watch first frame");
    let first_text = read_text(temp.path());
    let first_line = first_text
        .lines()
        .find(|line| !line.trim().is_empty())
        .expect("first watch line");
    assert!(
        first_line.starts_with("watch ok=true "),
        "unexpected first frame: {first_line:?}"
    );
    assert!(first_line.contains(" workspace=1 "), "first={first_line:?}");
    assert!(!first_text.contains('\x1b'));

    let switched = sess.ctl("omarchy-workspace 2");
    assert!(
        switched.starts_with("ok"),
        "omarchy-workspace failed: {switched:?}"
    );
    wait_until(
        || {
            read_text(temp.path())
                .lines()
                .any(|line| line.contains(" workspace=2 "))
        },
        T,
        "watch workspace=2 frame",
    )
    .expect("watch workspace change");

    let mut stable = 0usize;
    let mut last_count = 0usize;
    let deadline = Instant::now() + Duration::from_secs(3);
    while stable < 4 && Instant::now() < deadline {
        let count = read_text(temp.path())
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        if count == last_count {
            stable += 1;
        } else {
            stable = 0;
            last_count = count;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    assert!(
        stable >= 4,
        "watch frames did not stabilize: {:?}",
        read_text(temp.path())
    );
    child.kill();
    let stderr = child.stderr_text();
    assert!(stderr.is_empty(), "watch stderr: {stderr:?}");
    let text = read_text(temp.path());
    assert!(!text.contains('\x1b'));
    let lines: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .collect();
    assert!(
        lines.len() <= 12,
        "watch emitted unbounded/duplicate frames: {lines:?}"
    );
    for pair in lines.windows(2) {
        assert_ne!(
            pair[0], pair[1],
            "duplicate consecutive watch frame: {pair:?}"
        );
    }
    assert!(lines.iter().any(|line| line.contains(" workspace=2 ")));
}

#[test]
fn watch_help_and_arg_errors() {
    let help = run_pikes("watch", None, &["--help"]);
    assert!(help.status.success());
    assert!(stdout_of(&help).contains("usage: pikes watch"));
    assert!(stderr_of(&help).is_empty());
    let short = run_pikes("watch", None, &["-h"]);
    assert!(short.status.success());
    assert!(stdout_of(&short).contains("usage: pikes watch"));

    let missing_runtime = run_pikes("watch", None, &["--once"]);
    assert_eq!(missing_runtime.status.code(), Some(1));
    assert!(stderr_of(&missing_runtime).contains("--runtime-dir DIR required"));
    assert!(stdout_of(&missing_runtime).is_empty());

    for (extra, needle) in [
        (
            &["--once", "--interval-ms", "49"][..],
            "invalid --interval-ms",
        ),
        (
            &["--once", "--interval-ms", "5001"][..],
            "invalid --interval-ms",
        ),
        (&["--once", "--once"][..], "duplicate flag: --once"),
        (&["--once", "--bogus"][..], "unknown argument: --bogus"),
        (
            &["--once", "extra"][..],
            "unexpected positional argument: extra",
        ),
        (
            &["--once", "--interval-ms"][..],
            "missing value for --interval-ms",
        ),
    ] {
        let output = run_pikes("watch", Some(Path::new("/tmp/pikes-watch-missing")), extra);
        assert_eq!(output.status.code(), Some(1), "args {extra:?}");
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains(needle),
            "args {extra:?}: stderr {stderr:?} missing {needle:?}"
        );
        assert!(stdout_of(&output).is_empty(), "args {extra:?} wrote stdout");
        assert!(!stderr.contains("panicked"));
    }

    let missing_dir = TempPath::new("watch-missing");
    let transport = run_pikes("watch", Some(missing_dir.path()), &["--once"]);
    assert_eq!(transport.status.code(), Some(1));
    let stderr = stderr_of(&transport);
    assert!(stderr.contains("watch failed"));
    assert!(!stderr.contains("panicked"));
    assert!(stdout_of(&transport).is_empty());
}

const REGISTERED_COMMANDS: [&str; 19] = [
    "status",
    "wait",
    "watch",
    "events",
    "capabilities",
    "inspect",
    "validate",
    "apply",
    "rollback",
    "capture",
    "input",
    "diagnose",
    "ctl",
    "session",
    "session-supervisor",
    "worker",
    "omarchy-adapter",
    "help",
    "completions",
];

#[test]
fn top_level_help_prints_to_stdout_and_exits_zero() {
    for args in [
        &["--help"][..],
        &["-h"][..],
        &["help"][..],
        &["--help", "--json"][..],
    ] {
        let output = run_raw_pikes(args);
        assert_eq!(output.status.code(), Some(0), "args {args:?}");
        let stdout = stdout_of(&output);
        assert!(
            stdout.starts_with("usage: pikes"),
            "args {args:?}: {stdout:?}"
        );
        assert!(!stdout.contains('\x1b'), "args {args:?} contained ANSI");
        assert!(
            stderr_of(&output).is_empty(),
            "args {args:?} wrote stderr: {:?}",
            stderr_of(&output)
        );
        for command in REGISTERED_COMMANDS {
            assert!(
                stdout.contains(command),
                "top-level help missing command {command}"
            );
        }
        assert!(stdout.contains("pikes help COMMAND"));
    }
}

#[test]
fn help_and_per_command_help_cover_every_registered_command() {
    for command in REGISTERED_COMMANDS {
        for args in [
            vec!["help", command],
            vec![command, "--help"],
            vec![command, "-h"],
        ] {
            let output = run_raw_pikes(&args);
            assert_eq!(
                output.status.code(),
                Some(0),
                "args {args:?} stderr={}",
                stderr_of(&output)
            );
            let stdout = stdout_of(&output);
            assert!(
                stdout.contains(&format!("usage: pikes {command}")),
                "args {args:?} missing usage: {stdout:?}"
            );
            assert!(!stdout.contains('\x1b'), "args {args:?} contained ANSI");
            assert!(
                stderr_of(&output).is_empty(),
                "args {args:?} wrote stderr: {:?}",
                stderr_of(&output)
            );
        }
    }
    let help_with_json = run_raw_pikes(&["status", "--help", "--json"]);
    assert_eq!(help_with_json.status.code(), Some(0));
    let stdout = stdout_of(&help_with_json);
    assert!(stdout.contains("usage: pikes status"));
    assert!(stdout.contains("--color auto|always|never"));
    assert!(!stdout.contains("status ok=true"));
    assert!(!stdout.contains('\x1b'));
    assert!(stderr_of(&help_with_json).is_empty());
}

#[test]
fn help_rejects_unknown_commands_on_stderr() {
    let output = run_raw_pikes(&["help", "bogus"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stdout_of(&output).is_empty());
    let stderr = stderr_of(&output);
    assert!(stderr.contains("unknown command") && stderr.contains("bogus"));
    assert!(!stderr.contains("panicked"));

    let extra = run_raw_pikes(&["help", "status", "extra"]);
    assert_eq!(extra.status.code(), Some(1));
    assert!(stdout_of(&extra).is_empty());
    let stderr = stderr_of(&extra);
    assert!(stderr.contains("at most one COMMAND"));
    assert!(!stderr.contains("panicked"));
}

#[test]
fn completions_are_deterministic_bounded_and_shell_specific() {
    for (shell, marker) in [
        ("bash", "complete -F _pikes pikes"),
        ("zsh", "#compdef pikes"),
        ("fish", "complete -c pikes"),
    ] {
        let first = run_raw_pikes(&["completions", shell]);
        assert_eq!(
            first.status.code(),
            Some(0),
            "{shell} stderr={}",
            stderr_of(&first)
        );
        assert!(stderr_of(&first).is_empty());
        let stdout = stdout_of(&first);
        assert!(stdout.contains(marker), "{shell} missing marker {marker}");
        assert!(!stdout.contains('\x1b'), "{shell} contained ANSI");
        assert!(stdout.len() < 64 * 1024, "{shell} script is unbounded");
        assert!(
            stdout.ends_with('\n'),
            "{shell} script must end with newline"
        );
        for command in REGISTERED_COMMANDS {
            assert!(
                stdout.contains(command),
                "{shell} completion missing command {command}"
            );
        }
        for needle in [
            "color",
            "auto always never",
            "worker-confirmed",
            "renderer-running",
            "content-changed",
            "workspace",
            "surface",
            "move",
            "click",
            "axis",
            "key",
            "text",
            "follow",
            "jsonl",
            "if-hierarchy-gen",
        ] {
            assert!(
                stdout.contains(needle),
                "{shell} completion missing {needle}"
            );
        }
        match shell {
            "bash" => assert!(stdout.contains("_pikes()") && stdout.contains("compgen")),
            "zsh" => assert!(
                stdout.starts_with("#compdef pikes")
                    && stdout.contains("_arguments")
                    && stdout.contains("compadd")
            ),
            "fish" => {
                assert!(stdout.contains("__fish_use_subcommand") && stdout.contains("-l color"))
            }
            _ => unreachable!(),
        }
        let second = run_raw_pikes(&["completions", shell]);
        assert_eq!(
            stdout,
            stdout_of(&second),
            "{shell} completion not deterministic"
        );
    }
}

#[test]
fn completions_reject_missing_unknown_and_extra_arguments() {
    for (args, needle) in [
        (&["completions"][..], "bash|zsh|fish"),
        (
            &["completions", "powershell"][..],
            "invalid completions shell",
        ),
        (&["completions", "bash", "extra"][..], "exactly one shell"),
    ] {
        let output = run_raw_pikes(args);
        assert_eq!(output.status.code(), Some(1), "args {args:?}");
        assert!(
            stdout_of(&output).is_empty(),
            "args {args:?} wrote stdout: {:?}",
            stdout_of(&output)
        );
        let stderr = stderr_of(&output);
        assert!(
            stderr.contains(needle),
            "args {args:?}: stderr {stderr:?} missing {needle:?}"
        );
        assert!(!stderr.contains("panicked"));
    }
}

#[test]
fn status_env_and_explicit_selection_precedence() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let direct = success_fields(&sess.runtime_dir, &[]);
    let runtime_text = sess.runtime_dir.to_str().expect("runtime path utf8");

    let env_output = env_pikes("status", None, &[], None, Some(runtime_text))
        .output()
        .expect("run status with PIKES_RUNTIME_DIR");
    assert!(
        env_output.status.success(),
        "env status failed: {}",
        stderr_of(&env_output)
    );
    assert!(stderr_of(&env_output).is_empty());
    let env_fields = parse_plain_fields(&stdout_of(&env_output));
    for key in [
        "health",
        "phase",
        "presenter",
        "worker_presenter",
        "worker_epoch",
        "workspace",
        "lock_phase",
        "locked",
        "authority_session_id",
        "layout_generation",
        "scene_generation",
    ] {
        assert_eq!(field(&env_fields, key), field(&direct, key), "field {key}");
    }

    let env_json = env_pikes("status", None, &["--json"], None, Some(runtime_text))
        .output()
        .expect("run status --json with PIKES_RUNTIME_DIR");
    assert!(env_json.status.success());
    assert!(stderr_of(&env_json).is_empty());
    let value = parse_json_line(&stdout_of(&env_json));
    assert_eq!(
        value.field("op").and_then(JsonValue::as_str),
        Some("status")
    );
    assert_eq!(
        value.field("schema").and_then(JsonValue::as_str),
        Some("pikes-status/1")
    );
    assert_eq!(
        value.field("workspace").and_then(JsonValue::as_u64),
        field(&direct, "workspace").parse::<u64>().ok()
    );
    assert_eq!(
        value.field("phase").and_then(JsonValue::as_str),
        Some(field(&direct, "phase"))
    );

    for bad in ["", "relative/path"] {
        let invalid = env_pikes("status", None, &[], None, Some(bad))
            .output()
            .expect("run status with invalid PIKES_RUNTIME_DIR");
        assert_eq!(invalid.status.code(), Some(1), "bad env {bad:?}");
        assert!(stdout_of(&invalid).is_empty());
        let stderr = stderr_of(&invalid);
        assert!(stderr.contains("invalid PIKES_RUNTIME_DIR"), "{stderr}");
        assert!(stderr.contains("absolute"), "{stderr}");
        assert!(!stderr.contains("panicked"));
    }

    let explicit = env_pikes(
        "status",
        Some(&sess.runtime_dir),
        &[],
        Some(Path::new("/nonexistent/xdg-for-explicit")),
        Some("relative/invalid"),
    )
    .output()
    .expect("run explicit status with invalid env");
    assert!(
        explicit.status.success(),
        "explicit runtime dir must win: {}",
        stderr_of(&explicit)
    );
    assert!(stderr_of(&explicit).is_empty());
    let explicit_fields = parse_plain_fields(&stdout_of(&explicit));
    assert_eq!(field(&explicit_fields, "phase"), field(&direct, "phase"));
    assert_eq!(
        field(&explicit_fields, "workspace"),
        field(&direct, "workspace")
    );

    let ambiguous_tree = TempDir::new("env-discovery-precedence");
    let one = ambiguous_tree.session_dir("one", 0o700);
    let _one_server = MockStatusServer::start(&one);
    let two = ambiguous_tree.session_dir("two", 0o700);
    let _two_server = MockStatusServer::start(&two);
    let env_beats_discovery = env_pikes(
        "status",
        None,
        &[],
        Some(ambiguous_tree.path()),
        Some(runtime_text),
    )
    .output()
    .expect("run status with env before discovery");
    assert!(env_beats_discovery.status.success());
    assert!(stderr_of(&env_beats_discovery).is_empty());
    let precedence_fields = parse_plain_fields(&stdout_of(&env_beats_discovery));
    assert_eq!(field(&precedence_fields, "workspace"), "1");
}

#[test]
fn status_bounded_discovery_selects_one_live_private_candidate_and_rejects_zero_or_many() {
    let tree = TempDir::new("discovery-single");
    let live = tree.session_dir("live", 0o700);
    let _live_server = MockStatusServer::start(&live);
    let stale = tree.session_dir("stale", 0o700);
    {
        let _listener = UnixListener::bind(stale.join("ctl.sock")).expect("stale socket");
    }
    let public = tree.session_dir("public", 0o755);
    let _public_server = MockStatusServer::start(&public);

    let plain = env_pikes("status", None, &[], Some(tree.path()), None)
        .output()
        .expect("run status with discovery");
    assert!(
        plain.status.success(),
        "discovered status failed: {}",
        stderr_of(&plain)
    );
    assert!(stderr_of(&plain).is_empty());
    let fields = parse_plain_fields(&stdout_of(&plain));
    assert_eq!(field(&fields, "health"), "operational");
    assert_eq!(field(&fields, "phase"), "running");
    assert_eq!(field(&fields, "presenter"), "worker");
    assert_eq!(field(&fields, "worker_presenter"), "software");
    assert_eq!(field(&fields, "worker_epoch"), "3");
    assert_eq!(field(&fields, "workspace"), "7");
    assert_eq!(field(&fields, "lock_phase"), "unlocked");
    assert_eq!(field(&fields, "locked"), "0");

    let json = env_pikes("status", None, &["--json"], Some(tree.path()), None)
        .output()
        .expect("run discovered status --json");
    assert!(json.status.success());
    assert!(stderr_of(&json).is_empty());
    let value = parse_json_line(&stdout_of(&json));
    assert_eq!(
        value.field("schema").and_then(JsonValue::as_str),
        Some("pikes-status/1")
    );
    assert_eq!(
        value.field("workspace").and_then(JsonValue::as_u64),
        Some(7)
    );
    assert_eq!(
        value.field("phase").and_then(JsonValue::as_str),
        Some("running")
    );

    let zero_tree = TempDir::new("discovery-zero");
    std::fs::create_dir_all(zero_tree.path().join("pikes")).expect("empty discovery root");
    let zero = env_pikes("status", None, &[], Some(zero_tree.path()), None)
        .output()
        .expect("run status with zero candidates");
    assert_eq!(zero.status.code(), Some(1));
    assert!(stdout_of(&zero).is_empty());
    let stderr = stderr_of(&zero);
    assert!(
        stderr.contains("no live Pikes session found under $XDG_RUNTIME_DIR/pikes"),
        "{stderr}"
    );
    assert!(
        stderr.contains("pass --runtime-dir DIR or set PIKES_RUNTIME_DIR"),
        "{stderr}"
    );
    assert!(!stderr.contains("panicked"));

    let no_xdg = env_pikes("status", None, &[], None, None)
        .output()
        .expect("run status without XDG_RUNTIME_DIR");
    assert_eq!(no_xdg.status.code(), Some(1));
    assert!(stdout_of(&no_xdg).is_empty());
    let stderr = stderr_of(&no_xdg);
    assert!(stderr.contains("XDG_RUNTIME_DIR"), "{stderr}");
    assert!(stderr.contains("--runtime-dir DIR required"), "{stderr}");
    assert!(!stderr.contains("panicked"));

    let ambiguous = TempDir::new("discovery-many");
    let first = ambiguous.session_dir("alpha", 0o700);
    let _first_server = MockStatusServer::start(&first);
    let second = ambiguous.session_dir("beta", 0o700);
    let _second_server = MockStatusServer::start(&second);
    let many = env_pikes("status", None, &[], Some(ambiguous.path()), None)
        .output()
        .expect("run status with two live candidates");
    assert_eq!(many.status.code(), Some(1));
    assert!(stdout_of(&many).is_empty());
    let stderr = stderr_of(&many);
    assert!(stderr.contains("2 live Pikes sessions"), "{stderr}");
    assert!(stderr.contains("ambiguous"), "{stderr}");
    assert!(stderr.contains("--runtime-dir DIR"), "{stderr}");
    assert!(stderr.contains("PIKES_RUNTIME_DIR"), "{stderr}");
    assert!(!stderr.contains("panicked"));
}

#[test]
fn diagnose_ctl_and_watch_discover_session_from_env() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let runtime_text = sess.runtime_dir.to_str().expect("runtime path utf8");

    let ctl = env_pikes("ctl", None, &["status"], None, Some(runtime_text))
        .output()
        .expect("run ctl status with PIKES_RUNTIME_DIR");
    assert!(
        ctl.status.success(),
        "discovered ctl failed: {}",
        stderr_of(&ctl)
    );
    assert!(stderr_of(&ctl).is_empty());
    let ctl_stdout = stdout_of(&ctl);
    assert!(ctl_stdout.starts_with("ok"), "{ctl_stdout}");
    assert!(ctl_stdout.contains("phase=running"), "{ctl_stdout}");

    let diagnose = env_pikes("diagnose", None, &[], None, Some(runtime_text))
        .output()
        .expect("run diagnose with PIKES_RUNTIME_DIR");
    assert!(diagnose.status.success());
    assert!(stderr_of(&diagnose).is_empty());
    let diagnose_stdout = stdout_of(&diagnose);
    assert!(diagnose_stdout.starts_with("ok"), "{diagnose_stdout}");
    assert!(diagnose_stdout.contains("diagnose_version=1"));

    let schema = env_pikes(
        "diagnose",
        None,
        &["--schema"],
        None,
        Some("relative/invalid"),
    )
    .output()
    .expect("run diagnose --schema with invalid env");
    assert!(schema.status.success());
    assert!(stderr_of(&schema).is_empty());
    let schema_stdout = stdout_of(&schema);
    assert!(schema_stdout.contains("schema_version=1"));
    assert!(schema_stdout.contains("field_count=76"));

    let watch = env_pikes("watch", None, &["--once"], None, Some(runtime_text))
        .output()
        .expect("run watch --once with PIKES_RUNTIME_DIR");
    assert!(watch.status.success());
    assert!(stderr_of(&watch).is_empty());
    let watch_fields = parse_plain_fields(&stdout_of(&watch));
    assert_eq!(field(&watch_fields, "workspace"), "1");
    assert_eq!(field(&watch_fields, "phase"), "running");
}
