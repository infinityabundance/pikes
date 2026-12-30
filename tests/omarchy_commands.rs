//! Default-suite tests for the extended native Omarchy authority surface:
//! versioned `omarchy-state` output/session metadata and per-window metadata,
//! closed typed window commands, malformed/unknown target rejection, and
//! fail-closed behavior without `--wm` and while locked.

mod common;

use std::collections::BTreeMap;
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
        assert_eq!(meta_fields.len(), 4, "malformed window_meta: {meta:?}");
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
fn omarchy_window_commands_fail_closed_without_wm() {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let baseline_state = sess.ctl("omarchy-state");
    assert_eq!(state_value(&baseline_state, "wm"), Some("0"));
    let baseline_workspace = sess.status()["workspace"].clone();
    for command in [
        "omarchy-focus-window 1",
        "omarchy-focus-direction right",
        "omarchy-move-window 1 2 follow",
        "omarchy-tag-window 1 +omarchy-minimized-from-1",
        "omarchy-close-window 1",
        "omarchy-toggle-float 1",
        "omarchy-toggle-fullscreen 1",
        "omarchy-set-fullscreen 1 fullscreen",
        "omarchy-set-window-opaque 1 true",
        "omarchy-resize-window 1 -80 0",
        "omarchy-adapter-action universal_paste",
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
        format!("omarchy-move-window {id} 2 follow"),
        format!("omarchy-tag-window {id} +omarchy-minimized-from-1"),
        format!("omarchy-close-window {id}"),
        format!("omarchy-toggle-float {id}"),
        format!("omarchy-toggle-fullscreen {id}"),
        format!("omarchy-set-fullscreen {id} fullscreen"),
        format!("omarchy-set-window-opaque {id} true"),
        format!("omarchy-resize-window {id} -80 0"),
        "omarchy-adapter-action universal_paste".to_string(),
    ] {
        let response = sess.ctl(&command);
        assert_eq!(response.trim_end(), "err locked", "ctl {command:?}");
    }
    assert_eq!(sess.ctl("omarchy-state"), baseline_state);
    assert_eq!(sess.status()["workspace"], baseline_workspace);
    lock.unlock_and_destroy().expect("unlock");
}
