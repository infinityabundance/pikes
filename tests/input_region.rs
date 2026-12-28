//! `wl_surface.set_input_region` layer and layer-popup pointer routing tests
//! through deterministic real Wayland SHM clients.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::surface::{PositionerSpec, SurfaceClient};
use common::{parse_layer_layout, FixtureLayer, FixtureRegionRect, SessionProc};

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
