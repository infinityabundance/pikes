//! Reviewer P0/P1 surface hierarchy tests: xdg popups, wl_subsurfaces, xdg
//! window geometry and minimal compositor-owned xdg-decoration negotiation
//! through real Wayland SHM clients and an independent clipped/scrolled scene
//! oracle.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use common::surface::{expected_scene, pattern_pixels, OracleLayer, PositionerSpec, SurfaceClient};
use common::{
    expected_solid_scene_with_borders, parse_wm_layout, LockFixtureClient, SessionProc, SolidLayer,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BTN_LEFT: u32 = 272;
const KEY_A: u32 = 30;
const KEY_ESC: u32 = 1;
const MOD_ALT: u32 = 8;
const KEY_2: u32 = 3;
const KEY_1: u32 = 2;

const RED: [u8; 4] = [0x10, 0x20, 0xE0, 0xFF];
const BLUE: [u8; 4] = [0xE0, 0x20, 0x10, 0xFF];
const GREEN: [u8; 4] = [0x10, 0xC0, 0x20, 0xFF];
const YELLOW: [u8; 4] = [0x20, 0xD0, 0xD0, 0xFF];
const WHITE: [u8; 4] = [0xF0, 0xF0, 0xF0, 0xFF];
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

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    let response = ctl_ok(sess, &format!("synthetic-modifiers {depressed} 0 0 0"));
    assert!(response.contains("applied") || response.contains("no-focus"));
    std::thread::sleep(Duration::from_millis(2));
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(press.contains("consumed"), "press {press}");
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(release.contains("consumed"), "release {release}");
    let response = ctl_ok(sess, "synthetic-modifiers 0 0 0 0");
    assert!(response.contains("applied") || response.contains("no-focus"));
}

fn launch_unmanaged(with_seat: bool) -> (SessionProc, SurfaceClient) {
    let sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let client = SurfaceClient::connect(&sess.socket_path, with_seat).expect("connect client");
    (sess, client)
}

fn map_toplevel(
    client: &mut SurfaceClient,
    label: usize,
    color: [u8; 4],
    width: u32,
    height: u32,
) -> Result<(), String> {
    client.create_toplevel(label, "pikes.surface.test")?;
    client.commit_empty(label)?;
    client.wait_configure(label, 1, T)?;
    client.ack_latest_configure(label)?;
    client.commit_solid(label, color, width, height)
}

fn map_parent_with_subsurface(
    client: &mut SurfaceClient,
    parent: usize,
    child: usize,
    parent_color: [u8; 4],
    child_color: [u8; 4],
) -> Result<(u32, u32), String> {
    client.create_toplevel(parent, "pikes.removal.parent")?;
    client.commit_empty(parent)?;
    client.wait_configure(parent, 1, T)?;
    client.ack_latest_configure(parent)?;
    client.create_subsurface(child, parent)?;
    client.subsurface_set_position(child, 10, 10)?;
    client.commit_solid(child, child_color, 50, 40)?;
    client.commit_solid(parent, parent_color, 100, 80)?;
    Ok((client.surface_id(parent)?, client.surface_id(child)?))
}

fn open_popup(
    client: &mut SurfaceClient,
    label: usize,
    parent: usize,
    spec: &PositionerSpec,
) -> Result<(i32, i32, i32, i32), String> {
    let positioner = client.create_positioner(spec);
    client.create_popup(label, parent, &positioner)?;
    client.commit_empty(label)?;
    client.wait_popup_configure(label, 1, T)?;
    client.wait_configure(label, 1, T)?;
    let configure = *client
        .popup_configures(label)
        .last()
        .ok_or_else(|| "missing popup configure".to_string())?;
    client.ack_latest_configure(label)?;
    Ok(configure)
}

fn last_button_serial(client: &SurfaceClient) -> u32 {
    client
        .pointer_buttons()
        .iter()
        .rev()
        .find(|(_, button, pressed)| *button == BTN_LEFT && *pressed)
        .map(|(serial, _, _)| *serial)
        .expect("pressed pointer button serial")
}

fn click_for_serial(sess: &SessionProc, client: &mut SurfaceClient, x: i32, y: i32) -> u32 {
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
    last_button_serial(client)
}

#[test]
fn popup_anchor_gravity_constraints_and_offset_matrix() {
    let (mut sess, mut client) = launch_unmanaged(false);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map toplevel");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "toplevel mapped",
    );
    let base = PositionerSpec {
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
    type PopupCase<'a> = (&'a str, PositionerSpec, (i32, i32, i32, i32));
    let cases: Vec<PopupCase<'_>> = vec![
        ("bottom_right/bottom_right", base.clone(), (10, 10, 40, 30)),
        (
            "top_left/bottom_right",
            PositionerSpec {
                anchor_x: 20,
                anchor_y: 10,
                anchor: 5,
                gravity: 8,
                ..base.clone()
            },
            (20, 10, 40, 30),
        ),
        (
            "bottom_left/bottom_right",
            PositionerSpec {
                anchor_x: 30,
                anchor_y: 20,
                anchor_h: 5,
                anchor: 6,
                gravity: 8,
                ..base.clone()
            },
            (30, 25, 40, 30),
        ),
        (
            "negative without adjustment",
            PositionerSpec {
                anchor_x: 10,
                anchor_y: 10,
                anchor: 8,
                gravity: 5,
                ..base.clone()
            },
            (-20, -10, 40, 30),
        ),
        (
            "offset",
            PositionerSpec {
                anchor_x: 10,
                anchor_y: 10,
                offset_x: 3,
                offset_y: -4,
                ..base.clone()
            },
            (23, 16, 40, 30),
        ),
        (
            "flip_x_flip_y",
            PositionerSpec {
                anchor_x: 0,
                anchor_y: 0,
                anchor_w: 20,
                anchor_h: 10,
                anchor: 5,
                gravity: 5,
                adjustment: 4 | 8,
                ..base.clone()
            },
            (20, 10, 40, 30),
        ),
        (
            "slide_x_slide_y",
            PositionerSpec {
                anchor: 5,
                gravity: 5,
                adjustment: 1 | 2,
                ..base.clone()
            },
            (0, 0, 40, 30),
        ),
        (
            "resize_x_resize_y",
            PositionerSpec {
                width: 300,
                height: 200,
                anchor_x: 90,
                anchor_y: 70,
                anchor: 8,
                gravity: 8,
                adjustment: 16 | 32,
                ..base.clone()
            },
            (100, 80, 220, 160),
        ),
        (
            "anchor rect clamped to parent",
            PositionerSpec {
                width: 10,
                height: 10,
                anchor_x: 90,
                anchor_y: 70,
                anchor_w: 40,
                anchor_h: 40,
                anchor: 8,
                gravity: 8,
                ..base.clone()
            },
            (100, 80, 10, 10),
        ),
    ];
    for (index, (name, spec, expected)) in cases.iter().enumerate() {
        let label = 100 + index;
        let configure = open_popup(&mut client, label, 1, spec).expect(name);
        assert_eq!(configure, *expected, "case {name}");
        client.destroy_popup(label).expect("destroy popup");
        client.pump(Duration::from_millis(10)).expect("pump");
    }
    // Configure and popup_done handshake released no buffers on the configure
    // path; the toplevel remains mapped and the connection healthy.
    let _ = &mut sess;
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn window_geometry_offsets_hit_testing_and_clamping() {
    let (mut sess, mut client) = launch_unmanaged(true);
    client.create_toplevel(100, "pikes.geom").expect("create");
    client
        .set_window_geometry(100, 10, 8, 120, 80)
        .expect("set geometry");
    client.commit_empty(100).expect("initial commit");
    client.wait_configure(100, 1, T).expect("configure");
    client.ack_latest_configure(100).expect("ack");
    client
        .commit_pattern(100, 7, 140, 100)
        .expect("buffer commit");

    let pattern = pattern_pixels(7, 140, 100);
    let expected = expected_scene(&[OracleLayer::window(
        0,
        0,
        120,
        80,
        10,
        8,
        140,
        100,
        pattern.clone(),
    )]);
    wait_output(&sess, &expected, "window geometry offset");

    let surface_id = client.surface_id(100).expect("surface id");
    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    client
        .wait_until(
            |s| !s.pointer_enters.is_empty(),
            T,
            "pointer enter toplevel",
        )
        .expect("enter");
    assert_eq!(
        client.pointer_enters()[0],
        (surface_id, 15.0, 13.0),
        "surface-local pointer coordinates include window geometry origin"
    );
    // A point inside the buffer but in the shadow area outside the window
    // geometry is not interactive.
    ctl_ok(&sess, "synthetic-pointer-move 130 90");
    client
        .wait_until(|s| !s.pointer_leaves.is_empty(), T, "shadow leave")
        .expect("shadow leave");
    ctl_ok(&sess, "synthetic-pointer-move 119 79");
    client
        .wait_until(|s| s.pointer_enters.len() >= 2, T, "edge enter")
        .expect("edge enter");
    assert_eq!(client.pointer_enters()[1], (surface_id, 129.0, 87.0));
    ctl_ok(&sess, "synthetic-pointer-move 120 80");
    client
        .wait_until(|s| s.pointer_leaves.len() >= 2, T, "edge leave")
        .expect("edge leave");

    // Double-buffered geometry-only update.
    client
        .set_window_geometry(100, 20, 10, 100, 60)
        .expect("update geometry");
    client.commit_empty(100).expect("geometry commit");
    let expected = expected_scene(&[OracleLayer::window(
        0,
        0,
        100,
        60,
        20,
        10,
        140,
        100,
        pattern.clone(),
    )]);
    wait_output(&sess, &expected, "updated geometry");
    ctl_ok(&sess, "synthetic-pointer-move 99 59");
    client
        .wait_until(|s| s.pointer_enters.len() >= 3, T, "updated enter")
        .expect("updated enter");
    assert_eq!(client.pointer_enters()[2], (surface_id, 119.0, 69.0));
    ctl_ok(&sess, "synthetic-pointer-move 105 65");
    client
        .wait_until(|s| s.pointer_leaves.len() >= 3, T, "updated leave")
        .expect("updated leave");

    // Geometry extending outside the buffer clamps to the buffer bounds.
    client
        .set_window_geometry(100, 120, 80, 30, 30)
        .expect("clamped geometry");
    client.commit_empty(100).expect("clamped commit");
    let expected = expected_scene(&[OracleLayer::window(
        0, 0, 20, 20, 120, 80, 140, 100, pattern,
    )]);
    wait_output(&sess, &expected, "clamped geometry");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn wm_window_geometry_clamps_visible_input_region_and_preserves_origin() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    a.create_toplevel(1, "pikes.wm.geom.a").expect("create a");
    a.set_window_geometry(1, 10, 8, 300, 200)
        .expect("geometry a");
    a.commit_empty(1).expect("initial a");
    a.wait_configure(1, 1, T).expect("configure a");
    a.ack_latest_configure(1).expect("ack a");
    a.commit_pattern(1, 21, 320, 220).expect("map a");

    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    b.create_toplevel(1, "pikes.wm.geom.b").expect("create b");
    b.set_window_geometry(1, 12, 9, 120, 90)
        .expect("geometry b");
    b.commit_empty(1).expect("initial b");
    b.wait_configure(1, 1, T).expect("configure b");
    b.ack_latest_configure(1).expect("ack b");
    b.commit_pattern(1, 22, 160, 120).expect("map b");

    // Two tall tile halves: A tile 160x240, geometry 300x200 clamps visible
    // width to the tile; B tile at (160,0), geometry 120x90 stays within it.
    let expected = expected_scene(&[
        OracleLayer::window(
            0,
            0,
            160,
            200,
            10,
            8,
            320,
            220,
            pattern_pixels(21, 320, 220),
        ),
        OracleLayer::window(
            160,
            0,
            120,
            90,
            12,
            9,
            160,
            120,
            pattern_pixels(22, 160, 120),
        ),
    ]);
    wait_output(&sess, &expected, "wm geometry-clamped scene");
    let a_id = a.surface_id(1).expect("a surface id");
    let b_id = b.surface_id(1).expect("b surface id");

    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    a.wait_until(
        |s| {
            s.pointer_enters
                .last()
                .is_some_and(|(id, x, y)| *id == a_id && *x == 15.0 && *y == 13.0)
        },
        T,
        "a tile-clamped geometry origin",
    )
    .expect("a enter");

    ctl_ok(&sess, "synthetic-pointer-move 170 10");
    b.wait_until(
        |s| {
            s.pointer_enters
                .last()
                .is_some_and(|(id, x, y)| *id == b_id && *x == 22.0 && *y == 19.0)
        },
        T,
        "b geometry origin",
    )
    .expect("b enter");

    // Inside B's tile but outside its visible geometry width: not interactive.
    let b_leaves = b.pointer_leaves().len();
    ctl_ok(&sess, "synthetic-pointer-move 300 10");
    b.wait_until(
        |s| s.pointer_leaves.len() > b_leaves,
        T,
        "b visible width boundary leave",
    )
    .expect("b width leave");
    assert_eq!(sess.status()["pointer_focus"], "-");

    // Inside A's tile but outside its visible geometry height: not interactive.
    let a_enters = a.pointer_enters().len();
    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    a.wait_until(|s| s.pointer_enters.len() > a_enters, T, "a re-enter")
        .expect("a re-enter");
    let a_leaves = a.pointer_leaves().len();
    ctl_ok(&sess, "synthetic-pointer-move 5 205");
    a.wait_until(
        |s| s.pointer_leaves.len() > a_leaves,
        T,
        "a visible height boundary leave",
    )
    .expect("a height leave");
    assert_eq!(sess.status()["pointer_focus"], "-");
    assert!(a.protocol_error().is_none());
    assert!(b.protocol_error().is_none());
    sess.quit();
}

