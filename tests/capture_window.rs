//! Authorized per-window capture tests: stable identity, window-local
//! hierarchy oracle (toplevel/popups/subsurfaces, excluding unrelated windows
//! and panels), hidden workspaces, geometry offsets/borders/fullscreen,
//! authorization capabilities, lock rejection, stale/destroyed/oversized
//! targets, worker failure honesty and recovery, worker-materialized pixel
//! delivery with explicit freshness/generation metadata, and no pixel logging.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_oracle_rgb, capture_raw,
    capture_request_json, capture_request_json_with_hierarchy, fnv1a64, i64_field, parse_ppm_p6,
    str_field, u64_field, verify_capture_image, CaptureLayer,
};
use common::surface::{pattern_pixels, PositionerSpec, SurfaceClient};
use common::{
    diagnostic_events, diagnostic_status, expected_empty_output, FixtureLayer, FixtureRegionRect,
    LayerFixtureClient, LockFixtureClient, SessionProc,
};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InspectTarget,
    JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BLUE: [u8; 4] = [0xE0, 0x20, 0x10, 0xFF];
const GREEN: [u8; 4] = [0x10, 0xC0, 0x20, 0xFF];
const YELLOW: [u8; 4] = [0x20, 0xD0, 0xD0, 0xFF];
const PANEL: [u8; 4] = [0x55, 0xAA, 0x33, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

fn diagnostic_journal(sess: &SessionProc) -> String {
    let raw = match pikes::ctl::ctl_request(&sess.runtime_dir, "journal") {
        Ok(raw) => raw,
        Err(error) => return format!("<journal unavailable: {error}>"),
    };
    let mut lines: Vec<&str> = raw
        .lines()
        .filter(|line| line.contains(" kind=capture ") || line.contains(" kind=session_lock "))
        .collect();
    if lines.len() > 24 {
        lines.drain(..lines.len() - 24);
    }
    let mut text = lines.join("\n");
    if text.len() > 4096 {
        let mut cut = 4096;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n...");
    }
    if text.is_empty() {
        "-".to_string()
    } else {
        text
    }
}

fn failure_diagnostics(sess: &SessionProc, context: &str) -> String {
    let status = match pikes::ctl::status(&sess.runtime_dir) {
        Ok(status) => diagnostic_status(&status),
        Err(error) => format!("<status unavailable: {error}>"),
    };
    format!(
        "{context}\nstatus: {status}\nevents:\n{}\njournal:\n{}",
        diagnostic_events(sess),
        diagnostic_journal(sess)
    )
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
                && s.get("wm_tx_pending").is_some_and(|v| v == "0")
        },
        T,
        what,
    )
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn window_id_for_app(sess: &SessionProc, app_id: &str) -> u64 {
    let workspace = inspect_workspace(sess);
    array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .and_then(|window| window.field("window_id").and_then(JsonValue::as_u64))
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace: {workspace:?}"))
}

fn window_entry_for_app(sess: &SessionProc, app_id: &str) -> JsonValue {
    let workspace = inspect_workspace(sess);
    array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn apply_action(
    sess: &SessionProc,
    action: ControlAction,
    layout_generation: u64,
    session_id: &str,
) -> JsonValue {
    let response = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: layout_generation,
        expected_session_id: session_id.to_string(),
    });
    assert!(
        bool_field(&response, "ok"),
        "apply action failed: {response:?}"
    );
    response
}

