//! M1.3 layer-shell protocol, exclusive-zone, stacking and input routing tests
//! using deterministic real Wayland SHM clients (no panel binary). The real
//! unmodified `waybar` panel court is `tests/layer_court.rs` via
//! `./lab/run layer-court`.

mod common;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use common::{
    expected_empty_output, expected_solid_scene, parse_layer_layout, parse_usable_area,
    parse_wm_layout, wait_until, FixtureLayer, LayerFixtureClient, SessionProc, SolidLayer,
    WmFixtureClient, WmLayoutEntry,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const KEY_A: u32 = 30;
const KEY_B: u32 = 48;
const KEY_2: u32 = 3;
const KEY_H: u32 = 35;
const MOD_ALT: u32 = 8;

const ANCHOR_TOP: u32 = 1;
const ANCHOR_BOTTOM: u32 = 2;
const ANCHOR_LEFT: u32 = 4;
const ANCHOR_RIGHT: u32 = 8;
const ANCHOR_TOP_LEFT: u32 = ANCHOR_TOP | ANCHOR_LEFT;
const ANCHOR_TOP_SIDES: u32 = ANCHOR_TOP | ANCHOR_LEFT | ANCHOR_RIGHT;
const ANCHOR_BOTTOM_SIDES: u32 = ANCHOR_BOTTOM | ANCHOR_LEFT | ANCHOR_RIGHT;

const PANEL_COL: [u8; 4] = [0x1A, 0x2B, 0x3C, 0xFF];
const PANEL_COL2: [u8; 4] = [0x3C, 0x2B, 0x1A, 0xFF];
const BOTTOM_COL: [u8; 4] = [0x0A, 0x0B, 0x0C, 0xFF];
const TOP2_COL: [u8; 4] = [0x50, 0x60, 0x70, 0xFF];
const WIN_COL: [u8; 4] = [0x70, 0x80, 0x90, 0xFF];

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

fn synth_key(sess: &SessionProc, keycode: u32) -> String {
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    std::thread::sleep(Duration::from_millis(5));
    assert!(
        press.contains("applied") || press.contains("consumed") || press.contains("no-focus"),
        "key press unexpected: {press}"
    );
    assert!(
        release.contains("applied") || release.contains("consumed") || release.contains("no-focus"),
        "key release unexpected: {release}"
    );
    press
}

fn shortcut(sess: &SessionProc, depressed: u32, keycode: u32) {
    synth_modifiers(sess, depressed);
    let press = ctl_ok(sess, &format!("synthetic-key {keycode} pressed"));
    assert!(
        press.contains("consumed"),
        "bound key not consumed: {press}"
    );
    let release = ctl_ok(sess, &format!("synthetic-key {keycode} released"));
    assert!(
        release.contains("consumed"),
        "bound key release not consumed: {release}"
    );
    synth_modifiers(sess, 0);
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

fn wait_stable_output<F: FnMut(&[u8]) -> bool>(
    sess: &SessionProc,
    min_epoch: u64,
    timeout: Duration,
    mut accept: F,
    what: &str,
) -> Vec<u8> {
    let deadline = Instant::now() + timeout;
    let mut last: Option<Vec<u8>> = None;
    loop {
        let status = sess.status();
        let quiet = status.get("phase").is_some_and(|v| v == "running")
            && status.get("restoring").is_some_and(|v| v == "0")
            && status.get("in_flight").is_some_and(|v| v == "0")
            && status.get("pending_callbacks").is_some_and(|v| v == "0");
        if quiet {
            if let Some((hdr, pixels)) = sess.read_output() {
                if hdr.epoch >= min_epoch && hdr.seq > 0 && accept(&pixels) {
                    if last.as_ref() == Some(&pixels) {
                        return pixels;
                    }
                    last = Some(pixels);
                } else {
                    last = None;
                }
            }
        } else {
            last = None;
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for stable output {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_output_equal(sess: &SessionProc, expected: &[u8], what: &str) -> Vec<u8> {
    wait_stable_output(sess, 1, T, |p| p == expected, what)
}

fn wait_layer_layout<F: FnMut(&[common::LayerLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<common::LayerLayoutEntry>) {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_layer_layout(&status).expect("parse layer_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for layer layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

fn wait_wm_layout<F: FnMut(&[WmLayoutEntry]) -> bool>(
    sess: &SessionProc,
    mut pred: F,
    what: &str,
) -> (BTreeMap<String, String>, Vec<WmLayoutEntry>) {
    let deadline = Instant::now() + T;
    loop {
        let status = sess.status();
        let layout = parse_wm_layout(&status).expect("parse wm_layout");
        if pred(&layout) {
            return (status, layout);
        }
        if Instant::now() >= deadline {
            panic!("timeout waiting for wm layout: {what}; status={status:?}");
        }
        std::thread::sleep(Duration::from_millis(3));
    }
}

#[allow(clippy::too_many_arguments)]
fn handshake_map(
    client: &mut LayerFixtureClient,
    anchor: u32,
    req_w: u32,
    req_h: u32,
    zone: i32,
    kb: u32,
    color: [u8; 4],
    buf_w: u32,
    buf_h: u32,
) -> common::LayerConfigureRecord {
    client.set_anchor(anchor);
    client.set_size(req_w, req_h);
    client.set_exclusive_zone(zone);
    client.set_keyboard_interactivity(kb);
    let configure = client.handshake(T).expect("layer handshake");
    client
        .commit_solid(color, buf_w, buf_h, T)
        .expect("layer solid frame");
    configure
}

#[test]
fn layer_shell_handshake_configure_ack_errors_and_lifecycle() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut panel =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
            .expect("connect panel");
    panel.set_anchor(ANCHOR_TOP_SIDES);
    panel.set_size(0, 24);
    panel.set_exclusive_zone(24);
    panel.set_keyboard_interactivity(0);
    let configure = panel.handshake(T).expect("panel handshake");
    assert_eq!((configure.width, configure.height), (320, 24));
    assert_ne!(configure.serial, 0);
    panel
        .commit_solid(PANEL_COL, 320, 24, T)
        .expect("panel buffer");
    let (status, layout) = wait_layer_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].mapped
                && l[0].configured
                && l[0].initial_configured
                && l[0].layer == 2
                && l[0].x == 0
                && l[0].y == 0
                && l[0].width == 320
                && l[0].height == 24
                && l[0].exclusive_zone == 24
        },
        "panel mapped and configured",
    );
    let panel_key = layout[0].key();
    assert_eq!(layout[0].keyboard, 0);
    assert_eq!(layout[0].acked_serial, Some(configure.serial));
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 216));
    assert_eq!(status["layer_count"], "1");
    assert_eq!(status["layer_mapped"], "1");
    assert_eq!(status["layer_configured"], "1");
    let expected_panel = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 24,
        src_w: 320,
        src_h: 24,
        color: PANEL_COL,
    }]);
    wait_output_equal(&sess, &expected_panel, "panel exact pixels");

