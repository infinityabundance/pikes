//! Authorized target-bound input tests: explicit default-deny capability,
//! stable window id + exact session + optional layout/geometry generation,
//! window-local pointer mapping from authoritative placement, occlusion/layer/
//! popup-grab semantics, atomic key taps with temporary modifiers restored and
//! WM shortcut bypass, lock rejection/revocation, worker-independent delivery
//! during recovery, truthful dispatched/consumed responses, bounded redacted
//! journal and CLI/`text` convenience.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::capture::{
    array_field, assert_capture_error, bool_field, capture_raw, capture_request_json,
    capture_request_json_with_hierarchy, i64_field, str_field, u64_field,
};
use common::surface::{PositionerSpec, SurfaceClient};
use common::{FixtureLayer, FixtureRegionRect, LayerFixtureClient, LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InputAction, InputAxis,
    InspectTarget, JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BTN_LEFT: u32 = 272;
const BTN_DISTINCT: u32 = 60013;
const KEY_A: u32 = 30;
const KEY_Q: u32 = 16;
const KEY_DISTINCT: u32 = 917;
const MOD_SHIFT: u32 = 1;
const MOD_ALT: u32 = 8;
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const GREEN: [u8; 4] = [0x10, 0xC0, 0x20, 0xFF];
const PANEL: [u8; 4] = [0x50, 0x60, 0x70, 0xFF];

fn canonical_exe() -> PathBuf {
    std::fs::canonicalize(std::env::current_exe().expect("current test exe"))
        .expect("canonical test exe")
}

fn input_spec(exe: &Path) -> String {
    format!("{},input", exe.display())
}

fn launch_input_wm(exe: &Path) -> SessionProc {
    SessionProc::launch_wm_with_controller_spec(1000, 3000, &input_spec(exe))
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
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn window_entry_for_app(sess: &SessionProc, app_id: &str) -> JsonValue {
    let workspace = inspect_workspace(sess);
    array_field(&workspace, "windows")
        .iter()
        .find(|window| window.field("app_id").and_then(JsonValue::as_str) == Some(app_id))
        .cloned()
        .unwrap_or_else(|| panic!("window {app_id} missing from inspect workspace"))
}

fn session_and_layout(sess: &SessionProc) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    (
        str_field(&workspace, "authority_session_id").to_string(),
        u64_field(&workspace, "layout_generation"),
    )
}

fn input_cmd(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout_gen: Option<u64>,
    action: InputAction,
) -> (String, JsonValue) {
    let command = ControlCommand::Input {
        window_id,
        expected_layout_generation: layout_gen,
        expected_hierarchy_generation: None,
        expected_session_id: session.to_string(),
        action,
    };
    let raw = sess.control(&command.render_request_json());
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"));
    (raw, value)
}

#[allow(clippy::too_many_arguments)]
fn input_with_hierarchy(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout_gen: Option<u64>,
    hierarchy_gen: Option<u64>,
    action: InputAction,
) -> (String, JsonValue) {
    let command = ControlCommand::Input {
        window_id,
        expected_layout_generation: layout_gen,
        expected_hierarchy_generation: hierarchy_gen,
        expected_session_id: session.to_string(),
        action,
    };
    let raw = sess.control(&command.render_request_json());
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"));
    (raw, value)
}

fn input_raw_json(sess: &SessionProc, request: &str) -> (String, JsonValue) {
    let raw = sess.control(request);
    let value = validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical raw input response {raw:?}: {e}"));
    (raw, value)
}

fn assert_error(reply: &JsonValue, code: &str) {
    assert!(!bool_field(reply, "ok"), "expected error {code}: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "error"), code);
}

fn assert_ok_dispatched(reply: &JsonValue, action: &str) -> u64 {
    assert!(bool_field(reply, "ok"), "input failed: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "input_action"), action);
    let events = u64_field(reply, "dispatched_events");
    assert_eq!(bool_field(reply, "dispatched"), events > 0);
    assert_eq!(str_field(reply, "status"), "dispatched");
    assert!(events > 0, "expected dispatched events: {reply:?}");
    events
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

fn layer_handshake(client: &mut LayerFixtureClient, kb: u32) -> common::LayerConfigureRecord {
    client.set_anchor(5); // top | left
    client.set_size(100, 50);
    client.set_exclusive_zone(-1);
    client.set_keyboard_interactivity(kb);
    let configure = client.handshake(T).expect("layer handshake");
    client
        .commit_solid(PANEL, 100, 50, T)
        .expect("layer solid frame");
    configure
}

fn assert_no_raw_input_leak(sess: &SessionProc, forbidden: &[&str]) {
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
        for needle in forbidden {
            assert!(
                !text.contains(needle),
                "{name} leaked raw input content {needle:?}: {text}"
            );
        }
    }
}

fn agent_input_events(sess: &SessionProc) -> Vec<JsonValue> {
    let events = sess.control_cmd(&ControlCommand::Events { since: 0 });
    array_field(&events, "events")
        .iter()
        .filter(|event| event.field("kind").and_then(JsonValue::as_str) == Some("agent_input"))
        .cloned()
        .collect()
}

#[test]
fn agent_input_authorization_default_deny_capabilities_and_unauthorized() {
    let exe = canonical_exe();

    // No configured controller: fail closed with no target delivery.
    let mut denied = SessionProc::launch_wm(1000, 3000, None);
    denied.wait_epoch_running(1, T);
    let mut denied_client =
        SurfaceClient::connect(&denied.socket_path, true).expect("connect denied target");
    create_toplevel_pattern(
        &mut denied_client,
        1,
        "pikes.agent.denied",
        Some((0, 0, 80, 60)),
        3,
        80,
        60,
    )
    .expect("map denied target");
    wait_quiet(&denied, "denied target mapped");
    let denied_id = window_id_for_app(&denied, "pikes.agent.denied");
    let (session, layout) = session_and_layout(&denied);
    let (raw, value) = input_cmd(
        &denied,
        denied_id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: 10,
            y: 10,
            button: BTN_LEFT,
        },
    );
    assert_error(&value, "unauthorized");
    denied_client.pump(Duration::from_millis(50)).expect("pump");
    assert!(denied_client.pointer_buttons().is_empty());
    assert!(denied_client.pointer_enters().is_empty());
    assert!(raw.contains("\"protocol_version\":7"));
    // Denied attempts are journaled with action kind/outcome/window_id only.
    let events = agent_input_events(&denied);
    assert!(events.iter().any(|event| {
        event.field("outcome").and_then(JsonValue::as_str) == Some("rejected")
            && event.field("input_action").and_then(JsonValue::as_str) == Some("pointer_click")
            && event.field("window_id").and_then(JsonValue::as_u64) == Some(denied_id)
    }));
    denied.quit();

    // Capture-only controller (`--trusted-agent-capture`) cannot input.
    let mut capture_only = SessionProc::launch_wm_with_capture_controller(1000, 3000, &exe);
    capture_only.wait_epoch_running(1, T);
    let mut capture_target =
        SurfaceClient::connect(&capture_only.socket_path, true).expect("connect capture-only");
    create_toplevel_pattern(
        &mut capture_target,
        1,
        "pikes.agent.captureonly",
        Some((0, 0, 80, 60)),
        4,
        80,
        60,
    )
    .expect("map capture-only target");
    wait_quiet(&capture_only, "capture-only target mapped");
    let cap_id = window_id_for_app(&capture_only, "pikes.agent.captureonly");
    let (session, _layout) = session_and_layout(&capture_only);
    let (_, value) = input_cmd(
        &capture_only,
        cap_id,
        &session,
        None,
        InputAction::PointerClick {
            x: 10,
            y: 10,
            button: BTN_LEFT,
        },
    );
    assert_error(&value, "unauthorized");
    capture_only.quit();

    // Explicit capture bit (`PATH,capture`) is also insufficient for input.
    let spec = format!("{},capture", exe.display());
    let mut capture_bit = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    capture_bit.wait_epoch_running(1, T);
    let mut capture_bit_target =
        SurfaceClient::connect(&capture_bit.socket_path, true).expect("connect capture bit");
    create_toplevel_pattern(
        &mut capture_bit_target,
        1,
        "pikes.agent.capturebit",
        Some((0, 0, 80, 60)),
        5,
        80,
        60,
    )
    .expect("map capture-bit target");
    wait_quiet(&capture_bit, "capture-bit target mapped");
    let cap_bit_id = window_id_for_app(&capture_bit, "pikes.agent.capturebit");
    let (session, layout) = session_and_layout(&capture_bit);
    assert!(layout > 0);
    assert!(session.len() >= 16);
    let (_, value) = input_cmd(
        &capture_bit,
        cap_bit_id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_error(&value, "unauthorized");
    capture_bit.quit();

    // Explicit input capability grants the primitive and advertises honest
    // capabilities (8 operations, input permission/limits/schema).
    let mut allowed = launch_input_wm(&exe);
    allowed.wait_epoch_running(1, T);
    let capabilities = allowed.control_cmd(&ControlCommand::Capabilities);
    assert_eq!(str_field(&capabilities, "protocol"), "pikes-control");
    assert_eq!(u64_field(&capabilities, "protocol_version"), 7);
    let operations = array_field(&capabilities, "operations");
    assert_eq!(operations.len(), 8);
    let input_op = operations
        .iter()
        .find(|op| op.field("name").and_then(JsonValue::as_str) == Some("input"))
        .expect("input operation capability");
    assert_eq!(str_field(input_op, "permission"), "authorize_input");
    assert!(!bool_field(input_op, "read_only"));
    assert!(bool_field(input_op, "requires_expected_session"));
    assert!(!bool_field(input_op, "requires_expected_layout_generation"));
    assert_eq!(u64_field(input_op, "response_bound_bytes"), 4096);
    let limits = capabilities.field("limits").expect("limits");
    assert_eq!(u64_field(limits, "max_input_response_bytes"), 4096);
    let authorization = capabilities.field("authorization").expect("authorization");
    assert_eq!(
        str_field(authorization, "scoped_agent_permissions"),
        "explicit_trusted_controller_exe_capabilities_capture_and_input"
    );
    assert_eq!(
        str_field(authorization, "delegated_agent_permissions"),
        "none_not_implemented"
    );
    let permissions = array_field(&capabilities, "permissions");
    assert!(permissions.iter().any(|item| {
        item.as_str()
            == Some(
                "scoped_capture_and_input_explicit_controller_capabilities_no_delegated_identity",
            )
    }));
    assert!(permissions.iter().any(|item| {
        item.as_str() == Some("input:explicit_trusted_controller_executable_plus_capability_same_uid_unlocked_target_bound")
    }));
    let unsupported: Vec<&str> = array_field(&capabilities, "unsupported")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    assert!(unsupported.contains(&"unbounded_input_injection_or_general_agent_access"));
    assert!(unsupported.contains(&"application_level_input_success_confirmation"));
    let constraints: Vec<&str> = array_field(&capabilities, "constraints")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    assert!(constraints
        .iter()
        .any(|item| item.contains("input_journal_records_action_kind_outcome_and_window_id_only")));
    let schemas = array_field(&capabilities, "schemas");
    assert!(schemas
        .iter()
        .any(|schema| schema.field("name").and_then(JsonValue::as_str) == Some("input")));

    let mut target = SurfaceClient::connect(&allowed.socket_path, true).expect("connect allowed");
    create_toplevel_pattern(
        &mut target,
        1,
        "pikes.agent.allowed",
        Some((0, 0, 80, 60)),
        6,
        80,
        60,
    )
    .expect("map allowed target");
    wait_quiet(&allowed, "allowed target mapped");
    let id = window_id_for_app(&allowed, "pikes.agent.allowed");
    let (session, _) = session_and_layout(&allowed);
    let (_, value) = input_cmd(
        &allowed,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 10,
            y: 20,
            button: BTN_LEFT,
        },
    );
    let events = assert_ok_dispatched(&value, "pointer_click");
    target
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "target pointer click")
        .expect("target receives authorized click");
    assert_eq!(target.pointer_buttons()[0].1, BTN_LEFT);
    assert!(target.pointer_buttons()[0].2);
    assert!(!target.pointer_buttons()[1].2);
    assert_eq!(
        target.pointer_enters().last().copied(),
        Some((target.surface_id(1).expect("surface id"), 10.0, 20.0))
    );
    assert!(events >= 2);
    allowed.quit();
}

#[test]
fn agent_input_pointer_mapping_occlusion_swap_content_redraw_and_generation() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);

    let mut a = SurfaceClient::connect(&sess.socket_path, true).expect("connect a");
    create_toplevel_pattern(&mut a, 1, "pikes.agent.a", None, 11, 320, 240).expect("map a");
    wait_quiet(&sess, "a mapped");
    let mut b = SurfaceClient::connect(&sess.socket_path, true).expect("connect b");
    create_toplevel_pattern(&mut b, 1, "pikes.agent.b", None, 12, 320, 240).expect("map b");
    wait_quiet(&sess, "b mapped");

    let a_id = window_id_for_app(&sess, "pikes.agent.a");
    let b_id = window_id_for_app(&sess, "pikes.agent.b");
    let a_before = window_entry_for_app(&sess, "pikes.agent.a");
    let b_before = window_entry_for_app(&sess, "pikes.agent.b");
    assert!(u64_field(&a_before, "x") < u64_field(&b_before, "x"));
    let b_enters = b.pointer_enters().len();
    let b_buttons = b.pointer_buttons().len();
    let b_keys = b.keyboard_keys().len();
    let (session, layout_before_swap) = session_and_layout(&sess);

    // Move A to the right tile; A's stable window_id survives placement change
    // and the old generation-pinned input request is stale (no state/event).
    apply_action(
        &sess,
        ControlAction::SwapWindow {
            window_id: a_id,
            direction: pikes::core::wm::Direction::Right,
        },
        layout_before_swap,
        &session,
    );
    wait_quiet(&sess, "a swapped right");
    let a_after = window_entry_for_app(&sess, "pikes.agent.a");
    let b_after = window_entry_for_app(&sess, "pikes.agent.b");
    assert!(u64_field(&a_after, "x") > u64_field(&b_after, "x"));
    assert_eq!(u64_field(&a_after, "window_id"), a_id);
    let (_, stale_reply) = input_cmd(
        &sess,
        a_id,
        &session,
        Some(layout_before_swap),
        InputAction::PointerClick {
            x: 10,
            y: 20,
            button: BTN_LEFT,
        },
    );
    assert_error(&stale_reply, "stale_layout_generation");
    assert_eq!(
        u64_field(&stale_reply, "expected_layout_generation"),
        layout_before_swap
    );
    assert!(u64_field(&stale_reply, "current_layout_generation") > layout_before_swap);
    a.pump(Duration::from_millis(50)).expect("pump a");
    b.pump(Duration::from_millis(50)).expect("pump b");
    assert!(a.pointer_buttons().is_empty());
    assert!(a.pointer_enters().is_empty());
    assert_eq!(b.pointer_enters().len(), b_enters);

    // A fullscreen B occludes the whole output: a target-bound click on A must
    // be rejected instead of redirected to B, before any pointer mutation.
    let (session, layout) = session_and_layout(&sess);
    apply_action(
        &sess,
        ControlAction::ToggleFullscreen { window_id: b_id },
        layout,
        &session,
    );
    wait_quiet(&sess, "b fullscreen");
    let (session, layout) = session_and_layout(&sess);
    let (_, occluded) = input_cmd(
        &sess,
        a_id,
        &session,
        None,
        InputAction::PointerClick {
            x: 10,
            y: 20,
            button: BTN_LEFT,
        },
    );
    assert_error(&occluded, "no_target");
    a.pump(Duration::from_millis(50)).expect("pump a");
    b.pump(Duration::from_millis(50)).expect("pump b");
    assert!(a.pointer_buttons().is_empty());
    assert_eq!(b.pointer_buttons().len(), b_buttons);
    assert_eq!(b.pointer_enters().len(), b_enters);
    assert_eq!(sess.status()["pointer_focus"], "-");
    apply_action(
        &sess,
        ControlAction::ToggleFullscreen { window_id: b_id },
        layout,
        &session,
    );
    wait_quiet(&sess, "b unfullscreen");

    // Window-local coordinates are recomputed from A's new placement: click at
    // (10,20) maps to A's right-tile origin+point and reaches A only (B still
    // owns keyboard focus and receives no pointer input).
    let (session, layout_after_swap) = session_and_layout(&sess);
    let (_, click) = input_cmd(
        &sess,
        a_id,
        &session,
        Some(layout_after_swap),
        InputAction::PointerClick {
            x: 10,
            y: 20,
            button: BTN_LEFT,
        },
    );
    let click_events = assert_ok_dispatched(&click, "pointer_click");
    let content_gen_1 = u64_field(&click, "content_generation");
    let geometry_gen_1 = u64_field(&click, "geometry_generation");
    assert_eq!(geometry_gen_1, layout_after_swap);
    a.wait_until(|s| s.pointer_buttons.len() >= 2, T, "a receives click")
        .expect("a click");
    assert_eq!(
        a.pointer_enters().last().copied(),
        Some((a.surface_id(1).expect("surface id"), 10.0, 20.0))
    );
    b.pump(Duration::from_millis(50)).expect("pump b");
    assert_eq!(b.pointer_buttons().len(), b_buttons);
    assert_eq!(b.pointer_enters().len(), b_enters);
    assert_eq!(b.keyboard_keys().len(), b_keys);
    assert!(click_events >= 3);

    // Unrelated content-only redraw does not bump layout/geometry generation;
    // a generation-pinned click remains valid and content_generation advances.
    a.commit_pattern(1, 13, 320, 240).expect("content redraw");
    wait_quiet(&sess, "a redraw");
    let (session, layout_after_redraw) = session_and_layout(&sess);
    assert_eq!(layout_after_redraw, layout_after_swap);
    let (_, click2) = input_cmd(
        &sess,
        a_id,
        &session,
        Some(layout_after_redraw),
        InputAction::PointerClick {
            x: 12,
            y: 22,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&click2, "pointer_click");
    assert_ne!(u64_field(&click2, "content_generation"), content_gen_1);
    assert_eq!(u64_field(&click2, "geometry_generation"), geometry_gen_1);

    // Targeted move to the same point is accepted with zero client events.
    let (_, same_move) = input_cmd(
        &sess,
        a_id,
        &session,
        Some(layout_after_redraw),
        InputAction::PointerMove { x: 12, y: 22 },
    );
    assert!(bool_field(&same_move, "ok"));
    assert_eq!(str_field(&same_move, "status"), "accepted");
    assert!(!bool_field(&same_move, "dispatched"));
    assert_eq!(u64_field(&same_move, "dispatched_events"), 0);

    // Keyboard is bound to the target hierarchy only: B still owns focus, so a
    // key tap targeted at A is rejected with no key event to B or A.
    let b_keys_before = b.keyboard_keys().len();
    let a_keys_before = a.keyboard_keys().len();
    let (_, not_focused) = input_cmd(
        &sess,
        a_id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_error(&not_focused, "not_focused");
    b.pump(Duration::from_millis(50)).expect("pump b");
    a.pump(Duration::from_millis(50)).expect("pump a");
    assert_eq!(b.keyboard_keys().len(), b_keys_before);
    assert_eq!(a.keyboard_keys().len(), a_keys_before);

    assert!(a.protocol_error().is_none());
    assert!(b.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_popup_grab_pointer_keyboard_and_dismissal() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.agent.popup",
        Some((0, 0, 120, 90)),
        21,
        120,
        90,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    client
        .wait_until(
            |s| !s.keyboard_enters.is_empty() && !s.keyboard_modifiers.is_empty(),
            T,
            "initial keyboard focus",
        )
        .expect("initial focus");
    let id = window_id_for_app(&sess, "pikes.agent.popup");
    let (session, _) = session_and_layout(&sess);

    // Authorized agent click produces the user-action press serial used to grab
    // the popup (single-use serial provenance preserved).
    let (_, click) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 5,
            y: 70,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&click, "pointer_click");
    client
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "press serial")
        .expect("click events");
    let press_serial = client
        .pointer_buttons()
        .iter()
        .rev()
        .find(|button| button.2)
        .map(|button| button.0)
        .expect("press serial");

    let configure = open_popup(&mut client, 4, 1, &popup_spec()).expect("popup");
    assert_eq!(configure, (20, 20, 40, 30));
    client.popup_grab(4, press_serial).expect("popup grab");
    client.commit_solid(4, GREEN, 40, 30).expect("popup frame");
    client.commit_empty(1).expect("parent commit");
    wait_quiet(&sess, "popup mapped");
    let popup_surface = client.surface_id(4).expect("popup surface id");
    let root_surface = client.surface_id(1).expect("root surface id");
    let deadline = std::time::Instant::now() + T;
    loop {
        client.pump(Duration::from_millis(10)).expect("pump popup");
        if client.keyboard_enters().last() == Some(&popup_surface) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "grabbing popup never became keyboard focus: {:?}",
            client.keyboard_enters()
        );
    }

    // Pointer click at window-local coordinates inside the popup routes to the
    // popup surface with popup-local pointer coordinates.
    let enters_before = client.pointer_enters().len();
    let motions_before = client.pointer_motions().len();
    let buttons_before = client.pointer_buttons().len();
    let (_, popup_click) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 25,
            y: 25,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&popup_click, "pointer_click");
    client
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before + 2,
            T,
            "popup pointer click",
        )
        .expect("popup click");
    let enters = &client.pointer_enters()[enters_before..];
    let motions = &client.pointer_motions()[motions_before..];
    assert!(
        enters
            .iter()
            .any(|(surface, x, y)| *surface == popup_surface && *x == 5.0 && *y == 5.0)
            || motions.iter().any(|(x, y)| *x == 5.0 && *y == 5.0),
        "popup-local pointer update expected; enters={enters:?} motions={motions:?} all_enters={:?}",
        client.pointer_enters()
    );
    assert_eq!(
        client.pointer_enters().last().map(|entry| entry.0),
        Some(popup_surface),
        "pointer focus must be the grabbing popup surface"
    );
    client
        .pump(Duration::from_millis(30))
        .expect("pump popup click");
    assert_eq!(
        client.keyboard_enters().last().copied(),
        Some(popup_surface),
        "keyboard focus remains the grabbing popup"
    );

    // Keyboard tap targets the grabbing popup's client (the same target tree),
    // applies temporary modifiers and restores the authority's modifiers.
    let keys_before = client.keyboard_keys().len();
    let mods_before = client.keyboard_modifiers().len();
    let (_, key_reply) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: MOD_SHIFT,
        },
    );
    assert_ok_dispatched(&key_reply, "key");
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 2,
            T,
            "popup key tap",
        )
        .expect("popup key tap");
    client
        .wait_until(
            |s| s.keyboard_modifiers.len() >= mods_before + 2,
            T,
            "popup modifiers restore",
        )
        .expect("modifiers restore");
    let keys = &client.keyboard_keys()[keys_before..];
    assert_eq!((keys[0].1, keys[0].2), (KEY_A, true));
    assert_eq!(keys[1].1, KEY_A);
    assert!(!keys[1].2, "release must be released");
    let mods = &client.keyboard_modifiers()[mods_before..];
    assert_eq!(mods.first().map(|m| m.1), Some(MOD_SHIFT));
    assert_eq!(mods.last().map(|m| m.1), Some(0));
    assert_eq!(
        client.keyboard_enters().last().copied(),
        Some(popup_surface)
    );
    assert_eq!(sess.status()["modifiers_active"], "0");
    assert_eq!(sess.status()["keys_down"], "0");

    // Position the pointer outside the grabbing popup but inside the target
    // window, then click: existing popup-dismiss semantics consume the press
    // with no button events and deliver popup_done.
    let (_, move_reply) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerMove { x: 100, y: 80 },
    );
    assert!(bool_field(&move_reply, "ok"));
    let buttons_before_dismiss = client.pointer_buttons().len();
    let done_before = client.popup_done_count(4);
    let (_, dismiss_reply) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 100,
            y: 80,
            button: BTN_LEFT,
        },
    );
    assert!(bool_field(&dismiss_reply, "ok"), "{dismiss_reply:?}");
    assert_eq!(str_field(&dismiss_reply, "status"), "consumed");
    assert_eq!(u64_field(&dismiss_reply, "dispatched_events"), 0);
    assert!(!bool_field(&dismiss_reply, "dispatched"));
    client
        .wait_popup_done(4, done_before + 1, T)
        .expect("popup dismissed");
    client
        .pump(Duration::from_millis(30))
        .expect("pump dismiss");
    assert_eq!(client.pointer_buttons().len(), buttons_before_dismiss);
    let deadline = std::time::Instant::now() + T;
    loop {
        client
            .pump(Duration::from_millis(10))
            .expect("pump restore");
        if client.keyboard_enters().last() == Some(&root_surface) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "keyboard focus did not return to toplevel: {:?}",
            client.keyboard_enters()
        );
    }
    let (_, after_dismiss) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_ok_dispatched(&after_dismiss, "key");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_keyboard_wm_binding_bypass_and_exclusive_layer_rejection() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.agent.keys",
        Some((0, 0, 80, 60)),
        31,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    client
        .wait_until(
            |s| !s.keyboard_enters.is_empty() && !s.keyboard_modifiers.is_empty(),
            T,
            "initial keyboard focus",
        )
        .expect("initial focus");
    let id = window_id_for_app(&sess, "pikes.agent.keys");
    let (session, layout_before) = session_and_layout(&sess);
    let focus_before = sess.status()["keyboard_focus"].clone();
    assert_ne!(focus_before, "-");

    // Alt+q is a default WM "close focused window" binding. An authorized
    // target-bound key tap must be delivered to the client and must never be
    // consumed as a WM shortcut or close/change the window.
    let keys_before = client.keyboard_keys().len();
    let mods_before = client.keyboard_modifiers().len();
    let (_, reply) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout_before),
        InputAction::Key {
            keycode: KEY_Q,
            modifiers: MOD_ALT,
        },
    );
    assert_ok_dispatched(&reply, "key");
    client
        .wait_until(|s| s.keyboard_keys.len() >= keys_before + 2, T, "key tap")
        .expect("key delivered");
    let keys = &client.keyboard_keys()[keys_before..];
    assert_eq!(keys[0].1, KEY_Q);
    assert!(keys[0].2);
    assert_eq!(keys[1].1, KEY_Q);
    assert!(!keys[1].2);
    let mods = &client.keyboard_modifiers()[mods_before..];
    assert_eq!(mods.first().map(|m| m.1), Some(MOD_ALT));
    assert_eq!(mods.last().map(|m| m.1), Some(0));
    let workspace = inspect_workspace(&sess);
    let windows = array_field(&workspace, "windows");
    assert_eq!(windows.len(), 1);
    assert_eq!(u64_field(&workspace, "layout_generation"), layout_before);
    assert!(workspace
        .field("focus")
        .and_then(JsonValue::as_str)
        .is_some());
    assert_eq!(sess.status()["keyboard_focus"], focus_before);
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    // An exclusive top layer owns effective keyboard focus: target-bound key
    // input to the regular window is rejected (not redirected to the layer).
    let mut layer = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes-agent-layer",
        true,
    )
    .expect("connect exclusive layer");
    layer.wait_seat_capabilities(T).expect("layer seat caps");
    let _ = layer_handshake(&mut layer, 1);
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        if status
            .get("keyboard_focus")
            .is_some_and(|focus| focus != &focus_before)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "exclusive layer never took keyboard focus"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
    let window_keys_before = client.keyboard_keys().len();
    let layer_keys_before = layer.key_events().len();
    let (_, exclusive_reply) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_error(&exclusive_reply, "not_focused");
    layer.pump(Duration::from_millis(40)).expect("pump layer");
    client.pump(Duration::from_millis(40)).expect("pump client");
    assert_eq!(client.keyboard_keys().len(), window_keys_before);
    assert_eq!(layer.key_events().len(), layer_keys_before);

    layer.destroy_surface().expect("destroy layer");
    let deadline = std::time::Instant::now() + T;
    loop {
        let status = sess.status();
        if status
            .get("keyboard_focus")
            .is_some_and(|focus| focus == &focus_before)
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "regular focus not restored after exclusive layer destroy"
        );
        std::thread::sleep(Duration::from_millis(3));
    }
    let (_, restored) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_ok_dispatched(&restored, "key");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_rejects_invalid_bounds_sessions_versions_destroyed_unmapped_and_no_seat() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.agent.reject",
        Some((0, 0, 80, 60)),
        41,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let id = window_id_for_app(&sess, "pikes.agent.reject");
    let (session, layout) = session_and_layout(&sess);
    let click = |x, y| InputAction::PointerClick {
        x,
        y,
        button: BTN_LEFT,
    };

    let (_, unknown) = input_cmd(&sess, 9_999_999, &session, None, click(1, 1));
    assert_error(&unknown, "unknown_window");
    let (_, missing_session) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"action":{{"action":"pointer_move","x":1,"y":1}}}}"#
        ),
    );
    assert_error(&missing_session, "invalid_request");
    let (_, stale_session) = input_cmd(&sess, id, "wrongsession", None, click(1, 1));
    assert_error(&stale_session, "stale_session");
    let (_, stale_layout) = input_cmd(&sess, id, &session, Some(layout + 99), click(1, 1));
    assert_error(&stale_layout, "stale_layout_generation");
    let (_, wrong_version) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":4,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"pointer_move","x":1,"y":1}}}}"#
        ),
    );
    assert_error(&wrong_version, "unsupported_version");
    let (_, zero_window) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":7,"op":"input","window_id":0,"expected_session_id":"{session}","action":{{"action":"pointer_move","x":1,"y":1}}}}"#
        ),
    );
    assert_error(&zero_window, "invalid_target");
    let (_, out_of_bounds_x) = input_cmd(&sess, id, &session, None, click(80, 10));
    assert_error(&out_of_bounds_x, "invalid_target");
    let (_, out_of_bounds_y) = input_cmd(&sess, id, &session, None, click(10, 60));
    assert_error(&out_of_bounds_y, "invalid_target");
    let (_, negative_x) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"pointer_move","x":-1,"y":1}}}}"#
        ),
    );
    assert_error(&negative_x, "invalid_target");
    let (_, oversized_x) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"pointer_move","x":5000,"y":1}}}}"#
        ),
    );
    assert_error(&oversized_x, "invalid_action");
    let (_, bad_axis) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerAxis {
            x: 1,
            y: 1,
            axis: InputAxis::Vertical,
            value: 0,
        },
    );
    assert_error(&bad_axis, "invalid_action");
    let (_, bad_button) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"pointer_click","x":1,"y":1,"button":70000}}}}"#
        ),
    );
    assert_error(&bad_button, "invalid_action");
    let (_, bad_key) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::Key {
            keycode: 0,
            modifiers: 0,
        },
    );
    assert_error(&bad_key, "invalid_action");
    let (_, bad_modifiers) = input_raw_json(
        &sess,
        &format!(
            r#"{{"protocol_version":7,"op":"input","window_id":{id},"expected_session_id":"{session}","action":{{"action":"key","keycode":30,"modifiers":256}}}}"#
        ),
    );
    assert_error(&bad_modifiers, "invalid_action");
    client
        .pump(Duration::from_millis(40))
        .expect("pump rejected");
    assert!(client.pointer_enters().is_empty());
    assert!(client.pointer_buttons().is_empty());
    assert!(client.keyboard_keys().is_empty());

    // Unmapped toplevel keeps its id but reports window_gone.
    client.commit_null(1).expect("unmap target");
    wait_quiet(&sess, "target unmapped");
    let (_, unmapped) = input_cmd(&sess, id, &session, None, click(1, 1));
    assert_error(&unmapped, "window_gone");

    // Destroyed toplevel retires its id (unknown_window).
    create_toplevel_pattern(
        &mut client,
        2,
        "pikes.agent.destroy",
        Some((0, 0, 80, 60)),
        42,
        80,
        60,
    )
    .expect("map destroy target");
    wait_quiet(&sess, "destroy target mapped");
    let destroy_id = window_id_for_app(&sess, "pikes.agent.destroy");
    client.destroy_surface_group(2).expect("destroy target");
    wait_quiet(&sess, "destroy target gone");
    let (_, destroyed) = input_cmd(&sess, destroy_id, &session, None, click(1, 1));
    assert_error(&destroyed, "unknown_window");
    assert!(client.protocol_error().is_none());
    sess.quit();

    // A target client lacking seat pointer/keyboard resources cannot be
    // claimed as dispatched: explicit no_target before any state mutation.
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut headless =
        SurfaceClient::connect(&sess.socket_path, false).expect("connect without seat");
    create_toplevel_pattern(
        &mut headless,
        1,
        "pikes.agent.noseat",
        Some((0, 0, 80, 60)),
        43,
        80,
        60,
    )
    .expect("map no-seat target");
    wait_quiet(&sess, "no-seat target mapped");
    let no_seat_id = window_id_for_app(&sess, "pikes.agent.noseat");
    let (session, _) = session_and_layout(&sess);
    let (_, no_pointer) = input_cmd(&sess, no_seat_id, &session, None, click(10, 10));
    assert_error(&no_pointer, "no_target");
    let (_, no_keyboard) = input_cmd(
        &sess,
        no_seat_id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_error(&no_keyboard, "no_target");
    assert!(headless.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_lock_rejects_all_actions_and_generation_pinned_requests() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.agent.lock",
        Some((0, 0, 80, 60)),
        51,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let id = window_id_for_app(&sess, "pikes.agent.lock");
    let (session, layout_before) = session_and_layout(&sess);
    let (_, baseline) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 5,
            y: 5,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&baseline, "pointer_click");
    client
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "baseline click")
        .expect("baseline click delivered");

    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("connect lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let buttons_before = client.pointer_buttons().len();
    let keys_before = client.keyboard_keys().len();
    for action in [
        InputAction::PointerMove { x: 3, y: 4 },
        InputAction::PointerClick {
            x: 3,
            y: 4,
            button: BTN_LEFT,
        },
        InputAction::PointerAxis {
            x: 3,
            y: 4,
            axis: InputAxis::Vertical,
            value: -1,
        },
        InputAction::Key {
            keycode: KEY_A,
            modifiers: MOD_SHIFT,
        },
    ] {
        let (_, reply) = input_cmd(&sess, id, &session, None, action);
        assert_error(&reply, "locked");
    }
    client
        .pump(Duration::from_millis(40))
        .expect("pump engaging");
    assert_eq!(client.pointer_buttons().len(), buttons_before);
    assert_eq!(client.keyboard_keys().len(), keys_before);
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["modifiers_active"], "0");

    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial)
        .expect("ack lock configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("locked");
    let (_, locked_move) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerMove { x: 2, y: 2 },
    );
    assert_error(&locked_move, "locked");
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
    let (_, protected) = session_and_layout(&sess);
    assert!(
        protected > layout_before,
        "lock/unlock advances layout generation"
    );
    let (_, stale) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout_before),
        InputAction::PointerClick {
            x: 5,
            y: 5,
            button: BTN_LEFT,
        },
    );
    assert_error(&stale, "stale_layout_generation");
    let (_, unlocked_click) = input_cmd(
        &sess,
        id,
        &session,
        Some(protected),
        InputAction::PointerClick {
            x: 10,
            y: 10,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&unlocked_click, "pointer_click");
    let (_, unlocked_key) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::Key {
            keycode: KEY_A,
            modifiers: 0,
        },
    );
    assert_ok_dispatched(&unlocked_key, "key");

    // Lost lock keeps fail-closed rejection.
    let mut lost =
        LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lost lock client");
    let configure = lost.lock_and_commit(LOCK_COL, 320, 240, T).expect("relock");
    assert!(configure.serial > 0);
    lost.wait_locked(T).expect("relocked");
    lost.destroy_lock().expect("destroy locked lock");
    let _ = lost.wait_protocol_error(T).expect("invalid_destroy");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "lost")
                && s.get("lock_retain_on_loss").is_some_and(|v| v == "1")
        },
        T,
        "lock lost",
    );
    let (_, lost_reply) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 1,
            y: 1,
            button: BTN_LEFT,
        },
    );
    assert_error(&lost_reply, "locked");
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_worker_recovery_preserves_identity_delivery_and_truthful_journal() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.agent.recovery",
        Some((0, 0, 80, 60)),
        61,
        80,
        60,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let id = window_id_for_app(&sess, "pikes.agent.recovery");
    let (session, layout) = session_and_layout(&sess);
    let (_, baseline) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::Key {
            keycode: KEY_DISTINCT,
            modifiers: 0,
        },
    );
    assert_ok_dispatched(&baseline, "key");
    let content_gen = u64_field(&baseline, "content_generation");
    let geometry_gen = u64_field(&baseline, "geometry_generation");
    assert_eq!(geometry_gen, layout);

    // Worker recovering (paused before Ready): same window_id and authority
    // input continue to work with no worker dependency.
    let epoch_before = sess.epoch();
    sess.arm_fault("before_ready_pause");
    sess.kill_worker(Signal::KILL);
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "replacement worker paused before ready");
    sess.wait_status(
        |s| s.get("phase").is_some_and(|v| v == "recovering"),
        T,
        "recovering after worker kill",
    );
    assert_eq!(window_id_for_app(&sess, "pikes.agent.recovery"), id);
    let buttons_before = client.pointer_buttons().len();
    let (_, recovering_click) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: 10,
            y: 10,
            button: BTN_DISTINCT,
        },
    );
    assert_ok_dispatched(&recovering_click, "pointer_click");
    assert_eq!(
        u64_field(&recovering_click, "content_generation"),
        content_gen
    );
    assert_eq!(
        u64_field(&recovering_click, "geometry_generation"),
        geometry_gen
    );
    client
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before + 2,
            T,
            "recovering pointer click",
        )
        .expect("recovering click delivered");
    let keys_before = client.keyboard_keys().len();
    let (_, recovering_key) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::Key {
            keycode: KEY_DISTINCT,
            modifiers: 0,
        },
    );
    assert_ok_dispatched(&recovering_key, "key");
    assert_eq!(
        u64_field(&recovering_key, "content_generation"),
        content_gen
    );
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 2,
            T,
            "recovering key tap",
        )
        .expect("recovering key delivered");

    sess.release_fault();
    sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "recovered worker running");
    assert_eq!(window_id_for_app(&sess, "pikes.agent.recovery"), id);
    let buttons_before = client.pointer_buttons().len();
    let (_, recovered_click) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: 15,
            y: 15,
            button: BTN_DISTINCT,
        },
    );
    assert_ok_dispatched(&recovered_click, "pointer_click");
    assert_eq!(
        u64_field(&recovered_click, "content_generation"),
        content_gen
    );
    assert_eq!(
        u64_field(&recovered_click, "geometry_generation"),
        geometry_gen
    );
    client
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before + 2,
            T,
            "recovered pointer click",
        )
        .expect("recovered click delivered");
    // Client commit changes content_generation only; layout/geometry stays.
    client.commit_pattern(1, 62, 80, 60).expect("client commit");
    wait_quiet(&sess, "client commit presented");
    let (_, after_commit) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::PointerMove { x: 20, y: 20 },
    );
    assert!(bool_field(&after_commit, "ok"), "{after_commit:?}");
    assert_ne!(u64_field(&after_commit, "content_generation"), content_gen);
    assert_eq!(
        u64_field(&after_commit, "geometry_generation"),
        geometry_gen
    );

    // Journal/event truthfulness and redaction: agent_input events carry only
    // outcome/input_action/window_id and never raw keycodes/buttons/coords.
    let events = agent_input_events(&sess);
    assert!(!events.is_empty());
    for event in &events {
        assert!(
            event.field("keycode").is_none()
                && event.field("button").is_none()
                && event.field("x").is_none()
                && event.field("y").is_none()
                && event.field("modifiers").is_none()
                && event.field("text").is_none()
        );
        assert_eq!(
            event.field("window_id").and_then(JsonValue::as_u64),
            Some(id)
        );
    }
    assert!(events.iter().any(|event| {
        event.field("outcome").and_then(JsonValue::as_str) == Some("dispatched")
            && event.field("input_action").and_then(JsonValue::as_str) == Some("pointer_click")
    }));
    assert_no_raw_input_leak(
        &sess,
        &[&KEY_DISTINCT.to_string(), &BTN_DISTINCT.to_string()],
    );
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_popup_outside_parent_signed_target_and_hierarchy_generation() {
    let exe = canonical_exe();
    let spec = format!("{},capture,input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);

    // A top panel with an exclusive zone shifts the tiled target below y=0 and
    // click-through input region keeps the signed popup target hittable.
    let mut bar = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes.agent.popup.bar",
        false,
    )
    .expect("connect bar");
    bar.set_anchor(13);
    bar.set_size(0, 20);
    bar.set_exclusive_zone(20);
    let _ = bar.handshake(T).expect("bar handshake");
    bar.set_input_region(&[]).expect("bar click-through");
    bar.commit_solid(PANEL, 320, 20, T).expect("bar frame");
    wait_quiet(&sess, "top panel mapped");

    // Map the unrelated window first so the target occupies the right tile
    // with positive desktop x and y placement.
    let mut other = SurfaceClient::connect(&sess.socket_path, true).expect("connect other");
    create_toplevel_pattern(
        &mut other,
        1,
        "pikes.agent.popup.other",
        Some((0, 0, 120, 90)),
        11,
        120,
        90,
    )
    .expect("map other");
    wait_quiet(&sess, "other mapped");
    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut target,
        1,
        "pikes.agent.popup.target",
        Some((0, 0, 120, 90)),
        21,
        120,
        90,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let target_id = window_id_for_app(&sess, "pikes.agent.popup.target");
    let entry = window_entry_for_app(&sess, "pikes.agent.popup.target");
    let placed_x = entry
        .field("x")
        .and_then(JsonValue::as_i64)
        .expect("target x");
    let placed_y = entry
        .field("y")
        .and_then(JsonValue::as_i64)
        .expect("target y");
    assert!(
        placed_x > 0,
        "target must be on a positive x tile: {placed_x}"
    );
    assert!(placed_y > 0, "target must be below the panel: {placed_y}");

    let left_up = PositionerSpec {
        width: 40,
        height: 30,
        anchor_x: 30,
        anchor_y: 25,
        anchor_w: 10,
        anchor_h: 10,
        anchor: 5,
        gravity: 5,
        adjustment: 0,
        offset_x: 0,
        offset_y: 0,
        reactive: false,
    };
    let configure = open_popup(&mut target, 2, 1, &left_up).expect("left/up popup");
    assert_eq!(configure, (-10, -5, 40, 30));
    target.commit_solid(2, GREEN, 40, 30).expect("popup frame");
    target.commit_empty(1).expect("parent commit");
    wait_quiet(&sess, "popup mapped");
    let popup_surface = target.surface_id(2).expect("popup surface id");
    let (session, layout) = session_and_layout(&sess);

    // Negative signed window-relative coordinates route to the popup surface
    // with popup-local coordinates (x - applied_x, y - applied_y).
    let (_, click) = input_cmd(
        &sess,
        target_id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: -5,
            y: -2,
            button: BTN_LEFT,
        },
    );
    let click_events = assert_ok_dispatched(&click, "pointer_click");
    assert!(click_events >= 3);
    let hierarchy_gen = u64_field(&click, "hierarchy_generation");
    assert!(hierarchy_gen > 0);
    assert_eq!(u64_field(&click, "geometry_generation"), layout);
    target
        .wait_until(
            |s| {
                s.pointer_enters
                    .iter()
                    .any(|(surface, x, y)| *surface == popup_surface && *x == 5.0 && *y == 3.0)
                    || s.pointer_motions.last().copied() == Some((5.0, 3.0))
            },
            T,
            "popup receives signed local coordinates",
        )
        .expect("popup local coords");
    target
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "popup click buttons")
        .expect("popup click delivery");
    assert!(placed_x > 0 && placed_y > 0);

    // Content-only animation keeps hierarchy_generation and accepts a pinned
    // expected hierarchy precondition.
    let content_before = u64_field(&click, "content_generation");
    target
        .commit_pattern(2, 44, 40, 30)
        .expect("popup animation commit");
    wait_quiet(&sess, "popup animation presented");
    let buttons_before = target.pointer_buttons().len();
    let (_, animated) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        Some(hierarchy_gen),
        InputAction::PointerClick {
            x: -4,
            y: -2,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&animated, "pointer_click");
    assert_eq!(
        u64_field(&animated, "hierarchy_generation"),
        hierarchy_gen,
        "content-only animation keeps hierarchy generation"
    );
    assert_ne!(u64_field(&animated, "content_generation"), content_before);
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before + 2,
            T,
            "popup animation click",
        )
        .expect("animation click");
    target
        .wait_until(
            |s| s.pointer_motions.last().copied() == Some((6.0, 3.0)),
            T,
            "popup animation local motion",
        )
        .expect("animation local coords");

    // Popup reposition invalidates the old expected hierarchy generation.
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
        .popup_reposition(2, &positioner, 88)
        .expect("popup reposition");
    target
        .wait_repositioned(2, 88, T)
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
    wait_quiet(&sess, "popup repositioned");
    let buttons_before_stale = target.pointer_buttons().len();
    let (_, stale) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        Some(hierarchy_gen),
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_error(&stale, "stale_hierarchy_generation");
    assert_eq!(
        u64_field(&stale, "expected_hierarchy_generation"),
        hierarchy_gen
    );
    let new_hierarchy_gen = u64_field(&stale, "current_hierarchy_generation");
    assert_ne!(new_hierarchy_gen, hierarchy_gen);
    target
        .pump(Duration::from_millis(30))
        .expect("pump stale input");
    assert_eq!(target.pointer_buttons().len(), buttons_before_stale);

    let (_, fresh) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        Some(new_hierarchy_gen),
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&fresh, "pointer_click");
    assert_eq!(u64_field(&fresh, "hierarchy_generation"), new_hierarchy_gen);
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before_stale + 2,
            T,
            "popup repositioned click",
        )
        .expect("repositioned click");
    target
        .wait_until(
            |s| {
                s.pointer_enters
                    .iter()
                    .any(|(surface, x, y)| *surface == popup_surface && *x == 10.0 && *y == 10.0)
                    || s.pointer_motions.last().copied() == Some((10.0, 10.0))
            },
            T,
            "popup repositioned local coords",
        )
        .expect("repositioned local coords");

    // Capture exposes the same signed hierarchy bounds and generation.
    let capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(target_id, None, None),
    );
    assert!(bool_field(&capture.value, "ok"), "capture: {}", capture.raw);
    assert_eq!(i64_field(&capture.value, "origin_x"), -20);
    assert_eq!(i64_field(&capture.value, "origin_y"), -15);
    assert_eq!(u64_field(&capture.value, "width"), 140);
    assert_eq!(u64_field(&capture.value, "height"), 105);
    assert_eq!(
        u64_field(&capture.value, "hierarchy_generation"),
        new_hierarchy_gen
    );

    // Coordinates outside the signed hierarchy bounds reject invalid_target.
    for (x, y) in [(-25, 0), (-10, 90), (120, 20)] {
        let (_, outside) = input_with_hierarchy(
            &sess,
            target_id,
            &session,
            None,
            None,
            InputAction::PointerMove { x, y },
        );
        assert_error(&outside, "invalid_target");
    }

    // An unrelated top layer occluding the popup point rejects no_target
    // rather than redirecting input; removing it restores delivery.
    let mut cover = LayerFixtureClient::connect(
        &sess.socket_path,
        FixtureLayer::Top,
        "pikes.agent.popup.cover",
        false,
    )
    .expect("connect cover");
    cover.set_anchor(13);
    cover.set_size(0, 20);
    cover.set_exclusive_zone(-1);
    let _ = cover.handshake(T).expect("cover handshake");
    cover.commit_solid(PANEL, 320, 20, T).expect("cover frame");
    wait_quiet(&sess, "cover mapped");
    let buttons_before_cover = target.pointer_buttons().len();
    let (_, occluded) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        None,
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_error(&occluded, "no_target");
    target
        .pump(Duration::from_millis(30))
        .expect("pump occluded");
    assert_eq!(target.pointer_buttons().len(), buttons_before_cover);
    cover.destroy_surface().expect("destroy cover");
    wait_quiet(&sess, "cover destroyed");
    let (_, restored) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        Some(new_hierarchy_gen),
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&restored, "pointer_click");
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before_cover + 2,
            T,
            "popup restored after cover",
        )
        .expect("restored click");

    // Worker recovery keeps the hierarchy generation and delivers signed input.
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch_before + 1, T);
    wait_quiet(&sess, "recovered worker");
    let buttons_before_recovery = target.pointer_buttons().len();
    let (_, recovered) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        Some(new_hierarchy_gen),
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&recovered, "pointer_click");
    assert_eq!(
        u64_field(&recovered, "hierarchy_generation"),
        new_hierarchy_gen,
        "worker recovery preserves hierarchy generation"
    );
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before_recovery + 2,
            T,
            "delivery after recovery",
        )
        .expect("recovery delivery");
    let recovered_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(target_id, None, None),
    );
    assert!(bool_field(&recovered_capture.value, "ok"));
    assert_eq!(i64_field(&recovered_capture.value, "origin_x"), -20);
    assert_eq!(i64_field(&recovered_capture.value, "origin_y"), -15);
    assert_eq!(
        u64_field(&recovered_capture.value, "hierarchy_generation"),
        new_hierarchy_gen
    );

    // Lock rejects both injection and capture while the outer hierarchy is mapped.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let (_, locked_input) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        None,
        None,
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_error(&locked_input, "locked");
    let locked_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(target_id, None, None),
    );
    assert_capture_error(&locked_capture, "locked");
    lock.get_lock_surface().expect("create lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial)
        .expect("ack lock configure");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock surface");
    lock.wait_locked(T).expect("lock locked");
    let (_, locked_input) = input_cmd(
        &sess,
        target_id,
        &session,
        None,
        InputAction::PointerClick {
            x: -10,
            y: -5,
            button: BTN_LEFT,
        },
    );
    assert_error(&locked_input, "locked");
    let locked_capture = capture_raw(
        &sess.runtime_dir,
        &capture_request_json(target_id, None, None),
    );
    assert_capture_error(&locked_capture, "locked");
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
    bar.destroy_surface().expect("destroy bar");
    assert!(target.protocol_error().is_none());
    assert!(other.protocol_error().is_none());
    sess.quit();
}

