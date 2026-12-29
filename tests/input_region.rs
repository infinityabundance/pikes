//! `wl_surface.set_input_region` layer, layer-popup, toplevel and hierarchy
//! pointer routing tests through deterministic real Wayland SHM clients.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::surface::{PositionerSpec, SurfaceClient};
use common::{
    expected_solid_scene, parse_layer_layout, parse_wm_layout, FixtureLayer, FixtureRegionRect,
    SessionProc, SolidLayer,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const ANCHOR_TOP_LEFT: u32 = 1 | 4;

const RED: [u8; 4] = [0x10, 0x20, 0xE0, 0xFF];
const BOTTOM: [u8; 4] = [0x20, 0x80, 0x20, 0xFF];
const OVERLAY: [u8; 4] = [0x70, 0x30, 0x90, 0xFF];
const POPUP: [u8; 4] = [0xE0, 0xE0, 0x10, 0xFF];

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

fn wait_pointer_focus(sess: &SessionProc, expected: &str, what: &str) -> BTreeMap<String, String> {
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        if status.get("pointer_focus").is_some_and(|f| f == expected) {
            return status;
        }
        if std::time::Instant::now() >= deadline {
            panic!(
                "timeout waiting for {what}: expected pointer_focus={expected}, got {:?}; layer_layout={:?} wm_layout={:?}",
                status.get("pointer_focus"),
                status.get("layer_layout"),
                status.get("wm_layout")
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn move_and_expect(sess: &SessionProc, x: i32, y: i32, expected: &str, what: &str) {
    ctl_ok(sess, &format!("synthetic-pointer-move {x} {y}"));
    wait_pointer_focus(sess, expected, what);
}

fn wait_layer_key(sess: &SessionProc, layer: u32, what: &str) -> String {
    let status = sess.wait_status(
        |s| {
            parse_layer_layout(s).is_ok_and(|layout| {
                layout
                    .iter()
                    .any(|entry| entry.layer == layer && entry.mapped)
            })
        },
        T,
        what,
    );
    parse_layer_layout(&status)
        .expect("parse layer_layout")
        .into_iter()
        .find(|entry| entry.layer == layer && entry.mapped)
        .expect("mapped layer entry")
        .key()
}

fn map_toplevel(client: &mut SurfaceClient, label: usize, color: [u8; 4], w: u32, h: u32) {
    client
        .create_toplevel(label, "pikes.input.toplevel")
        .expect("create toplevel");
    client.commit_empty(label).expect("initial commit");
    client.wait_configure(label, 1, T).expect("configure");
    client.ack_latest_configure(label).expect("ack");
    client
        .commit_solid(label, color, w, h)
        .expect("map toplevel");
}

fn map_layer(
    client: &mut SurfaceClient,
    label: usize,
    layer: FixtureLayer,
    w: u32,
    h: u32,
    color: [u8; 4],
    region: Option<&[FixtureRegionRect]>,
) {
    client
        .create_layer_surface(label, layer, "pikes.input.region")
        .expect("create layer");
    client.layer_set_anchor(label, ANCHOR_TOP_LEFT).unwrap();
    client.layer_set_size(label, w, h).unwrap();
    client.layer_set_exclusive_zone(label, 0).unwrap();
    client.layer_set_keyboard_interactivity(label, 0).unwrap();
    if let Some(rects) = region {
        client.set_input_region(label, rects).expect("set region");
    }
    client.commit_empty(label).expect("layer initial commit");
    client.wait_layer_configure(label, 1, T).expect("configure");
    let serial = *client
        .layer_configures(label)
        .last()
        .map(|cfg| &cfg.0)
        .expect("layer configure serial");
    client.ack_layer_configure(label, serial).unwrap();
    client.commit_solid(label, color, w, h).expect("map layer");
}

fn commit_layer_region(client: &mut SurfaceClient, label: usize, rects: &[FixtureRegionRect]) {
    client.set_input_region(label, rects).expect("set region");
    client.commit_empty(label).expect("state-only commit");
}

fn wait_pointer_focus_other(sess: &SessionProc, excluded: &[&str], what: &str) -> String {
    let status = sess.wait_status(
        |s| {
            s.get("pointer_focus")
                .is_some_and(|f| f != "-" && !excluded.contains(&f.as_str()))
        },
        T,
        what,
    );
    status["pointer_focus"].clone()
}

fn wait_pointer_focus_set(sess: &SessionProc, what: &str) -> String {
    let status = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f != "-"),
        T,
        what,
    );
    status["pointer_focus"].clone()
}

#[allow(clippy::too_many_arguments)]
fn map_toplevel_with(
    client: &mut SurfaceClient,
    label: usize,
    app_id: &str,
    color: [u8; 4],
    w: u32,
    h: u32,
    geometry: Option<(i32, i32, i32, i32)>,
    region: Option<&[FixtureRegionRect]>,
) {
    client
        .create_toplevel(label, app_id)
        .expect("create toplevel");
    if let Some((x, y, gw, gh)) = geometry {
        client
            .set_window_geometry(label, x, y, gw, gh)
            .expect("set geometry");
    }
    client.commit_empty(label).expect("initial commit");
    client.wait_configure(label, 1, T).expect("configure");
    client.ack_latest_configure(label).expect("ack");
    if let Some(rects) = region {
        client.set_input_region(label, rects).expect("set region");
    }
    client
        .commit_solid(label, color, w, h)
        .expect("map toplevel");
}

fn commit_region(client: &mut SurfaceClient, label: usize, rects: &[FixtureRegionRect]) {
    client.set_input_region(label, rects).expect("set region");
    client.commit_empty(label).expect("state-only commit");
}

fn wait_pointer_enter(client: &mut SurfaceClient, surface_id: u32, x: f64, y: f64, what: &str) {
    client
        .wait_until(
            |s| {
                s.pointer_enters
                    .last()
                    .is_some_and(|(id, px, py)| *id == surface_id && *px == x && *py == y)
            },
            T,
            what,
        )
        .unwrap_or_else(|e| panic!("timeout waiting for {what}: {e}"));
}

#[test]
fn layer_input_region_click_through_add_subtract_and_commit_updates_focus() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect client");
    map_toplevel(&mut client, 1, RED, 100, 80);
    wait_quiet(&sess, "toplevel mapped");

    // With only the toplevel mapped, its pointer-focus key is observed
    // directly from the authority status.
    ctl_ok(&sess, "synthetic-pointer-move 15 15");
    let toplevel_key = sess.wait_status(
        |s| s.get("pointer_focus").is_some_and(|f| f != "-"),
        T,
        "toplevel pointer focus",
    )["pointer_focus"]
        .clone();

    // A mapped bottom layer with the default whole-surface region wins where
    // the smaller toplevel does not cover the output.
    map_layer(
        &mut client,
        20,
        FixtureLayer::Bottom,
        320,
        240,
        BOTTOM,
        None,
    );
    let bottom_key = wait_layer_key(&sess, 1, "bottom layer mapped");
    move_and_expect(&sess, 150, 150, &bottom_key, "pointer on bottom layer");
    move_and_expect(&sess, 15, 15, &toplevel_key, "toplevel above bottom layer");

    // A top overlay with an empty input region is fully click-through: it
    // neither steals the toplevel point nor the uncovered bottom-layer point.
    map_layer(
        &mut client,
        10,
        FixtureLayer::Overlay,
        320,
        240,
        OVERLAY,
        Some(&[]),
    );
    let overlay_key = wait_layer_key(&sess, 3, "overlay layer mapped");
    assert_ne!(overlay_key, bottom_key);
    assert_ne!(overlay_key, toplevel_key);
    move_and_expect(
        &sess,
        15,
        15,
        &toplevel_key,
        "empty overlay click-through to toplevel",
    );
    move_and_expect(
        &sess,
        150,
        150,
        &bottom_key,
        "empty overlay click-through to bottom",
    );

    // A committed add rectangle limits the overlay hit area; points outside
    // it still fall through.
    commit_layer_region(&mut client, 10, &[FixtureRegionRect::add(0, 0, 100, 80)]);
    move_and_expect(
        &sess,
        15,
        15,
        &overlay_key,
        "pointer inside overlay add region",
    );
    move_and_expect(
        &sess,
        150,
        150,
        &bottom_key,
        "pointer outside overlay add region",
    );
    move_and_expect(&sess, 150, 60, &bottom_key, "x outside overlay add region");

    // A committed subtract rectangle removes a sub-area while the rest of the
    // add region keeps overlay focus.
    commit_layer_region(
        &mut client,
        10,
        &[
            FixtureRegionRect::add(0, 0, 100, 80),
            FixtureRegionRect::subtract(10, 10, 20, 20),
        ],
    );
    move_and_expect(
        &sess,
        15,
        15,
        &toplevel_key,
        "overlay subtract hole falls through",
    );
    move_and_expect(&sess, 5, 5, &overlay_key, "overlay add region outside hole");
    move_and_expect(&sess, 85, 70, &overlay_key, "overlay add region far corner");

    // Clearing the region restores the default whole-surface hit area.
    client.clear_input_region(10).expect("clear region");
    client.commit_empty(10).expect("state-only commit");
    move_and_expect(
        &sess,
        250,
        100,
        &overlay_key,
        "cleared region hits whole overlay",
    );

    // A later empty-region commit makes the mapped overlay click-through
    // again, updating pointer focus at the current pointer location.
    commit_layer_region(&mut client, 10, &[]);
    move_and_expect(
        &sess,
        250,
        100,
        &bottom_key,
        "re-emptied overlay click-through",
    );

    sess.quit();
}

#[test]
fn layer_popup_input_region_is_respected() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, false).expect("connect client");
    map_layer(&mut client, 10, FixtureLayer::Top, 200, 100, OVERLAY, None);
    let parent_key = wait_layer_key(&sess, 2, "layer parent mapped");
    move_and_expect(&sess, 45, 45, &parent_key, "pointer on layer parent");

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
    let positioner = client.create_positioner(&spec);
    client
        .create_layer_popup(10, 11, &positioner)
        .expect("create layer popup");
    client.commit_empty(11).expect("popup initial commit");
    client
        .wait_popup_configure(11, 1, T)
        .expect("popup configure");
    client.wait_configure(11, 1, T).expect("xdg configure");
    let configure = *client
        .popup_configures(11)
        .last()
        .expect("popup configure geometry");
    assert_eq!(configure, (30, 30, 60, 40));
    client.ack_latest_configure(11).expect("popup ack");

    // The popup owns only popup-local (10..30, 10..30): output (40..60,
    // 40..60). The current pointer (45,45) is inside that region.
    client
        .set_input_region(11, &[FixtureRegionRect::add(10, 10, 20, 20)])
        .expect("popup input region");
    client.commit_solid(11, POPUP, 60, 40).expect("map popup");
    let popup_key = sess.wait_status(
        |s| {
            s.get("pointer_focus")
                .is_some_and(|f| f != "-" && *f != parent_key)
        },
        T,
        "popup input region pointer focus",
    )["pointer_focus"]
        .clone();
    assert_ne!(popup_key, parent_key);

    // Inside the popup geometry but outside its input region falls through to
    // the parent layer surface.
    move_and_expect(&sess, 75, 65, &parent_key, "outside popup input region");

    // An empty popup input region is click-through even at the inside point.
    client
        .set_input_region(11, &[])
        .expect("empty popup region");
    client.commit_empty(11).expect("popup state-only commit");
    move_and_expect(&sess, 45, 45, &parent_key, "empty popup input region");

    // A committed whole-popup region restores popup pointer focus.
    client
        .set_input_region(11, &[FixtureRegionRect::add(0, 0, 60, 40)])
        .expect("full popup region");
    client.commit_empty(11).expect("popup state-only commit");
    move_and_expect(&sess, 45, 45, &popup_key, "whole popup input region");

    sess.quit();
}

