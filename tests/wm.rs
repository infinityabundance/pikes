//! M1.2 minimal WM default-suite integration tests (no foot/new-process
//! dependency): authority-owned tiling, configures, focus shortcuts,
//! workspaces, hidden-window retention, pointer hit-testing, destroy re-tiling
//! and worker-kill preservation using deterministic real Wayland SHM clients.
//!
//! These tests run in `./lab/run test` (bounded, offline). The real-foot court
//! is `tests/wm_court.rs` via `./lab/run wm-court`.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::Duration;

use common::{
    dim_color, expected_empty_output, expected_solid_scene, expected_solid_scene_dims,
    expected_solid_scene_sized, parse_usable_area, parse_wm_layout, wait_until, FixtureLayer,
    LayerFixtureClient, LockFixtureClient, SessionProc, SolidLayer, SolidPipelinedClient,
    WmFixtureClient, WmLayoutEntry,
};
use pikes::core::control::JsonValue;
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
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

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
    assert_eq!(sess.status()["workspace_count"], "10");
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
    assert_eq!(
        a.toplevel_configures().last().unwrap().states,
        vec![5, 6, 7, 8, 4]
    );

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
        "two windows tiled by dwindle halves",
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

    // Alt+Shift+2 moves focused b to workspace 2 and follows it atomically:
    // the active workspace switches to 2 with b visible/focused and a hidden.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_2);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].workspace == 1
                && !l[0].visible
                && l[1].workspace == 2
                && l[1].visible
                && l[1].tile_w == 320
                && l[1].focused
        },
        "moved b to workspace 2 and followed it",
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

    // Alt+Shift+1 moves b back to workspace 1 and follows it: both windows
    // are visible on active workspace 1 with b focused, exact two-column oracle.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_1);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|entry| entry.workspace == 1 && entry.visible)
                && l[1].focused
        },
        "b moved back to workspace 1 and followed",
    );
    assert_eq!(status["workspace"], "1");
    assert_eq!(status["wm_focus"], layout[1].key());
    assert_layout_tiles(&layout, &[(1, 0, 160, 240), (1, 160, 160, 240)]);
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("b tiled active");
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
fn wm_three_windows_dwindle_swap_move_and_focus_fallback() {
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
                && l[0].tile_w == 160
                && l[0].tile_h == 240
                && l[1].tile_w == 160
                && l[1].tile_h == 120
                && l[2].tile_w == 160
                && l[2].tile_h == 120
                && l[2].focused
        },
        "dwindle three windows",
    );
    assert_eq!(
        layout
            .iter()
            .map(|e| (e.workspace, e.x, e.y, e.tile_w, e.tile_h))
            .collect::<Vec<_>>(),
        vec![
            (1, 0, 0, 160, 240),
            (1, 160, 0, 160, 120),
            (1, 160, 120, 160, 120),
        ]
    );
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    let c_key = layout[2].key();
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
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 160,
            y: 120,
            tile_w: 160,
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected, "dwindle three-window oracle");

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
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 160,
            y: 120,
            tile_w: 160,
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected_swap, "swapped dwindle oracle");

    // Destroy focused b: remaining [a,c] keep the collapsed vertical split
    // and focus falls back to the window now at index 0 (a).
    b.destroy_surface().expect("destroy b");
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == a_key
                && l[0].tile_w == 320
                && l[0].tile_h == 120
                && l[0].focused
        },
        "destroy b retiles a and c",
    );
    assert_eq!(layout[1].key(), c_key);
    assert_eq!(layout[1].tile_w, 320);
    assert_eq!(layout[1].tile_h, 120);
    assert_eq!(status["wm_focus"], a_key);
    let expected_two = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 0,
            y: 120,
            tile_w: 320,
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected_two, "collapsed split oracle after destroy");

    // Focus next -> c, move c to workspace 3 and follow it atomically:
    // active workspace 3 shows c alone at full size; a stays hidden on ws1.
    shortcut(&sess, MOD_ALT, KEY_L);
    wait_layout(&sess, |l| l[1].focused, "focus c");
    shortcut(&sess, MOD_ALT_SHIFT, 4); // Alt+Shift+3
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == a_key
                && l[0].workspace == 1
                && !l[0].visible
                && l[1].key() == c_key
                && l[1].workspace == 3
                && l[1].visible
                && l[1].tile_w == 320
                && l[1].focused
        },
        "move c to workspace 3 and follow",
    );
    assert_eq!(status["workspace"], "3");
    assert_eq!(status["wm_focus"], c_key);
    let expected_full_a = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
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

fn u64_status(status: &BTreeMap<String, String>, key: &str) -> u64 {
    status
        .get(key)
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("missing/non-numeric status {key}: {status:?}"))
}

fn solid_full(color: [u8; 4], src_w: u32, src_h: u32) -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w,
        src_h,
        color,
    }])
}

#[test]
fn wm_workspace_switch_under_in_flight_saturation_is_atomic_and_converges() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
    const COL_D: [u8; 4] = [0xA0, 0xB0, 0xC0, 0xFF];
    const KEY_3: u32 = 4;

    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, transport);
        sess.wait_epoch_running(1, T);

        let mut a =
            SolidPipelinedClient::connect(&sess.socket_path, 160, 120, 8).expect("connect a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
        a.submit_solid(COL_A).expect("a initial submit");
        wait_until(
            || {
                let _ = a.pump(Duration::from_millis(2));
                a.processed_callbacks() >= 1
            },
            T,
            "a initial callback",
        )
        .expect("a initial presented");
        wait_layout(&sess, |l| l.len() == 1 && l[0].visible, "a mapped");
        b.commit_solid(COL_B, 160, 240, T).expect("b initial");
        let (_, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 2
                    && l.iter().all(|entry| entry.visible && entry.tile_w == 160)
                    && l[1].focused
            },
            "ws1 two columns",
        );
        let b_key = layout[1].key();
        let ws1_expected = expected_solid_scene(&[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 160,
                tile_h: 240,
                src_w: 160,
                src_h: 120,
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
        wait_output(&sess, &ws1_expected, "ws1 initial oracle");

        shortcut(&sess, MOD_ALT, KEY_2);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|entry| !entry.visible),
            "ws2 empty",
        );
        wait_output(&sess, &expected_empty_output(), "ws2 empty oracle");
        let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
        let mut d = WmFixtureClient::connect(&sess.socket_path, false).expect("connect d");
        c.commit_solid(COL_C, 320, 240, T).expect("c initial");
        d.commit_solid(COL_D, 320, 240, T).expect("d initial");
        let (_, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 4
                    && l[2].workspace == 2
                    && l[3].workspace == 2
                    && l.iter().filter(|e| e.visible).count() == 2
                    && l[3].focused
            },
            "ws2 two columns",
        );
        let d_key = layout[3].key();
        let ws2_expected = expected_solid_scene(&[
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
                color: COL_D,
            },
        ]);
        wait_output(&sess, &ws2_expected, "ws2 initial oracle");
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| l.len() == 4 && l[0].visible && l[1].visible && !l[2].visible && !l[3].visible,
            "back to ws1",
        );
        wait_output(&sess, &ws1_expected, "ws1 before stall");
        wait_quiet(&sess, "before stall quiet");

        // Replace the idle worker with one paused on its first received scene.
        sess.arm_fault("recv_pause");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(2, T);
        sess.wait_output_raw(2, &ws1_expected, T, "restored ws1 before saturate");
        let restored = wait_quiet(&sess, "restored before saturate");
        assert_eq!(restored["epoch"], "2");
        assert_eq!(restored["workspace"], "1");
        let worker_pid_stalled = restored["worker_pid"].clone();
        let gen_before_sat = u64_status(&restored, "scene_generation");
        let acked_before_sat = u64_status(&restored, "scene_acked_generation");
        assert_eq!(gen_before_sat, acked_before_sat);
        let focus_before = restored["wm_focus"].clone();
        let keyboard_before = restored["keyboard_focus"].clone();
        assert_eq!(focus_before, b_key);
        assert_eq!(keyboard_before, b_key);
        let rejected_before = u64_status(&restored, "rejected_commits");
        let accepted_before = u64_status(&restored, "wm_tx_accepted");
        let deferred_before = u64_status(&restored, "wm_tx_deferred");
        let coalesced_before = u64_status(&restored, "wm_tx_coalesced");
        let (hdr_before, _) = sess.read_output().expect("pre-saturation output");
        let fd_baseline = sess.fd_count();
        let rss_baseline = sess.rss_kib();
        let mut fd_max = fd_baseline;
        let mut rss_max = rss_baseline;
        b.pump(Duration::from_millis(20)).expect("b baseline pump");
        c.pump(Duration::from_millis(20)).expect("c baseline pump");
        d.pump(Duration::from_millis(20)).expect("d baseline pump");
        let b_conf_before = b.configure_count();
        let c_conf_before = c.configure_count();
        let d_conf_before = d.configure_count();

        // Fill the 64-entry in-flight budget with visible scene transactions
        // while the worker is stalled; excess commits are rejected atomically.
        let attempts = 80usize;
        let a_submitted_before = a.submitted_frames();
        let a_released_before = a.release_total();
        let mut submitted = 0usize;
        let deadline = std::time::Instant::now() + T;
        let mut marker_seen = false;
        while submitted < attempts {
            a.dispatch_pending_and_absorb().expect("saturation absorb");
            while a.has_free_buffer() && submitted < attempts {
                a.submit_solid(COL_A).expect("saturation submit");
                submitted += 1;
                if submitted == 1 && !marker_seen {
                    let marker = sess.wait_fault_marker(T);
                    assert!(marker.exists(), "recv_pause marker missing");
                    marker_seen = true;
                }
            }
            if submitted < attempts {
                assert!(
                    std::time::Instant::now() < deadline,
                    "timeout submitting saturation frames at {submitted}"
                );
                a.pump(Duration::from_millis(2)).expect("pump saturation");
            }
        }
        let deadline = std::time::Instant::now() + T;
        let saturated = loop {
            a.dispatch_pending_and_absorb()
                .expect("saturation absorb drain");
            let st = sess.status();
            let released = a.release_total().saturating_sub(a_released_before);
            let rejected = u64_status(&st, "rejected_commits").saturating_sub(rejected_before);
            if released == attempts as u64
                && rejected == (attempts - 64) as u64
                && st["in_flight"] == "64"
                && st["pending_callbacks"] == "64"
            {
                break st;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timeout saturation state: st={st:?} released={released}"
            );
            a.pump(Duration::from_millis(5))
                .expect("pump saturation drain");
        };
        assert_eq!(a.submitted_frames() - a_submitted_before, attempts as u64);
        assert_eq!(saturated["workers_spawned"], "2");
        assert_eq!(saturated["worker_pid"], worker_pid_stalled);
        assert_eq!(saturated["epoch"], "2");
        let gen_saturated = u64_status(&saturated, "scene_generation");
        assert_eq!(gen_saturated, gen_before_sat + 64);
        assert_eq!(
            u64_status(&saturated, "scene_acked_generation"),
            acked_before_sat
        );
        let accepted_saturated = u64_status(&saturated, "wm_tx_accepted");
        assert_eq!(accepted_saturated, accepted_before + 64);
        let (hdr_saturated, _) = sess.read_output().expect("saturated output");
        assert_eq!(
            hdr_saturated.seq, hdr_before.seq,
            "stalled worker must not publish saturation frames"
        );
        assert_eq!(saturated["wm_focus"], focus_before);
        assert_eq!(saturated["keyboard_focus"], keyboard_before);

        // While saturated, a swap (geometry/order/focus/configure change) and
        // two workspace switches are all rejected atomically and coalesced into
        // one pending desired target. Accepted WM state, scene generation,
        // input routing, configures and output stay untouched.
        shortcut(&sess, MOD_ALT_SHIFT, KEY_H);
        let st1 = sess.status();
        assert_eq!(st1["wm_tx_pending"], "1");
        assert_eq!(st1["workspace"], "1");
        assert_eq!(st1["wm_focus"], focus_before);
        assert_eq!(st1["keyboard_focus"], keyboard_before);
        assert_eq!(u64_status(&st1, "scene_generation"), gen_saturated);
        assert_eq!(u64_status(&st1, "wm_tx_deferred"), deferred_before + 1);
        assert_eq!(u64_status(&st1, "wm_tx_coalesced"), coalesced_before);
        assert_eq!(u64_status(&st1, "wm_tx_accepted"), accepted_saturated);

        shortcut(&sess, MOD_ALT, KEY_3);
        let st2 = sess.status();
        assert_eq!(st2["wm_tx_pending"], "1");
        assert_eq!(st2["workspace"], "1");
        assert_eq!(st2["wm_focus"], focus_before);
        assert_eq!(st2["keyboard_focus"], keyboard_before);
        assert_eq!(u64_status(&st2, "scene_generation"), gen_saturated);
        assert_eq!(u64_status(&st2, "wm_tx_deferred"), deferred_before + 2);
        assert_eq!(u64_status(&st2, "wm_tx_coalesced"), coalesced_before + 1);

        shortcut(&sess, MOD_ALT, KEY_2);
        let st3 = sess.status();
        assert_eq!(st3["wm_tx_pending"], "1");
        assert_eq!(st3["workspace"], "1");
        assert_eq!(st3["wm_focus"], focus_before);
        assert_eq!(st3["keyboard_focus"], keyboard_before);
        assert_eq!(u64_status(&st3, "scene_generation"), gen_saturated);
        assert_eq!(u64_status(&st3, "wm_tx_deferred"), deferred_before + 3);
        assert_eq!(u64_status(&st3, "wm_tx_coalesced"), coalesced_before + 2);
        b.pump(Duration::from_millis(30)).expect("b pump pending");
        c.pump(Duration::from_millis(30)).expect("c pump pending");
        d.pump(Duration::from_millis(30)).expect("d pump pending");
        assert_eq!(
            b.configure_count(),
            b_conf_before,
            "b configure advanced while rejected"
        );
        assert_eq!(
            c.configure_count(),
            c_conf_before,
            "c configure advanced while rejected"
        );
        assert_eq!(
            d.configure_count(),
            d_conf_before,
            "d configure advanced while rejected"
        );
        let (hdr_pending, _) = sess.read_output().expect("pending output");
        assert_eq!(hdr_pending.seq, hdr_before.seq);

        // Resume the worker. All 64 queued scenes (ws1 only) drain, then the
        // coalesced pending ws2 transaction is sent once and acknowledged.
        sess.release_fault();
        let mut last_seq = hdr_before.seq;
        let mut observed_frames = 0u64;
        let mut saw_ws2 = false;
        let deadline = std::time::Instant::now() + T;
        let final_status = loop {
            let st = sess.status();
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= 2 && hdr.seq > last_seq {
                    assert!(
                        pixels == ws1_expected || pixels == ws2_expected,
                        "mixed-workspace frame observed at seq {} ({transport})",
                        hdr.seq
                    );
                    if pixels == ws2_expected {
                        saw_ws2 = true;
                    }
                    observed_frames += 1;
                    last_seq = hdr.seq;
                }
            }
            let drained = st["phase"] == "running"
                && st["restoring"] == "0"
                && st["in_flight"] == "0"
                && st["pending_callbacks"] == "0"
                && st["wm_tx_pending"] == "0"
                && st["scene_pending"] == "0"
                && st["scene_generation"] == st["scene_acked_generation"]
                && st["workspace"] == "2";
            if drained && saw_ws2 {
                if let Some((_, pixels)) = sess.read_output() {
                    if pixels == ws2_expected {
                        break st;
                    }
                }
            }
            fd_max = fd_max.max(sess.fd_count());
            rss_max = rss_max.max(sess.rss_kib());
            assert!(
                std::time::Instant::now() < deadline,
                "timeout convergence after saturation ({transport}): st={st:?} frames={observed_frames}"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        let (final_hdr, final_pixels) = sess.read_output().expect("final output");
        assert_eq!(final_pixels, ws2_expected);
        assert_eq!(
            final_hdr.seq,
            hdr_before.seq + 64 + 1,
            "expected one atomic composed frame per accepted transaction ({transport})"
        );
        assert!(observed_frames >= 1);
        assert_eq!(final_status["workspace"], "2");
        assert_eq!(final_status["wm_focus"], d_key);
        assert_eq!(final_status["keyboard_focus"], d_key);
        assert_eq!(final_status["wm_visible"], "2");
        assert_eq!(final_status["wm_tx_pending"], "0");
        assert_eq!(final_status["scene_pending"], "0");
        assert!(u64_status(&final_status, "wm_tx_deferred") >= deferred_before + 3);
        assert!(u64_status(&final_status, "wm_tx_coalesced") >= coalesced_before + 2);
        assert!(u64_status(&final_status, "wm_tx_accepted") > accepted_saturated);
        assert_eq!(final_status["stale_rejected"], "0");
        assert_eq!(final_status["duplicates_ignored"], "0");
        assert_eq!(final_status["pending_removes"], "0");
        let (_, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 4
                    && l.iter().filter(|e| e.visible).count() == 2
                    && l[2].tile_w == 160
                    && l[3].tile_w == 160
                    && l[3].focused
            },
            "final ws2 layout",
        );
        assert!(layout[2].visible && layout[3].visible);
        assert_eq!(layout[2].configured_w, 160);
        assert_eq!(layout[3].configured_w, 160);
        assert!(layout[3].configured_active);
        // All accepted callbacks completed exactly once and every client buffer
        // was released.
        wait_until(
            || {
                let _ = a.pump(Duration::from_millis(2));
                a.processed_callbacks() == a.submitted_frames() as usize
                    && a.release_total() == a.submitted_frames()
            },
            T,
            "saturation client callbacks and releases",
        )
        .expect("all saturation callbacks/releases complete");
        assert_eq!(a.pending_callbacks(), 0);
        b.pump(Duration::from_millis(20)).expect("b final pump");
        c.pump(Duration::from_millis(20)).expect("c final pump");
        d.pump(Duration::from_millis(20)).expect("d final pump");
        wait_quiet(&sess, "final quiet");
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());
        let fd_final = sess.fd_count();
        assert!(
            fd_final <= fd_baseline + 16,
            "FD growth bound after convergence ({transport}): baseline={fd_baseline} final={fd_final}"
        );
        assert!(
            fd_max <= fd_baseline + 128 + 16,
            "peak FD bound under saturation ({transport}): baseline={fd_baseline} max={fd_max}"
        );
        assert!(
            rss_max.saturating_sub(rss_baseline) <= 32 * 1024,
            "RSS growth bound ({transport}): baseline={rss_baseline} max={rss_max}"
        );
        eprintln!(
            "wm_saturation transport={transport} attempts={attempts} accepted_commits=64 rejected_commits={} deferred_delta={} coalesced_delta={} frames_observed={observed_frames} final_seq_delta={} fd_peak_delta={} fd_final_delta={} rss_peak_delta_kib={}",
            u64_status(&final_status, "rejected_commits").saturating_sub(rejected_before),
            u64_status(&final_status, "wm_tx_deferred").saturating_sub(deferred_before),
            u64_status(&final_status, "wm_tx_coalesced").saturating_sub(coalesced_before),
            final_hdr.seq.saturating_sub(hdr_before.seq),
            fd_max.saturating_sub(fd_baseline),
            fd_final.saturating_sub(fd_baseline),
            rss_max.saturating_sub(rss_baseline),
        );
        sess.quit();
    }
}