fn wait_stale_hierarchy_gen(sess: &SessionProc, window_id: u64, old_gen: u64) -> u64 {
    let deadline = std::time::Instant::now() + T;
    loop {
        let reply = capture_raw(
            &sess.runtime_dir,
            &capture_request_json_with_hierarchy(window_id, None, Some(old_gen), None),
        );
        if reply.value.field("error").and_then(JsonValue::as_str)
            == Some("stale_hierarchy_generation")
        {
            assert_eq!(
                u64_field(&reply.value, "expected_hierarchy_generation"),
                old_gen
            );
            return u64_field(&reply.value, "current_hierarchy_generation");
        }
        assert!(
            bool_field(&reply.value, "ok"),
            "unexpected capture reply: {}",
            reply.raw
        );
        if std::time::Instant::now() >= deadline {
            panic!("timeout waiting for hierarchy generation to advance from {old_gen}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn agent_input_hierarchy_generation_tracks_input_region_changes() {
    let exe = canonical_exe();
    let spec = format!("{},capture,input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);
    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut target,
        1,
        "pikes.agent.region",
        Some((0, 0, 120, 90)),
        31,
        120,
        90,
    )
    .expect("map target");
    wait_quiet(&sess, "target mapped");
    let target_id = window_id_for_app(&sess, "pikes.agent.region");
    let (session, layout) = session_and_layout(&sess);

    let (_, initial) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        Some(layout),
        None,
        InputAction::PointerClick {
            x: 10,
            y: 10,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&initial, "pointer_click");
    let initial_gen = u64_field(&initial, "hierarchy_generation");
    assert!(initial_gen > 0);
    assert_eq!(u64_field(&initial, "geometry_generation"), layout);
    target
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "initial click")
        .expect("initial click delivery");

    // Changing only the committed input region (state-only commit, unchanged
    // geometry) advances hierarchy_generation and rejects the old precondition.
    target
        .set_input_region(1, &[FixtureRegionRect::add(20, 20, 60, 40)])
        .expect("narrow region");
    target.commit_empty(1).expect("state-only region commit");
    let region_gen = wait_stale_hierarchy_gen(&sess, target_id, initial_gen);
    assert_ne!(region_gen, initial_gen);
    target.pump(Duration::from_millis(30)).expect("pump click");
    let buttons_before_stale = target.pointer_buttons().len();
    let (_, stale) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        Some(layout),
        Some(initial_gen),
        InputAction::PointerClick {
            x: 30,
            y: 30,
            button: BTN_LEFT,
        },
    );
    assert_error(&stale, "stale_hierarchy_generation");
    assert_eq!(
        u64_field(&stale, "expected_hierarchy_generation"),
        initial_gen
    );
    assert_eq!(
        u64_field(&stale, "current_hierarchy_generation"),
        region_gen
    );
    target.pump(Duration::from_millis(30)).expect("pump stale");
    assert_eq!(target.pointer_buttons().len(), buttons_before_stale);
    let (_, current) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        Some(layout),
        Some(region_gen),
        InputAction::PointerClick {
            x: 30,
            y: 30,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&current, "pointer_click");
    assert_eq!(u64_field(&current, "hierarchy_generation"), region_gen);
    assert_eq!(u64_field(&current, "geometry_generation"), layout);
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before_stale + 2,
            T,
            "region click",
        )
        .expect("region click delivery");

    // Content-only redraw with unchanged region keeps hierarchy_generation.
    target
        .commit_solid_callback(1, GREEN, 120, 90, 1)
        .expect("content-only commit");
    target.wait_callback(1, T).expect("content callback");
    wait_quiet(&sess, "content-only presented");
    let buttons_before_content = target.pointer_buttons().len();
    let (_, content) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        Some(layout),
        Some(region_gen),
        InputAction::PointerClick {
            x: 30,
            y: 30,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&content, "pointer_click");
    assert_eq!(
        u64_field(&content, "hierarchy_generation"),
        region_gen,
        "content-only commit keeps hierarchy generation"
    );
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before_content + 2,
            T,
            "content click",
        )
        .expect("content click delivery");

    // Ordered add/subtract operations contribute to the fingerprint: adding a
    // hole then restoring the same coverage changes generation, and swapping
    // operation order changes it again despite identical geometry/bounds.
    target
        .set_input_region(
            1,
            &[
                FixtureRegionRect::add(20, 20, 60, 40),
                FixtureRegionRect::subtract(30, 30, 10, 10),
            ],
        )
        .expect("add then subtract region");
    target.commit_empty(1).expect("state-only hole commit");
    let hole_gen = wait_stale_hierarchy_gen(&sess, target_id, region_gen);
    assert_ne!(hole_gen, region_gen);
    target
        .set_input_region(
            1,
            &[
                FixtureRegionRect::subtract(30, 30, 10, 10),
                FixtureRegionRect::add(20, 20, 60, 40),
            ],
        )
        .expect("subtract then add region");
    target.commit_empty(1).expect("state-only reorder commit");
    let reorder_gen = wait_stale_hierarchy_gen(&sess, target_id, hole_gen);
    assert_ne!(reorder_gen, hole_gen);

    // Clearing the region returns to the deterministic whole-surface state.
    target.clear_input_region(1).expect("clear region");
    target.commit_empty(1).expect("state-only clear commit");
    let cleared_gen = wait_stale_hierarchy_gen(&sess, target_id, reorder_gen);
    assert_eq!(
        cleared_gen, initial_gen,
        "clearing to the whole-surface default restores the original fingerprint"
    );

    // An explicit empty region is distinct from the whole-surface default and
    // makes the same geometry click-through (no_target).
    target
        .set_input_region(1, &[])
        .expect("explicit empty region");
    target.commit_empty(1).expect("state-only empty commit");
    let empty_gen = wait_stale_hierarchy_gen(&sess, target_id, cleared_gen);
    assert_ne!(empty_gen, cleared_gen);
    let (_, click_through) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        Some(layout),
        Some(empty_gen),
        InputAction::PointerClick {
            x: 30,
            y: 30,
            button: BTN_LEFT,
        },
    );
    assert_error(&click_through, "no_target");

    // An overflowed region fails closed click-through and is fingerprinted
    // distinctly from the explicit empty region.
    let many: Vec<FixtureRegionRect> = (0..65)
        .map(|i| FixtureRegionRect::add(i % 120, 0, 1, 1))
        .collect();
    target.set_input_region(1, &many).expect("overflow region");
    target.commit_empty(1).expect("state-only overflow commit");
    let overflow_gen = wait_stale_hierarchy_gen(&sess, target_id, empty_gen);
    assert_ne!(overflow_gen, empty_gen);
    let (_, overflowed) = input_with_hierarchy(
        &sess,
        target_id,
        &session,
        Some(layout),
        Some(overflow_gen),
        InputAction::PointerClick {
            x: 30,
            y: 30,
            button: BTN_LEFT,
        },
    );
    assert_error(&overflowed, "no_target");

    // Input-region state does not advance the layout generation.
    let (_, layout_after) = session_and_layout(&sess);
    assert_eq!(layout_after, layout);
    assert!(target.protocol_error().is_none());
    sess.quit();
}