    // Unmap (null buffer): layer leaves the scene but preserves protocol
    // identity and registry entry; remap requires a fresh configure/ack.
    panel.unmap().expect("unmap panel");
    let (status, layout) = wait_layer_layout(
        &sess,
        |l| l.len() == 1 && !l[0].mapped && !l[0].initial_configured && !l[0].configured,
        "panel unmapped",
    );
    assert_eq!(layout[0].key(), layout[0].key());
    assert_eq!(status["layer_count"], "1");
    assert_eq!(status["layer_mapped"], "0");
    assert_eq!(status["usable_area"], "0,0,320,240");
    wait_output_equal(&sess, &expected_empty_output(), "panel unmapped output");

    let before_remap_serial = layout[0].serial;
    let remap_cfg = {
        panel.set_anchor(ANCHOR_TOP_SIDES);
        panel.set_size(0, 24);
        panel.set_exclusive_zone(24);
        panel.set_keyboard_interactivity(0);
        panel.handshake(T).expect("remap handshake")
    };
    assert!(remap_cfg.serial > before_remap_serial);
    assert_eq!((remap_cfg.width, remap_cfg.height), (320, 24));
    panel
        .commit_solid(PANEL_COL, 320, 24, T)
        .expect("remap buffer");
    let (status, layout) = wait_layer_layout(
        &sess,
        |l| l.len() == 1 && l[0].mapped && l[0].configured && l[0].width == 320,
        "panel remapped",
    );
    assert_eq!(layout[0].key(), panel_key);
    assert_eq!(status["accepted_connections"], "1");
    wait_output_equal(&sess, &expected_panel, "panel remapped output");