#[test]
fn wm_follow_move_under_saturation_is_atomic_and_converges() {
    let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, "arena");
    sess.wait_epoch_running(1, T);
    let mut a = SolidPipelinedClient::connect(&sess.socket_path, 160, 120, 8).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.submit_solid(COL_A).expect("a initial submit");
    wait_until(
        || {
            let _ = a.pump(Duration::from_millis(2));
            a.processed_callbacks() >= 1
        },
        T,
        "a initial callback",
    )
    .expect("a initial presented");
    wait_layout(&sess, |l| l.len() == 1 && l[0].visible, "a mapped");
    b.commit_solid(COL_B, 320, 240, T).expect("b initial");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|entry| entry.visible && entry.tile_w == 160)
                && l[1].focused
        },
        "ws1 two columns",
    );
    let b_key = layout[1].key();
    let ws1_expected = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 160,
            src_h: 120,
            color: COL_A,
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
    wait_output(&sess, &ws1_expected, "ws1 initial oracle");
    wait_quiet(&sess, "before follow saturation quiet");

    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    sess.wait_output_raw(2, &ws1_expected, T, "restored ws1 before follow saturate");
    let restored = wait_quiet(&sess, "restored before follow saturate");
    assert_eq!(restored["epoch"], "2");
    assert_eq!(restored["workspace"], "1");
    let worker_pid = restored["worker_pid"].clone();
    let gen_before = u64_status(&restored, "scene_generation");
    let acked_before = u64_status(&restored, "scene_acked_generation");
    let accepted_before = u64_status(&restored, "wm_tx_accepted");
    let deferred_before = u64_status(&restored, "wm_tx_deferred");
    let rejected_before = u64_status(&restored, "rejected_commits");
    let focus_before = restored["wm_focus"].clone();
    let keyboard_before = restored["keyboard_focus"].clone();
    assert_eq!(focus_before, b_key);
    assert_eq!(keyboard_before, b_key);
    let (hdr_before, _) = sess.read_output().expect("pre follow-saturation output");
    let a_released_before = a.release_total();

    let attempts = 80usize;
    let mut submitted = 0usize;
    let deadline = std::time::Instant::now() + T;
    let mut marker_seen = false;
    while submitted < attempts {
        a.dispatch_pending_and_absorb().expect("saturation absorb");
        while a.has_free_buffer() && submitted < attempts {
            a.submit_solid(COL_A).expect("saturation submit");
            submitted += 1;
            if submitted == 1 && !marker_seen {
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists(), "recv_pause marker missing");
                marker_seen = true;
            }
        }
        if submitted < attempts {
            assert!(
                std::time::Instant::now() < deadline,
                "timeout submitting follow-saturation frames at {submitted}"
            );
            a.pump(Duration::from_millis(2)).expect("pump saturation");
        }
    }
    let deadline = std::time::Instant::now() + T;
    let saturated = loop {
        a.dispatch_pending_and_absorb()
            .expect("saturation absorb drain");
        let st = sess.status();
        let released = a.release_total().saturating_sub(a_released_before);
        let rejected = u64_status(&st, "rejected_commits").saturating_sub(rejected_before);
        if released == attempts as u64
            && rejected == (attempts - 64) as u64
            && st["in_flight"] == "64"
            && st["pending_callbacks"] == "64"
        {
            break st;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout follow-saturation state: st={st:?} released={released}"
        );
        a.pump(Duration::from_millis(5))
            .expect("pump saturation drain");
    };
    assert_eq!(saturated["workers_spawned"], "2");
    assert_eq!(saturated["worker_pid"], worker_pid);
    assert_eq!(saturated["epoch"], "2");
    let gen_saturated = u64_status(&saturated, "scene_generation");
    assert_eq!(gen_saturated, gen_before + 64);
    assert_eq!(
        u64_status(&saturated, "scene_acked_generation"),
        acked_before
    );
    let accepted_saturated = u64_status(&saturated, "wm_tx_accepted");
    assert_eq!(accepted_saturated, accepted_before + 64);
    let (hdr_saturated, _) = sess.read_output().expect("follow-saturated output");
    assert_eq!(hdr_saturated.seq, hdr_before.seq);
    assert_eq!(saturated["wm_focus"], focus_before);
    assert_eq!(saturated["keyboard_focus"], keyboard_before);

    // A follow move under saturation is deferred atomically: accepted WM,
    // scene generation, input routing and output stay untouched.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_2);
    let pending = sess.status();
    assert_eq!(pending["wm_tx_pending"], "1");
    assert_eq!(pending["workspace"], "1");
    assert_eq!(pending["wm_focus"], focus_before);
    assert_eq!(pending["keyboard_focus"], keyboard_before);
    assert_eq!(u64_status(&pending, "scene_generation"), gen_saturated);
    assert_eq!(u64_status(&pending, "wm_tx_deferred"), deferred_before + 1);
    assert_eq!(u64_status(&pending, "wm_tx_accepted"), accepted_saturated);
    let (hdr_pending, _) = sess.read_output().expect("follow-pending output");
    assert_eq!(hdr_pending.seq, hdr_before.seq);

    let ws2_expected = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    sess.release_fault();
    let deadline = std::time::Instant::now() + T;
    let mut last_seq = hdr_before.seq;
    let mut saw_ws2 = false;
    let final_status = loop {
        let st = sess.status();
        if let Some((hdr, pixels)) = sess.read_output() {
            if hdr.epoch >= 2 && hdr.seq > last_seq {
                assert!(
                    pixels == ws1_expected || pixels == ws2_expected,
                    "mixed frame observed at seq {} during follow saturation",
                    hdr.seq
                );
                if pixels == ws2_expected {
                    saw_ws2 = true;
                }
                last_seq = hdr.seq;
            }
        }
        let drained = st["phase"] == "running"
            && st["restoring"] == "0"
            && st["in_flight"] == "0"
            && st["pending_callbacks"] == "0"
            && st["wm_tx_pending"] == "0"
            && st["scene_pending"] == "0"
            && st["scene_generation"] == st["scene_acked_generation"]
            && st["workspace"] == "2";
        if drained && saw_ws2 {
            if let Some((_, pixels)) = sess.read_output() {
                if pixels == ws2_expected {
                    break st;
                }
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout follow-saturation convergence: st={st:?} last_seq={last_seq}"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    let (final_hdr, final_pixels) = sess.read_output().expect("final follow-saturation output");
    assert_eq!(final_pixels, ws2_expected);
    assert_eq!(
        final_hdr.seq,
        hdr_before.seq + 64 + 1,
        "one atomic frame per accepted transaction and one for the coalesced follow move"
    );
    assert_eq!(final_status["workspace"], "2");
    assert_eq!(final_status["wm_focus"], b_key);
    assert_eq!(final_status["keyboard_focus"], b_key);
    assert_eq!(final_status["wm_visible"], "1");
    assert_eq!(final_status["wm_tx_pending"], "0");
    assert_eq!(final_status["stale_rejected"], "0");
    assert_eq!(final_status["duplicates_ignored"], "0");
    assert!(u64_status(&final_status, "wm_tx_deferred") > deferred_before);
    assert!(u64_status(&final_status, "wm_tx_accepted") > accepted_saturated);
    let (_, final_layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].workspace == 1
                && !l[0].visible
                && l[1].workspace == 2
                && l[1].visible
                && l[1].tile_w == 320
                && l[1].focused
        },
        "final ws2 single follow layout",
    );
    assert_eq!(final_layout[1].key(), b_key);
    wait_until(
        || {
            let _ = a.pump(Duration::from_millis(2));
            a.processed_callbacks() == a.submitted_frames() as usize
                && a.release_total() == a.submitted_frames()
        },
        T,
        "follow saturation callbacks and releases",
    )
    .expect("all follow saturation callbacks/releases complete");
    wait_quiet(&sess, "final follow saturation quiet");
    sess.quit();
}

#[test]
fn wm_repeated_switching_during_restoration_coalesces_to_one_atomic_frame() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
    const COL_D: [u8; 4] = [0xA0, 0xB0, 0xC0, 0xFF];
    const KEY_3: u32 = 4;

    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, transport);
        sess.wait_epoch_running(1, T);
        let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
        a.commit_solid(COL_A, 320, 240, T).expect("a initial");
        b.commit_solid(COL_B, 320, 240, T).expect("b initial");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160) && l[1].focused,
            "ws1 two columns",
        );
        let b_key = layout[1].key();
        let ws1_expected = expected_solid_scene(&[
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
                color: COL_B,
            },
        ]);
        wait_output(&sess, &ws1_expected, "ws1 initial oracle");

        shortcut(&sess, MOD_ALT, KEY_2);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| !e.visible),
            "ws2 empty",
        );
        let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
        let mut d = WmFixtureClient::connect(&sess.socket_path, false).expect("connect d");
        c.commit_solid(COL_C, 320, 240, T).expect("c initial");
        d.commit_solid(COL_D, 320, 240, T).expect("d initial");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 4 && l.iter().filter(|e| e.visible).count() == 2 && l[3].focused,
            "ws2 two columns",
        );
        let d_key = layout[3].key();
        let ws2_expected = expected_solid_scene(&[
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
                color: COL_D,
            },
        ]);
        wait_output(&sess, &ws2_expected, "ws2 initial oracle");
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| l.iter().filter(|e| e.visible).count() == 2 && l[0].visible && l[1].visible,
            "back to ws1",
        );
        wait_output(&sess, &ws1_expected, "ws1 before restore");
        wait_quiet(&sess, "before restore quiet");
        let accepted_before = u64_status(&sess.status(), "wm_tx_accepted");
        let fd_baseline = sess.fd_count();
        let rss_baseline = sess.rss_kib();
        let mut fd_max = fd_baseline;
        let mut rss_max = rss_baseline;

        sess.arm_fault("restore_pause");
        sess.kill_worker(Signal::KILL);
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "restore_pause marker missing");
        let paused = sess.wait_status(
            |s| {
                s.get("phase").is_some_and(|v| v == "recovering")
                    && s.get("restoring").is_some_and(|v| v == "1")
                    && s.get("epoch") == Some(&"2".to_string())
            },
            T,
            "restore paused",
        );
        let (restored_hdr, restored_pixels) = sess.read_output().expect("paused restored output");
        assert_eq!(restored_hdr.epoch, 2);
        assert_eq!(restored_pixels, ws1_expected);
        let gen_captured = u64_status(&paused, "scene_generation");

        for key in [KEY_2, KEY_1, KEY_2, KEY_1, KEY_2, KEY_3, KEY_2] {
            shortcut(&sess, MOD_ALT, key);
        }
        let pending = sess.status();
        assert_eq!(pending["phase"], "recovering");
        assert_eq!(pending["restoring"], "1");
        assert_eq!(pending["workspace"], "2");
        assert_eq!(pending["scene_pending"], "1");
        assert_eq!(pending["wm_tx_pending"], "0");
        assert_eq!(pending["wm_focus"], d_key);
        assert_eq!(pending["keyboard_focus"], d_key);
        assert_eq!(u64_status(&pending, "scene_generation"), gen_captured + 7);
        assert!(u64_status(&pending, "scene_coalesced") >= 6);
        assert!(u64_status(&pending, "pending_scene_callbacks") == 0);
        assert_eq!(u64_status(&pending, "wm_tx_accepted"), accepted_before + 7);
        let (still_restored_hdr, still_restored_pixels) =
            sess.read_output().expect("still paused restored output");
        assert_eq!(still_restored_hdr.seq, restored_hdr.seq);
        assert_eq!(still_restored_pixels, ws1_expected);

        sess.release_fault();
        let final_status = wait_status_and_output(
            &sess,
            T,
            &[ws1_expected.clone(), ws2_expected.clone()],
            |st| {
                st["phase"] == "running"
                    && st["restoring"] == "0"
                    && st["in_flight"] == "0"
                    && st["pending_callbacks"] == "0"
                    && st["scene_pending"] == "0"
                    && st["wm_tx_pending"] == "0"
                    && st["workspace"] == "2"
                    && st["scene_generation"] == st["scene_acked_generation"]
            },
            &ws2_expected,
            "restoration repeated switching convergence",
        );
        let (final_hdr, final_pixels) = sess.read_output().expect("final restored switch output");
        assert_eq!(final_pixels, ws2_expected);
        assert_eq!(
            final_hdr.seq,
            restored_hdr.seq + 1,
            "repeated switches during restoration compose one final scene frame ({transport})"
        );
        assert_eq!(final_status["wm_focus"], d_key);
        assert_eq!(final_status["keyboard_focus"], d_key);
        assert_eq!(final_status["wm_visible"], "2");
        assert_eq!(final_status["stale_rejected"], "0");
        assert_eq!(final_status["duplicates_ignored"], "0");
        assert_eq!(final_status["rejected_commits"], "0");
        assert_eq!(final_status["pending_removes"], "0");
        wait_layout(
            &sess,
            |l| {
                l.len() == 4
                    && l.iter().filter(|e| e.visible).count() == 2
                    && l[2].configured_w == 160
                    && l[3].configured_active
            },
            "final ws2 layout after restore switches",
        );
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());

        // Hidden ws1 retained contents restore exactly after recovery.
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| l.iter().filter(|e| e.visible).count() == 2 && l[1].focused,
            "ws1 restored after recovery",
        );
        wait_output(&sess, &ws1_expected, "ws1 retained after restore switches");
        let st_back = wait_quiet(&sess, "ws1 quiet after restore switches");
        assert_eq!(st_back["workspace"], "1");
        assert_eq!(st_back["wm_focus"], b_key);
        assert_eq!(st_back["keyboard_focus"], b_key);
        assert_eq!(st_back["stale_rejected"], "0");
        assert_eq!(st_back["duplicates_ignored"], "0");
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());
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

fn wait_status_and_output<F: FnMut(&BTreeMap<String, String>) -> bool>(
    sess: &SessionProc,
    timeout: Duration,
    allowed_frames: &[Vec<u8>],
    mut pred: F,
    final_expected: &[u8],
    what: &str,
) -> BTreeMap<String, String> {
    let deadline = std::time::Instant::now() + timeout;
    let mut last_seq: Option<u64> = None;
    loop {
        let st = sess.status();
        if let Some((hdr, pixels)) = sess.read_output() {
            if last_seq != Some(hdr.seq) {
                assert!(
                    allowed_frames.iter().any(|frame| frame == &pixels),
                    "unexpected mixed-workspace frame at seq {} during {what}",
                    hdr.seq
                );
                last_seq = Some(hdr.seq);
            }
        }
        if pred(&st) {
            if let Some((_, pixels)) = sess.read_output() {
                if pixels == final_expected {
                    return st;
                }
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout waiting for {what}; last status: {st:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn wm_disconnect_during_restoration_transition_retires_legally_and_converges() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
    const COL_C: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];
    const COL_D: [u8; 4] = [0xA0, 0xB0, 0xC0, 0xFF];

    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, transport);
        sess.wait_epoch_running(1, T);
        let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
        a.commit_solid(COL_A, 320, 240, T).expect("a initial");
        b.commit_solid(COL_B, 320, 240, T).expect("b initial");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| e.visible) && l[1].focused,
            "ws1 a+b",
        );
        let b_key = layout[1].key();
        let ws1_expected = expected_solid_scene(&[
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
                color: COL_B,
            },
        ]);
        wait_output(&sess, &ws1_expected, "ws1 initial oracle");

        shortcut(&sess, MOD_ALT, KEY_2);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| !e.visible),
            "ws2 empty",
        );
        let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
        let mut d = WmFixtureClient::connect(&sess.socket_path, false).expect("connect d");
        c.commit_solid(COL_C, 320, 240, T).expect("c initial");
        d.commit_solid(COL_D, 320, 240, T).expect("d initial");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 4 && l.iter().filter(|e| e.visible).count() == 2 && l[3].focused,
            "ws2 c+d",
        );
        let c_key = layout[2].key();
        let d_key = layout[3].key();
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_output(&sess, &ws1_expected, "ws1 before restore");
        wait_quiet(&sess, "before restore quiet");
        let fd_baseline = sess.fd_count();
        let rss_baseline = sess.rss_kib();
        let mut fd_max = fd_baseline;
        let mut rss_max = rss_baseline;
        let accepted_conns_before = u64_status(&sess.status(), "accepted_connections");

        sess.arm_fault("restore_pause");
        sess.kill_worker(Signal::KILL);
        let marker = sess.wait_fault_marker(T);
        assert!(marker.exists(), "restore_pause marker missing");
        sess.wait_status(
            |s| {
                s.get("phase").is_some_and(|v| v == "recovering")
                    && s.get("restoring").is_some_and(|v| v == "1")
            },
            T,
            "restore paused",
        );
        let (restored_hdr, restored_pixels) = sess.read_output().expect("paused restored output");
        assert_eq!(restored_pixels, ws1_expected);
        let gen_before = u64_status(&sess.status(), "scene_generation");

        // Switch to ws2 while the Hello restoration is in flight (accepted into
        // the single coalesced pending scene), then disconnect the ws2 and ws1
        // clients mid-transition.
        shortcut(&sess, MOD_ALT, KEY_2);
        let st_sw = sess.status();
        assert_eq!(st_sw["workspace"], "2");
        assert_eq!(st_sw["scene_pending"], "1");
        assert_eq!(st_sw["wm_tx_pending"], "0");
        assert_eq!(st_sw["keyboard_focus"], d_key);
        assert_eq!(u64_status(&st_sw, "scene_generation"), gen_before + 1);
        let coalesced_before = u64_status(&st_sw, "scene_coalesced");

        drop(c);
        let st_c = sess.wait_status(
            |s| {
                s.get("wm_windows") == Some(&"3".to_string())
                    && s.get("wm_visible") == Some(&"1".to_string())
                    && s.get("scene_pending") == Some(&"1".to_string())
            },
            T,
            "ws2 c disconnect during restore",
        );
        let layout = parse_wm_layout(&st_c).expect("layout after c disconnect");
        assert!(!layout.iter().any(|entry| entry.key() == c_key));
        let gen_after_c = u64_status(&st_c, "scene_generation");
        assert_eq!(gen_after_c, gen_before + 2);
        assert!(u64_status(&st_c, "scene_coalesced") > coalesced_before);
        // D is now the only ws2 window and receives the full-tile configure.
        d.wait_toplevel_configure(320, 240, true, T)
            .expect("d full-tile configure after c disconnect");

        drop(a);
        let st_a = sess.wait_status(
            |s| {
                s.get("wm_windows") == Some(&"2".to_string())
                    && s.get("active_connections") == Some(&"2".to_string())
                    && s.get("scene_pending") == Some(&"1".to_string())
            },
            T,
            "ws1 hidden a disconnect during restore",
        );
        // Hidden removal changes retained state without a new scene generation
        // or pending-scene replacement.
        assert_eq!(u64_status(&st_a, "scene_generation"), gen_after_c);
        // A hidden-workspace commit from B during the transition completes its
        // callback/release with no scene generation change and no worker op.
        b.commit_solid(COL_B, 320, 240, T)
            .expect("hidden b commit during restore transition");
        let st_after_b = sess.status();
        assert_eq!(u64_status(&st_after_b, "scene_generation"), gen_after_c);
        assert_eq!(st_after_b["scene_pending"], "1");
        assert_eq!(st_after_b["restoring"], "1");
        assert_eq!(st_after_b["workspace"], "2");
        assert_eq!(st_after_b["keyboard_focus"], d_key);
        assert_eq!(st_after_b["in_flight"], "0");
        assert_eq!(st_after_b["pending_callbacks"], "0");
        assert_eq!(
            sess.read_output().expect("paused output").0.seq,
            restored_hdr.seq
        );

        sess.release_fault();
        let ws2_d = solid_full(COL_D, 320, 240);
        let final_status = wait_status_and_output(
            &sess,
            T,
            &[ws1_expected.clone(), ws2_d.clone()],
            |st| {
                st["phase"] == "running"
                    && st["restoring"] == "0"
                    && st["in_flight"] == "0"
                    && st["pending_callbacks"] == "0"
                    && st["scene_pending"] == "0"
                    && st["wm_tx_pending"] == "0"
                    && st["workspace"] == "2"
                    && st["scene_generation"] == st["scene_acked_generation"]
            },
            &ws2_d,
            "disconnect transition convergence",
        );
        let (final_hdr, final_pixels) = sess.read_output().expect("final disconnect transition");
        assert_eq!(final_pixels, ws2_d);
        assert_eq!(
            final_hdr.seq,
            restored_hdr.seq + 1,
            "coalesced remove/switch transition composes one final frame ({transport})"
        );
        assert_eq!(final_status["wm_windows"], "2");
        assert_eq!(final_status["wm_visible"], "1");
        assert_eq!(final_status["wm_focus"], d_key);
        assert_eq!(final_status["keyboard_focus"], d_key);
        assert_eq!(
            u64_status(&final_status, "accepted_connections"),
            accepted_conns_before
        );
        assert_eq!(final_status["active_connections"], "2");
        assert_eq!(final_status["stale_rejected"], "0");
        assert_eq!(final_status["duplicates_ignored"], "0");
        assert_eq!(final_status["rejected_commits"], "0");
        assert_eq!(final_status["pending_removes"], "0");
        wait_layout(
            &sess,
            |l| {
                l.len() == 2
                    && l.iter().filter(|e| e.visible).count() == 1
                    && l.iter()
                        .any(|e| e.key() == d_key && e.tile_w == 320 && e.focused)
            },
            "final layout after disconnects",
        );
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());

        // Hidden ws1 now contains only B; switching back restores it exactly.
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| {
                l.len() == 2
                    && l.iter().filter(|e| e.visible).count() == 1
                    && l[0].visible
                    && l[0].focused
            },
            "ws1 b only",
        );
        wait_output(&sess, &solid_full(COL_B, 320, 240), "ws1 b retained");
        let st_back = wait_quiet(&sess, "ws1 after disconnect transitions");
        assert_eq!(st_back["workspace"], "1");
        assert_eq!(st_back["wm_focus"], b_key);
        assert_eq!(st_back["keyboard_focus"], b_key);
        assert_eq!(st_back["stale_rejected"], "0");
        assert_eq!(st_back["duplicates_ignored"], "0");
        fd_max = fd_max.max(sess.fd_count());
        rss_max = rss_max.max(sess.rss_kib());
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

