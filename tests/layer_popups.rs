//! Layer-shell `zwlr_layer_surface_v1.get_popup` tests through real Wayland
//! SHM clients: configure geometry, scene stacking, pointer/keyboard routing,
//! serial authorization, lifecycle, lock isolation, protocol errors and worker
//! recovery.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::surface::{expected_scene, OracleLayer, PositionerSpec, SurfaceClient};
use common::{
    parse_layer_layout, parse_usable_area, wait_until, FixtureLayer, LockFixtureClient, SessionProc,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BTN_LEFT: u32 = 272;
const KEY_A: u32 = 30;
const KEY_ESC: u32 = 1;
const KEY_1: u32 = 2;
const KEY_2: u32 = 3;
const MOD_ALT: u32 = 8;

const ANCHOR_TOP_LEFT: u32 = 1 | 4;
const ANCHOR_TOP_SIDES: u32 = 1 | 4 | 8;

const RED: [u8; 4] = [0x10, 0x20, 0xE0, 0xFF];
const GREEN: [u8; 4] = [0x10, 0xC0, 0x20, 0xFF];
const BLUE: [u8; 4] = [0xE0, 0x20, 0x10, 0xFF];
const YELLOW: [u8; 4] = [0x20, 0xD0, 0xD0, 0xFF];
const PANEL: [u8; 4] = [0x1A, 0x2B, 0x3C, 0xFF];
const PANEL_B: [u8; 4] = [0x3C, 0x2B, 0x1A, 0xFF];
const OVERLAY: [u8; 4] = [0x50, 0x60, 0x70, 0xFF];
const WHITE: [u8; 4] = [0xF0, 0xF0, 0xF0, 0xFF];
const POPUP: [u8; 4] = [0xE0, 0xE0, 0x10, 0xFF];
const POPUP2: [u8; 4] = [0x10, 0xE0, 0xE0, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn ctl_ok(sess: &SessionProc, command: &str) -> String {
    let response = sess.ctl(command);
    assert!(
        response.starts_with("ok"),
        "ctl {command:?} failed: {response}"
    );
    response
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

fn assert_output(sess: &SessionProc, expected: &[u8], what: &str) {
    wait_quiet(sess, what);
    let (_, pixels) = sess.read_output().expect("output readable");
    assert_eq!(pixels, expected, "{what}");
}

#[allow(clippy::too_many_arguments)]
fn map_layer(
    client: &mut SurfaceClient,
    label: usize,
    layer: FixtureLayer,
    anchor: u32,
    width: u32,
    height: u32,
    zone: i32,
    kb: u32,
    color: [u8; 4],
    buf_w: u32,
    buf_h: u32,
) -> Result<(u32, u32), String> {
    client.create_layer_surface(label, layer, "pikes.layer.popup")?;
    client.layer_set_anchor(label, anchor)?;
    client.layer_set_size(label, width, height)?;
    client.layer_set_exclusive_zone(label, zone)?;
    client.layer_set_keyboard_interactivity(label, kb)?;
    client.commit_empty(label)?;
    client.wait_layer_configure(label, 1, T)?;
    let configure = client
        .layer_configures(label)
        .last()
        .copied()
        .ok_or_else(|| "missing layer configure".to_string())?;
    client.ack_layer_configure(label, configure.0)?;
    client.commit_solid(label, color, buf_w, buf_h)?;
    Ok((configure.1, configure.2))
}

fn open_layer_popup(
    client: &mut SurfaceClient,
    layer_label: usize,
    popup_label: usize,
    spec: &PositionerSpec,
) -> Result<(i32, i32, i32, i32), String> {
    let positioner = client.create_positioner(spec);
    client.create_layer_popup(layer_label, popup_label, &positioner)?;
    client.commit_empty(popup_label)?;
    client.wait_popup_configure(popup_label, 1, T)?;
    client.wait_configure(popup_label, 1, T)?;
    let configure = *client
        .popup_configures(popup_label)
        .last()
        .ok_or_else(|| "missing popup configure".to_string())?;
    client.ack_latest_configure(popup_label)?;
    Ok(configure)
}

fn open_popup(
    client: &mut SurfaceClient,
    popup_label: usize,
    parent_label: usize,
    spec: &PositionerSpec,
) -> Result<(i32, i32, i32, i32), String> {
    let positioner = client.create_positioner(spec);
    client.create_popup(popup_label, parent_label, &positioner)?;
    client.commit_empty(popup_label)?;
    client.wait_popup_configure(popup_label, 1, T)?;
    client.wait_configure(popup_label, 1, T)?;
    let configure = *client
        .popup_configures(popup_label)
        .last()
        .ok_or_else(|| "missing popup configure".to_string())?;
    client.ack_latest_configure(popup_label)?;
    Ok(configure)
}

fn last_press_serial(client: &SurfaceClient) -> u32 {
    client
        .pointer_buttons()
        .iter()
        .rev()
        .find(|(_, button, pressed)| *button == BTN_LEFT && *pressed)
        .map(|(serial, _, _)| *serial)
        .expect("pressed pointer button serial")
}

fn last_key_serial(client: &SurfaceClient, key: u32, pressed: bool) -> u32 {
    client
        .keyboard_keys()
        .iter()
        .rev()
        .find(|(_, k, down)| *k == key && *down == pressed)
        .map(|(serial, _, _)| *serial)
        .expect("keyboard serial")
}

fn click_at(sess: &SessionProc, client: &mut SurfaceClient, x: i32, y: i32) -> u32 {
    let before = client.pointer_buttons().len();
    ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
    client.pump(Duration::from_millis(10)).expect("pump");
    ctl_ok(
        sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    client
        .wait_until(
            |s| s.pointer_buttons.len() > before,
            T,
            "fresh pointer button serial",
        )
        .expect("fresh button");
    last_press_serial(client)
}

fn launch_unmanaged(with_seat: bool) -> (SessionProc, SurfaceClient) {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let client = SurfaceClient::connect(&sess.socket_path, with_seat).expect("connect client");
    (sess, client)
}

#[test]
fn layer_popup_initial_commit_defers_until_parent_layer_maps() {
    let (mut sess, mut client) = launch_unmanaged(false);
    client
        .create_layer_surface(10, FixtureLayer::Top, "pikes.layer.deferred")
        .expect("layer surface");
    client.layer_set_anchor(10, ANCHOR_TOP_LEFT).unwrap();
    client.layer_set_size(10, 160, 40).unwrap();
    client.layer_set_exclusive_zone(10, -1).unwrap();
    client.layer_set_keyboard_interactivity(10, 0).unwrap();
    client.commit_empty(10).expect("layer initial");
    client
        .wait_layer_configure(10, 1, T)
        .expect("layer configure");
    let cfg = *client.layer_configures(10).last().unwrap();
    client.ack_layer_configure(10, cfg.0).unwrap();
    wait_quiet(&sess, "unmapped layer configured");

    let spec = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 10,
        anchor_y: 10,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let positioner = client.create_positioner(&spec);
    client
        .create_layer_popup(10, 11, &positioner)
        .expect("deferred popup");
    client.commit_empty(11).expect("deferred popup commit");
    client.pump(Duration::from_millis(20)).expect("pump");
    assert!(
        client.popup_configures(11).is_empty(),
        "popup configure must wait until the layer parent maps"
    );

    client.commit_solid(10, PANEL, 160, 40).expect("layer map");
    client
        .wait_popup_configure(11, 1, T)
        .expect("deferred popup configure");
    client
        .wait_configure(11, 1, T)
        .expect("deferred popup xdg configure");
    let popup_cfg = *client.popup_configures(11).last().unwrap();
    assert_eq!(popup_cfg, (20, 20, 40, 30));
    client.ack_latest_configure(11).expect("popup ack");
    client
        .commit_solid(11, POPUP, 40, 30)
        .expect("deferred popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 160, 40, PANEL),
            OracleLayer::solid(20, 20, 40, 30, POPUP),
        ]),
        "deferred layer popup scene",
    );
    sess.quit();
}

#[test]
fn layer_popup_lifecycle_configure_constraint_stacking_and_unmap() {
    let (mut sess, mut client) = launch_unmanaged(false);

    client
        .create_toplevel(1, "pikes.layer.popup.win")
        .expect("create regular");
    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("configure");
    client.ack_latest_configure(1).expect("ack");
    client.commit_solid(1, RED, 100, 80).expect("regular map");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "regular mapped",
    );

    let (w, h) = map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_SIDES,
        0,
        24,
        24,
        0,
        PANEL,
        320,
        24,
    )
    .expect("panel A");
    assert_eq!((w, h), (320, 24));
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(0, 0, 320, 24, PANEL),
        ]),
        "panel A mapped",
    );
    let status = wait_quiet(&sess, "usable area");
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 216));

    // Layer popup constraint uses the output rect relative to the layer parent
    // (not the usable area): y=10 stays within output even though usable y=24.
    let spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 50,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 3,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &spec).expect("popup configure");
    assert_eq!(configure, (60, 10, 60, 40));
    client.commit_solid(11, POPUP, 60, 40).expect("popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(0, 0, 320, 24, PANEL),
            OracleLayer::solid(60, 10, 60, 40, POPUP),
        ]),
        "popup above parent and regular window",
    );

    // Same-layer later surface stacks above the earlier surface's popups.
    map_layer(
        &mut client,
        12,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        40,
        30,
        -1,
        0,
        PANEL_B,
        40,
        30,
    )
    .expect("panel B");
    client
        .layer_set_margin(12, 0, 0, 0, 70)
        .expect("panel B margin");
    client.commit_empty(12).expect("panel B state");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(0, 0, 320, 24, PANEL),
            OracleLayer::solid(60, 10, 60, 40, POPUP),
            OracleLayer::solid(70, 0, 40, 30, PANEL_B),
        ]),
        "same-layer later surface above popup",
    );

    // Overlay stacks above Top and its popups.
    map_layer(
        &mut client,
        13,
        FixtureLayer::Overlay,
        ANCHOR_TOP_LEFT,
        20,
        20,
        -1,
        0,
        OVERLAY,
        20,
        20,
    )
    .expect("overlay");
    client
        .layer_set_margin(13, 10, 0, 0, 60)
        .expect("overlay margin");
    client.commit_empty(13).expect("overlay state");
    let full = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(0, 0, 320, 24, PANEL),
        OracleLayer::solid(60, 10, 60, 40, POPUP),
        OracleLayer::solid(70, 0, 40, 30, PANEL_B),
        OracleLayer::solid(60, 10, 20, 20, OVERLAY),
    ]);
    wait_output(&sess, &full, "overlay above popup");

    // Unmapping the parent layer dismisses its popup and removes its scene.
    let done_before = client.popup_done_count(11);
    client.commit_null(10).expect("panel A unmap");
    client
        .wait_popup_done(11, done_before + 1, T)
        .expect("popup_done on parent unmap");
    let without_a = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(70, 0, 40, 30, PANEL_B),
        OracleLayer::solid(60, 10, 20, 20, OVERLAY),
    ]);
    wait_output(&sess, &without_a, "parent unmap removes popup scene");

    // Remapping the layer surface keeps the retained layer root usable for a
    // fresh popup.
    client.layer_set_anchor(10, ANCHOR_TOP_LEFT).unwrap();
    client.layer_set_size(10, 120, 30).unwrap();
    client.layer_set_exclusive_zone(10, -1).unwrap();
    client.layer_set_keyboard_interactivity(10, 0).unwrap();
    client.commit_empty(10).expect("panel A remap state");
    client
        .wait_layer_configure(10, 2, T)
        .expect("remap configure");
    let remap = *client.layer_configures(10).last().unwrap();
    client.ack_layer_configure(10, remap.0).unwrap();
    client
        .commit_solid(10, PANEL, 120, 30)
        .expect("panel A remap");
    let spec_b = PositionerSpec {
        width: 30,
        height: 20,
        anchor_x: 0,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let recfg = open_layer_popup(&mut client, 10, 14, &spec_b).expect("remap popup");
    assert_eq!(recfg, (10, 10, 30, 20));
    client
        .commit_solid(14, BLUE, 30, 20)
        .expect("remap popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(0, 0, 120, 30, PANEL),
            OracleLayer::solid(10, 10, 30, 20, BLUE),
            OracleLayer::solid(70, 0, 40, 30, PANEL_B),
            OracleLayer::solid(60, 10, 20, 20, OVERLAY),
        ]),
        "remapped layer and fresh popup",
    );
    let layout = parse_layer_layout(&sess.status()).expect("layer layout");
    assert_eq!(layout.len(), 3);
    assert!(layout.iter().any(|entry| entry.mapped && entry.layer == 2));
    sess.quit();
}