#[test]
fn toplevel_input_region_click_through_add_subtract_and_commit_updates_focus() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut lower = SurfaceClient::connect(&sess.socket_path, true).expect("connect lower");
    map_toplevel_with(&mut lower, 1, "pikes.input.lower", RED, 100, 80, None, None);
    wait_quiet(&sess, "lower toplevel mapped");
    wait_pointer_focus(&sess, "-", "pointer starts unfocused");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let lower_key = wait_pointer_focus_set(&sess, "lower pointer focus");
    let lower_id = lower.surface_id(1).expect("lower id");
    wait_pointer_enter(&mut lower, lower_id, 10.0, 10.0, "lower local coordinates");

    let mut upper = SurfaceClient::connect(&sess.socket_path, true).expect("connect upper");
    map_toplevel_with(
        &mut upper,
        1,
        "pikes.input.upper",
        BOTTOM,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "upper toplevel mapped");
    let upper_id = upper.surface_id(1).expect("upper id");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let upper_key = wait_pointer_focus_other(&sess, &[&lower_key], "upper pointer focus");
    wait_pointer_enter(&mut upper, upper_id, 10.0, 10.0, "upper local coordinates");

    // An empty input region makes the mapped upper toplevel click-through at
    // the current pointer position on a state-only commit.
    upper.set_input_region(1, &[]).expect("empty upper region");
    upper
        .commit_empty(1)
        .expect("state-only empty region commit");
    wait_pointer_focus(
        &sess,
        &lower_key,
        "empty upper state-only commit click-through",
    );
    assert_eq!(
        sess.status()["keyboard_focus"],
        upper_key,
        "empty pointer region must not alter keyboard focus"
    );
    let lower_buttons = lower.pointer_buttons().len();
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    lower
        .wait_until(
            |s| s.pointer_buttons.len() >= lower_buttons + 2,
            T,
            "lower click-through buttons",
        )
        .expect("lower button events");
    upper.pump(Duration::from_millis(20)).expect("upper pump");
    assert!(
        upper.pointer_buttons().is_empty(),
        "click through empty region reached occluded client"
    );

    // A committed add rectangle captures the current pointer point and limits
    // the hit area with half-open boundaries.
    commit_region(&mut upper, 1, &[FixtureRegionRect::add(10, 10, 30, 20)]);
    wait_pointer_focus(&sess, &upper_key, "add region captures current pointer");
    move_and_expect(&sess, 5, 5, &lower_key, "outside add region falls through");
    move_and_expect(&sess, 39, 29, &upper_key, "inside add region corner");
    move_and_expect(&sess, 40, 10, &lower_key, "half-open add boundary");

    // A committed subtract rectangle removes a sub-area of the add region.
    commit_region(
        &mut upper,
        1,
        &[
            FixtureRegionRect::add(0, 0, 80, 60),
            FixtureRegionRect::subtract(20, 20, 20, 20),
        ],
    );
    move_and_expect(&sess, 25, 25, &lower_key, "subtract hole falls through");
    move_and_expect(&sess, 15, 15, &upper_key, "add region around hole");
    move_and_expect(&sess, 5, 5, &upper_key, "add region corner");
    move_and_expect(&sess, 79, 59, &upper_key, "add region far corner");
    move_and_expect(&sess, 80, 10, &lower_key, "outside add rectangle");

    // Clearing the region restores the whole-surface default.
    upper.clear_input_region(1).expect("clear region");
    upper.commit_empty(1).expect("clear state-only commit");
    wait_pointer_focus(&sess, &upper_key, "cleared region hits whole surface");
    move_and_expect(&sess, 95, 75, &upper_key, "cleared region far corner");

    // A content-only commit with an empty region updates pointer focus too.
    upper.set_input_region(1, &[]).expect("re-empty region");
    upper
        .commit_solid(1, BOTTOM, 100, 80)
        .expect("content commit empty region");
    wait_pointer_focus(
        &sess,
        &lower_key,
        "content commit empty region click-through",
    );

    // Restored region receives input events; the occluded client does not.
    commit_region(&mut upper, 1, &[FixtureRegionRect::add(20, 20, 40, 30)]);
    move_and_expect(&sess, 30, 30, &upper_key, "restored add region focus");
    wait_pointer_enter(
        &mut upper,
        upper_id,
        30.0,
        30.0,
        "upper add local coordinates",
    );
    let lower_buttons = lower.pointer_buttons().len();
    let upper_buttons = upper.pointer_buttons().len();
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    upper
        .wait_until(
            |s| s.pointer_buttons.len() >= upper_buttons + 2,
            T,
            "upper buttons",
        )
        .expect("upper button events");
    lower.pump(Duration::from_millis(20)).expect("lower pump");
    assert_eq!(
        lower.pointer_buttons().len(),
        lower_buttons,
        "occluded lower got click targeted at upper input region"
    );
    assert_eq!(
        sess.status()["keyboard_focus"],
        upper_key,
        "keyboard focus/stacking unchanged by pointer input region"
    );

    sess.quit();
}