#[test]
fn wm_hidden_sustained_animation_does_not_present_or_drive_worker() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_H: [u8; 4] = [0x80, 0x40, 0x20, 0xFF];
    const COL_JUNK: [u8; 4] = [0xEE, 0xDD, 0xCC, 0xFF];
    const HIDDEN_FRAMES: usize = 120;
    const VISIBLE_FRAMES: usize = 10;

    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
        a.commit_solid(COL_A, 320, 240, T).expect("a initial");
        wait_layout(&sess, |l| l.len() == 1 && l[0].visible, "a mapped");
        wait_output(&sess, &solid_full(COL_A, 320, 240), "a initial oracle");

        shortcut(&sess, MOD_ALT, KEY_2);
        wait_layout(&sess, |l| l.len() == 1 && !l[0].visible, "ws2 empty");
        let mut h = WmFixtureClient::connect(&sess.socket_path, false).expect("connect h");
        h.commit_solid(COL_H, 160, 120, T).expect("h initial");
        wait_layout(&sess, |l| l.len() == 2 && l[1].visible, "h visible once");
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l[0].visible && !l[1].visible,
            "h hidden",
        );
        wait_output(
            &sess,
            &solid_full(COL_A, 320, 240),
            "a visible before hidden animation",
        );
        let base_status = wait_quiet(&sess, "hidden animation baseline");
        let gen_before = u64_status(&base_status, "scene_generation");
        let acked_before = u64_status(&base_status, "scene_acked_generation");
        let presented_before = u64_status(&base_status, "presented_seq");
        let ipc_before = u64_status(&base_status, "ipc_messages");
        let hidden_before = u64_status(&base_status, "hidden_commits");
        let snapshots_before = u64_status(&base_status, "snapshots");
        let live_bytes_before = u64_status(&base_status, "live_snapshot_bytes");
        let worker_pid = base_status["worker_pid"].clone();
        let (hdr_before, pixels_before) = sess.read_output().expect("baseline output");
        assert_eq!(pixels_before, solid_full(COL_A, 320, 240));
        let fd_baseline = sess.fd_count();
        let rss_baseline = sess.rss_kib();
        let cpu_before = sess.cpu_ticks();

        let mut last_hidden = COL_H;
        for i in 0..HIDDEN_FRAMES {
            let v = (i as u8).wrapping_mul(3).wrapping_add(1);
            last_hidden = [v, v.wrapping_add(17), v.wrapping_add(51), 0xFF];
            h.commit_solid(last_hidden, 160, 120, T)
                .expect("hidden animation commit completes callback and release");
        }
        // Overwrite the released client backing without committing; the
        // authority's retained snapshot must still present the last hidden color.
        h.overwrite_backing(COL_JUNK, 160, 120)
            .expect("overwrite hidden released backing");
        let after_hidden = wait_quiet(&sess, "after hidden animation");
        let cpu_after = sess.cpu_ticks();
        let (hdr_after, pixels_after) = sess.read_output().expect("after hidden animation output");
        assert_eq!(
            hdr_after.seq, hdr_before.seq,
            "hidden animation must not publish frames ({transport})"
        );
        assert_eq!(pixels_after, pixels_before);
        assert_eq!(u64_status(&after_hidden, "scene_generation"), gen_before);
        assert_eq!(
            u64_status(&after_hidden, "scene_acked_generation"),
            acked_before
        );
        assert_eq!(u64_status(&after_hidden, "presented_seq"), presented_before);
        assert_eq!(
            u64_status(&after_hidden, "ipc_messages"),
            ipc_before,
            "hidden animation must not wake or message the worker ({transport})"
        );
        assert_eq!(
            u64_status(&after_hidden, "hidden_commits") - hidden_before,
            HIDDEN_FRAMES as u64
        );
        assert_eq!(after_hidden["worker_pid"], worker_pid);
        assert_eq!(after_hidden["in_flight"], "0");
        assert_eq!(after_hidden["pending_callbacks"], "0");
        assert_eq!(after_hidden["rejected_commits"], "0");
        assert_eq!(after_hidden["stale_rejected"], "0");
        assert_eq!(after_hidden["duplicates_ignored"], "0");
        let snapshots_after = u64_status(&after_hidden, "snapshots");
        assert!(
            snapshots_after <= snapshots_before,
            "hidden animation retained extra snapshots ({transport}): before={snapshots_before} after={snapshots_after}"
        );
        assert!(
            u64_status(&after_hidden, "live_snapshot_bytes") <= live_bytes_before,
            "hidden animation grew retained snapshot bytes ({transport})"
        );
        let fd_after = sess.fd_count();
        let rss_after = sess.rss_kib();
        assert!(
            fd_after <= fd_baseline + 4,
            "FD growth during hidden animation ({transport}): baseline={fd_baseline} after={fd_after}"
        );
        assert!(
            rss_after.saturating_sub(rss_baseline) <= 4 * 1024,
            "RSS growth during hidden animation ({transport}): baseline={rss_baseline} after={rss_after}"
        );
        let cpu_delta = cpu_after.saturating_sub(cpu_before);
        eprintln!(
            "hidden_animation transport={transport} frames={HIDDEN_FRAMES} cpu_ticks={cpu_delta} presents=0 ipc_delta=0 fd={fd_baseline}->{fd_after} rss_kib={rss_baseline}->{rss_after}"
        );
        // Bounded authority CPU bookkeeping: generous debug-lab ceiling, not a
        // performance claim (measured debug timing is reported above).
        assert!(
            cpu_delta <= 500,
            "unbounded authority CPU during hidden animation ({transport}): {cpu_delta} ticks"
        );

        // Switching back presents the last retained hidden snapshot, not the
        // overwritten released backing.
        shortcut(&sess, MOD_ALT, KEY_2);
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 2 && l[1].visible && l[1].focused && l[1].tile_w == 320,
            "hidden latest shown on switch",
        );
        assert_eq!(layout[1].tile_w, 320);
        wait_output(
            &sess,
            &solid_full(last_hidden, 160, 120),
            "hidden latest retained snapshot contents",
        );
        let st_show = wait_quiet(&sess, "hidden latest quiet");
        assert_eq!(u64_status(&st_show, "scene_generation"), gen_before + 1);
        assert_eq!(
            u64_status(&st_show, "scene_acked_generation"),
            gen_before + 1
        );

        // Visible animation still presents every frame; interleaved hidden
        // commits neither publish frames nor bump the scene generation.
        shortcut(&sess, MOD_ALT, KEY_1);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l[0].visible && !l[1].visible,
            "a visible for animation",
        );
        wait_output(
            &sess,
            &solid_full(COL_A, 320, 240),
            "a visible before animation",
        );
        let anim_base = wait_quiet(&sess, "visible animation baseline");
        let mut gen = u64_status(&anim_base, "scene_generation");
        let mut last_seq = sess.read_output().expect("anim baseline output").0.seq;
        for j in 0..VISIBLE_FRAMES {
            let v = (j as u8).wrapping_mul(11).wrapping_add(9);
            let a_color = [v, v.wrapping_add(23), v.wrapping_add(77), 0xFF];
            a.commit_solid(a_color, 320, 240, T)
                .expect("visible animation commit presents");
            let expected = solid_full(a_color, 320, 240);
            let (hdr, pixels) = sess.wait_output_raw(1, &expected, T, "visible animation frame");
            assert!(
                hdr.seq > last_seq,
                "visible animation did not publish a new frame"
            );
            assert_eq!(pixels, expected);
            last_seq = hdr.seq;
            gen += 1;
            let st = wait_quiet(&sess, "visible animation quiet");
            assert_eq!(u64_status(&st, "scene_generation"), gen);
            let hidden_color = [v.wrapping_add(5), v.wrapping_add(61), v, 0xFF];
            last_hidden = hidden_color;
            h.commit_solid(hidden_color, 160, 120, T)
                .expect("interleaved hidden commit");
            let st_after = sess.status();
            assert_eq!(u64_status(&st_after, "scene_generation"), gen);
            let (hdr_hidden, pixels_hidden) = sess
                .read_output()
                .expect("output after interleaved hidden commit");
            assert_eq!(hdr_hidden.seq, last_seq);
            assert_eq!(pixels_hidden, expected);
        }
        // Last hidden content is still retained and presented on switch.
        shortcut(&sess, MOD_ALT, KEY_2);
        wait_layout(
            &sess,
            |l| l.len() == 2 && l[1].visible && l[1].tile_w == 320,
            "hidden latest after interleave",
        );
        wait_output(
            &sess,
            &solid_full(last_hidden, 160, 120),
            "hidden latest after interleave shown",
        );
        wait_quiet(&sess, "hidden animation final quiet");
        sess.quit();
    }
}

#[test]
fn wm_pending_transaction_acceptance_preserves_live_consumed_shortcut_releases() {
    const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
    const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];

    let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, "arena");
    sess.wait_epoch_running(1, T);
    let mut a = SolidPipelinedClient::connect(&sess.socket_path, 160, 120, 8).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.submit_solid(COL_A).expect("a initial submit");
    wait_until(
        || {
            let _ = a.pump(Duration::from_millis(2));
            a.processed_callbacks() >= 1
        },
        T,
        "a initial callback",
    )
    .expect("a initial presented");
    wait_layout(&sess, |l| l.len() == 1 && l[0].visible, "a mapped");
    b.commit_solid(COL_B, 160, 120, T).expect("b initial");
    wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160) && l[1].focused,
        "ws1 two columns",
    );
    wait_quiet(&sess, "pre saturation quiet");

    // Replace the idle worker with one paused on its first received scene.
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    let restored = wait_quiet(&sess, "restored before saturation");
    assert_eq!(restored["epoch"], "2");

    let attempts = 66usize;
    let submitted_before = a.submitted_frames();
    let released_before = a.release_total();
    let mut submitted = 0usize;
    let deadline = std::time::Instant::now() + T;
    let mut marker_seen = false;
    while submitted < attempts {
        a.dispatch_pending_and_absorb().expect("saturation absorb");
        while a.has_free_buffer() && submitted < attempts {
            a.submit_solid(COL_A).expect("saturation submit");
            submitted += 1;
            if !marker_seen {
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists(), "recv_pause marker missing");
                marker_seen = true;
            }
        }
        if submitted < attempts {
            assert!(
                std::time::Instant::now() < deadline,
                "timeout submitting saturation frames at {submitted}"
            );
            a.pump(Duration::from_millis(2)).expect("pump saturation");
        }
    }
    let deadline = std::time::Instant::now() + T;
    let saturated = loop {
        a.dispatch_pending_and_absorb()
            .expect("saturation absorb drain");
        let st = sess.status();
        let released = a.release_total().saturating_sub(released_before);
        let rejected = u64_status(&st, "rejected_commits");
        if released == attempts as u64
            && rejected == (attempts - 64) as u64
            && st["in_flight"] == "64"
            && st["pending_callbacks"] == "64"
        {
            break st;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timeout saturation state: st={st:?} released={released}"
        );
        a.pump(Duration::from_millis(2))
            .expect("pump saturation drain");
    };
    assert_eq!(a.submitted_frames() - submitted_before, attempts as u64);
    assert_eq!(saturated["wm_tx_deferred"], "0");
    let gen_before = u64_status(&saturated, "scene_generation");

    // First swap is deferred into one pending candidate that carries the
    // consumed shortcut key from the press.
    synth_modifiers(&sess, MOD_ALT_SHIFT);
    let press_h = ctl_ok(&sess, &format!("synthetic-key {KEY_H} pressed"));
    assert!(press_h.contains("consumed"), "press H: {press_h}");
    let rel_h = ctl_ok(&sess, &format!("synthetic-key {KEY_H} released"));
    assert!(rel_h.contains("consumed"), "release H: {rel_h}");
    synth_modifiers(&sess, 0);
    let st1 = sess.status();
    assert_eq!(st1["wm_tx_pending"], "1");
    assert_eq!(st1["wm_tx_deferred"], "1");
    assert_eq!(st1["wm_tx_coalesced"], "0");

    // The second swap toggles the pending candidate back to the accepted
    // visible order, so it is admitted immediately with no visible change.
    // The newly held key L must still be tracked for its release (a stale
    // pending candidate must not overwrite live consumed-key state).
    synth_modifiers(&sess, MOD_ALT_SHIFT);
    let press_l = ctl_ok(&sess, &format!("synthetic-key {KEY_L} pressed"));
    assert!(press_l.contains("consumed"), "press L: {press_l}");
    let rel_l = ctl_ok(&sess, &format!("synthetic-key {KEY_L} released"));
    assert!(rel_l.contains("consumed"), "release L leaked: {rel_l}");
    synth_modifiers(&sess, 0);
    b.pump(Duration::from_millis(20)).expect("b pump");
    assert!(
        b.key_events().is_empty(),
        "bound shortcut leaked to client: {:?}",
        b.key_events()
    );
    let st2 = sess.status();
    assert_eq!(st2["wm_tx_pending"], "0");
    assert_eq!(u64_status(&st2, "scene_generation"), gen_before);
    assert_eq!(st2["wm_tx_deferred"], "1");
    wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().filter(|e| e.focused).count() == 1 && l[1].focused,
        "layout stable after net no-op pending acceptance",
    );

    // Recover the stalled worker; accepted callbacks/releases complete once.
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(3, T);
    wait_until(
        || {
            let _ = a.pump(Duration::from_millis(2));
            a.processed_callbacks() == a.submitted_frames() as usize
                && a.release_total() == a.submitted_frames()
        },
        T,
        "saturation callbacks and releases after recovery",
    )
    .expect("callbacks/releases complete");
    let quiet = wait_quiet(&sess, "post regression quiet");
    assert_eq!(quiet["stale_rejected"], "0");
    assert_eq!(quiet["duplicates_ignored"], "0");
    // Bound shortcuts still consume press and release after pending acceptance.
    shortcut(&sess, MOD_ALT, KEY_H);
    wait_quiet(&sess, "post regression shortcut quiet");
    sess.quit();
}

#[test]
fn wm_unmap_remap_same_objects_reconfigures_retiles_and_preserves_connection() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    a.commit_solid(COL_A, 320, 240, T).expect("a map");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].configured_w == 320 && l[0].configured_active,
        "a full tile",
    );
    let a_key = layout[0].key();
    let expected_a = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    wait_output(&sess, &expected_a, "a full output");

    b.commit_solid(COL_B, 320, 240, T).expect("b map");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|e| e.visible && e.tile_w == 160)
                && l[1].focused
                && l[1].configured_active
        },
        "two columns",
    );
    let b_key = layout[1].key();
    let b_surface_id = b.surface_id();
    let expected_ab = expected_solid_scene(&[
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
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected_ab, "two-column output");
    let st = sess.status();
    let connection_ids = st["active_connection_ids"].clone();
    assert_eq!(st["accepted_connections"], "2");

    // Unmap focused b: presentation removed, a re-tiles full and receives focus
    // with proper leave/enter and configure events. Protocol identity survives.
    let b_leaves = b.keyboard_leaves().len();
    let a_enters = a.keyboard_enters().len();
    let unmap_seq = b.unmap().expect("b unmap");
    b.wait_callback(unmap_seq, T)
        .expect("unmap callback completes");
    let (st, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].key() == a_key
                && l[0].visible
                && l[0].tile_w == 320
                && l[0].focused
                && l[0].configured_w == 320
                && l[0].configured_h == 240
                && l[0].configured_active
        },
        "unmap b retiles a and falls back focus",
    );
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");
    assert_eq!(st["active_connection_ids"], connection_ids);
    assert_eq!(st["wm_focus"], a_key);
    assert_eq!(st["keyboard_focus"], a_key);
    assert_eq!(st["wm_windows"], "1");
    assert_eq!(st["wm_visible"], "1");
    b.wait_keyboard_leave_count(b_leaves + 1, T)
        .expect("b focus leave on unmap");
    a.wait_keyboard_enter_count(a_enters + 1, T)
        .expect("a focus fallback enter");
    a.wait_toplevel_configure(320, 240, true, T)
        .expect("a full active configure");
    wait_output(&sess, &expected_a, "a full after unmap");
    wait_status_snapshots(&sess, 1);

    // Remap the same xdg objects: the authority requires a fresh bufferless
    // initial commit/configure/ack before attaching a buffer.
    let cfg_before = b.configure_count();
    let tl_before = b.toplevel_configures().len();
    b.remap_initial(T).expect("remap initial configure");
    assert_eq!(b.configure_count(), cfg_before + 1);
    let tl = b.toplevel_configures();
    assert_eq!(tl.len(), tl_before + 1);
    assert_eq!(
        (tl.last().unwrap().width, tl.last().unwrap().height),
        (0, 0)
    );
    assert!(tl.last().unwrap().states.is_empty());
    b.commit_solid(COL_C, 320, 240, T)
        .expect("remap buffer commit");
    let (st, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == a_key
                && l[1].key() == b_key
                && l.iter().all(|e| e.visible && e.tile_w == 160)
                && l[1].focused
                && l[0].configured_w == 160
                && !l[0].configured_active
                && l[1].configured_w == 160
                && l[1].configured_active
        },
        "remap b into two columns",
    );
    assert_eq!(layout[1].key(), b_key);
    assert_eq!(b.surface_id(), b_surface_id);
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");
    assert_eq!(st["active_connection_ids"], connection_ids);
    assert_eq!(st["wm_focus"], b_key);
    assert_eq!(st["keyboard_focus"], b_key);
    assert_eq!(st["wm_windows"], "2");
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("b active tile configure");
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("a inactive tile configure");
    let expected_ac = expected_solid_scene(&[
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
    wait_output(&sess, &expected_ac, "remapped two-column output");

    // Destroy after remap retires the remapped window cleanly.
    b.destroy_surface().expect("destroy remapped b");
    let (st, layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == a_key && l[0].visible && l[0].focused,
        "destroy remapped b retiles a",
    );
    assert_eq!(layout[0].tile_w, 320);
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["rejected_commits"], "0");
    wait_output(&sess, &expected_a, "a full after remap destroy");
    wait_status_snapshots(&sess, 1);
    sess.quit();
}

fn wait_status_snapshots(sess: &SessionProc, expected: u64) {
    let expected = expected.to_string();
    sess.wait_status(
        |s| s["snapshots"] == expected,
        T,
        &format!("snapshots == {expected}"),
    );
}