#[test]
fn layer_popup_pointer_routing_grab_capture_and_dismissal() {
    let (mut sess, mut client) = launch_unmanaged(true);
    map_toplevel_window(&mut client, 1, RED, 100, 80);

    let (_, _) = map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        200,
        50,
        -1,
        2,
        PANEL,
        200,
        50,
    )
    .expect("ondemand panel");
    let panel_id = client.surface_id(10).expect("panel id");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == panel_id && *x == 10.0 && *y == 10.0)
            },
            T,
            "pointer over layer parent",
        )
        .expect("pointer over layer parent");
    let grab_serial = click_at(&sess, &mut client, 10, 10);
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(panel_id),
            T,
            "on-demand layer keyboard focus",
        )
        .expect("layer focus");

    let spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 20,
        anchor_y: 20,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &spec).expect("popup configure");
    assert_eq!(configure, (30, 30, 60, 40));
    client.popup_grab(11, grab_serial).expect("grab before map");
    client.commit_solid(11, POPUP, 60, 40).expect("popup map");
    let popup_id = client.surface_id(11).expect("popup id");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(0, 0, 200, 50, PANEL),
            OracleLayer::solid(30, 30, 60, 40, POPUP),
        ]),
        "grabbing popup mapped",
    );
    // Grab captures pointer even outside the popup and takes keyboard focus.
    client
        .wait_until(
            |s| {
                s.keyboard_enters.last().copied() == Some(popup_id)
                    && s.pointer_enters
                        .last()
                        .is_some_and(|(id, _, _)| *id == popup_id)
            },
            T,
            "grab focus and capture",
        )
        .expect("grab focus");
    ctl_ok(&sess, "synthetic-pointer-move 40 40");
    client
        .wait_until(
            |s| s.pointer_motions.last() == Some(&(10.0, 10.0)),
            T,
            "popup-local pointer coordinates",
        )
        .expect("popup local pointer");
    // Outside click dismisses the grabbing popup and restores layer focus.
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client.pump(Duration::from_millis(10)).expect("pump");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_popup_done(11, 1, T)
        .expect("popup_done outside click");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == panel_id)
                    && s.keyboard_enters.last().copied() == Some(panel_id)
            },
            T,
            "focus restored to parent layer",
        )
        .expect("focus restored");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(0, 0, 200, 50, PANEL),
        ]),
        "popup dismissed scene",
    );

    // A non-grabbing layer popup routes pointer by hit-testing: over popup it
    // targets the popup with popup-local coordinates, outside it targets the
    // parent layer surface.
    let configure = open_layer_popup(&mut client, 10, 12, &spec).expect("popup 2");
    assert_eq!(configure, (30, 30, 60, 40));
    client
        .commit_solid(12, POPUP2, 60, 40)
        .expect("popup 2 map");
    let popup2_id = client.surface_id(12).expect("popup2 id");
    ctl_ok(&sess, "synthetic-pointer-move 40 40");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == popup2_id && *x == 10.0 && *y == 10.0)
            },
            T,
            "pointer over non-grabbing popup",
        )
        .expect("pointer over popup2");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == panel_id && *x == 10.0 && *y == 10.0)
            },
            T,
            "pointer back to parent",
        )
        .expect("pointer back to parent");

    // Escape dismisses a grabbing popup and restores parent layer focus.
    let grab_serial = click_at(&sess, &mut client, 10, 10);
    let configure = open_layer_popup(&mut client, 10, 13, &spec).expect("popup 3");
    assert_eq!(configure, (30, 30, 60, 40));
    client.popup_grab(13, grab_serial).expect("grab popup 3");
    client
        .commit_solid(13, YELLOW, 60, 40)
        .expect("popup 3 map");
    let popup3_id = client.surface_id(13).expect("popup3 id");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(popup3_id),
            T,
            "popup 3 keyboard focus",
        )
        .expect("popup3 focus");
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
    client.wait_popup_done(13, 1, T).expect("popup_done escape");
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(panel_id),
            T,
            "layer focus after escape",
        )
        .expect("layer focus restored");
    sess.quit();
}