#[test]
fn toplevel_input_region_uses_window_geometry_origin_and_commit_updates() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel_with(
        &mut client,
        1,
        "pikes.input.geom",
        RED,
        100,
        80,
        Some((10, 8, 80, 60)),
        Some(&[FixtureRegionRect::add(10, 8, 40, 30)]),
    );
    wait_quiet(&sess, "geometry toplevel mapped");
    let id = client.surface_id(1).expect("surface id");

    // Output (5,5) is surface-local (15,13) after the window geometry origin
    // (10,8); the committed region covers output x 0..40, y 0..30.
    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    wait_pointer_enter(&mut client, id, 15.0, 13.0, "geometry origin local");
    let key = wait_pointer_focus_set(&sess, "geometry origin region focus");

    // Inside window geometry but outside the local input region leaves focus.
    let leaves = client.pointer_leaves().len();
    ctl_ok(&sess, "synthetic-pointer-move 45 20");
    client
        .wait_until(
            |s| s.pointer_leaves.len() > leaves,
            T,
            "region leave inside geometry",
        )
        .expect("region leave");
    wait_pointer_focus(&sess, "-", "outside local region inside geometry");

    // Origin boundary output (0,0) maps to local (10,8), included by add.
    ctl_ok(&sess, "synthetic-pointer-move 0 0");
    wait_pointer_enter(&mut client, id, 10.0, 8.0, "origin boundary enter");
    wait_pointer_focus(&sess, &key, "origin boundary focus");

    // A subtract rectangle in surface-local coordinates excludes output
    // x 10..20, y 10..20 (local x 20..30, y 18..28).
    commit_region(
        &mut client,
        1,
        &[
            FixtureRegionRect::add(10, 8, 40, 30),
            FixtureRegionRect::subtract(20, 18, 10, 10),
        ],
    );
    move_and_expect(&sess, 15, 15, "-", "geometry-origin subtract hole");

    // Clearing the region on a state-only commit refreshes at the current
    // pointer (inside geometry) to the whole window geometry.
    client.clear_input_region(1).expect("clear region");
    client.commit_empty(1).expect("clear commit");
    wait_pointer_focus(&sess, &key, "cleared geometry region refresh");
    move_and_expect(&sess, 5, 5, &key, "cleared geometry whole surface");

    // Buffer shadow outside window geometry remains non-interactive.
    let leaves = client.pointer_leaves().len();
    ctl_ok(&sess, "synthetic-pointer-move 90 70");
    client
        .wait_until(|s| s.pointer_leaves.len() > leaves, T, "shadow leave")
        .expect("shadow leave");
    wait_pointer_focus(&sess, "-", "shadow outside window geometry");

    // A new local region excluding the current pointer refreshes immediately
    // without a pointer move; inside its origin-mapped rect focuses again.
    move_and_expect(
        &sess,
        5,
        5,
        &key,
        "whole geometry focus before narrow region",
    );
    commit_region(&mut client, 1, &[FixtureRegionRect::add(40, 30, 10, 10)]);
    wait_pointer_focus(&sess, "-", "narrow region excludes current pointer");
    move_and_expect(&sess, 32, 24, &key, "narrow origin-mapped region focus");
    wait_pointer_enter(&mut client, id, 42.0, 32.0, "narrow origin local");

    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn hierarchy_subsurface_and_popup_input_regions_use_local_origins() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel_with(
        &mut client,
        1,
        "pikes.input.hierarchy",
        RED,
        120,
        100,
        Some((10, 8, 100, 80)),
        None,
    );
    wait_quiet(&sess, "hierarchy parent mapped");
    let parent_id = client.surface_id(1).expect("parent id");

    // Child visible mapping starts at clipped output (0,0) with shifted origin
    // (5,3); its local region add(10,8,10,10) covers output (5..15, 5..15).
    client.create_subsurface(2, 1).expect("subsurface");
    client
        .subsurface_set_position(2, 5, 5)
        .expect("subsurface position");
    client
        .set_input_region(2, &[FixtureRegionRect::add(10, 8, 10, 10)])
        .expect("subsurface region");
    client
        .commit_solid(2, BOTTOM, 40, 30)
        .expect("child commit");
    client.commit_empty(1).expect("parent commit");
    wait_quiet(&sess, "subsurface mapped");
    let child_id = client.surface_id(2).expect("child id");

    // Popup mapping at parent window-relative (30,30) with its own window
    // geometry origin (5,4) and local region add(10,10,10,10) covers output
    // (35..45, 36..46).
    let spec = PositionerSpec {
        width: 40,
        height: 30,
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
    let positioner = client.create_positioner(&spec);
    client.create_popup(3, 1, &positioner).expect("popup");
    client.commit_empty(3).expect("popup initial commit");
    client
        .wait_popup_configure(3, 1, T)
        .expect("popup configure");
    client.wait_configure(3, 1, T).expect("xdg configure");
    let configure = *client
        .popup_configures(3)
        .last()
        .expect("popup configure geometry");
    assert_eq!(configure, (30, 30, 40, 30));
    client.ack_latest_configure(3).expect("popup ack");
    client
        .set_window_geometry(3, 5, 4, 30, 20)
        .expect("popup geometry");
    client
        .set_input_region(3, &[FixtureRegionRect::add(10, 10, 10, 10)])
        .expect("popup region");
    client.commit_solid(3, OVERLAY, 40, 30).expect("popup map");
    wait_quiet(&sess, "popup mapped");
    let popup_id = client.surface_id(3).expect("popup id");

    // Parent window-geometry origin maps output (80,70) to local (90,78).
    ctl_ok(&sess, "synthetic-pointer-move 80 70");
    wait_pointer_enter(&mut client, parent_id, 90.0, 78.0, "parent geometry local");
    let parent_key = wait_pointer_focus_set(&sess, "parent focus");

    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    wait_pointer_enter(&mut client, child_id, 15.0, 13.0, "child local region");
    let child_key = wait_pointer_focus_other(&sess, &[&parent_key], "child focus");
    move_and_expect(&sess, 15, 5, &parent_key, "child half-open region boundary");
    move_and_expect(&sess, 10, 10, &child_key, "child region interior");

    ctl_ok(&sess, "synthetic-pointer-move 36 37");
    wait_pointer_enter(&mut client, popup_id, 11.0, 11.0, "popup local region");
    let popup_key = wait_pointer_focus_other(&sess, &[&parent_key, &child_key], "popup focus");
    move_and_expect(
        &sess,
        34,
        35,
        &parent_key,
        "outside popup region falls through",
    );
    move_and_expect(&sess, 36, 37, &popup_key, "popup region re-entered");

    // State-only commits on a synchronized subsurface and its parent update
    // child region hit testing; empty region falls through to the parent.
    client.set_input_region(2, &[]).expect("empty child region");
    client.commit_empty(2).expect("child state-only commit");
    client.commit_empty(1).expect("parent state-only commit");
    move_and_expect(
        &sess,
        10,
        10,
        &parent_key,
        "empty child region click-through",
    );
    client
        .set_input_region(2, &[FixtureRegionRect::add(10, 8, 10, 10)])
        .expect("restore child region");
    client.commit_empty(2).expect("child restore commit");
    client.commit_empty(1).expect("parent restore commit");
    move_and_expect(&sess, 10, 10, &child_key, "restored child region");

    // State-only popup region updates refresh pointer focus at the current
    // pointer without another buffer commit.
    move_and_expect(&sess, 36, 37, &popup_key, "popup before empty commit");
    client.set_input_region(3, &[]).expect("empty popup region");
    client.commit_empty(3).expect("popup state-only commit");
    wait_pointer_focus(&sess, &parent_key, "empty popup click-through at pointer");
    client
        .set_input_region(3, &[FixtureRegionRect::add(10, 10, 10, 10)])
        .expect("restore popup region");
    client.commit_empty(3).expect("popup restore commit");
    wait_pointer_focus(&sess, &popup_key, "restored popup region at pointer");

    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn wm_toplevel_input_region_refreshes_on_content_and_state_commits() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect client");
    map_toplevel_with(&mut client, 1, "pikes.input.wm", RED, 320, 240, None, None);
    let status = sess.wait_status(
        |s| parse_wm_layout(s).is_ok_and(|layout| layout.len() == 1),
        T,
        "wm toplevel mapped",
    );
    let layout = parse_wm_layout(&status).expect("wm layout");
    assert_eq!(layout.len(), 1);
    let key = layout[0].key();

    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    wait_pointer_focus(&sess, &key, "wm whole toplevel focus");

    // Content-only fast-path commit with an empty region updates focus at the
    // current pointer without moving it.
    client.set_input_region(1, &[]).expect("empty region");
    client
        .commit_solid_callback(1, BOTTOM, 320, 240, 1)
        .expect("content commit empty region");
    client.wait_callback(1, T).expect("content commit callback");
    wait_pointer_focus(&sess, "-", "wm content commit empty click-through");

    // Content-only commit with an add region updates the tile hit test.
    client
        .set_input_region(1, &[FixtureRegionRect::add(20, 20, 60, 40)])
        .expect("add region");
    client
        .commit_solid_callback(1, RED, 320, 240, 2)
        .expect("content commit add region");
    client.wait_callback(2, T).expect("add commit callback");
    assert_eq!(
        sess.status()["pointer_focus"],
        "-",
        "current pointer outside committed add region"
    );
    move_and_expect(&sess, 30, 30, &key, "wm add region interior");

    // State-only commit excluding the current pointer refreshes immediately.
    commit_region(&mut client, 1, &[FixtureRegionRect::add(100, 100, 10, 10)]);
    wait_pointer_focus(&sess, "-", "wm state-only region excludes pointer");
    move_and_expect(&sess, 105, 105, &key, "wm narrow add region interior");

    // Content-only commit with an unchanged region keeps pointer focus.
    client
        .commit_solid_callback(1, BOTTOM, 320, 240, 3)
        .expect("content commit unchanged region");
    client
        .wait_callback(3, T)
        .expect("unchanged commit callback");
    assert_eq!(
        sess.status()["pointer_focus"],
        key,
        "unchanged region content commit keeps pointer focus"
    );

    // State-only clear restores the whole tile at the current pointer.
    client.clear_input_region(1).expect("clear region");
    client.commit_empty(1).expect("clear commit");
    wait_quiet(&sess, "wm region cleared");
    move_and_expect(&sess, 5, 5, &key, "wm cleared whole tile focus");

    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn toplevel_input_region_survives_worker_recovery() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut lower = SurfaceClient::connect(&sess.socket_path, true).expect("connect lower");
    map_toplevel_with(
        &mut lower,
        1,
        "pikes.input.recover.lower",
        RED,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "lower mapped");
    let mut upper = SurfaceClient::connect(&sess.socket_path, true).expect("connect upper");
    map_toplevel_with(
        &mut upper,
        1,
        "pikes.input.recover.upper",
        BOTTOM,
        100,
        80,
        None,
        Some(&[]),
    );
    wait_quiet(&sess, "upper mapped empty region");
    let expected = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 100,
            tile_h: 80,
            src_w: 100,
            src_h: 80,
            color: RED,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 100,
            tile_h: 80,
            src_w: 100,
            src_h: 80,
            color: BOTTOM,
        },
    ]);
    sess.wait_output_raw(1, &expected, T, "empty-region scene mapped");
    ctl_ok(&sess, "synthetic-pointer-move 30 30");
    let lower_key = wait_pointer_focus_set(&sess, "lower focus under empty upper");

    let status = sess.status();
    let connections = status["active_connection_ids"].clone();
    let accepted = status["accepted_connections"].clone();
    let epoch0 = sess.epoch();
    let pid0 = sess.worker_pid();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch0 + 1, T);
    sess.wait_output_raw(epoch0 + 1, &expected, T, "scene restored after kill");
    assert_ne!(sess.worker_pid(), pid0);
    let status = sess.status();
    assert_eq!(status["active_connection_ids"], connections);
    assert_eq!(status["accepted_connections"], accepted);

    // Commit-state region still routes clicks through the upper toplevel to
    // the original lower connection after worker replacement.
    move_and_expect(&sess, 10, 10, &lower_key, "empty upper after recovery");
    upper
        .set_input_region(1, &[FixtureRegionRect::add(10, 10, 30, 30)])
        .expect("post-recovery region");
    upper.commit_empty(1).expect("post-recovery state commit");
    let upper_key =
        wait_pointer_focus_other(&sess, &[&lower_key], "upper region restored after recovery");
    assert_eq!(
        sess.status()["accepted_connections"],
        accepted,
        "recovery preserved original client connection"
    );
    assert_ne!(upper_key, lower_key);

    sess.quit();
}