fn run_pikes(socket_dir: &Path, args: &[&str]) -> (bool, String, String) {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_pikes"))
        .args(args)
        .args(["--runtime-dir", socket_dir.to_str().expect("runtime dir")])
        .output()
        .expect("run pikes input CLI");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn agent_input_cli_json_human_text_convenience_and_argument_bounds() {
    let pikes_bin = std::fs::canonicalize(PathBuf::from(env!("CARGO_BIN_EXE_pikes")))
        .expect("canonical pikes binary");
    let spec = format!("{},input", pikes_bin.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut client,
        1,
        "pikes.agent.cli",
        Some((0, 0, 120, 90)),
        71,
        120,
        90,
    )
    .expect("map target");
    wait_quiet(&sess, "CLI target mapped");
    client
        .wait_until(
            |s| !s.keyboard_enters.is_empty() && !s.keyboard_modifiers.is_empty(),
            T,
            "initial keyboard focus",
        )
        .expect("initial focus");
    let id = window_id_for_app(&sess, "pikes.agent.cli");
    let (session, layout) = session_and_layout(&sess);
    let id_text = id.to_string();
    let layout_text = layout.to_string();

    // CLI JSON action with --if-geometry-gen alias returns the exact canonical
    // response and delivers a window-local click to the target.
    let (ok, stdout, stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--if-geometry-gen",
            &layout_text,
            "--json",
            "click",
            "10",
            "20",
            "--button",
            "left",
        ],
    );
    assert!(ok, "CLI input json failed: stdout={stdout} stderr={stderr}");
    let value = validate_response_envelope(stdout.trim()).expect("CLI canonical JSON");
    assert!(bool_field(&value, "ok"));
    assert_eq!(str_field(&value, "op"), "input");
    assert_eq!(str_field(&value, "input_action"), "pointer_click");
    assert_eq!(u64_field(&value, "window_id"), id);
    assert_ok_dispatched(&value, "pointer_click");
    let hierarchy_gen = u64_field(&value, "hierarchy_generation");
    assert!(hierarchy_gen > 0);
    client
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "CLI click")
        .expect("CLI click delivered");
    assert_eq!(client.pointer_buttons()[0].1, BTN_LEFT);

    // CLI --if-hierarchy-gen: stale rejects, current succeeds; omitted
    // --button defaults to left 272 and symbolic aliases map to closed codes.
    let wrong_gen = (hierarchy_gen + 1).to_string();
    let (ok, stdout, _stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--if-hierarchy-gen",
            &wrong_gen,
            "--json",
            "click",
            "10",
            "20",
        ],
    );
    assert!(!ok, "stale hierarchy CLI request must fail");
    let stale_value = validate_response_envelope(stdout.trim()).expect("stale canonical JSON");
    assert_eq!(
        str_field(&stale_value, "error"),
        "stale_hierarchy_generation"
    );
    let current_gen = u64_field(&stale_value, "current_hierarchy_generation");
    assert_eq!(current_gen, hierarchy_gen);
    let current_gen_text = current_gen.to_string();
    let (ok, stdout, stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--if-hierarchy-gen",
            &current_gen_text,
            "--json",
            "click",
            "12",
            "22",
        ],
    );
    assert!(ok, "current hierarchy CLI click failed: {stdout} {stderr}");
    let default_click = validate_response_envelope(stdout.trim()).expect("default click JSON");
    assert_ok_dispatched(&default_click, "pointer_click");
    assert_eq!(
        u64_field(&default_click, "hierarchy_generation"),
        current_gen
    );
    client
        .wait_until(|s| s.pointer_buttons.len() >= 4, T, "default button click")
        .expect("default click delivered");
    assert_eq!(client.pointer_buttons()[2].1, BTN_LEFT);
    let (ok, stdout, stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--json",
            "click",
            "14",
            "24",
            "--button",
            "side",
        ],
    );
    assert!(ok, "symbolic button CLI click failed: {stdout} {stderr}");
    let side_click = validate_response_envelope(stdout.trim()).expect("side click JSON");
    assert_ok_dispatched(&side_click, "pointer_click");
    client
        .wait_until(|s| s.pointer_buttons.len() >= 6, T, "side button click")
        .expect("side click delivered");
    assert_eq!(client.pointer_buttons()[4].1, 275);

    // Human summary shape.
    let (ok, stdout, stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "move",
            "30",
            "40",
        ],
    );
    assert!(ok, "CLI human failed: stdout={stdout} stderr={stderr}");
    assert!(stdout.contains("ok=true op=input window_id="), "{stdout}");
    assert!(stdout.contains("action=pointer_move"), "{stdout}");
    assert!(stdout.contains("status=dispatched"), "{stdout}");
    assert!(stdout.contains("dispatched=true"), "{stdout}");
    client
        .wait_until(|s| !s.pointer_motions.is_empty(), T, "CLI move")
        .expect("CLI move delivered");

    // `text "Hi"` is one atomic layout-independent request: a scoped
    // ONE_LEVEL temporary keymap, reserved keycodes, and restored human keymap
    // and modifiers. Delivery is reported; application acceptance is not.
    let keys_before = client.keyboard_keys().len();
    let mods_before = client.keyboard_modifiers().len();
    let keymaps_before = client.keymaps().len();
    let human_keymap = client
        .keymaps()
        .last()
        .expect("initial human keymap")
        .bytes
        .clone();
    let (ok, stdout, stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--json",
            "text",
            "Hi",
        ],
    );
    assert!(ok, "CLI text failed: stdout={stdout} stderr={stderr}");
    let lines: Vec<&str> = stdout.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(lines.len(), 1, "one atomic text request: {stdout}");
    let text_reply = validate_response_envelope(lines[0]).expect("text line canonical JSON");
    assert_ok_dispatched(&text_reply, "text");
    assert_eq!(str_field(&text_reply, "delivery"), "dispatched");
    assert_eq!(str_field(&text_reply, "acceptance"), "unconfirmed");
    assert_eq!(u64_field(&text_reply, "text_chars"), 2);
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 4,
            T,
            "CLI text keys",
        )
        .expect("CLI text keys delivered");
    let keys = &client.keyboard_keys()[keys_before..];
    // Ordinary evdev pool keycodes 2,3 (XKB 10,11) — not reserved high codes.
    assert_eq!((keys[0].1, keys[0].2), (2, true));
    assert_eq!((keys[1].1, keys[1].2), (2, false));
    assert_eq!((keys[2].1, keys[2].2), (3, true));
    assert_eq!((keys[3].1, keys[3].2), (3, false));
    client
        .wait_until(
            |s| s.keyboard_modifiers.len() >= mods_before + 2,
            T,
            "CLI text modifiers",
        )
        .expect("CLI text modifiers");
    let mods = &client.keyboard_modifiers()[mods_before..];
    assert!(mods.iter().all(|m| m.1 == 0), "text modifiers: {mods:?}");
    client
        .wait_until(
            |s| s.keymaps.len() >= keymaps_before + 2,
            T,
            "CLI text temporary/restored keymaps",
        )
        .expect("CLI text keymaps");
    let text_keymaps = &client.keymaps()[keymaps_before..];
    let temporary = String::from_utf8_lossy(&text_keymaps[0].bytes);
    assert!(temporary.contains("pikes_text"), "{temporary}");
    assert!(temporary.contains("minimum=8;maximum=127;"), "{temporary}");
    assert!(temporary.contains("<RTRN>=36;<TAB>=23;"), "{temporary}");
    assert!(temporary.contains("<K0>=10;"), "{temporary}");
    assert!(temporary.contains("<K1>=11;"), "{temporary}");
    assert!(temporary.contains("[U0048]"), "{temporary}");
    assert!(temporary.contains("[U0069]"), "{temporary}");
    assert_eq!(
        text_keymaps.last().expect("restored keymap").bytes,
        human_keymap,
        "focused client's human keymap descriptor must be restored"
    );
    assert_eq!(sess.status()["modifiers_active"], "0");
    assert_eq!(sess.status()["keys_down"], "0");
    assert_eq!(sess.status()["keymap_generation"], "1");

    // Invalid CLI arguments fail before the socket and do not deliver input.
    let buttons_before = client.pointer_buttons().len();
    let keys_before = client.keyboard_keys().len();
    let oversized_text = "x".repeat(1025);
    for args in [
        vec![
            "input",
            "--window",
            id_text.as_str(),
            "--json",
            "move",
            "1",
            "1",
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "click",
            "5000",
            "1",
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "click",
            "1",
            "1",
            "--button",
            "70000",
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "key",
            "30",
            "--modifiers",
            "256",
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "text",
            oversized_text.as_str(),
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "text",
            "a\rb",
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--modifiers",
            "1",
            "text",
            "a",
        ],
        vec![
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "axis",
            "1",
            "2",
            "diagonal",
            "1",
        ],
    ] {
        let (ok, _stdout, stderr) = run_pikes(&sess.runtime_dir, &args);
        assert!(!ok, "CLI args must fail: {args:?}");
        assert!(!stderr.is_empty(), "CLI failure must explain: {args:?}");
    }
    client
        .pump(Duration::from_millis(40))
        .expect("pump invalid CLI");
    assert_eq!(client.pointer_buttons().len(), buttons_before);
    assert_eq!(client.keyboard_keys().len(), keys_before);

    // Signed coordinate parsing accepts negative values and forwards them to
    // the authority, which rejects this out-of-window point as invalid_target.
    let (ok, stdout, stderr) = run_pikes(
        &sess.runtime_dir,
        &[
            "input",
            "--window",
            &id_text,
            "--session",
            &session,
            "--json",
            "move",
            "-5",
            "5",
        ],
    );
    assert!(!ok, "out-of-window signed coordinate must reject");
    assert!(
        stderr.is_empty(),
        "signed coordinate reached authority: {stderr}"
    );
    let signed = validate_response_envelope(stdout.trim()).expect("signed response JSON");
    assert_eq!(str_field(&signed, "error"), "invalid_target");
    client
        .pump(Duration::from_millis(30))
        .expect("pump signed reject");
    assert_eq!(client.pointer_buttons().len(), buttons_before);
    assert_eq!(client.keyboard_keys().len(), keys_before);

    // Fixed help text/default and closed symbolic button aliases.
    for command in ["input", "capture"] {
        let help = std::process::Command::new(&pikes_bin)
            .args([command, "--help"])
            .output()
            .expect("run help");
        assert!(help.status.success());
        let text = String::from_utf8_lossy(&help.stdout);
        assert!(
            text.contains("--if-hierarchy-gen"),
            "{command} help: {text}"
        );
        if command == "input" {
            assert!(text.contains("default left 272"), "{text}");
            assert!(!text.contains("default middle 272"), "{text}");
            assert!(text.contains("left|right|middle|side|extra|forward|back|task|CODE"));
        }
    }
    assert!(client.protocol_error().is_none());
    sess.quit();
}