fn map_toplevel_window(
    client: &mut SurfaceClient,
    label: usize,
    color: [u8; 4],
    width: u32,
    height: u32,
) {
    client
        .create_toplevel(label, "pikes.layer.popup.win")
        .expect("create toplevel");
    client.commit_empty(label).expect("initial commit");
    client.wait_configure(label, 1, T).expect("configure");
    client.ack_latest_configure(label).expect("ack");
    client
        .commit_solid(label, color, width, height)
        .expect("map toplevel");
}

#[test]
fn layer_popup_keyboard_focus_grab_wm_shortcuts_and_on_demand() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect wm client");
    map_toplevel_window(&mut client, 1, RED, 160, 120);
    let win_id = client.surface_id(1).expect("win id");
    sess.wait_status(
        |s| {
            s.get("wm_layout")
                .is_some_and(|v| v != "-" && !v.is_empty())
        },
        T,
        "wm window mapped",
    );

    map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        100,
        30,
        -1,
        0,
        PANEL,
        100,
        30,
    )
    .expect("layer keyboard-none");
    let panel_id = client.surface_id(10).expect("panel id");
    let grab_serial = click_at(&sess, &mut client, 10, 10);

    let spec = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 10,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &spec).expect("popup configure");
    assert_eq!(configure, (20, 10, 40, 30));
    client
        .popup_grab(11, grab_serial)
        .expect("layer serial grab");
    client.commit_solid(11, POPUP, 40, 30).expect("popup map");
    let popup_id = client.surface_id(11).expect("popup id");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(popup_id),
            T,
            "grabbing layer popup keyboard focus",
        )
        .expect("popup focus");

    // Keys and WM shortcuts are delivered to the grabbing layer popup; the WM
    // does not consume/switch workspaces while the layer popup owns focus.
    let keys_before = client.keyboard_keys().len();
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 2,
            T,
            "layer popup key delivery",
        )
        .expect("popup key delivery");
    ctl_ok(&sess, &format!("synthetic-modifiers {MOD_ALT} 0 0 0"));
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_2} pressed"));
    assert!(
        !press.contains("consumed"),
        "WM shortcut must not be consumed by grabbing layer popup: {press}"
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_2} released"));
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");
    assert_eq!(
        sess.status().get("workspace").map(String::as_str),
        Some("1")
    );

    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
    client
        .wait_popup_done(11, 1, T)
        .expect("popup escape dismissal");
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(win_id),
            T,
            "focus returns to toplevel",
        )
        .expect("focus returns");

    // With the popup gone, the WM shortcut works again.
    ctl_ok(&sess, &format!("synthetic-modifiers {MOD_ALT} 0 0 0"));
    let press = ctl_ok(&sess, &format!("synthetic-key {KEY_2} pressed"));
    assert!(press.contains("consumed"), "wm shortcut restored: {press}");
    ctl_ok(&sess, &format!("synthetic-key {KEY_2} released"));
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");
    sess.wait_status(
        |s| s.get("workspace").map(String::as_str) == Some("2"),
        T,
        "workspace switched",
    );
    ctl_ok(&sess, &format!("synthetic-modifiers {MOD_ALT} 0 0 0"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_1} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_1} released"));
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");
    sess.wait_status(
        |s| s.get("workspace").map(String::as_str) == Some("1"),
        T,
        "workspace 1 restored",
    );

    // On-demand layer-surface semantics remain: clicking the layer focuses it
    // and it keeps its keys; clicking the toplevel restores regular WM focus.
    map_layer(
        &mut client,
        12,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        80,
        40,
        -1,
        2,
        GREEN,
        80,
        40,
    )
    .expect("on-demand layer");
    client
        .layer_set_margin(12, 40, 0, 0, 240)
        .expect("on-demand margin");
    client.commit_empty(12).expect("on-demand state");
    wait_quiet(&sess, "on-demand state");
    let ondemand_id = client.surface_id(12).expect("on-demand id");
    ctl_ok(&sess, "synthetic-pointer-move 250 50");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == ondemand_id)
            },
            T,
            "pointer over on-demand layer",
        )
        .expect("on-demand pointer");
    let _ = click_at(&sess, &mut client, 250, 50);
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(ondemand_id),
            T,
            "on-demand keyboard focus",
        )
        .expect("on-demand focus");
    let key = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    assert!(
        !key.contains("consumed"),
        "on-demand layer receives keys: {key}"
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    let _ = panel_id;
    ctl_ok(&sess, "synthetic-pointer-move 10 200");
    client.pump(Duration::from_millis(10)).expect("pump");
    let _ = click_at(&sess, &mut client, 10, 200);
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(win_id),
            T,
            "toplevel focus restored after layer click",
        )
        .expect("toplevel focus restored");
    sess.quit();
}

fn expect_denied_grab(client: &mut SurfaceClient, popup: usize, serial: u32, what: &str) {
    let before = client.popup_done_count(popup);
    client.popup_grab(popup, serial).expect("send grab");
    client
        .wait_popup_done(popup, before + 1, T)
        .unwrap_or_else(|_| panic!("{what}: expected graceful popup_done"));
    client.pump(Duration::from_millis(10)).expect("pump denial");
    assert!(
        client.protocol_error().is_none(),
        "{what}: denied grab must not post protocol error: {:?}",
        client.protocol_error()
    );
}

fn expect_denied_grab_extra_seat(
    client: &mut SurfaceClient,
    popup: usize,
    serial: u32,
    what: &str,
) {
    let before = client.popup_done_count(popup);
    client
        .popup_grab_on_extra_seat(popup, serial)
        .expect("send extra-seat grab");
    client
        .wait_popup_done(popup, before + 1, T)
        .unwrap_or_else(|_| panic!("{what}: expected graceful popup_done"));
    client.pump(Duration::from_millis(10)).expect("pump denial");
    assert!(
        client.protocol_error().is_none(),
        "{what}: denied grab must not post protocol error: {:?}",
        client.protocol_error()
    );
}

