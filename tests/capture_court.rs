//! Bounded per-window capture court (ignored; run via `./lab/run capture-court`).
//!
//! Deterministic real-client matrix over the replacement software worker:
//! authorized window-hierarchy oracle, unrelated floating window and top panel
//! exclusion, hidden workspace retention, generation/freshness metadata,
//! default-deny/capability authorization, CLI descriptor delivery and private
//! file output, lock rejection across engaging/locked/unlocked/lost, worker
//! failure honest unavailable + recovery, and no pixel/hash logging.

mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_oracle_rgb, capture_raw,
    capture_request_json, fnv1a64, parse_ppm_p6, str_field, u64_field, verify_capture_image,
    CaptureLayer,
};
use common::surface::{pattern_pixels, PositionerSpec, SurfaceClient};
use common::{FixtureLayer, LayerFixtureClient, LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InspectTarget, JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BLUE: [u8; 4] = [0xE0, 0x20, 0x10, 0xFF];
const GREEN: [u8; 4] = [0x10, 0xC0, 0x20, 0xFF];
const YELLOW: [u8; 4] = [0x20, 0xD0, 0xD0, 0xFF];
const PANEL: [u8; 4] = [0x55, 0xAA, 0x33, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];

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
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn map_toplevel(
    client: &mut SurfaceClient,
    label: usize,
    app_id: &str,
    geometry: (i32, i32, u32, u32),
    tag: u8,
    width: u32,
    height: u32,
) -> Result<(), String> {
    client.create_toplevel(label, app_id)?;
    client.set_window_geometry(
        label,
        geometry.0,
        geometry.1,
        geometry.2 as i32,
        geometry.3 as i32,
    )?;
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

fn capture_ok(sess: &SessionProc, window_id: u64) -> common::capture::CaptureReply {
    let reply = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert!(
        bool_field(&reply.value, "ok"),
        "capture failed: {}",
        reply.raw
    );
    reply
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
    writer.write_all(b"hello 3\n").expect("hello");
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

fn assert_no_pixel_leak(sess: &SessionProc, hashes: &[&str]) {
    let texts = [
        ("status", sess.ctl("status")),
        ("diagnose", sess.ctl("diagnose")),
        ("journal", sess.ctl("journal")),
        (
            "events",
            sess.control(&ControlCommand::Events { since: 0 }.render_request_json()),
        ),
    ];
    for (name, text) in texts {
        assert!(!text.contains("P6\n"), "{name} leaked encoded pixels");
        assert!(
            !text.contains("image_hash") && !text.contains("image_bytes"),
            "{name} leaked capture metadata"
        );
        for hash in hashes {
            assert!(!text.contains(hash), "{name} leaked image hash {hash}");
        }
    }
}

#[ignore = "run via ./lab/run capture-court (bounded software-headless capture matrix)"]
#[test]
fn capture_court_matrix_summary() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("test exe"))
        .expect("canonical test exe");
    let pikes_bin = std::fs::canonicalize(PathBuf::from(env!("CARGO_BIN_EXE_pikes")))
        .expect("canonical pikes binary");
    let mut captured_hashes: Vec<String> = Vec::new();

    let mut sess = SessionProc::launch_wm_with_capture_controllers(
        1000,
        3000,
        &[exe.clone(), pikes_bin.clone()],
    );
    sess.wait_epoch_running(1, T);
    let _installed = install_wm_config(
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

    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    map_toplevel(
        &mut target,
        1,
        "pikes.capture.court",
        (0, 0, 120, 90),
        21,
        120,
        90,
    )
    .expect("map target");
    wait_quiet(&sess, "court target mapped");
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
    target.commit_empty(1).expect("parent commit");
    wait_quiet(&sess, "court hierarchy mapped");

    let mut other = SurfaceClient::connect(&sess.socket_path, true).expect("connect other");
    map_toplevel(
        &mut other,
        1,
        "pikes.capture.court.other",
        (0, 0, 120, 90),
        22,
        120,
        90,
    )
    .expect("map other");
    wait_quiet(&sess, "other mapped");
    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let layout_generation = u64_field(&workspace, "layout_generation");
    let other_id = window_id_for_app(&sess, "pikes.capture.court.other");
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
        "pikes.capture.court.panel",
        false,
    )
    .expect("connect panel");
    panel.set_anchor(13);
    panel.set_size(0, 20);
    panel.set_exclusive_zone(-1);
    let _ = panel.handshake(T).expect("panel handshake");
    panel.commit_solid(PANEL, 320, 20, T).expect("panel frame");
    wait_quiet(&sess, "panel mapped");

    let window_id = window_id_for_app(&sess, "pikes.capture.court");
    let pattern21 = pattern_pixels(21, 120, 90);
    let layers21 = vec![
        CaptureLayer::pattern(0, 0, 120, 90, 0, 0, 120, 90, pattern21).clipped(0, 0, 120, 90),
        CaptureLayer::solid(10, 10, 40, 30, GREEN).clipped(0, 0, 120, 90),
        CaptureLayer::solid(100, 70, 40, 30, YELLOW).clipped(0, 0, 120, 90),
        CaptureLayer::solid(20, 20, 40, 30, BLUE).clipped(0, 0, 120, 90),
    ];
    let rgb21 = capture_oracle_rgb(120, 90, &layers21);
    let first = capture_ok(&sess, window_id);
    verify_capture_image(&first, 120, 90, &rgb21);
    assert_eq!(str_field(&first.value, "freshness"), "fresh_worker");
    assert_eq!(
        str_field(&first.value, "materializer"),
        "presentation_worker"
    );
    assert_eq!(u64_field(&first.value, "layers"), 4);
    assert_eq!(u64_field(&first.value, "worker_epoch"), sess.epoch());
    let content_a = u64_field(&first.value, "content_generation");
    let geometry_a = u64_field(&first.value, "geometry_generation");
    assert_eq!(geometry_a, u64_field(&first.value, "layout_generation"));
    let hash_a = str_field(&first.value, "image_hash").to_string();
    captured_hashes.push(hash_a);

    // Content-only commit changes content fingerprint, not geometry.
    target
        .commit_pattern(1, 23, 120, 90)
        .expect("content update");
    wait_quiet(&sess, "content updated");
    let pattern23 = pattern_pixels(23, 120, 90);
    let layers23 = vec![
        CaptureLayer::pattern(0, 0, 120, 90, 0, 0, 120, 90, pattern23).clipped(0, 0, 120, 90),
        CaptureLayer::solid(10, 10, 40, 30, GREEN).clipped(0, 0, 120, 90),
        CaptureLayer::solid(100, 70, 40, 30, YELLOW).clipped(0, 0, 120, 90),
        CaptureLayer::solid(20, 20, 40, 30, BLUE).clipped(0, 0, 120, 90),
    ];
    let rgb23 = capture_oracle_rgb(120, 90, &layers23);
    let second = capture_ok(&sess, window_id);
    verify_capture_image(&second, 120, 90, &rgb23);
    let content_b = u64_field(&second.value, "content_generation");
    assert_ne!(content_b, content_a);
    assert_eq!(u64_field(&second.value, "geometry_generation"), geometry_a);
    let hash_b = str_field(&second.value, "image_hash").to_string();
    captured_hashes.push(hash_b);

    // Hidden workspace capture retains hierarchy/content, advances geometry.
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
    wait_quiet(&sess, "target moved hidden");
    let hidden_workspace = inspect_workspace(&sess);
    let hidden_entry = array_field(&hidden_workspace, "windows")
        .iter()
        .find(|window| {
            window.field("app_id").and_then(JsonValue::as_str) == Some("pikes.capture.court")
        })
        .expect("hidden target entry");
    assert_eq!(u64_field(hidden_entry, "workspace"), 2);
    assert!(!bool_field(hidden_entry, "visible"));
    let hidden = capture_ok(&sess, window_id);
    verify_capture_image(&hidden, 120, 90, &rgb23);
    assert_eq!(u64_field(&hidden.value, "content_generation"), content_b);
    assert!(u64_field(&hidden.value, "geometry_generation") > geometry_a);
    let hash_hidden = str_field(&hidden.value, "image_hash").to_string();
    assert_eq!(hash_hidden, captured_hashes[1]);
    captured_hashes.push(hash_hidden);

    // CLI capture writes a verified private PPM via out-of-band descriptor.
    let out_path = sess.runtime_dir.join("court-capture.ppm");
    let cli = std::process::Command::new(&pikes_bin)
        .args([
            "capture",
            "--runtime-dir",
            sess.runtime_dir.to_str().expect("runtime dir"),
            "--window",
            &window_id.to_string(),
            "--output",
            out_path.to_str().expect("output path"),
            "--json",
        ])
        .output()
        .expect("run pikes capture");
    assert!(
        cli.status.success(),
        "CLI capture failed: {}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli_json = validate_response_envelope(
        std::str::from_utf8(&cli.stdout)
            .expect("CLI stdout utf8")
            .trim(),
    )
    .expect("CLI capture JSON");
    assert!(bool_field(&cli_json, "ok"));
    let file_bytes = std::fs::read(&out_path).expect("CLI capture file");
    let (w, h, rgb) = parse_ppm_p6(&file_bytes).expect("CLI PPM");
    assert_eq!((w, h), (120, 90));
    assert_eq!(rgb, rgb23);
    assert_eq!(
        str_field(&cli_json, "image_hash"),
        format!("{:016x}", fnv1a64(&file_bytes))
    );
    let mode = std::fs::metadata(&out_path)
        .expect("CLI file metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600);

    // Worker failure: recovering worker yields honest unavailable, replacement
    // restores the accepted scene and a fresh worker capture succeeds.
    let epoch_before = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists());
    sess.wait_status(
        |s| s.get("phase").is_some_and(|v| v == "recovering"),
        T,
        "recovering",
    );
    let unavailable = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&unavailable, "capture_unavailable");
    assert_eq!(str_field(&unavailable.value, "freshness"), "unavailable");
    sess.release_fault();
    sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "recovered");
    let recovered = capture_ok(&sess, window_id);
    verify_capture_image(&recovered, 120, 90, &rgb23);
    assert_eq!(str_field(&recovered.value, "freshness"), "fresh_worker");
    assert!(u64_field(&recovered.value, "worker_epoch") > epoch_before);

    // Lock engaging/locked/unlocked/lost matrix.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "engaging",
    );
    let engaging = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&engaging, "locked");
    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack lock");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("lock commit");
    lock.wait_locked(T).expect("locked");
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
    wait_quiet(&sess, "post unlock");
    // Lock dismisses attached popups (surface hierarchy lock contract); the
    // toplevel and its subsurfaces remain in the captured hierarchy.
    let layers23_after_lock = vec![
        CaptureLayer::pattern(0, 0, 120, 90, 0, 0, 120, 90, pattern_pixels(23, 120, 90))
            .clipped(0, 0, 120, 90),
        CaptureLayer::solid(10, 10, 40, 30, GREEN).clipped(0, 0, 120, 90),
        CaptureLayer::solid(100, 70, 40, 30, YELLOW).clipped(0, 0, 120, 90),
    ];
    let rgb23_after_lock = capture_oracle_rgb(120, 90, &layers23_after_lock);
    let unlocked = capture_ok(&sess, window_id);
    verify_capture_image(&unlocked, 120, 90, &rgb23_after_lock);
    assert_eq!(u64_field(&unlocked.value, "layers"), 3);
    let mut lost = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lost lock");
    let _ = lost.lock_and_commit(LOCK_COL, 320, 240, T).expect("relock");
    lost.wait_locked(T).expect("relocked");
    lost.destroy_lock().expect("destroy locked lock");
    let _ = lost.wait_protocol_error(T).expect("invalid_destroy");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lost",
    );
    let lost_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(window_id, None, None),
    );
    assert_capture_error(&lost_capture, "locked");
    assert_no_pixel_leak(&sess, &[&captured_hashes[0], &captured_hashes[1]]);
    assert!(target.protocol_error().is_none());
    assert!(other.protocol_error().is_none());
    let _ = panel.destroy_surface();
    sess.quit();

    // Default-deny authorization and capability-scoped denial.
    let mut denied = SessionProc::launch_wm(1000, 3000, None);
    denied.wait_epoch_running(1, T);
    let mut denied_client =
        SurfaceClient::connect(&denied.socket_path, true).expect("connect denied");
    map_toplevel(
        &mut denied_client,
        1,
        "pikes.capture.court.denied",
        (0, 0, 64, 48),
        24,
        64,
        48,
    )
    .expect("map denied");
    wait_quiet(&denied, "denied mapped");
    let denied_id = window_id_for_app(&denied, "pikes.capture.court.denied");
    let denied_reply = capture_raw(
        &denied.runtime_dir,
        &capture_request_json(denied_id, None, None),
    );
    assert_capture_error(&denied_reply, "unauthorized");
    denied.quit();
    let input_spec = format!("{},input", exe.display());
    let mut input_only = SessionProc::launch_wm_with_controller_spec(1000, 3000, &input_spec);
    input_only.wait_epoch_running(1, T);
    let mut input_client =
        SurfaceClient::connect(&input_only.socket_path, true).expect("connect input-only");
    map_toplevel(
        &mut input_client,
        1,
        "pikes.capture.court.inputonly",
        (0, 0, 64, 48),
        25,
        64,
        48,
    )
    .expect("map input-only");
    wait_quiet(&input_only, "input-only mapped");
    let input_id = window_id_for_app(&input_only, "pikes.capture.court.inputonly");
    let input_reply = capture_raw(
        &input_only.runtime_dir,
        &capture_request_json(input_id, None, None),
    );
    assert_capture_error(&input_reply, "unauthorized");
    input_only.quit();

    println!(
        "capture-court: PASS backend=software-headless protocol_version=6 format=ppm_p6 hash=fnv1a64 layers=4 \
hierarchy_oracle=exact unrelated_floating_window=excluded top_panel=excluded hidden_workspace=yes \
content_generation=changed_on_commit stable_on_layout geometry_generation=layout_generation \
freshness=fresh_worker/unavailable materializer=presentation_worker fd_mode=scm_rights \
authorization=default_deny+capability_scoped cli_output=mode0600+hash_verified \
worker_failure=unavailable_then_recovery lock=engaging/locked/unlocked/lost_rejected \
no_pixel_log=status+diagnose+journal+events captured_hashes={}",
        captured_hashes.len()
    );
}