fn create_toplevel_pattern(
    client: &mut SurfaceClient,
    label: usize,
    app_id: &str,
    geometry: Option<(i32, i32, u32, u32)>,
    tag: u8,
    width: u32,
    height: u32,
) -> Result<(), String> {
    client.create_toplevel(label, app_id)?;
    if let Some((x, y, w, h)) = geometry {
        client.set_window_geometry(label, x, y, w as i32, h as i32)?;
    }
    client.commit_empty(label)?;
    client.wait_configure(label, 1, T)?;
    client.ack_latest_configure(label)?;
    client.commit_pattern(label, tag, width, height)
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

fn popup_spec() -> PositionerSpec {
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

fn capture_ok(sess: &SessionProc, window_id: u64) -> common::capture::CaptureReply {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert!(
        bool_field(&reply.value, "ok"),
        "capture window {window_id} failed: {}",
        reply.raw
    );
    reply
}

fn capture_events(sess: &SessionProc) -> Vec<JsonValue> {
    let events = sess.control_cmd(&ControlCommand::Events { since: 0 });
    array_field(&events, "events")
        .iter()
        .filter(|event| event.field("kind").and_then(JsonValue::as_str) == Some("capture"))
        .cloned()
        .collect()
}

fn assert_no_pixel_leak(sess: &SessionProc, hash: &str) {
    let status = sess.ctl("status");
    let diagnose = sess.ctl("diagnose");
    let journal = sess.ctl("journal");
    let events = sess.control(&ControlCommand::Events { since: 0 }.render_request_json());
    for (name, text) in [
        ("status", &status),
        ("diagnose", &diagnose),
        ("journal", &journal),
        ("events", &events),
    ] {
        assert!(
            !text.contains("P6\n"),
            "{name} must not contain encoded image pixels"
        );
        assert!(
            !text.contains(hash),
            "{name} must not contain the capture image hash"
        );
        assert!(
            !text.contains("image_hash") && !text.contains("image_bytes"),
            "{name} must not carry capture image metadata"
        );
    }
}

fn canonical_exe() -> std::path::PathBuf {
    std::fs::canonicalize(std::env::current_exe().expect("current test exe"))
        .expect("canonical test exe")
}

fn proc_rss_kib(pid: u32) -> u64 {
    if pid == 0 {
        return 0;
    }
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn scene_window_id(sess: &SessionProc) -> u64 {
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    array_field(&scene, "layers")
        .iter()
        .filter_map(|layer| layer.field("window_id").and_then(JsonValue::as_u64))
        .find(|window_id| *window_id != 0)
        .expect("scene layer with window id")
}

#[test]
fn capture_authorized_hierarchy_local_oracle_generations_and_no_pixel_logging() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut target,
        1,
        "pikes.capture.target",
        Some((0, 0, 120, 90)),
        11,
        120,
        90,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");

    target.create_subsurface(2, 1).expect("inner subsurface");
    target
        .subsurface_set_position(2, 10, 10)
        .expect("inner pos");
    target.commit_solid(2, GREEN, 40, 30).expect("inner frame");
    target.create_subsurface(3, 1).expect("overflow subsurface");
    target
        .subsurface_set_position(3, 100, 70)
        .expect("overflow pos");
    target
        .commit_solid(3, YELLOW, 40, 30)
        .expect("overflow frame");
    let configure = open_popup(&mut target, 4, 1, &popup_spec()).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    target.commit_solid(4, BLUE, 40, 30).expect("popup frame");
    target.commit_empty(1).expect("parent hierarchy commit");
    wait_quiet(&sess, "target hierarchy mapped");

    // Unrelated overlapping window (floating above the target) and a top
    // layer-shell panel must never appear in the target's capture.
    let mut other = SurfaceClient::connect(&sess.socket_path, true).expect("connect other");
    create_toplevel_pattern(
        &mut other,
        1,
        "pikes.capture.other",
        Some((0, 0, 120, 90)),
        22,
        120,
        90,
    )
    .expect("map other");
    wait_quiet(&sess, "other mapped");
    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let layout_generation = u64_field(&workspace, "layout_generation");
    let other_id = window_id_for_app(&sess, "pikes.capture.other");
    let applied = apply_action(
        &sess,
        ControlAction::ToggleFloat {
            window_id: other_id,
        },
        layout_generation,
        &session_id,
    );
    assert!(bool_field(&applied, "ok"));
    wait_quiet(&sess, "other floating");

    let mut panel = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes.capture.panel",
        false,
    )
    .expect("connect panel");
    panel.set_anchor(13); // top | left | right
    panel.set_size(0, 20);
    panel.set_exclusive_zone(-1);
    let _configure = panel.handshake(T).expect("panel handshake");
    panel.commit_solid(PANEL, 320, 20, T).expect("panel frame");
    wait_quiet(&sess, "panel mapped");

    let window_id = window_id_for_app(&sess, "pikes.capture.target");
    let pattern = pattern_pixels(11, 120, 90);
    let expected_layers = vec![
        CaptureLayer::pattern(0, 0, 120, 90, 0, 0, 120, 90, pattern.clone()).clipped(0, 0, 120, 90),
        CaptureLayer::solid(10, 10, 40, 30, GREEN).clipped(0, 0, 120, 90),
        CaptureLayer::solid(100, 70, 40, 30, YELLOW).clipped(0, 0, 120, 90),
        CaptureLayer::solid(20, 20, 40, 30, BLUE).clipped(0, 0, 120, 90),
    ];
    let expected_rgb = capture_oracle_rgb(120, 90, &expected_layers);
    let first = capture_ok(&sess, window_id);
    verify_capture_image(&first, 120, 90, &expected_rgb);
    assert_eq!(u64_field(&first.value, "window_id"), window_id);
    assert_eq!(i64_field(&first.value, "origin_x"), 0);
    assert_eq!(i64_field(&first.value, "origin_y"), 0);
    let hierarchy_gen_1 = u64_field(&first.value, "hierarchy_generation");
    assert!(hierarchy_gen_1 > 0);
    assert_eq!(str_field(&first.value, "freshness"), "fresh_worker");
    assert_eq!(
        str_field(&first.value, "materializer"),
        "presentation_worker"
    );
    assert_eq!(u64_field(&first.value, "layers"), 4);
    assert_eq!(u64_field(&first.value, "worker_epoch"), sess.epoch());
    assert_eq!(
        str_field(&first.value, "authority_session_id"),
        str_field(&inspect_workspace(&sess), "authority_session_id")
    );
    let content_gen_1 = u64_field(&first.value, "content_generation");
    let geometry_gen_1 = u64_field(&first.value, "geometry_generation");
    assert!(content_gen_1 > 0 && geometry_gen_1 > 0);
    assert_eq!(
        geometry_gen_1,
        u64_field(&first.value, "layout_generation"),
        "capture geometry generation is the authority layout generation"
    );
    assert!(u64_field(&first.value, "capture_seq") >= 1);

    let hash = str_field(&first.value, "image_hash").to_string();
    assert_no_pixel_leak(&sess, &hash);
    let events = capture_events(&sess);
    assert!(events.iter().any(|event| {
        event.field("outcome").and_then(JsonValue::as_str) == Some("fresh_worker")
            && event.field("window_id").and_then(JsonValue::as_u64) == Some(window_id)
            && event.field("width").and_then(JsonValue::as_u64) == Some(120)
            && event.field("height").and_then(JsonValue::as_u64) == Some(90)
    }));
    // No continuous screenshot service: idle produces no capture requests or
    // events after the requested capture completes.
    let capture_event_count = events.len();
    std::thread::sleep(Duration::from_millis(150));
    wait_quiet(&sess, "idle after capture");
    assert_eq!(
        capture_events(&sess).len(),
        capture_event_count,
        "capture must be request-driven, not a continuous service"
    );

    // Content-only commit advances content generation but not layout/geometry.
    target
        .commit_pattern(1, 12, 120, 90)
        .expect("content update");
    wait_quiet(&sess, "content update presented");
    let pattern2 = pattern_pixels(12, 120, 90);
    let expected_layers2 = vec![
        CaptureLayer::pattern(0, 0, 120, 90, 0, 0, 120, 90, pattern2).clipped(0, 0, 120, 90),
        CaptureLayer::solid(10, 10, 40, 30, GREEN).clipped(0, 0, 120, 90),
        CaptureLayer::solid(100, 70, 40, 30, YELLOW).clipped(0, 0, 120, 90),
        CaptureLayer::solid(20, 20, 40, 30, BLUE).clipped(0, 0, 120, 90),
    ];
    let expected_rgb2 = capture_oracle_rgb(120, 90, &expected_layers2);
    let second = capture_ok(&sess, window_id);
    verify_capture_image(&second, 120, 90, &expected_rgb2);
    assert_ne!(
        u64_field(&second.value, "content_generation"),
        content_gen_1,
        "content commit changes the hierarchy content generation"
    );
    assert_eq!(
        u64_field(&second.value, "geometry_generation"),
        geometry_gen_1,
        "content-only commit must not advance geometry generation"
    );
    assert_eq!(
        u64_field(&second.value, "hierarchy_generation"),
        hierarchy_gen_1,
        "content-only commit must not change hierarchy generation"
    );
    assert_eq!(i64_field(&second.value, "origin_x"), 0);
    assert_eq!(i64_field(&second.value, "origin_y"), 0);
    assert_eq!(
        u64_field(&second.value, "worker_epoch"),
        u64_field(&first.value, "worker_epoch")
    );
    assert!(target.protocol_error().is_none());
    assert!(other.protocol_error().is_none());
    panel.destroy_surface().expect("destroy panel");
    sess.quit();
}

#[test]
fn capture_geometry_offsets_style_borders_and_fullscreen_content_oracle() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let installed = install_wm_config(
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
        installed.starts_with("ok"),
        "wm config install: {installed}"
    );

    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.geometry",
        Some((10, 8, 120, 80)),
        7,
        140,
        100,
    )
    .expect("map geometry window");
    wait_quiet(&sess, "geometry window mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.geometry");
    let pixels = pattern_pixels(7, 140, 100);
    let expected_layers = vec![CaptureLayer::pattern(
        0, 0, 120, 80, 10, 8, 140, 100, pixels,
    )];
    let expected_rgb = capture_oracle_rgb(120, 80, &expected_layers);
    let first = capture_ok(&sess, window_id);
    verify_capture_image(&first, 120, 80, &expected_rgb);
    let content_before = u64_field(&first.value, "content_generation");
    let geometry_before = u64_field(&first.value, "geometry_generation");
    let hierarchy_before = u64_field(&first.value, "hierarchy_generation");
    assert_eq!(i64_field(&first.value, "origin_x"), 0);
    assert_eq!(i64_field(&first.value, "origin_y"), 0);

    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let layout_generation = u64_field(&workspace, "layout_generation");
    assert_eq!(geometry_before, layout_generation);
    let applied = apply_action(
        &sess,
        ControlAction::ToggleFullscreen { window_id },
        layout_generation,
        &session_id,
    );
    assert!(bool_field(&applied, "ok"));
    wait_quiet(&sess, "fullscreen applied");
    let entry = window_entry_for_app(&sess, "pikes.capture.geometry");
    assert!(bool_field(&entry, "fullscreen"));
    let second = capture_ok(&sess, window_id);
    verify_capture_image(&second, 120, 80, &expected_rgb);
    assert!(
        u64_field(&second.value, "geometry_generation") > geometry_before,
        "fullscreen layout change advances geometry generation"
    );
    assert_eq!(
        u64_field(&second.value, "content_generation"),
        content_before,
        "layout-only change keeps content generation"
    );
    assert_eq!(
        u64_field(&second.value, "hierarchy_generation"),
        hierarchy_before,
        "layout-only move keeps window-relative hierarchy generation"
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_content_pixel_and_pointer_local_coordinates_correspond() {
    let exe = canonical_exe();
    let spec = format!("{},capture,input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.correspondence",
        Some((10, 8, 120, 80)),
        7,
        140,
        100,
    )
    .expect("map correspondence target");
    wait_quiet(&sess, "correspondence target mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.correspondence");
    let pattern = pattern_pixels(7, 140, 100);
    let expected_layers = vec![CaptureLayer::pattern(
        0,
        0,
        120,
        80,
        10,
        8,
        140,
        100,
        pattern.clone(),
    )];
    let expected_rgb = capture_oracle_rgb(120, 80, &expected_layers);
    let reply = capture_ok(&sess, window_id);
    verify_capture_image(&reply, 120, 80, &expected_rgb);
    let image = reply
        .image
        .as_ref()
        .expect("successful capture must deliver pixels");
    let (width, height, rgb) = parse_ppm_p6(image).expect("parse captured PPM");
    assert_eq!((width, height), (120, 80));
    let surface_id = client.surface_id(1).expect("target surface id");

    // Captured content coordinate (u,v) is the buffer pixel at geometry origin
    // (10,8)+(u,v), and the output point over the window's visible origin must
    // deliver surface-local (10+u, 8+v).
    let (u, v) = (37u32, 23u32);
    let buffer_index = (((8 + v) * 140 + (10 + u)) * 4) as usize;
    let captured_index = ((v * 120 + u) * 3) as usize;
    assert_eq!(
        &rgb[captured_index..captured_index + 3],
        &[
            pattern[buffer_index + 2],
            pattern[buffer_index + 1],
            pattern[buffer_index]
        ],
        "captured pixel must match the buffer pixel at geometry origin + content coordinate"
    );
    let moved = sess.ctl(&format!("synthetic-pointer-move {u} {v}"));
    assert!(
        moved.starts_with("ok"),
        "synthetic pointer move failed: {moved}"
    );
    let expected_enter = (surface_id, f64::from(10 + u), f64::from(8 + v));
    client
        .wait_until(
            |s| s.pointer_enters.last().copied() == Some(expected_enter),
            T,
            "physical pointer local coordinate matches geometry origin + captured content",
        )
        .expect("physical pointer correspondence");

    // The authorized input controller takes capture content coordinates and
    // must land on the same output point/surface-local mapping (no double-add
    // of the window geometry origin).
    let (u2, v2) = (81u32, 49u32);
    let buffer_index2 = (((8 + v2) * 140 + (10 + u2)) * 4) as usize;
    let captured_index2 = ((v2 * 120 + u2) * 3) as usize;
    assert_eq!(
        &rgb[captured_index2..captured_index2 + 3],
        &[
            pattern[buffer_index2 + 2],
            pattern[buffer_index2 + 1],
            pattern[buffer_index2]
        ],
        "second captured pixel must match buffer at geometry origin + content coordinate"
    );
    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let response = sess.control_cmd(&ControlCommand::Input {
        window_id,
        expected_layout_generation: None,
        expected_hierarchy_generation: None,
        expected_session_id: session_id,
        action: InputAction::PointerMove {
            x: u2 as i32,
            y: v2 as i32,
        },
    });
    assert!(
        bool_field(&response, "ok"),
        "authorized input move failed: {response:?}"
    );
    let expected_local = (f64::from(10 + u2), f64::from(8 + v2));
    client
        .wait_until(
            |s| {
                s.pointer_motions.last().copied() == Some(expected_local)
                    || s.pointer_enters
                        .last()
                        .is_some_and(|(_, x, y)| (*x, *y) == expected_local)
            },
            T,
            "authorized input local coordinate matches geometry origin + content",
        )
        .expect("authorized input correspondence");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_hidden_workspace_hierarchy_and_stale_metadata_rejection() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.hidden",
        Some((0, 0, 120, 90)),
        5,
        120,
        90,
    )
    .expect("map hidden target");
    wait_quiet(&sess, "target mapped");
    client.create_subsurface(2, 1).expect("subsurface");
    client.subsurface_set_position(2, 15, 12).expect("sub pos");
    client.commit_solid(2, GREEN, 30, 20).expect("sub frame");
    let configure = open_popup(&mut client, 3, 1, &popup_spec()).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client.commit_solid(3, BLUE, 40, 30).expect("popup frame");
    client.commit_empty(1).expect("parent commit");
    wait_quiet(&sess, "hierarchy mapped");

    let window_id = window_id_for_app(&sess, "pikes.capture.hidden");
    let pattern = pattern_pixels(5, 120, 90);
    let expected_layers = vec![
        CaptureLayer::pattern(0, 0, 120, 90, 0, 0, 120, 90, pattern).clipped(0, 0, 120, 90),
        CaptureLayer::solid(15, 12, 30, 20, GREEN).clipped(0, 0, 120, 90),
        CaptureLayer::solid(20, 20, 40, 30, BLUE).clipped(0, 0, 120, 90),
    ];
    let expected_rgb = capture_oracle_rgb(120, 90, &expected_layers);
    let visible = capture_ok(&sess, window_id);
    verify_capture_image(&visible, 120, 90, &expected_rgb);
    let content_gen = u64_field(&visible.value, "content_generation");
    let geometry_gen = u64_field(&visible.value, "geometry_generation");
    let hierarchy_gen = u64_field(&visible.value, "hierarchy_generation");
    let worker_epoch = u64_field(&visible.value, "worker_epoch");
    assert!(hierarchy_gen > 0);

    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let layout_generation = u64_field(&workspace, "layout_generation");
    apply_action(
        &sess,
        ControlAction::MoveWindow {
            window_id,
            target_workspace: 2,
            follow: false,
        },
        layout_generation,
        &session_id,
    );
    wait_quiet(&sess, "moved to hidden workspace");
    let hidden_entry = window_entry_for_app(&sess, "pikes.capture.hidden");
    assert_eq!(u64_field(&hidden_entry, "workspace"), 2);
    assert!(!bool_field(&hidden_entry, "visible"));
    sess.wait_output_raw(
        1,
        &expected_empty_output(),
        T,
        "hidden workspace output empty",
    );

    let hidden = capture_ok(&sess, window_id);
    verify_capture_image(&hidden, 120, 90, &expected_rgb);
    assert_eq!(str_field(&hidden.value, "freshness"), "fresh_worker");
    assert_eq!(u64_field(&hidden.value, "worker_epoch"), worker_epoch);
    assert_eq!(
        u64_field(&hidden.value, "content_generation"),
        content_gen,
        "hidden workspace capture keeps retained content generation"
    );
    assert_eq!(
        u64_field(&hidden.value, "hierarchy_generation"),
        hierarchy_gen,
        "whole-window desktop placement must not change hierarchy generation"
    );
    assert_eq!(i64_field(&hidden.value, "origin_x"), 0);
    assert_eq!(i64_field(&hidden.value, "origin_y"), 0);
    let new_geometry = u64_field(&hidden.value, "geometry_generation");
    assert!(
        new_geometry > geometry_gen,
        "moving a window to another workspace advances geometry generation"
    );
    assert_eq!(
        new_geometry,
        u64_field(&inspect_workspace(&sess), "layout_generation")
    );

    // Expected metadata preconditions are checked without side effects.
    let stale_layout = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, Some(geometry_gen), Some(&session_id)),
    );
    assert_capture_error(&stale_layout, "stale_layout_generation");
    let stale_session = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, Some(new_geometry), Some("wrongsession")),
    );
    assert_capture_error(&stale_session, "stale_session");
    let exact = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, Some(new_geometry), Some(&session_id)),
    );
    assert!(
        bool_field(&exact.value, "ok"),
        "exact metadata capture: {}",
        exact.raw
    );
    verify_capture_image(&exact, 120, 90, &expected_rgb);
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_authorization_capabilities_cli_and_default_deny() {
    let exe = canonical_exe();
    let pikes_bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_pikes"));

    // No configured controller: fail closed, no descriptor, no pixel leak.
    let mut denied = SessionProc::launch_wm(1000, 3000, None);
    denied.wait_epoch_running(1, T);
    let mut denied_client =
        SurfaceClient::connect(&denied.socket_path, true).expect("connect denied target");
    create_toplevel_pattern(
        &mut denied_client,
        1,
        "pikes.capture.denied",
        Some((0, 0, 80, 60)),
        3,
        80,
        60,
    )
    .expect("map denied target");
    wait_quiet(&denied, "denied target mapped");
    let denied_id = window_id_for_app(&denied, "pikes.capture.denied");
    let denied_reply = capture_raw(
        &denied.runtime_dir,
        &capture_request_json(denied_id, None, None),
    );
    assert_capture_error(&denied_reply, "unauthorized");
    // CLI default-deny: nonzero exit, no output file created.
    let out_path = denied.runtime_dir.join("denied.ppm");
    let cli = std::process::Command::new(&pikes_bin)
        .args([
            "capture",
            "--runtime-dir",
            denied.runtime_dir.to_str().expect("runtime dir"),
            "--window",
            &denied_id.to_string(),
            "--output",
            out_path.to_str().expect("output path"),
            "--json",
        ])
        .output()
        .expect("run pikes capture default-deny");
    assert!(
        !cli.status.success(),
        "CLI capture without controller must fail"
    );
    assert!(!out_path.exists(), "denied capture must not create output");
    let cli_json = validate_response_envelope(
        std::str::from_utf8(&cli.stdout)
            .expect("cli stdout utf8")
            .trim(),
    )
    .expect("denied CLI canonical JSON");
    assert_eq!(str_field(&cli_json, "error"), "unauthorized");
    denied.quit();

    // Controller with only the `input` capability cannot capture.
    let spec = format!("{},input", exe.display());
    let mut input_only = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    input_only.wait_epoch_running(1, T);
    let mut input_client =
        SurfaceClient::connect(&input_only.socket_path, true).expect("connect input-only target");
    create_toplevel_pattern(
        &mut input_client,
        1,
        "pikes.capture.inputonly",
        Some((0, 0, 80, 60)),
        4,
        80,
        60,
    )
    .expect("map input-only target");
    wait_quiet(&input_only, "input-only target mapped");
    let input_id = window_id_for_app(&input_only, "pikes.capture.inputonly");
    let input_reply = capture_raw(
        &input_only.runtime_dir,
        &capture_request_json(input_id, None, None),
    );
    assert_capture_error(&input_reply, "unauthorized");
    input_only.quit();

    // Explicit `--trusted-controller PATH,capture` grants capture and the
    // capabilities response describes the versioned capture operation honestly.
    let spec = format!("{},capture", exe.display());
    let mut allowed = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    allowed.wait_epoch_running(1, T);
    let capabilities = allowed.control_cmd(&ControlCommand::Capabilities);
    assert_eq!(str_field(&capabilities, "protocol"), "pikes-control");
    assert_eq!(u64_field(&capabilities, "protocol_version"), 7);
    let operations = array_field(&capabilities, "operations");
    assert_eq!(operations.len(), 8);
    assert!(operations
        .iter()
        .any(|op| op.field("name").and_then(JsonValue::as_str) == Some("capture")));
    let unsupported: Vec<&str> = array_field(&capabilities, "unsupported")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    for name in [
        "continuous_screenshot_service",
        "gpu_backed_capture",
        "clipboard_history_or_sync",
    ] {
        assert!(unsupported.contains(&name), "unsupported {name} missing");
    }
    let authorization = capabilities
        .field("authorization")
        .expect("authorization object");
    assert_eq!(
        str_field(authorization, "scoped_agent_permissions"),
        "explicit_trusted_controller_exe_capabilities_capture_and_input"
    );
    assert_eq!(
        str_field(authorization, "delegated_agent_permissions"),
        "none_not_implemented"
    );
    assert_eq!(
        str_field(authorization, "agent_identity"),
        "not_supported_local_same_uid_only"
    );

    let mut client = SurfaceClient::connect(&allowed.socket_path, true).expect("connect allowed");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.allowed",
        Some((0, 0, 80, 60)),
        9,
        80,
        60,
    )
    .expect("map allowed target");
    wait_quiet(&allowed, "allowed target mapped");
    let window_id = window_id_for_app(&allowed, "pikes.capture.allowed");
    let pattern = pattern_pixels(9, 80, 60);
    let expected_layers =
        vec![CaptureLayer::pattern(0, 0, 80, 60, 0, 0, 80, 60, pattern).clipped(0, 0, 80, 60)];
    let expected_rgb = capture_oracle_rgb(80, 60, &expected_layers);
    let raw = capture_ok(&allowed, window_id);
    verify_capture_image(&raw, 80, 60, &expected_rgb);
    allowed.quit();

    // CLI capture with the `pikes` executable allowlisted writes the verified
    // image with private permissions and exact canonical JSON.
    let mut cli_sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &pikes_bin);
    cli_sess.wait_epoch_running(1, T);
    let mut cli_client =
        SurfaceClient::connect(&cli_sess.socket_path, true).expect("connect CLI target");
    create_toplevel_pattern(
        &mut cli_client,
        1,
        "pikes.capture.cli",
        Some((0, 0, 80, 60)),
        10,
        80,
        60,
    )
    .expect("map CLI target");
    wait_quiet(&cli_sess, "CLI target mapped");
    let cli_id = window_id_for_app(&cli_sess, "pikes.capture.cli");
    let cli_pattern = pattern_pixels(10, 80, 60);
    let cli_layers =
        vec![CaptureLayer::pattern(0, 0, 80, 60, 0, 0, 80, 60, cli_pattern).clipped(0, 0, 80, 60)];
    let cli_expected = capture_oracle_rgb(80, 60, &cli_layers);
    let out_path = cli_sess.runtime_dir.join("cli-capture.ppm");
    let output = std::process::Command::new(&pikes_bin)
        .args([
            "capture",
            "--runtime-dir",
            cli_sess.runtime_dir.to_str().expect("runtime dir"),
            "--window",
            &cli_id.to_string(),
            "--output",
            out_path.to_str().expect("output path"),
            "--json",
        ])
        .output()
        .expect("run pikes capture CLI");
    assert!(
        output.status.success(),
        "CLI capture failed: stdout={} stderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let value = validate_response_envelope(
        std::str::from_utf8(&output.stdout)
            .expect("CLI stdout utf8")
            .trim(),
    )
    .expect("CLI capture envelope");
    assert!(bool_field(&value, "ok"));
    assert_eq!(u64_field(&value, "window_id"), cli_id);
    let image = std::fs::read(&out_path).expect("CLI capture file");
    let (w, h, rgb) = parse_ppm_p6(&image).expect("CLI capture PPM");
    assert_eq!((w, h), (80, 60));
    assert_eq!(rgb, cli_expected);
    assert_eq!(u64_field(&value, "image_bytes"), image.len() as u64);
    assert_eq!(
        str_field(&value, "image_hash"),
        format!("{:016x}", fnv1a64(&image))
    );
    let mode = std::fs::metadata(&out_path)
        .expect("CLI output metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "CLI capture output must be private 0600");
    // Human output shape (a second requested capture, no output file).
    let human = std::process::Command::new(&pikes_bin)
        .args([
            "capture",
            "--runtime-dir",
            cli_sess.runtime_dir.to_str().expect("runtime dir"),
            "--window",
            &cli_id.to_string(),
        ])
        .output()
        .expect("run pikes capture human");
    assert!(human.status.success());
    let human_text = String::from_utf8_lossy(&human.stdout);
    assert!(
        human_text.contains("op=capture"),
        "human output: {human_text}"
    );
    assert!(human_text.contains("freshness=fresh_worker"));
    assert!(human_text.contains("window_id="));
    assert!(cli_client.protocol_error().is_none());
    cli_sess.quit();
}