#[test]
fn popup_window_geometry_origin_and_parent_offset_hit_testing() {
    let (mut sess, mut client) = launch_unmanaged(true);
    client
        .create_toplevel(1, "pikes.popup.geom")
        .expect("create");
    client
        .set_window_geometry(1, 10, 8, 100, 80)
        .expect("parent geometry");
    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("configure");
    client.ack_latest_configure(1).expect("ack");
    client.commit_solid(1, RED, 140, 100).expect("parent frame");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "offset parent",
    );
    let parent_id = client.surface_id(1).expect("parent id");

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
    let configure = open_popup(&mut client, 2, 1, &spec).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client
        .set_window_geometry(2, 5, 4, 30, 20)
        .expect("popup geometry");
    client.commit_solid(2, BLUE, 40, 30).expect("popup frame");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(20, 20, 30, 20, BLUE),
        ]),
        "popup geometry-clamped scene",
    );
    let popup_id = client.surface_id(2).expect("popup id");

    ctl_ok(&sess, "synthetic-pointer-move 25 25");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == popup_id && *x == 10.0 && *y == 9.0)
            },
            T,
            "popup surface-local origin",
        )
        .expect("popup enter");

    // Buffer shadow outside popup window geometry falls through to the offset
    // parent, whose own local coordinates include its geometry origin.
    ctl_ok(&sess, "synthetic-pointer-move 55 25");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == parent_id && *x == 65.0 && *y == 33.0)
            },
            T,
            "popup shadow falls through to parent",
        )
        .expect("parent enter");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn subsurface_under_offset_parent_keeps_buffer_local_coordinates() {
    let (mut sess, mut client) = launch_unmanaged(true);
    client
        .create_toplevel(1, "pikes.sub.offset")
        .expect("create");
    client
        .set_window_geometry(1, 10, 8, 80, 60)
        .expect("parent geometry");
    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("configure");
    client.ack_latest_configure(1).expect("ack");
    client.commit_solid(1, RED, 100, 80).expect("parent frame");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 80, 60, RED)]),
        "offset parent",
    );
    let parent_id = client.surface_id(1).expect("parent id");

    client.create_subsurface(2, 1).expect("subsurface");
    client
        .subsurface_set_position(2, 5, 5)
        .expect("subsurface position");
    client.commit_solid(2, BLUE, 20, 15).expect("child frame");
    client.commit_empty(1).expect("parent commit");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 80, 60, RED),
            OracleLayer::solid(-5, -3, 20, 15, BLUE).clipped(0, 0, 80, 60),
        ]),
        "offset parent with clipped subsurface",
    );
    let child_id = client.surface_id(2).expect("child id");

    // Child buffer origin is parent buffer origin (-10,-8) plus (5,5). The
    // clipped visible region starts at (0,0) but keeps the shifted origin so
    // output (10,10) is child-local (15,13).
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == child_id && *x == 15.0 && *y == 13.0)
            },
            T,
            "offset parent subsurface local coordinates",
        )
        .expect("child enter");

    // Half-open clip boundary (15,12) leaves the child and hits the parent,
    // which reports its own window-geometry-origin local coordinates.
    ctl_ok(&sess, "synthetic-pointer-move 15 12");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, x, y)| *id == parent_id && *x == 25.0 && *y == 20.0)
            },
            T,
            "clip boundary to offset parent",
        )
        .expect("parent enter at clip boundary");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn popup_unconfigured_buffer_and_invalid_geometry_are_rejected() {
    let (mut sess, mut good) = launch_unmanaged(false);
    map_toplevel(&mut good, 1, RED, 100, 80).expect("map good");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "good toplevel",
    );

    // Popup buffer committed without acknowledging the popup/xdg configure.
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect popup");
    map_toplevel(&mut client, 10, BLUE, 80, 60).expect("map parent");
    let spec = PositionerSpec::default();
    let positioner = client.create_positioner(&spec);
    client
        .create_popup(11, 10, &positioner)
        .expect("create popup");
    client.commit_empty(11).expect("popup initial commit");
    client
        .wait_popup_configure(11, 1, T)
        .expect("popup configure");
    client.wait_configure(11, 1, T).expect("xdg configure");
    client
        .commit_solid(11, GREEN, 40, 30)
        .expect("unacked commit");
    let (code, message) = client
        .wait_protocol_error(T)
        .expect("unconfigured_buffer error");
    assert_eq!(code, 3, "xdg_surface.unconfigured_buffer: {message}");

    // Window geometry that clamps to an empty rectangle raises invalid_size on
    // the committing client only.
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect geom");
    map_toplevel(&mut client, 20, BLUE, 100, 80).expect("map geom parent");
    client
        .set_window_geometry(20, 300, 300, 10, 10)
        .expect("outside geometry");
    client.commit_empty(20).expect("geometry commit");
    let (code, message) = client.wait_protocol_error(T).expect("invalid_size error");
    assert_eq!(code, 5, "xdg_surface.invalid_size: {message}");

    // Zero geometry size fails at request time.
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect zero");
    client.create_toplevel(30, "pikes.zero").expect("create");
    client.commit_empty(30).expect("initial commit");
    client.wait_configure(30, 1, T).expect("configure");
    client.ack_latest_configure(30).expect("ack");
    client.commit_solid(30, BLUE, 50, 40).expect("map");
    client
        .set_window_geometry(30, 0, 0, 0, 10)
        .expect("zero width");
    let (code, message) = client.wait_protocol_error(T).expect("zero error");
    assert_eq!(code, 5, "xdg_surface.invalid_size: {message}");

    // The healthy client was never disconnected and still renders.
    let st = sess.wait_status(
        |s| s.get("active_connections").is_some_and(|v| v == "1"),
        T,
        "only good client remains",
    );
    assert_eq!(st["active_connections"], "1");
    good.commit_solid(1, RED, 100, 80).expect("good commit");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "good continues",
    );
    sess.quit();
}

#[test]
fn popup_grab_captures_input_and_dismisses_on_outside_click_escape_and_parent_unmap() {
    let (mut sess, mut client) = launch_unmanaged(true);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map toplevel");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "toplevel",
    );
    let toplevel_id = client.surface_id(1).expect("toplevel id");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    client
        .wait_until(|s| !s.pointer_enters.is_empty(), T, "pointer over toplevel")
        .expect("enter toplevel");
    assert_eq!(client.pointer_enters()[0].0, toplevel_id);
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_until(
            |s| !s.pointer_buttons.is_empty(),
            T,
            "button press delivered",
        )
        .expect("button");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    let serial = last_button_serial(&client);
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
    ctl_ok(&sess, "synthetic-pointer-move 25 25");
    client.pump(Duration::from_millis(10)).expect("pump");
    let configure = open_popup(&mut client, 2, 1, &spec).expect("open popup");
    assert_eq!(configure, (20, 20, 40, 30));
    let popup_id = client.surface_id(2).expect("popup id");
    client.popup_grab(2, serial).expect("grab popup before map");
    client.commit_solid(2, BLUE, 40, 30).expect("map popup");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(20, 20, 40, 30, BLUE),
        ]),
        "popup mapped",
    );
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == popup_id)
            },
            T,
            "pointer over popup",
        )
        .expect("enter popup");
    assert_eq!(
        *client.pointer_enters().last().unwrap(),
        (popup_id, 5.0, 5.0)
    );
    // The topmost grabbing popup takes keyboard focus; the toplevel loses it.
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(popup_id),
            T,
            "popup keyboard focus",
        )
        .expect("popup keyboard focus");
    assert!(client.keyboard_leaves().contains(&toplevel_id));
    assert_eq!(client.keyboard_repeat(), Some((40, 250)));
    ctl_ok(&sess, "synthetic-modifiers 1 0 0 0");
    client
        .wait_until(
            |s| {
                s.keyboard_modifiers
                    .last()
                    .is_some_and(|(_, mods)| *mods == 1)
            },
            T,
            "popup modifiers focus",
        )
        .expect("popup modifiers");
    ctl_ok(&sess, "synthetic-modifiers 0 0 0 0");
    ctl_ok(&sess, "synthetic-key 30 pressed");
    client
        .wait_until(
            |s| {
                s.keyboard_keys.contains(&(
                    s.keyboard_keys.last().map(|k| k.0).unwrap_or(0),
                    30,
                    true,
                ))
            },
            T,
            "popup key focus",
        )
        .expect("popup key");
    // Pointer grab captures motion outside the popup rectangle.
    let enters_before = client.pointer_enters().len();
    let leaves_before = client.pointer_leaves().len();
    let motions_before = client.pointer_motions().len();
    ctl_ok(&sess, "synthetic-pointer-move 200 200");
    client
        .wait_until(
            |s| {
                s.pointer_motions.len() > motions_before
                    && s.pointer_motions.last() == Some(&(180.0, 180.0))
            },
            T,
            "captured motion outside popup",
        )
        .expect("motion");
    assert_eq!(client.pointer_enters().len(), enters_before);
    assert_eq!(client.pointer_leaves().len(), leaves_before);
    assert_eq!(
        client.pointer_enters().last().map(|(id, _, _)| *id),
        Some(popup_id)
    );

    // Outside click dismisses the popup with popup_done and restores input.
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    client
        .wait_popup_done(2, 1, T)
        .expect("popup_done outside click");
    client
        .wait_until(|s| s.pointer_leaves.contains(&popup_id), T, "popup leave")
        .expect("leave popup");
    // Dismissal restores keyboard focus to the parent toplevel with an enter
    // that carries the physically held key, then delivers the release there.
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(toplevel_id),
            T,
            "toplevel focus restored",
        )
        .expect("focus restored");
    let keys = client
        .keyboard_enter_keys()
        .iter()
        .rev()
        .find(|(id, _)| *id == toplevel_id)
        .map(|(_, keys)| keys.clone())
        .expect("toplevel enter keys");
    assert!(
        keys.as_chunks::<4>()
            .0
            .iter()
            .any(|k| *k == 30u32.to_ne_bytes()),
        "held key missing from restored enter keys: {keys:?}"
    );
    ctl_ok(&sess, "synthetic-key 30 released");
    client
        .wait_until(
            |s| {
                s.keyboard_keys
                    .last()
                    .is_some_and(|(_, key, pressed)| *key == 30 && !*pressed)
            },
            T,
            "key release delivered to toplevel",
        )
        .expect("key release");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "popup dismissed",
    );

    // Escape dismisses a fresh grabbed popup (a grab serial is single-use).
    let serial = click_for_serial(&sess, &mut client, 25, 25);
    let configure = open_popup(&mut client, 3, 1, &spec).expect("open popup 2");
    assert_eq!(configure, (20, 20, 40, 30));
    let popup3_id = client.surface_id(3).expect("popup 3 id");
    client.popup_grab(3, serial).expect("grab popup 2");
    client.commit_solid(3, BLUE, 40, 30).expect("map popup 2");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == popup3_id)
            },
            T,
            "enter popup 2",
        )
        .expect("enter popup 2");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(popup3_id),
            T,
            "keyboard focus popup 2",
        )
        .expect("keyboard focus popup 2");
    assert_eq!(
        *client.pointer_enters().last().unwrap(),
        (popup3_id, 5.0, 5.0)
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
    client.wait_popup_done(3, 1, T).expect("popup_done escape");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(toplevel_id),
            T,
            "toplevel focus restored after escape",
        )
        .expect("focus restored after escape");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "popup dismissed by escape",
    );

    // Parent unmap retires dependent surfaces with popup_done.
    let serial = click_for_serial(&sess, &mut client, 25, 25);
    let configure = open_popup(&mut client, 4, 1, &spec).expect("open popup 3");
    assert_eq!(configure, (20, 20, 40, 30));
    let popup4_id = client.surface_id(4).expect("popup 4 id");
    client.popup_grab(4, serial).expect("grab popup 3");
    client.commit_solid(4, BLUE, 40, 30).expect("map popup 3");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == popup4_id)
            },
            T,
            "enter popup 3",
        )
        .expect("enter popup 3");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(popup4_id),
            T,
            "keyboard focus popup 3",
        )
        .expect("keyboard focus popup 3");
    client.commit_null(1).expect("unmap parent");
    client
        .wait_popup_done(4, 1, T)
        .expect("popup_done parent unmap");
    wait_output(&sess, &expected_scene(&[]), "parent unmap retires popup");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

