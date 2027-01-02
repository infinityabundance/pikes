//! Default-suite tests for the extended native Omarchy authority surface:
//! versioned `omarchy-state` output/session metadata and per-window metadata,
//! closed typed window commands, malformed/unknown target rejection, and
//! fail-closed behavior without `--wm` and while locked.

mod common;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use common::{parse_wm_layout, LockFixtureClient, SessionProc, WmFixtureClient, WmLayoutEntry};

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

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

fn state_value<'a>(response: &'a str, key: &str) -> Option<&'a str> {
    response.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name == key).then_some(value)
    })
}

#[derive(Clone, Debug)]
struct StateWindow {
    key: String,
    workspace: u32,
    focused: bool,
    visible: bool,
    id: u64,
    floating: bool,
    fullscreen: u8,
    fullscreen_client: u8,
}

fn parse_flag(value: &str, what: &str) -> bool {
    match value {
        "0" => false,
        "1" => true,
        _ => panic!("invalid {what} flag {value:?}"),
    }
}

fn parse_state_windows(response: &str) -> Vec<StateWindow> {
    let lines: Vec<&str> = response.lines().collect();
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < lines.len() {
        let Some(value) = lines[index].strip_prefix("window=") else {
            index += 1;
            continue;
        };
        let fields: Vec<&str> = value.split(',').collect();
        assert_eq!(fields.len(), 10, "malformed window line: {value:?}");
        let key = fields[0].to_string();
        let workspace = fields[1]
            .parse::<u32>()
            .unwrap_or_else(|_| panic!("bad window workspace in {value:?}"));
        let focused = parse_flag(fields[6], "focused");
        let visible = parse_flag(fields[7], "visible");
        let meta = lines
            .get(index + 1)
            .and_then(|line| line.strip_prefix("window_meta="))
            .unwrap_or_else(|| {
                panic!("window={key} must be immediately followed by window_meta: {response}")
            });
        let meta_fields: Vec<&str> = meta.split(',').collect();
        assert_eq!(meta_fields.len(), 5, "malformed window_meta: {meta:?}");
        assert_eq!(meta_fields[0], key, "window_meta key mismatch");
        let id = meta_fields[1]
            .parse::<u64>()
            .unwrap_or_else(|_| panic!("bad window_meta id in {meta:?}"));
        out.push(StateWindow {
            key,
            workspace,
            focused,
            visible,
            id,
            floating: parse_flag(meta_fields[2], "floating"),
            fullscreen: match meta_fields[3] {
                "0" => 0,
                "1" => 1,
                "2" => 2,
                other => panic!("invalid fullscreen mode {other:?}"),
            },
            fullscreen_client: match meta_fields[4] {
                "0" => 0,
                "1" => 1,
                "2" => 2,
                other => panic!("invalid fullscreen client mode {other:?}"),
            },
        });
        index += 2;
    }
    out
}

fn wait_state<F: FnMut(&str) -> bool>(sess: &SessionProc, mut pred: F, what: &str) -> String {
    let deadline = Instant::now() + T;
    loop {
        let response = sess.ctl("omarchy-state");
        assert!(
            response.starts_with("ok\n"),
            "omarchy-state failed: {response}"
        );
        if pred(&response) {
            return response;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what}; last state={response}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn wait_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> Vec<WmLayoutEntry> {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return layout;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for wm layout: {what}; status={status:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn wait_workspace(sess: &SessionProc, workspace: &str, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == workspace),
        T,
        what,
    )
}

#[test]
fn omarchy_state_reports_session_output_and_window_meta() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let initial = sess.ctl("omarchy-state");
    assert!(initial.starts_with("ok\n"), "state response: {initial}");
    assert_eq!(state_value(&initial, "v"), Some("1"));
    assert_eq!(state_value(&initial, "wm"), Some("1"));
    let session_id = state_value(&initial, "session_id").expect("session_id line");
    assert_eq!(session_id.len(), 16, "session id length: {session_id:?}");
    assert!(
        session_id.bytes().all(|b| b.is_ascii_hexdigit()),
        "session id must be 16 hex digits: {session_id:?}"
    );
    assert_eq!(session_id, sess.status()["authority_session_id"]);
    assert_eq!(
        state_value(&initial, "pid").and_then(|value| value.parse::<u32>().ok()),
        Some(sess.pid)
    );
    assert_eq!(state_value(&initial, "wl_socket"), Some("wayland-0"));
    assert!(state_value(&initial, "session_time")
        .and_then(|value| value.parse::<u64>().ok())
        .is_some_and(|value| value > 0));
    assert_eq!(state_value(&initial, "output_name"), Some("HEADLESS-1"));
    assert_eq!(state_value(&initial, "output_width"), Some("320"));
    assert_eq!(state_value(&initial, "output_height"), Some("240"));
    assert_eq!(state_value(&initial, "output_scale"), Some("1"));
    assert_eq!(state_value(&initial, "pointer_x"), Some("-1"));
    assert_eq!(state_value(&initial, "pointer_y"), Some("-1"));

    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_title("alpha-title");
    client.set_app_id("pikes.alpha");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    let layout = wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible && entries[0].focused,
        "one visible focused window",
    );
    let key = layout[0].key();
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 1,
        "window metadata line",
    );
    let windows = parse_state_windows(&response);
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].key, key);
    assert!(windows[0].id > 0, "window id must be nonzero");
    assert_eq!(windows[0].workspace, 1);
    assert!(windows[0].visible);
    assert!(windows[0].focused);
    assert!(!windows[0].floating);
    assert_eq!(windows[0].fullscreen, 0);
    assert!(response
        .lines()
        .any(|line| line.starts_with(&format!("window={key},"))));

    // The existing adapter parser still accepts the extended state response.
    let (ok, stdout, stderr) = run_adapter(&sess.runtime_dir, &["--once"]);
    assert!(ok, "adapter --once failed: {stderr}");
    assert!(
        stdout.starts_with("{\"type\":\"state\""),
        "unexpected adapter state: {stdout}"
    );
    assert!(stdout.contains(&format!("\"id\":\"{key}\"")));
    assert!(stdout.contains("\"title\":\"alpha-title\""));
    assert!(stdout.contains("\"appId\":\"pikes.alpha\""));
}