#[test]
fn wm_unmap_hidden_window_remap_after_switch_and_worker_recovery() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a map");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].configured_w == 320,
        "a on ws1",
    );
    let a_key = layout[0].key();
    let expected_a = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    wait_output(&sess, &expected_a, "a initial");

    shortcut(&sess, MOD_ALT, KEY_2);
    wait_layout(&sess, |l| l.len() == 1 && !l[0].visible, "ws2 empty");
    wait_output(&sess, &expected_empty_output(), "ws2 empty output");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b map on ws2");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && !l[0].visible
                && l[1].visible
                && l[1].workspace == 2
                && l[1].tile_w == 320
                && l[1].focused
        },
        "b on ws2",
    );
    let b_key = layout[1].key();
    let b_surface_id = b.surface_id();
    let expected_b = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    wait_output(&sess, &expected_b, "b initial");

    shortcut(&sess, MOD_ALT, KEY_1);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].visible && !l[1].visible,
        "back to ws1",
    );
    wait_output(&sess, &expected_a, "a ws1 before hidden unmap");
    let st = wait_quiet(&sess, "pre hidden unmap quiet");
    let gen_before = u64_status(&st, "scene_generation");
    assert_eq!(st["snapshots"], "2");

    // Unmap the hidden workspace-2 window: no scene generation, IPC, output or
    // visible-layout change; its retained snapshot is released and identity kept.
    let unmap_seq = b.unmap().expect("hidden b unmap");
    b.wait_callback(unmap_seq, T)
        .expect("hidden unmap callback immediate");
    let (st, _layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == a_key && l[0].visible && l[0].focused,
        "hidden b removed from workspace tracking",
    );
    assert_eq!(u64_status(&st, "scene_generation"), gen_before);
    assert_eq!(st["wm_windows"], "1");
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");
    wait_status_snapshots(&sess, 1);
    wait_output(&sess, &expected_a, "a output unchanged by hidden unmap");

    // Switch to empty ws2 and replace the worker while b is unmapped.
    shortcut(&sess, MOD_ALT, KEY_2);
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == a_key && !l[0].visible,
        "ws2 empty after hidden unmap",
    );
    wait_output(&sess, &expected_empty_output(), "ws2 empty");
    let epoch0 = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(
        epoch0 + 1,
        &expected_empty_output(),
        T,
        "empty scene restored while b unmapped",
    );
    shortcut(&sess, MOD_ALT, KEY_1);
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == a_key && l[0].visible,
        "ws1 restored after worker replacement",
    );
    wait_output(&sess, &expected_a, "a restored after worker replacement");

    // Remap the same xdg objects over the same connection after recovery.
    b.remap_initial(T)
        .expect("remap initial configure after recovery");
    b.commit_solid(COL_C, 320, 240, T)
        .expect("remap b over same connection");
    let (st, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == a_key
                && l[1].key() == b_key
                && l.iter()
                    .all(|e| e.visible && e.workspace == 1 && e.tile_w == 160)
                && l[1].focused
        },
        "remapped b on ws1 after recovery",
    );
    assert_eq!(layout[1].key(), b_key);
    assert_eq!(b.surface_id(), b_surface_id);
    assert_eq!(st["accepted_connections"], "2");
    assert_eq!(st["active_connections"], "2");
    assert_eq!(st["wm_focus"], b_key);
    assert_eq!(st["keyboard_focus"], b_key);
    assert_eq!(st["stale_rejected"], "0");
    assert_eq!(st["duplicates_ignored"], "0");
    assert_eq!(st["rejected_commits"], "0");
    let expected_ac = expected_solid_scene(&[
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
    wait_output(&sess, &expected_ac, "remapped two-column after recovery");
    sess.quit();
}

#[test]
fn wm_unmap_remap_under_transaction_saturation_converges() {
    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
        a.commit_solid(COL_A, 320, 240, T).expect("a map");
        b.commit_solid(COL_B, 320, 240, T).expect("b map");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160) && l[1].focused,
            "two columns initial",
        );
        let a_key = layout[0].key();
        let b_key = layout[1].key();
        let connection_ids = sess.status()["active_connection_ids"].clone();
        let expected_ab = expected_solid_scene(&[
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
                color: COL_B,
            },
        ]);
        wait_output(&sess, &expected_ab, "initial two columns");

        // Replace the worker with one paused on the first received scene.
        sess.arm_fault("recv_pause");
        sess.kill_worker(Signal::KILL);
        sess.wait_epoch_running(2, T);
        let restored = wait_quiet(&sess, "restored for saturation");
        assert_eq!(restored["epoch"], "2");

        let accepted_before = u64_status(&sess.status(), "wm_tx_accepted");
        let rejected_before = u64_status(&sess.status(), "rejected_commits");
        let deferred_before = u64_status(&sess.status(), "wm_tx_deferred");
        let gen_before = u64_status(&sess.status(), "scene_generation");
        let (hdr_before, _) = sess.read_output().expect("pre-saturation output");
        let mut a_seqs = Vec::new();
        for index in 0..66u64 {
            let (seq, _) = a.begin_solid(COL_A, 320, 240).expect("saturation begin");
            a_seqs.push(seq);
            if index == 0 {
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists(), "recv_pause marker missing");
            }
        }
        let saturated = sess.wait_status(
            |s| {
                s["in_flight"] == "64"
                    && s["pending_callbacks"] == "64"
                    && s["wm_tx_pending"] == "0"
                    && u64_status(s, "rejected_commits") == rejected_before + 2
            },
            T,
            "saturated in-flight budget",
        );
        assert_eq!(
            u64_status(&saturated, "wm_tx_accepted"),
            accepted_before + 64
        );
        assert_eq!(saturated["wm_focus"], b_key);
        assert_eq!(saturated["keyboard_focus"], b_key);

        // Unmap focused b while the in-flight budget is saturated: the whole
        // transaction defers as one bounded pending target; accepted state,
        // generation, focus and output stay untouched and identity survives.
        let b_leaves = b.keyboard_leaves().len();
        let a_enters = a.keyboard_enters().len();
        let unmap_seq = b.unmap().expect("saturated unmap b");
        b.wait_callback(unmap_seq, T)
            .expect("saturated unmap callback immediate");
        let st = sess.status();
        assert_eq!(st["wm_tx_pending"], "1");
        assert_eq!(u64_status(&st, "wm_tx_deferred"), deferred_before + 1);
        assert_eq!(u64_status(&st, "wm_tx_accepted"), accepted_before + 64);
        assert_eq!(u64_status(&st, "scene_generation"), gen_before + 64);
        assert_eq!(st["workspace"], "1");
        assert_eq!(st["wm_windows"], "2");
        assert_eq!(st["wm_focus"], b_key);
        assert_eq!(st["keyboard_focus"], b_key);
        let (hdr_pending, _) = sess.read_output().expect("pending output");
        assert_eq!(hdr_pending.seq, hdr_before.seq);

        // The client can perform the bufferless remap initial-commit/configure
        // handshake while the unmap transaction is still deferred; the
        // subsequent buffer commit is rejected atomically under saturation
        // without losing identity or the pending target.
        let cfg_before = b.configure_count();
        b.remap_initial(T)
            .expect("remap initial configure under saturation");
        assert!(b.configure_count() > cfg_before);
        let (remap_seq, released_before) = b
            .begin_solid(COL_C, 320, 240)
            .expect("rejected remap commit");
        b.wait_callback(remap_seq, T)
            .expect("rejected remap callback completes");
        b.wait_released(released_before + 1, T)
            .expect("rejected remap buffer released");
        let st = sess.status();
        assert_eq!(st["wm_tx_pending"], "1");
        assert_eq!(u64_status(&st, "rejected_commits"), rejected_before + 3);
        assert_eq!(st["wm_windows"], "2");
        assert_eq!(st["wm_focus"], b_key);
        assert_eq!(st["keyboard_focus"], b_key);
        let (hdr_still, _) = sess.read_output().expect("still pending output");
        assert_eq!(hdr_still.seq, hdr_before.seq);

        // Release the worker: queued scenes drain, the deferred unmap applies,
        // focus falls back to a with leave/enter, and the scene converges.
        sess.release_fault();
        let expected_a = expected_solid_scene(&[SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        }]);
        let converged = sess.wait_status(
            |s| {
                s["phase"] == "running"
                    && s["restoring"] == "0"
                    && s["in_flight"] == "0"
                    && s["pending_callbacks"] == "0"
                    && s["wm_tx_pending"] == "0"
                    && s["scene_pending"] == "0"
                    && s["scene_generation"] == s["scene_acked_generation"]
                    && s["wm_windows"] == "1"
                    && s["wm_focus"] == a_key
                    && s["keyboard_focus"] == a_key
            },
            T,
            "convergence after deferred unmap",
        );
        assert_eq!(converged["workspace"], "1");
        assert_eq!(converged["wm_visible"], "1");
        assert_eq!(converged["stale_rejected"], "0");
        assert_eq!(converged["duplicates_ignored"], "0");
        let (_, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 1
                    && l[0].key() == a_key
                    && l[0].visible
                    && l[0].tile_w == 320
                    && l[0].focused
                    && l[0].configured_active
            },
            "converged layout a only",
        );
        assert_eq!(layout[0].configured_w, 320);
        wait_output(&sess, &expected_a, "converged full a output");
        b.wait_keyboard_leave_count(b_leaves + 1, T)
            .expect("b leave on converged unmap");
        a.wait_keyboard_enter_count(a_enters + 1, T)
            .expect("a enter on converged unmap");
        a.wait_toplevel_configure(320, 240, true, T)
            .expect("a full configure after convergence");
        wait_status_snapshots(&sess, 1);
        assert_eq!(converged["accepted_connections"], "2");
        assert_eq!(converged["active_connections"], "2");
        assert_eq!(converged["active_connection_ids"], connection_ids);

        // All saturation commits completed callbacks/releases exactly once.
        a.pump(Duration::from_millis(30)).expect("a pump");
        for seq in &a_seqs {
            assert_eq!(a.callback_count(*seq), 1, "callback {seq} once");
        }

        // The client already performed the remap initial handshake; its buffer
        // commit now maps on the same connection/objects and converges.
        b.commit_solid(COL_C, 320, 240, T)
            .expect("remapped buffer after convergence");
        let (st, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 2
                    && l[0].key() == a_key
                    && l[1].key() == b_key
                    && l.iter().all(|e| e.visible && e.tile_w == 160)
                    && l[1].focused
                    && l[1].configured_active
                    && !l[0].configured_active
            },
            "remapped b after convergence",
        );
        assert_eq!(layout[1].key(), b_key);
        assert_eq!(st["accepted_connections"], "2");
        assert_eq!(st["active_connections"], "2");
        assert_eq!(st["active_connection_ids"], connection_ids);
        assert_eq!(st["wm_focus"], b_key);
        assert_eq!(st["keyboard_focus"], b_key);
        assert_eq!(st["stale_rejected"], "0");
        assert_eq!(st["duplicates_ignored"], "0");
        let expected_ac = expected_solid_scene(&[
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
        wait_output(&sess, &expected_ac, "final remapped two-column output");
        wait_status_snapshots(&sess, 2);
        if transport == "arena" {
            let st = wait_quiet(&sess, "arena quiet after convergence");
            assert_eq!(st["arena_retiring_slots"], "0");
        }
        sess.quit();
    }
}

#[test]
fn wm_single_window_update_reuses_layers_and_limits_damage_recomposition() {
    for transport in ["copy", "arena"] {
        let mut sess = SessionProc::launch_wm_with_transport(transport);
        sess.wait_epoch_running(1, T);
        let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
        let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
        a.commit_solid(COL_A, 320, 240, T).expect("a map");
        b.commit_solid(COL_B, 320, 240, T).expect("b map");
        let (_, layout) = wait_layout(
            &sess,
            |l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160) && l[1].focused,
            "two columns initial",
        );
        let a_key = layout[0].key();
        let b_key = layout[1].key();
        let expected_ab = expected_solid_scene(&[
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
                color: COL_B,
            },
        ]);
        wait_output(&sess, &expected_ab, "initial two columns");
        let base = wait_quiet(&sess, "baseline quiet");
        let full_before = u64_status(&base, "worker_full_recomposes");
        let damage_before = u64_status(&base, "worker_damage_recomposes");
        let reused_before = u64_status(&base, "worker_reused_layers");
        let composed_before = u64_status(&base, "worker_composed_pixels");

        // One window changes content: only a is sent to the worker, b is
        // untouched and not re-imported, and only a's 160x240 tile is recomposed.
        a.commit_solid(COL_C, 320, 240, T)
            .expect("a content update");
        let expected_ac = expected_solid_scene(&[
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
        wait_output(&sess, &expected_ac, "single-window update output");
        let st = wait_quiet(&sess, "single-window update quiet");
        assert_eq!(
            u64_status(&st, "worker_full_recomposes"),
            full_before,
            "single-window update must not full recompose ({transport})"
        );
        assert_eq!(
            u64_status(&st, "worker_damage_recomposes"),
            damage_before + 1
        );
        assert_eq!(
            u64_status(&st, "worker_reused_layers"),
            reused_before + 1,
            "single-layer Present retains the unchanged layer without re-sending it ({transport})"
        );
        assert_eq!(st["worker_last_reused_layers"], "1");
        assert_eq!(st["worker_last_composed_pixels"], "38400");
        assert_eq!(
            u64_status(&st, "worker_composed_pixels"),
            composed_before + 38400
        );
        assert_eq!(st["snapshots"], "2");
        if transport == "arena" {
            assert_eq!(st["arena_retiring_slots"], "0");
        }

        // Negative case: a reorder/move swap must take the full-recompose path.
        let damage_before_swap = u64_status(&st, "worker_damage_recomposes");
        let full_before_swap = u64_status(&st, "worker_full_recomposes");
        shortcut(&sess, MOD_ALT_SHIFT, KEY_H);
        let (_, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 2
                    && l[0].key() == b_key
                    && l[1].key() == a_key
                    && l[0].focused
                    && l[0].tile_w == 160
            },
            "swapped order",
        );
        assert_eq!(layout[1].key(), a_key);
        let expected_ba = expected_solid_scene(&[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 160,
                tile_h: 240,
                src_w: 320,
                src_h: 240,
                color: COL_B,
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
        wait_output(&sess, &expected_ba, "swapped output");
        let st = wait_quiet(&sess, "swap quiet");
        assert_eq!(
            u64_status(&st, "worker_full_recomposes"),
            full_before_swap + 1,
            "reorder must full recompose ({transport})"
        );
        assert_eq!(
            u64_status(&st, "worker_damage_recomposes"),
            damage_before_swap
        );
        assert_eq!(st["worker_last_composed_pixels"], "76800");
        assert_eq!(st["stale_rejected"], "0");
        assert_eq!(st["duplicates_ignored"], "0");
        assert_eq!(st["rejected_commits"], "0");
        assert_eq!(st["snapshots"], "2");
        sess.quit();
    }
}

#[test]
fn wm_scene_placement_change_reuses_layer_pixels_without_full_read() {
    let two_column = expected_solid_scene(&[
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
            color: COL_B,
        },
    ]);

    // Phase 1: swapping two windows changes order and placement but not any
    // snapshot's bytes. The worker must reuse both imported layers and read no
    // snapshot file (a full read would transfer 2 * 307,200 B).
    let mut sess = SessionProc::launch_wm_with_transport("copy");
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.commit_solid(COL_A, 320, 240, T).expect("a map");
    b.commit_solid(COL_B, 320, 240, T).expect("b map");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160) && l[1].focused,
        "two columns initial",
    );
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    wait_output(&sess, &two_column, "initial two columns");
    let base = wait_quiet(&sess, "swap baseline quiet");
    let worker_pid = u64_status(&base, "worker_pid") as u32;
    assert!(worker_pid > 0, "worker pid");
    let rchar_before = proc_io_bytes(worker_pid, "rchar");
    let full_before = u64_status(&base, "worker_full_recomposes");

    shortcut(&sess, MOD_ALT_SHIFT, KEY_H);
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == b_key
                && l[1].key() == a_key
                && l[0].focused
                && l[0].tile_w == 160
        },
        "swapped order",
    );
    assert_eq!(layout[1].key(), a_key);
    let expected_ba = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
    ]);
    wait_output(&sess, &expected_ba, "swapped output");
    let st = wait_quiet(&sess, "swap quiet");
    let rchar_delta = proc_io_bytes(worker_pid, "rchar") - rchar_before;
    let full_snapshots_bytes = 2 * 320 * 240 * 4;
    assert_eq!(st["worker_last_reused_layers"], "2");
    assert_eq!(
        u64_status(&st, "worker_full_recomposes"),
        full_before + 1,
        "order change still full-recomposes output"
    );
    assert!(
        rchar_delta < 64 * 1024,
        "placement-only scene read {rchar_delta} B, both full snapshots are {full_snapshots_bytes} B"
    );
    assert_eq!(st["snapshots"], "2");
    println!(
        "wm-placement-reuse transport=copy worker_rchar_delta={rchar_delta} reused_layers={} full_snapshots_bytes={full_snapshots_bytes}",
        st["worker_last_reused_layers"]
    );
    sess.quit();

    // Phase 2: adding a third window retiles the existing two while their
    // snapshot bytes stay unchanged; only the new window's snapshot is read.
    let mut sess = SessionProc::launch_wm_with_transport("copy");
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    a.commit_solid(COL_A, 320, 240, T).expect("a map");
    b.commit_solid(COL_B, 320, 240, T).expect("b map");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|e| e.visible && e.tile_w == 160) && l[1].focused,
        "two columns before retile",
    );
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    wait_output(&sess, &two_column, "retile baseline output");
    let base = wait_quiet(&sess, "retile baseline quiet");
    let worker_pid = u64_status(&base, "worker_pid") as u32;
    assert!(worker_pid > 0, "worker pid");
    let rchar_before = proc_io_bytes(worker_pid, "rchar");

    let mut c = WmFixtureClient::connect(&sess.socket_path, false).expect("connect c");
    c.commit_solid(COL_C, 320, 240, T).expect("c map");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l[0].key() == a_key
                && l[0].tile_w == 160
                && l[0].tile_h == 240
                && l[1].key() == b_key
                && l[1].tile_w == 160
                && l[1].tile_h == 120
                && l[2].tile_w == 160
                && l[2].tile_h == 120
                && l[2].focused
        },
        "retiled three windows",
    );
    let c_key = layout[2].key();
    let expected_abc = expected_solid_scene(&[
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
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 160,
            y: 120,
            tile_w: 160,
            tile_h: 120,
            src_w: 320,
            src_h: 240,
            color: COL_C,
        },
    ]);
    wait_output(&sess, &expected_abc, "retiled three-window output");
    let st = wait_quiet(&sess, "retile quiet");
    let rchar_delta = proc_io_bytes(worker_pid, "rchar") - rchar_before;
    let snapshot_bytes = 320u64 * 240 * 4;
    assert_eq!(
        st["worker_last_reused_layers"], "2",
        "both unchanged layers are reused while the new window is imported"
    );
    assert!(
        rchar_delta < 2 * snapshot_bytes,
        "retile read {rchar_delta} B, one new snapshot is {snapshot_bytes} B and all three are {} B",
        3 * snapshot_bytes
    );
    assert_eq!(st["snapshots"], "3");
    println!(
        "wm-retile-reuse transport=copy worker_rchar_delta={rchar_delta} reused_layers={} new_snapshot_bytes={snapshot_bytes} full_snapshots_bytes={}",
        st["worker_last_reused_layers"],
        3 * snapshot_bytes
    );
    let _ = (b_key, c_key);
    sess.quit();
}

#[test]
fn wm_physical_commands_float_fullscreen_direction_close_and_recovery() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let key_left: u32 = 105;
    let key_right: u32 = 106;
    let key_return: u32 = 28;
    let key_f: u32 = 33;
    let key_q: u32 = 16;
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let expected_ab = expected_solid_scene(&[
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
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected_ab, "A+B tiled");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[0].visible && l[1].visible && l[1].focused,
        "initial tiled layout",
    );
    let a_key = layout[0].key();
    let b_key = layout[1].key();
    assert_eq!(sess.status()["wm_focus"], b_key);

    // Directional focus shortcuts: Left focuses A, Right focuses B.
    shortcut(&sess, MOD_ALT, key_left);
    wait_layout(
        &sess,
        |l| l.iter().any(|e| e.key() == a_key && e.focused),
        "focus left A",
    );
    shortcut(&sess, MOD_ALT, key_right);
    wait_layout(
        &sess,
        |l| l.iter().any(|e| e.key() == b_key && e.focused),
        "focus right B",
    );

    // Alt+F toggles floating on focused B: B is 2/3 rect above tiled A.
    shortcut(&sess, MOD_ALT, key_f);
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().any(|e| {
                    e.key() == a_key
                        && e.x == 0
                        && e.y == 0
                        && e.tile_w == 320
                        && e.tile_h == 240
                        && !e.focused
                })
                && l.iter().any(|e| {
                    e.key() == b_key
                        && e.x == 53
                        && e.y == 40
                        && e.tile_w == 213
                        && e.tile_h == 160
                        && e.focused
                })
        },
        "B floating over full tiled A",
    );
    let expected_float_b = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 53,
            y: 40,
            tile_w: 213,
            tile_h: 160,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
    ]);
    a.wait_toplevel_configure(320, 240, false, T)
        .expect("A full inactive configure");
    a.wait_toplevel_configure_states(320, 240, &[5, 6, 7, 8], T)
        .expect("A inactive tiled keeps edge states");
    b.wait_toplevel_configure(213, 160, true, T)
        .expect("B floating active configure");
    b.wait_toplevel_configure_states(213, 160, &[4], T)
        .expect("B floating configure clears tiled states");
    wait_output(&sess, &expected_float_b, "floating B over A");
    assert_eq!(layout.len(), 2);

    // Pointer hit-testing follows visible stacking: floating B above tiled A.
    ctl_ok(&sess, "synthetic-pointer-move 100 100");
    wait_quiet(&sess, "pointer inside floating B");
    assert_eq!(sess.status()["pointer_focus"], b_key);
    b.wait_pointer_enter_count(1, T)
        .expect("B pointer enter inside floating rect");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let hover_a = sess.wait_status(
        |s| {
            s.get("pointer_focus") == Some(&a_key)
                && s.get("wm_focus") == Some(&a_key)
                && s.get("keyboard_focus") == Some(&a_key)
        },
        T,
        "hover focuses tiled A beside floating B",
    );
    assert_eq!(hover_a["pointer_focus"], a_key);
    a.wait_pointer_enter_count(1, T)
        .expect("A pointer enter outside floating rect");
    // Follow-mouse hover back onto floating B restores its authoritative focus
    // before the fullscreen shortcut below.
    ctl_ok(&sess, "synthetic-pointer-move 100 100");
    sess.wait_status(
        |s| {
            s.get("pointer_focus") == Some(&b_key)
                && s.get("wm_focus") == Some(&b_key)
                && s.get("keyboard_focus") == Some(&b_key)
        },
        T,
        "hover refocuses floating B",
    );

    // Worker kill/recovery preserves floating geometry, stacking and focus.
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "recovery while floating",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(recovered_epoch, &expected_float_b, T, "floating restored");
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == b_key && e.x == 53 && e.y == 40 && e.tile_w == 213)
                && l.iter().any(|e| e.key() == a_key && e.tile_w == 320)
        },
        "floating layout after recovery",
    );

    // Alt+Return toggles fullscreen on B: full output, above regular layer.
    shortcut(&sess, MOD_ALT, key_return);
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().any(|e| {
                    e.key() == b_key && e.x == 0 && e.y == 0 && e.tile_w == 320 && e.tile_h == 240
                })
                && l.iter()
                    .any(|e| e.key() == a_key && e.tile_w == 320 && !e.focused)
        },
        "B fullscreen",
    );
    a.wait_toplevel_configure(320, 240, false, T)
        .expect("A inactive configure under fullscreen");
    b.wait_toplevel_configure(320, 240, true, T)
        .expect("B fullscreen active configure");
    b.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("B fullscreen configure clears tiled states");
    let expected_b_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    wait_output(&sess, &expected_b_full, "fullscreen B covers output");
    // Fullscreen B covers the pointer too, stacking above regular windows.
    assert_eq!(sess.status()["pointer_focus"], b_key);

    // Leaving fullscreen restores the remembered floating state, then tiled.
    shortcut(&sess, MOD_ALT, key_return);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == b_key && e.x == 53 && e.tile_w == 213)
                && l.iter().any(|e| e.key() == a_key && e.tile_w == 320)
        },
        "B returns to floating",
    );
    wait_output(&sess, &expected_float_b, "floating B restored");
    shortcut(&sess, MOD_ALT, key_f);
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .any(|e| e.key() == a_key && e.tile_w == 160 && !e.focused)
                && l.iter()
                    .any(|e| e.key() == b_key && e.tile_w == 160 && e.focused)
        },
        "B tiled again",
    );
    b.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("B tiled active restores edge states");
    wait_output(&sess, &expected_ab, "A+B tiled again");

    // Alt+Q sends xdg_toplevel.close without mutating state while B ignores it.
    shortcut(&sess, MOD_ALT, key_q);
    b.wait_close(T).expect("B receives close request");
    assert_eq!(b.close_count(), 1);
    let status = wait_quiet(&sess, "quiet after ignored close");
    assert_eq!(status["wm_windows"], "2");
    wait_output(&sess, &expected_ab, "ignored close keeps scene");

    // Close A; A honors the request by destroying its toplevel.
    shortcut(&sess, MOD_ALT, key_left);
    wait_layout(
        &sess,
        |l| l.iter().any(|e| e.key() == a_key && e.focused),
        "focus A for close",
    );
    shortcut(&sess, MOD_ALT, key_q);
    a.wait_close(T).expect("A receives close request");
    assert_eq!(a.close_count(), 1);
    a.destroy_surface().expect("destroy A toplevel");
    let expected_b_full_tiled = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == b_key && l[0].tile_w == 320 && l[0].focused,
        "B fills output after A close/destroy",
    );
    wait_output(&sess, &expected_b_full_tiled, "B full after A destroy");
    sess.quit();
}