fn grab_spec() -> PositionerSpec {
    PositionerSpec {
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
    }
}

fn last_key_press_serial(client: &SurfaceClient, key: u32) -> u32 {
    client
        .keyboard_keys()
        .iter()
        .rev()
        .find(|(_, k, pressed)| *k == key && *pressed)
        .map(|(serial, _, _)| *serial)
        .expect("pressed keyboard serial")
}

fn last_key_release_serial(client: &SurfaceClient, key: u32) -> u32 {
    client
        .keyboard_keys()
        .iter()
        .rev()
        .find(|(_, k, pressed)| *k == key && !*pressed)
        .map(|(serial, _, _)| *serial)
        .expect("released keyboard serial")
}

fn expect_denied_grab(client: &mut SurfaceClient, label: usize, serial: u32, what: &str) {
    let before = client.popup_done_count(label);
    client.popup_grab(label, serial).expect("send grab");
    client
        .wait_popup_done(label, before + 1, T)
        .unwrap_or_else(|_| panic!("{what}: expected graceful popup_done"));
    client.pump(Duration::from_millis(10)).expect("pump denial");
    assert!(
        client.protocol_error().is_none(),
        "{what}: denied grab must not post protocol error: {:?}",
        client.protocol_error()
    );
}

#[test]
fn popup_grab_serial_provenance_relation_lock_and_recovery() {
    let spec = grab_spec();
    // Genuine keyboard user-action serial authorizes a popup grab and survives
    // presentation-worker replacement (authority-owned input state).
    let (mut sess, mut client) = launch_unmanaged(true);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map parent");
    let parent_id = client.surface_id(1).expect("parent id");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(parent_id),
            T,
            "keyboard focus parent",
        )
        .expect("parent focus");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    client
        .wait_until(
            |s| {
                s.keyboard_keys
                    .last()
                    .is_some_and(|(_, k, pressed)| *k == KEY_A && *pressed)
            },
            T,
            "keyboard press",
        )
        .expect("key press");
    let key_serial = last_key_press_serial(&client, KEY_A);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    wait_quiet(&sess, "recovered parent");
    let _ = open_popup(&mut client, 2, 1, &spec).expect("popup after recovery");
    client
        .popup_grab(2, key_serial)
        .expect("keyboard user serial accepted after worker recovery");
    let popup_id = client.surface_id(2).expect("popup id");
    client.commit_solid(2, BLUE, 40, 30).expect("map popup");
    client
        .wait_until(
            |s| s.keyboard_enters.last().copied() == Some(popup_id),
            T,
            "popup focus after recovery",
        )
        .expect("popup focus");
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
    client.wait_popup_done(2, 1, T).expect("popup dismissed");
    sess.quit();

    // Focus-enter notification serials (keyboard and pointer enter) are never
    // user-action grants and cannot authorize a grab.
    let (mut sess, mut a) = launch_unmanaged(true);
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map focus parent");
    let a_id = a.surface_id(1).expect("a id");
    a.wait_until(
        |s| s.keyboard_enter_serials.last().is_some() && s.keyboard_enters.last() == Some(&a_id),
        T,
        "keyboard enter serial",
    )
    .expect("keyboard enter serial");
    let kb_enter = *a.keyboard_enter_serials().last().expect("keyboard enter");
    let _ = open_popup(&mut a, 2, 1, &spec).expect("keyboard enter popup");
    expect_denied_grab(&mut a, 2, kb_enter, "keyboard focus-enter serial");
    a.commit_solid(1, GREEN, 100, 80)
        .expect("A remains usable after denied grab");
    assert!(a.protocol_error().is_none());
    drop(a);
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect pointer enter");
    map_toplevel(&mut b, 11, BLUE, 100, 80).expect("map pointer parent");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    b.wait_until(
        |s| s.pointer_enter_serials.last().is_some(),
        T,
        "pointer enter serial",
    )
    .expect("pointer enter serial");
    let ptr_enter = *b.pointer_enter_serials().last().expect("pointer enter");
    let _ = open_popup(&mut b, 12, 11, &spec).expect("pointer enter popup");
    expect_denied_grab(&mut b, 12, ptr_enter, "pointer focus-enter serial");
    b.commit_solid(11, BLUE, 100, 80)
        .expect("B remains usable after denied grab");
    assert!(b.protocol_error().is_none());
    drop(b);
    sess.quit();

    // Same client, serial delivered to an unrelated toplevel surface (different
    // root tree) is rejected; a serial from a subsurface descendant of the
    // popup parent is accepted as related.
    let (mut sess, mut same) = launch_unmanaged(true);
    map_toplevel(&mut same, 1, RED, 100, 80).expect("map related parent");
    map_toplevel(&mut same, 2, BLUE, 100, 80).expect("map unrelated toplevel");
    let unrelated_id = same.surface_id(2).expect("unrelated id");
    same.wait_until(
        |s| s.keyboard_enters.last().copied() == Some(unrelated_id),
        T,
        "unrelated toplevel focused",
    )
    .expect("unrelated focus");
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
    same.wait_until(
        |s| {
            s.keyboard_keys
                .last()
                .is_some_and(|(_, k, pressed)| *k == KEY_A && *pressed)
        },
        T,
        "unrelated key press",
    )
    .expect("unrelated key press");
    let unrelated_serial = last_key_press_serial(&same, KEY_A);
    ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
    let _ = open_popup(&mut same, 3, 1, &spec).expect("related popup");
    expect_denied_grab(
        &mut same,
        3,
        unrelated_serial,
        "same-client unrelated surface serial",
    );
    same.commit_solid(1, RED, 100, 80)
        .expect("same client remains usable");
    assert!(same.protocol_error().is_none());
    drop(same);
    let mut related = SurfaceClient::connect(&sess.socket_path, true).expect("connect related");
    map_toplevel(&mut related, 11, GREEN, 100, 80).expect("map parent");
    related.create_subsurface(12, 11).expect("child subsurface");
    related
        .subsurface_set_position(12, 0, 0)
        .expect("child pos");
    related
        .commit_solid(12, YELLOW, 30, 30)
        .expect("child stage");
    related
        .commit_solid(11, GREEN, 100, 80)
        .expect("parent+child");
    let child_id = related.surface_id(12).expect("child id");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    related
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == child_id)
            },
            T,
            "pointer over child subsurface",
        )
        .expect("pointer over child");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    related
        .wait_until(|s| !s.pointer_buttons.is_empty(), T, "related button")
        .expect("related button");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    related.pump(Duration::from_millis(10)).expect("pump");
    let child_serial = last_button_serial(&related);
    let _ = open_popup(&mut related, 13, 11, &spec).expect("popup on parent");
    related
        .popup_grab(13, child_serial)
        .expect("descendant surface serial accepted as related");
    sess.quit();

    // Lock transitions invalidate obsolete grants; only post-unlock action
    // serials authorize popups.
    let (mut sess, mut client) = launch_unmanaged(true);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map lock parent");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    let parent_id = client.surface_id(1).expect("parent id");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == parent_id)
            },
            T,
            "pointer over parent",
        )
        .expect("pointer over parent");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_until(|s| !s.pointer_buttons.is_empty(), T, "prelock button")
        .expect("prelock button");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    client.pump(Duration::from_millis(10)).expect("pump");
    let prelock_serial = last_button_serial(&client);
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    let _ = open_popup(&mut client, 2, 1, &spec).expect("post-unlock popup");
    expect_denied_grab(
        &mut client,
        2,
        prelock_serial,
        "pre-lock serial after unlock",
    );
    client
        .commit_solid(1, GREEN, 100, 80)
        .expect("post-unlock client remains usable");
    assert!(client.protocol_error().is_none());
    drop(client);
    sess.quit();
}