#[test]
fn omarchy_window_commands_drive_wm_and_reject_invalid_input() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut first = WmFixtureClient::connect(&sess.socket_path, true).expect("connect first");
    first.set_title("alpha-title");
    first.set_app_id("pikes.alpha");
    first
        .commit_solid(COL_A, 320, 240, T)
        .expect("first commit");
    wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible && entries[0].focused,
        "first window",
    );

    let mut second = WmFixtureClient::connect(&sess.socket_path, true).expect("connect second");
    second.set_title("beta-title");
    second.set_app_id("pikes.beta");
    second
        .commit_solid(COL_B, 320, 240, T)
        .expect("second commit");
    let layout = wait_layout(
        &sess,
        |entries| {
            entries.len() == 2
                && entries
                    .iter()
                    .all(|entry| entry.visible && entry.tile_w == 160)
                && entries[1].focused
        },
        "two tiled windows",
    );
    let key_a = layout[0].key();
    let key_b = layout[1].key();
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 2,
        "two window metadata lines",
    );
    let windows = parse_state_windows(&response);
    let win_a = windows
        .iter()
        .find(|window| window.key == key_a)
        .expect("window a metadata")
        .clone();
    let win_b = windows
        .iter()
        .find(|window| window.key == key_b)
        .expect("window b metadata")
        .clone();
    assert!(win_a.id > 0 && win_b.id > 0);
    assert_ne!(win_a.id, win_b.id);
    assert!(!win_a.floating && !win_b.floating);
    assert_eq!((win_a.fullscreen, win_b.fullscreen), (0, 0));
    assert_eq!(sess.status()["wm_focus"], key_b);

    // Explicit focus by stable window id.
    let response = ctl_ok(&sess, &format!("omarchy-focus-window {}", win_a.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-focus-window {}", win_a.id)
    );
    wait_layout(
        &sess,
        |entries| {
            entries.iter().filter(|entry| entry.focused).count() == 1
                && entries
                    .iter()
                    .any(|entry| entry.key() == key_a && entry.focused)
        },
        "focus explicit window a",
    );
    assert_eq!(sess.status()["wm_focus"], key_a);

    // Directional focus between the two tiled columns.
    let response = ctl_ok(&sess, "omarchy-focus-direction right");
    assert_eq!(response.trim_end(), "ok wm-focus-direction right");
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .any(|entry| entry.key() == key_b && entry.focused)
        },
        "focus direction right to b",
    );
    assert_eq!(sess.status()["wm_focus"], key_b);
    let response = ctl_ok(&sess, "omarchy-focus-direction left");
    assert_eq!(response.trim_end(), "ok wm-focus-direction left");
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .any(|entry| entry.key() == key_a && entry.focused)
        },
        "focus direction left to a",
    );
    assert_eq!(sess.status()["wm_focus"], key_a);

    // Move b to workspace 2 without following: workspace stays 1 and b hides.
    let response = ctl_ok(
        &sess,
        &format!("omarchy-move-window {} 2 nofollow", win_b.id),
    );
    assert_eq!(
        response.trim_end(),
        format!("ok wm-move-window {} 2 nofollow", win_b.id)
    );
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .any(|entry| entry.key() == key_b && entry.workspace == 2 && !entry.visible)
                && entries
                    .iter()
                    .any(|entry| entry.key() == key_a && entry.workspace == 1 && entry.visible)
        },
        "move b to workspace 2 without follow",
    );
    wait_workspace(&sess, "1", "nofollow keeps workspace 1");
    let response = wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_b && window.workspace == 2 && !window.visible)
        },
        "state b hidden on workspace 2",
    );
    let windows = parse_state_windows(&response);
    let state_b = windows
        .iter()
        .find(|window| window.key == key_b)
        .expect("b metadata");
    assert_eq!(state_b.workspace, 2);
    assert!(!state_b.visible);
    let state_a = windows
        .iter()
        .find(|window| window.key == key_a)
        .expect("a metadata");
    assert_eq!(state_a.workspace, 1);
    assert!(state_a.visible);
    assert_eq!(sess.status()["wm_focus"], key_a);

    // Move a to workspace 2 following it: workspace switches and a is focused.
    let response = ctl_ok(&sess, &format!("omarchy-move-window {} 2 follow", win_a.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-move-window {} 2 follow", win_a.id)
    );
    wait_workspace(&sess, "2", "follow switches to workspace 2");
    wait_layout(
        &sess,
        |entries| {
            entries.iter().filter(|entry| entry.workspace == 2).count() == 2
                && entries
                    .iter()
                    .any(|entry| entry.key() == key_a && entry.visible && entry.focused)
        },
        "move a following to workspace 2",
    );
    wait_state(
        &sess,
        |state| {
            let windows = parse_state_windows(state);
            windows.len() == 2
                && windows
                    .iter()
                    .all(|window| window.workspace == 2 && window.visible)
        },
        "both windows visible on workspace 2",
    );
    assert_eq!(sess.status()["wm_focus"], key_a);

    // Floating toggle changes window metadata and returns to tiled.
    let response = ctl_ok(&sess, &format!("omarchy-toggle-float {}", win_a.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-toggle-float {}", win_a.id)
    );
    let response = wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_a && window.floating)
        },
        "window a floating",
    );
    let windows = parse_state_windows(&response);
    let state_a = windows
        .iter()
        .find(|window| window.key == key_a)
        .expect("a metadata");
    assert!(state_a.floating);
    assert_eq!(state_a.fullscreen, 0);
    assert_eq!(state_a.workspace, 2);
    ctl_ok(&sess, &format!("omarchy-toggle-float {}", win_a.id));
    wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_a && !window.floating)
        },
        "window a tiled again",
    );

    // Fullscreen toggle on the focused visible window changes metadata/layout.
    let response = ctl_ok(&sess, &format!("omarchy-toggle-fullscreen {}", win_a.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-toggle-fullscreen {}", win_a.id)
    );
    let response = wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_a && window.fullscreen == 2)
        },
        "window a fullscreen",
    );
    let windows = parse_state_windows(&response);
    let state_a = windows
        .iter()
        .find(|window| window.key == key_a)
        .expect("a metadata");
    assert_eq!(state_a.fullscreen, 2);
    assert!(!state_a.floating);
    wait_layout(
        &sess,
        |entries| {
            entries.iter().any(|entry| {
                entry.key() == key_a && entry.visible && entry.tile_w == 320 && entry.tile_h == 240
            })
        },
        "fullscreen a covers output",
    );
    ctl_ok(&sess, &format!("omarchy-toggle-fullscreen {}", win_a.id));
    wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_a && window.fullscreen == 0)
        },
        "window a leaves fullscreen",
    );

    // Explicit fullscreen-state command (none/maximized/fullscreen) and resize.
    ctl_ok(&sess, &format!("omarchy-focus-window {}", win_b.id));
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .any(|entry| entry.key() == key_b && entry.focused)
        },
        "focus b before set-fullscreen",
    );
    let response = ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen {} fullscreen", win_b.id),
    );
    assert_eq!(
        response.trim_end(),
        format!("ok wm-set-fullscreen {} fullscreen", win_b.id)
    );
    wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_b && window.fullscreen == 2)
        },
        "window b set fullscreen",
    );
    wait_layout(
        &sess,
        |entries| {
            entries.iter().any(|entry| {
                entry.key() == key_b
                    && entry.visible
                    && entry.x == 0
                    && entry.y == 0
                    && entry.tile_w == 320
                    && entry.tile_h == 240
            })
        },
        "set-fullscreen b covers output",
    );
    let response = ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen {} maximized", win_b.id),
    );
    assert_eq!(
        response.trim_end(),
        format!("ok wm-set-fullscreen {} maximized", win_b.id)
    );
    wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_b && window.fullscreen == 1)
        },
        "window b set maximized flag",
    );
    let response = ctl_ok(&sess, &format!("omarchy-set-fullscreen {} none", win_b.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-set-fullscreen {} none", win_b.id)
    );
    wait_state(
        &sess,
        |state| {
            parse_state_windows(state)
                .iter()
                .any(|window| window.key == key_b && window.fullscreen == 0)
        },
        "window b fullscreen none",
    );
    let layout_before = wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .filter(|entry| entry.visible)
                .all(|entry| entry.tile_w == 160 && entry.tile_h == 240)
                && entries.iter().filter(|entry| entry.visible).count() == 2
        },
        "two tiled columns before resize",
    );
    let left_key = layout_before
        .iter()
        .filter(|entry| entry.visible)
        .min_by_key(|entry| entry.x)
        .expect("left tile")
        .key();
    let right_key = layout_before
        .iter()
        .filter(|entry| entry.visible)
        .max_by_key(|entry| entry.x)
        .expect("right tile")
        .key();
    assert_ne!(left_key, right_key);
    let response = ctl_ok(&sess, &format!("omarchy-resize-window {} -80 0", win_b.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-resize-window {} -80 0", win_b.id)
    );
    wait_layout(
        &sess,
        |entries| {
            entries.iter().any(|entry| {
                entry.key() == left_key
                    && entry.visible
                    && entry.tile_w == 80
                    && entry.tile_h == 240
            }) && entries.iter().any(|entry| {
                entry.key() == right_key
                    && entry.visible
                    && entry.tile_w == 240
                    && entry.tile_h == 240
            })
        },
        "resize window b grows focused column",
    );
    let response = ctl_ok(&sess, &format!("omarchy-resize-window {} 80 0", win_b.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-resize-window {} 80 0", win_b.id)
    );
    wait_layout(
        &sess,
        |entries| {
            entries
                .iter()
                .filter(|entry| entry.visible)
                .all(|entry| entry.tile_w == 160 && entry.tile_h == 240)
        },
        "resize window b restores tiled columns",
    );

    // Malformed, out-of-range and unknown-target commands fail without mutation.
    let baseline_state = sess.ctl("omarchy-state");
    let baseline_status = sess.status();
    let non_focused_resize = format!("omarchy-resize-window {} 10 0", win_a.id);
    for (command, expected) in [
        (
            "omarchy-focus-window",
            "err usage: omarchy-focus-window WINDOW_ID",
        ),
        (
            "omarchy-focus-window 1 extra",
            "err usage: omarchy-focus-window WINDOW_ID",
        ),
        ("omarchy-focus-window abc", "err invalid window id"),
        ("omarchy-focus-window 999999", "err unknown window"),
        (
            "omarchy-focus-direction",
            "err usage: omarchy-focus-direction left|right|up|down",
        ),
        (
            "omarchy-focus-direction right extra",
            "err usage: omarchy-focus-direction left|right|up|down",
        ),
        (
            "omarchy-focus-direction sideways",
            "err invalid focus direction",
        ),
        (
            "omarchy-move-window",
            "err usage: omarchy-move-window WINDOW_ID WORKSPACE [follow|nofollow]",
        ),
        (
            "omarchy-move-window 1",
            "err usage: omarchy-move-window WINDOW_ID WORKSPACE [follow|nofollow]",
        ),
        (
            "omarchy-move-window 1 2 follow extra",
            "err usage: omarchy-move-window WINDOW_ID WORKSPACE [follow|nofollow]",
        ),
        ("omarchy-move-window abc 2", "err invalid window id"),
        ("omarchy-move-window 1 abc", "err invalid workspace"),
        ("omarchy-move-window 1 0", "err workspace out of range"),
        ("omarchy-move-window 1 11", "err workspace out of range"),
        (
            "omarchy-move-window 1 2 sideways",
            "err invalid follow mode",
        ),
        ("omarchy-move-window 999999 2", "err unknown window"),
        (
            "omarchy-tag-window",
            "err usage: omarchy-tag-window WINDOW_ID +|-NAME",
        ),
        (
            "omarchy-tag-window 1",
            "err usage: omarchy-tag-window WINDOW_ID +|-NAME",
        ),
        (
            "omarchy-tag-window 1 +ok extra",
            "err usage: omarchy-tag-window WINDOW_ID +|-NAME",
        ),
        ("omarchy-tag-window abc +ok", "err invalid window id"),
        ("omarchy-tag-window 1 ok", "err invalid window tag"),
        ("omarchy-tag-window 1 +", "err invalid window tag"),
        (
            "omarchy-tag-window 1 +bad name",
            "err usage: omarchy-tag-window WINDOW_ID +|-NAME",
        ),
        ("omarchy-tag-window 1 +bad/name", "err invalid window tag"),
        ("omarchy-tag-window 999999 +ok", "err unknown window"),
        (
            "omarchy-close-window",
            "err usage: omarchy-close-window WINDOW_ID",
        ),
        ("omarchy-close-window abc", "err invalid window id"),
        ("omarchy-close-window 999999", "err unknown window"),
        (
            "omarchy-toggle-float",
            "err usage: omarchy-toggle-float WINDOW_ID",
        ),
        ("omarchy-toggle-float 999999", "err unknown window"),
        (
            "omarchy-toggle-fullscreen",
            "err usage: omarchy-toggle-fullscreen WINDOW_ID",
        ),
        ("omarchy-toggle-fullscreen 999999", "err unknown window"),
        (
            "omarchy-set-fullscreen",
            "err usage: omarchy-set-fullscreen WINDOW_ID none|maximized|fullscreen",
        ),
        (
            "omarchy-set-fullscreen 1",
            "err usage: omarchy-set-fullscreen WINDOW_ID none|maximized|fullscreen",
        ),
        (
            "omarchy-set-fullscreen 1 fullscreen extra",
            "err usage: omarchy-set-fullscreen WINDOW_ID none|maximized|fullscreen",
        ),
        (
            "omarchy-set-fullscreen abc fullscreen",
            "err invalid window id",
        ),
        (
            "omarchy-set-fullscreen 1 sideways",
            "err invalid fullscreen mode",
        ),
        (
            "omarchy-set-fullscreen 999999 fullscreen",
            "err unknown window",
        ),
        (
            "omarchy-set-fullscreen-state",
            "err usage: omarchy-set-fullscreen-state WINDOW_ID INTERNAL CLIENT toggle|set|unset",
        ),
        (
            "omarchy-set-fullscreen-state 1 0 2",
            "err usage: omarchy-set-fullscreen-state WINDOW_ID INTERNAL CLIENT toggle|set|unset",
        ),
        (
            "omarchy-set-fullscreen-state 1 0 2 set extra",
            "err usage: omarchy-set-fullscreen-state WINDOW_ID INTERNAL CLIENT toggle|set|unset",
        ),
        (
            "omarchy-set-fullscreen-state abc 0 2 set",
            "err invalid window id",
        ),
        (
            "omarchy-set-fullscreen-state 1 x 2 set",
            "err invalid fullscreen state",
        ),
        (
            "omarchy-set-fullscreen-state 1 0 2 bogus",
            "err invalid fullscreen action",
        ),
        (
            "omarchy-set-fullscreen-state 999999 0 2 set",
            "err unknown window",
        ),
        (
            "omarchy-set-window-opaque",
            "err usage: omarchy-set-window-opaque WINDOW_ID true|false|toggle",
        ),
        (
            "omarchy-set-window-opaque 1",
            "err usage: omarchy-set-window-opaque WINDOW_ID true|false|toggle",
        ),
        (
            "omarchy-set-window-opaque 1 true extra",
            "err usage: omarchy-set-window-opaque WINDOW_ID true|false|toggle",
        ),
        (
            "omarchy-set-window-opaque abc true",
            "err invalid window id",
        ),
        (
            "omarchy-set-window-opaque 1 sideways",
            "err invalid opaque action",
        ),
        (
            "omarchy-set-window-opaque 999999 true",
            "err unknown window",
        ),
        (
            "omarchy-resize-window",
            "err usage: omarchy-resize-window WINDOW_ID DX DY",
        ),
        (
            "omarchy-resize-window 1 -80",
            "err usage: omarchy-resize-window WINDOW_ID DX DY",
        ),
        (
            "omarchy-resize-window 1 -80 0 extra",
            "err usage: omarchy-resize-window WINDOW_ID DX DY",
        ),
        ("omarchy-resize-window abc -80 0", "err invalid window id"),
        ("omarchy-resize-window 1 abc 0", "err invalid resize delta"),
        ("omarchy-resize-window 1 10 abc", "err invalid resize delta"),
        ("omarchy-resize-window 1 0 0", "err invalid resize delta"),
        ("omarchy-resize-window 1 1025 0", "err invalid resize delta"),
        (
            "omarchy-resize-window 1 0 -1025",
            "err invalid resize delta",
        ),
        (
            "omarchy-resize-window 1 2147483648 0",
            "err invalid resize delta",
        ),
        ("omarchy-resize-window 999999 10 0", "err unknown window"),
        (non_focused_resize.as_str(), "err window not focused"),
    ] {
        let response = sess.ctl(command);
        assert_eq!(response.trim_end(), expected, "ctl {command:?}");
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    let status_after = sess.status();
    assert_eq!(status_after["workspace"], baseline_status["workspace"]);
    assert_eq!(status_after["wm_focus"], baseline_status["wm_focus"]);
    assert_eq!(status_after["wm_layout"], baseline_status["wm_layout"]);

    // Close request reaches the target client; removal follows client destroy.
    let response = ctl_ok(&sess, &format!("omarchy-close-window {}", win_b.id));
    assert_eq!(
        response.trim_end(),
        format!("ok wm-close-window {}", win_b.id)
    );
    second.wait_close(T).expect("window b receives close");
    assert_eq!(second.close_count(), 1);
    let retained = parse_state_windows(&sess.ctl("omarchy-state"));
    assert!(retained.iter().any(|window| window.key == key_b));
    second.destroy_surface().expect("destroy window b");
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 1,
        "window b removed after destroy",
    );
    let windows = parse_state_windows(&response);
    assert_eq!(windows[0].key, key_a);
    wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].key() == key_a && entries[0].focused,
        "a remains after b is destroyed",
    );
}

