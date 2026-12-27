//! Default-suite tests for the M1.5 native Omarchy adapter (no Quickshell or
//! graphical apps required): bounded authority state translation, typed
//! workspace/focus commands, watch/event log output, lock-free fail-closed
//! behavior without `--wm`, and bounded title/app_id display.

mod common;

use std::fs::{self, File};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{parse_wm_layout, wait_until, SessionProc, WmFixtureClient};

const T: Duration = Duration::from_secs(10);
const THEME_PATH: &str = "/usr/share/omarchy/themes/tokyo-night/colors.toml";

fn run_adapter(runtime: &Path, args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("omarchy-adapter")
        .arg("--runtime-dir")
        .arg(runtime)
        .args(args)
        .output()
        .expect("run pikes omarchy-adapter");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn adapter_state(sess: &SessionProc) -> String {
    let (ok, stdout, stderr) = run_adapter(&sess.runtime_dir, &["--once"]);
    assert!(ok, "adapter --once failed: {stderr}");
    assert!(
        stdout.starts_with("{\"type\":\"state\""),
        "unexpected state line: {stdout}"
    );
    stdout
}

fn wait_adapter_state<F: FnMut(&str) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> String {
    let deadline = Instant::now() + T;
    loop {
        let state = adapter_state(sess);
        if pred(&state) {
            return state;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for adapter state: {what}; last={state}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn adapter_translates_authority_state_and_typed_commands() {
    let theme_path = Path::new(THEME_PATH);
    assert!(
        theme_path.exists(),
        "pinned theme file missing: {THEME_PATH}"
    );
    let sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);
    let status = sess.status();
    assert_eq!(status["theme_background"], "1a1b26");
    assert_eq!(status["theme_foreground"], "a9b1d6");
    assert_eq!(status["theme_accent"], "7aa2f7");
    assert_eq!(status["theme_source"], "file");

    let initial = adapter_state(&sess);
    assert!(initial.contains("\"wm\":true"));
    assert!(initial.contains("\"workspace\":1"));
    assert!(initial.contains("\"workspaceCount\":10"));
    assert!(initial.contains("\"focus\":null"));
    assert!(initial.contains("\"background\":\"#1a1b26\""));
    assert!(initial.contains("\"foreground\":\"#a9b1d6\""));
    assert!(initial.contains("\"accent\":\"#7aa2f7\""));
    assert!(initial.contains("\"locked\":false"));
    assert!(initial.contains("\"lockPhase\":\"unlocked\""));

    let mut first = WmFixtureClient::connect(&sess.socket_path, true).expect("first client");
    first.set_title("alpha-title");
    first.set_app_id("pikes.alpha");
    first
        .commit_solid([0x11, 0x22, 0x33, 0xFF], 320, 216, T)
        .expect("first solid");
    let first_key = {
        let deadline = Instant::now() + T;
        loop {
            let status = sess.status();
            let layout = parse_wm_layout(&status).expect("parse wm layout");
            if layout.len() == 1 && layout[0].focused {
                assert_eq!(status["wm_focus"], layout[0].key());
                break layout[0].key();
            }
            assert!(
                Instant::now() < deadline,
                "timeout waiting for first window"
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    let state = wait_adapter_state(
        &sess,
        |s| s.contains("\"title\":\"alpha-title\"") && s.contains("\"appId\":\"pikes.alpha\""),
        "first window title/app_id in adapter state",
    );
    assert!(state.contains(&format!("\"focus\":{{\"id\":\"{first_key}\"")));

    let mut second = WmFixtureClient::connect(&sess.socket_path, true).expect("second client");
    second.set_title("beta-title");
    second.set_app_id("pikes.beta");
    second
        .commit_solid([0x44, 0x55, 0x66, 0xFF], 160, 216, T)
        .expect("second solid");
    let (status, _layout, second_key) = {
        let deadline = Instant::now() + T;
        loop {
            let status = sess.status();
            let layout = parse_wm_layout(&status).expect("parse wm layout");
            if layout.len() == 2 && layout.iter().filter(|e| e.focused).count() == 1 {
                let focused = layout
                    .iter()
                    .find(|e| e.focused)
                    .expect("focused entry")
                    .key();
                break (status, layout, focused);
            }
            assert!(Instant::now() < deadline, "timeout waiting for two windows");
            thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(status["workspace"], "1");
    assert_eq!(status["wm_focus"], second_key);
    assert_ne!(first_key, second_key);
    let state = wait_adapter_state(
        &sess,
        |s| {
            s.contains("\"title\":\"beta-title\"")
                && s.contains(&format!("\"id\":\"{second_key}\""))
        },
        "second window title/focus in adapter state",
    );
    assert!(state.contains("\"visible\":true"));

    // Typed focus command through the adapter switches authority focus.
    let (ok, stdout, stderr) = run_adapter(&sess.runtime_dir, &["--focus", "prev"]);
    assert!(ok, "adapter --focus prev failed: {stderr}");
    assert!(stdout.contains("ok wm-focus prev"));
    let status = sess.wait_status(
        |s| s.get("wm_focus").is_some_and(|v| v == &first_key),
        T,
        "adapter focus prev applies to authority",
    );
    assert_eq!(status["workspace"], "1");
    let state = wait_adapter_state(
        &sess,
        |s| {
            s.contains("\"title\":\"alpha-title\"")
                && s.contains(&format!("\"id\":\"{first_key}\""))
        },
        "focus switched back to first window",
    );
    assert!(state.contains("\"focused\":false"));

    // Oversized titles are bounded and control characters stripped before
    // display; the adapter never emits raw untrusted text.
    first.set_title(&"A".repeat(300));
    first.set_app_id("pikes.alpha");
    assert!(first.pump(Duration::from_millis(30)).is_ok());
    let bounded_title = format!("\"title\":\"{}\"", "A".repeat(128));
    let state = wait_adapter_state(
        &sess,
        |s| s.contains(&bounded_title),
        "oversized title truncated to bounded label",
    );
    assert!(!state.contains(&"A".repeat(129)));

    // Workspace command validates range and updates authority state.
    let (ok, stdout, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "2"]);
    assert!(ok, "adapter --workspace 2 failed: {stderr}");
    assert!(stdout.contains("ok wm-workspace 2"));
    let status = sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "adapter workspace switch applies to authority",
    );
    assert_eq!(status["layer_mapped"], "0");
    let state = wait_adapter_state(
        &sess,
        |s| {
            s.contains("\"workspace\":2")
                && s.contains("\"active\":true")
                && s.contains("\"visible\":false")
        },
        "adapter state reflects workspace 2 and hidden windows",
    );
    assert!(state.contains("\"focus\":null"));

    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "11"]);
    assert!(!ok, "out-of-range workspace must fail");
    assert!(
        stderr.contains("out of range"),
        "unexpected stderr: {stderr}"
    );
    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "0"]);
    assert!(!ok, "zero workspace must fail");
    assert!(!stderr.is_empty());
    let (ok, _, _) = run_adapter(&sess.runtime_dir, &["--focus", "sideways"]);
    assert!(!ok, "unknown focus direction must fail");
    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "2", "--focus", "next"]);
    assert!(!ok, "multiple actions must fail: {stderr}");
    assert_eq!(sess.status()["workspace"], "2");

    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "1"]);
    assert!(ok, "adapter --workspace 1 failed: {stderr}");
    let status = sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "1"),
        T,
        "adapter workspace 1 restores windows",
    );
    assert_eq!(status["wm_focus"], first_key);
    let _ = wait_until(
        || {
            let state = adapter_state(&sess);
            state.contains("\"visible\":true") && state.contains(&format!("\"id\":\"{first_key}\""))
        },
        T,
        "adapter state restored after workspace 1",
    );
}