#[test]
fn popup_grab_serial_is_owned_by_client_seat_and_single_use() {
    let (mut sess, mut a) = launch_unmanaged(true);
    map_toplevel(&mut a, 1, RED, 100, 80).expect("map A toplevel");
    let a_toplevel_id = a.surface_id(1).expect("A toplevel id");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    a.wait_until(
        |s| {
            s.pointer_enters
                .last()
                .is_some_and(|(id, _, _)| *id == a_toplevel_id)
        },
        T,
        "pointer over A toplevel",
    )
    .expect("pointer over A");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    a.wait_until(|s| !s.pointer_buttons.is_empty(), T, "A button press")
        .expect("A button press");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    a.pump(Duration::from_millis(10)).expect("A pump");
    let serial_a = last_button_serial(&a);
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

    // Client B may not use A's serial, even with a valid popup and seat. The
    // denial is graceful: B's popup is dismissed and B stays connected/usable,
    // while A's grant is not consumed.
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect B");
    map_toplevel(&mut b, 11, BLUE, 80, 60).expect("map B toplevel");
    let _ = open_popup(&mut b, 12, 11, &spec).expect("B popup");
    expect_denied_grab(&mut b, 12, serial_a, "cross-client grab");
    b.commit_solid(11, GREEN, 80, 60)
        .expect("B remains usable after denial");
    assert!(b.protocol_error().is_none());
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("2"),
        T,
        "A and B both active after graceful denial",
    );
    drop(b);
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("1"),
        T,
        "B disconnected cleanly, A remains",
    );

    // A's serial is still valid for A's own seat-bound popup and single-use.
    let _ = open_popup(&mut a, 2, 1, &spec).expect("A popup");
    let popup_id = a.surface_id(2).expect("A popup id");
    a.popup_grab(2, serial_a)
        .expect("A original serial accepted");
    a.commit_solid(2, BLUE, 40, 30).expect("A popup map");
    a.wait_until(
        |s| s.keyboard_enters.last().copied() == Some(popup_id),
        T,
        "A popup keyboard focus",
    )
    .expect("A popup focus");
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
    a.wait_popup_done(2, 1, T).expect("A popup dismissed");
    a.wait_until(
        |s| s.keyboard_enters.last().copied() == Some(a_toplevel_id),
        T,
        "A focus restored",
    )
    .expect("A focus restored");

    // Same client, wrong seat object: serial was delivered on the primary seat.
    let mut c = SurfaceClient::connect(&sess.socket_path, true).expect("connect C");
    map_toplevel(&mut c, 31, GREEN, 80, 60).expect("map C toplevel");
    let c_toplevel_id = c.surface_id(31).expect("C toplevel id");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    c.wait_until(
        |s| {
            s.pointer_enters
                .last()
                .is_some_and(|(id, _, _)| *id == c_toplevel_id)
        },
        T,
        "pointer over C toplevel",
    )
    .expect("pointer over C");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    c.wait_until(|s| !s.pointer_buttons.is_empty(), T, "C button")
        .expect("C button");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    c.pump(Duration::from_millis(10)).expect("C pump");
    let serial_c = last_button_serial(&c);
    let _ = open_popup(&mut c, 32, 31, &spec).expect("C popup");
    let before = c.popup_done_count(32);
    c.popup_grab_on_extra_seat(32, serial_c)
        .expect("send wrong-seat grab");
    c.wait_popup_done(32, before + 1, T)
        .expect("wrong-seat graceful popup_done");
    c.pump(Duration::from_millis(10)).expect("C pump");
    assert!(c.protocol_error().is_none());
    // The wrong-seat denial did not consume C's grant; it still works on the
    // original seat with a fresh popup.
    let _ = open_popup(&mut c, 33, 31, &spec).expect("C retry popup");
    c.popup_grab(33, serial_c)
        .expect("C serial still valid on original seat");
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("2"),
        T,
        "A and C both active after graceful denial",
    );
    drop(c);
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("1"),
        T,
        "C disconnected cleanly, A remains",
    );

    // Serial reuse after a successful grab is rejected and consumes nothing
    // else (offending client only).
    let mut e = SurfaceClient::connect(&sess.socket_path, true).expect("connect E");
    map_toplevel(&mut e, 21, YELLOW, 80, 60).expect("map E toplevel");
    let e_toplevel_id = e.surface_id(21).expect("E toplevel id");
    ctl_ok(&sess, "synthetic-pointer-move 20 20");
    e.wait_until(
        |s| {
            s.pointer_enters
                .last()
                .is_some_and(|(id, _, _)| *id == e_toplevel_id)
        },
        T,
        "pointer over E toplevel",
    )
    .expect("pointer over E");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    e.wait_until(|s| !s.pointer_buttons.is_empty(), T, "E button")
        .expect("E button");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    e.pump(Duration::from_millis(10)).expect("E pump");
    let serial_e = last_button_serial(&e);
    let _ = open_popup(&mut e, 22, 21, &spec).expect("E first popup");
    e.popup_grab(22, serial_e).expect("first grab valid");
    let _ = open_popup(&mut e, 23, 21, &spec).expect("E second popup");
    expect_denied_grab(&mut e, 23, serial_e, "reused serial");
    e.commit_solid(21, GREEN, 80, 60)
        .expect("E remains usable after reuse denial");
    assert!(e.protocol_error().is_none());
    drop(e);
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("1"),
        T,
        "E disconnected cleanly, A remains",
    );

    // Unknown/stale nonzero serial is rejected too.
    let mut f = SurfaceClient::connect(&sess.socket_path, true).expect("connect F");
    map_toplevel(&mut f, 41, RED, 80, 60).expect("map F toplevel");
    let _ = open_popup(&mut f, 42, 41, &spec).expect("F popup");
    expect_denied_grab(&mut f, 42, 0x7fff_ffff, "stale serial");
    f.commit_solid(41, RED, 80, 60)
        .expect("F remains usable after stale denial");
    assert!(f.protocol_error().is_none());
    drop(f);
    sess.wait_status(
        |s| s.get("active_connections").map(String::as_str) == Some("1"),
        T,
        "F disconnected cleanly, A remains",
    );

    a.commit_solid(1, GREEN, 100, 80).expect("A continues");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, GREEN)]),
        "A unaffected by rejected clients",
    );
    assert!(a.protocol_error().is_none());
    sess.quit();
}

#[test]
fn popup_null_buffer_lifecycle_distinguishes_states() {
    let (mut sess, mut client) = launch_unmanaged(true);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map parent");
    let red = expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]);
    wait_output(&sess, &red, "parent mapped");
    let spec = grab_spec();

    // (a) Initial attach(NULL) before configure is a bufferless initial
    // commit: it gets configured, can be acknowledged and mapped normally,
    // with no popup_done.
    let positioner = client.create_positioner(&spec);
    client
        .create_popup(2, 1, &positioner)
        .expect("initial null popup");
    client.commit_null(2).expect("initial attach(null) commit");
    client
        .wait_popup_configure(2, 1, T)
        .expect("initial configure after attach(null)");
    client
        .wait_configure(2, 1, T)
        .expect("initial xdg configure after attach(null)");
    assert_eq!(client.popup_done_count(2), 0);
    client.ack_latest_configure(2).expect("ack initial popup");
    client
        .commit_solid(2, BLUE, 40, 30)
        .expect("map popup after initial null");
    let popup2_id = client.surface_id(2).expect("popup 2 id");
    let with_blue = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 20, 40, 30, BLUE),
    ]);
    wait_output(&sess, &with_blue, "popup mapped after initial null");
    assert_eq!(client.popup_done_count(2), 0);

    // (b) Configured+acked popup attach(NULL) before its first buffer keeps
    // node/configured/applied state, emits no popup_done, and can map later.
    let positioner = client.create_positioner(&spec);
    client
        .create_popup(3, 1, &positioner)
        .expect("configured null popup");
    client.commit_empty(3).expect("initial empty popup commit");
    client
        .wait_popup_configure(3, 1, T)
        .expect("popup 3 configure");
    client
        .wait_configure(3, 1, T)
        .expect("popup 3 xdg configure");
    client.ack_latest_configure(3).expect("popup 3 ack");
    client
        .commit_null(3)
        .expect("configured pre-map attach(null)");
    client
        .pump(Duration::from_millis(20))
        .expect("pump pre-map null");
    assert_eq!(client.popup_done_count(3), 0);
    client
        .commit_solid(3, GREEN, 40, 30)
        .expect("map popup after pre-map null");
    let popup3_id = client.surface_id(3).expect("popup 3 id");
    let with_green = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 20, 40, 30, BLUE),
        OracleLayer::solid(20, 20, 40, 30, GREEN),
    ]);
    wait_output(&sess, &with_green, "configured null popup later mapped");

    // Pointer hit-testing matches the visible popup scene before unmap.
    ctl_ok(&sess, "synthetic-pointer-move 25 25");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == popup3_id)
            },
            T,
            "pointer over mapped popup 3",
        )
        .expect("pointer popup 3");

    // (c) Previously mapped popup attach(NULL) dismisses it exactly once,
    // removes scene/input and cannot be resurrected by later commits.
    client.commit_null(3).expect("unmap mapped popup");
    client
        .wait_popup_done(3, 1, T)
        .expect("popup_done from mapped popup unmap");
    client.pump(Duration::from_millis(20)).expect("pump unmap");
    assert_eq!(client.popup_done_count(3), 1);
    wait_output(&sess, &with_blue, "mapped popup unmap clears scene");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == popup2_id)
            },
            T,
            "pointer falls through to lower popup",
        )
        .expect("pointer popup 2");

    // (d) A later buffer commit on the dismissed popup does not resurrect it
    // or emit a second popup_done.
    client
        .commit_solid(3, YELLOW, 40, 30)
        .expect("later commit to dismissed popup");
    client
        .pump(Duration::from_millis(20))
        .expect("pump dismissed");
    assert_eq!(client.popup_done_count(3), 1);
    assert_output(&sess, &with_blue, "dismissed popup stays absent");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn popup_grab_paired_key_action_single_use_and_graceful_denial_retry() {
    let spec = grab_spec();
    for use_release in [false, true] {
        let (mut sess, mut client) = launch_unmanaged(true);
        map_toplevel(&mut client, 1, RED, 100, 80).expect("map parent");
        let parent_id = client.surface_id(1).expect("parent id");
        client
            .wait_until(
                |s| s.keyboard_enters.last().copied() == Some(parent_id),
                T,
                "parent keyboard focus",
            )
            .expect("parent focus");
        ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
        client
            .wait_until(
                |s| {
                    s.keyboard_keys
                        .last()
                        .is_some_and(|(_, key, pressed)| *key == KEY_A && *pressed)
                },
                T,
                "paired key press",
            )
            .expect("key press");
        let press_serial = last_key_press_serial(&client, KEY_A);
        ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
        client
            .wait_until(
                |s| {
                    s.keyboard_keys
                        .last()
                        .is_some_and(|(_, key, pressed)| *key == KEY_A && !*pressed)
                },
                T,
                "paired key release",
            )
            .expect("key release");
        let release_serial = last_key_release_serial(&client, KEY_A);
        assert_ne!(press_serial, release_serial);
        let (grab_serial, paired_serial) = if use_release {
            (release_serial, press_serial)
        } else {
            (press_serial, release_serial)
        };

        let _ = open_popup(&mut client, 2, 1, &spec).expect("paired popup");
        client
            .popup_grab(2, grab_serial)
            .expect("paired key serial grab");
        let popup2_id = client.surface_id(2).expect("popup 2 id");
        client
            .commit_solid(2, BLUE, 40, 30)
            .expect("map grabbing popup");
        client
            .wait_until(
                |s| s.keyboard_enters.last().copied() == Some(popup2_id),
                T,
                "grabbing popup focus",
            )
            .expect("popup focus");

        // The opposite member of the consumed action pair cannot authorize a
        // second popup; it is denied gracefully.
        let _ = open_popup(&mut client, 3, 1, &spec).expect("second popup");
        expect_denied_grab(&mut client, 3, paired_serial, "paired action single-use");
        assert_eq!(client.popup_done_count(3), 1);
        client
            .commit_solid(3, YELLOW, 40, 30)
            .expect("commit denied popup");
        let only_popup2 = expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(20, 20, 40, 30, BLUE),
        ]);
        wait_output(&sess, &only_popup2, "denied popup stays absent");
        client.destroy_popup(3).expect("destroy denied popup");
        client
            .pump(Duration::from_millis(10))
            .expect("pump destroy");
        assert!(client.protocol_error().is_none());

        // Dismiss the first grabbing popup and retry over the same healthy
        // connection with a fresh genuine key action.
        ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
        ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
        client
            .wait_popup_done(2, 1, T)
            .expect("first popup dismissed");
        client
            .wait_until(
                |s| s.keyboard_enters.last().copied() == Some(parent_id),
                T,
                "parent focus restored",
            )
            .expect("focus restored");
        ctl_ok(&sess, &format!("synthetic-key {KEY_A} pressed"));
        client
            .wait_until(
                |s| {
                    s.keyboard_keys
                        .last()
                        .is_some_and(|(_, key, pressed)| *key == KEY_A && *pressed)
                },
                T,
                "retry key press",
            )
            .expect("retry key press");
        let retry_serial = last_key_press_serial(&client, KEY_A);
        ctl_ok(&sess, &format!("synthetic-key {KEY_A} released"));
        client.pump(Duration::from_millis(10)).expect("pump retry");
        let _ = open_popup(&mut client, 4, 1, &spec).expect("retry popup");
        client
            .popup_grab(4, retry_serial)
            .expect("retry grab accepted");
        let popup4_id = client.surface_id(4).expect("popup 4 id");
        client
            .commit_solid(4, GREEN, 40, 30)
            .expect("retry popup map");
        client
            .wait_until(
                |s| s.keyboard_enters.last().copied() == Some(popup4_id),
                T,
                "retry popup focus",
            )
            .expect("retry popup focus");
        assert!(client.protocol_error().is_none());
        client.destroy_popup(4).expect("destroy retry popup");
        client
            .commit_solid(1, GREEN, 100, 80)
            .expect("parent continues after retry");
        wait_output(
            &sess,
            &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, GREEN)]),
            "connection healthy after denial and retry",
        );
        assert!(client.protocol_error().is_none());
        sess.quit();
    }
}