#[test]
fn wm_fullscreen_focus_takeover_transfers_fullscreen_and_survives_recovery() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let key_return = 28u32;
    let key_right = 106u32;
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a frame");
    let (_, layout) = wait_layout(&sess, |l| l.len() == 1, "a alone");
    let a_key = layout[0].key();
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b frame");
    let (_, layout) = wait_layout(&sess, |l| l.len() == 2 && l[1].focused, "b focused");
    let b_key = layout[1].key();
    let expected_a_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    shortcut(&sess, MOD_ALT, KEY_H);
    wait_layout(&sess, |l| l[0].key() == a_key && l[0].focused, "focus a");
    shortcut(&sess, MOD_ALT, key_return);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == a_key && e.tile_w == 320 && e.focused)
                && l.iter().any(|e| e.key() == b_key && !e.focused)
        },
        "A fullscreen focused with B obscured",
    );
    wait_output(&sess, &expected_a_full, "A fullscreen covers B");
    let a_keys = a.key_events().len();
    let b_keys = b.key_events().len();
    type_key(&sess, KEY_X);
    a.wait_key_count(a_keys + 2, T)
        .expect("typed key reaches visible fullscreen A");
    b.pump(Duration::from_millis(20)).expect("b pump obscured");
    assert_eq!(b.key_events().len(), b_keys, "obscured B got input");

    // Workspace switch preserves the fullscreen state and focus.
    shortcut(&sess, MOD_ALT, KEY_2);
    wait_layout(&sess, |l| l.iter().all(|e| !e.visible), "empty ws2");
    shortcut(&sess, MOD_ALT, KEY_1);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .find(|e| e.focused)
                .is_some_and(|e| e.key() == a_key && e.tile_w == 320)
        },
        "workspace return restores fullscreen focus",
    );
    wait_output(
        &sess,
        &expected_a_full,
        "fullscreen A after workspace return",
    );

    // Mapping a new regular window while fullscreen A covers the workspace
    // matches pinned Omarchy option-1 takeover: C becomes fullscreen and
    // focused atomically and A returns to tiled geometry.
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("connect c");
    c.commit_solid(COL_C, 320, 240, T).expect("c frame");
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l.iter().filter(|e| e.focused).count() == 1
                && l.iter().find(|e| e.focused).is_some_and(|e| {
                    e.key() != a_key && e.key() != b_key && e.tile_w == 320 && e.tile_h == 240
                })
                && l.iter()
                    .any(|e| e.key() == a_key && e.tile_w < 320 && e.visible)
        },
        "mapped C takes over fullscreen focus",
    );
    let c_key = layout
        .iter()
        .find(|e| e.key() != a_key && e.key() != b_key)
        .expect("C key")
        .key();
    assert_eq!(status["wm_focus"], c_key);
    let expected_c_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_C,
    }]);
    wait_output(&sess, &expected_c_full, "C fullscreen after map takeover");
    let a_before_map_key = a.key_events().len();
    let b_before_map_key = b.key_events().len();
    let c_keys = c.key_events().len();
    type_key(&sess, KEY_X);
    c.wait_key_count(c_keys + 2, T)
        .expect("mapped fullscreen C receives input");
    a.pump(Duration::from_millis(20))
        .expect("a pump map takeover");
    b.pump(Duration::from_millis(20))
        .expect("b pump map takeover");
    assert_eq!(a.key_events().len(), a_before_map_key);
    assert_eq!(b.key_events().len(), b_before_map_key);

    // Focus-cycle takeover from fullscreen C wraps to A: A takes over
    // fullscreen atomically while B/C become tiled and input follows A.
    let a_keys = a.key_events().len();
    let b_keys = b.key_events().len();
    let c_keys = c.key_events().len();
    shortcut(&sess, MOD_ALT, KEY_L);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l.iter()
                    .any(|e| e.key() == a_key && e.tile_w == 320 && e.tile_h == 240 && e.focused)
                && l.iter()
                    .filter(|e| e.key() != a_key)
                    .all(|e| e.visible && e.tile_w < 320)
        },
        "focus cycle takeover transfers fullscreen to A",
    );
    assert_eq!(status["wm_focus"], a_key);
    assert_eq!(layout.iter().filter(|e| e.focused).count(), 1);
    let expected_a_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    wait_output(&sess, &expected_a_full, "A fullscreen after cycle takeover");
    type_key(&sess, KEY_X);
    a.wait_key_count(a_keys + 2, T)
        .expect("takeover focus receives typed key");
    b.pump(Duration::from_millis(20)).expect("b pump takeover");
    c.pump(Duration::from_millis(20)).expect("c pump takeover");
    assert_eq!(b.key_events().len(), b_keys);
    assert_eq!(c.key_events().len(), c_keys);

    // Directional focus takeover: fullscreen A + focus right selects B, which
    // takes over fullscreen while A and C tile behind it.
    shortcut(&sess, MOD_ALT, key_right);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l.iter()
                    .any(|e| e.key() == b_key && e.tile_w == 320 && e.tile_h == 240 && e.focused)
                && l.iter()
                    .filter(|e| e.key() != b_key)
                    .all(|e| e.visible && e.tile_w < 320)
        },
        "directional takeover transfers fullscreen to B",
    );
    assert_eq!(status["wm_focus"], b_key);
    assert_eq!(layout.iter().filter(|e| e.focused).count(), 1);
    let expected_b_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    wait_output(
        &sess,
        &expected_b_full,
        "B fullscreen after directional takeover",
    );

    // Swap keeps focus on the focusable fullscreen window and its pixels.
    shortcut(&sess, MOD_ALT_SHIFT, KEY_H);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .find(|e| e.focused)
                .is_some_and(|e| e.key() == b_key && e.tile_w == 320)
        },
        "swap keeps focus on fullscreen B",
    );
    wait_output(&sess, &expected_b_full, "fullscreen B after swap");

    // Kill/restore the worker while fullscreen B remains focused: fullscreen
    // state, focus, pixels and connections survive; takeover still works.
    let pre = wait_quiet(&sess, "pre-kill quiet");
    let epoch: u64 = pre["epoch"].parse().expect("epoch");
    let connections = pre["active_connection_ids"].clone();
    assert_eq!(pre["wm_focus"], b_key);
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "worker replacement running",
    );
    assert_eq!(recovered["active_connection_ids"], connections);
    assert_eq!(recovered["wm_focus"], b_key);
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l.iter()
                    .find(|e| e.focused)
                    .is_some_and(|e| e.key() == b_key && e.tile_w == 320)
        },
        "fullscreen focus invariant preserved across recovery",
    );
    assert_eq!(layout.iter().filter(|e| e.focused).count(), 1);
    wait_output(&sess, &expected_b_full, "fullscreen B restored");
    // Swap reordered [A,B,C] to [B,A,C]; focus next from B selects A and
    // transfers fullscreen to A after recovery.
    shortcut(&sess, MOD_ALT, KEY_L);
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l.iter()
                    .any(|e| e.key() == a_key && e.tile_w == 320 && e.tile_h == 240 && e.focused)
                && l.iter()
                    .filter(|e| e.key() != a_key)
                    .all(|e| e.visible && e.tile_w < 320)
        },
        "takeover after recovery transfers fullscreen to A",
    );
    assert_eq!(status["wm_focus"], a_key);
    assert_eq!(layout.iter().filter(|e| e.focused).count(), 1);
    wait_output(
        &sess,
        &expected_a_full,
        "A fullscreen after post-recovery takeover",
    );
    let a_keys = a.key_events().len();
    type_key(&sess, KEY_X);
    a.wait_key_count(a_keys + 2, T)
        .expect("post-recovery takeover target receives input");
    // Toggling fullscreen off restores tiled geometry; toggling on restores
    // fullscreen pixels and focus.
    shortcut(&sess, MOD_ALT, key_return);
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 3
                && l.iter().all(|e| e.visible && e.tile_w < 320)
                && l.iter()
                    .find(|e| e.focused)
                    .is_some_and(|e| e.key() == a_key)
        },
        "toggle fullscreen off restores tiled geometry",
    );
    let colors = [(&a_key, COL_A), (&b_key, COL_B), (&c_key, COL_C)];
    let expected_tiled = expected_solid_scene(
        &layout
            .iter()
            .filter(|e| e.visible)
            .map(|e| SolidLayer {
                x: e.x,
                y: e.y,
                tile_w: e.tile_w,
                tile_h: e.tile_h,
                src_w: e.src_w,
                src_h: e.src_h,
                color: colors
                    .iter()
                    .find(|(key, _)| *key == &e.key())
                    .map(|(_, color)| *color)
                    .expect("color for key"),
            })
            .collect::<Vec<_>>(),
    );
    wait_output(&sess, &expected_tiled, "tiled scene after toggle off");
    shortcut(&sess, MOD_ALT, key_return);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == a_key && e.tile_w == 320 && e.tile_h == 240 && e.focused)
        },
        "toggle fullscreen on restores fullscreen A",
    );
    wait_output(&sess, &expected_a_full, "fullscreen A restored by toggle");
    sess.quit();
}

#[test]
fn wm_panel_exhausted_usable_area_blocks_map_focus_and_recovers() {
    for (vertical, anchor, panel_w, panel_h, zone) in [
        (true, 1u32 | 4 | 8, 0u32, 24u32, 240i32),
        (false, 4u32 | 1 | 2, 24u32, 0u32, 320i32),
    ] {
        let mut sess = SessionProc::launch_wm(1000, 3000, None);
        sess.wait_epoch_running(1, T);
        let mut panel = LayerFixtureClient::connect(
            &sess.socket_path,
            FixtureLayer::Overlay,
            "pikes-exhaust",
            false,
        )
        .expect("connect panel");
        panel.set_anchor(anchor);
        panel.set_size(panel_w, panel_h);
        panel.set_exclusive_zone(zone);
        panel.set_keyboard_interactivity(0);
        let configure = panel.handshake(T).expect("panel handshake");
        let committed_w = if panel_w == 0 { 320 } else { panel_w };
        let committed_h = if panel_h == 0 { 240 } else { panel_h };
        assert_eq!(
            (configure.width, configure.height),
            (committed_w, committed_h)
        );
        panel
            .commit_solid(COL_C, committed_w, committed_h, T)
            .expect("panel buffer");
        let status = sess.wait_status(
            |s| {
                s.get("usable_area").is_some_and(|v| {
                    v == if vertical {
                        "0,240,320,0"
                    } else {
                        "320,0,0,240"
                    }
                })
            },
            T,
            "panel exhausted usable area",
        );
        assert_eq!(
            status["usable_area"],
            if vertical {
                "0,240,320,0"
            } else {
                "320,0,0,240"
            }
        );
        assert_eq!(
            parse_usable_area(&status).unwrap(),
            if vertical {
                (0, 240, 320, 0)
            } else {
                (320, 0, 0, 240)
            }
        );
        let expected_panel = expected_solid_scene(&[SolidLayer {
            x: 0,
            y: 0,
            tile_w: committed_w,
            tile_h: committed_h,
            src_w: committed_w,
            src_h: committed_h,
            color: COL_C,
        }]);
        wait_output(&sess, &expected_panel, "panel pixels only");

        // New window maps in WM state but has a zero-size tile: hidden, no
        // focus, no configure and no input routing; no panic/underflow.
        let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
        let configures_before = a.toplevel_configures().len();
        a.commit_solid(COL_A, 320, 240, T).expect("a commit");
        let (status, layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 1
                    && l[0].workspace == 1
                    && l[0].tile_w == 0
                    && l[0].tile_h == 0
                    && !l[0].visible
                    && !l[0].focused
            },
            "new window hidden with exhausted usable area",
        );
        let a_key = layout[0].key();
        assert_eq!(status["wm_windows"], "1");
        assert_eq!(status["wm_focus"], "-");
        assert_eq!(a.toplevel_configures().len(), configures_before);
        wait_output(&sess, &expected_panel, "panel only after hidden map");
        let press = sess.ctl(&format!("synthetic-key {KEY_X} pressed"));
        assert!(
            press.contains("no-focus"),
            "zero-area window should have no focus target: {press}"
        );
        let _ = sess.ctl(&format!("synthetic-key {KEY_X} released"));
        a.pump(Duration::from_millis(30)).expect("a pump hidden");
        assert_eq!(a.key_events().len(), 0, "zero-area window got input");

        // Explicit fullscreen still covers the full output (documented) and
        // becomes focusable; unfullscreen returns to zero-area hidden state.
        let ws = sess.control_cmd(&pikes::core::control::ControlCommand::Inspect {
            target: pikes::core::control::InspectTarget::Workspace,
        });
        let session = ws
            .field("authority_session_id")
            .and_then(pikes::core::control::JsonValue::as_str)
            .expect("session")
            .to_string();
        let layout_gen = ws
            .field("layout_generation")
            .and_then(pikes::core::control::JsonValue::as_u64)
            .expect("layout_generation");
        let window_id = ws
            .field("windows")
            .and_then(pikes::core::control::JsonValue::as_array)
            .and_then(|w| w.first())
            .and_then(|w| w.field("window_id"))
            .and_then(pikes::core::control::JsonValue::as_u64)
            .expect("window_id");
        let full = pikes::core::control::ControlAction::ToggleFullscreen { window_id };
        let apply = sess.control_cmd(&pikes::core::control::ControlCommand::Apply {
            action: full,
            expected_layout_generation: layout_gen,
            expected_session_id: session.clone(),
        });
        assert!(
            apply
                .field("ok")
                .and_then(pikes::core::control::JsonValue::as_bool)
                == Some(true),
            "fullscreen apply: {apply:?}"
        );
        let layout_gen = layout_gen + 1;
        let (status, _layout) = wait_layout(
            &sess,
            |l| {
                l.len() == 1
                    && l[0].key() == a_key
                    && l[0].tile_w == 320
                    && l[0].tile_h == 240
                    && l[0].visible
                    && l[0].focused
            },
            "fullscreen window covers output despite zero usable area",
        );
        assert_eq!(status["wm_focus"], a_key);
        let expected_a_full = expected_solid_scene(&[SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        }]);
        let expected_a_full_panel = expected_solid_scene(&[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 320,
                tile_h: 240,
                src_w: 320,
                src_h: 240,
                color: COL_A,
            },
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: committed_w,
                tile_h: committed_h,
                src_w: committed_w,
                src_h: committed_h,
                color: COL_C,
            },
        ]);
        wait_output(
            &sess,
            &expected_a_full_panel,
            "fullscreen over exhausted area below overlay panel",
        );
        let unfull = pikes::core::control::ControlAction::ToggleFullscreen { window_id };
        let apply = sess.control_cmd(&pikes::core::control::ControlCommand::Apply {
            action: unfull,
            expected_layout_generation: layout_gen,
            expected_session_id: session,
        });
        assert!(
            apply
                .field("ok")
                .and_then(pikes::core::control::JsonValue::as_bool)
                == Some(true),
            "unfullscreen apply: {apply:?}"
        );
        wait_layout(
            &sess,
            |l| {
                l.len() == 1
                    && l[0].key() == a_key
                    && l[0].tile_w == 0
                    && l[0].tile_h == 0
                    && !l[0].visible
                    && !l[0].focused
            },
            "unfullscreen returns to zero-area hidden",
        );
        assert_eq!(sess.status()["wm_focus"], "-");
        wait_output(&sess, &expected_panel, "panel only after unfullscreen");

        // Unmapping the panel restores usable area: the window becomes visible,
        // focused, configured for the full output and receives input; worker
        // recovery preserves the state and pixels.
        panel.unmap().expect("unmap panel");
        sess.wait_status(
            |s| s.get("usable_area").is_some_and(|v| v == "0,0,320,240"),
            T,
            "usable area restored",
        );
        let (status, _) = wait_layout(
            &sess,
            |l| {
                l.len() == 1
                    && l[0].key() == a_key
                    && l[0].tile_w == 320
                    && l[0].tile_h == 240
                    && l[0].visible
                    && l[0].focused
            },
            "window visible and focused after panel unmap",
        );
        assert_eq!(status["wm_focus"], a_key);
        a.wait_toplevel_configure(320, 240, true, T)
            .expect("active configure after usable area restored");
        wait_output(&sess, &expected_a_full, "window pixels after restoration");
        let keys = a.key_events().len();
        type_key(&sess, KEY_X);
        a.wait_key_count(keys + 2, T)
            .expect("key reaches window after restoration");
        let pre = wait_quiet(&sess, "pre-kill restored usable area");
        let epoch: u64 = pre["epoch"].parse().expect("epoch");
        let connections = pre["active_connection_ids"].clone();
        sess.kill_worker(Signal::KILL);
        let recovered = sess.wait_status(
            |s| {
                s.get("phase").is_some_and(|v| v == "running")
                    && s.get("epoch")
                        .and_then(|v| v.parse::<u64>().ok())
                        .is_some_and(|v| v > epoch)
                    && s.get("restoring").is_some_and(|v| v == "0")
                    && s.get("in_flight").is_some_and(|v| v == "0")
            },
            T,
            "worker recovery after area restoration",
        );
        assert_eq!(recovered["active_connection_ids"], connections);
        assert_eq!(recovered["wm_focus"], a_key);
        wait_output(&sess, &expected_a_full, "pixels restored after worker kill");
        sess.quit();
    }
}

#[test]
fn wm_content_commits_do_not_recompute_layout_or_sync_configures() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a map");
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].configured_w == 320,
        "a mapped",
    );
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 160, 120, T).expect("b map");
    let (st, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].visible
                && l[1].visible
                && l[0].tile_w == 160
                && l[1].tile_w == 160
                && l[0].configured_w == 160
                && l[1].configured_w == 160
        },
        "two tiled",
    );
    let b_key = layout[1].key();
    let expected_ab = expected_solid_scene(&[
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
    wait_output(&sess, &expected_ab, "initial tiled output");
    a.pump(Duration::from_millis(20)).expect("pump a");
    b.pump(Duration::from_millis(20)).expect("pump b");
    assert_eq!(st["output_size"], "320x240");
    let recomputes = u64_status(&st, "wm_layout_recomputes");
    let reuses = u64_status(&st, "wm_layout_cache_reuses");
    let layout_gen = u64_status(&st, "layout_generation");
    let cfg_a = a.configure_count();
    let cfg_b = b.configure_count();
    let new_color = [0x22, 0x33, 0x44, 0xFF];
    for _ in 0..8 {
        a.commit_solid(new_color, 320, 240, T)
            .expect("visible content update");
    }
    let expected_updated = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: new_color,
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
    wait_output(&sess, &expected_updated, "visible content updated");
    a.pump(Duration::from_millis(20)).expect("pump a after");
    b.pump(Duration::from_millis(20)).expect("pump b after");
    let after_content = sess.status();
    assert_eq!(
        u64_status(&after_content, "wm_layout_recomputes"),
        recomputes,
        "visible content commits recomputed layout"
    );
    assert!(
        u64_status(&after_content, "wm_layout_cache_reuses") > reuses,
        "content path must reuse cached layout"
    );
    assert_eq!(
        u64_status(&after_content, "layout_generation"),
        layout_gen,
        "content commits advanced layout_generation"
    );
    assert_eq!(a.configure_count(), cfg_a, "visible content sent configure");
    assert_eq!(b.configure_count(), cfg_b, "visible content reconfigured B");
    assert_eq!(after_content["wm_focus"], b_key);

    // Hidden-workspace content commits use the same clone-free path, publish no
    // frame and do not invalidate the cached layout.
    shortcut(&sess, MOD_ALT, KEY_2);
    let _ = sess.wait_status(
        |s| {
            s.get("workspace").is_some_and(|v| v == "2")
                && s.get("wm_visible").is_some_and(|v| v == "0")
        },
        T,
        "workspace 2 empty",
    );
    let hidden_empty = expected_empty_output();
    wait_output(&sess, &hidden_empty, "workspace 2 empty output");
    let hidden_st = sess.status();
    let hidden_recomputes = u64_status(&hidden_st, "wm_layout_recomputes");
    let hidden_scene_gen = u64_status(&hidden_st, "scene_generation");
    let (before_hidden_header, _) = sess.read_output().expect("output before hidden");
    let hidden_color = COL_C;
    a.commit_solid(hidden_color, 320, 240, T)
        .expect("hidden content update");
    let hidden_after = wait_quiet(&sess, "hidden content quiescent");
    assert_eq!(
        u64_status(&hidden_after, "wm_layout_recomputes"),
        hidden_recomputes,
        "hidden content commit recomputed layout"
    );
    assert_eq!(
        u64_status(&hidden_after, "scene_generation"),
        hidden_scene_gen,
        "hidden content commit changed scene generation"
    );
    let (after_hidden_header, hidden_pixels) = sess.read_output().expect("output after hidden");
    assert_eq!(after_hidden_header.seq, before_hidden_header.seq);
    assert_eq!(hidden_pixels, hidden_empty);

    // Returning restores the hidden client's retained new contents over the
    // original connection while B keeps its last committed frame.
    shortcut(&sess, MOD_ALT, KEY_1);
    wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().all(|e| e.visible) && l.iter().any(|e| e.focused),
        "workspace 1 restored",
    );
    let expected_restored = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: hidden_color,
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
    wait_output(&sess, &expected_restored, "hidden contents restored");
    sess.quit();
}