    // Buffer before initial configure is a protocol error.
    {
        let mut bad =
            LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
                .expect("connect bad-initial");
        bad.set_anchor(ANCHOR_TOP_LEFT);
        bad.set_size(80, 30);
        bad.begin_solid(PANEL_COL, 80, 30)
            .expect("bad initial buffer");
        let (code, msg) = bad.wait_protocol_error(T).expect("initial buffer error");
        assert_eq!(code, 0);
        assert!(msg.contains("before initial configure"), "msg={msg}");
    }
    // Buffer before configure ack is a protocol error.
    {
        let mut bad =
            LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
                .expect("connect bad-ack");
        bad.set_anchor(ANCHOR_TOP_LEFT);
        bad.set_size(80, 30);
        bad.commit_bufferless().expect("bufferless commit");
        bad.wait_configure_count(1, T).expect("initial configure");
        bad.begin_solid(PANEL_COL, 80, 30).expect("unacked buffer");
        let (code, msg) = bad.wait_protocol_error(T).expect("unacked buffer error");
        assert_eq!(code, 0);
        assert!(msg.contains("before configure ack"), "msg={msg}");
    }
    // Invalid configure serial ack is a protocol error.
    {
        let mut bad =
            LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
                .expect("connect bad-serial");
        bad.set_anchor(ANCHOR_TOP_LEFT);
        bad.set_size(80, 30);
        bad.commit_bufferless().expect("bufferless commit");
        bad.wait_configure_count(1, T).expect("initial configure");
        let serial = bad.last_configure().expect("configure").serial;
        bad.ack_configure(serial + 100).expect("bad ack flush");
        let (code, msg) = bad.wait_protocol_error(T).expect("invalid serial error");
        assert_eq!(code, 0);
        assert!(msg.contains("invalid configure serial"), "msg={msg}");
    }
    // Auto-size without opposite anchors raises invalid_size on commit.
    {
        let mut bad = LayerFixtureClient::connect(
            &sess.socket_path,
            FixtureLayer::Bottom,
            "pikes-test",
            false,
        )
        .expect("connect bad-autosize");
        bad.set_anchor(ANCHOR_TOP);
        bad.set_size(0, 24);
        bad.commit_bufferless().expect("bufferless commit");
        let (code, msg) = bad.wait_protocol_error(T).expect("autosize error");
        assert_eq!(code, 1);
        assert!(msg.contains("invalid size"), "msg={msg}");
    }
    // Oversized explicit size is rejected on the request.
    {
        let mut bad = LayerFixtureClient::connect(
            &sess.socket_path,
            FixtureLayer::Bottom,
            "pikes-test",
            false,
        )
        .expect("connect oversize");
        bad.set_size(pikes::core::MAX_SURFACE_DIM + 1, 24);
        bad.flush().expect("flush oversize");
        let (code, msg) = bad.wait_protocol_error(T).expect("oversize error");
        assert_eq!(code, 1);
        assert!(msg.contains("size over limit"), "msg={msg}");
    }
    // Role conflict on a second get_layer_surface for the same surface.
    {
        let mut bad =
            LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
                .expect("connect role");
        bad.request_second_layer_surface();
        let (code, msg) = bad.wait_protocol_error(T).expect("role error");
        assert_eq!(code, 0);
        assert!(msg.contains("already has a role"), "msg={msg}");
    }
    // Surface with a committed buffer cannot become a layer surface.
    {
        let mut bad =
            LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
                .expect("connect buffered");
        bad.request_layer_on_committed_surface()
            .expect("request buffered get_layer_surface");
        let (code, msg) = bad.wait_protocol_error(T).expect("buffered error");
        assert_eq!(code, 2);
        assert!(msg.contains("buffer attached or committed"), "msg={msg}");
    }
    // Over-long namespace is rejected.
    {
        let long = "n".repeat(65);
        let mut bad =
            LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, &long, false)
                .expect("connect long namespace");
        bad.flush().expect("flush long namespace");
        let (code, msg) = bad.wait_protocol_error(T).expect("namespace error");
        assert_eq!(code, 0);
        assert!(msg.contains("namespace too long"), "msg={msg}");
    }

    // Authority remains healthy and the panel is untouched by the rejected
    // clients; destroy ordering preserves cleanup.
    let status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("active_connections").is_some_and(|v| v == "1")
        },
        T,
        "rejected clients disconnected, panel still active",
    );
    assert!(status["accepted_connections"].parse::<u64>().unwrap() >= 1);
    assert_eq!(status["layer_count"], "1");
    assert_eq!(status["layer_mapped"], "1");
    wait_output_equal(&sess, &expected_panel, "panel survives hostile clients");

    // Destroying the role object retires the layer and releases its space.
    panel
        .destroy_layer_surface()
        .expect("destroy layer surface");
    let (status, layout) = wait_layer_layout(&sess, |l| l.is_empty(), "layer role destroyed");
    assert_eq!(status["layer_count"], "0");
    assert_eq!(status["usable_area"], "0,0,320,240");
    drop(layout);
    wait_output_equal(&sess, &expected_empty_output(), "layer destroyed output");

    // Destroying the wl_surface before the layer role object is also safe.
    let mut second = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Overlay,
        "pikes-test",
        false,
    )
    .expect("connect second");
    handshake_map(
        &mut second,
        ANCHOR_TOP_LEFT,
        40,
        20,
        0,
        0,
        PANEL_COL2,
        40,
        20,
    );
    wait_layer_layout(&sess, |l| l.len() == 1 && l[0].mapped, "second mapped");
    second
        .destroy_wl_surface_first()
        .expect("destroy surface first");
    let (status, layout) = wait_layer_layout(&sess, |l| l.is_empty(), "surface-first cleanup");
    assert_eq!(status["layer_count"], "0");
    assert_eq!(status["phase"], "running");
    assert!(layout.is_empty());
    sess.quit();
}

fn expected_stack(layers: &[SolidLayer]) -> Vec<u8> {
    expected_solid_scene(layers)
}

fn layer_key_where<F: FnMut(&common::LayerLayoutEntry) -> bool>(
    sess: &SessionProc,
    mut pred: F,
) -> String {
    let status = sess.status();
    parse_layer_layout(&status)
        .expect("parse layer_layout")
        .into_iter()
        .find(|entry| pred(entry))
        .map(|entry| entry.key())
        .expect("matching layer entry")
}