#[test]
fn subsurface_parent_relative_stacking_pointer_and_recovery() {
    let (mut sess, mut client) = launch_unmanaged(true);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map root");
    let red = expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]);
    wait_output(&sess, &red, "root mapped");
    let root_id = client.surface_id(1).expect("root id");
    client.create_subsurface(2, 1).expect("child 2");
    client.subsurface_set_position(2, 10, 10).expect("pos 2");
    client.commit_solid(2, BLUE, 60, 50).expect("child 2 frame");
    client.create_subsurface(3, 1).expect("child 3");
    client.subsurface_set_position(3, 20, 10).expect("pos 3");
    client
        .commit_solid(3, GREEN, 40, 30)
        .expect("child 3 frame");
    client.commit_empty(1).expect("parent commit");
    let blue_id = client.surface_id(2).expect("blue id");
    let green_id = client.surface_id(3).expect("green id");
    let stacked = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(10, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
        OracleLayer::solid(20, 10, 40, 30, GREEN).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &stacked, "children above parent");

    // place_below(parent): the opaque parent covers the below child.
    client
        .subsurface_place_below(2, 1)
        .expect("place 2 below parent");
    assert_output(&sess, &stacked, "reorder waits for parent commit");
    client.commit_empty(1).expect("apply parent reorder");
    let hidden_blue = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 10, 40, 30, GREEN).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &hidden_blue, "below child hidden by opaque parent");
    ctl_ok(&sess, "synthetic-pointer-move 15 15");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == root_id)
            },
            T,
            "pointer hits parent not below child",
        )
        .expect("pointer parent");
    ctl_ok(&sess, "synthetic-pointer-move 25 15");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == green_id)
            },
            T,
            "pointer hits above sibling",
        )
        .expect("pointer green");

    // place_above(parent) puts BLUE between parent and the existing above sibling.
    client
        .subsurface_place_above(2, 1)
        .expect("place 2 above parent");
    client.commit_empty(1).expect("apply parent reorder");
    wait_output(&sess, &stacked, "above-parent sibling order");
    ctl_ok(&sess, "synthetic-pointer-move 25 15");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == green_id)
            },
            T,
            "pointer hits top green",
        )
        .expect("pointer green top");

    // place_above(sibling): BLUE moves above GREEN.
    client
        .subsurface_place_above(2, 3)
        .expect("place 2 above 3");
    client.commit_empty(1).expect("apply sibling reorder");
    let blue_over_green = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 10, 40, 30, GREEN).clipped(0, 0, 100, 80),
        OracleLayer::solid(10, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &blue_over_green, "blue above green");
    ctl_ok(&sess, "synthetic-pointer-move 25 15");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == blue_id)
            },
            T,
            "pointer hits top blue",
        )
        .expect("pointer blue top");

    // place_below(parent) hides GREEN again.
    client
        .subsurface_place_below(3, 1)
        .expect("place 3 below parent");
    client.commit_empty(1).expect("apply parent reorder");
    let green_below = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(10, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &green_below, "green below parent hidden");

    // Moving GREEN above a sibling that is above parent crosses the boundary.
    client
        .subsurface_place_above(3, 2)
        .expect("place 3 above 2");
    client.commit_empty(1).expect("apply crossing reorder");
    let crossing = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(10, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
        OracleLayer::solid(20, 10, 40, 30, GREEN).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &crossing, "crossing above parent");
    ctl_ok(&sess, "synthetic-pointer-move 25 15");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == green_id)
            },
            T,
            "pointer hits green top after crossing",
        )
        .expect("pointer green top");

    // place_below(sibling) moves GREEN below BLUE while staying above parent.
    client
        .subsurface_place_below(3, 2)
        .expect("place 3 below 2");
    client.commit_empty(1).expect("apply sibling reorder");
    let final_scene = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 10, 40, 30, GREEN).clipped(0, 0, 100, 80),
        OracleLayer::solid(10, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &final_scene, "sibling order below blue");

    // Worker replacement restores the exact relative stacking and hit regions.
    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    sess.wait_output_raw(epoch + 1, &final_scene, T, "stacking restored after kill");
    ctl_ok(&sess, "synthetic-pointer-move 25 15");
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, _, _)| *id == green_id)
            },
            T,
            "pointer hit after recovery",
        )
        .expect("pointer after recovery");

    client.destroy_subsurface(3).expect("destroy green");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
        ]),
        "green destroyed",
    );
    client.destroy_subsurface(2).expect("destroy blue");
    wait_output(&sess, &red, "all subsurfaces removed");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn locked_and_unlocked_synchronized_hierarchy_commits_are_atomic() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect client");
    for label in 10..41usize {
        map_toplevel(&mut client, label, RED, 16, 16).expect("fill layer");
    }
    let red_scene = expected_scene(&[OracleLayer::solid(0, 0, 16, 16, RED)]);
    wait_output(&sess, &red_scene, "31 ordinary layers");
    // Unmapped parent + synchronized child would add two layers over 31.
    client
        .create_toplevel(1, "pikes.atomic.parent")
        .expect("parent toplevel");
    client.commit_empty(1).expect("parent initial commit");
    client.wait_configure(1, 1, T).expect("parent configure");
    client.ack_latest_configure(1).expect("parent ack");
    client.create_subsurface(2, 1).expect("child subsurface");
    client
        .subsurface_set_position(2, 10, 10)
        .expect("child pos");
    let unlocked_before = sess.status();
    let rejected_before = unlocked_before["rejected_commits"].clone();
    let commits_before_unlocked = unlocked_before["commits"].clone();
    client.commit_solid(2, GREEN, 50, 40).expect("child staged");
    client
        .commit_solid(1, BLUE, 100, 80)
        .expect("parent + child commit");
    wait_quiet(&sess, "unlocked rejection");
    assert_output(&sess, &red_scene, "unlocked atomic rejection");
    let st = sess.status();
    assert_eq!(
        st["rejected_commits"],
        (rejected_before.parse::<u64>().unwrap() + 1).to_string(),
        "unlocked rejection counted"
    );
    assert_eq!(st["commits"], commits_before_unlocked);

    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    let engaging = sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "engaging",
    );
    let lock_scene = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    let commits_engaging = engaging["commits"].clone();
    let hidden_engaging = engaging["hidden_commits"].clone();
    let rejected_engaging = engaging["rejected_commits"].clone();
    client.commit_solid(2, GREEN, 50, 40).expect("child staged");
    client
        .commit_solid(1, BLUE, 100, 80)
        .expect("parent + child locked");
    wait_quiet(&sess, "engaging rejection");
    let blank = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, [0, 0, 0, 0xFF])]);
    assert_output(&sess, &blank, "engaging atomic rejection blank");
    let st = sess.status();
    assert_eq!(st["commits"], commits_engaging);
    assert_eq!(st["hidden_commits"], hidden_engaging);
    assert_eq!(
        st["rejected_commits"],
        (rejected_engaging.parse::<u64>().unwrap() + 1).to_string()
    );

    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("lock ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    wait_output(&sess, &lock_scene, "locked scene");
    let locked_before = sess.status();
    let commits_locked = locked_before["commits"].clone();
    let hidden_locked = locked_before["hidden_commits"].clone();
    let rejected_locked = locked_before["rejected_commits"].clone();
    client.commit_solid(2, GREEN, 50, 40).expect("child staged");
    client
        .commit_solid(1, BLUE, 100, 80)
        .expect("parent + child locked");
    wait_quiet(&sess, "locked rejection");
    assert_output(
        &sess,
        &lock_scene,
        "locked atomic rejection keeps lock scene",
    );
    let st = sess.status();
    assert_eq!(st["commits"], commits_locked);
    assert_eq!(st["hidden_commits"], hidden_locked);
    assert_eq!(
        st["rejected_commits"],
        (rejected_locked.parse::<u64>().unwrap() + 1).to_string()
    );

    // Lost is the same locked branch: still all-or-nothing and fail-closed.
    lock.destroy_lock().expect("destroy lock while locked");
    let _ = lock.wait_protocol_error(T).expect("invalid_destroy");
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lost with retained lock",
    );
    let commits_lost = lost["commits"].clone();
    let hidden_lost = lost["hidden_commits"].clone();
    let rejected_lost = lost["rejected_commits"].clone();
    client.commit_solid(2, GREEN, 50, 40).expect("child staged");
    client
        .commit_solid(1, BLUE, 100, 80)
        .expect("parent + child lost");
    wait_quiet(&sess, "lost rejection");
    assert_output(&sess, &lock_scene, "lost atomic rejection keeps lock scene");
    let st = sess.status();
    assert_eq!(st["commits"], commits_lost);
    assert_eq!(st["hidden_commits"], hidden_lost);
    assert_eq!(
        st["rejected_commits"],
        (rejected_lost.parse::<u64>().unwrap() + 1).to_string()
    );
    sess.quit();
}

#[test]
fn locked_hierarchy_removal_releases_child_and_never_resurrects() {
    let child_bytes = 50u64 * 40 * 4;
    let parent_scene = expected_scene(&[OracleLayer::solid(0, 0, 100, 80, BLUE)]);

    // Locked phase: child unmap + parent content commit in one synchronized
    // transaction; snapshot released, callback completes, worker recovery keeps
    // the lock scene, unlock shows only the parent until the child recommits.
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect");
    let _ = map_parent_with_subsurface(&mut client, 1, 2, RED, GREEN).expect("map pair");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 50, 40, GREEN),
        ]),
        "parent+child",
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked");
    let lock_scene = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    wait_output(&sess, &lock_scene, "locked before removal");
    let before = sess.status();
    let live_before: u64 = before["live_snapshot_bytes"].parse().expect("live bytes");
    let snaps_before: usize = before["snapshots"].parse().expect("snapshots");
    let hidden_before: u64 = before["hidden_commits"].parse().expect("hidden");
    let commits_before: u64 = before["commits"].parse().expect("commits");
    let rejected_before = before["rejected_commits"].clone();
    client.commit_null(2).expect("stage child unmap");
    client
        .commit_solid_callback(1, BLUE, 100, 80, 901)
        .expect("parent content + child unmap locked");
    client.wait_callback(901, T).expect("callback completed");
    wait_quiet(&sess, "locked removal");
    assert_output(&sess, &lock_scene, "lock scene intact after removal");
    let after = sess.status();
    assert_eq!(after["rejected_commits"], rejected_before);
    assert_eq!(
        after["commits"].parse::<u64>().unwrap(),
        commits_before + 1,
        "only parent layer retained"
    );
    assert_eq!(
        after["hidden_commits"].parse::<u64>().unwrap(),
        hidden_before + 2,
        "parent commit + child removal counted hidden"
    );
    assert_eq!(
        after["snapshots"].parse::<usize>().unwrap(),
        snaps_before - 1,
        "obsolete child snapshot released"
    );
    assert_eq!(
        after["live_snapshot_bytes"].parse::<u64>().unwrap() + child_bytes,
        live_before,
        "live snapshot bytes drop by released child"
    );
    // Worker replacement while locked restores the secure scene, then unlock
    // shows the new parent content without resurrecting the unmapped child.
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    wait_output(&sess, &lock_scene, "lock scene after worker recovery");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "unlocked",
    );
    wait_output(&sess, &parent_scene, "child absent after unlock");
    client
        .commit_solid(2, GREEN, 50, 40)
        .expect("stage child recommit");
    client
        .commit_solid(1, BLUE, 100, 80)
        .expect("parent + recommitted child");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, BLUE),
            OracleLayer::solid(10, 10, 50, 40, GREEN),
        ]),
        "child returns only after recommit",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();

    // Engaging phase: same atomic removal keeps the secure blank scene and the
    // retained parent survives into unlock.
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect");
    let _ = map_parent_with_subsurface(&mut client, 1, 2, RED, GREEN).expect("map pair");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 50, 40, GREEN),
        ]),
        "engaging pair",
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.request_lock().expect("lock request");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "engaging",
    );
    let blank = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, [0, 0, 0, 0xFF])]);
    wait_output(&sess, &blank, "engaging blank");
    let live_before: u64 = sess.status()["live_snapshot_bytes"].parse().unwrap();
    client.commit_null(2).expect("stage engaging unmap");
    client
        .commit_solid_callback(1, BLUE, 100, 80, 902)
        .expect("engaging removal commit");
    client.wait_callback(902, T).expect("engaging callback");
    assert_output(&sess, &blank, "engaging blank intact");
    assert_eq!(
        sess.status()["live_snapshot_bytes"].parse::<u64>().unwrap() + child_bytes,
        live_before
    );
    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "engaging unlocked",
    );
    wait_output(&sess, &parent_scene, "engaging removal persists");
    sess.quit();

    // Lost phase: locked branch still applies atomic removal while retaining
    // the secure lock scene.
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect");
    let _ = map_parent_with_subsurface(&mut client, 1, 2, RED, GREEN).expect("map pair");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 50, 40, GREEN),
        ]),
        "lost pair",
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked");
    lock.destroy_lock().expect("destroy lock");
    let _ = lock.wait_protocol_error(T).expect("invalid_destroy");
    let lost = sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lost",
    );
    let lock_scene = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    let live_before: u64 = lost["live_snapshot_bytes"].parse().unwrap();
    client.commit_null(2).expect("stage lost unmap");
    client
        .commit_solid_callback(1, BLUE, 100, 80, 903)
        .expect("lost removal commit");
    client.wait_callback(903, T).expect("lost callback");
    assert_output(&sess, &lock_scene, "lost lock scene intact");
    assert_eq!(
        sess.status()["live_snapshot_bytes"].parse::<u64>().unwrap() + child_bytes,
        live_before
    );
    sess.quit();

    // Recovering phase: worker replacement while locked still accepts the
    // atomic removal once and restores only the retained lock scene.
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect");
    let _ = map_parent_with_subsurface(&mut client, 1, 2, RED, GREEN).expect("map pair");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(10, 10, 50, 40, GREEN),
        ]),
        "recovering pair",
    );
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked");
    wait_quiet(&sess, "pre recovering removal");
    sess.arm_fault("restore_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "recovering")
                && s.get("lock_phase").is_some_and(|v| v == "locked")
        },
        T,
        "locked recovering",
    );
    let lock_scene = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    let live_before: u64 = sess.status()["live_snapshot_bytes"].parse().unwrap();
    client.commit_null(2).expect("stage recovering unmap");
    client
        .commit_solid_callback(1, BLUE, 100, 80, 904)
        .expect("recovering removal commit");
    client.wait_callback(904, T).expect("recovering callback");
    assert_eq!(
        sess.status()["live_snapshot_bytes"].parse::<u64>().unwrap() + child_bytes,
        live_before
    );
    let mut release = marker.as_os_str().to_os_string();
    release.push(".release");
    std::fs::write(std::path::PathBuf::from(release), b"go\n").expect("release");
    sess.wait_epoch_running(2, T);
    wait_output(&sess, &lock_scene, "recovering lock scene");
    lock.unlock_and_destroy().expect("unlock recovering");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "unlocked"),
        T,
        "recovering unlocked",
    );
    wait_output(&sess, &parent_scene, "recovering removal persists");
    sess.quit();
}