#[test]
fn omarchy_fullscreen_state_command_controls_internal_and_client() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_title("alpha");
    a.set_app_id("pikes.alpha");
    a.commit_solid(COL_A, 320, 240, T).expect("commit a");
    let one = wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible,
        "alpha mapped",
    );
    let key_a = one[0].key();
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_title("beta");
    b.set_app_id("pikes.beta");
    b.commit_solid(COL_B, 320, 240, T).expect("commit b");
    let two = wait_layout(
        &sess,
        |entries| {
            entries.len() == 2
                && entries
                    .iter()
                    .all(|entry| entry.visible && entry.tile_w == 160)
        },
        "two tiled columns",
    );
    let key_b = two
        .iter()
        .map(WmLayoutEntry::key)
        .find(|key| *key != key_a)
        .expect("beta key");
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 2,
        "two window metadata lines",
    );
    let id_b = parse_state_windows(&response)
        .iter()
        .find(|window| window.key == key_b)
        .expect("beta state")
        .id;
    let modes = |sess: &SessionProc, expected: (u8, u8), what: &str| {
        let state = wait_state(
            sess,
            |state| {
                parse_state_windows(state).iter().any(|window| {
                    window.key == key_b
                        && window.fullscreen == expected.0
                        && window.fullscreen_client == expected.1
                })
            },
            what,
        );
        let window = parse_state_windows(&state)
            .into_iter()
            .find(|window| window.key == key_b)
            .expect("beta metadata");
        (window.fullscreen, window.fullscreen_client)
    };
    let tiled = |sess: &SessionProc, what: &str| {
        wait_layout(
            sess,
            |entries| {
                entries.len() == 2
                    && entries
                        .iter()
                        .all(|entry| entry.visible && entry.tile_w == 160)
            },
            what,
        );
    };
    let full = |sess: &SessionProc, what: &str| {
        wait_layout(
            sess,
            |entries| {
                entries.iter().any(|entry| {
                    entry.key() == key_b
                        && entry.visible
                        && entry.x == 0
                        && entry.y == 0
                        && entry.tile_w == 320
                        && entry.tile_h == 240
                })
            },
            what,
        );
    };
    assert_eq!(modes(&sess, (0, 0), "initial fullscreen modes"), (0, 0));
    let response = ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 0 2 set"),
    );
    assert_eq!(
        response.trim_end(),
        format!("ok wm-set-fullscreen-state {id_b} 0 2 set")
    );
    assert_eq!(modes(&sess, (0, 2), "client-only fullscreen"), (0, 2));
    tiled(&sess, "client-only fullscreen keeps tiled geometry");
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 0 2 toggle"),
    );
    assert_eq!(modes(&sess, (0, 0), "toggle clears matching pair"), (0, 0));
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 0 2 toggle"),
    );
    assert_eq!(modes(&sess, (0, 2), "toggle reapplies pair"), (0, 2));
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 0 2 unset"),
    );
    assert_eq!(modes(&sess, (0, 0), "unset clears matching pair"), (0, 0));
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 0 2 unset"),
    );
    assert_eq!(modes(&sess, (0, 0), "unset away from pair no-ops"), (0, 0));
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} -1 2 set"),
    );
    assert_eq!(modes(&sess, (0, 2), "keep internal axis"), (0, 2));
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 2 2 set"),
    );
    assert_eq!(
        modes(&sess, (2, 2), "internal and client fullscreen"),
        (2, 2)
    );
    full(&sess, "internal fullscreen covers output");
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 0 -1 set"),
    );
    assert_eq!(modes(&sess, (0, 2), "keep client axis"), (0, 2));
    tiled(&sess, "clearing internal restores tiled geometry");
    ctl_ok(
        &sess,
        &format!("omarchy-set-fullscreen-state {id_b} 3 -2 set"),
    );
    assert_eq!(modes(&sess, (2, 0), "raw values clamp to 0..=2"), (2, 0));
    full(&sess, "clamped internal fullscreen covers output");
    ctl_ok(&sess, &format!("omarchy-set-fullscreen {id_b} fullscreen"));
    assert_eq!(
        modes(&sess, (2, 2), "legacy single mode syncs both"),
        (2, 2)
    );
    ctl_ok(&sess, &format!("omarchy-set-fullscreen {id_b} none"));
    assert_eq!(modes(&sess, (0, 0), "legacy clear syncs both"), (0, 0));
    tiled(&sess, "legacy clear restores tiled geometry");
}