#[test]
fn layer_stacking_pixel_oracle_opposite_id_order_damage_and_covered_commit() {
    let mut sess = SessionProc::launch(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    // Create deferred surfaces in connection order A then B (A has the lower
    // SurfaceKey), but insert B into the top layer before A so authority
    // insertion order puts A above B (opposite of ascending surface key).
    let mut top_a =
        LayerFixtureClient::connect_deferred(&sess.socket_path, false).expect("deferred A");
    let mut top_b =
        LayerFixtureClient::connect_deferred(&sess.socket_path, false).expect("deferred B");

    let mut background = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Background,
        "pikes-test",
        false,
    )
    .expect("background");
    handshake_map(
        &mut background,
        ANCHOR_TOP_SIDES,
        0,
        240,
        0,
        0,
        [0x11, 0x22, 0x33, 0xFF],
        320,
        240,
    );
    let mut bottom =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Bottom, "pikes-test", false)
            .expect("bottom");
    handshake_map(
        &mut bottom,
        ANCHOR_TOP_LEFT,
        100,
        100,
        0,
        0,
        [0x44, 0x55, 0x66, 0xFF],
        100,
        100,
    );

    let mut regular = WmFixtureClient::connect(&sess.socket_path, false).expect("regular");
    regular
        .commit_solid(WIN_COL, 320, 240, T)
        .expect("regular solid");

    // Insert top B first, then top A (A's SurfaceKey is lower).
    top_b.get_layer(FixtureLayer::Top, "top-b");
    top_b.set_anchor(ANCHOR_TOP_LEFT);
    top_b.set_size(160, 120);
    top_b.set_exclusive_zone(0);
    top_b.set_keyboard_interactivity(0);
    let cfg_b = top_b.handshake(T).expect("top B handshake");
    assert_eq!((cfg_b.width, cfg_b.height), (160, 120));
    top_b
        .commit_solid([0xB0, 0x11, 0x22, 0xFF], 160, 120, T)
        .expect("top B solid");
    let (_, layout_b) = wait_layer_layout(
        &sess,
        |l| l.len() == 3 && l.iter().filter(|e| e.layer == 2).count() == 1,
        "top B mapped",
    );
    let top_b_entry = layout_b.iter().find(|e| e.layer == 2).unwrap();
    let key_b = top_b_entry.key();
    let order_b = top_b_entry.order;

    top_a.get_layer(FixtureLayer::Top, "top-a");
    top_a.set_anchor(ANCHOR_TOP_LEFT);
    top_a.set_size(160, 120);
    top_a.set_exclusive_zone(0);
    top_a.set_keyboard_interactivity(0);
    let cfg_a = top_a.handshake(T).expect("top A handshake");
    assert_eq!((cfg_a.width, cfg_a.height), (160, 120));
    top_a
        .commit_solid([0xA0, 0x22, 0x11, 0xFF], 160, 120, T)
        .expect("top A solid");
    let (_, layout_a) = wait_layer_layout(
        &sess,
        |l| l.len() == 4 && l.iter().filter(|e| e.layer == 2).count() == 2,
        "top A mapped",
    );
    let top_entries: Vec<_> = layout_a.iter().filter(|e| e.layer == 2).collect();
    assert_eq!(top_entries[0].key(), key_b);
    let key_a = top_entries[1].key();
    let order_a = top_entries[1].order;
    assert!(
        order_b < order_a,
        "top B must be inserted before top A: {layout_a:?}"
    );

    let mut overlay = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Overlay,
        "pikes-test",
        false,
    )
    .expect("overlay");
    handshake_map(
        &mut overlay,
        ANCHOR_TOP_LEFT,
        80,
        80,
        0,
        0,
        [0xCC, 0xDD, 0xEE, 0xFF],
        80,
        80,
    );

    let (status, _layout) = wait_layer_layout(
        &sess,
        |l| l.len() == 5 && l.iter().all(|e| e.mapped),
        "all layers mapped",
    );
    assert_eq!(status["layer_mapped"], "5");

    let bg_layer = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: [0x11, 0x22, 0x33, 0xFF],
    };
    let bottom_layer = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 100,
        tile_h: 100,
        src_w: 100,
        src_h: 100,
        color: [0x44, 0x55, 0x66, 0xFF],
    };
    let regular_layer = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: WIN_COL,
    };
    let top_b_layer = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 160,
        tile_h: 120,
        src_w: 160,
        src_h: 120,
        color: [0xB0, 0x11, 0x22, 0xFF],
    };
    let top_a_layer = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 160,
        tile_h: 120,
        src_w: 160,
        src_h: 120,
        color: [0xA0, 0x22, 0x11, 0xFF],
    };
    let overlay_layer = SolidLayer {
        x: 0,
        y: 0,
        tile_w: 80,
        tile_h: 80,
        src_w: 80,
        src_h: 80,
        color: [0xCC, 0xDD, 0xEE, 0xFF],
    };
    let expected = expected_stack(&[
        bg_layer,
        bottom_layer,
        regular_layer,
        top_b_layer,
        top_a_layer,
        overlay_layer,
    ]);
    wait_output_equal(&sess, &expected, "layer stacking oracle");

    // A pixel at (0,0) is overlay; (100,100) is top A (insertion top), proving
    // opposite-id within-layer order.
    let pixel = |p: &[u8], x: usize, y: usize| -> [u8; 4] {
        let i = (y * 320 + x) * 4;
        [p[i], p[i + 1], p[i + 2], p[i + 3]]
    };
    assert_eq!(pixel(&expected, 10, 10), [0xCC, 0xDD, 0xEE, 0xFF]);
    assert_eq!(pixel(&expected, 100, 100), [0xA0, 0x22, 0x11, 0xFF]);

    // Content-only update of top A: damage recomposition must remain exact.
    top_a
        .commit_solid([0x12, 0x34, 0x56, 0xFF], 160, 120, T)
        .expect("top A update");
    let top_a_updated = SolidLayer {
        color: [0x12, 0x34, 0x56, 0xFF],
        ..top_a_layer
    };
    let expected_updated = expected_stack(&[
        bg_layer,
        bottom_layer,
        regular_layer,
        top_b_layer,
        top_a_updated,
        overlay_layer,
    ]);
    wait_output_equal(&sess, &expected_updated, "top A damage update");
    let after_update = wait_quiet(&sess, "after layer update");
    assert!(
        after_update["worker_damage_recomposes"]
            .parse::<u64>()
            .unwrap()
            >= 1
    );

    // Unmap top A: B is revealed in the A area; remap preserves identity.
    top_a.unmap().expect("unmap top A");
    let expected_without_a = expected_stack(&[
        bg_layer,
        bottom_layer,
        regular_layer,
        top_b_layer,
        overlay_layer,
    ]);
    wait_output_equal(&sess, &expected_without_a, "top A unmapped");
    let (_, layout) = wait_layer_layout(
        &sess,
        |l| {
            l.iter()
                .find(|e| e.key() == key_a)
                .is_some_and(|e| !e.mapped)
        },
        "top A registry unmapped",
    );
    assert_eq!(layout.len(), 5);
    top_a.set_anchor(ANCHOR_TOP_LEFT);
    top_a.set_size(160, 120);
    top_a.set_exclusive_zone(0);
    top_a.set_keyboard_interactivity(0);
    let remap_cfg = top_a.handshake(T).expect("top A remap handshake");
    assert_eq!((remap_cfg.width, remap_cfg.height), (160, 120));
    top_a
        .commit_solid([0x12, 0x34, 0x56, 0xFF], 160, 120, T)
        .expect("top A remap solid");
    wait_output_equal(&sess, &expected_updated, "top A remapped");

    // Covered commit (background fully obscured) still releases and completes
    // callbacks, produces no new output frame, and does not loop.
    let (hdr_before, _) = sess.read_output().expect("output before covered commit");
    background
        .commit_solid([0xEE, 0xEE, 0xEE, 0xFF], 320, 240, T)
        .expect("covered background update");
    let quiet = wait_quiet(&sess, "covered commit quiet");
    assert_eq!(quiet["rejected_commits"], "0");
    std::thread::sleep(Duration::from_millis(60));
    let quiet2 = wait_quiet(&sess, "covered commit still quiet");
    assert_eq!(quiet2["presented_seq"], quiet["presented_seq"]);
    let (hdr_after, pixels_after) = sess.read_output().expect("output after covered commit");
    assert_eq!(
        hdr_after.seq, hdr_before.seq,
        "covered commit must not publish a new frame"
    );
    assert_eq!(pixels_after, expected_updated);
    sess.quit();
}

