//! Default-suite tests for the binary-only client presentation CLI (`pikes
//! status`): plain key=value machine output, client-derived JSON envelope,
//! terminal/colour precedence, help/error handling, lock visibility and worker
//! recovery visibility through a real bounded authority session.

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use common::{LockFixtureClient, SessionProc, WmFixtureClient};
use pikes::core::control::{parse_json, JsonValue};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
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