#[test]
fn toplevel_input_region_overflow_fails_closed_and_recovers() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut lower = SurfaceClient::connect(&sess.socket_path, true).expect("connect lower");
    map_toplevel_with(
        &mut lower,
        1,
        "pikes.input.overflow.lower",
        RED,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "overflow lower mapped");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let lower_key = wait_pointer_focus_set(&sess, "overflow lower focus");

    let mut upper = SurfaceClient::connect(&sess.socket_path, true).expect("connect upper");
    map_toplevel_with(
        &mut upper,
        1,
        "pikes.input.overflow.upper",
        BOTTOM,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "overflow upper mapped");
    let upper_id = upper.surface_id(1).expect("upper id");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let upper_key = wait_pointer_focus_other(&sess, &[&lower_key], "overflow upper focus");
    wait_pointer_enter(&mut upper, upper_id, 10.0, 10.0, "upper before overflow");
    assert_eq!(sess.status()["last_worker_error"], "-");

    // 64 adds cover the whole window and the 65th op is a subtract of the same
    // area. Dropping that subtract (the old truncation) would leave an
    // over-inclusive clickable region; overflow must fail closed instead.
    let mut rects: Vec<FixtureRegionRect> = (0..64)
        .map(|_| FixtureRegionRect::add(0, 0, 100, 80))
        .collect();
    rects.push(FixtureRegionRect::subtract(0, 0, 100, 80));
    commit_region(&mut upper, 1, &rects);
    wait_pointer_focus(&sess, &lower_key, "overflow region click-through to lower");
    let status = sess.status();
    assert!(
        status["last_worker_error"].contains("input region overflow"),
        "overflow error not surfaced: {:?}",
        status["last_worker_error"]
    );
    assert!(
        upper.protocol_error().is_none(),
        "overflow must not disconnect the client"
    );

    // The overflowed window receives no clicks; the lower window receives them.
    let lower_buttons = lower.pointer_buttons().len();
    let upper_buttons = upper.pointer_buttons().len();
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    lower
        .wait_until(
            |s| s.pointer_buttons.len() >= lower_buttons + 2,
            T,
            "overflow click-through lower buttons",
        )
        .expect("lower button events");
    upper.pump(Duration::from_millis(20)).expect("upper pump");
    assert_eq!(
        upper.pointer_buttons().len(),
        upper_buttons,
        "overflowed window received click-through input"
    );

    // A fresh valid region restores target focus/routing and clearing restores
    // the whole-surface default.
    commit_region(&mut upper, 1, &[FixtureRegionRect::add(10, 10, 30, 20)]);
    move_and_expect(&sess, 20, 20, &upper_key, "valid region restores upper");
    move_and_expect(&sess, 60, 60, &lower_key, "valid region outside");
    upper.clear_input_region(1).expect("clear overflow region");
    upper.commit_empty(1).expect("clear overflow commit");
    move_and_expect(
        &sess,
        60,
        60,
        &upper_key,
        "cleared region restores whole surface",
    );

    sess.quit();
}