#[test]
fn exclusive_zones_retile_regular_windows_atomically_and_keep_workspace_zone() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut window = WmFixtureClient::connect(&sess.socket_path, true).expect("window");
    window
        .commit_solid(WIN_COL, 320, 240, T)
        .expect("window initial solid");
    let (_, layout) = wait_wm_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].y == 0
                && l[0].tile_w == 320
                && l[0].tile_h == 240
        },
        "window fills usable output before panels",
    );
    let win_key = layout[0].key();
    window
        .wait_toplevel_configure(320, 240, true, T)
        .expect("window full configure");

    // Top panel with exclusive zone 24 re-tiles the window below it.
    let mut top_panel =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
            .expect("top panel");
    let cfg = handshake_map(
        &mut top_panel,
        ANCHOR_TOP_SIDES,
        0,
        24,
        24,
        0,
        PANEL_COL,
        320,
        24,
    );
    assert_eq!((cfg.width, cfg.height), (320, 24));
    let (status, _layout) = wait_wm_layout(
        &sess,
        |l| {
            l.len() == 1
                && l[0].visible
                && l[0].x == 0
                && l[0].y == 24
                && l[0].tile_w == 320
                && l[0].tile_h == 216
                && l[0].configured_h == 216
                && l[0].configured_w == 320
        },
        "window retiled below top panel",
    );
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 216));
    assert_eq!(status["wm_focus"], win_key);
    window
        .wait_toplevel_configure(320, 216, true, T)
        .expect("window 320x216 configure");
    let expected_panel_top = expected_stack(&[
        SolidLayer {
            x: 0,
            y: 24,
            tile_w: 320,
            tile_h: 216,
            src_w: 320,
            src_h: 240,
            color: WIN_COL,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 24,
            src_w: 320,
            src_h: 24,
            color: PANEL_COL,
        },
    ]);
    wait_output_equal(&sess, &expected_panel_top, "top panel + window oracle");

    // Bottom panel combines with the top zone.
    let mut bottom_panel =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
            .expect("bottom panel");
    handshake_map(
        &mut bottom_panel,
        ANCHOR_BOTTOM_SIDES,
        0,
        16,
        16,
        0,
        BOTTOM_COL,
        320,
        16,
    );
    let (status, _) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].y == 24 && l[0].tile_h == 200,
        "window retiled above bottom panel",
    );
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 200));
    window
        .wait_toplevel_configure(320, 200, true, T)
        .expect("window 320x200 configure");
    let expected_two = expected_stack(&[
        SolidLayer {
            x: 0,
            y: 24,
            tile_w: 320,
            tile_h: 200,
            src_w: 320,
            src_h: 240,
            color: WIN_COL,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 24,
            src_w: 320,
            src_h: 24,
            color: PANEL_COL,
        },
        SolidLayer {
            x: 0,
            y: 224,
            tile_w: 320,
            tile_h: 16,
            src_w: 320,
            src_h: 16,
            color: BOTTOM_COL,
        },
    ]);
    wait_output_equal(&sess, &expected_two, "two panels + window oracle");

    // Second top panel is combined by max strut, not summed.
    let mut top_panel2 =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
            .expect("top panel 2");
    handshake_map(
        &mut top_panel2,
        ANCHOR_TOP_LEFT,
        100,
        10,
        10,
        0,
        TOP2_COL,
        100,
        10,
    );
    let (status, _) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].y == 24 && l[0].tile_h == 200,
        "second top panel keeps max top strut",
    );
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 24, 320, 200));

    // Change the top panel zone from 24 to 12 with a state-only commit: the
    // WM retiles atomically (y=12, height=212).
    top_panel.set_exclusive_zone(12);
    top_panel.set_size(0, 12);
    top_panel
        .state_only_commit()
        .expect("top panel state-only commit");
    top_panel
        .wait_configure_count(2, T)
        .expect("top panel reconfigure");
    let new_serial = top_panel.last_configure().unwrap().serial;
    assert_eq!(
        (
            top_panel.last_configure().unwrap().width,
            top_panel.last_configure().unwrap().height
        ),
        (320, 12)
    );
    top_panel
        .ack_configure(new_serial)
        .expect("ack new configure");
    let (_, _) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].y == 12 && l[0].tile_h == 212,
        "window retiled after panel zone change",
    );
    window
        .wait_toplevel_configure(320, 212, true, T)
        .expect("window 320x212 configure");

    // Workspace switch keeps layer surfaces and their exclusive zones.
    shortcut(&sess, MOD_ALT, KEY_2);
    let (status, _layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && !l[0].visible,
        "workspace 2 hides regular windows",
    );
    assert_eq!(status["workspace"], "2");
    assert_eq!(status["layer_mapped"], "3");
    assert_eq!(status["usable_area"], "0,12,320,212");
    let layers_ws2 = parse_layer_layout(&status).unwrap();
    assert_eq!(layers_ws2.len(), 3);
    assert!(layers_ws2.iter().all(|entry| entry.mapped));
    let expected_ws2 = expected_stack(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 12,
            src_w: 320,
            src_h: 24,
            color: PANEL_COL,
        },
        SolidLayer {
            x: 0,
            y: 224,
            tile_w: 320,
            tile_h: 16,
            src_w: 320,
            src_h: 16,
            color: BOTTOM_COL,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 100,
            tile_h: 10,
            src_w: 100,
            src_h: 10,
            color: TOP2_COL,
        },
    ]);
    wait_output_equal(&sess, &expected_ws2, "panels persist on workspace 2");
    shortcut(&sess, MOD_ALT, 2); // Alt+1 keycode is 2
    let (status, _layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].y == 12 && l[0].tile_h == 212,
        "workspace 1 restored with usable area",
    );
    assert_eq!(status["usable_area"], "0,12,320,212");

    // Clamping: a huge exclusive zone collapses the usable area; the window
    // is no longer presented and the panel layer remains.
    top_panel.set_exclusive_zone(300);
    top_panel.set_size(0, 24);
    top_panel
        .state_only_commit()
        .expect("top panel huge zone commit");
    top_panel
        .wait_configure_count(3, T)
        .expect("top panel huge zone configure");
    let huge_serial = top_panel.last_configure().unwrap().serial;
    top_panel.ack_configure(huge_serial).expect("ack huge");
    let (status, _layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && !l[0].visible,
        "window hidden by collapsed usable area",
    );
    assert_eq!(parse_usable_area(&status).unwrap().3, 0);

    // Unmapping the top panel removes its zone and re-tiles full width/full
    // remaining height (bottom panel zone 16 still reserves 16).
    top_panel.unmap().expect("unmap top panel");
    let (status, layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].visible && l[0].y == 0 && l[0].tile_w == 320 && l[0].tile_h == 224,
        "window retiled after top panel unmap",
    );
    assert_eq!(parse_usable_area(&status).unwrap(), (0, 0, 320, 224));
    assert_eq!(layout[0].key(), win_key);
    sess.quit();
}