fn run_wm_output_geometry_case(width: u32, height: u32) {
    let mut sess = SessionProc::launch_wm_with_output_size(width, height);
    sess.wait_epoch_running(1, T);
    let status = sess.status();
    assert_eq!(status["output_size"], format!("{width}x{height}"));
    assert_eq!(
        status["usable_area"],
        format!("0,0,{width},{height}"),
        "usable area must follow configured output geometry"
    );
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("geometry a");
    a.commit_solid(COL_A, width, height, T)
        .expect("geometry a commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].y == 0
                && l[0].tile_w == width
                && l[0].tile_h == height
                && l[0].configured_w == width
                && l[0].configured_h == height
                && l[0].configured_active
        },
        "single window full configured output",
    );
    a.wait_toplevel_configure(width as i32, height as i32, true, T)
        .expect("full-output configure");
    let full_a = expected_solid_scene_sized(
        &[SolidLayer {
            x: 0,
            y: 0,
            tile_w: width,
            tile_h: height,
            src_w: width,
            src_h: height,
            color: COL_A,
        }],
        width,
        height,
    );
    let (header, pixels) = sess.wait_output_raw(1, &full_a, T, "geometry full output");
    assert_eq!((header.width, header.height), (width, height));
    assert_eq!(pixels, full_a);
    let a_key = layout[0].key();

    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("geometry b");
    b.commit_solid(COL_B, width, height, T)
        .expect("geometry b commit");
    let base = width / 2;
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].visible
                && l[1].visible
                && l[0].x == 0
                && l[0].tile_w == base
                && l[1].x == base as i32
                && l[1].tile_w == width - base
                && l[0].tile_h == height
                && l[1].tile_h == height
                && l[1].focused
        },
        "two columns at configured output size",
    );
    assert_eq!(layout[0].key(), a_key);
    let b_key = layout[1].key();
    a.wait_toplevel_configure(base as i32, height as i32, false, T)
        .expect("A inactive configure");
    b.wait_toplevel_configure((width - base) as i32, height as i32, true, T)
        .expect("B active configure");
    let tiled = expected_solid_scene_sized(
        &[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: base,
                tile_h: height,
                src_w: width,
                src_h: height,
                color: COL_A,
            },
            SolidLayer {
                x: base as i32,
                y: 0,
                tile_w: width - base,
                tile_h: height,
                src_w: width,
                src_h: height,
                color: COL_B,
            },
        ],
        width,
        height,
    );
    wait_output(&sess, &tiled, "geometry tiled output");

    // Float B: 2/3 of usable area centered.
    shortcut(&sess, MOD_ALT, 33);
    let fw = width * 2 / 3;
    let fh = height * 2 / 3;
    let fx = ((width - fw) / 2) as i32;
    let fy = ((height - fh) / 2) as i32;
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().any(|e| {
                    e.key() == a_key
                        && e.x == 0
                        && e.y == 0
                        && e.tile_w == width
                        && e.tile_h == height
                })
                && l.iter().any(|e| {
                    e.key() == b_key
                        && e.x == fx
                        && e.y == fy
                        && e.tile_w == fw
                        && e.tile_h == fh
                        && e.focused
                })
        },
        "floating geometry at configured output size",
    );
    let floating = expected_solid_scene_sized(
        &[
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: width,
                tile_h: height,
                src_w: width,
                src_h: height,
                color: COL_A,
            },
            SolidLayer {
                x: fx,
                y: fy,
                tile_w: fw,
                tile_h: fh,
                src_w: width,
                src_h: height,
                color: COL_B,
            },
        ],
        width,
        height,
    );
    wait_output(&sess, &floating, "geometry floating output");

    // Fullscreen B uses the full configured output rect.
    shortcut(&sess, MOD_ALT, 28);
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().any(|e| {
                    e.key() == b_key
                        && e.x == 0
                        && e.y == 0
                        && e.tile_w == width
                        && e.tile_h == height
                        && e.focused
                })
        },
        "fullscreen geometry at configured output size",
    );
    let fullscreen = expected_solid_scene_sized(
        &[SolidLayer {
            x: 0,
            y: 0,
            tile_w: width,
            tile_h: height,
            src_w: width,
            src_h: height,
            color: COL_B,
        }],
        width,
        height,
    );
    wait_output(&sess, &fullscreen, "geometry fullscreen output");

    // Worker replacement preserves the configured output geometry and scene.
    let connections = sess.status()["active_connection_ids"].clone();
    let epoch_before = u64_status(&sess.status(), "epoch");
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "geometry worker recovery",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("recovered epoch");
    assert_eq!(recovered["output_size"], format!("{width}x{height}"));
    assert_eq!(recovered["active_connection_ids"], connections);
    let (header, pixels) = sess.wait_output_raw(
        recovered_epoch,
        &fullscreen,
        T,
        "geometry fullscreen restored",
    );
    assert_eq!((header.width, header.height), (width, height));
    assert_eq!(pixels, fullscreen);
    sess.quit();
}

#[test]
fn wm_variable_output_geometry_tiling_float_fullscreen_and_recovery() {
    run_wm_output_geometry_case(640, 480);
    run_wm_output_geometry_case(500, 300);
}

#[test]
fn output_size_cli_rejects_invalid_and_oversize_geometry_explicitly() {
    for (spec, needle) in [
        ("0x240", "non-zero"),
        ("640x0", "non-zero"),
        ("8193x1", "maximum dimension"),
        ("7680x4320", "exceeds output frame byte budget"),
        ("640", "expected WxH"),
        ("axb", "invalid output width"),
    ] {
        let dir = std::env::temp_dir().join(format!(
            "pikes-output-size-reject-{}-{}",
            std::process::id(),
            spec.replace('x', "_")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let output = Command::new(env!("CARGO_BIN_EXE_pikes"))
            .arg("session")
            .arg("--runtime-dir")
            .arg(&dir)
            .arg("--output-size")
            .arg(spec)
            .output()
            .expect("run pikes session for invalid output size");
        assert!(
            !output.status.success(),
            "invalid output size {spec:?} was accepted"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(needle),
            "invalid output size {spec:?} stderr {stderr:?} lacks {needle:?}"
        );
        assert!(
            !dir.join("headless-0.frame").exists(),
            "invalid output size {spec:?} created an output frame"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn wm_floating_content_size_reports_exact_xdg_configure_geometry() {
    let mut sess = SessionProc::launch_wm_with_output_size(1280, 800);
    sess.wait_epoch_running(1, T);
    let stream =
        UnixStream::connect(sess.runtime_dir.join("adapter.sock")).expect("adapter socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .expect("write timeout");
    let mut writer = stream.try_clone().expect("clone adapter socket");
    let mut reader = BufReader::new(stream);
    writer.write_all(b"hello 5\n").expect("hello");
    writer.flush().expect("flush hello");
    let mut line = String::new();
    reader.read_line(&mut line).expect("hello response");
    assert_eq!(line, "ok hello\n");
    writer
        .write_all(b"install 1 0\ncfg general.border_size 2\nend 1\n")
        .expect("install border config");
    writer.flush().expect("flush install");
    line.clear();
    reader.read_line(&mut line).expect("install response");
    assert!(
        line.starts_with("ok install token=1"),
        "unexpected install response: {line:?}"
    );
    sess.wait_status(
        |s| s.get("wm_border_size").map(String::as_str) == Some("2"),
        T,
        "border size 2 configured",
    );
    let mut client = WmFixtureClient::connect(&sess.socket_path, true).expect("connect client");
    client
        .commit_solid(COL_A, 640, 480, T)
        .expect("commit client");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].tile_w > 0 && l[0].tile_h > 0,
        "initial bordered tile",
    );
    let key = layout[0].key();
    let id = window_id_for_key(&sess, &key);
    ctl_ok(&sess, &format!("omarchy-toggle-float {id}"));
    ctl_ok(&sess, &format!("omarchy-float-resize {id} 800 600"));
    ctl_ok(&sess, &format!("omarchy-float-center {id}"));
    wait_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].x == 240
                && l[0].y == 100
                && l[0].tile_w == 800
                && l[0].tile_h == 600
                && l[0].configured_w == 800
                && l[0].configured_h == 600
        },
        "floating content size 800x600 centered on 1280x800 output",
    );
    client
        .wait_toplevel_configure(800, 600, true, T)
        .expect("real xdg_toplevel configure 800x600");
    let last = client
        .toplevel_configures()
        .last()
        .expect("toplevel configure record");
    assert_eq!((last.width, last.height), (800, 600));
    drop(reader);
    drop(writer);
    sess.quit();
}

#[test]
fn wm_xdg_tiled_states_follow_tiling_float_fullscreen_and_client_version() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let key_f: u32 = 33;
    let key_return: u32 = 28;
    let mut v1 =
        WmFixtureClient::connect_wm_base_v1(&sess.socket_path, true).expect("connect v1 client");
    v1.commit_solid(COL_A, 320, 240, T).expect("v1 commit");
    v1.wait_toplevel_configure_states(320, 240, &[4], T)
        .expect("v1 focused tiled configure omits tiled edge states");
    let mut v2 = WmFixtureClient::connect(&sess.socket_path, true).expect("connect v2 client");
    v2.commit_solid(COL_B, 320, 240, T).expect("v2 commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 2 && l[1].focused,
        "two dwindle windows",
    );
    let v1_key = layout[0].key();
    let v2_key = layout[1].key();
    v2.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("v2 focused tiled configure has all edge states");
    v1.wait_toplevel_configure_states(160, 240, &[], T)
        .expect("v1 inactive tiled configure has no edge states");

    shortcut(&sess, MOD_ALT, key_f);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == v2_key && e.focused && e.tile_w == 213 && e.tile_h == 160)
        },
        "v2 floats",
    );
    v2.wait_toplevel_configure_states(213, 160, &[4], T)
        .expect("floating active configure clears tiled states");
    v1.wait_toplevel_configure_states(320, 240, &[], T)
        .expect("v1 inactive full tiled configure without edge states");
    shortcut(&sess, MOD_ALT, key_f);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == v2_key && e.focused && e.tile_w == 160)
        },
        "v2 tiles again",
    );
    v2.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("unfloat restores tiled edge states");

    shortcut(&sess, MOD_ALT, key_return);
    wait_layout(
        &sess,
        |l| {
            l.iter().any(|e| {
                e.key() == v2_key
                    && e.x == 0
                    && e.y == 0
                    && e.tile_w == 320
                    && e.tile_h == 240
                    && e.focused
            })
        },
        "v2 fullscreen",
    );
    v2.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("fullscreen configure carries fullscreen+activated only");
    shortcut(&sess, MOD_ALT, key_return);
    wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|e| e.key() == v2_key && e.focused && e.tile_w == 160)
        },
        "v2 leaves fullscreen",
    );
    v2.wait_toplevel_configure_states(160, 240, &[5, 6, 7, 8, 4], T)
        .expect("fullscreen off restores tiled edge states");

    v2.destroy_surface().expect("destroy v2");
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == v1_key && l[0].focused && l[0].tile_w == 320,
        "v1 fills output after v2 destroy",
    );
    v1.wait_toplevel_configure_states(320, 240, &[4], T)
        .expect("v1 full active configure still omits tiled edge states");
    let unmap_seq = v1.unmap().expect("v1 unmap");
    v1.wait_callback(unmap_seq, T).expect("v1 unmap callback");
    wait_layout(&sess, |l| l.is_empty(), "v1 unmap leaves workspace empty");
    v1.remap_initial(T).expect("v1 remap initial configure");
    v1.commit_solid(COL_A, 320, 240, T)
        .expect("v1 recommit after remap");
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].key() == v1_key && l[0].focused && l[0].tile_w == 320,
        "v1 remapped full",
    );
    v1.wait_toplevel_configure_states(320, 240, &[4], T)
        .expect("v1 remap configure");
    sess.quit();
}

#[test]
fn wm_xdg_state_requests_always_configure_and_pre_map_modes_apply() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, false).expect("connect a");
    assert_eq!(a.toplevel_configures().len(), 1);

    // xdg-shell: set_maximized before the first mapped buffer is acknowledged
    // by a configure and applies to the first map.
    a.set_maximized_request();
    a.wait_toplevel_configure_states(0, 0, &[1], T)
        .expect("pre-map maximize configure");
    a.commit_solid(COL_A, 320, 240, T).expect("map maximized");
    wait_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].focused && l[0].tile_w == 320,
        "pre-map maximize mapped",
    );
    a.wait_toplevel_configure_states(320, 240, &[1, 4], T)
        .expect("mapped maximize configure");

    // Repeated and same-state requests still receive a configure with the
    // current configured state (including policy-rejected requests).
    let cases: &[(&str, &[u32])] = &[
        ("maximize repeat", &[1, 4]),
        ("unmaximize", &[5, 6, 7, 8, 4]),
        ("unmaximize repeat", &[5, 6, 7, 8, 4]),
        ("fullscreen", &[2, 4]),
        ("fullscreen repeat", &[2, 4]),
        ("maximize while fullscreen", &[2, 4]),
        ("unmaximize while fullscreen", &[2, 4]),
        ("unfullscreen", &[5, 6, 7, 8, 4]),
        ("unfullscreen repeat", &[5, 6, 7, 8, 4]),
        ("maximize", &[1, 4]),
        ("unfullscreen while maximized", &[1, 4]),
        ("unmaximize after fullscreen request", &[5, 6, 7, 8, 4]),
    ];
    for (label, states) in cases {
        let before = a.toplevel_configures().len();
        match *label {
            "maximize repeat" | "maximize" | "maximize while fullscreen" => {
                a.set_maximized_request()
            }
            "unmaximize"
            | "unmaximize repeat"
            | "unmaximize while fullscreen"
            | "unmaximize after fullscreen request" => a.unset_maximized_request(),
            "fullscreen" | "fullscreen repeat" => a.set_fullscreen_request(),
            "unfullscreen" | "unfullscreen repeat" | "unfullscreen while maximized" => {
                a.unset_fullscreen_request()
            }
            other => panic!("unknown case {other}"),
        }
        a.wait_toplevel_configure_count(before + 1, T)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
        let last = a.toplevel_configures().last().expect("configure record");
        assert_eq!((last.width, last.height), (320, 240), "{label}");
        assert_eq!(last.states, *states, "{label}");
    }

    // Pre-map fullscreen on a second client also applies on first map.
    let mut b = WmFixtureClient::connect(&sess.socket_path, false).expect("connect b");
    b.set_fullscreen_request();
    b.wait_toplevel_configure_states(0, 0, &[2], T)
        .expect("pre-map fullscreen configure");
    b.commit_solid(COL_B, 320, 240, T).expect("map fullscreen");
    wait_layout(
        &sess,
        |l| l.len() == 2 && l.iter().any(|e| e.focused && e.tile_w == 320),
        "pre-map fullscreen mapped",
    );
    b.wait_toplevel_configure_states(320, 240, &[2, 4], T)
        .expect("mapped fullscreen configure");
    sess.quit();
}

#[test]
fn output_geometry_validation_resize_plan_and_layer_scaling_are_bounded() {
    use pikes::core::layer::{
        compute_geometry, Anchor, LayerKind, LayerRect, LayerRegistry, LayerState,
    };
    use pikes::core::{ConnectionId, OutputGeometry, SurfaceKey};
    assert_eq!(
        OutputGeometry::parse("640x480").unwrap(),
        OutputGeometry::new(640, 480).unwrap()
    );
    assert_eq!(
        OutputGeometry::parse("500x300").unwrap(),
        OutputGeometry::new(500, 300).unwrap()
    );
    assert!(OutputGeometry::parse("0x240").is_err());
    assert!(OutputGeometry::parse("640x0").is_err());
    assert!(OutputGeometry::parse("8193x1").is_err());
    assert!(OutputGeometry::parse("7680x4320").is_err());
    assert!(OutputGeometry::parse("640").is_err());
    assert!(OutputGeometry::parse("axb").is_err());
    assert!(OutputGeometry::new(2048, 1024).is_ok());
    assert!(OutputGeometry::new(4097, 1).is_ok());
    assert!(OutputGeometry::new(2560, 1440).is_ok());
    assert!(OutputGeometry::new(3840, 2160).is_ok());
    assert!(OutputGeometry::new(5120, 2880).is_ok());
    assert!(OutputGeometry::new(7680, 4320).is_err());
    let from = OutputGeometry::new(320, 240).unwrap();
    let to = OutputGeometry::new(500, 300).unwrap();
    let plan = from.plan_resize(to);
    assert!(plan.changed);
    assert_eq!(plan.from, from);
    assert_eq!(plan.to, to);
    assert_eq!(plan.frame_bytes, 500 * 300 * 4);
    assert_eq!(plan.output_file_bytes, 64 + 2 * 500 * 300 * 4);
    assert!(!from.plan_resize(from).changed);

    let key = SurfaceKey {
        connection: ConnectionId(1),
        surface: 1,
    };
    let state = LayerState {
        layer: LayerKind::Top,
        anchor: Anchor::from_bits(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT).unwrap(),
        width: 0,
        height: 40,
        exclusive_zone: 40,
        ..LayerState::default()
    };
    let mut registry = LayerRegistry::new();
    registry.insert(key, "panel", state).unwrap();
    registry.set_mapped(key, true);
    assert_eq!(
        compute_geometry(&state, 640, 480).unwrap(),
        LayerRect::new(0, 0, 640, 40)
    );
    assert_eq!(
        compute_geometry(&state, 500, 300).unwrap(),
        LayerRect::new(0, 0, 500, 40)
    );
    assert_eq!(
        registry.usable_area(640, 480).unwrap(),
        LayerRect::new(0, 40, 640, 440)
    );
    assert_eq!(
        registry.usable_area(500, 300).unwrap(),
        LayerRect::new(0, 40, 500, 260)
    );
}

fn window_id_for_key(sess: &SessionProc, key: &str) -> u64 {
    let state = sess.ctl("omarchy-state");
    for line in state.lines() {
        let Some(rest) = line.strip_prefix("window_meta=") else {
            continue;
        };
        let fields: Vec<&str> = rest.split(',').collect();
        if fields.len() == 5 && fields[0] == key {
            return fields[1].parse().expect("window_meta id");
        }
    }
    panic!("window_meta missing for {key}: {state:?}");
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_json("{\"op\":\"inspect\",\"target\":\"workspace\"}")
}

fn json_u64(value: &JsonValue, name: &str) -> u64 {
    value
        .field(name)
        .and_then(JsonValue::as_u64)
        .unwrap_or_else(|| panic!("missing u64 field {name}: {value:?}"))
}

fn json_bool(value: &JsonValue, name: &str) -> bool {
    value
        .field(name)
        .and_then(JsonValue::as_bool)
        .unwrap_or_else(|| panic!("missing bool field {name}: {value:?}"))
}

fn json_str<'a>(value: &'a JsonValue, name: &str) -> &'a str {
    value
        .field(name)
        .and_then(JsonValue::as_str)
        .unwrap_or_else(|| panic!("missing str field {name}: {value:?}"))
}

fn json_array<'a>(value: &'a JsonValue, name: &str) -> &'a [JsonValue] {
    value
        .field(name)
        .and_then(JsonValue::as_array)
        .unwrap_or_else(|| panic!("missing array field {name}: {value:?}"))
}