#[test]
fn omarchy_window_tag_commands_are_idempotent_bounded_and_report_truth() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.alpha");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    let layout = wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible && entries[0].focused,
        "one visible focused window",
    );
    let key = layout[0].key();
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 1,
        "window metadata line",
    );
    let id = parse_state_windows(&response)[0].id;
    let baseline_status = sess.status();
    let add = format!("omarchy-tag-window {id} +omarchy-minimized-from-1");
    assert_eq!(
        ctl_ok(&sess, &add).trim_end(),
        format!("ok wm-tag-window {id} +omarchy-minimized-from-1")
    );
    let tagged = wait_state(
        &sess,
        |state| {
            state
                .lines()
                .any(|line| line == format!("window_tags={key},omarchy-minimized-from-1"))
        },
        "authority tag applied",
    );
    assert_eq!(sess.status()["wm_layout"], baseline_status["wm_layout"]);
    assert_eq!(sess.status()["wm_focus"], baseline_status["wm_focus"]);
    assert_eq!(
        ctl_ok(&sess, &add).trim_end(),
        format!("ok wm-tag-window {id} +omarchy-minimized-from-1")
    );
    assert_eq!(sess.ctl("omarchy-state"), tagged);
    let absent = format!("omarchy-tag-window {id} -omarchy-minimized-from-2");
    assert_eq!(
        ctl_ok(&sess, &absent).trim_end(),
        format!("ok wm-tag-window {id} -omarchy-minimized-from-2")
    );
    assert_eq!(sess.ctl("omarchy-state"), tagged);
    let add_two = format!("omarchy-tag-window {id} +omarchy-minimized-from-2");
    ctl_ok(&sess, &add_two);
    let remove_one = format!("omarchy-tag-window {id} -omarchy-minimized-from-1");
    assert_eq!(
        ctl_ok(&sess, &remove_one).trim_end(),
        format!("ok wm-tag-window {id} -omarchy-minimized-from-1")
    );
    wait_state(
        &sess,
        |state| {
            state
                .lines()
                .any(|line| line == format!("window_tags={key},omarchy-minimized-from-2"))
        },
        "old workspace tag removed",
    );
    ctl_ok(
        &sess,
        &format!("omarchy-tag-window {id} -omarchy-minimized-from-2"),
    );
    for index in 0..8 {
        ctl_ok(&sess, &format!("omarchy-tag-window {id} +tag-{index}"));
    }
    let full = sess.ctl("omarchy-state");
    assert_eq!(
        sess.ctl(&format!("omarchy-tag-window {id} +tag-overflow"))
            .trim_end(),
        "err window tag limit"
    );
    assert_eq!(sess.ctl("omarchy-state"), full);
    assert_eq!(
        sess.ctl(&format!("omarchy-tag-window {id} -tag-overflow"))
            .trim_end(),
        format!("ok wm-tag-window {id} -tag-overflow")
    );
    assert_eq!(sess.ctl("omarchy-state"), full);
    assert_eq!(sess.status()["wm_layout"], baseline_status["wm_layout"]);
}