#[test]
fn layer_keyboard_interactivity_pointer_routing_and_focus_restoration() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);

    let mut window = WmFixtureClient::connect(&sess.socket_path, true).expect("window");
    window
        .commit_solid(WIN_COL, 320, 240, T)
        .expect("window solid");
    let (_, layout) = wait_wm_layout(&sess, |l| l.len() == 1 && l[0].visible, "window mapped");
    let win_key = layout[0].key();
    assert_eq!(sess.status()["keyboard_focus"], win_key);

    // None-interactivity layer receives pointer focus but never keyboard.
    let mut none_layer =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", true)
            .expect("none layer");
    none_layer
        .wait_seat_capabilities(T)
        .expect("none seat caps");
    handshake_map(
        &mut none_layer,
        ANCHOR_TOP_LEFT,
        120,
        60,
        0,
        0,
        [0x20, 0x30, 0x40, 0xFF],
        120,
        60,
    );
    let none_key = layer_key_where(&sess, |e| e.layer == 2 && e.keyboard == 0 && e.mapped);
    ctl_ok(&sess, "synthetic-pointer-move 10 10");
    wait_quiet(&sess, "pointer over none layer");
    none_layer
        .wait_pointer_enter_count(1, T)
        .expect("none pointer enter");
    assert_eq!(sess.status()["pointer_focus"], none_key);
    assert_eq!(sess.status()["keyboard_focus"], win_key);
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    none_layer.pump(Duration::from_millis(20)).expect("pump");
    assert!(none_layer.key_events().is_empty());
    assert_eq!(sess.status()["keyboard_focus"], win_key);
    synth_key(&sess, KEY_A);
    window.wait_key_count(2, T).expect("window receives key");
    assert!(none_layer.key_events().is_empty());

    // Exclusive top/overlay layer takes keyboard focus; regular window loses
    // focus. WM shortcuts are not consumed while a layer owns the keyboard.
    let window_enters_before_exclusive = window.keyboard_enters().len();
    let mut exclusive =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", true)
            .expect("exclusive layer");
    exclusive
        .wait_seat_capabilities(T)
        .expect("exclusive seat caps");
    handshake_map(
        &mut exclusive,
        ANCHOR_TOP_LEFT,
        120,
        50,
        0,
        1,
        [0x50, 0x60, 0x70, 0xFF],
        120,
        50,
    );
    let exclusive_key = layer_key_where(&sess, |e| e.keyboard == 1 && e.mapped);
    let exclusive_status = sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &exclusive_key),
        T,
        "exclusive layer keyboard focus",
    );
    assert_eq!(exclusive_status["wm_focus"], win_key);
    exclusive
        .wait_keyboard_enter_count(1, T)
        .expect("exclusive keyboard enter");
    let window_keys_before = window.key_count();
    synth_key(&sess, KEY_B);
    exclusive
        .wait_key_count(2, T)
        .expect("exclusive layer receives key");
    assert_eq!(window.key_count(), window_keys_before);
    synth_modifiers(&sess, MOD_ALT);
    exclusive
        .pump(Duration::from_millis(20))
        .expect("pump exclusive");
    assert!(
        exclusive
            .modifier_events()
            .iter()
            .any(|m| m.depressed == MOD_ALT),
        "exclusive layer must receive modifier state"
    );
    // Alt+h is a WM shortcut only when regular focus applies; here the
    // exclusive layer receives the key events instead of consumption.
    let press = {
        let r = ctl_ok(&sess, &format!("synthetic-key {KEY_H} pressed"));
        let _ = ctl_ok(&sess, &format!("synthetic-key {KEY_H} released"));
        r
    };
    assert!(
        press.contains("applied"),
        "exclusive layer key must not be consumed as WM shortcut: {press}"
    );
    synth_modifiers(&sess, 0);

    // Removing the exclusive layer restores regular focus to the window.
    exclusive.unmap().expect("unmap exclusive");
    let restored = sess.wait_status(
        |s| {
            s.get("keyboard_focus").is_some_and(|f| f == &win_key)
                && s.get("wm_focus").is_some_and(|f| f == &win_key)
        },
        T,
        "focus restored to window",
    );
    assert_eq!(restored["keyboard_focus"], win_key);
    window
        .wait_keyboard_enter_count(window_enters_before_exclusive + 1, T)
        .expect("window enter after exclusive removed");
    synth_key(&sess, KEY_A);
    window
        .wait_key_count(window_keys_before + 2, T)
        .expect("window key after restore");

    // On-demand layer takes focus on click and gives it back when a regular
    // surface is clicked.
    let mut on_demand =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", true)
            .expect("on-demand layer");
    on_demand
        .wait_seat_capabilities(T)
        .expect("on-demand seat caps");
    handshake_map(
        &mut on_demand,
        ANCHOR_TOP_LEFT,
        80,
        30,
        0,
        2,
        [0x60, 0x70, 0x80, 0xFF],
        80,
        30,
    );
    let on_demand_key = layer_key_where(&sess, |e| e.keyboard == 2 && e.mapped);
    wait_quiet(&sess, "on-demand mapped");
    assert_eq!(sess.status()["keyboard_focus"], win_key);
    ctl_ok(&sess, "synthetic-pointer-move 20 10");
    wait_quiet(&sess, "pointer over on-demand");
    assert_eq!(sess.status()["pointer_focus"], on_demand_key);
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    let focused = sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &on_demand_key),
        T,
        "on-demand click focus",
    );
    assert_eq!(focused["wm_focus"], win_key);
    on_demand
        .wait_keyboard_enter_count(1, T)
        .expect("on-demand enter");
    synth_key(&sess, KEY_B);
    on_demand
        .wait_key_count(2, T)
        .expect("on-demand key delivery");
    // Clicking the window restores regular keyboard focus.
    ctl_ok(&sess, "synthetic-pointer-move 200 150");
    wait_quiet(&sess, "pointer over window");
    ctl_ok(&sess, "synthetic-pointer-button 272 pressed");
    ctl_ok(&sess, "synthetic-pointer-button 272 released");
    let restored = sess.wait_status(
        |s| s.get("keyboard_focus").is_some_and(|f| f == &win_key),
        T,
        "window click restores keyboard focus",
    );
    assert_eq!(restored["keyboard_focus"], win_key);
    // Layer surfaces are not WM windows: still one window, no layer in
    // wm_focus/focus cycle.
    assert_eq!(restored["wm_windows"], "1");
    shortcut(&sess, MOD_ALT, KEY_H);
    let (_, layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].focused,
        "focus cycle stays on window",
    );
    assert_eq!(layout[0].key(), win_key);
    sess.quit();
}