#[test]
fn toplevel_input_region_nonpositive_ops_after_cap_do_not_overflow() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut lower = SurfaceClient::connect(&sess.socket_path, true).expect("connect lower");
    map_toplevel_with(
        &mut lower,
        1,
        "pikes.input.nonpositive.lower",
        RED,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "nonpositive lower mapped");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let lower_key = wait_pointer_focus_set(&sess, "nonpositive lower focus");

    let mut upper = SurfaceClient::connect(&sess.socket_path, true).expect("connect upper");
    map_toplevel_with(
        &mut upper,
        1,
        "pikes.input.nonpositive.upper",
        BOTTOM,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "nonpositive upper mapped");
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    let upper_key = wait_pointer_focus_other(&sess, &[&lower_key], "nonpositive upper focus");

    // 64 positive adds plus many non-positive add/subtract operations must stay
    // exact: non-positive ops are protocol no-ops and never overflow the cap.
    let mut rects: Vec<FixtureRegionRect> = (0..64)
        .map(|_| FixtureRegionRect::add(0, 0, 50, 50))
        .collect();
    for i in 0..150 {
        if i % 2 == 0 {
            rects.push(FixtureRegionRect::add(0, 0, 0, 50));
        } else {
            rects.push(FixtureRegionRect::subtract(0, 0, 50, -1));
        }
    }
    commit_region(&mut upper, 1, &rects);
    assert_eq!(sess.status()["last_worker_error"], "-");
    move_and_expect(&sess, 25, 25, &upper_key, "inner add region exact");
    move_and_expect(&sess, 75, 75, &lower_key, "outside add region");
    assert_eq!(
        sess.status()["last_worker_error"],
        "-",
        "non-positive ops must not report overflow"
    );
    assert!(upper.protocol_error().is_none());

    sess.quit();
}