#[test]
fn wm_special_workspace_scratchpad_toggle_move_visibility_recovery_and_lock() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    assert_eq!(sess.status()["wm_special_active"], "-");
    assert_eq!(sess.status()["wm_special_count"], "0");

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().all(|entry| entry.visible && entry.workspace == 1)
                && l.iter()
                    .all(|entry| entry.tile_w == 160 && entry.tile_h == 240)
        },
        "two normal workspace tiles",
    );
    let key_a = layout[0].key();
    let key_b = layout[1].key();
    assert_eq!(sess.status()["wm_focus"], key_b);
    let id_b = window_id_for_key(&sess, &key_b);
    let expected_ab = expected_solid_scene(&[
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
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected_ab, "two tiled solid windows");

    // Move the focused window B to special:scratchpad silently (nofollow):
    // B hides, A fills the normal workspace and keeps focus.
    assert!(ctl_ok(
        &sess,
        &format!("omarchy-move-window {id_b} special:scratchpad nofollow")
    )
    .starts_with("ok wm-move-window"));
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .any(|entry| entry.workspace == 1 && entry.visible && entry.tile_w == 320)
                && l.iter()
                    .any(|entry| entry.workspace == 11 && !entry.visible && entry.tile_w == 320)
        },
        "B moved to hidden scratchpad, A fills workspace",
    );
    assert_eq!(status["wm_special_active"], "-");
    assert_eq!(status["wm_special_count"], "1");
    assert_eq!(status["wm_focus"], key_a);
    assert_eq!(status["workspace"], "1");
    assert_eq!(status["wm_visible"], "1");
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "hidden scratchpad window leaves only A",
    );
    let workspace = inspect_workspace(&sess);
    assert_eq!(json_u64(&workspace, "workspace"), 1);
    assert_eq!(json_u64(&workspace, "workspace_count"), 10);
    assert_eq!(json_str(&workspace, "focus"), key_a);
    let workspaces = json_array(&workspace, "workspaces");
    let normal1 = workspaces
        .iter()
        .find(|w| json_u64(w, "id") == 1)
        .expect("workspace 1 entry");
    assert!(json_bool(normal1, "active"));
    assert_eq!(json_u64(normal1, "window_count"), 1);
    assert_eq!(json_u64(normal1, "visible_count"), 1);
    let special11 = workspaces
        .iter()
        .find(|w| json_u64(w, "id") == 11)
        .expect("special workspace 11 entry");
    assert!(!json_bool(special11, "active"));
    assert_eq!(json_u64(special11, "window_count"), 1);
    assert_eq!(json_u64(special11, "visible_count"), 0);
    let windows = json_array(&workspace, "windows");
    let win_a_view = windows
        .iter()
        .find(|w| json_str(w, "key") == key_a)
        .expect("A in inspect workspace");
    assert!(json_bool(win_a_view, "visible"));
    assert_eq!(json_u64(win_a_view, "workspace"), 1);
    let win_b_view = windows
        .iter()
        .find(|w| json_str(w, "key") == key_b)
        .expect("B in inspect workspace");
    assert!(!json_bool(win_b_view, "visible"));
    assert_eq!(json_u64(win_b_view, "workspace"), 11);

    // Toggle scratchpad on: B overlays the dimmed normal workspace (still
    // visible underneath) with exact pixels and focus.
    assert!(ctl_ok(&sess, "omarchy-toggle-special scratchpad")
        .starts_with("ok wm-toggle-special scratchpad"));
    let (status, _layout) = wait_layout(
        &sess,
        |l| {
            l.iter()
                .any(|entry| entry.workspace == 1 && entry.visible && !entry.focused)
                && l.iter()
                    .any(|entry| entry.workspace == 11 && entry.visible && entry.focused)
        },
        "scratchpad shown over dimmed normal workspace",
    );
    assert_eq!(status["wm_special_active"], "scratchpad");
    assert_eq!(status["wm_focus"], key_b);
    assert_eq!(status["workspace"], "1");
    assert_eq!(status["wm_visible"], "2");
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "scratchpad B presented over dimmed A",
    );
    let workspace = inspect_workspace(&sess);
    assert_eq!(json_u64(&workspace, "workspace"), 11);
    assert_eq!(json_u64(&workspace, "workspace_count"), 10);
    assert_eq!(json_str(&workspace, "focus"), key_b);
    let workspaces = json_array(&workspace, "workspaces");
    let normal1 = workspaces
        .iter()
        .find(|w| json_u64(w, "id") == 1)
        .expect("workspace 1 entry");
    assert!(!json_bool(normal1, "active"));
    assert_eq!(json_u64(normal1, "visible_count"), 1);
    let special11 = workspaces
        .iter()
        .find(|w| json_u64(w, "id") == 11)
        .expect("special workspace 11 entry");
    assert!(json_bool(special11, "active"));
    assert_eq!(json_u64(special11, "visible_count"), 1);
    let windows = json_array(&workspace, "windows");
    assert!(json_bool(
        windows
            .iter()
            .find(|w| json_str(w, "key") == key_a)
            .expect("A view"),
        "visible"
    ));
    assert!(json_bool(
        windows
            .iter()
            .find(|w| json_str(w, "key") == key_b)
            .expect("B view"),
        "visible"
    ));

    // A second named special workspace is independent and switches the
    // overlay; an empty qconsole still shows the dimmed normal workspace.
    let dimmed_a = expected_solid_scene_dims(&[(
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        153,
    )]);
    assert_eq!(&dimmed_a[..4], &dim_color(COL_A, 153)[..]);
    assert!(ctl_ok(&sess, "omarchy-toggle-special qconsole")
        .starts_with("ok wm-toggle-special qconsole"));
    wait_layout(
        &sess,
        |l| {
            l.iter().any(|entry| entry.workspace == 1 && entry.visible)
                && l.iter().filter(|entry| entry.visible).count() == 1
        },
        "empty qconsole overlay keeps dimmed normal workspace",
    );
    assert_eq!(sess.status()["wm_special_active"], "qconsole");
    assert_eq!(sess.status()["wm_special_count"], "2");
    wait_output(
        &sess,
        &dimmed_a,
        "empty qconsole overlay shows dimmed normal workspace",
    );
    // Toggling qconsole off hides the overlay and shows the normal workspace.
    assert!(ctl_ok(&sess, "omarchy-toggle-special qconsole")
        .starts_with("ok wm-toggle-special qconsole"));
    assert_eq!(sess.status()["wm_special_active"], "-");
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "toggling qconsole off restores normal workspace",
    );
    // Show scratchpad, switch directly to qconsole overlay, then back.
    assert!(ctl_ok(&sess, "omarchy-toggle-special scratchpad")
        .starts_with("ok wm-toggle-special scratchpad"));
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "scratchpad re-shown with B",
    );
    assert!(ctl_ok(&sess, "omarchy-toggle-special qconsole")
        .starts_with("ok wm-toggle-special qconsole"));
    assert_eq!(sess.status()["wm_special_active"], "qconsole");
    wait_output(
        &sess,
        &dimmed_a,
        "qconsole switches overlay from scratchpad",
    );
    assert!(ctl_ok(&sess, "omarchy-toggle-special scratchpad")
        .starts_with("ok wm-toggle-special scratchpad"));
    assert_eq!(sess.status()["wm_special_active"], "scratchpad");
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "scratchpad switched back over qconsole",
    );

    // Worker SIGKILL preserves special state, scene pixels, connection and
    // client progress over the original connection.
    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_status(
        |s| {
            s.get("wm_special_active")
                .is_some_and(|v| v == "scratchpad")
        },
        T,
        "special state preserved across worker kill",
    );
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "recovered worker restores scratchpad frame",
    );
    b.commit_solid(COL_C, 320, 240, T)
        .expect("client B commit after recovery");
    wait_output(
        &sess,
        &solid_full(COL_C, 320, 240),
        "recovered scratchpad client frame C",
    );
    let recovered = sess.status();
    assert_eq!(recovered["wm_special_active"], "scratchpad");
    assert_eq!(recovered["wm_special_count"], "2");
    assert_eq!(recovered["wm_focus"], key_b);

    // Lock isolation: lock output replaces the scene; special commands are
    // rejected while locked; unlock restores scratchpad frame and state.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "locked"),
        T,
        "session locked",
    );
    sess.wait_output_raw(1, &solid_full(LOCK_COL, 320, 240), T, "lock frame");
    assert_eq!(
        sess.ctl("omarchy-toggle-special scratchpad").trim(),
        "err locked"
    );
    assert_eq!(
        sess.ctl(&format!("omarchy-move-window {id_b} 1 nofollow"))
            .trim(),
        "err locked"
    );
    assert_eq!(sess.status()["wm_special_active"], "scratchpad");
    assert_eq!(sess.status()["wm_special_count"], "2");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "session unlocked",
    );
    wait_output(
        &sess,
        &solid_full(COL_C, 320, 240),
        "unlock restores scratchpad frame C",
    );
    assert_eq!(sess.status()["wm_special_active"], "scratchpad");

    // Toggle scratchpad off: normal workspace A is restored with exact pixels.
    assert!(ctl_ok(&sess, "omarchy-toggle-special scratchpad").starts_with("ok"));
    wait_layout(
        &sess,
        |l| l.iter().any(|entry| entry.workspace == 1 && entry.visible),
        "normal workspace restored after hiding scratchpad",
    );
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "A restored after scratchpad hidden",
    );
    assert_eq!(sess.status()["wm_special_active"], "-");
    assert_eq!(sess.status()["wm_special_count"], "2");
    assert_eq!(sess.status()["wm_focus"], key_a);
}

fn qconsole_scene(under: [u8; 4], top: [u8; 4]) -> Vec<u8> {
    expected_solid_scene_dims(&[
        (
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 320,
                tile_h: 240,
                src_w: 320,
                src_h: 240,
                color: under,
            },
            153,
        ),
        (
            SolidLayer {
                x: 40,
                y: 0,
                tile_w: 240,
                tile_h: 120,
                src_w: 320,
                src_h: 240,
                color: top,
            },
            0,
        ),
    ])
}

#[test]
fn wm_qconsole_dimmed_underlying_composition_geometry_recovery_and_lock() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    wait_layout(
        &sess,
        |l| l.iter().filter(|e| e.visible && e.tile_w == 160).count() == 2,
        "two normal tiles before qconsole move",
    );
    let layout = parse_wm_layout(&sess.status()).expect("layout");
    let key_a = layout
        .iter()
        .find(|e| e.workspace == 1 && !e.focused)
        .expect("a normal")
        .key();
    let key_b = layout
        .iter()
        .find(|e| e.workspace == 1 && e.focused)
        .expect("b focused")
        .key();
    let id_b = window_id_for_key(&sess, &key_b);
    assert!(ctl_ok(
        &sess,
        &format!("omarchy-move-window {id_b} special:qconsole follow")
    )
    .starts_with("ok wm-move-window"));
    let (status, layout) = wait_layout(
        &sess,
        |l| {
            l.iter().any(|e| {
                e.workspace == 1 && e.visible && !e.focused && e.tile_w == 320 && e.tile_h == 240
            }) && l.iter().any(|e| {
                e.workspace == 11
                    && e.visible
                    && e.focused
                    && e.x == 40
                    && e.y == 0
                    && e.tile_w == 240
                    && e.tile_h == 120
            })
        },
        "qconsole panel over dimmed underlying window",
    );
    assert_eq!(status["wm_special_active"], "qconsole");
    assert_eq!(status["wm_special_count"], "1");
    assert_eq!(status["wm_focus"], key_b);
    assert_eq!(status["wm_visible"], "2");
    let a_row = layout.iter().find(|e| e.key() == key_a).expect("a layout");
    assert!(a_row.visible && !a_row.focused && !a_row.configured_active);
    let b_row = layout.iter().find(|e| e.key() == key_b).expect("b layout");
    assert!(b_row.visible && b_row.focused && b_row.configured_active);
    assert_eq!((b_row.configured_w, b_row.configured_h), (240, 120));
    wait_output(
        &sess,
        &qconsole_scene(COL_A, COL_B),
        "qconsole exact pixels with dimmed underlying",
    );
    let workspace = inspect_workspace(&sess);
    assert_eq!(json_u64(&workspace, "workspace"), 11);
    assert_eq!(json_str(&workspace, "focus"), key_b);
    let workspaces = json_array(&workspace, "workspaces");
    let normal1 = workspaces
        .iter()
        .find(|w| json_u64(w, "id") == 1)
        .expect("workspace 1");
    assert!(!json_bool(normal1, "active"));
    assert_eq!(json_u64(normal1, "visible_count"), 1);
    assert_eq!(json_str(normal1, "remembered_focus"), key_a);
    let special11 = workspaces
        .iter()
        .find(|w| json_u64(w, "id") == 11)
        .expect("workspace 11");
    assert!(json_bool(special11, "active"));
    assert_eq!(json_u64(special11, "visible_count"), 1);
    assert_eq!(json_str(special11, "remembered_focus"), key_b);
    let windows = json_array(&workspace, "windows");
    assert!(json_bool(
        windows
            .iter()
            .find(|w| json_str(w, "key") == key_a)
            .expect("a view"),
        "visible"
    ));
    assert!(json_bool(
        windows
            .iter()
            .find(|w| json_str(w, "key") == key_b)
            .expect("b view"),
        "visible"
    ));

    // Hiding qconsole restores the exact undimmed underlying frame and focus.
    assert!(ctl_ok(&sess, "omarchy-toggle-special qconsole").starts_with("ok"));
    wait_layout(
        &sess,
        |l| {
            l.iter().any(|e| {
                e.workspace == 1 && e.visible && e.focused && e.tile_w == 320 && e.tile_h == 240
            }) && l.iter().filter(|e| e.visible).count() == 1
        },
        "qconsole hidden restores normal focus",
    );
    assert_eq!(sess.status()["wm_visible"], "1");
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "qconsole hidden restores exact underlying",
    );

    // Re-show qconsole, then SIGKILL the worker: recovered pixels remain the
    // exact dimmed composition and the original connection can commit B/C.
    assert!(ctl_ok(&sess, "omarchy-toggle-special qconsole").starts_with("ok"));
    wait_output(&sess, &qconsole_scene(COL_A, COL_B), "qconsole re-shown");
    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_output(
        &sess,
        &qconsole_scene(COL_A, COL_B),
        "worker recovery preserves dimmed composition",
    );
    b.commit_solid(COL_C, 320, 240, T)
        .expect("b commit after recovery");
    wait_output(
        &sess,
        &qconsole_scene(COL_A, COL_C),
        "recovered qconsole client frame C",
    );
    a.commit_solid(COL_D, 320, 240, T)
        .expect("a commit under qconsole");
    wait_output(
        &sess,
        &qconsole_scene(COL_D, COL_C),
        "underlying update while qconsole shown",
    );
    assert_eq!(sess.status()["wm_special_active"], "qconsole");
    assert_eq!(sess.status()["wm_focus"], key_b);

    // Lock replaces every ordinary/dimmed pixel; unlock restores the exact
    // dimmed composition and special focus state.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    sess.wait_output_raw(1, &solid_full(LOCK_COL, 320, 240), T, "lock frame");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    wait_output(
        &sess,
        &qconsole_scene(COL_D, COL_C),
        "unlock restores dimmed composition",
    );
    assert_eq!(sess.status()["wm_special_active"], "qconsole");
    assert_eq!(sess.status()["wm_focus"], key_b);
}

const KEY_G: u32 = 34;
const KEY_TAB: u32 = 15;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
const MOD_SUPER: u32 = 64;
const MOD_SUPER_ALT: u32 = 72;
const MOD_SUPER_ALT_SHIFT: u32 = 73;
const MOD_SUPER_CTRL: u32 = 68;

struct TrustedInput {
    stream: UnixStream,
}

impl TrustedInput {
    fn connect(sess: &SessionProc) -> Self {
        let stream = UnixStream::connect(sess.input_socket_path()).expect("connect input.sock");
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut input = Self { stream };
        input.send("hello caps=keyboard,pointer name=wm-group-broker");
        sess.wait_status(
            |s| {
                s.get("input_source_connected").is_some_and(|v| v == "1")
                    && s.get("input_source_name")
                        .is_some_and(|v| v == "wm-group-broker")
            },
            T,
            "trusted input source connected",
        );
        input
    }

    fn send(&mut self, line: &str) {
        self.stream
            .write_all(line.as_bytes())
            .and_then(|_| self.stream.write_all(b"\n"))
            .and_then(|_| self.stream.flush())
            .unwrap_or_else(|e| panic!("send input line {line:?}: {e}"));
    }

    fn modifiers(&mut self, depressed: u32) {
        self.send(&format!("modifiers {depressed} 0 0 0"));
    }

    fn tap(&mut self, keycode: u32) {
        self.send(&format!("key {keycode} pressed"));
        self.send(&format!("key {keycode} released"));
    }

    fn shortcut(&mut self, depressed: u32, keycode: u32) {
        self.modifiers(depressed);
        self.tap(keycode);
        self.modifiers(0);
    }
}

fn install_group_bindings(sess: &SessionProc) -> String {
    let stream =
        UnixStream::connect(sess.runtime_dir.join("adapter.sock")).expect("adapter socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(3)))
        .expect("write timeout");
    let mut writer = stream.try_clone().expect("clone adapter socket");
    let mut reader = BufReader::new(stream);
    writer.write_all(b"hello 5\n").expect("hello");
    writer.flush().expect("flush hello");
    let mut line = String::new();
    reader.read_line(&mut line).expect("hello response");
    assert_eq!(line, "ok hello\n");
    let records = [
        "rec 64 34 native group_toggle",
        "rec 72 34 native group_move_out",
        "rec 72 105 native move_into_group:left",
        "rec 72 106 native move_into_group:right",
        "rec 72 103 native move_into_group:up",
        "rec 72 108 native move_into_group:down",
        "rec 72 15 native group_next",
        "rec 73 15 native group_prev",
        "rec 68 105 native group_prev",
        "rec 68 106 native group_next",
        "rec 72 2 native group_active:1",
        "rec 72 3 native group_active:2",
        "rec 72 6 native group_active:5",
        "rec 64 105 native focus_left",
        "rec 64 106 native focus_right",
    ];
    let mut text = format!("install 1 {}\n", records.len());
    for record in records {
        text.push_str(record);
        text.push('\n');
    }
    text.push_str("end 1\n");
    writer.write_all(text.as_bytes()).expect("install");
    writer.flush().expect("flush install");
    line.clear();
    reader.read_line(&mut line).expect("install response");
    assert!(
        line.starts_with("ok install token=1 gen=1 records=15 native=15"),
        "unexpected install response: {line:?}"
    );
    line
}

fn wait_wm_commands(sess: &SessionProc, min: u64, what: &str) {
    sess.wait_status(
        |s| {
            s.get("wm_commands")
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n >= min)
        },
        T,
        what,
    );
}

fn group_single_visible(
    key: &str,
    other: &str,
    focused: bool,
) -> impl Fn(&[WmLayoutEntry]) -> bool + 'static {
    let key = key.to_string();
    let other = other.to_string();
    move |layout| {
        layout.len() == 2
            && layout.iter().filter(|entry| entry.visible).count() == 1
            && layout.iter().any(|entry| {
                entry.key() == key.as_str()
                    && entry.visible
                    && entry.x == 0
                    && entry.y == 0
                    && entry.tile_w == 320
                    && entry.tile_h == 240
                    && entry.configured_w == 320
                    && entry.configured_h == 240
                    && entry.configured_active == focused
                    && entry.focused == focused
            })
            && layout.iter().any(|entry| {
                entry.key() == other.as_str()
                    && !entry.visible
                    && !entry.focused
                    && entry.tile_w == 0
                    && entry.tile_h == 0
            })
    }
}