#[test]
fn locked_snapshot_budget_exhaustion_is_atomic_and_unlocks_cleanly() {
    // Lock-surface and secure-blank snapshots are output-class resources with
    // their own explicit aggregate output budget; the configured snapshot
    // budget bounds ordinary client-surface snapshots.
    let output_lock_and_blank = 320u64 * 240 * 4 * 2;
    let parent_bytes = 100u64 * 80 * 4;
    let budget = parent_bytes + 1024;
    let mut sess = SessionProc::launch_with_snapshot_budget(1000, 3000, None, Some(budget));
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect client");
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked");
    let lock_scene = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    wait_output(&sess, &lock_scene, "locked scene");
    let locked = sess.status();
    assert_eq!(
        locked["output_live_snapshot_bytes"],
        output_lock_and_blank.to_string()
    );
    assert_eq!(locked["client_live_snapshot_bytes"], "0");
    client
        .create_toplevel(1, "pikes.budget.parent")
        .expect("parent toplevel");
    client.commit_empty(1).expect("parent initial commit");
    client.wait_configure(1, 1, T).expect("parent configure");
    client.ack_latest_configure(1).expect("parent ack");
    client.create_subsurface(2, 1).expect("child subsurface");
    client
        .subsurface_set_position(2, 10, 10)
        .expect("child pos");
    let before = sess.status();
    let live_before = before["live_snapshot_bytes"].clone();
    let rejected_before = before["rejected_commits"].clone();
    let hidden_before = before["hidden_commits"].clone();
    let commits_before = before["commits"].clone();
    client.commit_solid(2, GREEN, 50, 40).expect("child staged");
    client
        .commit_solid(1, BLUE, 100, 80)
        .expect("parent + child budget");
    wait_quiet(&sess, "snapshot budget rejection");
    assert_output(&sess, &lock_scene, "budget rejection keeps lock scene");
    let st = sess.status();
    assert_eq!(st["live_snapshot_bytes"], live_before);
    assert_eq!(st["hidden_commits"], hidden_before);
    assert_eq!(st["commits"], commits_before);
    assert_eq!(
        st["rejected_commits"],
        (rejected_before.parse::<u64>().unwrap() + 1).to_string()
    );
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("output_live_snapshot_bytes")
                    .is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    // Rejected synchronized parent+child left no ordinary layer behind.
    wait_output(&sess, &expected_scene(&[]), "no partial ordinary layers");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn nested_popup_chain_stacks_and_parent_destroy_retires_dependents() {
    let (mut sess, mut client) = launch_unmanaged(false);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map toplevel");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "toplevel",
    );
    let parent_spec = PositionerSpec {
        width: 60,
        height: 40,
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
    let configure = open_popup(&mut client, 2, 1, &parent_spec).expect("parent popup");
    assert_eq!(configure, (20, 20, 60, 40));
    client
        .commit_solid(2, BLUE, 60, 40)
        .expect("map parent popup");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(20, 20, 60, 40, BLUE),
        ]),
        "parent popup",
    );

    let child_spec = PositionerSpec {
        width: 30,
        height: 20,
        anchor_x: 5,
        anchor_y: 5,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,
        gravity: 8,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    // Nested popup parent is the parent popup's xdg_surface.
    let configure = open_popup(&mut client, 3, 2, &child_spec).expect("child popup");
    assert_eq!(configure, (15, 15, 30, 20));
    client
        .commit_solid(3, GREEN, 30, 20)
        .expect("map child popup");
    wait_output(
        &sess,
        &expected_scene(&[
            OracleLayer::solid(0, 0, 100, 80, RED),
            OracleLayer::solid(20, 20, 60, 40, BLUE),
            OracleLayer::solid(35, 35, 30, 20, GREEN),
        ]),
        "nested popup stack",
    );

    // Destroying the parent toplevel role retires the complete popup subtree
    // (popup_done to the child and parent in reverse creation order) and
    // removes every layer.
    let child_done_before = client.popup_done_count(3);
    let parent_done_before = client.popup_done_count(2);
    client
        .destroy_toplevel_object(1)
        .expect("destroy parent toplevel role");
    client
        .wait_popup_done(3, child_done_before + 1, T)
        .expect("child popup_done on parent destroy");
    client
        .wait_popup_done(2, parent_done_before + 1, T)
        .expect("parent popup_done on toplevel destroy");
    wait_output(&sess, &expected_scene(&[]), "popup subtree retired");
    client
        .destroy_surface_group(3)
        .expect("destroy child group");
    client
        .destroy_surface_group(2)
        .expect("destroy parent group");
    client
        .destroy_surface_group(1)
        .expect("destroy toplevel group");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn popup_reposition_event_and_ack_applies_new_placement() {
    let (mut sess, mut client) = launch_unmanaged(false);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map toplevel");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "toplevel",
    );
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
    let configure = open_popup(&mut client, 2, 1, &spec).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client.commit_solid(2, BLUE, 40, 30).expect("map popup");
    let old = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 20, 40, 30, BLUE),
    ]);
    wait_output(&sess, &old, "popup mapped");

    let moved = PositionerSpec {
        anchor_x: 50,
        anchor_y: 30,
        anchor_w: 10,
        anchor_h: 10,
        reactive: true,
        ..spec
    };
    let positioner = client.create_positioner(&moved);
    client
        .popup_reposition(2, &positioner, 77)
        .expect("reposition request");
    client
        .wait_repositioned(2, 77, T)
        .expect("repositioned token");
    client
        .wait_popup_configure(2, 2, T)
        .expect("second popup configure");
    client
        .wait_configure(2, 2, T)
        .expect("second xdg configure");
    assert_eq!(
        client.popup_configures(2).last().copied(),
        Some((60, 40, 40, 30))
    );
    // New geometry only applies after the client acknowledges the configure.
    assert_output(&sess, &old, "reposition awaits ack");
    client.ack_latest_configure(2).expect("ack reposition");
    let new = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(60, 40, 40, 30, BLUE),
    ]);
    wait_output(&sess, &new, "reposition applied after ack");
    client.destroy_popup(2).expect("destroy popup");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "popup destroyed",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn subsurface_sync_desync_position_stacking_clipping_and_destroy() {
    let (mut sess, mut client) = launch_unmanaged(false);
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map toplevel");
    let red = expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]);
    wait_output(&sess, &red, "toplevel");

    client.create_subsurface(2, 1).expect("create subsurface");
    client
        .subsurface_set_position(2, 20, 10)
        .expect("position subsurface");
    client
        .commit_solid(2, BLUE, 60, 50)
        .expect("sync child commit");
    // Synchronized child state is cached until the parent commits.
    assert_output(&sess, &red, "sync child not applied before parent commit");
    client.commit_empty(1).expect("parent commit");
    let with_blue = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 10, 60, 50, BLUE).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &with_blue, "sync child applied with parent");

    client
        .commit_solid(2, GREEN, 60, 50)
        .expect("sync child update");
    assert_output(&sess, &with_blue, "sync update waits for parent");
    client.commit_empty(1).expect("parent commit");
    let with_green = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(20, 10, 60, 50, GREEN).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &with_green, "sync update applied");

    // Desynchronized child commits apply immediately.
    client.subsurface_set_sync(2, false).expect("set desync");
    client
        .subsurface_set_position(2, 5, 5)
        .expect("reposition desync child");
    client
        .commit_solid(2, YELLOW, 60, 50)
        .expect("desync commit");
    let with_yellow = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(5, 5, 60, 50, YELLOW).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &with_yellow, "desync child immediate");

    // A second synchronized child stacks above the first by default.
    client.create_subsurface(3, 1).expect("second subsurface");
    client
        .subsurface_set_position(3, 40, 20)
        .expect("position second");
    client
        .commit_solid(3, WHITE, 40, 30)
        .expect("second child commit");
    client.commit_empty(1).expect("parent commit");
    let stacked = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(5, 5, 60, 50, YELLOW).clipped(0, 0, 100, 80),
        OracleLayer::solid(40, 20, 40, 30, WHITE).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &stacked, "second child stacked above");

    // place_below reorders siblings; order takes effect on the next commit.
    client
        .subsurface_place_below(3, 2)
        .expect("place second below first");
    client.commit_empty(1).expect("parent commit");
    let reordered = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(40, 20, 40, 30, WHITE).clipped(0, 0, 100, 80),
        OracleLayer::solid(5, 5, 60, 50, YELLOW).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &reordered, "sibling reordered");

    // Subsurfaces are clipped to the parent window rectangle.
    client
        .subsurface_set_position(2, 80, 60)
        .expect("clip position");
    client.commit_solid(2, YELLOW, 60, 50).expect("clip commit");
    let clipped = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(40, 20, 40, 30, WHITE).clipped(0, 0, 100, 80),
        OracleLayer::solid(80, 60, 60, 50, YELLOW).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &clipped, "subsurface clipped to parent");

    client.destroy_subsurface(2).expect("destroy first child");
    let only_second = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(40, 20, 40, 30, WHITE).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &only_second, "destroyed child removed");
    client.destroy_subsurface(3).expect("destroy second child");
    wait_output(&sess, &red, "all subsurfaces removed");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn xdg_decoration_server_side_negotiation() {
    let (mut sess, mut client) = launch_unmanaged(false);
    client.create_toplevel(1, "pikes.decor").expect("create");
    client.create_decoration(1).expect("create decoration");
    client
        .wait_decoration_configure(1, 1, T)
        .expect("decoration configure");
    assert_eq!(
        client.decoration_configures(1),
        vec![2],
        "Pikes negotiates compositor-owned server_side decoration"
    );
    // Requesting server_side before initial commit stays server_side with no
    // duplicate decoration configure and no premature xdg configure.
    client
        .set_decoration_mode(1, false)
        .expect("request server side");
    client.pump(Duration::from_millis(20)).expect("pump");
    assert_eq!(client.decoration_configures(1), vec![2]);
    assert!(client.configure_serials(1).is_empty());

    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("initial configure");
    client.ack_latest_configure(1).expect("ack");
    client.commit_solid(1, RED, 100, 80).expect("map");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "decorated toplevel mapped",
    );
    // Policy matches the pinned Hyprland reference: server_side is always the
    // effective mode; client_side requests are answered by the same mode and
    // an xdg_surface.configure is emitted per the protocol response rule.
    let base = client.configure_serials(1).len();
    client
        .set_decoration_mode(1, true)
        .expect("request client side");
    client
        .wait_configure(1, base + 1, T)
        .expect("xdg configure after set_mode");
    assert_eq!(client.decoration_configures(1), vec![2]);
    let base = client.configure_serials(1).len();
    client
        .unset_decoration_mode(1)
        .expect("unset decoration mode");
    client
        .wait_configure(1, base + 1, T)
        .expect("xdg configure after unset_mode");
    assert_eq!(client.decoration_configures(1), vec![2]);
    client.ack_latest_configure(1).expect("ack configure");
    client.destroy_surface_group(1).expect("destroy");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn xdg_decoration_errors_duplicate_buffer_and_orphan() {
    let (mut sess, _) = launch_unmanaged(false);
    // Duplicate decoration -> already_constructed (code 1).
    let mut dup = SurfaceClient::connect(&sess.socket_path, false).expect("connect dup");
    dup.create_toplevel(1, "pikes.decor.dup").expect("create");
    dup.create_decoration(1).expect("first decoration");
    dup.create_duplicate_decoration(1)
        .expect("second decoration");
    let (code, message) = dup.wait_protocol_error(T).expect("duplicate error");
    assert_eq!(code, 1, "already_constructed: {message}");
    drop(dup);
    // Decoration after a committed buffer -> unconfigured_buffer (code 0).
    let mut late = SurfaceClient::connect(&sess.socket_path, false).expect("connect late");
    map_toplevel(&mut late, 1, RED, 80, 60).expect("map late");
    late.create_decoration(1).expect("late decoration");
    let (code, message) = late.wait_protocol_error(T).expect("buffer error");
    assert_eq!(code, 0, "unconfigured_buffer: {message}");
    drop(late);
    // Destroying the toplevel before its decoration -> orphaned (code 2).
    let mut orphan = SurfaceClient::connect(&sess.socket_path, false).expect("connect orphan");
    orphan
        .create_toplevel(1, "pikes.decor.orphan")
        .expect("create");
    orphan.create_decoration(1).expect("decor");
    orphan
        .wait_decoration_configure(1, 1, T)
        .expect("decor configure");
    orphan.destroy_toplevel_object(1).expect("destroy toplevel");
    let (code, message) = orphan.wait_protocol_error(T).expect("orphaned error");
    assert_eq!(code, 2, "orphaned: {message}");
    drop(orphan);
    sess.quit();
}