#[test]
fn toplevel_input_region_positive_ops_beyond_cap_fail_closed_and_bounded() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut lower = SurfaceClient::connect(&sess.socket_path, true).expect("connect lower");
    map_toplevel_with(
        &mut lower,
        1,
        "pikes.input.bound.lower",
        RED,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "bounded lower mapped");
    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    let lower_key = wait_pointer_focus_set(&sess, "bounded lower focus");

    let mut upper = SurfaceClient::connect(&sess.socket_path, true).expect("connect upper");
    map_toplevel_with(
        &mut upper,
        1,
        "pikes.input.bound.upper",
        BOTTOM,
        100,
        80,
        None,
        None,
    );
    wait_quiet(&sess, "bounded upper mapped");
    ctl_ok(&sess, "synthetic-pointer-move 5 5");
    let upper_key = wait_pointer_focus_other(&sess, &[&lower_key], "bounded upper focus");

    // 65 positive adds overflow and fail closed even though the first 64 would
    // have accepted the point.
    let adds65: Vec<FixtureRegionRect> = (0..65)
        .map(|_| FixtureRegionRect::add(0, 0, 10, 10))
        .collect();
    commit_region(&mut upper, 1, &adds65);
    wait_pointer_focus(&sess, &lower_key, "65 adds click-through");
    assert!(sess.status()["last_worker_error"].contains("input region overflow"));

    // Many more positive operations stay bounded and fail closed without
    // panicking or disconnecting the client.
    let mut many: Vec<FixtureRegionRect> = (0..70)
        .map(|_| FixtureRegionRect::add(0, 0, 100, 80))
        .collect();
    for _ in 0..70 {
        many.push(FixtureRegionRect::subtract(10, 10, 20, 20));
    }
    commit_region(&mut upper, 1, &many);
    move_and_expect(&sess, 50, 50, &lower_key, "bounded overflow click-through");
    assert!(sess.status()["last_worker_error"].contains("input region overflow"));
    assert!(upper.protocol_error().is_none());

    // A valid region still restores the target afterwards.
    commit_region(&mut upper, 1, &[FixtureRegionRect::add(0, 0, 100, 80)]);
    move_and_expect(&sess, 50, 50, &upper_key, "valid region after many ops");

    sess.quit();
}
