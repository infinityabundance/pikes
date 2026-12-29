//! D188 derived authoritative focus/remembered-focus/visibility reporting:
//! `focused` is the actual ordinary keyboard recipient (at most one, zero
//! allowed), `remembered_focus` is per-workspace focus memory, and `visible`
//! is composed-scene visibility across workspaces, specials, layer focus,
//! lock, worker recovery and close/empty transitions.

mod common;

use std::time::{Duration, Instant};

use common::capture::{array_field, bool_field, str_field, u64_field};
use common::{
    parse_layer_layout, parse_wm_layout, FixtureLayer, LayerFixtureClient, LockFixtureClient,
    SessionProc, WmFixtureClient,
};
use pikes::core::control::{ControlCommand, InspectTarget, JsonValue};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn wait_quiet(sess: &SessionProc, what: &str) {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn wait_workspace<F: FnMut(&JsonValue) -> bool>(
    sess: &SessionProc,
    what: &str,
    mut pred: F,
) -> JsonValue {
    let deadline = Instant::now() + T;
    loop {
        let workspace = inspect_workspace(sess);
        if pred(&workspace) {
            return workspace;
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for {what}: {workspace:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn window_by_app<'a>(workspace: &'a JsonValue, app_id: &str) -> &'a JsonValue {
    array_field(workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn window_by_key<'a>(workspace: &'a JsonValue, key: &str) -> &'a JsonValue {
    array_field(workspace, "windows")
        .iter()
        .find(|window| window.field("key").and_then(JsonValue::as_str) == Some(key))
        .unwrap_or_else(|| panic!("window {key} missing from inspect workspace"))
}

fn map_window(sess: &SessionProc, app_id: &str, color: [u8; 4]) -> WmFixtureClient {
    let mut client = WmFixtureClient::connect(&sess.socket_path, false).expect("connect window");
    client.set_app_id(app_id);
    client.set_title(app_id);
    client
        .commit_solid(color, 320, 240, T)
        .expect("commit window");
    client
}

/// Assert the derived-reporting invariants across inspect workspace, status
/// `wm_layout` and `omarchy-state`: at most one ordinary window is focused,
/// actual focus matches top-level focus, remembered focus matches per-workspace
/// memory exactly, and visible matches composed-scene membership.
fn assert_focus_invariants(sess: &SessionProc, what: &str) -> JsonValue {
    let workspace = inspect_workspace(sess);
    let windows = array_field(&workspace, "windows");
    let focused: Vec<&JsonValue> = windows
        .iter()
        .filter(|window| bool_field(window, "focused"))
        .collect();
    assert!(
        focused.len() <= 1,
        "{what}: more than one focused window reported: {windows:?}"
    );
    let top_focus = workspace.field("focus").and_then(JsonValue::as_str);
    match top_focus {
        Some(key) => {
            assert_eq!(
                focused.len(),
                1,
                "{what}: top-level focus {key} without focused window"
            );
            assert_eq!(str_field(focused[0], "key"), key, "{what}: focus key");
            assert!(
                bool_field(focused[0], "visible"),
                "{what}: focused window must be visible"
            );
            assert_eq!(
                u64_field(focused[0], "workspace"),
                u64_field(&workspace, "workspace"),
                "{what}: focused window must be on the displayed workspace"
            );
        }
        None => assert!(
            focused.is_empty(),
            "{what}: focused window without top-level focus"
        ),
    }
    for window in windows {
        if bool_field(window, "focused") {
            assert!(
                bool_field(window, "visible"),
                "{what}: hidden window reported focused: {window:?}"
            );
        }
    }

    // Per-workspace remembered focus is distinct and matches exactly one
    // window's remembered_focus flag in that workspace.
    for ws in array_field(&workspace, "workspaces") {
        let id = u64_field(ws, "id");
        let remembered: Vec<&JsonValue> = windows
            .iter()
            .filter(|w| u64_field(w, "workspace") == id && bool_field(w, "remembered_focus"))
            .collect();
        assert!(
            remembered.len() <= 1,
            "{what}: multiple remembered_focus windows on workspace {id}"
        );
        let label = ws.field("remembered_focus").and_then(JsonValue::as_str);
        assert_eq!(
            label,
            remembered.first().map(|w| str_field(w, "key")),
            "{what}: workspace {id} remembered_focus mismatch"
        );
    }

    // Status `wm_layout` focused is the same single actual recipient and
    // visible matches the composed scene.
    let status = sess.status();
    let layout = parse_wm_layout(&status).expect("parse wm_layout");
    let layout_focused: Vec<_> = layout.iter().filter(|entry| entry.focused).collect();
    assert!(
        layout_focused.len() <= 1,
        "{what}: wm_layout reports multiple focused windows: {layout:?}"
    );
    let layout_focus_key = layout_focused
        .first()
        .map(|entry| format!("{}:{}", entry.connection, entry.surface));
    assert_eq!(
        layout_focus_key.as_deref(),
        top_focus,
        "{what}: wm_layout focus disagrees with inspect workspace"
    );
    assert_eq!(
        layout.len(),
        windows.len(),
        "{what}: wm_layout/window count mismatch"
    );
    for entry in &layout {
        let key = format!("{}:{}", entry.connection, entry.surface);
        let window = window_by_key(&workspace, &key);
        assert_eq!(
            entry.visible,
            bool_field(window, "visible"),
            "{what}: wm_layout visible mismatch for {key}"
        );
        assert_eq!(
            entry.focused,
            bool_field(window, "focused"),
            "{what}: wm_layout focused mismatch for {key}"
        );
    }

    // `omarchy-state` exposes the same truth (its strict parser additionally
    // requires focus_key to name a focused visible window unless truncated).
    let omarchy = sess.ctl("omarchy-state");
    let mut om_focus = None;
    let mut om_focused = Vec::new();
    let mut om_windows = Vec::new();
    for line in omarchy.lines() {
        if let Some(rest) = line.strip_prefix("focus_key=") {
            om_focus = if rest == "-" {
                None
            } else {
                Some(rest.to_string())
            };
        }
        if let Some(rest) = line.strip_prefix("window=") {
            let fields: Vec<&str> = rest.split(',').collect();
            assert_eq!(fields.len(), 10, "omarchy window fields: {rest:?}");
            let key = fields[0].to_string();
            let focused_bit = fields[6] == "1";
            let visible_bit = fields[7] == "1";
            if focused_bit {
                om_focused.push(key.clone());
            }
            om_windows.push((key, focused_bit, visible_bit));
        }
    }
    assert!(
        om_focused.len() <= 1,
        "{what}: omarchy-state reports multiple focused windows: {om_focused:?}"
    );
    assert_eq!(
        om_focus.as_deref(),
        top_focus,
        "{what}: omarchy-state focus_key disagrees"
    );
    assert_eq!(
        om_focused.len(),
        focused.len(),
        "{what}: omarchy focus count"
    );
    assert_eq!(
        om_windows.len(),
        windows.len(),
        "{what}: omarchy window count"
    );
    for (key, focused_bit, visible_bit) in om_windows {
        let window = window_by_key(&workspace, &key);
        assert_eq!(focused_bit, bool_field(window, "focused"), "{what}: {key}");
        assert_eq!(visible_bit, bool_field(window, "visible"), "{what}: {key}");
    }
    workspace
}

fn reporting_signature(sess: &SessionProc) -> String {
    let workspace = inspect_workspace(sess);
    let mut parts = vec![format!(
        "workspace={} focus={:?}",
        u64_field(&workspace, "workspace"),
        workspace.field("focus").and_then(JsonValue::as_str)
    )];
    for ws in array_field(&workspace, "workspaces") {
        parts.push(format!(
            "ws:{}:{}:{}:{}:{}",
            u64_field(ws, "id"),
            bool_field(ws, "active"),
            ws.field("remembered_focus")
                .and_then(JsonValue::as_str)
                .unwrap_or("null"),
            u64_field(ws, "window_count"),
            u64_field(ws, "visible_count")
        ));
    }
    let mut windows: Vec<&JsonValue> = array_field(&workspace, "windows").iter().collect();
    windows.sort_by_key(|window| str_field(window, "key").to_string());
    for window in windows {
        parts.push(format!(
            "win:{}:{}:{}:{}:{}",
            str_field(window, "key"),
            u64_field(window, "workspace"),
            bool_field(window, "focused"),
            bool_field(window, "remembered_focus"),
            bool_field(window, "visible")
        ));
    }
    let status = sess.status();
    parts.push(format!("keyboard_focus={:?}", status.get("keyboard_focus")));
    parts.push(format!("wm_focus={:?}", status.get("wm_focus")));
    let layout: Vec<(String, bool, bool)> = parse_wm_layout(&status)
        .expect("parse wm_layout")
        .into_iter()
        .map(|entry| (entry.key(), entry.focused, entry.visible))
        .collect();
    parts.push(format!("layout={layout:?}"));
    for line in sess.ctl("omarchy-state").lines() {
        if line.starts_with("focus_key=") || line.starts_with("window=") {
            parts.push(line.to_string());
        }
    }
    parts.join("\n")
}

#[test]
fn derived_focus_remembered_visible_workspaces_special_and_empty() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "initial quiet");

    // Empty session: zero focused windows, no remembered focus.
    let empty = assert_focus_invariants(&sess, "empty session");
    assert!(empty.field("focus").and_then(JsonValue::as_str).is_none());
    for ws in array_field(&empty, "workspaces") {
        assert!(ws
            .field("remembered_focus")
            .and_then(JsonValue::as_str)
            .is_none());
        assert_eq!(u64_field(ws, "visible_count"), 0);
    }

    // Two windows on workspace 1: only B (actual recipient) is focused; B is
    // the workspace's remembered focus, A is visible but not focused.
    let _a = map_window(&sess, "pikes.focus.a", COL_A);
    wait_workspace(&sess, "A mapped", |ws| {
        array_field(ws, "windows").iter().any(|w| {
            w.field("app_id").and_then(JsonValue::as_str) == Some("pikes.focus.a")
                && bool_field(w, "focused")
        })
    });
    let _b = map_window(&sess, "pikes.focus.b", COL_B);
    let ws_one = wait_workspace(&sess, "A+B tiled", |ws| {
        array_field(ws, "windows").len() == 2
            && array_field(ws, "windows")
                .iter()
                .all(|w| bool_field(w, "visible"))
    });
    assert_eq!(u64_field(&ws_one, "workspace"), 1);
    let a = window_by_app(&ws_one, "pikes.focus.a");
    let b = window_by_app(&ws_one, "pikes.focus.b");
    let key_b = str_field(b, "key").to_string();
    assert!(bool_field(b, "focused") && bool_field(b, "remembered_focus"));
    assert!(!bool_field(a, "focused") && !bool_field(a, "remembered_focus"));
    assert!(bool_field(a, "visible"));
    assert_eq!(
        ws_one.field("focus").and_then(JsonValue::as_str),
        Some(key_b.as_str())
    );
    assert_focus_invariants(&sess, "two windows on workspace 1");

    // Workspace 2 is empty: hidden workspace 1 retains remembered focus B,
    // but no ordinary window is focused and hidden windows are not visible.
    ctl_ok(&sess, "omarchy-workspace 2");
    let ws_two_empty = wait_workspace(&sess, "workspace 2 empty", |ws| {
        u64_field(ws, "workspace") == 2
            && array_field(ws, "windows")
                .iter()
                .all(|w| !bool_field(w, "visible"))
    });
    assert!(ws_two_empty
        .field("focus")
        .and_then(JsonValue::as_str)
        .is_none());
    let a = window_by_app(&ws_two_empty, "pikes.focus.a");
    let b = window_by_app(&ws_two_empty, "pikes.focus.b");
    assert!(!bool_field(a, "focused") && !bool_field(a, "remembered_focus"));
    assert!(!bool_field(b, "focused") && bool_field(b, "remembered_focus"));
    assert!(!bool_field(a, "visible") && !bool_field(b, "visible"));
    let ws1 = array_field(&ws_two_empty, "workspaces")
        .iter()
        .find(|ws| u64_field(ws, "id") == 1)
        .expect("workspace 1 entry");
    let ws2 = array_field(&ws_two_empty, "workspaces")
        .iter()
        .find(|ws| u64_field(ws, "id") == 2)
        .expect("workspace 2 entry");
    assert_eq!(
        ws1.field("remembered_focus").and_then(JsonValue::as_str),
        Some(key_b.as_str())
    );
    assert!(ws2
        .field("remembered_focus")
        .and_then(JsonValue::as_str)
        .is_none());
    assert_eq!(u64_field(ws1, "visible_count"), 0);
    assert_focus_invariants(&sess, "workspace 2 empty (zero focused)");

    // Window C on workspace 2: only C is focused; A/B stay hidden with B's
    // remembered focus retained on workspace 1.
    let _c = map_window(&sess, "pikes.focus.c", COL_C);
    let ws_two = wait_workspace(&sess, "C mapped on workspace 2", |ws| {
        array_field(ws, "windows").iter().any(|w| {
            w.field("app_id").and_then(JsonValue::as_str) == Some("pikes.focus.c")
                && bool_field(w, "focused")
                && bool_field(w, "visible")
        })
    });
    let c = window_by_app(&ws_two, "pikes.focus.c");
    let id_c = u64_field(c, "window_id");
    let key_c = str_field(c, "key").to_string();
    assert!(bool_field(c, "remembered_focus"));
    assert!(!bool_field(
        window_by_app(&ws_two, "pikes.focus.a"),
        "focused"
    ));
    assert!(!bool_field(
        window_by_app(&ws_two, "pikes.focus.b"),
        "focused"
    ));
    assert!(bool_field(
        window_by_app(&ws_two, "pikes.focus.b"),
        "remembered_focus"
    ));
    assert_non_visible(&ws_two, "pikes.focus.a");
    assert_non_visible(&ws_two, "pikes.focus.b");
    assert_focus_invariants(&sess, "two workspaces with remembered focus");

    // Return to workspace 1: restored actual focus is B only; C's workspace 2
    // remembered focus stays C.
    ctl_ok(&sess, "omarchy-workspace 1");
    let ws_one_back = wait_workspace(&sess, "workspace 1 restored", |ws| {
        u64_field(ws, "workspace") == 1
            && array_field(ws, "windows")
                .iter()
                .filter(|w| bool_field(w, "visible"))
                .count()
                == 2
    });
    let a = window_by_app(&ws_one_back, "pikes.focus.a");
    let b = window_by_app(&ws_one_back, "pikes.focus.b");
    let c = window_by_app(&ws_one_back, "pikes.focus.c");
    assert!(!bool_field(a, "focused") && bool_field(a, "visible"));
    assert!(bool_field(b, "focused") && bool_field(b, "remembered_focus"));
    assert!(!bool_field(c, "focused") && !bool_field(c, "visible"));
    assert!(bool_field(c, "remembered_focus"));
    assert_eq!(
        ws_one_back.field("focus").and_then(JsonValue::as_str),
        Some(key_b.as_str())
    );
    assert_eq!(
        array_field(&ws_one_back, "workspaces")
            .iter()
            .find(|ws| u64_field(ws, "id") == 2)
            .expect("ws2")
            .field("remembered_focus")
            .and_then(JsonValue::as_str),
        Some(key_c.as_str())
    );
    assert_focus_invariants(&sess, "back to workspace 1");

    // Special workspace shown with C: C is focused, while the underlying
    // normal workspace windows stay composed/visible but unfocused.
    ctl_ok(
        &sess,
        &format!("omarchy-move-window {id_c} special:scratchpad follow"),
    );
    let special = wait_workspace(&sess, "scratchpad shown with C", |ws| {
        u64_field(ws, "workspace") == 11
            && array_field(ws, "windows").iter().any(|w| {
                w.field("app_id").and_then(JsonValue::as_str) == Some("pikes.focus.c")
                    && bool_field(w, "visible")
                    && bool_field(w, "focused")
            })
    });
    assert!(bool_field(
        window_by_app(&special, "pikes.focus.c"),
        "remembered_focus"
    ));
    assert!(bool_field(
        window_by_app(&special, "pikes.focus.c"),
        "visible"
    ));
    let a = window_by_app(&special, "pikes.focus.a");
    let b = window_by_app(&special, "pikes.focus.b");
    assert!(bool_field(a, "visible") && !bool_field(a, "focused"));
    assert!(bool_field(b, "visible") && !bool_field(b, "focused"));
    assert!(bool_field(b, "remembered_focus"));
    let normal1 = array_field(&special, "workspaces")
        .iter()
        .find(|ws| u64_field(ws, "id") == 1)
        .expect("workspace 1 entry");
    assert_eq!(u64_field(normal1, "visible_count"), 2);
    let special11 = array_field(&special, "workspaces")
        .iter()
        .find(|ws| u64_field(ws, "id") == 11)
        .expect("special workspace 11 entry");
    assert!(bool_field(special11, "active"));
    assert_eq!(u64_field(special11, "visible_count"), 1);
    assert_eq!(
        special11
            .field("remembered_focus")
            .and_then(JsonValue::as_str),
        Some(key_c.as_str())
    );
    assert_eq!(
        special.field("focus").and_then(JsonValue::as_str),
        Some(key_c.as_str())
    );
    assert_focus_invariants(&sess, "special workspace shown");

    // Hide the special workspace: normal workspace and remembered focus B are
    // restored; C is hidden but remembered.
    ctl_ok(&sess, "omarchy-toggle-special scratchpad");
    let normal = wait_workspace(&sess, "scratchpad hidden", |ws| {
        u64_field(ws, "workspace") == 1
            && array_field(ws, "windows").iter().all(|w| {
                bool_field(w, "visible")
                    == (w.field("app_id").and_then(JsonValue::as_str) != Some("pikes.focus.c"))
            })
    });
    assert!(bool_field(
        window_by_app(&normal, "pikes.focus.b"),
        "focused"
    ));
    assert!(!bool_field(
        window_by_app(&normal, "pikes.focus.c"),
        "focused"
    ));
    assert!(bool_field(
        window_by_app(&normal, "pikes.focus.c"),
        "remembered_focus"
    ));
    assert_focus_invariants(&sess, "special workspace hidden");

    // Close/empty transitions: destroying windows updates remembered and
    // actual focus to zero/fallback deterministically.
    drop(_c);
    drop(_b);
    drop(_a);
    wait_quiet(&sess, "clients disconnected");
    wait_workspace(&sess, "all windows gone", |ws| {
        array_field(ws, "windows").is_empty()
    });
    let empty_after = assert_focus_invariants(&sess, "all windows closed");
    assert!(empty_after
        .field("focus")
        .and_then(JsonValue::as_str)
        .is_none());
    for ws in array_field(&empty_after, "workspaces") {
        assert!(ws
            .field("remembered_focus")
            .and_then(JsonValue::as_str)
            .is_none());
        assert_eq!(u64_field(ws, "visible_count"), 0);
    }
    sess.quit();
}

fn assert_non_visible(workspace: &JsonValue, app_id: &str) {
    assert!(
        !bool_field(window_by_app(workspace, app_id), "visible"),
        "{app_id} must not be visible"
    );
}

#[test]
fn layer_lock_and_worker_recovery_preserve_derived_focus_reporting() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "initial quiet");
    let _a = map_window(&sess, "pikes.focus.a", COL_A);
    wait_workspace(&sess, "A mapped", |ws| {
        array_field(ws, "windows").len() == 1
    });
    let _b = map_window(&sess, "pikes.focus.b", COL_B);
    let base = wait_workspace(&sess, "A+B mapped", |ws| {
        array_field(ws, "windows").len() == 2
            && array_field(ws, "windows")
                .iter()
                .all(|w| bool_field(w, "visible"))
    });
    let key_b = str_field(window_by_app(&base, "pikes.focus.b"), "key").to_string();
    let key_a = str_field(window_by_app(&base, "pikes.focus.a"), "key").to_string();
    assert!(bool_field(window_by_app(&base, "pikes.focus.b"), "focused"));
    assert_focus_invariants(&sess, "base two windows");

    // Exclusive top panel/layer owns keyboard focus: zero ordinary windows
    // focused, windows remain visible, remembered focus unchanged.
    let mut layer = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes-focus-layer",
        true,
    )
    .expect("connect exclusive layer");
    layer.wait_seat_capabilities(T).expect("layer seat caps");
    layer.set_anchor(1 | 4);
    layer.set_size(60, 40);
    layer.set_exclusive_zone(0);
    layer.set_keyboard_interactivity(1);
    layer.handshake(T).expect("layer handshake");
    layer.commit_solid(COL_C, 60, 40, T).expect("layer solid");
    let layer_key = parse_layer_layout(&sess.status())
        .expect("parse layer_layout")
        .into_iter()
        .find(|entry| entry.mapped && entry.keyboard == 1)
        .map(|entry| entry.key())
        .expect("mapped exclusive layer entry");
    sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &layer_key),
        T,
        "exclusive layer owns keyboard focus",
    );
    let layer_ws = assert_focus_invariants(&sess, "exclusive layer keyboard focus");
    assert!(layer_ws
        .field("focus")
        .and_then(JsonValue::as_str)
        .is_none());
    let a = window_by_app(&layer_ws, "pikes.focus.a");
    let b = window_by_app(&layer_ws, "pikes.focus.b");
    assert!(bool_field(a, "visible") && bool_field(b, "visible"));
    assert!(!bool_field(a, "focused") && !bool_field(b, "focused"));
    assert!(!bool_field(a, "remembered_focus") && bool_field(b, "remembered_focus"));

    // Removing the layer restores actual focus to the remembered window.
    layer.destroy_surface().expect("destroy layer");
    sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &key_b),
        T,
        "focus restored after exclusive layer",
    );
    let restored = assert_focus_invariants(&sess, "layer focus restored");
    assert!(bool_field(
        window_by_app(&restored, "pikes.focus.b"),
        "focused"
    ));
    assert!(!bool_field(
        window_by_app(&restored, "pikes.focus.a"),
        "focused"
    ));

    // Lock: lock surface owns input; zero ordinary windows focused and the
    // composed scene contains no ordinary window (visible false).
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("connect lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "session locked",
    );
    let locked = assert_focus_invariants(&sess, "locked session");
    assert!(locked.field("focus").and_then(JsonValue::as_str).is_none());
    for window in array_field(&locked, "windows") {
        assert!(!bool_field(window, "focused"));
        assert!(!bool_field(window, "visible"));
    }
    for ws in array_field(&locked, "workspaces") {
        assert_eq!(u64_field(ws, "visible_count"), 0);
    }
    assert!(bool_field(
        window_by_app(&locked, "pikes.focus.b"),
        "remembered_focus"
    ));

    // Unlock restores actual focus and composed-scene visibility.
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("keyboard_focus").is_some_and(|f| f == &key_b)
        },
        T,
        "unlock restores focus",
    );
    let unlocked = assert_focus_invariants(&sess, "unlock restored");
    assert!(bool_field(
        window_by_app(&unlocked, "pikes.focus.b"),
        "focused"
    ));
    assert!(bool_field(
        window_by_app(&unlocked, "pikes.focus.b"),
        "visible"
    ));
    assert!(bool_field(
        window_by_app(&unlocked, "pikes.focus.a"),
        "visible"
    ));

    // Worker SIGKILL recovery preserves exact focus/visible/remembered
    // reporting across inspect, status layout and omarchy-state.
    let before = reporting_signature(&sess);
    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_quiet(&sess, "post-recovery quiet");
    let after = reporting_signature(&sess);
    assert_eq!(
        after, before,
        "worker recovery changed derived focus/visible/remembered reporting"
    );
    let recovered = assert_focus_invariants(&sess, "worker recovery");
    assert_eq!(
        str_field(window_by_app(&recovered, "pikes.focus.b"), "key"),
        key_b
    );
    assert_eq!(
        str_field(window_by_app(&recovered, "pikes.focus.a"), "key"),
        key_a
    );
    assert!(bool_field(
        window_by_app(&recovered, "pikes.focus.b"),
        "focused"
    ));

    // Closing the focused window falls back to the only remaining window;
    // closing the last window yields zero focused and no remembered focus.
    drop(_b);
    wait_workspace(&sess, "B disconnected", |ws| {
        array_field(ws, "windows").len() == 1
            && bool_field(window_by_app(ws, "pikes.focus.a"), "focused")
    });
    assert_focus_invariants(&sess, "focus fallback after B close");
    drop(_a);
    wait_workspace(&sess, "A disconnected", |ws| {
        array_field(ws, "windows").is_empty()
    });
    let empty = assert_focus_invariants(&sess, "empty after close");
    assert!(empty.field("focus").and_then(JsonValue::as_str).is_none());
    sess.quit();
}