#[test]
fn layer_popup_serial_authorization_rejects_wrong_owner_and_is_single_use() {
    let (mut sess, mut owner) = launch_unmanaged(true);
    map_toplevel_window(&mut owner, 1, RED, 60, 40);
    map_layer(
        &mut owner,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        120,
        50,
        -1,
        2,
        PANEL,
        120,
        50,
    )
    .expect("owner layer");
    let owner_panel = owner.surface_id(10).expect("owner panel id");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    owner
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == owner_panel)
            },
            T,
            "owner pointer",
        )
        .expect("owner pointer");
    let _ = click_at(&sess, &mut owner, 10, 10);
    owner
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(owner_panel),
            T,
            "owner keyboard focus",
        )
        .expect("owner focus");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    owner
        .wait_until(
            |s| {
                s.keyboard_keys
                    .last()
                    .is_some_and(|(_, key, pressed)| *key == KEY_A && *pressed)
            },
            T,
            "owner key press",
        )
        .expect("owner key press");
    let key_press_serial = last_key_serial(&owner, KEY_A, true);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    let spec = PositionerSpec::default();
    let positioner = owner.create_positioner(&spec);
    owner
        .create_layer_popup(10, 2, &positioner)
        .expect("owner popup");

    // Wrong client using owner's key-press serial is rejected and does not
    // consume the owner's grant.
    let mut wrong_client =
        SurfaceClient::connect(&sess.socket_path, true).expect("connect wrong client");
    map_toplevel_window(&mut wrong_client, 1, GREEN, 60, 40);
    map_layer(
        &mut wrong_client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        80,
        30,
        -1,
        0,
        BLUE,
        80,
        30,
    )
    .expect("wrong client layer");
    let positioner = wrong_client.create_positioner(&spec);
    wrong_client
        .create_layer_popup(10, 12, &positioner)
        .expect("wrong client popup");
    expect_denied_grab(
        &mut wrong_client,
        12,
        key_press_serial,
        "wrong client key-press serial",
    );
    wrong_client
        .commit_solid(1, GREEN, 60, 40)
        .expect("wrong client remains usable");
    assert!(wrong_client.protocol_error().is_none());
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("2"),
        T,
        "wrong client and owner both active after denial",
    );
    drop(wrong_client);
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("1"),
        T,
        "wrong client disconnected cleanly, owner remains",
    );

    // Owner's serial is still valid, then strictly single-use.
    owner.popup_grab(2, key_press_serial).expect("owner grab");
    owner.commit_empty(2).expect("owner popup initial commit");
    owner
        .wait_popup_configure(2, 1, T)
        .expect("owner popup configure");
    owner.wait_configure(2, 1, T).expect("owner xdg configure");
    owner.ack_latest_configure(2).expect("owner popup ack");
    owner
        .commit_solid(2, POPUP, 40, 30)
        .expect("owner popup map");
    let owner_popup = owner.surface_id(2).expect("owner popup id");
    owner
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(owner_popup),
            T,
            "owner popup keyboard focus",
        )
        .expect("owner popup focus");
    let positioner = owner.create_positioner(&spec);
    owner
        .create_layer_popup(10, 3, &positioner)
        .expect("owner popup 2");
    expect_denied_grab(
        &mut owner,
        3,
        key_press_serial,
        "owner reuse of consumed key-press serial",
    );
    assert_eq!(owner.popup_done_count(3), 1);
    assert!(owner.protocol_error().is_none());
    // The originally grabbing popup remains mapped; the denial only dismissed
    // the new popup.
    let expected = expected_scene(&[
        OracleLayer::solid(0, 0, 60, 40, RED),
        OracleLayer::solid(0, 0, 120, 50, PANEL),
        OracleLayer::solid(10, 10, 40, 30, POPUP),
    ]);
    assert_output(&sess, &expected, "owner first popup remains after denial");
    drop(owner);
    sess.quit();

    // Focus-enter, unpaired key-release and wrong-seat serials are all denied
    // gracefully.
    for (case, kind) in [
        ("focus-enter", 0u8),
        ("unpaired-key-release", 1u8),
        ("wrong-seat", 2u8),
    ] {
        let (mut sess, mut client) = launch_unmanaged(true);
        map_layer(
            &mut client,
            10,
            FixtureLayer::Top,
            ANCHOR_TOP_LEFT,
            120,
            50,
            -1,
            2,
            PANEL,
            120,
            50,
        )
        .expect("reject layer");
        let panel_id = client.surface_id(10).expect("reject panel id");
        ctl_ok(&sess, "synthetic-pointer-move 10 10");
        client.pump(Duration::from_millis(10)).expect("pump");
        let serial = match kind {
            0 => {
                client
                    .wait_until(|s| !s.pointer_enter_serials.is_empty(), T, "enter serial")
                    .expect("enter serial");
                *client.pointer_enter_serials().last().unwrap()
            }
            1 => {
                // Press while no keyboard focus exists, then focus the layer
                // and release: the release serial is delivered without a
                // matching press grant (unpaired).
                let press = ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
                assert!(!press.contains("consumed"), "unfocused press: {press}");
                let _ = click_at(&sess, &mut client, 10, 10);
                client
                    .wait_until(
                        |s| s.keyboard_enters.last().copied() == Some(panel_id),
                        T,
                        "keyboard focus",
                    )
                    .expect("keyboard focus");
                ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
                client
                    .wait_until(
                        |s| {
                            s.keyboard_keys
                                .last()
                                .is_some_and(|(_, key, down)| *key == KEY_A && !*down)
                        },
                        T,
                        "key release",
                    )
                    .expect("key release");
                last_key_serial(&client, KEY_A, false)
            }
            _ => {
                client.pump(Duration::from_millis(10)).expect("pump");
                let _ = click_at(&sess, &mut client, 10, 10);
                last_press_serial(&client)
            }
        };
        let positioner = client.create_positioner(&PositionerSpec::default());
        client
            .create_layer_popup(10, 12, &positioner)
            .expect("reject popup");
        if kind == 2 {
            expect_denied_grab_extra_seat(&mut client, 12, serial, case);
        } else {
            expect_denied_grab(&mut client, 12, serial, case);
        }
        client
            .commit_solid(10, PANEL, 120, 50)
            .expect("client remains usable after denial");
        assert!(client.protocol_error().is_none());
        drop(client);
        sess.quit();
    }

    // Same-client serial delivered to an unrelated layer root is rejected.
    let (mut sess, mut client) = launch_unmanaged(true);
    map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        80,
        40,
        -1,
        0,
        PANEL,
        80,
        40,
    )
    .expect("layer 1");
    map_layer(
        &mut client,
        20,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        60,
        30,
        -1,
        2,
        PANEL_B,
        60,
        30,
    )
    .expect("layer 2");
    client
        .layer_set_margin(20, 50, 0, 0, 0)
        .expect("layer 2 margin");
    client.commit_empty(20).expect("layer 2 state");
    wait_quiet(&sess, "layer 2 moved");
    let layer2_id = client.surface_id(20).expect("layer2 id");
    ctl_ok(&sess, "synthetic-pointer-move 10 60");
    client.pump(Duration::from_millis(10)).expect("pump");
    let unrelated_serial = click_at(&sess, &mut client, 10, 60);
    let positioner = client.create_positioner(&PositionerSpec::default());
    client
        .create_layer_popup(10, 11, &positioner)
        .expect("layer1 popup");
    let _ = layer2_id;
    expect_denied_grab(
        &mut client,
        11,
        unrelated_serial,
        "unrelated layer root serial",
    );
    client
        .commit_solid(10, PANEL, 80, 40)
        .expect("client remains usable after unrelated denial");
    assert!(client.protocol_error().is_none());
    drop(client);
    sess.quit();
}

