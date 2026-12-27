//! Reviewer P0/P1 surface hierarchy tests: xdg popups, wl_subsurfaces, xdg
//! window geometry and minimal client-side xdg-decoration negotiation through
//! real Wayland SHM clients and an independent clipped/scrolled scene oracle.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::surface::{expected_scene, pattern_pixels, OracleLayer, PositionerSpec, SurfaceClient};
use common::{parse_wm_layout, LockFixtureClient, SessionProc};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BTN_LEFT: u32 = 272;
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
        (surface_id, 5.0, 5.0),
        "window-relative pointer coordinates"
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
    assert_eq!(client.pointer_enters()[1], (surface_id, 119.0, 79.0));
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
    assert_eq!(client.pointer_enters()[2], (surface_id, 99.0, 59.0));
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
    // Keyboard focus remains on the toplevel.
    assert_eq!(
        client.keyboard_enters().last().copied(),
        Some(toplevel_id),
        "popup never takes keyboard focus"
    );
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
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "popup dismissed",
    );

    // Escape dismisses a fresh grabbed popup.
    ctl_ok(&sess, "synthetic-pointer-move 25 25");
    client.pump(Duration::from_millis(10)).expect("pump");
    let configure = open_popup(&mut client, 3, 1, &spec).expect("open popup 2");
    assert_eq!(configure, (20, 20, 40, 30));
    let popup3_id = client.surface_id(3).expect("popup 3 id");
    let serial = last_button_serial(&client);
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
    assert_eq!(
        *client.pointer_enters().last().unwrap(),
        (popup3_id, 5.0, 5.0)
    );
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} pressed"));
    ctl_ok(&sess, &format!("synthetic-key {KEY_ESC} released"));
    client.wait_popup_done(3, 1, T).expect("popup_done escape");
    wait_output(
        &sess,
        &expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]),
        "popup dismissed by escape",
    );

    // Parent unmap retires dependent surfaces with popup_done.
    let configure = open_popup(&mut client, 4, 1, &spec).expect("open popup 3");
    assert_eq!(configure, (20, 20, 40, 30));
    let popup4_id = client.surface_id(4).expect("popup 4 id");
    let serial = last_button_serial(&client);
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
    client.commit_null(1).expect("unmap parent");
    client
        .wait_popup_done(4, 1, T)
        .expect("popup_done parent unmap");
    wait_output(&sess, &expected_scene(&[]), "parent unmap retires popup");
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
fn xdg_decoration_client_side_negotiation() {
    let (mut sess, mut client) = launch_unmanaged(false);
    client.create_toplevel(1, "pikes.decor").expect("create");
    client.create_decoration(1).expect("create decoration");
    client
        .wait_decoration_configure(1, 1, T)
        .expect("decoration configure");
    assert_eq!(
        client.decoration_configures(1),
        vec![1],
        "Pikes advertises client_side only"
    );
    // Requesting server-side decoration never claims SSD: the effective mode
    // stays client_side and no extra decoration configure is emitted.
    client
        .set_decoration_mode(1, false)
        .expect("request server side");
    client.pump(Duration::from_millis(20)).expect("pump");
    assert_eq!(client.decoration_configures(1), vec![1]);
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
    let base = client.configure_serials(1).len();
    client
        .set_decoration_mode(1, true)
        .expect("request client side");
    client
        .wait_configure(1, base + 1, T)
        .expect("xdg configure after set_mode");
    assert_eq!(client.decoration_configures(1), vec![1]);
    let base = client.configure_serials(1).len();
    client
        .unset_decoration_mode(1)
        .expect("unset decoration mode");
    client
        .wait_configure(1, base + 1, T)
        .expect("xdg configure after unset_mode");
    assert_eq!(client.decoration_configures(1), vec![1]);
    client.ack_latest_configure(1).expect("ack configure");
    client.destroy_surface_group(1).expect("destroy");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn hierarchy_invalid_requests_rejected_without_harming_other_clients() {
    let (mut sess, mut good) = launch_unmanaged(false);
    map_toplevel(&mut good, 1, RED, 100, 80).expect("map good");
    let red = expected_scene(&[OracleLayer::solid(0, 0, 100, 80, RED)]);
    wait_output(&sess, &red, "good toplevel");

    // Invalid popup grab serial.
    let mut bad = SurfaceClient::connect(&sess.socket_path, true).expect("connect grab");
    map_toplevel(&mut bad, 10, BLUE, 80, 60).expect("map grab parent");
    let spec = PositionerSpec::default();
    let positioner = bad.create_positioner(&spec);
    bad.create_popup(11, 10, &positioner).expect("popup");
    bad.commit_empty(11).expect("initial popup commit");
    bad.wait_popup_configure(11, 1, T).expect("configure");
    bad.wait_configure(11, 1, T).expect("xdg configure");
    bad.ack_latest_configure(11).expect("ack");
    bad.popup_grab(11, 0).expect("send invalid grab");
    let (code, message) = bad.wait_protocol_error(T).expect("invalid_grab error");
    assert_eq!(code, 0, "xdg_popup.invalid_grab: {message}");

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
