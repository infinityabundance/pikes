//! M1.2 minimal WM default-suite integration tests (no foot/new-process
//! dependency): authority-owned tiling, configures, focus shortcuts,
//! workspaces, hidden-window retention, pointer hit-testing, destroy re-tiling
//! and worker-kill preservation using deterministic real Wayland SHM clients.
//!
//! These tests run in `./lab/run test` (bounded, offline). The real-foot court
//! is `tests/wm_court.rs` via `./lab/run wm-court`.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::{
    expected_empty_output, expected_solid_scene, parse_wm_layout, SessionProc, SolidLayer,
    WmFixtureClient, WmLayoutEntry,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const KEY_X: u32 = 45;
const KEY_C: u32 = 46;
const MOD_ALT: u32 = 8;
const MOD_ALT_SHIFT: u32 = 9;
const KEY_H: u32 = 35;
const KEY_L: u32 = 38;

const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
const COL_D: [u8; 4] = [0xA0, 0xB0, 0xC0, 0xFF];

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
}

fn synth_modifiers(sess: &SessionProc, depressed: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(
        response.contains("applied") || response.contains("no-focus"),
        "modifiers {depressed} unexpected: {response}"
    );
    std::thread::sleep(Duration::from_millis(2));
}

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key {keycode} was not consumed: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key {keycode} release was not consumed: {release}"
    );
    synth_modifiers(sess, 0);
}

fn type_key(sess: &SessionProc, keycode: u32) {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(press.contains("applied"), "key press not applied: {press}");
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("applied"),
        "key release not applied: {release}"
    );
    std::thread::sleep(Duration::from_millis(5));
}