#[test]
fn adapter_watch_emits_state_and_diff_events_to_bounded_log() {
    let theme_path = Path::new(THEME_PATH);
    let sess = SessionProc::launch_wm_with_theme(theme_path);
    sess.wait_epoch_running(1, T);
    let log_path = sess.runtime_dir.join("adapter-watch.jsonl");
    let out_path = sess.runtime_dir.join("adapter-watch.out");
    let err_path = sess.runtime_dir.join("adapter-watch.err");
    let out = File::create(&out_path).expect("create stdout log");
    let err = File::create(&err_path).expect("create stderr log");
    let mut child = Command::new(env!("CARGO_BIN_EXE_pikes"))
        .arg("omarchy-adapter")
        .arg("--runtime-dir")
        .arg(&sess.runtime_dir)
        .arg("--watch")
        .arg("--interval-ms")
        .arg("20")
        .arg("--log")
        .arg(&log_path)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out))
        .stderr(Stdio::from(err))
        .spawn()
        .expect("spawn adapter watch");
    let result = wait_until(
        || {
            let text = fs::read_to_string(&log_path).unwrap_or_default();
            text.contains("\"type\":\"state\"") && text.contains("\"workspace\":1")
        },
        T,
        "adapter watch initial state",
    );
    if let Err(e) = result {
        panic!(
            "{e}; log={:?} err={:?}",
            fs::read_to_string(&log_path).unwrap_or_default(),
            fs::read_to_string(&err_path).unwrap_or_default()
        );
    }
    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "2"]);
    assert!(ok, "adapter workspace while watch runs: {stderr}");
    let result = wait_until(
        || {
            let text = fs::read_to_string(&log_path).unwrap_or_default();
            text.contains("\"name\":\"workspace_changed\"")
                && text.contains("\"from\":1,\"to\":2")
                && text.contains("\"workspace\":2")
        },
        T,
        "adapter watch workspace event and state",
    );
    if let Err(e) = result {
        panic!(
            "{e}; log={:?}",
            fs::read_to_string(&log_path).unwrap_or_default()
        );
    }
    let log = fs::read_to_string(&log_path).expect("adapter log readable");
    assert!(log.len() <= 256 * 1024, "adapter log must stay bounded");
    assert!(
        child.try_wait().expect("try_wait adapter").is_none(),
        "adapter watch process must stay alive"
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn adapter_commands_fail_closed_without_wm() {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let state = adapter_state(&sess);
    assert!(state.contains("\"wm\":false"));
    assert!(state.contains("\"focus\":null"));
    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--workspace", "1"]);
    assert!(!ok, "workspace command must fail with wm disabled");
    assert!(
        stderr.contains("wm disabled"),
        "unexpected stderr: {stderr}"
    );
    let (ok, _, stderr) = run_adapter(&sess.runtime_dir, &["--focus", "next"]);
    assert!(!ok, "focus command must fail with wm disabled");
    assert!(
        stderr.contains("wm disabled"),
        "unexpected stderr: {stderr}"
    );
    assert_eq!(sess.status()["workspace"], "1");
    let (ok, _, _) = run_adapter(&sess.runtime_dir, &["--watch", "--interval-ms", "5"]);
    assert!(!ok, "out-of-range poll interval must fail");
}