#[test]
fn capture_rejects_unknown_destroyed_unmapped_and_oversized_targets() {
    let exe = canonical_exe();
    // Pixel-count overflow: commit an 8192x2049 window geometry
    // (16,785,408 pixels > MAX_CAPTURE_PIXELS=16,777,216) using tiny 1x1 edge
    // subsurfaces; both axes stay within MAX_CAPTURE_DIM and the setup needs
    // only 1x1 buffers on the default output, so the authority rejects the
    // request before allocating a memfd or asking the worker, with no response
    // pixels.
    let mut sess = SessionProc::launch_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect oversized");
    client
        .create_toplevel(1, "pikes.capture.large")
        .expect("oversized toplevel");
    client.commit_empty(1).expect("initial empty commit");
    client.wait_configure(1, 1, T).expect("initial configure");
    client
        .ack_latest_configure(1)
        .expect("ack initial configure");
    client.commit_pattern(1, 15, 1, 1).expect("map tiny root");
    wait_quiet(&sess, "oversized root mapped");
    let large_id = scene_window_id(&sess);
    client
        .create_subsurface(2, 1)
        .expect("right edge subsurface");
    client
        .subsurface_set_position(2, 8191, 0)
        .expect("right edge pos");
    client
        .commit_solid(2, BLUE, 1, 1)
        .expect("right edge frame");
    client
        .create_subsurface(3, 1)
        .expect("bottom edge subsurface");
    client
        .subsurface_set_position(3, 0, 2048)
        .expect("bottom edge pos");
    client
        .commit_solid(3, GREEN, 1, 1)
        .expect("bottom edge frame");
    client.commit_empty(1).expect("apply edge subsurfaces");
    wait_quiet(&sess, "oversized edge subsurfaces mapped");
    client
        .set_window_geometry(1, 0, 0, 8192, 2049)
        .expect("oversized window geometry");
    client.commit_empty(1).expect("apply oversized geometry");
    wait_quiet(&sess, "oversized geometry mapped");
    let large = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(large_id, None, None),
    );
    assert_capture_error(&large, "capture_too_large");
    let unknown = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(9_999_999, None, None),
    );
    assert_capture_error(&unknown, "unknown_window");
    let zero = capture_raw(
        &sess.runtime_dir,
        r#"{"protocol_version":7,"op":"capture","window_id":0}"#,
    );
    assert_capture_error(&zero, "invalid_target");
    assert!(client.protocol_error().is_none());
    sess.quit();

    // Destroyed and unmapped targets fail explicitly with no descriptor.
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.destroy",
        Some((0, 0, 64, 48)),
        16,
        64,
        48,
    )
    .expect("map destroy target");
    wait_quiet(&sess, "destroy target mapped");
    let destroy_id = window_id_for_app(&sess, "pikes.capture.destroy");
    let ok = capture_ok(&sess, destroy_id);
    let destroy_hash = str_field(&ok.value, "image_hash").to_string();
    assert_no_pixel_leak(&sess, &destroy_hash);
    client.destroy_surface_group(1).expect("destroy target");
    wait_quiet(&sess, "destroyed target removed");
    let destroyed = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(destroy_id, None, None),
    );
    assert_capture_error(&destroyed, "unknown_window");

    create_toplevel_pattern(
        &mut client,
        2,
        "pikes.capture.unmap",
        Some((0, 0, 64, 48)),
        17,
        64,
        48,
    )
    .expect("map unmap target");
    wait_quiet(&sess, "unmap target mapped");
    let unmap_id = window_id_for_app(&sess, "pikes.capture.unmap");
    client.commit_null(2).expect("unmap target");
    wait_quiet(&sess, "unmap processed");
    let unmapped = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(unmap_id, None, None),
    );
    assert_capture_error(&unmapped, "window_gone");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_large_1080p_window_with_bounded_idle_resources() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_output_size_and_capture_controller(
        1000, 3000, 1920, 1080, &exe,
    );
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect 1080p target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.large1080",
        Some((0, 0, 1920, 1080)),
        31,
        1920,
        1080,
    )
    .expect("map 1080p target");
    wait_quiet(&sess, "1080p target mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.large1080");
    let authority_rss_before = sess.rss_kib();
    let worker_pid = sess.worker_pid();
    assert!(worker_pid > 0, "worker pid missing");
    let worker_rss_before = proc_rss_kib(worker_pid);

    let pattern = pattern_pixels(31, 1920, 1080);
    let expected_layers = vec![
        CaptureLayer::pattern(0, 0, 1920, 1080, 0, 0, 1920, 1080, pattern)
            .clipped(0, 0, 1920, 1080),
    ];
    let expected_rgb = capture_oracle_rgb(1920, 1080, &expected_layers);
    let reply = capture_ok(&sess, window_id);
    verify_capture_image(&reply, 1920, 1080, &expected_rgb);
    assert_eq!(u64_field(&reply.value, "window_id"), window_id);
    assert_eq!(str_field(&reply.value, "freshness"), "fresh_worker");
    assert_eq!(
        str_field(&reply.value, "materializer"),
        "presentation_worker"
    );
    assert_eq!(u64_field(&reply.value, "worker_epoch"), sess.epoch());
    let image = reply
        .image
        .as_ref()
        .expect("1080p capture must deliver an image descriptor");
    let expected_image_bytes = b"P6\n1920 1080\n255\n".len() + 1920 * 1080 * 3;
    assert_eq!(image.len(), expected_image_bytes);
    assert_eq!(
        u64_field(&reply.value, "image_bytes"),
        expected_image_bytes as u64
    );
    let hash = str_field(&reply.value, "image_hash").to_string();
    assert_no_pixel_leak(&sess, &hash);

    std::thread::sleep(Duration::from_millis(50));
    wait_quiet(&sess, "idle after 1080p capture");
    let authority_rss_after = sess.rss_kib();
    let worker_rss_after = proc_rss_kib(sess.worker_pid());
    assert_eq!(
        sess.worker_pid(),
        worker_pid,
        "capture must not replace the presentation worker"
    );
    assert!(
        authority_rss_after.saturating_sub(authority_rss_before) <= 4 * 1024,
        "authority idle RSS inflated after capture: before={authority_rss_before} KiB after={authority_rss_after} KiB"
    );
    assert!(
        worker_rss_after.saturating_sub(worker_rss_before) <= 32 * 1024,
        "worker idle RSS inflated after capture: before={worker_rss_before} KiB after={worker_rss_after} KiB"
    );
    println!(
        "capture-1080p: width=1920 height=1080 image_bytes={expected_image_bytes} authority_rss_before_kib={authority_rss_before} authority_rss_after_kib={authority_rss_after} worker_rss_before_kib={worker_rss_before} worker_rss_after_kib={worker_rss_after}"
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_lock_rejection_and_worker_failure_unavailable_recovery() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.lifecycle",
        Some((0, 0, 80, 60)),
        6,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.lifecycle");
    let pattern = pattern_pixels(6, 80, 60);
    let expected_layers = vec![
        CaptureLayer::pattern(0, 0, 80, 60, 0, 0, 80, 60, pattern.clone()).clipped(0, 0, 80, 60),
    ];
    let expected_rgb = capture_oracle_rgb(80, 60, &expected_layers);
    let baseline = capture_ok(&sess, window_id);
    verify_capture_image(&baseline, 80, 60, &expected_rgb);
    let hash = str_field(&baseline.value, "image_hash").to_string();
    let baseline_epoch = u64_field(&baseline.value, "worker_epoch");

    // Worker recovering/paused before Ready: explicit unavailable, never a
    // fabricated capture and never a false fresh_worker claim.
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "replacement worker paused before ready");
    sess.wait_status(
        |s| s.get("phase").is_some_and(|v| v == "recovering"),
        T,
        "recovering after worker kill",
    );
    let recovering = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&recovering, "capture_unavailable");
    assert_eq!(str_field(&recovering.value, "freshness"), "unavailable");
    sess.release_fault();
    sess.wait_epoch_running(baseline_epoch + 1, T);
    wait_quiet(&sess, "recovered worker running");
    let recovered = capture_ok(&sess, window_id);
    verify_capture_image(&recovered, 80, 60, &expected_rgb);
    assert_eq!(str_field(&recovered.value, "freshness"), "fresh_worker");
    assert!(u64_field(&recovered.value, "worker_epoch") > baseline_epoch);
    assert_no_pixel_leak(&sess, &hash);

    // Lock engaging/locked/unlocked/lost: every non-unlocked phase rejects
    // capture (`locked`), unlock restores a fresh authorized capture, and a
    // destroyed lock (lost) keeps rejections fail-closed.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let engaging = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&engaging, "locked");
    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial)
        .expect("ack lock configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("lock locked");
    let locked = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&locked, "locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    wait_quiet(&sess, "post-unlock quiet");
    let unlocked = capture_ok(&sess, window_id);
    verify_capture_image(&unlocked, 80, 60, &expected_rgb);

    let mut lost_lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lost lock client");
    let configure = lost_lock
        .lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("relock");
    assert!(configure.serial > 0);
    lost_lock.wait_locked(T).expect("relocked");
    lost_lock.destroy_lock().expect("destroy locked lock");
    let _ = lost_lock.wait_protocol_error(T).expect("invalid_destroy");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lock lost",
    );
    let lost = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&lost, "locked");
    assert!(client.protocol_error().is_none());
    assert_no_pixel_leak(&sess, &hash);
    sess.quit();
}