fn install_wm_config(sess: &SessionProc, token: u64, config: &[&str], records: &[&str]) -> String {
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
    let mut text = format!("install {token} {}\n", records.len());
    for entry in config {
        text.push_str(&format!("cfg {entry}\n"));
    }
    for record in records {
        text.push_str(&format!("{record}\n"));
    }
    text.push_str(&format!("end {token}\n"));
    writer.write_all(text.as_bytes()).expect("install");
    writer.flush().expect("flush install");
    line.clear();
    reader.read_line(&mut line).expect("install response");
    line
}

fn super_shortcut(sess: &SessionProc, keycode: u32) {
    let response = ctl_ok(sess, "synthetic-modifiers 64 0 0 0");
    assert!(response.contains("applied") || response.contains("no-focus"));
    std::thread::sleep(Duration::from_millis(2));
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(press.contains("consumed"), "press {press}");
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(release.contains("consumed"), "release {release}");
    let response = ctl_ok(sess, "synthetic-modifiers 0 0 0 0");
    assert!(response.contains("applied") || response.contains("no-focus"));
}

#[test]
fn xdg_decoration_border_pixel_oracle_tiled_floating_fullscreen() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let response = install_wm_config(
        &sess,
        1,
        &[
            "general.layout dwindle",
            "general.gaps_in 5",
            "general.gaps_out 10",
            "general.border_size 2",
            "general.col.active_border.colors.1 rgba(33ccffee)",
            "general.col.inactive_border rgba(595959aa)",
        ],
        &["rec 64 33 native float", "rec 64 28 native fullscreen"],
    );
    assert!(
        response.starts_with("ok install token=1 gen=1 records=2 native=2 aliases=0"),
        "install config: {response}"
    );
    let col_a = [0x10, 0x20, 0x30, 0xFF];
    let col_b = [0x40, 0x50, 0x60, 0xFF];
    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    a.create_toplevel(1, "pikes.ssd.a").expect("a toplevel");
    a.create_decoration(1).expect("a decoration");
    a.wait_decoration_configure(1, 1, T)
        .expect("a decoration server_side");
    assert_eq!(a.decoration_configures(1), vec![2]);
    a.commit_empty(1).expect("a initial");
    a.wait_configure(1, 1, T).expect("a configure");
    a.ack_latest_configure(1).expect("a ack");
    a.commit_solid(1, col_a, 320, 240).expect("a map");
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 1
                    && l[0].x == 12
                    && l[0].y == 12
                    && l[0].tile_w == 296
                    && l[0].tile_h == 216
            })
        },
        T,
        "ssd single tiled geometry",
    );
    let single = SolidLayer {
        x: 12,
        y: 12,
        tile_w: 296,
        tile_h: 216,
        src_w: 320,
        src_h: 240,
        color: col_a,
    };
    sess.wait_output_raw(
        1,
        &expected_solid_scene_with_borders(&[(single, Some((2, 0x33ccff)))]),
        T,
        "server-side border ring around tiled window",
    );

    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    b.create_toplevel(1, "pikes.ssd.b").expect("b toplevel");
    b.create_decoration(1).expect("b decoration");
    b.wait_decoration_configure(1, 1, T)
        .expect("b decoration server_side");
    assert_eq!(b.decoration_configures(1), vec![2]);
    b.commit_empty(1).expect("b initial");
    b.wait_configure(1, 1, T).expect("b configure");
    b.ack_latest_configure(1).expect("b ack");
    b.commit_solid(1, col_b, 320, 240).expect("b map");
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.len() == 2
                    && l[0].x == 12
                    && l[0].tile_w == 141
                    && l[1].x == 167
                    && l[1].tile_w == 141
                    && l[1].focused
            })
        },
        T,
        "ssd two tiled geometry",
    );
    let tile_a = SolidLayer {
        x: 12,
        y: 12,
        tile_w: 141,
        tile_h: 216,
        src_w: 320,
        src_h: 240,
        color: col_a,
    };
    let tile_b = SolidLayer {
        x: 167,
        y: 12,
        tile_w: 141,
        tile_h: 216,
        src_w: 320,
        src_h: 240,
        color: col_b,
    };
    sess.wait_output_raw(
        1,
        &expected_solid_scene_with_borders(&[
            (tile_a, Some((2, 0x595959))),
            (tile_b, Some((2, 0x33ccff))),
        ]),
        T,
        "server-side active/inactive tiled borders",
    );

    // Floating window uses deterministic floating geometry with a border ring.
    super_shortcut(&sess, 33);
    let layout = sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter()
                    .any(|entry| entry.focused && entry.tile_w < 320 && entry.tile_h < 240)
            })
        },
        T,
        "ssd floating geometry",
    );
    let layout = parse_wm_layout(&layout).expect("layout");
    let floating = layout
        .iter()
        .find(|entry| entry.focused)
        .expect("focus entry");
    assert!(floating.tile_w < 320 && floating.tile_h < 240);
    let tiled_other = layout
        .iter()
        .find(|entry| !entry.focused)
        .expect("tiled other");
    let floating_layer = SolidLayer {
        x: floating.x,
        y: floating.y,
        tile_w: floating.tile_w,
        tile_h: floating.tile_h,
        src_w: 320,
        src_h: 240,
        color: col_b,
    };
    let tiled_layer = SolidLayer {
        x: tiled_other.x,
        y: tiled_other.y,
        tile_w: tiled_other.tile_w,
        tile_h: tiled_other.tile_h,
        src_w: 320,
        src_h: 240,
        color: col_a,
    };
    sess.wait_output_raw(
        1,
        &expected_solid_scene_with_borders(&[
            (tiled_layer, Some((2, 0x595959))),
            (floating_layer, Some((2, 0x33ccff))),
        ]),
        T,
        "server-side floating border ring over tiled window",
    );

    // Fullscreen geometry covers the full output (no gaps/tiled edges).
    super_shortcut(&sess, 28);
    sess.wait_status(
        |s| {
            parse_wm_layout(s).is_ok_and(|l| {
                l.iter().any(|entry| {
                    entry.focused
                        && entry.x == 0
                        && entry.y == 0
                        && entry.tile_w == 320
                        && entry.tile_h == 240
                })
            })
        },
        T,
        "ssd fullscreen geometry",
    );
    sess.wait_output_raw(
        1,
        &expected_solid_scene_with_borders(&[(
            SolidLayer {
                x: 0,
                y: 0,
                tile_w: 320,
                tile_h: 240,
                src_w: 320,
                src_h: 240,
                color: col_b,
            },
            None,
        )]),
        T,
        "server-side fullscreen full-output geometry",
    );
    assert!(a.protocol_error().is_none());
    assert!(b.protocol_error().is_none());
    sess.quit();
}

#[test]
fn hierarchy_invalid_requests_rejected_without_harming_other_clients() {
    let (mut sess, mut good) = launch_unmanaged(false);
    map_toplevel(&mut good, 1, RED, 100, 80).expect("map good");
    let red = expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]);
    wait_output(&sess, &red, "good toplevel");

    // Invalid popup grab serial is denied gracefully: the popup is dismissed
    // with popup_done and the connection remains healthy without a protocol error.
    let mut bad = SurfaceClient::connect(&sess.socket_path, true).expect("connect grab");
    map_toplevel(&mut bad, 10, BLUE, 80, 60).expect("map grab parent");
    let spec = PositionerSpec::default();
    let positioner = bad.create_positioner(&spec);
    bad.create_popup(11, 10, &positioner).expect("popup");
    bad.commit_empty(11).expect("initial popup commit");
    bad.wait_popup_configure(11, 1, T).expect("configure");
    bad.wait_configure(11, 1, T).expect("xdg configure");
    bad.ack_latest_configure(11).expect("ack");
    expect_denied_grab(&mut bad, 11, 0, "invalid grab serial");
    bad.commit_solid(10, BLUE, 80, 60)
        .expect("grab client remains usable");
    assert!(bad.protocol_error().is_none());
    drop(bad);

    // Grabbing after the popup has mapped remains a mandatory protocol error.
    let mut mapped = SurfaceClient::connect(&sess.socket_path, true).expect("connect mapped grab");
    map_toplevel(&mut mapped, 70, GREEN, 80, 60).expect("map mapped-grab parent");
    let positioner = mapped.create_positioner(&spec);
    mapped
        .create_popup(71, 70, &positioner)
        .expect("mapped popup");
    mapped.commit_empty(71).expect("mapped popup initial");
    mapped
        .wait_popup_configure(71, 1, T)
        .expect("mapped popup configure");
    mapped
        .wait_configure(71, 1, T)
        .expect("mapped popup xdg configure");
    mapped.ack_latest_configure(71).expect("mapped popup ack");
    mapped
        .commit_solid(71, YELLOW, 40, 30)
        .expect("map popup before grab");
    mapped
        .popup_grab(71, 0x1234)
        .expect("send grab after mapping");
    let (code, message) = mapped
        .wait_protocol_error(T)
        .expect("grab after mapping protocol error");
    assert_eq!(code, 0, "xdg_popup.invalid_grab: {message}");
    assert!(message.contains("after mapping"), "msg={message}");
    drop(mapped);

    // Subsurface parent cycle.
    let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect cycle");
    bad.create_plain_surface(20).expect("plain a");
    bad.create_plain_surface(21).expect("plain b");
    bad.assign_subsurface(20, 21).expect("a under b");
    bad.assign_subsurface(21, 20).expect("cycle request");
    let (code, message) = bad.wait_protocol_error(T).expect("cycle error");
    assert_eq!(code, 1, "wl_subcompositor.bad_parent: {message}");

    // xdg_surface on a surface that already has the subsurface role.
    let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect role");
    bad.create_plain_surface(30).expect("plain parent");
    bad.create_plain_surface(31).expect("plain child");
    bad.assign_subsurface(31, 30).expect("assign subsurface");
    bad.request_xdg_surface(31).expect("role request");
    let (code, message) = bad.wait_protocol_error(T).expect("role error");
    assert_eq!(code, 0, "xdg_wm_base.role: {message}");

    // Bounded subsurface child count.
    let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect limit");
    bad.create_toplevel(40, "pikes.limit")
        .expect("limit parent");
    for index in 0..8 {
        bad.create_subsurface(50 + index, 40).expect("child");
    }
    bad.create_subsurface(58, 40).expect("ninth child request");
    let (code, message) = bad.wait_protocol_error(T).expect("child limit error");
    assert_eq!(code, 0, "wl_subcompositor.bad_surface: {message}");

    // Invalid positioner set_size is rejected on the positioner object.
    let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect positioner");
    let spec = PositionerSpec {
        width: 0,
        height: 0,
        ..PositionerSpec::default()
    };
    let _ = bad.create_positioner(&spec);
    let (code, message) = bad.wait_protocol_error(T).expect("positioner error");
    assert_eq!(code, 0, "xdg_positioner.invalid_input: {message}");

    // Destroying a non-topmost popup is a protocol error.
    let mut bad = SurfaceClient::connect(&sess.socket_path, false).expect("connect order");
    map_toplevel(&mut bad, 60, BLUE, 80, 60).expect("order parent");
    let parent_spec = PositionerSpec::default();
    let positioner = bad.create_positioner(&parent_spec);
    bad.create_popup(61, 60, &positioner).expect("parent popup");
    bad.commit_empty(61).expect("parent initial");
    bad.wait_popup_configure(61, 1, T).expect("configure");
    bad.wait_configure(61, 1, T).expect("xdg configure");
    bad.ack_latest_configure(61).expect("ack");
    bad.commit_solid(61, GREEN, 40, 30)
        .expect("map parent popup");
    let positioner = bad.create_positioner(&parent_spec);
    bad.create_popup(62, 61, &positioner).expect("child popup");
    bad.commit_empty(62).expect("child initial");
    bad.wait_popup_configure(62, 1, T).expect("configure");
    bad.wait_configure(62, 1, T).expect("xdg configure");
    bad.ack_latest_configure(62).expect("ack");
    bad.destroy_popup(61).expect("out-of-order destroy");
    let (code, message) = bad.wait_protocol_error(T).expect("topmost error");
    assert_eq!(code, 2, "xdg_wm_base.not_the_topmost_popup: {message}");

    sess.wait_status(
        |s| s.get("active_connections").is_some_and(|v| v == "1"),
        T,
        "only good client remains",
    );
    good.commit_solid(1, BLUE, 100, 80).expect("good commit");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, BLUE)]),
        "good client continues",
    );
    sess.quit();
}