#[test]
fn wm_groups_configured_bindings_pixels_focus_recovery_and_lock() {
    let sess = SessionProc::launch_with_input_source_wm(1000, 3000);
    sess.wait_epoch_running(1, T);
    let install = install_group_bindings(&sess);
    assert!(install.contains("records=15 native=15"));
    assert_eq!(sess.status()["bindings_mode"], "configured");
    assert_eq!(sess.status()["bindings_native"], "15");
    let mut input = TrustedInput::connect(&sess);

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .all(|entry| entry.visible && entry.tile_w == 160 && entry.tile_h == 240)
        },
        "two real SHM windows tiled",
    );
    let key_a = layout[0].key();
    let key_b = layout[1].key();
    assert_eq!(sess.status()["wm_focus"], key_b);
    let expected_ab = expected_solid_scene(&[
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
            color: COL_B,
        },
    ]);
    wait_output(&sess, &expected_ab, "side-by-side solid scene");

    // Pinned SUPER+G creates a group around the focused window; SUPER+ALT+Right
    // moves the left window into that group.
    input.shortcut(MOD_SUPER, KEY_G);
    wait_wm_commands(&sess, 1, "SUPER+G group create");
    input.shortcut(MOD_SUPER, KEY_LEFT);
    sess.wait_status(
        |s| s.get("wm_focus").is_some_and(|v| v == &key_a),
        T,
        "focus left window before grouped move",
    );
    input.shortcut(MOD_SUPER_ALT, KEY_RIGHT);
    wait_layout(
        &sess,
        group_single_visible(&key_a, &key_b, true),
        "A moved into B group",
    );
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "group active member A full cell",
    );

    // Cycle next/prev through configured adapters bindings: exact cell + pixels.
    input.shortcut(MOD_SUPER_ALT, KEY_TAB);
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "group next -> B",
    );
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "group active member B full cell",
    );
    input.shortcut(MOD_SUPER_ALT_SHIFT, KEY_TAB);
    wait_layout(
        &sess,
        group_single_visible(&key_a, &key_b, true),
        "group prev -> A",
    );
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "group prev restores A frame",
    );
    // Direct index selection (1-based pinned group active binds).
    input.shortcut(MOD_SUPER_ALT, KEY_1);
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "group active 1 -> B",
    );
    wait_output(&sess, &solid_full(COL_B, 320, 240), "group active 1 pixels");
    input.shortcut(MOD_SUPER_ALT, 3);
    wait_layout(
        &sess,
        group_single_visible(&key_a, &key_b, true),
        "group active 2 -> A",
    );
    wait_output(&sess, &solid_full(COL_A, 320, 240), "group active 2 pixels");
    let commands = sess.status()["wm_commands"]
        .parse::<u64>()
        .expect("wm_commands");
    input.shortcut(MOD_SUPER_ALT, 6);
    wait_wm_commands(&sess, commands + 1, "out-of-range group active no-op");
    wait_output(
        &sess,
        &solid_full(COL_A, 320, 240),
        "out-of-range group active unchanged",
    );
    // Ctrl+Left/Right bound to prev/next too.
    input.shortcut(MOD_SUPER_CTRL, KEY_RIGHT);
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "group ctrl next -> B",
    );
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "group ctrl next pixels",
    );

    // IPC control group command reuses the same authority group operations.
    assert_eq!(sess.ctl("omarchy-group prev").trim(), "ok wm-group");
    wait_layout(
        &sess,
        group_single_visible(&key_a, &key_b, true),
        "ctl group prev -> A",
    );
    assert_eq!(sess.ctl("omarchy-group next").trim(), "ok wm-group");
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "ctl group next -> B",
    );
    assert_eq!(sess.ctl("omarchy-group active 2").trim(), "ok wm-group");
    wait_layout(
        &sess,
        group_single_visible(&key_a, &key_b, true),
        "ctl group active 2 -> A",
    );
    assert_eq!(sess.ctl("omarchy-group active 1").trim(), "ok wm-group");
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "ctl group active 1 -> B",
    );
    assert!(sess.ctl("omarchy-group active 0").starts_with("err "));
    assert!(sess.ctl("omarchy-group active 9").starts_with("err "));
    assert!(sess.ctl("omarchy-group bogus").starts_with("err "));

    // Move active window B out of the group: remaining one-member group
    // collapses and both windows tile side by side again (A left, B right).
    input.shortcut(MOD_SUPER_ALT, KEY_G);
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().filter(|entry| entry.visible).count() == 2
                && l.iter().any(|entry| {
                    entry.key() == key_a && entry.x == 0 && entry.tile_w == 160 && !entry.focused
                })
                && l.iter().any(|entry| {
                    entry.key() == key_b && entry.x == 160 && entry.tile_w == 160 && entry.focused
                })
        },
        "B moved out of collapsed group",
    );
    assert_eq!(sess.status()["wm_focus"], key_b);
    wait_output(&sess, &expected_ab, "post-group side-by-side pixels");

    // Control-socket group move-into/move-out reuse the same authority rules.
    assert_eq!(
        sess.ctl("omarchy-group move-into left").trim(),
        "ok wm-group"
    );
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "ctl group move-into left -> B",
    );
    assert_eq!(sess.ctl("omarchy-group move-out").trim(), "ok wm-group");
    wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter().filter(|entry| entry.visible).count() == 2
                && l.iter().any(|entry| {
                    entry.key() == key_a && entry.x == 0 && entry.tile_w == 160 && !entry.focused
                })
                && l.iter().any(|entry| {
                    entry.key() == key_b && entry.x == 160 && entry.tile_w == 160 && entry.focused
                })
        },
        "ctl group move-out restores side-by-side",
    );
    assert!(sess
        .ctl("omarchy-group move-into diagonal")
        .starts_with("err "));

    // Move B back into the group via directional into_group binding, then
    // SIGKILL the presentation worker and prove group membership/active member.
    input.shortcut(MOD_SUPER_ALT, KEY_LEFT);
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "B re-grouped with A",
    );
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "grouped B before worker kill",
    );
    let epoch = sess.epoch();
    let accepted_before = sess.status()["accepted_connections"].clone();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "group preserved across kill",
    );
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "recovered grouped B frame",
    );
    a.commit_solid(COL_C, 320, 240, T)
        .expect("hidden original client commit after recovery");
    input.shortcut(MOD_SUPER_ALT, KEY_TAB);
    wait_layout(
        &sess,
        group_single_visible(&key_a, &key_b, true),
        "group cycle after kill",
    );
    wait_output(
        &sess,
        &solid_full(COL_C, 320, 240),
        "original connection frame C after recovery",
    );
    assert_eq!(sess.status()["accepted_connections"], accepted_before);
    let _ = &mut b;

    // Lock isolation: lock frame replaces composition; configured native group
    // bindings are refused while locked and keys route only to the lock client.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_output_raw(1, &solid_full(LOCK_COL, 320, 240), T, "lock frame");
    let lock_keys_before = lock.key_events().len();
    let commands_locked = sess.status()["wm_commands"]
        .parse::<u64>()
        .expect("wm_commands");
    input.shortcut(MOD_SUPER_ALT, KEY_TAB);
    let deadline = std::time::Instant::now() + T;
    loop {
        if lock.key_events().len() > lock_keys_before {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "locked key not routed to lock client"
        );
        lock.pump(Duration::from_millis(2))
            .expect("pump lock client");
    }
    assert_eq!(
        sess.status()["wm_commands"]
            .parse::<u64>()
            .expect("wm_commands"),
        commands_locked,
        "locked group binding must not reach WM"
    );
    assert_eq!(sess.status()["wm_focus"], key_a);
    sess.wait_output_raw(1, &solid_full(LOCK_COL, 320, 240), T, "lock frame retained");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    wait_output(
        &sess,
        &solid_full(COL_C, 320, 240),
        "unlock restores grouped A frame",
    );
    input.shortcut(MOD_SUPER_ALT, KEY_TAB);
    wait_layout(
        &sess,
        group_single_visible(&key_b, &key_a, true),
        "group cycle after unlock",
    );
    wait_output(
        &sess,
        &solid_full(COL_B, 320, 240),
        "group cycle after unlock pixels",
    );
    assert_eq!(sess.status()["wm_focus"], key_b);
}

#[test]
fn wm_control_toggle_split_and_swap_direction_layout_order_and_focus() {
    let sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l.iter()
                    .all(|e| e.visible && e.tile_w == 160 && e.tile_h == 240)
        },
        "two horizontal tiles",
    );
    let key_a = layout[0].key();
    let key_b = layout[1].key();
    assert_eq!(sess.status()["wm_focus"], key_b);
    let scene = |layers: [(i32, i32, u32, u32, [u8; 4]); 2]| {
        expected_solid_scene(&layers.map(|(x, y, tile_w, tile_h, color)| SolidLayer {
            x,
            y,
            tile_w,
            tile_h,
            src_w: 320,
            src_h: 240,
            color,
        }))
    };
    wait_output(
        &sess,
        &scene([(0, 0, 160, 240, COL_A), (160, 0, 160, 240, COL_B)]),
        "initial horizontal pixels",
    );

    // Swap direction left: focused B exchanges leaves with left neighbor A;
    // tree order becomes [B, A] and focus stays on B.
    assert_eq!(
        sess.ctl("omarchy-swap-direction left").trim(),
        "ok wm-swap-direction left"
    );
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == key_b
                && l[0].x == 0
                && l[0].tile_w == 160
                && l[0].focused
                && l[1].key() == key_a
                && l[1].x == 160
                && l[1].tile_w == 160
                && !l[1].focused
        },
        "swap left reorders tree leaves",
    );
    assert_eq!(status["wm_focus"], key_b);
    wait_output(
        &sess,
        &scene([(0, 0, 160, 240, COL_B), (160, 0, 160, 240, COL_A)]),
        "swap left pixels",
    );

    assert_eq!(
        sess.ctl("omarchy-swap-direction right").trim(),
        "ok wm-swap-direction right"
    );
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == key_a
                && l[0].x == 0
                && !l[0].focused
                && l[1].key() == key_b
                && l[1].x == 160
                && l[1].focused
        },
        "swap right restores tree order",
    );
    assert_eq!(status["wm_focus"], key_b);
    wait_output(
        &sess,
        &scene([(0, 0, 160, 240, COL_A), (160, 0, 160, 240, COL_B)]),
        "swap right restores horizontal pixels",
    );

    // Toggle split flips the focused root split to vertical halves.
    assert_eq!(
        sess.ctl("omarchy-toggle-split").trim(),
        "ok wm-toggle-split"
    );
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == key_a
                && l[0].y == 0
                && l[0].tile_w == 320
                && l[0].tile_h == 120
                && !l[0].focused
                && l[1].key() == key_b
                && l[1].y == 120
                && l[1].tile_w == 320
                && l[1].tile_h == 120
                && l[1].focused
        },
        "toggle split flips to vertical halves",
    );
    assert_eq!(status["wm_focus"], key_b);
    wait_output(
        &sess,
        &scene([(0, 0, 320, 120, COL_A), (0, 120, 320, 120, COL_B)]),
        "vertical split pixels",
    );

    // Swap up/down walks the vertical split and preserves focus on B.
    assert_eq!(
        sess.ctl("omarchy-swap-direction up").trim(),
        "ok wm-swap-direction up"
    );
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == key_b
                && l[0].y == 0
                && l[0].tile_w == 320
                && l[0].tile_h == 120
                && l[0].focused
                && l[1].key() == key_a
                && l[1].y == 120
                && !l[1].focused
        },
        "swap up reorders vertical leaves",
    );
    assert_eq!(status["wm_focus"], key_b);
    wait_output(
        &sess,
        &scene([(0, 0, 320, 120, COL_B), (0, 120, 320, 120, COL_A)]),
        "swap up pixels",
    );

    assert_eq!(
        sess.ctl("omarchy-swap-direction down").trim(),
        "ok wm-swap-direction down"
    );
    let (status, _) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == key_a
                && l[0].y == 0
                && !l[0].focused
                && l[1].key() == key_b
                && l[1].y == 120
                && l[1].focused
        },
        "swap down restores vertical order",
    );
    assert_eq!(status["wm_focus"], key_b);
    assert_eq!(
        sess.ctl("omarchy-toggle-split").trim(),
        "ok wm-toggle-split"
    );
    let (_, layout) = wait_layout(
        &sess,
        |l| {
            l.len() == 2
                && l[0].key() == key_a
                && l[0].x == 0
                && l[0].tile_w == 160
                && l[1].key() == key_b
                && l[1].x == 160
                && l[1].tile_w == 160
                && l[1].focused
        },
        "second toggle restores horizontal split",
    );
    assert_eq!(layout.len(), 2);
    assert_eq!(
        sess.ctl("omarchy-swap-direction").trim(),
        "err usage: omarchy-swap-direction left|right|up|down"
    );
    assert_eq!(
        sess.ctl("omarchy-swap-direction left extra").trim(),
        "err usage: omarchy-swap-direction left|right|up|down"
    );
    assert_eq!(
        sess.ctl("omarchy-swap-direction diagonal").trim(),
        "err invalid swap direction"
    );
    assert_eq!(
        sess.ctl("omarchy-toggle-split extra").trim(),
        "err usage: omarchy-toggle-split"
    );
    let _ = (&mut a, &mut b);
}

fn proc_io_bytes(pid: u32, field: &str) -> u64 {
    let text = std::fs::read_to_string(format!("/proc/{pid}/io")).unwrap_or_default();
    text.lines()
        .find_map(|line| line.strip_prefix(&format!("{field}:")))
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(0)
}

#[test]
fn wm_three_busy_4k_windows_present_damage_only() {
    const W: u32 = 3840;
    const H: u32 = 2160;
    const PATCH: (u32, u32, u32, u32) = (64, 32, 64, 32);
    const PATCH_BYTES: u64 = 64 * 32 * 4;
    const PATCH_COLOR: [u8; 4] = [0xE0, 0x30, 0xD0, 0xFF];
    let full_window_bytes = u64::from(W * H * 4);
    let mut sess = SessionProc::launch_wm_with_output_size(W, H);
    sess.wait_epoch_running(1, T);
    let mut clients: Vec<WmFixtureClient> = (0..3)
        .map(|_| WmFixtureClient::connect(&sess.socket_path, false).expect("connect 4k window"))
        .collect();
    for (client, color) in clients.iter_mut().zip([COL_A, COL_B, COL_C]) {
        client
            .commit_solid(color, W, H, T)
            .expect("initial 4k frame");
    }
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 3 && l.iter().all(|e| e.visible && e.src_w == W),
        "three tiled 4k windows",
    );
    // Warm up both output slots so the measured steady-state updates start
    // after initial full/catch-up publication has settled.
    clients[0]
        .commit_solid_region(PATCH_COLOR, W, H, PATCH, T)
        .expect("4k slot warmup");
    wait_quiet(&sess, "4k warmup quiet");
    let base = wait_quiet(&sess, "4k baseline quiet");
    assert_eq!(base["worker_last_output_slots_valid"], "2");
    let worker_pid = u64_status(&base, "worker_pid") as u32;
    assert!(worker_pid > 0, "worker pid");
    let before_full = u64_status(&base, "worker_full_recomposes");
    let before_damage = u64_status(&base, "worker_damage_recomposes");

    for (index, client) in clients.iter_mut().enumerate() {
        let full_copies = sess.val_u64("snapshot_full_copies");
        let created = sess.val_u64("snapshots_created");
        let copied = sess.val_u64("snapshot_bytes_copied");
        let rchar = proc_io_bytes(worker_pid, "rchar");
        let output = sess.val_u64("worker_output_write_bytes");
        client
            .commit_solid_region(PATCH_COLOR, W, H, PATCH, T)
            .expect("partial 4k update");
        let st = wait_quiet(&sess, &format!("4k update {index} quiet"));
        let copied_delta = sess.val_u64("snapshot_bytes_copied") - copied;
        let rchar_delta = proc_io_bytes(worker_pid, "rchar") - rchar;
        let output_delta = sess.val_u64("worker_output_write_bytes") - output;
        assert_eq!(
            copied_delta, PATCH_BYTES,
            "window {index}: authority snapshot copy must be damage-only"
        );
        assert_eq!(
            sess.val_u64("snapshot_full_copies"),
            full_copies,
            "window {index}: no full snapshot copy"
        );
        assert_eq!(
            sess.val_u64("snapshots_created"),
            created,
            "window {index}: incremental snapshot reuses retained storage"
        );
        assert!(
            rchar_delta < 64 * 1024,
            "window {index}: worker read {rchar_delta} B, full window is {full_window_bytes} B"
        );
        assert!(
            output_delta < 64 * 1024,
            "window {index}: worker wrote {output_delta} B output, full frame is {full_window_bytes} B; last_composed={} last_write={} last_pixels={} damage={} full={} skipped={}",
            st["worker_last_composed_pixels"], st["worker_last_output_write_bytes"],
            st["worker_last_output_pixel_bytes"], st["worker_damage_recomposes"],
            st["worker_full_recomposes"], st["worker_skipped_composes"]
        );
        assert_eq!(
            u64_status(&st, "worker_full_recomposes"),
            before_full,
            "window {index}: single-layer update must not full recompose"
        );
        assert_eq!(
            u64_status(&st, "worker_damage_recomposes"),
            before_damage + index as u64 + 1,
            "window {index}: each update is damage-proportional"
        );
        println!(
            "4k-window={index} snapshot_copy_bytes={copied_delta} worker_rchar_delta={rchar_delta} output_write_delta={output_delta} composed_pixels={}",
            u64_status(&st, "worker_last_composed_pixels")
        );
    }
    let (_, pixels) = sess.read_output().expect("read 4k output");
    assert_eq!(pixels.len(), (W * H * 4) as usize);
    for entry in layout.iter().filter(|entry| entry.visible) {
        let x = entry.x as u32 + PATCH.0 + PATCH.2 / 2;
        let y = entry.y as u32 + PATCH.1 + PATCH.3 / 2;
        let offset = ((y * W + x) * 4) as usize;
        assert_eq!(
            &pixels[offset..offset + 4],
            &PATCH_COLOR,
            "updated patch must appear in tile at ({x},{y})"
        );
    }
    sess.quit();
}

#[test]
fn wm_three_busy_4k_windows_continuous_updates_keep_damage_proportional() {
    const W: u32 = 3840;
    const H: u32 = 2160;
    const PATCH: (u32, u32, u32, u32) = (64, 32, 64, 32);
    const PATCH_BYTES: u64 = 64 * 32 * 4;
    let mut sess = SessionProc::launch_wm_with_output_size(W, H);
    sess.wait_epoch_running(1, T);
    let mut clients: Vec<WmFixtureClient> = (0..3)
        .map(|_| WmFixtureClient::connect(&sess.socket_path, false).expect("connect 4k window"))
        .collect();
    for (client, color) in clients.iter_mut().zip([COL_A, COL_B, COL_C]) {
        client
            .commit_solid(color, W, H, T)
            .expect("initial 4k frame");
    }
    let (_, layout) = wait_layout(
        &sess,
        |l| l.len() == 3 && l.iter().all(|e| e.visible && e.src_w == W),
        "three tiled 4k windows",
    );
    let colors = [COL_A, COL_B, COL_C, COL_D];
    clients[0]
        .commit_solid_region(colors[0], W, H, PATCH, T)
        .expect("4k slot warmup");
    wait_quiet(&sess, "4k continuous warmup quiet");
    let base = wait_quiet(&sess, "4k continuous baseline quiet");
    assert_eq!(base["worker_last_output_slots_valid"], "2");
    let worker_pid = u64_status(&base, "worker_pid") as u32;
    assert!(worker_pid > 0, "worker pid");
    let before_copied = u64_status(&base, "snapshot_bytes_copied");
    let before_full_copies = u64_status(&base, "snapshot_full_copies");
    let before_created = u64_status(&base, "snapshots_created");
    let before_rchar = proc_io_bytes(worker_pid, "rchar");
    let before_output = u64_status(&base, "worker_output_write_bytes");
    let before_full = u64_status(&base, "worker_full_recomposes");
    let before_damage = u64_status(&base, "worker_damage_recomposes");
    let mut callbacks: Vec<(usize, u64)> = Vec::with_capacity(colors.len() * clients.len());
    for &color in &colors {
        for (window, client) in clients.iter_mut().enumerate() {
            let (seq, rel) = client
                .begin_solid_region(color, W, H, PATCH)
                .expect("begin continuous 4k update");
            client.wait_released(rel + 1, T).expect("release 4k update");
            callbacks.push((window, seq));
        }
    }
    for (window, seq) in callbacks {
        clients[window]
            .wait_callback(seq, T)
            .expect("continuous 4k callback");
    }
    let st = wait_quiet(&sess, "continuous 4k final quiet");
    let commits = (colors.len() * clients.len()) as u64;
    let copied_delta = u64_status(&st, "snapshot_bytes_copied") - before_copied;
    let full_copies_delta = u64_status(&st, "snapshot_full_copies") - before_full_copies;
    let created_delta = u64_status(&st, "snapshots_created") - before_created;
    let rchar_delta = proc_io_bytes(worker_pid, "rchar") - before_rchar;
    let output_delta = u64_status(&st, "worker_output_write_bytes") - before_output;
    let full_recomposes_delta = u64_status(&st, "worker_full_recomposes") - before_full;
    let damage_recomposes_delta = u64_status(&st, "worker_damage_recomposes") - before_damage;
    assert_eq!(
        copied_delta,
        commits * PATCH_BYTES,
        "continuous updates must copy only the 64x32 damaged patch per commit"
    );
    assert_eq!(full_copies_delta, 0, "no full snapshot copy during churn");
    assert_eq!(
        created_delta, 0,
        "incremental updates reuse retained storage"
    );
    assert!(
        rchar_delta <= commits * 64 * 1024,
        "worker read {rchar_delta} B across {commits} updates (full window {W}x{H})"
    );
    assert!(
        output_delta <= commits * 64 * 1024,
        "worker output write {output_delta} B across {commits} updates"
    );
    assert_eq!(full_recomposes_delta, 0, "damage-only output updates");
    assert_eq!(
        damage_recomposes_delta, commits,
        "each continuous update is damage-proportional"
    );
    let last_color = colors[colors.len() - 1];
    let (_, pixels) = sess.read_output().expect("read 4k output");
    assert_eq!(pixels.len(), (W * H * 4) as usize);
    for entry in layout.iter().filter(|entry| entry.visible) {
        let x = entry.x as u32 + PATCH.0 + PATCH.2 / 2;
        let y = entry.y as u32 + PATCH.1 + PATCH.3 / 2;
        let offset = ((y * W + x) * 4) as usize;
        assert_eq!(
            &pixels[offset..offset + 4],
            &last_color,
            "final round patch must appear in tile at ({x},{y})"
        );
    }
    println!(
        "4k-continuous commits={commits} snapshot_copy_bytes={copied_delta} full_copies_delta={full_copies_delta} snapshots_created_delta={created_delta} worker_rchar_delta={rchar_delta} output_write_delta={output_delta} full_recomposes_delta={full_recomposes_delta} damage_recomposes_delta={damage_recomposes_delta}"
    );
    sess.quit();
}