#[test]
fn layer_popup_nested_tree_and_layer_destroy_retire_with_popup_done() {
    let (mut sess, mut client) = launch_unmanaged(false);
    map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        200,
        100,
        -1,
        0,
        PANEL,
        200,
        100,
    )
    .expect("layer panel");
    let parent_spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 20,
        anchor_y: 20,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &parent_spec).expect("parent popup");
    assert_eq!(configure, (30, 30, 60, 40));
    client
        .commit_solid(11, POPUP, 60, 40)
        .expect("parent popup map");

    let child_spec = PositionerSpec {
        width: 20,
        height: 20,
        anchor_x: 0,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let positioner = client.create_positioner(&child_spec);
    client
        .create_popup(12, 11, &positioner)
        .expect("nested popup");
    client.commit_empty(12).expect("nested initial");
    client
        .wait_popup_configure(12, 1, T)
        .expect("nested configure");
    client
        .wait_configure(12, 1, T)
        .expect("nested xdg configure");
    let child_cfg = *client.popup_configures(12).last().unwrap();
    assert_eq!(child_cfg, (10, 10, 20, 20));
    client.ack_latest_configure(12).expect("nested ack");
    client
        .commit_solid(12, BLUE, 20, 20)
        .expect("nested popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 200, 100, PANEL),
            OracleLayer::solid(30, 30, 60, 40, POPUP),
            OracleLayer::solid(40, 40, 20, 20, BLUE),
        ]),
        "nested popup stack",
    );

    // Destroying the layer-surface protocol object tears down the layer root
    // and its nested popup tree, sending popup_done in reverse creation order.
    client
        .destroy_layer_surface_object(10)
        .expect("destroy layer object");
    client
        .wait_popup_done(12, 1, T)
        .expect("child popup_done on layer destroy");
    client
        .wait_popup_done(11, 1, T)
        .expect("parent popup_done on layer destroy");
    wait_output(&sess, &expected_scene(&[]), "layer destroy clears scene");
    let status = wait_quiet(&sess, "layer destroy quiet");
    assert_eq!(parse_layer_layout(&status).unwrap().len(), 0);

    // Client disconnect and wl_surface destroy retire the layer root and
    // attached popups without leaving scene or layer-stack entries.
    let mut second = SurfaceClient::connect(&sess.socket_path, false).expect("second client");
    map_layer(
        &mut second,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        100,
        40,
        -1,
        0,
        PANEL,
        100,
        40,
    )
    .expect("disconnect layer");
    let spec = PositionerSpec {
        width: 30,
        height: 20,
        anchor_x: 10,
        anchor_y: 10,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let positioner = second.create_positioner(&spec);
    second
        .create_layer_popup(10, 11, &positioner)
        .expect("disconnect popup");
    second.commit_empty(11).expect("popup initial");
    second
        .wait_popup_configure(11, 1, T)
        .expect("popup configure");
    second
        .wait_configure(11, 1, T)
        .expect("popup xdg configure");
    second.ack_latest_configure(11).expect("popup ack");
    second.commit_solid(11, POPUP, 30, 20).expect("popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 40, PANEL),
            OracleLayer::solid(20, 20, 30, 20, POPUP),
        ]),
        "second client layer popup",
    );
    drop(second);
    wait_until(
        || parse_layer_layout(&sess.status()).is_ok_and(|layout| layout.is_empty()),
        T,
        "client disconnect clears layer stack",
    )
    .expect("layer stack cleared on disconnect");
    wait_output(&sess, &expected_scene(&[]), "disconnect clears scene");

    let mut third = SurfaceClient::connect(&sess.socket_path, false).expect("third client");
    map_layer(
        &mut third,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        100,
        40,
        -1,
        0,
        PANEL,
        100,
        40,
    )
    .expect("wl_surface destroy layer");
    let positioner = third.create_positioner(&spec);
    third
        .create_layer_popup(10, 11, &positioner)
        .expect("wl_surface destroy popup");
    third.commit_empty(11).expect("popup initial");
    third
        .wait_popup_configure(11, 1, T)
        .expect("popup configure");
    third.wait_configure(11, 1, T).expect("popup xdg configure");
    third.ack_latest_configure(11).expect("popup ack");
    third.commit_solid(11, POPUP, 30, 20).expect("popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 40, PANEL),
            OracleLayer::solid(20, 20, 30, 20, POPUP),
        ]),
        "third client layer popup",
    );
    third
        .destroy_wl_surface(10)
        .expect("destroy layer wl_surface");
    third
        .wait_popup_done(11, 1, T)
        .expect("popup_done on wl_surface destroy");
    wait_output(
        &sess,
        &expected_scene(&[]),
        "wl_surface destroy clears scene",
    );
    let status = wait_quiet(&sess, "wl_surface destroy quiet");
    assert!(parse_layer_layout(&status).unwrap().is_empty());
    sess.quit();
}

#[test]
fn layer_popup_lock_dismisses_rejects_commits_and_unlocks_clean() {
    let (mut sess, mut client) = launch_unmanaged(true);
    map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        200,
        50,
        -1,
        0,
        PANEL,
        200,
        50,
    )
    .expect("lock layer");
    let grab_serial = click_at(&sess, &mut client, 10, 10);
    let spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 20,
        anchor_y: 20,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &spec).expect("lock popup");
    assert_eq!(configure, (30, 30, 60, 40));
    client.popup_grab(11, grab_serial).expect("popup grab");
    client
        .commit_solid(11, POPUP, 60, 40)
        .expect("lock popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 200, 50, PANEL),
            OracleLayer::solid(30, 30, 60, 40, POPUP),
        ]),
        "layer popup before lock",
    );

    // A second client keeps its layer surface mapped for locked-time grab
    // rejection checks.
    let mut other = SurfaceClient::connect(&sess.socket_path, true).expect("other client");
    map_layer(
        &mut other,
        20,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        70,
        30,
        -1,
        0,
        GREEN,
        70,
        30,
    )
    .expect("other layer");

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").map(String::as_str) == Some("engaging"),
        T,
        "lock engaging",
    );
    client
        .wait_popup_done(11, 1, T)
        .expect("popup_done on lock engage");
    lock.get_lock_surface().expect("lock surface");
    let lock_cfg = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(lock_cfg.serial).expect("lock ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    let lock_scene = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    wait_output(&sess, &lock_scene, "locked scene");

    // Layer popup commit while locked is dismissed without publishing scene.
    let positioner = client.create_positioner(&spec);
    client
        .create_layer_popup(10, 12, &positioner)
        .expect("locked popup");
    client.commit_empty(12).expect("locked popup initial");
    client
        .wait_popup_done(12, 1, T)
        .expect("locked popup dismissed");
    client
        .commit_solid(12, BLUE, 60, 40)
        .expect("locked popup buffer");
    wait_output(&sess, &lock_scene, "locked scene stays clean");

    // Popup grab requests while locked are denied gracefully (dismissed with
    // popup_done, no protocol error, connection stays healthy and the first
    // client/layer is undisturbed).
    let positioner = other.create_positioner(&spec);
    other
        .create_layer_popup(20, 22, &positioner)
        .expect("other locked popup");
    expect_denied_grab(&mut other, 22, 0xDEAD_BEEF, "locked grab");
    other
        .commit_solid(20, GREEN, 70, 30)
        .expect("other layer stays usable while locked");
    assert!(other.protocol_error().is_none());
    drop(other);
    wait_until(
        || parse_layer_layout(&sess.status()).is_ok_and(|layout| layout.len() == 1),
        T,
        "other layer removed after disconnect",
    )
    .expect("other layer removed");

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").map(String::as_str) == Some("unlocked"),
        T,
        "unlocked",
    );
    let panel_only = expected_scene(&[OracleLayer::solid(0, 0, 200, 50, PANEL)]);
    wait_output(&sess, &panel_only, "unlock shows layer without stale popup");

    // The dismissed popup cannot be resurrected by a later buffer commit.
    client
        .commit_solid(11, POPUP, 60, 40)
        .expect("stale popup commit");
    assert_output(&sess, &panel_only, "stale popup absent after unlock");
    sess.quit();
}