#[test]
fn omarchy_window_opaque_toggle_reports_effective_state_and_is_bounded() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.opaque");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    let layout = wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible && entries[0].focused,
        "one window",
    );
    let key = layout[0].key();
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 1,
        "window metadata",
    );
    let id = parse_state_windows(&response)[0].id;
    assert!(response.contains(&format!("window_opacity={key},1000,1000,0")));
    let baseline_layout = sess.status()["wm_layout"].clone();
    assert_eq!(
        ctl_ok(&sess, &format!("omarchy-set-window-opaque {id} true")).trim_end(),
        format!("ok wm-set-window-opaque {id} true")
    );
    let opaque = wait_state(
        &sess,
        |state| state.contains(&format!("window_opacity={key},1000,1000,1")),
        "window opaque",
    );
    assert_eq!(sess.status()["wm_layout"], baseline_layout);
    assert_eq!(
        ctl_ok(&sess, &format!("omarchy-set-window-opaque {id} toggle")).trim_end(),
        format!("ok wm-set-window-opaque {id} false")
    );
    let transparent = wait_state(
        &sess,
        |state| state.contains(&format!("window_opacity={key},1000,1000,0")),
        "window transparent again",
    );
    assert_ne!(opaque, transparent);
    assert_eq!(
        ctl_ok(&sess, &format!("omarchy-set-window-opaque {id} false")).trim_end(),
        format!("ok wm-set-window-opaque {id} false")
    );
    assert_eq!(sess.ctl("omarchy-state"), transparent);
    assert_eq!(
        ctl_ok(&sess, &format!("omarchy-set-window-opaque {id} toggle")).trim_end(),
        format!("ok wm-set-window-opaque {id} true")
    );
    assert_eq!(
        ctl_ok(&sess, &format!("omarchy-set-window-opaque {id} toggle")).trim_end(),
        format!("ok wm-set-window-opaque {id} false")
    );
}