#[test]
fn hierarchy_worker_kill_recovery_preserves_pixels_hierarchy_and_connection() {
    let (mut sess, mut client) = launch_unmanaged(false);
    client.create_toplevel(1, "pikes.recover").expect("create");
    client
        .set_window_geometry(1, 10, 8, 80, 60)
        .expect("geometry");
    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("configure");
    client.ack_latest_configure(1).expect("ack");
    client
        .commit_pattern(1, 3, 100, 80)
        .expect("pattern commit");

    client.create_subsurface(2, 1).expect("subsurface");
    client
        .subsurface_set_position(2, 5, 5)
        .expect("subsurface position");
    client
        .commit_solid(2, GREEN, 20, 15)
        .expect("subsurface commit");
    client.commit_empty(1).expect("parent commit");

    let popup_spec = PositionerSpec {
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
    let configure = open_popup(&mut client, 3, 1, &popup_spec).expect("popup");
    assert_eq!(configure, (20, 20, 30, 20));
    client.commit_solid(3, BLUE, 30, 20).expect("popup map");

    let pattern = pattern_pixels(3, 100, 80);
    let expected = expected_scene(&[
        OracleLayer::window(0, 0, 80, 60, 10, 8, 100, 80, pattern.clone()),
        OracleLayer::solid(-5, -3, 20, 15, GREEN).clipped(0, 0, 80, 60),
        OracleLayer::solid(20, 20, 30, 20, BLUE),
    ]);
    wait_output(&sess, &expected, "hierarchy before kill");
    let status = sess.status();
    let connections = status["active_connection_ids"].clone();
    let accepted = status["accepted_connections"].clone();
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "hierarchy restored");
    let status = sess.status();
    assert_eq!(status["active_connection_ids"], connections);
    assert_eq!(status["accepted_connections"], accepted);
    assert_ne!(sess.worker_pid(), pid0);

    client
        .commit_solid(3, YELLOW, 30, 20)
        .expect("popup update after recovery");
    let expected = expected_scene(&[
        OracleLayer::window(0, 0, 80, 60, 10, 8, 100, 80, pattern),
        OracleLayer::solid(-5, -3, 20, 15, GREEN).clipped(0, 0, 80, 60),
        OracleLayer::solid(20, 20, 30, 20, YELLOW),
    ]);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "popup updated after recovery");
    assert_eq!(sess.status()["accepted_connections"], accepted);
    sess.quit();
}

#[test]
fn wm_hidden_workspace_retains_hierarchy_and_dismisses_grabbing_popup() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect wm client");
    client.create_toplevel(1, "pikes.wm.hier").expect("create");
    client
        .set_window_geometry(1, 16, 16, 320, 240)
        .expect("wm geometry");
    client.commit_empty(1).expect("initial commit");
    client.wait_configure(1, 1, T).expect("initial configure");
    client.ack_latest_configure(1).expect("ack");
    client
        .commit_pattern(1, 9, 352, 272)
        .expect("wm map commit");
    let pattern = pattern_pixels(9, 352, 272);
    let background = expected_scene(&[OracleLayer::window(
        0,
        0,
        320,
        240,
        16,
        16,
        352,
        272,
        pattern.clone(),
    )]);
    wait_output(&sess, &background, "wm geometry mapped");
    let status = sess.status();
    let layout = parse_wm_layout(&status).expect("wm layout");
    assert_eq!(layout.len(), 1);
    assert_eq!((layout[0].x, layout[0].y), (0, 0));
    assert_eq!((layout[0].tile_w, layout[0].tile_h), (320, 240));
    assert!(layout[0].focused);

    let popup_spec = PositionerSpec {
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
    let configure = open_popup(&mut client, 2, 1, &popup_spec).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client.commit_solid(2, BLUE, 40, 30).expect("popup map");
    client.create_subsurface(3, 1).expect("subsurface");
    client
        .subsurface_set_position(3, 20, 20)
        .expect("subsurface position");
    client
        .commit_solid(3, GREEN, 30, 20)
        .expect("subsurface commit");
    client.commit_empty(1).expect("parent commit");
    let visible = expected_scene(&[
        OracleLayer::window(0, 0, 320, 240, 16, 16, 352, 272, pattern.clone()),
        OracleLayer::solid(4, 4, 30, 20, GREEN).clipped(0, 0, 320, 240),
        OracleLayer::solid(20, 20, 40, 30, BLUE),
    ]);
    wait_output(&sess, &visible, "wm hierarchy mapped");

    shortcut(&sess, MOD_ALT, KEY_2);
    sess.wait_status(
        |s| s.get("workspace").is_some_and(|v| v == "2"),
        T,
        "workspace 2",
    );
    let empty = expected_scene(&[]);
    wait_output(&sess, &empty, "workspace 2 hides hierarchy");
    // A hidden popup commit retains its snapshot without presenting.
    client
        .commit_solid(2, YELLOW, 40, 30)
        .expect("hidden popup commit");
    assert_output(&sess, &empty, "hidden popup stays hidden");

    shortcut(&sess, MOD_ALT, KEY_1);
    let restored = expected_scene(&[
        OracleLayer::window(0, 0, 320, 240, 16, 16, 352, 272, pattern.clone()),
        OracleLayer::solid(4, 4, 30, 20, GREEN).clipped(0, 0, 320, 240),
        OracleLayer::solid(20, 20, 40, 30, YELLOW),
    ]);
    wait_output(&sess, &restored, "hidden hierarchy restored");

    // A grabbing popup is dismissed on workspace switch; restoration shows the
    // remaining non-grabbing popup subtree.
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    client
        .wait_until(|s| !s.pointer_enters.is_empty(), T, "wm pointer enter")
        .expect("wm pointer enter");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    client
        .wait_until(|s| !s.pointer_buttons.is_empty(), T, "button")
        .expect("button");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    let serial = last_button_serial(&client);
    let configure = open_popup(&mut client, 4, 1, &popup_spec).expect("grabbing popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client.popup_grab(4, serial).expect("grab popup");
    client
        .commit_solid(4, WHITE, 40, 30)
        .expect("map grabbing popup");
    let with_white = expected_scene(&[
        OracleLayer::window(0, 0, 320, 240, 16, 16, 352, 272, pattern.clone()),
        OracleLayer::solid(4, 4, 30, 20, GREEN).clipped(0, 0, 320, 240),
        OracleLayer::solid(20, 20, 40, 30, YELLOW),
        OracleLayer::solid(20, 20, 40, 30, WHITE),
    ]);
    wait_output(&sess, &with_white, "grabbing popup mapped");
    shortcut(&sess, MOD_ALT, KEY_2);
    client
        .wait_popup_done(4, 1, T)
        .expect("grab dismissed on workspace switch");
    wait_output(&sess, &empty, "workspace 2 after grab dismissal");
    shortcut(&sess, MOD_ALT, KEY_1);
    wait_output(
        &sess,
        &restored,
        "workspace 1 restored without dismissed popup",
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn lock_dismisses_popups_suppresses_subsurfaces_and_restores() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel(&mut client, 1, RED, 100, 80).expect("map toplevel");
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
    let configure = open_popup(&mut client, 2, 1, &spec).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client.commit_solid(2, BLUE, 40, 30).expect("popup map");
    client.create_subsurface(3, 1).expect("subsurface");
    client.subsurface_set_position(3, 60, 10).expect("position");
    client
        .commit_solid(3, GREEN, 20, 15)
        .expect("subsurface commit");
    client.commit_empty(1).expect("parent commit");
    let visible = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(60, 10, 20, 15, GREEN).clipped(0, 0, 100, 80),
        OracleLayer::solid(20, 20, 40, 30, BLUE),
    ]);
    wait_output(&sess, &visible, "pre-lock hierarchy");

    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    client
        .wait_until(|s| !s.pointer_enters.is_empty(), T, "pointer focus")
        .expect("pointer focus");
    let pointer_enters = client.pointer_enters().len();
    let pointer_buttons = client.pointer_buttons().len();
    let keyboard_enters = client.keyboard_enters().len();
    let focus_before = sess.status()["keyboard_focus"].clone();
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T).expect("lock");
    lock.wait_locked(T).expect("locked");
    client
        .wait_popup_done(2, 1, T)
        .expect("popup dismissed on lock");
    let secure = expected_scene(&[OracleLayer::solid(0, 0, 320, 240, LOCK_COL)]);
    wait_output(&sess, &secure, "lock scene suppresses hierarchy");
    let focus_locked = sess.status()["keyboard_focus"].clone();
    assert_ne!(focus_locked, focus_before);
    ctl_ok(&sess, "synthetic-pointer-move 25 25");
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} pressed"),
    );
    ctl_ok(
        &sess,
        &format!("synthetic-pointer-button {BTN_LEFT} released"),
    );
    ctl_ok(&sess, "synthetic-key 30 pressed");
    ctl_ok(&sess, "synthetic-key 30 released");
    client.pump(Duration::from_millis(20)).expect("pump");
    assert_eq!(client.pointer_enters().len(), pointer_enters);
    assert_eq!(client.pointer_buttons().len(), pointer_buttons);
    assert_eq!(client.keyboard_enters().len(), keyboard_enters);
    assert_output(&sess, &secure, "locked output remains secure");

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    let restored = expected_scene(&[
        OracleLayer::solid(0, 0, 100, 80, RED),
        OracleLayer::solid(60, 10, 20, 15, GREEN).clipped(0, 0, 100, 80),
    ]);
    wait_output(&sess, &restored, "hierarchy restored after unlock");
    client
        .wait_until(
            |s| s.keyboard_enters.len() > keyboard_enters,
            T,
            "keyboard focus restored after unlock",
        )
        .expect("keyboard restored");
    assert!(client.protocol_error().is_none());
    sess.quit();
}