#[test]
fn layer_panel_change_under_backpressure_is_atomic_and_coalesces() {
    const SAT_COL: [u8; 4] = [0x22, 0x33, 0x44, 0xFF];
    let mut sess = SessionProc::launch_wm_with_transport_and_timing(5000, 3000, "copy");
    sess.wait_epoch_running(1, T);

    let mut a = common::SolidPipelinedClient::connect(&sess.socket_path, 160, 120, 8)
        .expect("connect pipelined window");
    a.submit_solid(SAT_COL).expect("a initial submit");
    wait_until(
        || {
            let _ = a.pump(Duration::from_millis(2));
            a.processed_callbacks() >= 1
        },
        T,
        "a initial callback",
    )
    .expect("a initial presented");
    wait_wm_layout(&sess, |l| l.len() == 1 && l[0].visible, "window mapped");

    let mut panel =
        LayerFixtureClient::connect(&sess.socket_path, FixtureLayer::Top, "pikes-test", false)
            .expect("panel");
    handshake_map(
        &mut panel,
        ANCHOR_TOP_SIDES,
        0,
        24,
        24,
        0,
        PANEL_COL,
        320,
        24,
    );
    let (_, layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].y == 24 && l[0].tile_h == 216,
        "window retiled before saturation",
    );
    let win_key = layout[0].key();
    let expected_before = expected_stack(&[
        SolidLayer {
            x: 0,
            y: 24,
            tile_w: 320,
            tile_h: 216,
            src_w: 160,
            src_h: 120,
            color: SAT_COL,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 24,
            src_w: 320,
            src_h: 24,
            color: PANEL_COL,
        },
    ]);
    wait_output_equal(&sess, &expected_before, "before saturation output");
    wait_quiet(&sess, "before saturation quiet");

    // Restart the worker into a recv_pause stall for saturation.
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(2, T);
    sess.wait_output_raw(2, &expected_before, T, "restored before saturation");
    let restored = wait_quiet(&sess, "restored before saturation quiet");
    assert_eq!(restored["epoch"], "2");
    let gen_before = restored["scene_generation"].parse::<u64>().unwrap();
    let usable_before = restored["usable_area"].clone();
    let deferred_before = restored["wm_tx_deferred"].parse::<u64>().unwrap();
    let coalesced_before = restored["wm_tx_coalesced"].parse::<u64>().unwrap();
    let accepted_before = restored["wm_tx_accepted"].parse::<u64>().unwrap();
    let focus_before = restored["wm_focus"].clone();
    let (hdr_before, _) = sess.read_output().expect("output before saturation");

    // Fill the 64-entry in-flight budget with visible window commits.
    let attempts = 80usize;
    let releases_before = a.release_total();
    let a_submitted_before = a.submitted_frames();
    let mut submitted = 0usize;
    let deadline = Instant::now() + T;
    let mut marker_seen = false;
    while submitted < attempts {
        a.dispatch_pending_and_absorb().expect("saturation absorb");
        while a.has_free_buffer() && submitted < attempts {
            a.submit_solid(SAT_COL).expect("saturation submit");
            submitted += 1;
            if submitted == 1 && !marker_seen {
                let marker = sess.wait_fault_marker(T);
                assert!(marker.exists(), "recv_pause marker missing");
                marker_seen = true;
            }
        }
        if submitted < attempts {
            assert!(Instant::now() < deadline, "timeout submitting saturation");
            a.pump(Duration::from_millis(2)).expect("pump saturation");
        }
    }
    let saturated = {
        let deadline = Instant::now() + T;
        loop {
            a.dispatch_pending_and_absorb().expect("drain absorb");
            let st = sess.status();
            let released = a.release_total().saturating_sub(releases_before);
            let rejected = st["rejected_commits"].parse::<u64>().unwrap();
            if released == attempts as u64
                && rejected >= (attempts - 64) as u64
                && st["in_flight"] == "64"
                && st["pending_callbacks"] == "64"
            {
                break st;
            }
            assert!(
                Instant::now() < deadline,
                "timeout saturation state: {st:?}"
            );
            a.pump(Duration::from_millis(5)).expect("pump sat drain");
        }
    };
    assert_eq!(a.submitted_frames() - a_submitted_before, attempts as u64);
    assert_eq!(
        saturated["scene_generation"].parse::<u64>().unwrap(),
        gen_before + 64
    );
    assert_eq!(
        saturated["wm_tx_accepted"].parse::<u64>().unwrap(),
        accepted_before + 64
    );

    // Layer panel update while saturated: deferred into the single bounded
    // pending target, with accepted scene/zone/output untouched.
    let (seq, rel_before) = panel
        .begin_solid(PANEL_COL2, 320, 24)
        .expect("deferred panel commit");
    let deferred = sess.status();
    assert_eq!(deferred["wm_tx_pending"], "1");
    assert_eq!(
        deferred["wm_tx_deferred"].parse::<u64>().unwrap(),
        deferred_before + 1
    );
    assert_eq!(
        deferred["scene_generation"].parse::<u64>().unwrap(),
        gen_before + 64
    );
    assert_eq!(deferred["usable_area"], usable_before);
    assert_eq!(deferred["wm_focus"], focus_before);
    let (hdr_deferred, _) = sess.read_output().expect("deferred output");
    assert_eq!(hdr_deferred.seq, hdr_before.seq);

    // A panel state-only change coalesces into the same pending target
    // without changing accepted state yet.
    panel.set_exclusive_zone(12);
    panel.set_size(0, 12);
    panel.state_only_commit().expect("coalesced state commit");
    let coalesced = sess.status();
    assert_eq!(coalesced["wm_tx_pending"], "1");
    assert_eq!(
        coalesced["wm_tx_deferred"].parse::<u64>().unwrap(),
        deferred_before + 2
    );
    assert_eq!(
        coalesced["wm_tx_coalesced"].parse::<u64>().unwrap(),
        coalesced_before + 1
    );
    assert_eq!(coalesced["usable_area"], usable_before);
    assert_eq!(
        coalesced["scene_generation"].parse::<u64>().unwrap(),
        gen_before + 64
    );

    // Release the stalled worker; the pending target converges atomically.
    sess.release_fault();
    let converged = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("wm_tx_pending").is_some_and(|v| v == "0")
        },
        T,
        "pending layer/panel target converged",
    );
    assert_eq!(
        converged["usable_area"], "0,12,320,228",
        "panel zone/size coalesced at convergence"
    );
    assert!(converged["scene_generation"].parse::<u64>().unwrap() > gen_before + 64);
    panel
        .wait_callback_and_release(seq, rel_before, T)
        .expect("deferred panel callbacks/releases complete");
    let (_, layout) = wait_wm_layout(
        &sess,
        |l| l.len() == 1 && l[0].y == 12 && l[0].tile_h == 228 && l[0].key() == win_key,
        "window retiled after coalesced panel change",
    );
    assert_eq!(layout.len(), 1);
    wait_until(
        || {
            let _ = a.pump(Duration::from_millis(2));
            a.pending_callbacks() == 0
                && a.release_total() >= a.submitted_frames()
                && !a.has_in_use_buffers()
        },
        T,
        "saturation callbacks/releases drain",
    )
    .expect("callbacks/releases drain");
    let final_expected = expected_stack(&[
        SolidLayer {
            x: 0,
            y: 12,
            tile_w: 320,
            tile_h: 228,
            src_w: 160,
            src_h: 120,
            color: SAT_COL,
        },
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 12,
            src_w: 320,
            src_h: 24,
            color: PANEL_COL2,
        },
    ]);
    wait_output_equal(&sess, &final_expected, "converged panel + window oracle");
    let quiet = wait_quiet(&sess, "after convergence quiet");
    assert_eq!(quiet["stale_rejected"], "0");
    assert_eq!(quiet["duplicates_ignored"], "0");
    sess.quit();
}