#[test]
fn omarchy_workspace_relative_and_previous_commands_are_bounded() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    ctl_ok(&sess, "omarchy-workspace 2");
    wait_workspace(&sess, "2", "workspace 2");
    assert_eq!(
        ctl_ok(&sess, "omarchy-workspace-previous").trim_end(),
        "ok wm-workspace-previous"
    );
    wait_workspace(&sess, "1", "previous returns workspace 1");
    assert_eq!(
        ctl_ok(&sess, "omarchy-workspace-relative +1").trim_end(),
        "ok wm-workspace-relative +1"
    );
    wait_workspace(&sess, "2", "relative +1 moves workspace 2");
    assert_eq!(
        ctl_ok(&sess, "omarchy-workspace-relative -1").trim_end(),
        "ok wm-workspace-relative -1"
    );
    wait_workspace(&sess, "1", "relative -1 returns workspace 1");
    assert_eq!(
        ctl_ok(&sess, "omarchy-workspace-relative 1").trim_end(),
        "ok wm-workspace-relative +1"
    );
    wait_workspace(&sess, "2", "bare relative 1 accepted");
    let baseline_state = sess.ctl("omarchy-state");
    let baseline_workspace = sess.status()["workspace"].clone();
    for (command, expected) in [
        (
            "omarchy-workspace-relative",
            "err usage: omarchy-workspace-relative +|-N",
        ),
        (
            "omarchy-workspace-relative +1 extra",
            "err usage: omarchy-workspace-relative +|-N",
        ),
        (
            "omarchy-workspace-relative 0",
            "err invalid workspace delta",
        ),
        (
            "omarchy-workspace-relative +0",
            "err invalid workspace delta",
        ),
        (
            "omarchy-workspace-relative +10",
            "err invalid workspace delta",
        ),
        (
            "omarchy-workspace-relative m+1",
            "err invalid workspace delta",
        ),
        (
            "omarchy-workspace-relative ++1",
            "err invalid workspace delta",
        ),
        (
            "omarchy-workspace-relative -",
            "err invalid workspace delta",
        ),
        (
            "omarchy-workspace-previous extra",
            "err usage: omarchy-workspace-previous",
        ),
    ] {
        assert_eq!(sess.ctl(command).trim_end(), expected, "ctl {command:?}");
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    assert_eq!(sess.status()["workspace"], baseline_workspace);
}

#[test]
fn omarchy_global_shortcut_command_is_bounded_and_truthful() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let baseline_state = sess.ctl("omarchy-state");
    for command in [
        "omarchy-global-shortcut",
        "omarchy-global-shortcut omarchy:menu.root extra",
    ] {
        assert_eq!(
            sess.ctl(command).trim_end(),
            "err usage: omarchy-global-shortcut TARGET",
            "ctl {command:?}"
        );
    }
    let overlong = format!("omarchy-global-shortcut omarchy:{}", "a".repeat(129));
    for command in [
        "omarchy-global-shortcut omarchy".to_string(),
        "omarchy-global-shortcut :menu.root".to_string(),
        "omarchy-global-shortcut omarchy:".to_string(),
        "omarchy-global-shortcut omarchy:bad;name".to_string(),
        "omarchy-global-shortcut omarchy:bad/name".to_string(),
        "omarchy-global-shortcut omarchy:bad\"name".to_string(),
        overlong,
    ] {
        assert_eq!(
            sess.ctl(&command).trim_end(),
            "err invalid global shortcut target",
            "ctl {command:?}"
        );
    }
    // No live shortcut resource matches, but the dispatch is accepted like
    // Hyprland's `ok` reply and never claims the shortcut action ran.
    for command in [
        "omarchy-global-shortcut omarchy:menu.root",
        "omarchy-global-shortcut omarchy:panelAt.right:1",
    ] {
        assert_eq!(
            sess.ctl(command).trim_end(),
            "ok global-shortcut",
            "ctl {command:?}"
        );
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
}

#[test]
fn omarchy_window_commands_fail_closed_without_wm() {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let baseline_state = sess.ctl("omarchy-state");
    assert_eq!(state_value(&baseline_state, "wm"), Some("0"));
    let baseline_workspace = sess.status()["workspace"].clone();
    for command in [
        "omarchy-focus-window 1",
        "omarchy-focus-direction right",
        "omarchy-workspace-relative +1",
        "omarchy-workspace-previous",
        "omarchy-move-window 1 2 follow",
        "omarchy-tag-window 1 +omarchy-minimized-from-1",
        "omarchy-close-window 1",
        "omarchy-toggle-float 1",
        "omarchy-toggle-fullscreen 1",
        "omarchy-set-fullscreen 1 fullscreen",
        "omarchy-set-fullscreen-state 1 0 2 set",
        "omarchy-set-window-opaque 1 true",
        "omarchy-resize-window 1 -80 0",
        "omarchy-adapter-action universal_paste",
        "omarchy-global-shortcut omarchy:menu.root",
        "omarchy-pointer-warp 10 10",
        "omarchy-end-interaction",
    ] {
        let response = sess.ctl(command);
        assert_eq!(response.trim_end(), "err wm disabled", "ctl {command:?}");
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    assert_eq!(sess.status()["workspace"], baseline_workspace);
}

#[test]
fn omarchy_window_commands_reject_while_locked() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client.set_app_id("pikes.alpha");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit solid");
    wait_layout(
        &sess,
        |entries| entries.len() == 1 && entries[0].visible && entries[0].focused,
        "one visible focused window",
    );
    let response = wait_state(
        &sess,
        |state| parse_state_windows(state).len() == 1,
        "window metadata line",
    );
    let id = parse_state_windows(&response)[0].id;

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
        },
        T,
        "session locked",
    );
    let baseline_state = sess.ctl("omarchy-state");
    let baseline_workspace = sess.status()["workspace"].clone();
    for command in [
        format!("omarchy-focus-window {id}"),
        "omarchy-focus-direction right".to_string(),
        "omarchy-workspace-relative +1".to_string(),
        "omarchy-workspace-previous".to_string(),
        format!("omarchy-move-window {id} 2 follow"),
        format!("omarchy-tag-window {id} +omarchy-minimized-from-1"),
        format!("omarchy-close-window {id}"),
        format!("omarchy-toggle-float {id}"),
        format!("omarchy-toggle-fullscreen {id}"),
        format!("omarchy-set-fullscreen {id} fullscreen"),
        format!("omarchy-set-fullscreen-state {id} 0 2 set"),
        format!("omarchy-set-window-opaque {id} true"),
        format!("omarchy-resize-window {id} -80 0"),
        "omarchy-adapter-action universal_paste".to_string(),
        "omarchy-global-shortcut omarchy:menu.root".to_string(),
        "omarchy-pointer-warp 10 10".to_string(),
        "omarchy-end-interaction".to_string(),
    ] {
        let response = sess.ctl(&command);
        assert_eq!(response.trim_end(), "err locked", "ctl {command:?}");
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    assert_eq!(sess.status()["workspace"], baseline_workspace);
    lock.unlock_and_destroy().expect("unlock");
}