fn wait_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>) {
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if std::time::Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn wait_output(sess: &SessionProc, expected: &[u8], what: &str) {
    wait_quiet(sess, what);
    sess.wait_output_raw(1, expected, T, what);
}

fn visible_layers(layout: &[WmLayoutEntry]) -> Vec<&WmLayoutEntry> {
    layout.iter().filter(|entry| entry.visible).collect()
}

fn assert_layout_tiles(layout: &[WmLayoutEntry], expected: &[(usize, i32, u32, u32)]) {
    let visible = visible_layers(layout);
    assert_eq!(
        visible.len(),
        expected.len(),
        "visible window count mismatch: {layout:?}"
    );
    for (entry, &(workspace, x, width, height)) in visible.iter().zip(expected) {
        assert_eq!(entry.workspace, workspace, "workspace {entry:?}");
        assert_eq!(entry.x, x, "x {entry:?}");
        assert_eq!(entry.y, 0, "y {entry:?}");
        assert_eq!(entry.tile_w, width, "tile width {entry:?}");
        assert_eq!(entry.tile_h, height, "tile height {entry:?}");
    }
}

#[test]
fn wm_tiling_configures_focus_workspaces_and_exact_oracle() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    assert_eq!(sess.status()["wm_enabled"], "1");
    assert_eq!(sess.status()["workspace_count"], "3");
    assert_eq!(sess.status()["workspace"], "1");

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 160, 120, T).expect("a initial frame");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].src_w == 160
                && l[0].configured_w == 320
                && l[0].configured_h == 240
                && l[0].configured_active
        },
        "a mapped to full tile",
    );
    assert_layout_tiles(&layout, &[(1, 0, 320, 240)]);
    a.wait_toplevel_configure(320, 240, true, T)
        .expect("a full-tile configure");
    assert_eq!(a.toplevel_configures().last().unwrap().states, vec![4]);

    let expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 160,
        src_h: 120,
        color: COL_A,
    }]);
    wait_output(&sess, &expected, "single window clipped into full tile");

    a.commit_solid(COL_A, 320, 240, T).expect("a full frame");
    let expected_full_a = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    wait_output(&sess, &expected_full_a, "single full solid window");

    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 160, 120, T).expect("b initial frame");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].visible
                && l[1].visible
                && l[0].tile_w == 160
                && l[1].tile_w == 160
                && l[0].src_w == 320
                && l[1].src_w == 160
                && l[0].configured_w == 160
                && l[1].configured_w == 160
                && !l[0].configured_active
                && l[1].configured_active
                && l[1].focused
        },
        "two windows tiled as columns",
    );
    assert_layout_tiles(&layout, &[(1, 0, 160, 240), (1, 160, 160, 240)]);
    assert_eq!(layout[0].configured_h, 240);
    assert_eq!(layout[1].configured_h, 240);
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("a tiled inactive configure");
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("b tiled active configure");
    let focused_key = layout[1].key();
    assert_eq!(sess.status()["wm_focus"], focused_key);

    // Before foot-like clients resize, sources are clipped into tile rects.
    let expected = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 120,
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected, "clipped two-window scene");

    a.commit_solid(COL_A, 160, 240, T).expect("a tiled frame");
    b.commit_solid(COL_B, 160, 240, T).expect("b tiled frame");
    let expected_ab = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 240,
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected_ab, "two solid tiles");

    // Focus cycling: b is focused; Alt+h focuses the previous tile (a).
    let a_enters = a.keyboard_enters().len();
    let b_leaves = b.keyboard_leaves().len();
    shortcut(&sess, MOD_ALT, KEY_H);
    a.wait_keyboard_enter_count(a_enters + 1, T)
        .expect("a focus enter");
    b.wait_keyboard_leave_count(b_leaves + 1, T)
        .expect("b focus leave");
    wait_layout(
        &sess,
        |l| l[0].focused && !l[1].focused && l[0].configured_active && !l[1].configured_active,
        "focus moved to a",
    );
    a.wait_toplevel_configure(160, 240, true, T)
        .expect("a activated configure");
    b.wait_toplevel_configure(160, 240, false, T)
        .expect("b deactivated configure");
    a.pump(Duration::from_millis(20)).expect("a pump");
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert!(
        a.key_events().is_empty() && b.key_events().is_empty(),
        "bound shortcut key must not leak to clients"
    );

    // Unbound key reaches only the focused client (a).
    type_key(&sess, KEY_X);
    a.wait_key_count(2, T).expect("a press+release");
    assert_eq!(
        (
            a.key_events()[0].key,
            a.key_events()[0].state,
            a.key_events()[1].key,
            a.key_events()[1].state
        ),
        (KEY_X, 1, KEY_X, 0)
    );
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert!(b.key_events().is_empty(), "unfocused client got key");

    // Alt+l focuses the next tile (b) and unbound input follows focus.
    let b_enters = b.keyboard_enters().len();
    let a_leaves = a.keyboard_leaves().len();
    shortcut(&sess, MOD_ALT, KEY_L);
    b.wait_keyboard_enter_count(b_enters + 1, T)
        .expect("b focus enter");
    a.wait_keyboard_leave_count(a_leaves + 1, T)
        .expect("a focus leave");
    let (_, layout) = wait_layout(
        &sess,
        |l| !l[0].focused && l[1].focused && !l[0].configured_active && l[1].configured_active,
        "focus moved to b",
    );
    assert_eq!(sess.status()["wm_focus"], layout[1].key());
    type_key(&sess, KEY_C);
    b.wait_key_count(2, T).expect("b press+release");
    a.pump(Duration::from_millis(20)).expect("a pump");
    assert_eq!(a.key_events().len(), 2, "unfocused a got key");

    // Alt+2 switches to empty workspace 2: both windows hidden, no input focus,
    // exact background output, connections stay alive.
    let b_leaves = b.keyboard_leaves().len();
    shortcut(&sess, MOD_ALT, KEY_2);
    let (status, _) = wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|entry| !entry.visible),
        "workspace 2 empty",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["keyboard_focus"], "-");
    assert_eq!(status["wm_focus"], "-");
    // Only the previously focused window (b) receives a keyboard leave; a was
    // not focused on this workspace when it was hidden.
    b.wait_keyboard_leave_count(b_leaves + 1, T)
        .expect("b hidden leave");
    wait_output(&sess, &expected_empty_output(), "empty workspace output");

    // Hidden-workspace commit completes its callback and retains the snapshot;
    // overwriting released SHM without a commit must not affect restoration.
    a.commit_solid(COL_C, 160, 240, T)
        .expect("hidden commit completes callback");
    a.overwrite_backing(COL_D, 160, 240)
        .expect("overwrite released backing");
    wait_output(
        &sess,
        &expected_empty_output(),
        "hidden commit stays hidden",
    );
    let status = wait_quiet(&sess, "hidden commit quiet");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["accepted_connections"], "2");
    assert_eq!(status["active_connections"], "2");

    // Alt+1 returns to workspace 1: a shows the retained hidden commit (C), not
    // the overwritten backing D; b still shows B; remembered focus is b.
    let b_enters = b.keyboard_enters().len();
    shortcut(&sess, MOD_ALT, KEY_1);
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|entry| entry.visible)
                && l[1].focused
                && l[0].src_w == 160
                && l[1].src_w == 160
        },
        "workspace 1 restored",
    );
    assert_layout_tiles(&layout, &[(1, 0, 160, 240), (1, 160, 160, 240)]);
    assert_eq!(sess.status()["wm_focus"], layout[1].key());
    b.wait_keyboard_enter_count(b_enters + 1, T)
        .expect("b enter on workspace return");
    let expected_restored = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 240,
            color: COL_C,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 240,
            color: COL_B,
        },
    ]);
    wait_output(
        &sess,
        &expected_restored,
        "hidden retained contents restored",
    );

    // Alt+Shift+2 moves focused b to workspace 2; a re-tiles to full output.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_2);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].workspace == 1
                && l[0].visible
                && l[0].tile_w == 320
                && l[0].focused
                && l[1].workspace == 2
                && !l[1].visible
        },
        "moved b to workspace 2 and re-tiled a",
    );
    assert_eq!(status["wm_focus"], layout[0].key());
    a.wait_toplevel_configure(320, 240, true, T)
        .expect("a full-tile configure after move");
    let expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 160,
        src_h: 240,
        color: COL_C,
    }]);
    wait_output(&sess, &expected, "a clipped into full tile after move");
    a.commit_solid(COL_C, 320, 240, T).expect("a resized");
    let expected_full_c = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_C,
    }]);
    wait_output(&sess, &expected_full_c, "a full solid");

    // Alt+2 shows workspace 2 with b alone (full tile); b resizes and commits.
    shortcut(&sess, MOD_ALT, KEY_2);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[1].workspace == 2
                && l[1].visible
                && l[1].tile_w == 320
                && l[0].workspace == 1
                && !l[0].visible
        },
        "workspace 2 shows moved b",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["wm_focus"], layout[1].key());
    b.wait_toplevel_configure(320, 240, true, T)
        .expect("b full-tile configure");
    let expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 160,
        src_h: 240,
        color: COL_B,
    }]);
    wait_output(&sess, &expected, "b clipped into full tile");
    b.commit_solid(COL_B, 320, 240, T).expect("b resized");
    let expected_full_b = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    wait_output(&sess, &expected_full_b, "b full solid");

    // Alt+Shift+1 moves b back to workspace 1; workspace 2 becomes empty.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_1);
    let (status, _) = wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|entry| entry.workspace == 1),
        "b moved back to workspace 1",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["wm_focus"], "-");
    assert_eq!(status["keyboard_focus"], "-");
    wait_output(&sess, &expected_empty_output(), "workspace 2 empty again");

    // Back to workspace 1: order [a, b], exact two-column oracle.
    shortcut(&sess, MOD_ALT, KEY_1);
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|entry| entry.visible && entry.tile_w == 160)
                && l[1].focused
                && !l[0].configured_active
                && l[1].configured_active
        },
        "workspace 1 two columns",
    );
    assert_layout_tiles(&layout, &[(1, 0, 160, 240), (1, 160, 160, 240)]);
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("a tiled inactive");
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("b tiled active");
    let expected = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected, "clipped full sources in tiles");

    // Pointer hit-testing follows tile rects with surface-local coordinates.
    let a_enters = a.pointer_enters().len();
    let b_enters = b.pointer_enters().len();
    ctl_ok(&sess, "synthetic-pointer-move 20 10");
    wait_quiet(&sess, "pointer move left tile");
    assert_eq!(sess.status()["pointer_focus"], layout[0].key());
    a.wait_pointer_enter_count(a_enters + 1, T)
        .expect("a pointer enter");
    let enter = a.pointer_enters().last().unwrap().clone();
    assert_eq!((enter.x, enter.y), (20.0, 10.0));
    ctl_ok(&sess, "synthetic-pointer-move 200 10");
    wait_quiet(&sess, "pointer move right tile");
    assert_eq!(sess.status()["pointer_focus"], layout[1].key());
    b.wait_pointer_enter_count(b_enters + 1, T)
        .expect("b pointer enter");
    let enter = b.pointer_enters().last().unwrap().clone();
    assert_eq!((enter.x, enter.y), (40.0, 10.0));
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    b.wait_pointer_button_count(1, T)
        .expect("b pointer button press");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    b.wait_pointer_button_count(2, T)
        .expect("b pointer button release");
    a.pump(Duration::from_millis(20)).expect("a pump");
    assert!(
        a.pointer_buttons().is_empty(),
        "unfocused pointer got button"
    );

    // Destroy focused b: a re-tiles full, focus falls back to a, exact output.
    let a_enters = a.keyboard_enters().len();
    b.destroy_surface().expect("destroy b surface");
    let (status, layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].focused && l[0].tile_w == 320,
        "destroy b retiles a",
    );
    assert_eq!(status["wm_focus"], layout[0].key());
    a.wait_keyboard_enter_count(a_enters + 1, T)
        .expect("a focus fallback enter");
    a.wait_toplevel_configure(320, 240, true, T)
        .expect("a full-tile configure after destroy");
    wait_output(&sess, &expected_full_c, "a full after b destroyed");

    // Destroy a: scene empty, exact background, connections remained stable.
    a.destroy_surface().expect("destroy a surface");
    let (status, layout) = wait_layout(&sess, |l| l.is_empty(), "all windows gone");
    assert!(layout.is_empty());
    assert_eq!(status["wm_windows"], "0");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["wm_focus"], "-");
    assert_eq!(status["keyboard_focus"], "-");
    assert_eq!(status["accepted_connections"], "2");
    wait_output(&sess, &expected_empty_output(), "empty after destroy");
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    assert_eq!(status["rejected_commits"], "0");
    sess.quit();
}