#[test]
fn capture_pending_worker_failure_returns_unavailable_then_recovers() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.pending",
        Some((0, 0, 80, 60)),
        13,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.pending");
    let pattern1 = pattern_pixels(13, 80, 60);
    let expected1 = capture_oracle_rgb(
        80,
        60,
        &[CaptureLayer::pattern(0, 0, 80, 60, 0, 0, 80, 60, pattern1).clipped(0, 0, 80, 60)],
    );
    let baseline = capture_ok(&sess, window_id);
    verify_capture_image(&baseline, 80, 60, &expected1);
    let baseline_content = u64_field(&baseline.value, "content_generation");

    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "replacement worker paused at recv boundary",
    );
    // The next Present hits the armed Recv pause; the worker is then blocked
    // before reading the following capture request.
    client
        .commit_pattern(1, 14, 80, 60)
        .expect("commit into paused worker");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "recv_pause marker");

    let dir = sess.runtime_dir.clone();
    let request = capture_request_json(window_id, None, None);
    let capture_thread = std::thread::spawn(move || {
        pikes::ctl::control_request_with_fd(&dir, &request).map(|(text, fd)| (text, fd.is_some()))
    });
    let deadline = Instant::now() + T;
    loop {
        let requested = capture_events(&sess).iter().any(|event| {
            event.field("outcome").and_then(JsonValue::as_str) == Some("requested")
                && event.field("window_id").and_then(JsonValue::as_u64) == Some(window_id)
        });
        if requested {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "capture request never became pending"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // Kill the paused worker: the authority must fail the pending capture
    // explicitly (`capture_unavailable`, freshness=unavailable) without pixels.
    sess.kill_worker(Signal::KILL);
    let (raw, has_fd) = capture_thread
        .join()
        .expect("capture thread")
        .expect("capture control response");
    assert!(
        !has_fd,
        "failed pending capture must not deliver a descriptor"
    );
    let failed = validate_response_envelope(&raw).expect("canonical failed capture JSON");
    assert!(!bool_field(&failed, "ok"));
    assert_eq!(str_field(&failed, "op"), "capture");
    assert_eq!(str_field(&failed, "error"), "capture_unavailable");
    assert_eq!(str_field(&failed, "freshness"), "unavailable");
    assert!(failed.field("image_hash").is_none());

    sess.wait_epoch_running(epoch_before + 2, T);
    wait_quiet(&sess, "post-failure replacement running");
    let pattern2 = pattern_pixels(14, 80, 60);
    let expected2 = capture_oracle_rgb(
        80,
        60,
        &[CaptureLayer::pattern(0, 0, 80, 60, 0, 0, 80, 60, pattern2).clipped(0, 0, 80, 60)],
    );
    let recovered = capture_ok(&sess, window_id);
    verify_capture_image(&recovered, 80, 60, &expected2);
    assert_eq!(str_field(&recovered.value, "freshness"), "fresh_worker");
    assert!(u64_field(&recovered.value, "worker_epoch") >= epoch_before + 2);
    assert_ne!(
        u64_field(&recovered.value, "content_generation"),
        baseline_content,
        "new content commit changes content generation"
    );
    let events = capture_events(&sess);
    assert!(events.iter().any(|event| {
        event.field("outcome").and_then(JsonValue::as_str) == Some("unavailable")
            && event.field("window_id").and_then(JsonValue::as_u64) == Some(window_id)
    }));
    assert_no_pixel_leak(&sess, str_field(&recovered.value, "image_hash"));
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_pending_lock_engagement_fails_closed_without_pixels() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.lockpending",
        Some((0, 0, 80, 60)),
        17,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.lockpending");
    let expected = capture_oracle_rgb(
        80,
        60,
        &[
            CaptureLayer::pattern(0, 0, 80, 60, 0, 0, 80, 60, pattern_pixels(17, 80, 60))
                .clipped(0, 0, 80, 60),
        ],
    );
    let baseline = capture_ok(&sess, window_id);
    verify_capture_image(&baseline, 80, 60, &expected);
    let baseline_hash = str_field(&baseline.value, "image_hash").to_string();

    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "replacement worker paused at recv boundary",
    );
    client
        .commit_pattern(1, 19, 80, 60)
        .expect("commit into paused worker");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "recv_pause marker");

    let dir = sess.runtime_dir.clone();
    let request = capture_request_json(window_id, None, None);
    let capture_thread = std::thread::spawn(move || {
        pikes::ctl::control_request_with_fd(&dir, &request).map(|(text, fd)| (text, fd.is_some()))
    });
    let deadline = Instant::now() + T;
    loop {
        let requested = capture_events(&sess).iter().any(|event| {
            event.field("outcome").and_then(JsonValue::as_str) == Some("requested")
                && event.field("window_id").and_then(JsonValue::as_u64) == Some(window_id)
        });
        if requested {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{}",
            failure_diagnostics(&sess, "capture request never became pending")
        );
        std::thread::sleep(Duration::from_millis(5));
    }

    // Lock engagement while the capture is pending must fail it closed: no
    // worker pixels are delivered after the lock transition.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    let lock_deadline = Instant::now() + T;
    loop {
        if sess
            .status()
            .get("lock_phase")
            .is_some_and(|v| v == "engaging")
        {
            break;
        }
        assert!(
            Instant::now() < lock_deadline,
            "{}",
            failure_diagnostics(&sess, "timeout waiting for lock engaging")
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let (raw, has_fd) = match capture_thread.join() {
        Ok(Ok(reply)) => reply,
        Ok(Err(error)) => panic!(
            "{}",
            failure_diagnostics(&sess, &format!("capture control response failed: {error}"))
        ),
        Err(_) => panic!(
            "capture thread panicked; {}",
            failure_diagnostics(&sess, "capture thread panicked")
        ),
    };
    assert!(
        !has_fd,
        "locked pending capture must not deliver a descriptor"
    );
    let failed = validate_response_envelope(&raw).expect("canonical failed capture JSON");
    assert!(!bool_field(&failed, "ok"));
    assert_eq!(str_field(&failed, "op"), "capture");
    assert_eq!(str_field(&failed, "error"), "capture_unavailable");
    assert_eq!(str_field(&failed, "freshness"), "unavailable");
    assert!(failed.field("image_hash").is_none());
    let blocked = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&blocked, "locked");
    let events = capture_events(&sess);
    assert!(events.iter().any(|event| {
        event.field("outcome").and_then(JsonValue::as_str) == Some("unavailable")
            && event.field("window_id").and_then(JsonValue::as_u64) == Some(window_id)
    }));
    assert_no_pixel_leak(&sess, &baseline_hash);
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn capture_popup_outside_parent_signed_bounds_generation_lock_and_recovery() {
    let exe = canonical_exe();
    let mut sess = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    sess.wait_epoch_running(1, T);
    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut target,
        1,
        "pikes.capture.popup",
        Some((0, 0, 120, 90)),
        21,
        120,
        90,
    )
    .expect("map popup target");
    wait_quiet(&sess, "popup target mapped");

    let left_up = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 30,
        anchor_y: 25,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 5,  // top_left
        gravity: 5, // top_left
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let left_cfg = open_popup(&mut target, 2, 1, &left_up).expect("left/up popup");
    assert_eq!(left_cfg, (-10, -5, 40, 30));
    target
        .commit_solid(2, BLUE, 40, 30)
        .expect("left/up popup frame");

    let right_down = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 100,
        anchor_y: 70,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 8,  // bottom_right
        gravity: 8, // bottom_right
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let right_cfg = open_popup(&mut target, 3, 1, &right_down).expect("right/down popup");
    assert_eq!(right_cfg, (110, 80, 40, 30));
    target
        .commit_solid(3, YELLOW, 40, 30)
        .expect("right/down popup frame");
    target.commit_empty(1).expect("parent hierarchy commit");
    wait_quiet(&sess, "outside popups mapped");

    // Unrelated overlapping floating window and top panel stay excluded.
    let mut other = SurfaceClient::connect(&sess.socket_path, true).expect("connect other");
    create_toplevel_pattern(
        &mut other,
        1,
        "pikes.capture.popup.other",
        Some((0, 0, 120, 90)),
        22,
        120,
        90,
    )
    .expect("map other");
    wait_quiet(&sess, "other mapped");
    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let layout_generation = u64_field(&workspace, "layout_generation");
    let other_id = window_id_for_app(&sess, "pikes.capture.popup.other");
    apply_action(
        &sess,
        ControlAction::ToggleFloat {
            window_id: other_id,
        },
        layout_generation,
        &session_id,
    );
    wait_quiet(&sess, "other floating");
    let mut panel = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes.capture.popup.panel",
        false,
    )
    .expect("connect panel");
    panel.set_anchor(13);
    panel.set_size(0, 20);
    panel.set_exclusive_zone(-1);
    let _ = panel.handshake(T).expect("panel handshake");
    panel.commit_solid(PANEL, 320, 20, T).expect("panel frame");
    wait_quiet(&sess, "panel mapped");

    let window_id = window_id_for_app(&sess, "pikes.capture.popup");
    let root_pattern = pattern_pixels(21, 120, 90);
    // Bounds union: root (0..120, 0..90), left/up popup (-10..30, -5..25),
    // right/down popup (110..150, 80..110) -> origin (-10,-5), 160x115.
    let expected_layers = vec![
        CaptureLayer::pattern(10, 5, 120, 90, 0, 0, 120, 90, root_pattern.clone()),
        CaptureLayer::solid(0, 0, 40, 30, BLUE),
        CaptureLayer::solid(120, 85, 40, 30, YELLOW),
    ];
    let expected_rgb = capture_oracle_rgb(160, 115, &expected_layers);
    let first = capture_ok(&sess, window_id);
    verify_capture_image(&first, 160, 115, &expected_rgb);
    assert_eq!(i64_field(&first.value, "origin_x"), -10);
    assert_eq!(i64_field(&first.value, "origin_y"), -5);
    assert_eq!(u64_field(&first.value, "layers"), 3);
    let mut hierarchy_gen = u64_field(&first.value, "hierarchy_generation");
    assert!(hierarchy_gen > 0);
    let content_gen = u64_field(&first.value, "content_generation");
    let layers = &first.image.as_ref().expect("image");
    let (_, _, rgb) = parse_ppm_p6(layers).expect("parse popup capture");
    let pixel = |x: usize, y: usize| -> [u8; 3] {
        let i = (y * 160 + x) * 3;
        [rgb[i], rgb[i + 1], rgb[i + 2]]
    };
    // Popup pixels outside the old parent window bounds are present.
    assert_eq!(pixel(5, 2), [BLUE[2], BLUE[1], BLUE[0]]);
    assert_eq!(pixel(140, 100), [YELLOW[2], YELLOW[1], YELLOW[0]]);
    // Root content origin maps to image pixel (-origin_x, -origin_y).
    let root_i = (50 * 120 + 50) * 4;
    assert_eq!(
        pixel(10 + 50, 5 + 50),
        [
            root_pattern[root_i + 2],
            root_pattern[root_i + 1],
            root_pattern[root_i]
        ]
    );

    // Content-only popup commit changes content_generation, not hierarchy.
    target
        .commit_pattern(2, 55, 40, 30)
        .expect("popup content update");
    wait_quiet(&sess, "popup content update presented");
    let popup_pattern = pattern_pixels(55, 40, 30);
    let expected_layers = vec![
        CaptureLayer::pattern(10, 5, 120, 90, 0, 0, 120, 90, root_pattern.clone()),
        CaptureLayer::pattern(0, 0, 40, 30, 0, 0, 40, 30, popup_pattern.clone()),
        CaptureLayer::solid(120, 85, 40, 30, YELLOW),
    ];
    let expected_rgb = capture_oracle_rgb(160, 115, &expected_layers);
    let content_only = capture_ok(&sess, window_id);
    verify_capture_image(&content_only, 160, 115, &expected_rgb);
    assert_ne!(
        u64_field(&content_only.value, "content_generation"),
        content_gen,
        "content-only popup commit changes content generation"
    );
    assert_eq!(
        u64_field(&content_only.value, "hierarchy_generation"),
        hierarchy_gen,
        "content-only popup commit keeps hierarchy generation"
    );
    assert_eq!(i64_field(&content_only.value, "origin_x"), -10);
    assert_eq!(i64_field(&content_only.value, "origin_y"), -5);

    // A popup input-region change without geometry movement advances the
    // hierarchy generation while pixels/bounds stay identical.
    target
        .set_input_region(2, &[FixtureRegionRect::add(4, 4, 10, 10)])
        .expect("popup input region");
    target
        .commit_empty(2)
        .expect("popup state-only region commit");
    wait_quiet(&sess, "popup input region committed");
    let expected_rgb = capture_oracle_rgb(160, 115, &expected_layers);
    let region_only = capture_ok(&sess, window_id);
    verify_capture_image(&region_only, 160, 115, &expected_rgb);
    let region_hierarchy_gen = u64_field(&region_only.value, "hierarchy_generation");
    assert_ne!(
        region_hierarchy_gen, hierarchy_gen,
        "popup input-region-only commit advances hierarchy generation"
    );
    assert_eq!(i64_field(&region_only.value, "origin_x"), -10);
    assert_eq!(i64_field(&region_only.value, "origin_y"), -5);
    let region_stale = capture_raw(
        &sess.runtime_dir,
        &capture_request_json_with_hierarchy(window_id, None, Some(hierarchy_gen), None),
    );
    assert_capture_error(&region_stale, "stale_hierarchy_generation");
    assert_eq!(
        u64_field(&region_stale.value, "current_hierarchy_generation"),
        region_hierarchy_gen
    );
    let region_exact = capture_raw(
        &sess.runtime_dir,
        &capture_request_json_with_hierarchy(window_id, None, Some(region_hierarchy_gen), None),
    );
    assert!(bool_field(&region_exact.value, "ok"));
    verify_capture_image(&region_exact, 160, 115, &expected_rgb);
    hierarchy_gen = region_hierarchy_gen;

    // Popup reposition changes hierarchy geometry/generation and invalidates
    // an old expected_hierarchy_generation precondition.
    let moved = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 20,
        anchor_y: 15,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 5,
        gravity: 5,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: true,
    };
    let positioner = target.create_positioner(&moved);
    target
        .popup_reposition(2, &positioner, 77)
        .expect("popup reposition");
    target
        .wait_repositioned(2, 77, T)
        .expect("repositioned token");
    target
        .wait_popup_configure(2, 2, T)
        .expect("popup reconfigure");
    target.wait_configure(2, 2, T).expect("xdg reconfigure");
    assert_eq!(
        target.popup_configures(2).last().copied(),
        Some((-20, -15, 40, 30))
    );
    target.ack_latest_configure(2).expect("ack reposition");
    wait_quiet(&sess, "popup reposition applied");
    let expected_layers = vec![
        CaptureLayer::pattern(20, 15, 120, 90, 0, 0, 120, 90, root_pattern.clone()),
        CaptureLayer::pattern(0, 0, 40, 30, 0, 0, 40, 30, popup_pattern.clone()),
        CaptureLayer::solid(130, 95, 40, 30, YELLOW),
    ];
    let expected_rgb = capture_oracle_rgb(170, 125, &expected_layers);
    let repositioned = capture_ok(&sess, window_id);
    verify_capture_image(&repositioned, 170, 125, &expected_rgb);
    assert_eq!(i64_field(&repositioned.value, "origin_x"), -20);
    assert_eq!(i64_field(&repositioned.value, "origin_y"), -15);
    let new_hierarchy_gen = u64_field(&repositioned.value, "hierarchy_generation");
    assert_ne!(new_hierarchy_gen, hierarchy_gen);
    let stale = capture_raw(
        &sess.runtime_dir,
        &capture_request_json_with_hierarchy(window_id, None, Some(hierarchy_gen), None),
    );
    assert_capture_error(&stale, "stale_hierarchy_generation");
    assert_eq!(
        u64_field(&stale.value, "expected_hierarchy_generation"),
        hierarchy_gen
    );
    assert_eq!(
        u64_field(&stale.value, "current_hierarchy_generation"),
        new_hierarchy_gen
    );
    let exact = capture_raw(
        &sess.runtime_dir,
        &capture_request_json_with_hierarchy(window_id, None, Some(new_hierarchy_gen), None),
    );
    assert!(
        bool_field(&exact.value, "ok"),
        "exact hierarchy: {}",
        exact.raw
    );
    verify_capture_image(&exact, 170, 125, &expected_rgb);

    // Popup unmap/destroy changes hierarchy generation and bounds.
    target.destroy_popup(3).expect("unmap right/down popup");
    wait_quiet(&sess, "right/down popup unmapped");
    let expected_layers = vec![
        CaptureLayer::pattern(20, 15, 120, 90, 0, 0, 120, 90, root_pattern.clone()),
        CaptureLayer::pattern(0, 0, 40, 30, 0, 0, 40, 30, popup_pattern.clone()),
    ];
    let expected_rgb = capture_oracle_rgb(140, 105, &expected_layers);
    let unmapped = capture_ok(&sess, window_id);
    verify_capture_image(&unmapped, 140, 105, &expected_rgb);
    assert_eq!(i64_field(&unmapped.value, "origin_x"), -20);
    assert_eq!(i64_field(&unmapped.value, "origin_y"), -15);
    assert_eq!(u64_field(&unmapped.value, "layers"), 2);
    let unmapped_gen = u64_field(&unmapped.value, "hierarchy_generation");
    assert_ne!(unmapped_gen, new_hierarchy_gen);

    // A popup whose mapped hierarchy exceeds capture bounds rejects
    // capture_too_large instead of panicking or returning window_gone.
    let overflow = PositionerSpec {
        width: 8192,
        height: 1,
        anchor_x: 100,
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
    let overflow_cfg = open_popup(&mut target, 4, 1, &overflow).expect("overflow popup");
    assert_eq!(overflow_cfg, (110, 20, 8192, 1));
    target
        .commit_solid(4, GREEN, 8192, 1)
        .expect("overflow popup frame");
    target.commit_empty(1).expect("overflow parent commit");
    wait_quiet(&sess, "overflow popup mapped");
    let too_large = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&too_large, "capture_too_large");
    target.destroy_popup(4).expect("destroy overflow popup");
    wait_quiet(&sess, "overflow popup unmapped");

    // Worker SIGKILL recovery preserves signed geometry and hierarchy capture.
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "recovered after kill");
    let expected_layers = vec![
        CaptureLayer::pattern(20, 15, 120, 90, 0, 0, 120, 90, root_pattern.clone()),
        CaptureLayer::pattern(0, 0, 40, 30, 0, 0, 40, 30, popup_pattern.clone()),
    ];
    let expected_rgb = capture_oracle_rgb(140, 105, &expected_layers);
    let recovered = capture_ok(&sess, window_id);
    verify_capture_image(&recovered, 140, 105, &expected_rgb);
    assert_eq!(i64_field(&recovered.value, "origin_x"), -20);
    assert_eq!(i64_field(&recovered.value, "origin_y"), -15);
    assert_eq!(
        u64_field(&recovered.value, "hierarchy_generation"),
        unmapped_gen,
        "worker recovery keeps hierarchy generation"
    );
    assert!(u64_field(&recovered.value, "worker_epoch") > epoch_before);

    // Lock phases reject capture while the outer popup hierarchy stays mapped.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let engaging = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&engaging, "locked");
    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial)
        .expect("ack lock configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("lock locked");
    let locked = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&locked, "locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    wait_quiet(&sess, "post-unlock quiet");
    panel.destroy_surface().expect("destroy panel");
    assert!(target.protocol_error().is_none());
    assert!(other.protocol_error().is_none());
    sess.quit();
}

#[cfg(feature = "accelerated-gl")]
#[test]
fn capture_accelerated_gpu_worker_reports_unavailable_honestly() {
    let exe = canonical_exe();
    let mut sess =
        SessionProc::launch_with_presenter_and_capture_controller(2000, 3000, "accelerated", &exe);
    let status = sess.wait_epoch_running(1, T);
    assert_eq!(status["worker_presenter"], "accelerated");
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.capture.accelerated",
        Some((0, 0, 60, 40)),
        18,
        60,
        40,
    )
    .expect("map accelerated target");
    wait_quiet(&sess, "accelerated target mapped");
    let window_id = window_id_for_app(&sess, "pikes.capture.accelerated");
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&reply, "capture_unavailable");
    assert_eq!(str_field(&reply.value, "freshness"), "unavailable");
    assert_eq!(
        sess.status().get("phase").map(String::as_str),
        Some("running"),
        "unavailable capture must not kill or degrade the GPU worker"
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}