#[test]
fn omarchy_end_interaction_is_bounded_idle_noop() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let baseline_state = sess.ctl("omarchy-state");
    let baseline = sess.status();
    for command in [
        "omarchy-end-interaction extra",
        "omarchy-end-interaction extra args",
    ] {
        assert_eq!(
            sess.ctl(command).trim_end(),
            "err usage: omarchy-end-interaction",
            "ctl {command:?}"
        );
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    let reply = ctl_ok(&sess, "omarchy-end-interaction");
    assert_eq!(reply.trim_end(), "ok wm-end-interaction");
    assert_eq!(
        sess.ctl("omarchy-end-interaction").trim_end(),
        "ok wm-end-interaction"
    );
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    let status = sess.status();
    for key in [
        "authority_state_generation",
        "layout_generation",
        "scene_generation",
    ] {
        assert_eq!(status[key], baseline[key], "{key}");
    }
    sess.quit();
}

#[test]
fn omarchy_pointer_warp_moves_pointer_focus_and_rejects_invalid_input() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut first = WmFixtureClient::connect(&sess.socket_path, true).expect("connect first");
    first.set_title("alpha-title");
    first.set_app_id("pikes.alpha");
    first
        .commit_solid(COL_A, 320, 240, T)
        .expect("first commit");
    let mut second = WmFixtureClient::connect(&sess.socket_path, true).expect("connect second");
    second.set_title("beta-title");
    second.set_app_id("pikes.beta");
    second
        .commit_solid(COL_B, 320, 240, T)
        .expect("second commit");
    let layout = wait_layout(
        &sess,
        |entries| {
            entries.len() == 2
                && entries
                    .iter()
                    .all(|entry| entry.visible && entry.tile_w == 160 && entry.tile_h == 240)
                && entries[1].focused
        },
        "two tiled windows",
    );
    let first_key = layout[0].key();
    let second_key = layout[1].key();
    let second_local = ((layout[1].tile_w / 2) as f64, (layout[1].tile_h / 2) as f64);
    let first_local = ((layout[0].tile_w / 2) as f64, (layout[0].tile_h / 2) as f64);
    let (second_x, second_y) = (
        layout[1].x + layout[1].tile_w as i32 / 2,
        layout[1].y + layout[1].tile_h as i32 / 2,
    );
    let (first_x, first_y) = (
        layout[0].x + layout[0].tile_w as i32 / 2,
        layout[0].y + layout[0].tile_h as i32 / 2,
    );

    let baseline = sess.ctl("omarchy-state");
    let baseline_generation = sess.status()["authority_state_generation"]
        .parse::<u64>()
        .expect("authority state generation");
    for (command, expected) in [
        (
            "omarchy-pointer-warp",
            "err usage: omarchy-pointer-warp X Y",
        ),
        (
            "omarchy-pointer-warp 10",
            "err usage: omarchy-pointer-warp X Y",
        ),
        (
            "omarchy-pointer-warp 10 20 30",
            "err usage: omarchy-pointer-warp X Y",
        ),
        (
            "omarchy-pointer-warp x 10",
            "err invalid pointer coordinate",
        ),
        (
            "omarchy-pointer-warp 10 y",
            "err invalid pointer coordinate",
        ),
        (
            "omarchy-pointer-warp 999999999999 10",
            "err invalid pointer coordinate",
        ),
        ("omarchy-pointer-warp -1 10", "err pointer out of range"),
        ("omarchy-pointer-warp 10 -1", "err pointer out of range"),
        ("omarchy-pointer-warp 320 10", "err pointer out of range"),
        ("omarchy-pointer-warp 319 240", "err pointer out of range"),
    ] {
        assert_eq!(sess.ctl(command).trim_end(), expected, "ctl {command:?}");
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline);
    assert_eq!(sess.status()["pointer_focus"], "-");

    let reply = ctl_ok(
        &sess,
        &format!("omarchy-pointer-warp {second_x} {second_y}"),
    );
    assert_eq!(
        reply.trim_end(),
        format!("ok wm-pointer-warp {second_x} {second_y}")
    );
    let sx = second_x.to_string();
    let sy = second_y.to_string();
    wait_state(
        &sess,
        |state| {
            state_value(state, "pointer_x") == Some(sx.as_str())
                && state_value(state, "pointer_y") == Some(sy.as_str())
                && state_value(state, "focus_key") == Some(second_key.as_str())
        },
        "warp into second window",
    );
    let status = sess.wait_status(
        |s| {
            s["pointer_focus"] == second_key
                && s["keyboard_focus"] == second_key
                && s["wm_focus"] == second_key
                && s["pointer_inside"] == "1"
        },
        T,
        "pointer warp hover focus",
    );
    assert!(
        status["authority_state_generation"]
            .parse::<u64>()
            .expect("generation")
            > baseline_generation
    );
    wait_layout(
        &sess,
        |entries| entries.len() == 2 && entries[1].focused && !entries[0].focused,
        "second window focused by pointer warp",
    );
    second
        .wait_pointer_enter_count(1, T)
        .expect("second pointer enter");
    let enter = second.pointer_enters().last().cloned().expect("enter");
    assert_eq!(enter.surface_id, second.surface_id());
    assert_eq!((enter.x, enter.y), second_local);

    ctl_ok(&sess, &format!("omarchy-pointer-warp {first_x} {first_y}"));
    let fx = first_x.to_string();
    let fy = first_y.to_string();
    wait_state(
        &sess,
        |state| {
            state_value(state, "pointer_x") == Some(fx.as_str())
                && state_value(state, "pointer_y") == Some(fy.as_str())
                && state_value(state, "focus_key") == Some(first_key.as_str())
        },
        "warp into first window",
    );
    sess.wait_status(
        |s| {
            s["pointer_focus"] == first_key
                && s["keyboard_focus"] == first_key
                && s["wm_focus"] == first_key
        },
        T,
        "pointer warp hover focus back",
    );
    first
        .wait_pointer_enter_count(1, T)
        .expect("first pointer enter");
    let enter = first.pointer_enters().last().cloned().expect("enter");
    assert_eq!(enter.surface_id, first.surface_id());
    assert_eq!((enter.x, enter.y), first_local);

    ctl_ok(&sess, "omarchy-pointer-warp 0 0");
    wait_state(
        &sess,
        |state| {
            state_value(state, "pointer_x") == Some("0")
                && state_value(state, "pointer_y") == Some("0")
        },
        "warp origin bounds accepted",
    );
}

fn open_watch(sess: &SessionProc, command: &str) -> UnixStream {
    let mut stream = UnixStream::connect(sess.runtime_dir.join("ctl.sock")).expect("connect ctl");
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .expect("watch read timeout");
    stream.write_all(command.as_bytes()).expect("watch write");
    stream.write_all(b"\n").expect("watch newline");
    stream.shutdown(Shutdown::Write).expect("watch half close");
    stream
}

fn read_watch(mut stream: UnixStream) -> String {
    let mut out = String::new();
    stream.read_to_string(&mut out).expect("watch response");
    out
}

fn state_generation(response: &str) -> u64 {
    state_value(response, "state_generation")
        .and_then(|value| value.parse::<u64>().ok())
        .expect("state_generation line")
}

