//! Bounded authorized target-bound input court (ignored; run via
//! `./lab/run agent-input-court`).
//!
//! Deterministic real-client matrix over the software headless authority:
//! default-deny authorization, window-local pointer click mapping, atomic key
//! tap with temporary modifier apply/restore, content-vs-layout generations,
//! lock-phase rejection + stale generation after unlock, worker recovery with
//! stable target identity, and redacted journal/events metadata.

mod common;

use std::collections::BTreeMap;

use std::time::Duration;

use common::capture::{array_field, bool_field, str_field, u64_field};
use common::surface::SurfaceClient;
use common::{LockFixtureClient, SessionProc};
use pikes::core::control::{
    validate_response_envelope, ControlCommand, InputAction, InspectTarget, JsonValue,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const KEY_A: u32 = 30;
const KEY_DISTINCT: u32 = 917;
const BTN_LEFT: u32 = 272;
const BTN_DISTINCT: u32 = 60013;
const MOD_SHIFT: u32 = 1;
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

fn session_and_layout(sess: &SessionProc) -> (String, u64) {
    let workspace = inspect_workspace(sess);
    (
        str_field(&workspace, "authority_session_id").to_string(),
        u64_field(&workspace, "layout_generation"),
    )
}

fn input(
    sess: &SessionProc,
    window_id: u64,
    session: &str,
    layout: Option<u64>,
    action: InputAction,
) -> JsonValue {
    let command = ControlCommand::Input {
        window_id,
        expected_layout_generation: layout,
        expected_hierarchy_generation: None,
        expected_session_id: session.to_string(),
        action,
    };
    let raw = sess.control(&command.render_request_json());
    validate_response_envelope(raw.trim())
        .unwrap_or_else(|e| panic!("non-canonical input response {raw:?}: {e}"))
}

fn assert_error(reply: &JsonValue, code: &str) {
    assert!(!bool_field(reply, "ok"), "expected error {code}: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "error"), code);
}

fn assert_dispatched(reply: &JsonValue, action: &str) -> u64 {
    assert!(bool_field(reply, "ok"), "input failed: {reply:?}");
    assert_eq!(str_field(reply, "op"), "input");
    assert_eq!(str_field(reply, "input_action"), action);
    let events = u64_field(reply, "dispatched_events");
    assert_eq!(bool_field(reply, "dispatched"), events > 0);
    assert_eq!(str_field(reply, "status"), "dispatched");
    assert!(events > 0);
    events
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

fn assert_no_raw_leak(sess: &SessionProc, forbidden: &[&str]) {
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
                "{name} leaked raw input content {needle:?}"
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

#[ignore = "run via ./lab/run agent-input-court (bounded software-headless input matrix)"]
#[test]
fn agent_input_court_matrix_summary() {
    let exe = std::fs::canonicalize(std::env::current_exe().expect("test exe"))
        .expect("canonical test exe");

    // Default deny: no configured controller.
    let mut denied = SessionProc::launch_wm(1000, 3000, None);
    denied.wait_epoch_running(1, T);
    let mut denied_client =
        SurfaceClient::connect(&denied.socket_path, true).expect("connect denied");
    map_toplevel(
        &mut denied_client,
        1,
        "pikes.input.court.denied",
        (0, 0, 80, 60),
        3,
        80,
        60,
    )
    .expect("map denied");
    wait_quiet(&denied, "denied mapped");
    let denied_id = window_id_for_app(&denied, "pikes.input.court.denied");
    let (session, _) = session_and_layout(&denied);
    let reply = input(
        &denied,
        denied_id,
        &session,
        None,
        InputAction::PointerClick {
            x: 5,
            y: 5,
            button: BTN_LEFT,
        },
    );
    assert_error(&reply, "unauthorized");
    denied.quit();

    // Authorized controller with the explicit input capability.
    let spec = format!("{},input", exe.display());
    let mut sess = SessionProc::launch_wm_with_controller_spec(1000, 3000, &spec);
    sess.wait_epoch_running(1, T);
    let mut client = SurfaceClient::connect(&sess.socket_path, true).expect("connect target");
    map_toplevel(
        &mut client,
        1,
        "pikes.input.court",
        (0, 0, 120, 90),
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
            "initial focus",
        )
        .expect("initial focus");
    let id = window_id_for_app(&sess, "pikes.input.court");
    let (session, layout) = session_and_layout(&sess);

    // Window-local pointer click reaches the target at the expected local
    // coordinates and reports the actually enqueued input events.
    let click = input(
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
    let click_events = assert_dispatched(&click, "pointer_click");
    let content_a = u64_field(&click, "content_generation");
    let geometry_a = u64_field(&click, "geometry_generation");
    assert_eq!(geometry_a, layout);
    client
        .wait_until(|s| s.pointer_buttons.len() >= 2, T, "click delivery")
        .expect("click delivery");
    assert_eq!(
        client.pointer_enters().last().copied(),
        Some((client.surface_id(1).expect("surface id"), 10.0, 20.0))
    );
    assert_eq!(client.pointer_buttons()[0].1, BTN_LEFT);
    assert!(client.pointer_buttons()[0].2);
    assert!(!client.pointer_buttons()[1].2);
    assert!(click_events >= 3);

    // Atomic key tap: temporary shift modifier delivered and restored, keys
    // press/release delivered to the focused target client.
    let keys_before = client.keyboard_keys().len();
    let mods_before = client.keyboard_modifiers().len();
    let key = input(
        &sess,
        id,
        &session,
        Some(layout),
        InputAction::Key {
            keycode: KEY_A,
            modifiers: MOD_SHIFT,
        },
    );
    assert_dispatched(&key, "key");
    client
        .wait_until(
            |s| s.keyboard_keys.len() >= keys_before + 2,
            T,
            "key tap delivery",
        )
        .expect("key delivery");
    client
        .wait_until(
            |s| s.keyboard_modifiers.len() >= mods_before + 2,
            T,
            "modifier restore",
        )
        .expect("modifier restore");
    let keys = &client.keyboard_keys()[keys_before..];
    assert_eq!(
        (keys[0].1, keys[0].2, keys[1].1, keys[1].2),
        (KEY_A, true, KEY_A, false)
    );
    let mods = &client.keyboard_modifiers()[mods_before..];
    assert_eq!(mods.first().map(|m| m.1), Some(MOD_SHIFT));
    assert_eq!(mods.last().map(|m| m.1), Some(0));
    assert_eq!(sess.status()["modifiers_active"], "0");
    assert_eq!(sess.status()["keys_down"], "0");

    // Content-only commit changes content generation but not geometry/layout,
    // and does not invalidate a generation-pinned window-local request.
    client
        .commit_pattern(1, 23, 120, 90)
        .expect("content redraw");
    wait_quiet(&sess, "content redrawn");
    let (session, layout_after) = session_and_layout(&sess);
    assert_eq!(layout_after, geometry_a);
    let click2 = input(
        &sess,
        id,
        &session,
        Some(layout_after),
        InputAction::PointerClick {
            x: 12,
            y: 22,
            button: BTN_LEFT,
        },
    );
    assert_dispatched(&click2, "pointer_click");
    assert_ne!(u64_field(&click2, "content_generation"), content_a);
    assert_eq!(u64_field(&click2, "geometry_generation"), geometry_a);

    // Worker kill/replacement preserves window_id and authority-owned input.
    let epoch = sess.epoch();
    sess.kill_worker(Signal::KILL);
    sess.wait_epoch_running(epoch + 1, T);
    wait_quiet(&sess, "replacement running");
    assert_eq!(window_id_for_app(&sess, "pikes.input.court"), id);
    let buttons_before = client.pointer_buttons().len();
    let recovering = input(
        &sess,
        id,
        &session,
        Some(layout_after),
        InputAction::PointerClick {
            x: 14,
            y: 24,
            button: BTN_DISTINCT,
        },
    );
    assert_dispatched(&recovering, "pointer_click");
    assert_eq!(
        u64_field(&recovering, "content_generation"),
        u64_field(&click2, "content_generation")
    );
    client
        .wait_until(
            |s| s.pointer_buttons.len() >= buttons_before + 2,
            T,
            "recovered click",
        )
        .expect("recovered click delivered");

    // Lock phases reject all input actions at the authority root; unlock bumps
    // layout generation so pre-lock pinned requests are stale and fresh input
    // works again.
    let mut lock = LockFixtureClient::connect(&sess.lock_socket_path, false).expect("lock client");
    lock.request_lock().expect("request lock");
    sess.wait_status(
        |s| s.get("lock_phase").is_some_and(|v| v == "engaging"),
        T,
        "lock engaging",
    );
    let buttons_locked = client.pointer_buttons().len();
    let keys_locked = client.keyboard_keys().len();
    for action in [
        InputAction::PointerMove { x: 3, y: 4 },
        InputAction::PointerClick {
            x: 3,
            y: 4,
            button: BTN_LEFT,
        },
        InputAction::Key {
            keycode: KEY_DISTINCT,
            modifiers: 0,
        },
    ] {
        let reply = input(&sess, id, &session, None, action);
        assert_error(&reply, "locked");
    }
    lock.get_lock_surface().expect("lock surface");
    let configure = lock.wait_lock_configure(T).expect("lock configure");
    lock.ack_configure(configure.serial).expect("ack lock");
    lock.commit_lock_solid(LOCK_COL, 320, 240, T)
        .expect("commit lock");
    lock.wait_locked(T).expect("locked");
    let locked = input(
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
    assert_error(&locked, "locked");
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
    let (session, protected) = session_and_layout(&sess);
    assert!(protected > layout_after);
    let stale = input(
        &sess,
        id,
        &session,
        Some(layout_after),
        InputAction::PointerClick {
            x: 5,
            y: 5,
            button: BTN_LEFT,
        },
    );
    assert_error(&stale, "stale_layout_generation");
    client.pump(Duration::from_millis(40)).expect("pump lock");
    assert_eq!(client.pointer_buttons().len(), buttons_locked);
    assert_eq!(client.keyboard_keys().len(), keys_locked);
    let fresh = input(
        &sess,
        id,
        &session,
        Some(protected),
        InputAction::PointerClick {
            x: 8,
            y: 9,
            button: BTN_LEFT,
        },
    );
    assert_dispatched(&fresh, "pointer_click");

    // Bounded journal/event metadata only; no raw keycodes/buttons/coords.
    let events = agent_input_events(&sess);
    assert!(!events.is_empty());
    for event in &events {
        assert_eq!(
            event.field("window_id").and_then(JsonValue::as_u64),
            Some(id)
        );
        assert!(event.field("keycode").is_none());
        assert!(event.field("button").is_none());
        assert!(event.field("x").is_none());
        assert!(event.field("y").is_none());
        assert!(event.field("modifiers").is_none());
    }
    assert!(events.iter().any(|event| {
        event.field("outcome").and_then(JsonValue::as_str) == Some("dispatched")
            && event.field("input_action").and_then(JsonValue::as_str) == Some("pointer_click")
    }));
    assert_no_raw_leak(
        &sess,
        &[&KEY_DISTINCT.to_string(), &BTN_DISTINCT.to_string()],
    );
    assert!(client.protocol_error().is_none());
    println!(
        "agent-input-court: PASS backend=software-headless protocol_version=6 \
authorization=default_deny+input_capability window_local_click=dispatched \
key_tap=delivered modifiers=temporary_restored content_generation=changed_on_commit \
geometry_generation=layout_generation lock=engaging/locked/unlocked_rejected \
stale_after_unlock=stale_layout_generation worker_recovery=stable_window_id_delivered \
journal=redacted+agent_input"
    );
    sess.quit();
}