#[test]
fn layer_popup_mixed_popup_subsurface_subtree_retires_cleanly() {
    let (mut sess, mut client) = launch_unmanaged(true);
    map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        240,
        160,
        -1,
        2,
        PANEL,
        240,
        160,
    )
    .expect("mixed layer");
    let parent_spec = PositionerSpec {
        width: 80,
        height: 60,
        anchor_x: 20,
        anchor_y: 20,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &parent_spec).expect("parent popup");
    assert_eq!(configure, (30, 30, 80, 60));
    client
        .commit_solid(11, POPUP, 80, 60)
        .expect("map parent popup");

    // Synchronized subsurface under the parent popup.
    client.create_subsurface(13, 11).expect("sync popup sub");
    client
        .subsurface_set_position(13, 10, 10)
        .expect("sync sub position");
    client
        .commit_solid(13, BLUE, 30, 20)
        .expect("sync sub commit");
    client.commit_empty(11).expect("flush sync popup sub");

    let child_spec = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 0,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_popup(&mut client, 12, 11, &child_spec).expect("nested popup");
    assert_eq!(configure, (10, 10, 40, 30));
    client
        .commit_solid(12, POPUP2, 40, 30)
        .expect("map nested popup");

    // Desynchronized subsurface under the nested popup.
    client.create_subsurface(14, 12).expect("desync popup sub");
    client.subsurface_set_sync(14, false).expect("desync sub");
    client
        .subsurface_set_position(14, 5, 5)
        .expect("desync sub position");
    client
        .commit_solid(14, YELLOW, 20, 15)
        .expect("desync sub commit");

    let expected = expected_scene(&[
        OracleLayer::solid(0, 0, 240, 160, PANEL),
        OracleLayer::solid(30, 30, 80, 60, POPUP),
        OracleLayer::solid(40, 40, 30, 20, BLUE).clipped(30, 30, 80, 60),
        OracleLayer::solid(40, 40, 40, 30, POPUP2),
        OracleLayer::solid(45, 45, 20, 15, YELLOW).clipped(40, 40, 40, 30),
    ]);
    wait_output(&sess, &expected, "mixed popup/subsurface scene");

    let popup_id = client.surface_id(12).expect("nested popup id");
    let sub_id = client.surface_id(14).expect("nested sub id");
    // Pointer hit-testing matches the rendered mixed scene: the nested popup
    // wins over the lower popup subsurface, then its own top subsurface wins.
    ctl_ok(&sess, "synthetic-pointer-move 42 42");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == popup_id && *x == 2.0 && *y == 2.0)
            },
            T,
            "pointer on visible nested popup",
        )
        .expect("pointer nested popup");
    ctl_ok(&sess, "synthetic-pointer-move 52 52");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == sub_id && *x == 7.0 && *y == 7.0)
            },
            T,
            "pointer on visible popup subsurface",
        )
        .expect("pointer popup subsurface");

    let popup_done_11 = client.popup_done_count(11);
    let popup_done_12 = client.popup_done_count(12);
    client.commit_null(10).expect("unmap mixed layer");
    client
        .wait_popup_done(12, popup_done_12 + 1, T)
        .expect("nested popup_done");
    client
        .wait_popup_done(11, popup_done_11 + 1, T)
        .expect("parent popup_done");
    client
        .wait_until(
            |s| s.pointer_leaves.last().copied() == Some(sub_id),
            T,
            "pointer leaves retired subsurface",
        )
        .expect("pointer leave retired subtree");
    assert_eq!(client.popup_done_count(11), popup_done_11 + 1);
    assert_eq!(client.popup_done_count(12), popup_done_12 + 1);
    assert_eq!(client.popup_done_count(13), 0);
    assert_eq!(client.popup_done_count(14), 0);
    wait_output(
        &sess,
        &expected_scene(&[]),
        "mixed subtree unmap clears scene",
    );
    let status = sess.wait_status(
        |s| {
            s.get("snapshots").map(String::as_str) == Some("0")
                && s.get("live_snapshot_bytes").map(String::as_str) == Some("0")
                && s.get("phase").map(String::as_str) == Some("running")
                && s.get("in_flight").map(String::as_str) == Some("0")
                && s.get("pending_callbacks").map(String::as_str) == Some("0")
        },
        T,
        "mixed subtree snapshots released",
    );
    assert_eq!(status["snapshots"], "0");
    assert_eq!(status["live_snapshot_bytes"], "0");

    // Old popup and subsurface nodes are gone: later commits never resurrect
    // them or emit extra popup_done events.
    client
        .commit_solid(13, BLUE, 30, 20)
        .expect("old sync sub commit");
    client
        .commit_solid(14, YELLOW, 20, 15)
        .expect("old desync sub commit");
    client
        .commit_solid(11, POPUP, 80, 60)
        .expect("old parent popup commit");
    client
        .commit_solid(12, POPUP2, 40, 30)
        .expect("old nested popup commit");
    client
        .pump(Duration::from_millis(20))
        .expect("pump orphans");
    assert_eq!(client.popup_done_count(11), popup_done_11 + 1);
    assert_eq!(client.popup_done_count(12), popup_done_12 + 1);
    assert_output(&sess, &expected_scene(&[]), "orphan commits stay absent");

    // Remap the retained layer root and confirm a fresh popup works with no
    // orphan snapshots retained.
    client.layer_set_anchor(10, ANCHOR_TOP_LEFT).unwrap();
    client.layer_set_size(10, 120, 30).unwrap();
    client.layer_set_exclusive_zone(10, -1).unwrap();
    client.layer_set_keyboard_interactivity(10, 0).unwrap();
    client.commit_empty(10).expect("remap layer state");
    client
        .wait_layer_configure(10, 2, T)
        .expect("remap layer configure");
    let remap = *client.layer_configures(10).last().unwrap();
    client.ack_layer_configure(10, remap.0).unwrap();
    client
        .commit_solid(10, PANEL, 120, 30)
        .expect("remap layer");
    let fresh_spec = PositionerSpec {
        width: 30,
        height: 20,
        anchor_x: 0,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let recfg = open_layer_popup(&mut client, 10, 15, &fresh_spec).expect("fresh popup");
    assert_eq!(recfg, (10, 10, 30, 20));
    client
        .commit_solid(15, BLUE, 30, 20)
        .expect("fresh popup map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 120, 30, PANEL),
            OracleLayer::solid(10, 10, 30, 20, BLUE),
        ]),
        "remapped layer and fresh popup",
    );
    let status = sess.wait_status(
        |s| s.get("snapshots").map(String::as_str) == Some("2"),
        T,
        "remap snapshot count",
    );
    assert_eq!(status["snapshots"], "2");
    let expected_bytes = (120u64 * 30 + 30 * 20) * 4;
    assert_eq!(
        status["live_snapshot_bytes"],
        expected_bytes.to_string(),
        "no orphan snapshot bytes after mixed subtree retirement"
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn nested_layer_popup_inherits_output_constraint_and_toplevel_keeps_usable_area() {
    // Layer-rooted nested popup inherits the full-output constraint target.
    let (mut sess, mut client) = launch_unmanaged(false);
    client
        .create_layer_surface(10, FixtureLayer::Top, "pikes.layer.nested")
        .expect("nested layer");
    client.layer_set_anchor(10, ANCHOR_TOP_SIDES).unwrap();
    client.layer_set_size(10, 0, 24).unwrap();
    client.layer_set_exclusive_zone(10, 24).unwrap();
    client.layer_set_keyboard_interactivity(10, 0).unwrap();
    client.commit_empty(10).expect("layer initial");
    client
        .wait_layer_configure(10, 1, T)
        .expect("layer configure");
    let cfg = *client.layer_configures(10).last().unwrap();
    client.ack_layer_configure(10, cfg.0).unwrap();
    client.commit_solid(10, PANEL, 320, 24).expect("map layer");
    wait_quiet(&sess, "nested usable area");
    let status = sess.status();
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 216));

    let parent_spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 50,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 3,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &parent_spec).expect("layer parent");
    assert_eq!(configure, (60, 10, 60, 40));
    client
        .commit_solid(11, POPUP, 60, 40)
        .expect("layer parent map");
    let child_spec = PositionerSpec {
        width: 20,
        height: 20,
        anchor_x: 0,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 2,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_popup(&mut client, 12, 11, &child_spec).expect("nested layer child");
    assert_eq!(
        configure,
        (10, 10, 20, 20),
        "layer-rooted nested popup clamps to output, not usable area"
    );
    client
        .commit_solid(12, BLUE, 20, 20)
        .expect("nested layer child map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 320, 24, PANEL),
            OracleLayer::solid(60, 10, 60, 40, POPUP),
            OracleLayer::solid(70, 20, 20, 20, BLUE),
        ]),
        "layer-rooted nested popup scene",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();

    // Toplevel-rooted nested popup keeps the existing usable-area constraint.
    let (mut sess, mut client) = launch_unmanaged(false);
    client
        .create_layer_surface(10, FixtureLayer::Top, "pikes.toplevel.nested")
        .expect("toplevel nested layer");
    client.layer_set_anchor(10, ANCHOR_TOP_SIDES).unwrap();
    client.layer_set_size(10, 0, 24).unwrap();
    client.layer_set_exclusive_zone(10, 24).unwrap();
    client.layer_set_keyboard_interactivity(10, 0).unwrap();
    client.commit_empty(10).expect("top layer initial");
    client
        .wait_layer_configure(10, 1, T)
        .expect("top layer configure");
    let cfg = *client.layer_configures(10).last().unwrap();
    client.ack_layer_configure(10, cfg.0).unwrap();
    client
        .commit_solid(10, PANEL, 320, 24)
        .expect("map top layer");
    wait_quiet(&sess, "top layer usable area");
    assert_eq!(
        parse_usable_area(&sess.status()).unwrap(),
        (0, 24, 320, 216)
    );
    map_toplevel_window(&mut client, 1, RED, 100, 80);
    let toplevel_parent_spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 0,
        anchor_y: 0,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_popup(&mut client, 2, 1, &toplevel_parent_spec).expect("toplevel parent");
    assert_eq!(configure, (10, 10, 60, 40));
    client
        .commit_solid(2, GREEN, 60, 40)
        .expect("toplevel parent map");
    let configure = open_popup(&mut client, 3, 2, &child_spec).expect("nested toplevel child");
    assert_eq!(
        configure,
        (10, 14, 20, 20),
        "toplevel-rooted nested popup keeps usable-area clamp"
    );
    client
        .commit_solid(3, YELLOW, 20, 20)
        .expect("nested toplevel child map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 60, 40, GREEN),
            OracleLayer::solid(20, 24, 20, 20, YELLOW),
            OracleLayer::solid(0, 0, 320, 24, PANEL),
        ]),
        "toplevel-rooted nested popup scene",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn layer_and_pending_subsurface_depth_limits_are_enforced() {
    // Deep unparented popup chain attached via layer get_popup exceeds the
    // resulting subtree depth and is rejected.
    let (mut sess, mut client) = launch_unmanaged(false);
    map_layer(
        &mut client,
        1,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        120,
        40,
        -1,
        0,
        PANEL,
        120,
        40,
    )
    .expect("depth layer");
    let root_positioner = client.create_positioner(&PositionerSpec::default());
    client
        .create_unparented_popup(10, &root_positioner)
        .expect("deep unparented root");
    for (child, parent) in [(11, 10), (12, 11), (13, 12), (14, 13)] {
        let positioner = client.create_positioner(&PositionerSpec::default());
        client
            .create_popup(child, parent, &positioner)
            .expect("deep popup chain");
    }
    client
        .attach_popup_to_layer(1, 10)
        .expect("send deep attach");
    let (code, message) = client.wait_protocol_error(T).expect("deep attach error");
    assert_eq!(code, 0, "layer invalid_surface_state: {message}");
    assert!(
        message.contains("popup hierarchy depth limit reached"),
        "msg={message}"
    );
    drop(client);
    sess.quit();

    // A populated subtree within the depth bound attaches and maps normally.
    let (mut sess, mut client) = launch_unmanaged(false);
    map_layer(
        &mut client,
        1,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        120,
        40,
        -1,
        0,
        PANEL,
        120,
        40,
    )
    .expect("valid depth layer");
    let root_positioner = client.create_positioner(&PositionerSpec::default());
    client
        .create_unparented_popup(10, &root_positioner)
        .expect("valid unparented root");
    for (child, parent) in [(11, 10), (12, 11), (13, 12)] {
        let positioner = client.create_positioner(&PositionerSpec::default());
        client
            .create_popup(child, parent, &positioner)
            .expect("valid depth chain");
    }
    client
        .attach_popup_to_layer(1, 10)
        .expect("valid populated attach");
    client.commit_empty(10).expect("valid root initial");
    client
        .wait_popup_configure(10, 1, T)
        .expect("valid root configure");
    client
        .wait_configure(10, 1, T)
        .expect("valid root xdg configure");
    client.ack_latest_configure(10).expect("valid root ack");
    client
        .commit_solid(10, POPUP, 40, 30)
        .expect("valid root map");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 120, 40, PANEL),
            OracleLayer::solid(10, 10, 40, 30, POPUP),
        ]),
        "valid populated subtree mapped",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();

    // Deferred subsurface chain adopted when the parent acquires a toplevel
    // role keeps the valid depth prefix and drops the over-deep edge.
    let (mut sess, mut client) = launch_unmanaged(false);
    client.create_plain_surface(1).expect("pending parent");
    let mut parent = 1;
    for label in 2..=6 {
        client
            .create_plain_surface(label)
            .expect("pending child surface");
        client
            .assign_subsurface(label, parent)
            .expect("pending subsurface edge");
        parent = label;
    }
    client.request_xdg_surface(1).expect("pending xdg surface");
    client
        .request_toplevel(1, "pikes.pending.depth")
        .expect("pending toplevel role");
    client.commit_empty(1).expect("pending parent initial");
    client
        .wait_configure(1, 1, T)
        .expect("pending parent configure");
    client.ack_latest_configure(1).expect("pending parent ack");
    client
        .commit_solid(1, RED, 100, 80)
        .expect("pending parent map");
    let children = [
        (2, BLUE, 10, 10, 80, 70),
        (3, GREEN, 10, 10, 60, 50),
        (4, YELLOW, 10, 10, 40, 30),
        (5, WHITE, 10, 10, 20, 15),
        (6, OVERLAY, 0, 0, 30, 30),
    ];
    for (label, color, x, y, width, height) in children {
        client
            .subsurface_set_position(label, x, y)
            .expect("pending child position");
        client
            .commit_solid(label, color, width, height)
            .expect("pending child commit");
    }
    client
        .commit_empty(1)
        .expect("flush synchronized pending children");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 80, 70, BLUE).clipped(0, 0, 100, 80),
            OracleLayer::solid(20, 20, 60, 50, GREEN).clipped(10, 10, 80, 70),
            OracleLayer::solid(30, 30, 40, 30, YELLOW).clipped(20, 20, 60, 50),
            OracleLayer::solid(40, 40, 20, 15, WHITE).clipped(30, 30, 40, 30),
        ]),
        "pending depth prefix only",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn layer_popup_protocol_errors_rejected_without_panic() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    // Committing a popup with no parent assigned is xdg_surface.not_constructed.
    {
        let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect unparented");
        let positioner = bad.create_positioner(&PositionerSpec::default());
        bad.create_unparented_popup(1, &positioner)
            .expect("create unparented popup");
        bad.commit_empty(1).expect("commit unparented popup");
        let (code, message) = bad.wait_protocol_error(T).expect("unparented error");
        assert_eq!(code, 1, "xdg_surface.not_constructed: {message}");
        assert!(message.contains("xdg_popup has no parent"), "msg={message}");
        drop(bad);
    }
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("0"),
        T,
        "unparented client disconnected",
    );

    // get_popup on an already-parented popup is a layer-surface error.
    {
        let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect duplicate");
        bad.create_layer_surface(1, FixtureLayer::Top, "pikes.layer.popup")
            .expect("layer surface");
        bad.layer_set_anchor(1, ANCHOR_TOP_LEFT).unwrap();
        bad.layer_set_size(1, 120, 40).unwrap();
        let positioner = bad.create_positioner(&PositionerSpec::default());
        bad.create_layer_popup(1, 2, &positioner)
            .expect("first attach");
        bad.attach_popup_to_layer(1, 2).expect("second attach");
        let (code, message) = bad.wait_protocol_error(T).expect("duplicate attach");
        assert_eq!(
            code, 0,
            "zwlr_layer_surface_v1.invalid_surface_state: {message}"
        );
        assert!(message.contains("already has a parent"), "msg={message}");
        drop(bad);
    }
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("0"),
        T,
        "duplicate attach client disconnected",
    );

    // Destroying a non-topmost nested popup under a layer popup is rejected.
    {
        let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect order");
        bad.create_layer_surface(1, FixtureLayer::Top, "pikes.layer.popup")
            .expect("layer surface");
        bad.layer_set_anchor(1, ANCHOR_TOP_LEFT).unwrap();
        bad.layer_set_size(1, 200, 80).unwrap();
        bad.layer_set_exclusive_zone(1, -1).unwrap();
        bad.layer_set_keyboard_interactivity(1, 0).unwrap();
        bad.commit_empty(1).expect("layer initial");
        bad.wait_layer_configure(1, 1, T).expect("layer configure");
        let lcfg = *bad.layer_configures(1).last().unwrap();
        bad.ack_layer_configure(1, lcfg.0).unwrap();
        bad.commit_solid(1, PANEL, 200, 80).expect("layer map");
        let positioner = bad.create_positioner(&PositionerSpec::default());
        bad.create_layer_popup(1, 2, &positioner)
            .expect("parent popup");
        bad.commit_empty(2).expect("parent initial");
        bad.wait_popup_configure(2, 1, T).expect("parent configure");
        bad.wait_configure(2, 1, T).expect("parent xdg configure");
        bad.ack_latest_configure(2).expect("parent ack");
        bad.commit_solid(2, POPUP, 40, 30).expect("parent map");
        let positioner = bad.create_positioner(&PositionerSpec::default());
        bad.create_popup(3, 2, &positioner).expect("child popup");
        bad.commit_empty(3).expect("child initial");
        bad.wait_popup_configure(3, 1, T).expect("child configure");
        bad.wait_configure(3, 1, T).expect("child xdg configure");
        bad.ack_latest_configure(3).expect("child ack");
        bad.destroy_popup(2).expect("out-of-order destroy");
        let (code, message) = bad.wait_protocol_error(T).expect("topmost error");
        assert_eq!(code, 2, "xdg_wm_base.not_the_topmost_popup: {message}");
        assert!(message.contains("out of order"), "msg={message}");
        drop(bad);
    }
    sess.quit();
}