fn hex_bytes(text: &str) -> String {
    text.bytes().map(|byte| format!("{byte:02x}")).collect()
}

fn watch_until<F: Fn(&str) -> bool>(
    sess: &SessionProc,
    generation: &mut u64,
    what: &str,
    pred: F,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        let response = read_watch(open_watch(
            sess,
            &format!("omarchy-watch {} 2000", *generation),
        ));
        assert!(response.starts_with("ok\n"), "{what}: {response}");
        let next = state_generation(&response);
        if pred(&response) {
            *generation = next;
            return response;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for watch {what}; last={response}"
        );
        if next > *generation {
            *generation = next;
        }
    }
}

#[test]
fn omarchy_watch_immediate_timeout_bounds_and_cancel() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let initial = sess.ctl("omarchy-state");
    let generation = sess.status()["authority_state_generation"]
        .parse::<u64>()
        .expect("authority state generation");
    assert!(!initial.contains("state_generation="), "{initial}");

    for (command, expected) in [
        (
            "omarchy-watch",
            "err usage: omarchy-watch GENERATION TIMEOUT_MS\n",
        ),
        (
            &format!("omarchy-watch {generation} 100 extra"),
            "err usage: omarchy-watch GENERATION TIMEOUT_MS\n",
        ),
        ("omarchy-watch x 100", "err invalid generation\n"),
        ("omarchy-watch -1 100", "err invalid generation\n"),
        (
            &format!("omarchy-watch {generation} 49"),
            "err invalid timeout\n",
        ),
        (
            &format!("omarchy-watch {generation} 2001"),
            "err invalid timeout\n",
        ),
    ] {
        assert_eq!(sess.ctl(command), expected, "watch bounds {command:?}");
    }

    // Bounded timeout returns the current snapshot and generation.
    let timeout_started = Instant::now();
    let response = read_watch(open_watch(
        &sess,
        &format!("omarchy-watch {generation} 120"),
    ));
    let timeout_elapsed = timeout_started.elapsed();
    assert!(response.starts_with("ok\n"), "{response}");
    assert!(response.ends_with("end\n"), "{response}");
    assert_eq!(state_generation(&response), generation);
    assert!(
        timeout_elapsed >= Duration::from_millis(80)
            && timeout_elapsed < Duration::from_millis(500),
        "timeout watch elapsed {timeout_elapsed:?}"
    );

    // A state change wakes a pending watch immediately before its timeout.
    let watch = open_watch(&sess, &format!("omarchy-watch {generation} 2000"));
    let started = Instant::now();
    let moved = sess.ctl("synthetic-pointer-move 11 22");
    assert!(moved.starts_with("ok"), "pointer move: {moved}");
    let response = read_watch(watch);
    let elapsed = started.elapsed();
    assert!(response.starts_with("ok\n"), "{response}");
    assert!(state_generation(&response) > generation, "{response}");
    assert!(response.contains("pointer_x=11\n"), "{response}");
    assert!(response.contains("pointer_y=22\n"), "{response}");
    assert!(
        elapsed < Duration::from_millis(250),
        "immediate watch {elapsed:?}"
    );

    // Saturated connection cap is freed when a pending watch client closes.
    let current = sess.status()["authority_state_generation"]
        .parse::<u64>()
        .expect("authority state generation");
    let mut watches: Vec<UnixStream> = (0..8)
        .map(|_| open_watch(&sess, &format!("omarchy-watch {current} 2000")))
        .collect();
    thread::sleep(Duration::from_millis(30));
    watches.remove(0);
    thread::sleep(Duration::from_millis(80));
    let fresh = read_watch(open_watch(&sess, &format!("omarchy-watch {current} 50")));
    assert!(
        fresh.starts_with("ok\n"),
        "fresh watch after cancel: {fresh}"
    );
    assert_eq!(state_generation(&fresh), current);
    drop(watches);
}

#[test]
fn omarchy_watch_covers_window_title_workspace_pointer_and_lock_generations() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut generation = sess.status()["authority_state_generation"]
        .parse::<u64>()
        .expect("authority state generation");

    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    let watch = open_watch(&sess, &format!("omarchy-watch {generation} 2000"));
    client.set_title("d208-alpha");
    client.set_app_id("pikes.d208");
    client
        .commit_solid(COL_A, 320, 240, T)
        .expect("commit alpha");
    let response = read_watch(watch);
    assert!(response.starts_with("ok\n"), "{response}");
    let next = state_generation(&response);
    assert!(
        next > generation,
        "window open generation {generation} -> {next}"
    );
    generation = next;
    let response = watch_until(&sess, &mut generation, "window open", |state| {
        !parse_state_windows(state).is_empty()
    });
    let windows = parse_state_windows(&response);
    assert_eq!(windows.len(), 1);
    let key = windows[0].key.clone();
    let id = windows[0].id;
    assert!(response.contains(&hex_bytes("d208-alpha")));

    let before = generation;
    client.set_title("d208-title-2");
    let response = watch_until(&sess, &mut generation, "title", |state| {
        state.contains(&hex_bytes("d208-title-2"))
    });
    assert!(
        generation > before,
        "title generation {before} -> {generation}"
    );
    assert!(response.contains(&hex_bytes("d208-title-2")));

    let before = generation;
    let tagged = sess.ctl(&format!("omarchy-tag-window {id} +d208"));
    assert!(tagged.starts_with("ok"), "tag window: {tagged}");
    let response = watch_until(&sess, &mut generation, "tag", |state| {
        state.contains(&format!("window_tags={key},d208"))
    });
    assert!(
        generation > before,
        "tag generation {before} -> {generation}"
    );
    assert!(
        response.contains(&format!("window_tags={key},d208")),
        "{response}"
    );

    let before = generation;
    let workspace = sess.ctl("omarchy-workspace 2");
    assert!(workspace.starts_with("ok"), "workspace: {workspace}");
    let response = watch_until(&sess, &mut generation, "workspace", |state| {
        state.contains("workspace=2\n")
    });
    assert!(
        generation > before,
        "workspace generation {before} -> {generation}"
    );
    assert!(response.contains("workspace=2\n"), "{response}");

    let before = generation;
    let moved = sess.ctl("synthetic-pointer-move 37 91");
    assert!(moved.starts_with("ok"), "pointer move: {moved}");
    let response = watch_until(&sess, &mut generation, "pointer", |state| {
        state.contains("pointer_x=37\n")
    });
    assert!(
        generation > before,
        "pointer generation {before} -> {generation}"
    );
    assert!(response.contains("pointer_x=37\n"), "{response}");

    let before = generation;
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    let response = watch_until(&sess, &mut generation, "lock", |state| {
        state.contains("locked=1\n")
    });
    assert!(
        generation > before,
        "lock generation {before} -> {generation}"
    );
    assert!(response.contains("locked=1\n"), "{response}");
    lock.unlock_and_destroy().expect("unlock");
}