#[test]
fn wm_three_columns_swap_move_and_focus_fallback() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");

    a.commit_solid(COL_A, 320, 240, T).expect("a");
    let (_, layout) = wait_layout(&sess, |l| l.len() == 1, "a alone");
    assert_layout_tiles(&layout, &[(1, 0, 320, 240)]);
    b.commit_solid(COL_B, 320, 240, T).expect("b");
    wait_layout(&sess, |l| l.len() == 2 && l[1].focused, "a+b");
    c.commit_solid(COL_C, 320, 240, T).expect("c");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].tile_w == 106
                && l[1].tile_w == 106
                && l[2].tile_w == 108
                && l[2].focused
        },
        "three columns with remainder",
    );
    assert_layout_tiles(
        &layout,
        &[(1, 0, 106, 240), (1, 106, 106, 240), (1, 212, 108, 240)],
    );
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    let c_key = layout[2].key();
    assert_eq!(layout.iter().map(|e| e.tile_w).sum::<u32>(), 320);
    let expected = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 106,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 106,
            y: 0,
            tile_w: 106,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 212,
            y: 0,
            tile_w: 108,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected, "three-column oracle");

    // Focus previous from c -> b, then swap b with previous (a): order [b,a,c].
    shortcut(&sess, MOD_ALT, KEY_H);
    wait_layout(&sess, |l| l[1].focused, "focus b");
    shortcut(&sess, MOD_ALT_SHIFT, KEY_H);
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].key() == b_key
                && l[1].key() == a_key
                && l[2].key() == c_key
                && l[0].focused
        },
        "swap b with previous a",
    );
    assert_eq!(status["wm_focus"], b_key);
    let expected_swap = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 106,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 106,
            y: 0,
            tile_w: 106,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 212,
            y: 0,
            tile_w: 108,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected_swap, "swapped column oracle");

    // Destroy focused b: remaining [a,c] re-tile to 160/160 and focus falls
    // back to the window now at index 0 (a).
    b.destroy_surface().expect("destroy b");
    let (status, layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].key() == a_key && l[0].tile_w == 160 && l[0].focused,
        "destroy b retiles a and c",
    );
    assert_eq!(layout[1].key(), c_key);
    assert_eq!(layout[1].tile_w, 160);
    assert_eq!(status["wm_focus"], a_key);
    let expected_two = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected_two, "two-column oracle after destroy");

    // Focus next -> c, move c to workspace 3: workspace 1 re-tiles a full.
    shortcut(&sess, MOD_ALT, KEY_L);
    wait_layout(&sess, |l| l[1].focused, "focus c");
    shortcut(&sess, MOD_ALT_SHIFT, 4); // Alt+Shift+3
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == a_key
                && l[0].workspace == 1
                && l[0].visible
                && l[0].tile_w == 320
                && l[1].key() == c_key
                && l[1].workspace == 3
                && !l[1].visible
        },
        "move c to workspace 3",
    );
    assert_eq!(status["wm_focus"], a_key);
    let expected_full_a = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    wait_output(&sess, &expected_full_a, "a full workspace");

    // Alt+3 switches to workspace 3: c alone fills the output.
    shortcut(&sess, MOD_ALT, 4);
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[1].workspace == 3
                && l[1].visible
                && l[1].tile_w == 320
                && l[1].focused
        },
        "workspace 3 shows c",
    );
    assert_eq!(status["workspace"], "3");
    assert_eq!(status["wm_focus"], c_key);
    let expected_full_c = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_C,
    }]);
    wait_output(&sess, &expected_full_c, "c full workspace 3");

    // Destroy c on workspace 3: that workspace is empty; a remains on ws1.
    c.destroy_surface().expect("destroy c");
    let (status, layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == a_key && !l[0].visible,
        "workspace 3 empty after c destroy",
    );
    assert_eq!(status["workspace"], "3");
    assert_eq!(status["wm_windows"], "1");
    assert_eq!(status["wm_visible"], "0");
    assert_eq!(status["wm_focus"], "-");
    assert_eq!(layout[0].workspace, 1);
    wait_output(&sess, &expected_empty_output(), "empty workspace 3");

    // Alt+1 returns to workspace 1 with a full.
    shortcut(&sess, MOD_ALT, KEY_1);
    let (status, _) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].tile_w == 320 && l[0].focused,
        "workspace 1 shows a",
    );
    assert_eq!(status["wm_focus"], a_key);
    wait_output(&sess, &expected_full_a, "a full restored");

    a.destroy_surface().expect("destroy a");
    let (status, layout) = wait_layout(&sess, |l| l.is_empty(), "all windows gone");
    assert!(layout.is_empty());
    assert_eq!(status["wm_windows"], "0");
    assert_eq!(status["accepted_connections"], "3");
    wait_output(&sess, &expected_empty_output(), "all empty");
    assert_eq!(status["stale_rejected"], "0");
    assert_eq!(status["duplicates_ignored"], "0");
    sess.quit();
}