#[test]
fn layer_popup_hierarchy_limit_is_bounded() {
    let (mut sess, mut client) = launch_unmanaged(false);
    client
        .create_layer_surface(1, FixtureLayer::Top, "pikes.layer.limit")
        .expect("layer surface");
    let positioner = client.create_positioner(&PositionerSpec::default());
    // The layer root plus 63 popups fill MAX_HIERARCHY_NODES (64).
    for index in 0..63 {
        client
            .create_layer_popup(1, 100 + index, &positioner)
            .expect("bounded layer popup");
    }
    let _ = client.create_layer_popup(1, 200, &positioner);
    let (_, message) = client
        .wait_protocol_error(T)
        .expect("hierarchy limit error");
    assert!(
        message.contains("surface hierarchy limit reached"),
        "msg={message}"
    );
    sess.quit();
}

#[test]
fn layer_popup_worker_kill_recovery_restores_scene_and_connection() {
    let (mut sess, mut client) = launch_unmanaged(false);
    map_toplevel_window(&mut client, 1, RED, 100, 80);
    map_layer(
        &mut client,
        10,
        FixtureLayer::Top,
        ANCHOR_TOP_LEFT,
        200,
        50,
        -1,
        0,
        PANEL,
        200,
        50,
    )
    .expect("recover layer");
    let spec = PositionerSpec {
        width: 60,
        height: 40,
        anchor_x: 20,
        anchor_y: 20,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_layer_popup(&mut client, 10, 11, &spec).expect("recover popup");
    assert_eq!(configure, (30, 30, 60, 40));
    client
        .commit_solid(11, POPUP, 60, 40)
        .expect("recover popup map");
    let expected = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(0, 0, 200, 50, PANEL),
        OracleLayer::solid(30, 30, 60, 40, POPUP),
    ]);
    wait_output(&sess, &expected, "layer popup before kill");
    let status = sess.status();
    let connections = status["active_connection_ids"].clone();
    let accepted = status["accepted_connections"].clone();
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "layer popup restored");
    let status = sess.status();
    assert_eq!(status["active_connection_ids"], connections);
    assert_eq!(status["accepted_connections"], accepted);
    assert_ne!(sess.worker_pid(), pid0);

    client
        .commit_solid(11, YELLOW, 60, 40)
        .expect("popup update after recovery");
    let updated = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(0, 0, 200, 50, PANEL),
        OracleLayer::solid(30, 30, 60, 40, YELLOW),
    ]);
    sess.wait_output_raw(epoch0 + 1, &updated, T, "layer popup updated");
    assert_eq!(sess.status()["accepted_connections"], accepted);
    sess.quit();
}