#[test]
fn agent_input_does_not_dispatch_to_overflowed_input_region_target() {
    let exe = canonical_exe();
    let mut sess = launch_input_wm(&exe);
    sess.wait_epoch_running(1, T);
    let mut target = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    create_toplevel_pattern(
        &mut target,
        1,
        "pikes.agent.overflow",
        Some((0, 0, 120, 90)),
        7,
        120,
        90,
    )
    .expect("map overflow target");
    wait_quiet(&sess, "overflow target mapped");
    let id = window_id_for_app(&sess, "pikes.agent.overflow");

    // 64 adds cover the window and the 65th operation is a subtract of the
    // same area; truncation would over-accept, overflow fails closed.
    let mut rects: Vec<FixtureRegionRect> = (0..64)
        .map(|_| FixtureRegionRect::add(0, 0, 120, 90))
        .collect();
    rects.push(FixtureRegionRect::subtract(0, 0, 120, 90));
    target.set_input_region(1, &rects).expect("overflow region");
    target.commit_empty(1).expect("overflow region commit");
    wait_quiet(&sess, "overflow region committed");
    assert!(sess.status()["last_worker_error"].contains("input region overflow"));
    let (session, layout) = session_and_layout(&sess);

    let (_, value) = input_cmd(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::PointerClick {
            x: 10,
            y: 20,
            button: BTN_LEFT,
        },
    );
    assert_error(&value, "no_target");
    target.pump(Duration::from_millis(20)).expect("target pump");
    assert!(
        target.pointer_buttons().is_empty(),
        "overflowed target received authorized agent click"
    );

    // A valid bounded region restores target-bound delivery.
    target
        .set_input_region(1, &[FixtureRegionRect::add(0, 0, 120, 90)])
        .expect("valid region");
    target.commit_empty(1).expect("valid region commit");
    wait_quiet(&sess, "valid region committed");
    let (_, value) = input_cmd(
        &sess,
        id,
        &session,
        None,
        InputAction::PointerClick {
            x: 10,
            y: 20,
            button: BTN_LEFT,
        },
    );
    assert_ok_dispatched(&value, "pointer_click");
    target
        .wait_until(
            |s| s.pointer_buttons.len() >= 2,
            T,
            "target click after valid region",
        )
        .expect("target receives click after valid region");
    assert_eq!(target.pointer_buttons()[0].1, BTN_LEFT);
    assert!(target.pointer_buttons()[0].2);
    assert!(!target.pointer_buttons()[1].2);
    sess.quit();
}