#[test]
fn wm_worker_kill_preserves_tiled_workspace_state_and_order() {
    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport(transport);
        sess.wait_epoch_running(1, T);

        let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
        a.commit_solid(COL_A, 160, 240, T).expect("a frame");
        wait_layout(&sess, |l| l.len() == 1, "a mapped");
        b.commit_solid(COL_B, 160, 240, T).expect("b frame");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 2 && l[0].tile_w == 160 && l[1].tile_w == 160 && l[1].focused,
            "a+b tiled",
        );
        let b_key = layout[1].key();
        let expected_ab = expected_solid_scene(&[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 160,
                tile_h: 240,
                src_w: 160,
                src_h: 240,
                color: COL_A,
            },
            SolidLayer {
                x: 160,
                y: 0,
                tile_w: 160,
                tile_h: 240,
                src_w: 160,
                src_h: 240,
                color: COL_B,
            },
        ]);
        wait_output(&sess, &expected_ab, "initial tiled output");

        // Workspace 2: a deterministic third client fills the output exactly.
        shortcut(&sess, MOD_ALT, KEY_2);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| !e.visible),
            "workspace 2 empty",
        );
        wait_output(&sess, &expected_empty_output(), "workspace 2 background");
        let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("connect c");
        c.commit_solid(COL_C, 320, 240, T).expect("c frame");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 3 && l[2].workspace == 2 && l[2].visible && l[2].tile_w == 320,
            "c on workspace 2",
        );
        let c_key = layout[2].key();
        let expected_c = expected_solid_scene(&[SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        }]);
        wait_output(&sess, &expected_c, "workspace 2 exact solid");

        // Back to workspace 1 (a+b tiled; remembered focus b). Overwrite a's
        // released backing without commit: restoration must use the snapshot.
        shortcut(&sess, MOD_ALT, KEY_1);
        let (before, _layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 3
                    && l[0].visible
                    && l[1].visible
                    && l[1].focused
                    && l[2].workspace == 2
                    && !l[2].visible
            },
            "workspace 1 restored",
        );
        assert_eq!(before["wm_focus"], b_key);
        a.overwrite_backing(COL_D, 160, 240)
            .expect("overwrite a backing without commit");
        let connection_ids = before["active_connection_ids"].clone();
        let keyboard_focus = before["keyboard_focus"].clone();
        assert_eq!(before["accepted_connections"], "3");
        assert_eq!(before["wm_windows"], "3");
        assert_eq!(before["wm_visible"], "2");
        let fd_baseline = sess.fd_count();
        let mut fd_max = fd_baseline;
        let rss_baseline = sess.rss_kib();
        let mut rss_max = rss_baseline;
        let (hdr0, pixels0) = sess.read_output().expect("pre-kill output");
        assert_eq!(pixels0, expected_ab, "pre-kill output must be A+B");
        let epoch0 = hdr0.epoch;
        let worker0 = hdr0.pid;
        wait_output(&sess, &expected_ab, "pre-kill quiet output");

        // Idle worker kill: restored pixels are byte-equal; connection ids,
        // PIDs, workspace/focus and window order are preserved.
        sess.kill_worker(Signal::KILL);
        let epoch1 = epoch0 + 1;
        let restored = sess.wait_status(
            |s| {
                s.get("phase").is_some_and(|v| v == "running")
                    && s.get("epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|v| v >= epoch1)
                    && s.get("accepted_connections") == Some(&"3".to_string())
                    && s.get("active_connection_ids") == Some(&connection_ids)
                    && s.get("restoring").is_some_and(|v| v == "0")
                    && s.get("in_flight").is_some_and(|v| v == "0")
                    && s.get("pending_callbacks").is_some_and(|v| v == "0")
            },
            T,
            "idle kill recovery",
        );
        let worker1: u32 = restored["worker_pid"].parse().expect("worker pid");
        assert_ne!(worker1, worker0);
        let (hdr1, restored_pixels) =
            sess.wait_output_raw(epoch1, &pixels0, T, "restored tiled output");
        assert_eq!(hdr1.epoch, epoch1);
        assert_eq!(hdr1.pid, worker1);
        assert_eq!(restored_pixels, pixels0);
        assert_eq!(restored["active_connection_ids"], connection_ids);
        assert_eq!(restored["wm_focus"], b_key);
        assert_eq!(restored["keyboard_focus"], keyboard_focus);
        assert_eq!(restored["workspace"], "1");
        assert_eq!(restored["wm_windows"], "3");
        assert_eq!(restored["wm_visible"], "2");
        assert_eq!(restored["stale_rejected"], "0");
        assert_eq!(restored["duplicates_ignored"], "0");
        assert_eq!(restored["rejected_commits"], "0");
        let (_, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 3
                    && l[0].visible
                    && l[1].visible
                    && l[1].focused
                    && l[2].workspace == 2
                    && !l[2].visible
            },
            "post-recovery layout",
        );
        assert_ne!(layout[0].key(), b_key);
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());

        // Typed input after idle recovery reaches the same focused terminal
        // over the same connection; hidden c receives nothing.
        b.pump(Duration::from_millis(20)).expect("b pump");
        let b_keys = b.key_events().len();
        let a_keys = a.key_events().len();
        let c_keys = c.key_events().len();
        type_key(&sess, KEY_X);
        b.wait_key_count(b_keys + 2, T)
            .expect("focused b receives key after recovery");
        a.pump(Duration::from_millis(20)).expect("a pump");
        c.pump(Duration::from_millis(20)).expect("c pump");
        assert_eq!(a.key_events().len(), a_keys);
        assert_eq!(c.key_events().len(), c_keys);

        // Workspace switch after recovery shows hidden c exactly and back.
        shortcut(&sess, MOD_ALT, KEY_2);
        let (status, _) = wait_layout(
            &sess,
            |l| {
                l.len() == 3
                    && l[2].visible
                    && l[2].workspace == 2
                    && l[2].focused
                    && l.iter().filter(|e| e.visible).count() == 1
            },
            "workspace 2 after recovery",
        );
        assert_eq!(status["wm_focus"], c_key);
        wait_output(&sess, &expected_c, "workspace 2 exact after recovery");
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| l.iter().filter(|e| e.visible).count() == 2 && l[1].focused,
            "workspace 1 after recovery",
        );
        wait_output(&sess, &expected_ab, "workspace 1 exact after recovery");

        // Active recovery: pause the replacement after writing its restored
        // frame but before restore acknowledgement, then kill it.
        let epoch_before_active = sess.epoch();
        sess.arm_fault("restore_pause");
        sess.kill_worker(Signal::KILL);
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "restore_pause marker missing");
        let paused_epoch = epoch_before_active + 1;
        let paused = sess.wait_status(
            |s| {
                s.get("phase").is_some_and(|v| v == "recovering")
                    && s.get("epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|v| v >= paused_epoch)
                    && s.get("active_connection_ids") == Some(&connection_ids)
            },
            T,
            "replacement paused before restore ack",
        );
        let paused_worker: u32 = paused["worker_pid"].parse().expect("paused pid");
        let (phdr, ppixels) =
            sess.wait_output_raw(paused_epoch, &expected_ab, T, "paused restored frame");
        assert_eq!(phdr.pid, paused_worker);
        assert_eq!(ppixels, expected_ab);
        sess.kill_worker(Signal::KILL);
        let final_epoch = paused_epoch + 1;
        let recovered = sess.wait_status(
            |s| {
                s.get("phase").is_some_and(|v| v == "running")
                    && s.get("epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|v| v >= final_epoch)
                    && s.get("accepted_connections") == Some(&"3".to_string())
                    && s.get("active_connection_ids") == Some(&connection_ids)
                    && s.get("restoring").is_some_and(|v| v == "0")
                    && s.get("in_flight").is_some_and(|v| v == "0")
                    && s.get("pending_callbacks").is_some_and(|v| v == "0")
            },
            T,
            "active recovery complete",
        );
        let (fhdr, fpixels) =
            sess.wait_output_raw(final_epoch, &expected_ab, T, "final restored frame");
        assert_eq!(fhdr.pid, recovered["worker_pid"].parse::<u32>().unwrap());
        assert_eq!(fpixels, expected_ab);
        assert_eq!(recovered["wm_focus"], b_key);
        assert_eq!(recovered["keyboard_focus"], keyboard_focus);
        assert_eq!(recovered["workspace"], "1");
        assert_eq!(recovered["wm_visible"], "2");
        assert_eq!(recovered["stale_rejected"], "0");
        assert_eq!(recovered["duplicates_ignored"], "0");
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());
        let journal = ctl_ok(&sess, "journal");
        assert!(journal.contains("worker_failed"));
        assert!(journal.contains("restoration_completed"));
        assert!(
            fd_max <= fd_baseline + 16,
            "FD growth bound ({transport}): baseline={fd_baseline} max={fd_max}"
        );
        assert!(
            rss_max.saturating_sub(rss_baseline) <= 32 * 1024,
            "RSS growth bound ({transport}): baseline={rss_baseline} max={rss_max}"
        );
        sess.quit();
    }
}
