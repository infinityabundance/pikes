//! Default-suite tests for the canonical six-operation native control plane:
//! capabilities/inspect/events/validate/apply/rollback over the private
//! `ctl.sock`, generation-checked atomic reversible layout transactions,
//! bounded/redacted JSON responses, policy rejections, hostile requests and
//! control-plane fairness under stalled readers.

mod common;

use std::collections::BTreeMap;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::{Duration, Instant};

use common::{
    expected_solid_scene, wait_until, LockFixtureClient, SessionProc, SolidLayer, WmFixtureClient,
};
use pikes::core::control::JsonValue;
use pikes::core::control::{
    validate_response_envelope, ControlAction, ControlCommand, InspectTarget,
};
use pikes::core::{
    MAX_CAPTURE_DIM, MAX_CAPTURE_FILE_BYTES, MAX_CAPTURE_PIXELS, MAX_CAPTURE_WORKING_BYTES,
    MAX_PENDING_CAPTURES, MAX_PENDING_CAPTURE_BYTES,
};
use rustix::process::Signal;

const T: Duration = Duration::from_secs(10);
const BOUND: Duration = Duration::from_secs(2);
const KEY_X: u32 = 45;
const COL_A: [u8; 4] = [0x10, 0x20, 0x30, 0xFF];
const COL_B: [u8; 4] = [0x40, 0x50, 0x60, 0xFF];
const LOCK_COL: [u8; 4] = [0x12, 0x34, 0x56, 0xFF];
const MAX_RESPONSE: usize = 32 * 1024;

fn u64_field(value: &JsonValue, name: &str) -> u64 {
    value
        .field(name)
        .and_then(JsonValue::as_u64)
        .unwrap_or_else(|| panic!("missing/non-u64 field {name}: {value:?}"))
}

fn bool_field(value: &JsonValue, name: &str) -> bool {
    value
        .field(name)
        .and_then(JsonValue::as_bool)
        .unwrap_or_else(|| panic!("missing/non-bool field {name}: {value:?}"))
}

fn str_field<'a>(value: &'a JsonValue, name: &str) -> &'a str {
    value
        .field(name)
        .and_then(JsonValue::as_str)
        .unwrap_or_else(|| panic!("missing/non-string field {name}: {value:?}"))
}

fn array_field<'a>(value: &'a JsonValue, name: &str) -> &'a [JsonValue] {
    value
        .field(name)
        .and_then(JsonValue::as_array)
        .unwrap_or_else(|| panic!("missing/non-array field {name}: {value:?}"))
}

fn window_by_key<'a>(workspace: &'a JsonValue, key: &str) -> &'a JsonValue {
    array_field(workspace, "windows")
        .iter()
        .find(|window| window.field("key").and_then(JsonValue::as_str) == Some(key))
        .unwrap_or_else(|| panic!("window {key} missing from inspect workspace: {workspace:?}"))
}

fn window_id_by_key(workspace: &JsonValue, key: &str) -> u64 {
    u64_field(window_by_key(workspace, key), "window_id")
}

fn layout_gen(workspace: &JsonValue) -> u64 {
    u64_field(workspace, "layout_generation")
}

fn move_action(window_id: u64, target_workspace: u64) -> ControlAction {
    ControlAction::MoveWindow {
        window_id,
        target_workspace,
        follow: false,
    }
}

fn move_action_follow(window_id: u64, target_workspace: u64, follow: bool) -> ControlAction {
    ControlAction::MoveWindow {
        window_id,
        target_workspace,
        follow,
    }
}

fn apply_action(
    sess: &SessionProc,
    action: ControlAction,
    layout_generation: u64,
    session_id: &str,
) -> JsonValue {
    sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: layout_generation,
        expected_session_id: session_id.to_string(),
    })
}

fn validate_action(
    sess: &SessionProc,
    action: ControlAction,
    layout_generation: u64,
    session_id: &str,
) -> JsonValue {
    sess.control_cmd(&ControlCommand::Validate {
        action,
        expected_layout_generation: Some(layout_generation),
        expected_session_id: Some(session_id.to_string()),
    })
}

fn rollback_action(
    sess: &SessionProc,
    txn: u64,
    layout_generation: u64,
    session_id: &str,
) -> JsonValue {
    sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: layout_generation,
        expected_session_id: session_id.to_string(),
    })
}

fn expected_scene_fields(sess: &SessionProc) -> u64 {
    u64_field(
        &sess.control_cmd(&ControlCommand::Inspect {
            target: InspectTarget::Scene,
        }),
        "scene_generation",
    )
}

fn wait_quiet(sess: &SessionProc, what: &str) -> BTreeMap<String, String> {
    let status = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
    wait_until(
        || {
            let scene = sess.control_cmd(&ControlCommand::Inspect {
                target: InspectTarget::Scene,
            });
            u64_field(&scene, "scene_acked_generation") >= u64_field(&scene, "scene_generation")
        },
        T,
        "scene ack watermark",
    )
    .unwrap_or_else(|e| panic!("{what}: {e}"));
    status
}

fn pause_replacement_worker(sess: &SessionProc, expected: &[u8], what: &str) -> u64 {
    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        what,
    );
    let epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(epoch, expected, T, what);
    wait_quiet(sess, what);
    epoch
}

fn inspect_workspace(sess: &SessionProc) -> JsonValue {
    sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    })
}

fn events_since(sess: &SessionProc, since: u64) -> JsonValue {
    sess.control_cmd(&ControlCommand::Events { since })
}

fn wait_event<F: FnMut(&JsonValue) -> bool>(
    sess: &SessionProc,
    since: u64,
    mut predicate: F,
    what: &str,
) -> JsonValue {
    let deadline = Instant::now() + T;
    loop {
        let response = events_since(sess, since);
        for event in array_field(&response, "events") {
            if predicate(event) {
                return event.clone();
            }
        }
        assert!(
            Instant::now() < deadline,
            "timeout waiting for event {what}; last={response:?}"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

fn cli_json(args: &[&str], runtime_dir: &std::path::Path) -> (bool, String, JsonValue) {
    let runtime = runtime_dir.to_str().expect("runtime dir utf8");
    let mut full = args.to_vec();
    full.push("--runtime-dir");
    full.push(runtime);
    full.push("--json");
    let (ok, stdout, stderr) = common::run_pikes_cli(&full);
    assert!(
        stdout.starts_with('{'),
        "CLI did not emit canonical JSON: args={args:?} stdout={stdout:?} stderr={stderr:?}"
    );
    let value = pikes::core::control::parse_json(&stdout, MAX_RESPONSE)
        .unwrap_or_else(|e| panic!("invalid CLI JSON: {e}: {stdout:?}"));
    validate_response_envelope(&stdout).expect("canonical CLI envelope");
    (ok, stdout, value)
}

fn expected_ab() -> Vec<u8> {
    expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
    ])
}

fn expected_single_a() -> Vec<u8> {
    expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }])
}

fn assert_delta_matches_workspace(delta: &JsonValue, workspace: &JsonValue) {
    let predicted_ws = array_field(delta, "workspaces");
    for entry in predicted_ws {
        let id = u64_field(entry, "id");
        let order_after: Vec<&str> = array_field(entry, "order_after")
            .iter()
            .filter_map(JsonValue::as_str)
            .collect();
        for (index, key) in order_after.iter().enumerate() {
            let actual = window_by_key(workspace, key);
            assert_eq!(u64_field(actual, "workspace"), id);
            let layout_after = array_field(entry, "layout_after");
            let predicted = layout_after
                .get(index)
                .unwrap_or_else(|| panic!("missing predicted layout index {index} for {key}"));
            assert_eq!(str_field(predicted, "key"), *key);
            assert_eq!(
                u64_field(actual, "x") as i64,
                predicted.field("x").and_then(JsonValue::as_i64).unwrap()
            );
            assert_eq!(
                u64_field(actual, "y") as i64,
                predicted.field("y").and_then(JsonValue::as_i64).unwrap()
            );
            assert_eq!(u64_field(actual, "width"), u64_field(predicted, "width"));
            assert_eq!(u64_field(actual, "height"), u64_field(predicted, "height"));
            assert_eq!(
                bool_field(actual, "focused"),
                bool_field(predicted, "focused")
            );
            assert_eq!(
                bool_field(actual, "visible"),
                bool_field(predicted, "visible")
            );
            assert_eq!(
                u64_field(actual, "configured_width"),
                u64_field(predicted, "configured_width")
            );
            assert_eq!(
                u64_field(actual, "configured_height"),
                u64_field(predicted, "configured_height")
            );
            assert_eq!(
                bool_field(actual, "configured_active"),
                bool_field(predicted, "configured_active")
            );
        }
    }
}

#[test]
fn control_plane_reversible_layout_slice_inspect_events_apply_rollback() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "initial quiet");

    // --- Capabilities: canonical self-description shared by CLI and API ---
    let caps = sess.control_cmd(&ControlCommand::Capabilities);
    let caps_response = sess.control(&ControlCommand::Capabilities.render_request_json());
    assert!(caps_response.len() <= pikes::core::control::MAX_CAPABILITIES_BYTES);
    assert_eq!(str_field(&caps, "protocol"), "pikes-control");
    assert_eq!(u64_field(&caps, "protocol_version"), 7);
    let ops: Vec<&str> = array_field(&caps, "operations")
        .iter()
        .filter_map(|op| op.field("name").and_then(JsonValue::as_str))
        .collect();
    assert_eq!(
        ops,
        vec![
            "capabilities",
            "inspect",
            "events",
            "validate",
            "apply",
            "rollback",
            "capture",
            "input"
        ]
    );
    let actions = array_field(&caps, "actions");
    assert_eq!(actions.len(), pikes::core::control::ACTIONS.len());
    assert_eq!(str_field(&actions[0], "name"), "layout.move_window");
    assert!(bool_field(&actions[0], "reversible"));
    assert!(bool_field(&actions[0], "requires_window_id"));
    assert!(bool_field(
        &actions[0],
        "requires_expected_layout_generation"
    ));
    assert!(array_field(&caps, "unsupported_actions")
        .iter()
        .any(|item| item.as_str() == Some("config.set")));
    let limits = caps.field("limits").expect("limits");
    assert_eq!(u64_field(limits, "max_response_bytes"), 32 * 1024);
    assert_eq!(u64_field(limits, "max_event_records"), 64);
    assert_eq!(u64_field(limits, "max_transaction_history"), 16);
    assert_eq!(u64_field(limits, "max_input_response_bytes"), 4096);
    assert_eq!(
        u64_field(limits, "max_capture_dim"),
        u64::from(MAX_CAPTURE_DIM)
    );
    assert_eq!(
        u64_field(limits, "max_capture_pixels"),
        MAX_CAPTURE_PIXELS as u64
    );
    assert_eq!(
        u64_field(limits, "max_capture_file_bytes"),
        MAX_CAPTURE_FILE_BYTES as u64
    );
    assert_eq!(
        u64_field(limits, "max_capture_working_bytes"),
        MAX_CAPTURE_WORKING_BYTES as u64
    );
    assert_eq!(
        u64_field(limits, "max_pending_captures"),
        MAX_PENDING_CAPTURES as u64
    );
    assert_eq!(
        u64_field(limits, "max_pending_capture_bytes"),
        MAX_PENDING_CAPTURE_BYTES as u64
    );
    let schemas = array_field(&caps, "schemas");
    assert!(schemas.iter().any(
        |schema| schema.field("name").and_then(JsonValue::as_str) == Some("inspect_workspace")
    ));
    assert!(schemas
        .iter()
        .any(|schema| schema.field("name").and_then(JsonValue::as_str) == Some("apply")));
    assert!(schemas.iter().any(|schema| {
        schema.field("name").and_then(JsonValue::as_str) == Some("capability_authorization")
    }));
    assert!(schemas.iter().any(|schema| {
        schema.field("name").and_then(JsonValue::as_str) == Some("capability_confirmation_level")
    }));
    // Freeze: six operations plus capture and input, no extras; apply/rollback
    // require both expected session and expected generation, input requires the
    // exact session with optional generation; validate checks are optional.
    for op in array_field(&caps, "operations") {
        let name = str_field(op, "name");
        let requires_session = bool_field(op, "requires_expected_session");
        assert_eq!(
            requires_session,
            name == "apply" || name == "rollback" || name == "input",
            "requires_expected_session mismatch for {name}"
        );
        let requires_layout = bool_field(op, "requires_expected_layout_generation");
        assert_eq!(
            requires_layout,
            name == "apply" || name == "rollback",
            "requires_expected_layout_generation mismatch for {name}"
        );
    }
    let authorization = caps.field("authorization").expect("authorization");
    assert_eq!(
        str_field(authorization, "model"),
        "local_same_uid_private_socket_cli_trust_only"
    );
    assert_eq!(
        str_field(authorization, "delegated_agent_permissions"),
        "none_not_implemented"
    );
    assert_eq!(
        str_field(authorization, "scoped_agent_permissions"),
        "explicit_trusted_controller_exe_capabilities_capture_and_input"
    );
    assert_eq!(
        str_field(authorization, "agent_identity"),
        "not_supported_local_same_uid_only"
    );
    let permissions = array_field(&caps, "permissions");
    assert!(permissions
        .iter()
        .any(|perm| perm.as_str() == Some("local_same_uid_private_socket_cli_trust_only")));
    assert!(permissions
        .iter()
        .any(|perm| perm.as_str() == Some("no_delegated_or_scoped_agent_permissions")));
    let unsupported = array_field(&caps, "unsupported");
    for claim in ["delegated_agent_permissions", "scoped_agent_permissions"] {
        assert!(
            unsupported.iter().any(|item| item.as_str() == Some(claim)),
            "authorization must explicitly mark {claim} unsupported"
        );
    }
    let confirmations = array_field(&caps, "confirmation_levels");
    let confirmation_names: Vec<&str> = confirmations
        .iter()
        .map(|entry| str_field(entry, "name"))
        .collect();
    assert_eq!(
        confirmation_names,
        vec![
            "accepted",
            "worker_confirmed",
            "parent_acknowledged",
            "parent_presentation_confirmed",
            "physical_presentation_confirmed"
        ]
    );
    assert!(bool_field(&confirmations[0], "available"));
    assert!(bool_field(&confirmations[1], "available"));
    assert_eq!(
        bool_field(&confirmations[2], "available"),
        cfg!(feature = "nested-presenter")
    );
    assert!(!bool_field(&confirmations[3], "available"));
    assert_eq!(
        str_field(&confirmations[3], "evidence"),
        "not_available_parent_presentation_feedback_protocol_not_bound"
    );
    assert!(!bool_field(&confirmations[4], "available"));
    assert_eq!(
        str_field(&confirmations[4], "evidence"),
        "not_available_software_nested_guest_paths"
    );

    let (cli_ok, cli_raw, cli_caps) = cli_json(&["capabilities"], &sess.runtime_dir);
    assert!(cli_ok);
    assert_eq!(cli_caps, caps);
    assert_eq!(cli_raw.trim_end(), caps_response.trim_end());
    let (local_ok, local_out, _) = common::run_pikes_cli(&["capabilities", "--json"]);
    assert!(local_ok);
    assert_eq!(local_out.trim_end(), caps_response.trim_end());
    let (human_ok, human_out, _) = common::run_pikes_cli(&[
        "capabilities",
        "--runtime-dir",
        sess.runtime_dir.to_str().unwrap(),
    ]);
    assert!(human_ok);
    assert!(human_out.contains("operation name=capabilities"));
    assert!(human_out.contains("action name=layout.move_window"));

    // --- Two deterministic tiled windows with untrusted metadata ---
    let hostile_title = "alpha-\"q\"\\slash\u{1b}[31m;touch /tmp/nope";
    let expected_title = "alpha-\"q\"\\slash[31m;touch /tmp/nope";
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_title(hostile_title);
    a.set_app_id("pikes.alpha");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_title("beta-title");
    b.set_app_id("pikes.beta");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let expected_ab = expected_ab();
    sess.wait_output_raw(1, &expected_ab, T, "initial tiled A+B");
    wait_quiet(&sess, "two-window quiet");

    // --- Stalled hostile control readers do not block input/presentation ---
    let ctl_path = sess.runtime_dir.join("ctl.sock");
    let mut stalled = Vec::new();
    for _ in 0..10 {
        let mut stream = UnixStream::connect(&ctl_path).expect("connect stalled control reader");
        stream
            .write_all(b"control {\"op\":\"inspect\",\"target\":\"workspace\"}\n")
            .expect("write stalled request");
        stream.flush().expect("flush stalled request");
        stalled.push(stream);
    }
    let start = Instant::now();
    a.commit_solid(COL_A, 320, 240, T)
        .expect("commit under stalled readers");
    assert!(
        start.elapsed() < BOUND,
        "presentation stalled by control readers: {:?}",
        start.elapsed()
    );
    let keys_before = b.key_count();
    let start = Instant::now();
    let deadline = Instant::now() + BOUND;
    loop {
        let response = sess.ctl(&format!("synthetic-key {KEY_X} pressed"));
        if response.starts_with("ok") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "synthetic key failed under stalled readers: {response:?}"
        );
        thread::sleep(Duration::from_millis(2));
    }
    b.pump(Duration::from_millis(50)).expect("b pump");
    wait_until(
        || {
            let _ = b.pump(Duration::from_millis(2));
            b.key_count() > keys_before
        },
        BOUND,
        "key delivery under stalled control readers",
    )
    .expect("input stalled by control readers");
    assert!(start.elapsed() < BOUND);
    for _ in 0..100 {
        let response = sess.ctl(&format!("synthetic-key {KEY_X} released"));
        if response.starts_with("ok") {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    drop(stalled);
    wait_quiet(&sess, "quiet after stalled readers");

    let workspace0 = inspect_workspace(&sess);
    assert_eq!(u64_field(&workspace0, "workspace"), 1);
    assert_eq!(u64_field(&workspace0, "workspace_count"), 10);
    assert_eq!(
        str_field(&workspace0, "metadata_policy"),
        "untrusted_desktop_metadata"
    );
    let windows0 = array_field(&workspace0, "windows");
    assert_eq!(windows0.len(), 2);
    let key_a = str_field(&windows0[0], "key").to_string();
    let key_b = str_field(&windows0[1], "key").to_string();
    let id_a = window_id_by_key(&workspace0, &key_a);
    let id_b = window_id_by_key(&workspace0, &key_b);
    assert!(id_a > 0 && id_b > 0 && id_a != id_b);
    assert_eq!(str_field(&windows0[0], "app_id"), "pikes.alpha");
    assert_eq!(str_field(&windows0[0], "title"), expected_title);
    assert_eq!(str_field(&windows0[1], "app_id"), "pikes.beta");
    assert_eq!(str_field(&windows0[1], "title"), "beta-title");
    assert_eq!(str_field(&workspace0, "focus"), key_b);
    assert!(bool_field(&windows0[0], "visible"));
    assert!(bool_field(&windows0[1], "visible"));
    assert!(bool_field(&windows0[1], "focused"));
    assert_eq!(u64_field(&windows0[0], "x"), 0);
    assert_eq!(u64_field(&windows0[0], "width"), 160);
    assert_eq!(u64_field(&windows0[1], "x"), 160);
    assert_eq!(u64_field(&windows0[1], "width"), 160);
    let raw_workspace = sess.control(
        &ControlCommand::Inspect {
            target: InspectTarget::Workspace,
        }
        .render_request_json(),
    );
    assert!(
        raw_workspace.contains("\\\"q\\\"") && raw_workspace.contains("\\\\slash"),
        "untrusted metadata must be JSON escaped: {raw_workspace}"
    );
    assert!(!raw_workspace.contains('\u{1b}'));

    // --- Inspect all targets: consistent session id + single stamp ---
    let g0 = u64_field(&workspace0, "authority_state_generation");
    let l0 = layout_gen(&workspace0);
    let p0 = u64_field(&workspace0, "presentation_seq");
    assert!(p0 > 0);
    let session_id = str_field(&workspace0, "authority_session_id").to_string();
    assert_eq!(session_id, sess.status()["authority_session_id"]);
    let scene0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let renderer0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Renderer,
    });
    let resources0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Resources,
    });
    let policies0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Policies,
    });
    let recovery0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Recovery,
    });
    let metrics0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    for response in [
        &scene0,
        &renderer0,
        &resources0,
        &policies0,
        &recovery0,
        &metrics0,
    ] {
        assert!(bool_field(response, "ok"));
        assert_eq!(str_field(response, "authority_session_id"), session_id);
        assert_eq!(u64_field(response, "authority_state_generation"), g0);
        assert_eq!(u64_field(response, "layout_generation"), l0);
        assert_eq!(u64_field(response, "presentation_seq"), p0);
    }
    assert_eq!(u64_field(&scene0, "visible_count"), 2);
    assert_eq!(u64_field(&scene0, "hidden_retained"), 0);
    let scene_layers = array_field(&scene0, "layers");
    assert_eq!(scene_layers.len(), 2);
    assert_eq!(str_field(&scene_layers[0], "surface"), key_a);
    assert_eq!(str_field(&scene_layers[1], "surface"), key_b);
    assert_eq!(str_field(&scene_layers[0], "kind"), "toplevel");
    assert_eq!(u64_field(&scene_layers[0], "stack_index"), 0);
    assert_eq!(u64_field(&scene_layers[1], "stack_index"), 1);
    assert_eq!(u64_field(&scene_layers[0], "tile_width"), 160);
    assert_eq!(str_field(&renderer0, "presentation_mode"), "worker");
    assert_eq!(str_field(&renderer0, "worker_phase"), "running");
    assert_eq!(str_field(&renderer0, "worker_presenter"), "software");
    assert!(bool_field(&renderer0, "wm_enabled"));
    assert!(u64_field(&resources0, "snapshots") >= u64_field(&resources0, "active_connections"));
    assert!(bool_field(&policies0, "wm_enabled"));
    assert!(!bool_field(&policies0, "locked"));
    assert_eq!(str_field(&policies0, "lock_phase"), "unlocked");
    assert_eq!(u64_field(&policies0, "workspace_count"), 10);
    assert_eq!(u64_field(&policies0, "fallback_threshold"), 3);
    assert_eq!(str_field(&recovery0, "fault_last_class"), "none");
    assert_eq!(u64_field(&recovery0, "worker_epoch"), 1);
    assert_eq!(u64_field(&metrics0, "control_applied"), 0);
    assert_eq!(u64_field(&metrics0, "control_history_stored"), 0);

    // Surface inspect with --explain: typed facts vs explicitly unavailable.
    let surface_b_cli = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key_b).expect("surface key"),
            explain: true,
        },
    });
    assert_eq!(str_field(&surface_b_cli, "surface"), key_b);
    assert!(bool_field(&surface_b_cli, "tracked"));
    assert_eq!(u64_field(&surface_b_cli, "workspace"), 1);
    assert!(bool_field(&surface_b_cli, "focused"));
    assert!(bool_field(&surface_b_cli, "visible"));
    assert!(bool_field(&surface_b_cli, "scene_present"));
    let explain = surface_b_cli.field("explain").expect("explain object");
    assert_eq!(str_field(explain, "hidden_reason"), "visible");
    assert!(bool_field(explain, "tile_rect_verified"));
    assert!(bool_field(explain, "focus_verified"));
    assert_eq!(str_field(explain, "focus_reason"), "wm_focus");
    assert!(bool_field(explain, "configure_verified"));
    assert!(bool_field(explain, "configure_matches_tile"));
    assert!(bool_field(explain, "buffer_verified"));
    assert_eq!(str_field(explain, "buffer_transport"), "copy");
    assert!(bool_field(explain, "stacking_verified"));
    assert_eq!(u64_field(explain, "stack_index"), 1);
    assert!(bool_field(explain, "present_verified"));
    let codes: Vec<&str> = array_field(explain, "decision_codes")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    for expected in [
        "visible",
        "tile_rect",
        "stacking_order",
        "configure_state",
        "buffer_transport",
        "present_verified",
        "focus_reason",
    ] {
        assert!(
            codes.contains(&expected),
            "missing decision code {expected}: {codes:?}"
        );
    }
    let unavailable: Vec<&str> = array_field(explain, "unavailable")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    assert!(unavailable.contains(&"client_pixel_content"));
    assert!(unavailable.contains(&"layer_opacity_occlusion"));
    let (human_ok, human_surface, _) = common::run_pikes_cli(&[
        "inspect",
        "surface",
        &key_b,
        "--explain",
        "--runtime-dir",
        sess.runtime_dir.to_str().unwrap(),
    ]);
    assert!(human_ok);
    assert!(human_surface.contains("explain hidden_reason=visible"));
    assert!(human_surface.contains("unavailable=client_pixel_content"));

    // --- Validate: pure dry-run, exact prediction, no state change ---
    let action_b_move = ControlAction::MoveWindow {
        window_id: id_b,
        target_workspace: 2,
        follow: false,
    };
    let validate_cmd = ControlCommand::Validate {
        action: action_b_move,
        expected_layout_generation: Some(l0),
        expected_session_id: Some(session_id.clone()),
    };
    let validate = sess.control_cmd(&validate_cmd);
    assert!(bool_field(&validate, "valid"));
    assert!(bool_field(&validate, "would_apply"));
    assert!(bool_field(&validate, "presentation_independent"));
    assert_eq!(u64_field(&validate, "current_layout_generation"), l0);
    assert_eq!(u64_field(&validate, "expected_layout_generation"), l0);
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l0 + 1);
    assert_eq!(u64_field(&validate, "layout_generation"), l0);
    let predicted_generation = u64_field(&validate, "predicted_authority_state_generation");
    assert!(predicted_generation > g0 && predicted_generation <= g0 + 2);
    assert!(array_field(&validate, "validation_errors").is_empty());
    let delta = validate.field("delta").expect("predicted delta");
    assert_eq!(str_field(delta, "moved_window"), key_b);
    assert_eq!(u64_field(delta, "moved_window_id"), id_b);
    assert_eq!(u64_field(delta, "from_workspace"), 1);
    assert_eq!(u64_field(delta, "to_workspace"), 2);
    assert_eq!(str_field(delta, "focus_before"), key_b);
    assert_eq!(str_field(delta, "focus_after"), key_a);
    assert_eq!(
        u64_field(&validate, "predicted_scene_generation"),
        u64_field(&scene0, "scene_generation") + 1
    );
    let (cli_validate_ok, _, cli_validate) = cli_json(
        &[
            "validate",
            "move",
            &id_b.to_string(),
            "--workspace",
            "2",
            "--if-layout-gen",
            &l0.to_string(),
            "--session",
            &session_id,
        ],
        &sess.runtime_dir,
    );
    assert!(cli_validate_ok);
    assert_eq!(cli_validate, validate);
    let action_json = format!(
        "{{\"action\":\"layout.move_window\",\"window_id\":{id_b},\"target_workspace\":2}}"
    );
    let (cli_validate_json_ok, _, cli_validate_json) = cli_json(
        &[
            "validate",
            &action_json,
            "--if-layout-gen",
            &l0.to_string(),
            "--session",
            &session_id,
        ],
        &sess.runtime_dir,
    );
    assert!(cli_validate_json_ok);
    assert_eq!(cli_validate_json, validate);
    // The dry-run changed nothing.
    assert_eq!(inspect_workspace(&sess), workspace0);
    let validate_stale = sess.control_cmd(&ControlCommand::Validate {
        action: action_b_move,
        expected_layout_generation: Some(l0 - 1),
        expected_session_id: Some(session_id.clone()),
    });
    assert!(!bool_field(&validate_stale, "valid"));
    assert!(!bool_field(&validate_stale, "would_apply"));
    let stale_errors: Vec<&str> = array_field(&validate_stale, "validation_errors")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    assert!(stale_errors.contains(&"stale_layout_generation"));
    assert!(validate_stale
        .field("predicted_layout_generation")
        .is_none());
    assert!(validate_stale.field("delta").is_none());
    assert_eq!(inspect_workspace(&sess), workspace0);

    // --- Events baseline before mutation ---
    let events_before = events_since(&sess, 0);
    let seq_before = u64_field(&events_before, "newest_sequence");

    // --- Apply with stale expected generation is rejected with no change ---
    let stale_apply = sess.control_cmd(&ControlCommand::Apply {
        action: action_b_move,
        expected_layout_generation: l0 - 1,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&stale_apply, "ok"));
    assert_eq!(str_field(&stale_apply, "error"), "stale_layout_generation");
    assert_eq!(
        u64_field(&stale_apply, "expected_layout_generation"),
        l0 - 1
    );
    assert_eq!(u64_field(&stale_apply, "current_layout_generation"), l0);
    assert_eq!(inspect_workspace(&sess), workspace0);
    let (stale_cli_ok, _, stale_cli) = cli_json(
        &[
            "apply",
            "move",
            &id_b.to_string(),
            "--workspace",
            "2",
            "--if-layout-gen",
            &(l0 - 1).to_string(),
            "--session",
            &session_id,
        ],
        &sess.runtime_dir,
    );
    assert!(!stale_cli_ok);
    assert_eq!(str_field(&stale_cli, "error"), "stale_layout_generation");
    assert_eq!(stale_cli, stale_apply);

    // --- Apply with current layout generation commits atomically ---
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action: action_b_move,
        expected_layout_generation: l0,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply, "ok"));
    let txn1 = u64_field(&apply, "txn");
    assert_eq!(txn1, 1);
    assert_eq!(str_field(&apply, "status"), "committed");
    let committed_generation = u64_field(&apply, "committed_authority_state_generation");
    assert_eq!(committed_generation, predicted_generation);
    let committed_layout = u64_field(&apply, "committed_layout_generation");
    assert_eq!(committed_layout, l0 + 1);
    assert_eq!(u64_field(&apply, "layout_generation"), committed_layout);
    let scene_generation = u64_field(&apply, "scene_generation");
    assert_eq!(
        scene_generation,
        u64_field(&validate, "predicted_scene_generation")
    );
    assert!(!bool_field(&apply, "presented_verified"));
    assert_eq!(str_field(&apply, "confirmation_level"), "accepted");
    assert!(!bool_field(&apply, "physical_presentation_confirmed"));
    assert!(bool_field(&apply, "reversible"));
    assert_eq!(u64_field(&apply, "history_stored"), 1);
    // Cover the CLI append path too (a later rollback is invoked via CLI).
    let workspace_moved = inspect_workspace(&sess);
    assert!(u64_field(&workspace_moved, "authority_state_generation") >= committed_generation);
    assert_eq!(layout_gen(&workspace_moved), committed_layout);
    assert_delta_matches_workspace(delta, &workspace_moved);
    assert_eq!(str_field(&workspace_moved, "focus"), key_a);
    let moved_b = window_by_key(&workspace_moved, &key_b);
    assert_eq!(u64_field(moved_b, "workspace"), 2);
    assert!(!bool_field(moved_b, "visible"));
    // Workspace-remembered focus on the hidden workspace is retained, but
    // actual keyboard focus is the displayed workspace window only.
    assert!(!bool_field(moved_b, "focused"));
    assert!(bool_field(moved_b, "remembered_focus"));
    let moved_a = window_by_key(&workspace_moved, &key_a);
    assert_eq!(u64_field(moved_a, "workspace"), 1);
    assert!(bool_field(moved_a, "visible"));
    assert!(bool_field(moved_a, "focused"));
    assert!(bool_field(moved_a, "remembered_focus"));
    assert_eq!(u64_field(moved_a, "width"), 320);
    // Source workspace layout/order/focus and target workspace order/focus.
    let workspaces = array_field(&workspace_moved, "workspaces");
    let ws1 = workspaces
        .iter()
        .find(|ws| u64_field(ws, "id") == 1)
        .expect("ws1");
    let ws2 = workspaces
        .iter()
        .find(|ws| u64_field(ws, "id") == 2)
        .expect("ws2");
    assert_eq!(
        array_field(ws1, "order")
            .iter()
            .filter_map(JsonValue::as_str)
            .collect::<Vec<_>>(),
        vec![key_a.as_str()]
    );
    assert_eq!(
        array_field(ws2, "order")
            .iter()
            .filter_map(JsonValue::as_str)
            .collect::<Vec<_>>(),
        vec![key_b.as_str()]
    );
    assert_eq!(str_field(ws1, "remembered_focus"), key_a);
    assert_eq!(str_field(ws2, "remembered_focus"), key_b);
    // Output shows only A full-tile; hidden B is retained but not presented.
    sess.wait_output_raw(1, &expected_single_a(), T, "moved window output");
    let scene_moved = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(u64_field(&scene_moved, "visible_count"), 1);
    assert_eq!(u64_field(&scene_moved, "hidden_retained"), 1);
    let surface_hidden = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key_b).expect("surface b"),
            explain: true,
        },
    });
    assert!(!bool_field(&surface_hidden, "visible"));
    let hidden_explain = surface_hidden.field("explain").expect("hidden explain");
    assert_eq!(
        str_field(hidden_explain, "hidden_reason"),
        "hidden_workspace"
    );
    assert!(!bool_field(hidden_explain, "present_verified"));
    assert!(array_field(hidden_explain, "decision_codes")
        .iter()
        .any(|code| code.as_str() == Some("hidden_workspace")));

    // Events: applied milestone, then separate presented-verified milestone.
    let applied_event = wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("applied")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn1)
        },
        "control transaction applied",
    );
    assert_eq!(str_field(&applied_event, "action"), "layout.move_window");
    assert_eq!(str_field(&applied_event, "session_id"), session_id);
    assert_eq!(str_field(&applied_event, "confirmation_level"), "accepted");
    let presented_event = wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn1)
                && event.field("scene_generation").and_then(JsonValue::as_u64)
                    == Some(scene_generation)
        },
        "control transaction presented verified",
    );
    assert_eq!(str_field(&presented_event, "action"), "layout.move_window");
    assert!(
        u64_field(&presented_event, "acked_scene_generation") >= scene_generation,
        "presented evidence must carry explicit worker ack watermark"
    );
    assert_eq!(str_field(&presented_event, "session_id"), session_id);
    assert_eq!(
        str_field(&presented_event, "confirmation_level"),
        "worker_confirmed"
    );
    let rejected_event = wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("rejected")
        },
        "rejected apply event",
    );
    assert_eq!(u64_field(&rejected_event, "txn"), 0);
    // CLI events JSON equals raw ctl canonical response.
    let (events_cli_ok, events_cli_raw, events_cli) = cli_json(
        &["events", "--since", &seq_before.to_string()],
        &sess.runtime_dir,
    );
    assert!(events_cli_ok);
    let events_raw =
        sess.control(&ControlCommand::Events { since: seq_before }.render_request_json());
    assert_eq!(events_cli_raw.trim_end(), events_raw.trim_end());
    assert!(u64_field(&events_cli, "returned") >= 2);
    assert!(!bool_field(&events_cli, "resync_required"));

    // --- Worker kill/recovery after the transaction preserves state/pixels ---
    let epoch_before = sess.epoch();
    let output_before_kill = sess.read_output().expect("pre-kill output").1;
    assert_eq!(output_before_kill, expected_single_a());
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery after transaction",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(
        recovered_epoch,
        &expected_single_a(),
        T,
        "restored moved-scene output",
    );
    let workspace_recovered = inspect_workspace(&sess);
    assert_eq!(
        str_field(&workspace_recovered, "authority_session_id"),
        session_id,
        "authority session id must survive worker recovery"
    );
    assert_eq!(str_field(&workspace_recovered, "focus"), key_a);
    assert_eq!(
        u64_field(window_by_key(&workspace_recovered, &key_b), "workspace"),
        2
    );
    assert!(!bool_field(
        window_by_key(&workspace_recovered, &key_b),
        "visible"
    ));
    let g_recovered = u64_field(&workspace_recovered, "authority_state_generation");
    let l_recovered = layout_gen(&workspace_recovered);
    // Renderer restart/recovery changes state/epoch/presentation counters but
    // never advances layout intent generation.
    assert_eq!(l_recovered, committed_layout);
    assert_eq!(layout_gen(&workspace_moved), committed_layout);

    // --- Rollback: layout-generation-checked reversible inverse, exact pixels ---
    let stale_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn1,
        expected_layout_generation: l_recovered - 1,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&stale_rollback, "ok"));
    assert_eq!(
        str_field(&stale_rollback, "error"),
        "stale_layout_generation"
    );
    assert_eq!(inspect_workspace(&sess), workspace_recovered);

    let (rollback_cli_ok, _rollback_cli_raw, rollback) = cli_json(
        &[
            "rollback",
            &txn1.to_string(),
            "--if-layout-gen",
            &l_recovered.to_string(),
            "--session",
            &session_id,
        ],
        &sess.runtime_dir,
    );
    assert!(rollback_cli_ok);
    assert!(bool_field(&rollback, "ok"));
    let txn2 = u64_field(&rollback, "txn");
    assert_eq!(txn2, 2);
    assert_eq!(u64_field(&rollback, "rolled_back_txn"), txn1);
    assert_eq!(str_field(&rollback, "status"), "rolled_back");
    assert!(!bool_field(&rollback, "reversible"));
    let rollback_committed = u64_field(&rollback, "committed_authority_state_generation");
    assert!(rollback_committed > g_recovered && rollback_committed <= g_recovered + 2);
    let rollback_layout = u64_field(&rollback, "committed_layout_generation");
    assert_eq!(rollback_layout, l_recovered + 1);
    let rollback_scene_gen = u64_field(&rollback, "scene_generation");
    assert!(!bool_field(&rollback, "presented_verified"));
    // Original A+B pixels and workspace order/focus are restored byte-exact.
    let (rollback_header, rollback_pixels) =
        sess.wait_output_raw(1, &expected_ab, T, "rollback exact A+B pixels");
    assert_eq!(rollback_pixels, expected_ab);
    let _ = rollback_header;
    let workspace_restored = inspect_workspace(&sess);
    assert_eq!(str_field(&workspace_restored, "focus"), key_b);
    let restored_windows = array_field(&workspace_restored, "windows");
    assert_eq!(restored_windows.len(), 2);
    assert_eq!(str_field(&restored_windows[0], "key"), key_a);
    assert_eq!(str_field(&restored_windows[1], "key"), key_b);
    assert_eq!(u64_field(&restored_windows[0], "workspace"), 1);
    assert_eq!(u64_field(&restored_windows[1], "workspace"), 1);
    assert!(bool_field(&restored_windows[0], "visible"));
    assert!(bool_field(&restored_windows[1], "visible"));
    assert!(bool_field(&restored_windows[1], "focused"));
    assert_eq!(u64_field(&restored_windows[0], "x"), 0);
    assert_eq!(u64_field(&restored_windows[1], "x"), 160);
    wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_rollback")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("rolled_back")
                && event.field("target_txn").and_then(JsonValue::as_u64) == Some(txn1)
                && event.field("new_txn").and_then(JsonValue::as_u64) == Some(txn2)
        },
        "rollback committed event",
    );
    wait_event(
        &sess,
        seq_before,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn2)
                && event.field("scene_generation").and_then(JsonValue::as_u64)
                    == Some(rollback_scene_gen)
        },
        "rollback presented verified event",
    );

    // Repeating rollback / rolling back a rollback are explicit errors.
    let l_restored = layout_gen(&inspect_workspace(&sess));
    assert_eq!(l_restored, rollback_layout);
    let repeat = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn1,
        expected_layout_generation: l_restored,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&repeat, "ok"));
    assert_eq!(str_field(&repeat, "error"), "already_rolled_back");
    let rollback_of_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn2,
        expected_layout_generation: l_restored,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&rollback_of_rollback, "ok"));
    assert_eq!(
        str_field(&rollback_of_rollback, "error"),
        "irreversible_transaction"
    );

    // --- Superseding second transaction rejects rollback of the first ---
    let l = layout_gen(&inspect_workspace(&sess));
    let apply3 = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_b,
            target_workspace: 3,
            follow: false,
        },
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply3, "ok"));
    let txn3 = u64_field(&apply3, "txn");
    assert_eq!(txn3, 3);
    wait_quiet(&sess, "quiet after apply3");
    let l = layout_gen(&inspect_workspace(&sess));
    let apply4 = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 2,
            follow: false,
        },
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply4, "ok"));
    let txn4 = u64_field(&apply4, "txn");
    assert_eq!(txn4, 4);
    wait_quiet(&sess, "quiet after apply4");
    let l = layout_gen(&inspect_workspace(&sess));
    let superseded = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn3,
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&superseded, "ok"));
    assert_eq!(str_field(&superseded, "error"), "transaction_superseded");
    // Rolling back the latest transaction still works, then a destroyed window
    // rejects rollback explicitly.
    let rollback4 = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn4,
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&rollback4, "ok"));
    let txn5 = u64_field(&rollback4, "txn");
    assert_eq!(txn5, 5);
    wait_quiet(&sess, "quiet after rollback4");
    let l = layout_gen(&inspect_workspace(&sess));
    let apply6 = sess.control_cmd(&ControlCommand::Apply {
        action: ControlAction::MoveWindow {
            window_id: id_a,
            target_workspace: 3,
            follow: false,
        },
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply6, "ok"));
    let txn6 = u64_field(&apply6, "txn");
    assert_eq!(txn6, 6);
    wait_quiet(&sess, "quiet after apply6");
    drop(a);
    sess.wait_status(
        |s| s.get("wm_windows").is_some_and(|v| v == "1"),
        T,
        "window a destroyed",
    );
    wait_quiet(&sess, "quiet after window destroyed");
    let l = layout_gen(&inspect_workspace(&sess));
    let gone = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn6,
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(!bool_field(&gone, "ok"));
    assert_eq!(str_field(&gone, "error"), "window_gone");

    // History remains bounded (capacity 16) and response bounds hold.
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert!(u64_field(&metrics, "control_applied") >= 4);
    assert!(u64_field(&metrics, "control_rejected") >= 1);
    assert!(u64_field(&metrics, "control_rolled_back") >= 2);
    assert!(u64_field(&metrics, "control_rollback_rejected") >= 3);
    assert!(u64_field(&metrics, "control_presented") >= 2);
    assert!(u64_field(&metrics, "control_history_stored") <= 16);
    assert!(
        sess.control(
            &ControlCommand::Inspect {
                target: InspectTarget::Workspace
            }
            .render_request_json()
        )
        .len()
            <= 32 * 1024
    );

    // --- Hostile / malformed control requests fail bounded without panic ---
    for (request, expected_error) in [
        ("{\"op\":\"inspect\",\"target\":\"scene\",\"extra\":1}", "invalid_request"),
        ("{\"op\":\"inspect\",\"target\":\"bogus\"}", "invalid_target"),
        ("{\"op\":\"inspect\",\"target\":\"surface\",\"surface\":\"x\"}", "invalid_target"),
        ("{\"op\":\"events\",\"since\":\"nope\"}", "invalid_request"),
        ("{\"op\":\"apply\",\"action\":{\"action\":\"config.set\"},\"expected_layout_generation\":0}", "unsupported_action"),
        ("{\"op\":\"validate\",\"action\":{\"action\":\"layout.move_window\",\"window_id\":1,\"target_workspace\":11}}", "invalid_target"),
        ("{\"op\":\"validate\",\"action\":{\"action\":\"layout.move_window\",\"window_id\":1,\"target_workspace\":1}}", "ok"),
        ("{\"op\":\"rollback\",\"txn\":9999,\"expected_layout_generation\":0}", "invalid_request"),
        ("{\"op\":\"apply\",\"action\":{\"action\":\"layout.move_window\",\"window_id\":1,\"target_workspace\":2},\"expected_layout_generation\":0}", "invalid_request"),
        ("{\"op\":\"bogus\"}", "invalid_request"),
        ("{\"op\":\"events\",\"op\":\"events\"}", "invalid_request"),
        ("not json at all", "invalid_request"),
    ] {
        let response = sess.control(request);
        assert!(response.len() <= 16 * 1024, "hostile response too large");
        let value = pikes::core::control::parse_json(&response, MAX_RESPONSE)
            .unwrap_or_else(|e| panic!("hostile request produced non-JSON {response:?}: {e}"));
        if expected_error == "ok" {
            assert!(bool_field(&value, "ok"), "expected ok for {request}, got {response}");
        } else {
            assert!(!bool_field(&value, "ok"), "expected error for {request}, got {response}");
            assert_eq!(str_field(&value, "error"), expected_error, "request {request}");
        }
    }
    // Unsupported action advertises the closed supported set.
    let unsupported = sess.control(
        "{\"op\":\"apply\",\"action\":{\"action\":\"config.set\"},\"expected_layout_generation\":0}",
    );
    let unsupported_value =
        pikes::core::control::parse_json(&unsupported, MAX_RESPONSE).expect("json");
    let supported = array_field(&unsupported_value, "supported_actions");
    assert!(supported
        .iter()
        .any(|item| item.as_str() == Some("layout.move_window")));
    // Request over the canonical request bound is rejected as invalid_request.
    let oversized_request = format!(
        "{{\"protocol_version\":7,\"op\":\"events\",\"since\":0,\"padding\":\"{}\"}}",
        "x".repeat(420)
    );
    let oversized_response = sess.control(&oversized_request);
    let oversized_value =
        pikes::core::control::parse_json(&oversized_response, MAX_RESPONSE).expect("json");
    assert!(!bool_field(&oversized_value, "ok"));
    assert_eq!(str_field(&oversized_value, "error"), "invalid_request");
    // Authority still healthy after hostile input.
    assert_eq!(sess.status()["phase"], "running");

    sess.quit();
}

#[test]
fn control_plane_policy_rejections_events_bounds_and_lock() {
    // --- Without --wm every layout mutation is rejected explicitly ---
    let mut plain = SessionProc::launch(1000, 3000, None);
    plain.wait_epoch_running(1, T);
    let workspace = inspect_workspace(&plain);
    let l = layout_gen(&workspace);
    let plain_session = str_field(&workspace, "authority_session_id").to_string();
    let plain_action = ControlAction::MoveWindow {
        window_id: 1,
        target_workspace: 2,
        follow: false,
    };
    let apply = plain.control_cmd(&ControlCommand::Apply {
        action: plain_action,
        expected_layout_generation: l,
        expected_session_id: plain_session.clone(),
    });
    assert!(!bool_field(&apply, "ok"));
    assert_eq!(str_field(&apply, "error"), "wm_disabled");
    let validate = plain.control_cmd(&ControlCommand::Validate {
        action: plain_action,
        expected_layout_generation: Some(l),
        expected_session_id: Some(plain_session.clone()),
    });
    assert!(!bool_field(&validate, "valid"));
    assert!(array_field(&validate, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("wm_disabled")));
    let rollback = plain.control_cmd(&ControlCommand::Rollback {
        txn: 1,
        expected_layout_generation: l,
        expected_session_id: plain_session,
    });
    assert!(!bool_field(&rollback, "ok"));
    assert_eq!(str_field(&rollback, "error"), "wm_disabled");
    assert_eq!(layout_gen(&inspect_workspace(&plain)), l);
    // Events bounds/resync: drive > journal capacity synthetic input events.
    let _ = plain.ctl("synthetic-key 30 pressed");
    let _ = plain.ctl("synthetic-key 30 released");
    for keycode in 31..110u32 {
        let _ = plain.ctl(&format!("synthetic-key {keycode} pressed"));
        let _ = plain.ctl(&format!("synthetic-key {keycode} released"));
    }
    let events = events_since(&plain, 0);
    assert!(u64_field(&events, "returned") <= 64);
    assert!(u64_field(&events, "dropped_total") > 0);
    assert!(bool_field(&events, "resync_required"));
    assert!(bool_field(&events, "has_more"));
    assert!(u64_field(&events, "missed") > 0);
    let newest = u64_field(&events, "newest_sequence");
    let tail = events_since(&plain, newest);
    assert_eq!(u64_field(&tail, "returned"), 0);
    assert!(!bool_field(&tail, "resync_required"));
    assert!(!bool_field(&tail, "has_more"));
    assert!(
        plain
            .control(&ControlCommand::Events { since: 0 }.render_request_json())
            .len()
            <= 32 * 1024
    );
    plain.quit();

    // --- Locked session rejects layout mutations with explicit error ---
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    wait_quiet(&sess, "locked-test quiet");
    let locked_window = inspect_workspace(&sess);
    let locked_id = u64_field(&array_field(&locked_window, "windows")[0], "window_id");
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "locked verified",
    );
    let policies = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Policies,
    });
    assert!(bool_field(&policies, "locked"));
    assert_eq!(str_field(&policies, "lock_phase"), "locked");
    assert_eq!(u64_field(&policies, "lock_outputs_secure_verified"), 1);
    let locked_workspace = inspect_workspace(&sess);
    let l = layout_gen(&locked_workspace);
    let locked_session = str_field(&locked_workspace, "authority_session_id").to_string();
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let locked_action = ControlAction::MoveWindow {
        window_id: locked_id,
        target_workspace: 2,
        follow: true,
    };
    let locked_apply = sess.control_cmd(&ControlCommand::Apply {
        action: locked_action,
        expected_layout_generation: l,
        expected_session_id: locked_session.clone(),
    });
    assert!(!bool_field(&locked_apply, "ok"));
    assert_eq!(str_field(&locked_apply, "error"), "locked");
    let locked_validate = sess.control_cmd(&ControlCommand::Validate {
        action: locked_action,
        expected_layout_generation: Some(l),
        expected_session_id: Some(locked_session.clone()),
    });
    assert!(!bool_field(&locked_validate, "valid"));
    assert!(array_field(&locked_validate, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("locked")));
    let locked_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn: 1,
        expected_layout_generation: l,
        expected_session_id: locked_session.clone(),
    });
    assert!(!bool_field(&locked_rollback, "ok"));
    assert_eq!(str_field(&locked_rollback, "error"), "locked");
    let rejected = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("rejected")
        },
        "locked apply rejected event",
    );
    assert_eq!(u64_field(&rejected, "txn"), 0);
    // Lock protocol events are visible in bounded history.
    let locked_events = events_since(&sess, 0);
    assert!(array_field(&locked_events, "events")
        .iter()
        .any(|event| event.field("kind").and_then(JsonValue::as_str) == Some("session_lock")));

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
    let unlock_workspace = inspect_workspace(&sess);
    let l = layout_gen(&unlock_workspace);
    // Lock and unlock are security state changes and advance layout_generation:
    // a pre-lock transaction captured before lock is stale after unlock.
    assert!(l > layout_gen(&locked_workspace));
    let unlock_session = str_field(&unlock_workspace, "authority_session_id").to_string();
    let pre_lock_stale = sess.control_cmd(&ControlCommand::Apply {
        action: locked_action,
        expected_layout_generation: layout_gen(&locked_workspace),
        expected_session_id: unlock_session.clone(),
    });
    assert!(!bool_field(&pre_lock_stale, "ok"));
    assert_eq!(
        str_field(&pre_lock_stale, "error"),
        "stale_layout_generation"
    );
    let unlocked_apply = sess.control_cmd(&ControlCommand::Apply {
        action: locked_action,
        expected_layout_generation: l,
        expected_session_id: unlock_session.clone(),
    });
    assert!(
        bool_field(&unlocked_apply, "ok"),
        "post-unlock apply: {unlocked_apply:?}"
    );
    let txn = u64_field(&unlocked_apply, "txn");
    assert_eq!(txn, 1);
    wait_quiet(&sess, "post-apply quiet");
    let l = layout_gen(&inspect_workspace(&sess));
    let missing = sess.control_cmd(&ControlCommand::Rollback {
        txn: 999,
        expected_layout_generation: l,
        expected_session_id: unlock_session.clone(),
    });
    assert!(!bool_field(&missing, "ok"));
    assert_eq!(str_field(&missing, "error"), "transaction_not_found");
    let l = layout_gen(&inspect_workspace(&sess));
    let ok_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: l,
        expected_session_id: unlock_session,
    });
    assert!(
        bool_field(&ok_rollback, "ok"),
        "rollback after unlock: {ok_rollback:?}"
    );
    sess.quit();
}

#[test]
fn control_plane_stale_session_fresh_restart_and_evidence_vocabulary() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "session-a quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let expected_a = expected_single_a();
    sess.wait_output_raw(1, &expected_a, T, "a output");
    wait_quiet(&sess, "session-a single quiet");
    let workspace = inspect_workspace(&sess);
    let session_a = str_field(&workspace, "authority_session_id").to_string();
    let l = layout_gen(&workspace);
    let key_a = str_field(&array_field(&workspace, "windows")[0], "key").to_string();
    let id_a = window_id_by_key(&workspace, &key_a);
    let visible_surface = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key_a).expect("surface a"),
            explain: true,
        },
    });
    let visible_explain = visible_surface.field("explain").expect("explain");
    assert!(bool_field(visible_explain, "worker_confirmed"));
    assert!(!bool_field(
        visible_explain,
        "physical_presentation_confirmed"
    ));
    assert_eq!(
        str_field(visible_explain, "confirmation_level"),
        "worker_confirmed"
    );
    assert!(array_field(visible_explain, "decision_codes")
        .iter()
        .any(|code| code.as_str() == Some("worker_confirmed")));
    let wrong = "ffffffffffffffff".to_string();
    assert_ne!(session_a, wrong);

    // Validate accepts an optional expected session/layout generation and
    // rejects a mismatched session as a closed validation error without mutation.
    let action = ControlAction::MoveWindow {
        window_id: id_a,
        target_workspace: 2,
        follow: false,
    };
    let validate_optional = sess.control_cmd(&ControlCommand::Validate {
        action,
        expected_layout_generation: Some(l),
        expected_session_id: None,
    });
    assert!(bool_field(&validate_optional, "valid"));
    let validate_wrong = sess.control_cmd(&ControlCommand::Validate {
        action,
        expected_layout_generation: Some(l),
        expected_session_id: Some(wrong.clone()),
    });
    assert!(!bool_field(&validate_wrong, "valid"));
    let errors: Vec<&str> = array_field(&validate_wrong, "validation_errors")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    assert!(errors.contains(&"stale_session"));
    assert!(validate_wrong.field("delta").is_none());
    assert_eq!(inspect_workspace(&sess), workspace);

    // Wrong session rejects apply/rollback explicitly with no state or
    // generation change and records bounded rejected events.
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let wrong_apply = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l,
        expected_session_id: wrong.clone(),
    });
    assert!(!bool_field(&wrong_apply, "ok"));
    assert_eq!(str_field(&wrong_apply, "error"), "stale_session");
    assert_eq!(str_field(&wrong_apply, "authority_session_id"), session_a);
    assert_eq!(inspect_workspace(&sess), workspace);
    let wrong_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn: 1,
        expected_layout_generation: l,
        expected_session_id: wrong.clone(),
    });
    assert!(!bool_field(&wrong_rollback, "ok"));
    assert_eq!(str_field(&wrong_rollback, "error"), "stale_session");
    assert_eq!(inspect_workspace(&sess), workspace);
    let rejected = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("rejected")
        },
        "stale session rejected event",
    );
    assert_eq!(str_field(&rejected, "session_id"), session_a);
    assert!(rejected.field("confirmation_level").is_none());

    // Correct session+layout generation applies; inspect/explain use the same
    // confirmation vocabulary and never claim kernel scanout on software.
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l,
        expected_session_id: session_a.clone(),
    });
    assert!(bool_field(&apply, "ok"));
    let txn_a = u64_field(&apply, "txn");
    assert_eq!(txn_a, 1);
    assert_eq!(str_field(&apply, "confirmation_level"), "accepted");
    assert!(!bool_field(&apply, "physical_presentation_confirmed"));
    wait_quiet(&sess, "session-a moved quiet");
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(str_field(&scene, "confirmation_level"), "worker_confirmed");
    assert!(!bool_field(&scene, "physical_presentation_confirmed"));
    let surface = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key_a).expect("surface a"),
            explain: true,
        },
    });
    let explain = surface.field("explain").expect("explain");
    assert!(!bool_field(explain, "worker_confirmed"));
    assert!(!bool_field(explain, "physical_presentation_confirmed"));
    assert_eq!(str_field(explain, "confirmation_level"), "unavailable");
    assert!(array_field(explain, "unavailable")
        .iter()
        .any(|code| code.as_str() == Some("physical_presentation_confirmed")));
    let events_a = events_since(&sess, seq);
    assert_eq!(str_field(&events_a, "authority_session_id"), session_a);
    for event in array_field(&events_a, "events") {
        assert_eq!(str_field(event, "session_id"), session_a);
        if let Some(level) = event
            .field("confirmation_level")
            .and_then(JsonValue::as_str)
        {
            assert_ne!(level, "physical_presentation_confirmed");
        }
    }
    sess.quit();

    // Fresh authority restart changes the session id: old-session preconditions
    // and old transaction ids are not portable.
    let mut fresh = SessionProc::launch_wm(1000, 3000, None);
    fresh.wait_epoch_running(1, T);
    wait_quiet(&fresh, "fresh authority quiet");
    let mut f = WmFixtureClient::connect(&fresh.socket_path, true).expect("connect f");
    f.commit_solid(COL_B, 320, 240, T).expect("f commit");
    let expected_b = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    fresh.wait_output_raw(1, &expected_b, T, "fresh output");
    wait_quiet(&fresh, "fresh single quiet");
    let fresh_workspace = inspect_workspace(&fresh);
    let session_b = str_field(&fresh_workspace, "authority_session_id").to_string();
    assert_ne!(session_a, session_b);
    let l_b = layout_gen(&fresh_workspace);
    let fresh_key = str_field(&array_field(&fresh_workspace, "windows")[0], "key").to_string();
    let fresh_id = window_id_by_key(&fresh_workspace, &fresh_key);
    let fresh_action = ControlAction::MoveWindow {
        window_id: fresh_id,
        target_workspace: 2,
        follow: false,
    };
    let old_session_apply = fresh.control_cmd(&ControlCommand::Apply {
        action: fresh_action,
        expected_layout_generation: l_b,
        expected_session_id: session_a.clone(),
    });
    assert!(!bool_field(&old_session_apply, "ok"));
    assert_eq!(str_field(&old_session_apply, "error"), "stale_session");
    let old_session_rollback = fresh.control_cmd(&ControlCommand::Rollback {
        txn: txn_a,
        expected_layout_generation: l_b,
        expected_session_id: session_a.clone(),
    });
    assert!(!bool_field(&old_session_rollback, "ok"));
    assert_eq!(str_field(&old_session_rollback, "error"), "stale_session");
    let nonportable = fresh.control_cmd(&ControlCommand::Rollback {
        txn: txn_a,
        expected_layout_generation: l_b,
        expected_session_id: session_b.clone(),
    });
    assert!(!bool_field(&nonportable, "ok"));
    assert_eq!(str_field(&nonportable, "error"), "transaction_not_found");
    assert_eq!(inspect_workspace(&fresh), fresh_workspace);
    let fresh_apply = fresh.control_cmd(&ControlCommand::Apply {
        action: fresh_action,
        expected_layout_generation: l_b,
        expected_session_id: session_b.clone(),
    });
    assert!(bool_field(&fresh_apply, "ok"));
    let fresh_txn = u64_field(&fresh_apply, "txn");
    assert_eq!(fresh_txn, 1);
    let fresh_workspace = inspect_workspace(&fresh);
    let l_fresh = layout_gen(&fresh_workspace);
    let stale_old_session_rollback = fresh.control_cmd(&ControlCommand::Rollback {
        txn: fresh_txn,
        expected_layout_generation: l_fresh,
        expected_session_id: session_a,
    });
    assert!(!bool_field(&stale_old_session_rollback, "ok"));
    assert_eq!(
        str_field(&stale_old_session_rollback, "error"),
        "stale_session"
    );
    fresh.quit();
}

#[test]
fn control_plane_confirmation_levels_paused_worker_and_no_scanout_claim() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "paused test initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let expected_a = expected_single_a();
    sess.wait_output_raw(1, &expected_a, T, "paused test a output");
    wait_quiet(&sess, "paused test single quiet");
    let workspace = inspect_workspace(&sess);
    let session_id = str_field(&workspace, "authority_session_id").to_string();
    let key_a = str_field(&array_field(&workspace, "windows")[0], "key").to_string();
    let id_a = window_id_by_key(&workspace, &key_a);

    // Park a replacement worker at its recv boundary so the next presentation
    // cannot be acknowledged while the transaction is accepted.
    let epoch_before = sess.epoch();
    sess.arm_fault("recv_pause");
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
        },
        T,
        "paused-worker recovery",
    );
    let stopped_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(stopped_epoch, &expected_a, T, "paused worker restored");
    wait_quiet(&sess, "paused worker quiet");
    let workspace = inspect_workspace(&sess);
    let l = layout_gen(&workspace);
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let action = ControlAction::MoveWindow {
        window_id: id_a,
        target_workspace: 2,
        follow: false,
    };
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action,
        expected_layout_generation: l,
        expected_session_id: session_id.clone(),
    });
    assert!(bool_field(&apply, "ok"), "paused apply: {apply:?}");
    let txn = u64_field(&apply, "txn");
    let scene_generation = u64_field(&apply, "scene_generation");
    assert!(!bool_field(&apply, "presented_verified"));
    assert_eq!(str_field(&apply, "confirmation_level"), "accepted");
    assert!(!bool_field(&apply, "physical_presentation_confirmed"));
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "worker should be paused at recv");
    let applied = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction")
                && event.field("outcome").and_then(JsonValue::as_str) == Some("applied")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
        },
        "paused applied event",
    );
    assert_eq!(str_field(&applied, "confirmation_level"), "accepted");
    assert_eq!(str_field(&applied, "session_id"), session_id);
    let before_release = events_since(&sess, seq);
    for event in array_field(&before_release, "events") {
        assert!(
            !(event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)),
            "presentation must not be claimed while the worker is paused: {event:?}"
        );
        assert_ne!(
            event
                .field("confirmation_level")
                .and_then(JsonValue::as_str),
            Some("physical_presentation_confirmed")
        );
    }
    let scene_before = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(str_field(&scene_before, "confirmation_level"), "accepted");
    assert!(!bool_field(&scene_before, "parent_acknowledged"));
    assert!(!bool_field(&scene_before, "parent_presentation_confirmed"));
    assert!(!bool_field(
        &scene_before,
        "physical_presentation_confirmed"
    ));
    let pre_ack_workspace = inspect_workspace(&sess);
    let moved_window = window_by_key(&pre_ack_workspace, &key_a);
    assert_eq!(u64_field(moved_window, "workspace"), 2);
    assert!(matches!(
        pre_ack_workspace.field("focus"),
        Some(JsonValue::Null)
    ));
    sess.release_fault();
    let presented = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
                && event.field("scene_generation").and_then(JsonValue::as_u64)
                    == Some(scene_generation)
        },
        "presented after release",
    );
    assert_eq!(
        str_field(&presented, "confirmation_level"),
        "worker_confirmed"
    );
    assert_eq!(str_field(&presented, "session_id"), session_id);
    wait_quiet(&sess, "paused test post-release quiet");
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(str_field(&scene, "confirmation_level"), "worker_confirmed");
    assert!(!bool_field(&scene, "physical_presentation_confirmed"));
    let all_events = events_since(&sess, 0);
    for event in array_field(&all_events, "events") {
        assert_ne!(
            event
                .field("confirmation_level")
                .and_then(JsonValue::as_str),
            Some("physical_presentation_confirmed")
        );
    }
    sess.quit();
}

#[test]
fn control_plane_busy_desktop_generation_and_window_target_matrix() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "busy matrix initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_app_id("pikes.alpha");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_app_id("pikes.beta");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    sess.wait_output_raw(1, &expected_ab(), T, "busy matrix A+B");
    wait_quiet(&sess, "busy matrix two-window quiet");
    let ws0 = inspect_workspace(&sess);
    let key_a = str_field(&array_field(&ws0, "windows")[0], "key").to_string();
    let key_b = str_field(&array_field(&ws0, "windows")[1], "key").to_string();
    let id_a = window_id_by_key(&ws0, &key_a);
    let id_b = window_id_by_key(&ws0, &key_b);
    let session = str_field(&ws0, "authority_session_id").to_string();
    let l0 = layout_gen(&ws0);
    let p0 = u64_field(&ws0, "presentation_seq");
    let g0 = u64_field(&ws0, "authority_state_generation");
    // Inspect scene/surface expose the same stable window identities.
    let scene0 = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    let scene_ids: Vec<u64> = array_field(&scene0, "layers")
        .iter()
        .filter_map(|layer| layer.field("window_id").and_then(JsonValue::as_u64))
        .collect();
    assert!(scene_ids.contains(&id_a) && scene_ids.contains(&id_b));
    let surface_a = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Surface {
            surface: pikes::core::control::parse_surface_ref(&key_a).expect("surface a"),
            explain: false,
        },
    });
    assert_eq!(u64_field(&surface_a, "window_id"), id_a);

    // 1. High-rate visible content updates (terminal printing): presentation
    // and authority state advance, layout_generation does not.
    for frame in 0..12u32 {
        let color = if frame % 2 == 0 {
            [0x11, 0x22, 0x33, 0xFF]
        } else {
            [0x44, 0x55, 0x66, 0xFF]
        };
        a.commit_solid(color, 320, 240, T)
            .expect("high-rate visible commit");
    }
    wait_quiet(&sess, "after high-rate visible content");
    let ws = inspect_workspace(&sess);
    assert_eq!(
        layout_gen(&ws),
        l0,
        "content updates must not advance layout"
    );
    assert!(u64_field(&ws, "presentation_seq") > p0);
    assert!(u64_field(&ws, "authority_state_generation") > g0);
    let action_b2 = move_action(id_b, 2);
    let validate = sess.control_cmd(&ControlCommand::Validate {
        action: action_b2,
        expected_layout_generation: Some(l0),
        expected_session_id: Some(session.clone()),
    });
    assert!(bool_field(&validate, "valid"));
    assert!(bool_field(&validate, "presentation_independent"));
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l0 + 1);
    assert_eq!(u64_field(&validate, "layout_generation"), l0);
    let apply1 = sess.control_cmd(&ControlCommand::Apply {
        action: action_b2,
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&apply1, "ok"),
        "busy conditional apply: {apply1:?}"
    );
    let txn1 = u64_field(&apply1, "txn");
    assert_eq!(u64_field(&apply1, "committed_layout_generation"), l0 + 1);
    wait_quiet(&sess, "after busy apply1");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l0 + 1);
    let rollback1 = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn1,
        expected_layout_generation: l0 + 1,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&rollback1, "ok"), "rollback1: {rollback1:?}");
    wait_quiet(&sess, "after busy rollback1");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l0 + 2);

    // 2. Video-like continuous visible animation on B: layout gen unchanged,
    // conditional layout action still succeeds.
    let l = layout_gen(&inspect_workspace(&sess));
    for frame in 0..12u32 {
        let color = if frame % 2 == 0 {
            [0x77, 0x88, 0x99, 0xFF]
        } else {
            [0xAA, 0xBB, 0xCC, 0xFF]
        };
        b.commit_solid(color, 320, 240, T)
            .expect("video-like visible commit");
    }
    wait_quiet(&sess, "after visible animation");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l);
    let action_b3 = move_action(id_b, 3);
    let apply2 = sess.control_cmd(&ControlCommand::Apply {
        action: action_b3,
        expected_layout_generation: l,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&apply2, "ok"),
        "video conditional apply: {apply2:?}"
    );
    let txn2 = u64_field(&apply2, "txn");
    wait_quiet(&sess, "after video apply");
    let rollback2 = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn2,
        expected_layout_generation: l + 1,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&rollback2, "ok"),
        "video rollback: {rollback2:?}"
    );
    wait_quiet(&sess, "after video rollback");
    let l = layout_gen(&inspect_workspace(&sess));

    // 3. Hidden-window animation: move non-focused A to ws2 (current focus B
    // preserved), animate A while hidden, then conditionally move B; nested
    // rollback restores both using layout-intent structural checks.
    let apply_hidden = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 2),
        expected_layout_generation: l,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_hidden, "ok"), "hide A: {apply_hidden:?}");
    let txn_hidden = u64_field(&apply_hidden, "txn");
    wait_quiet(&sess, "after hide A");
    let ws_hidden = inspect_workspace(&sess);
    assert_eq!(layout_gen(&ws_hidden), l + 1);
    assert_eq!(str_field(&ws_hidden, "focus"), key_b);
    assert!(!bool_field(window_by_key(&ws_hidden, &key_a), "visible"));
    let l_hidden = l + 1;
    for frame in 0..10u32 {
        let color = if frame % 2 == 0 {
            [0x12, 0x34, 0x56, 0xFF]
        } else {
            [0x65, 0x43, 0x21, 0xFF]
        };
        a.commit_solid(color, 320, 240, T)
            .expect("hidden animation commit");
    }
    wait_quiet(&sess, "after hidden animation");
    let ws_hidden = inspect_workspace(&sess);
    assert_eq!(layout_gen(&ws_hidden), l_hidden);
    assert_eq!(window_id_by_key(&ws_hidden, &key_a), id_a);
    let apply_b3 = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_b, 3),
        expected_layout_generation: l_hidden,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&apply_b3, "ok"),
        "hidden-anim apply: {apply_b3:?}"
    );
    let txn_b3 = u64_field(&apply_b3, "txn");
    wait_quiet(&sess, "after hidden-anim apply");
    let rb_b3 = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn_b3,
        expected_layout_generation: l_hidden + 1,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&rb_b3, "ok"), "hidden-anim rollback: {rb_b3:?}");
    wait_quiet(&sess, "after hidden-anim rollback");
    let l_after_rb = layout_gen(&inspect_workspace(&sess));
    assert_eq!(l_after_rb, l_hidden + 2);
    let rb_hidden = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn_hidden,
        expected_layout_generation: l_after_rb,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&rb_hidden, "ok"),
        "nested rollback after hidden animation: {rb_hidden:?}"
    );
    wait_quiet(&sess, "after nested rollback");
    let ws_restored = inspect_workspace(&sess);
    assert_eq!(str_field(&ws_restored, "focus"), key_b);
    assert!(bool_field(window_by_key(&ws_restored, &key_a), "visible"));

    // 4. Unmap/remap keeps the stable window id but advances layout gen.
    let l = layout_gen(&inspect_workspace(&sess));
    let unmap_seq = b.unmap().expect("unmap b");
    b.wait_callback(unmap_seq, T).expect("unmap callback");
    sess.wait_status(
        |s| s.get("wm_windows").is_some_and(|v| v == "1"),
        T,
        "b unmapped",
    );
    wait_quiet(&sess, "after unmap b");
    let l_unmapped = layout_gen(&inspect_workspace(&sess));
    assert!(l_unmapped > l, "unmap advances layout generation");
    b.remap_initial(T).expect("remap initial configure");
    b.commit_solid(COL_B, 320, 240, T).expect("remap commit");
    wait_quiet(&sess, "after remap b");
    let ws_remapped = inspect_workspace(&sess);
    assert_eq!(window_id_by_key(&ws_remapped, &key_b), id_b);
    assert!(layout_gen(&ws_remapped) > l_unmapped);

    // 5. Any relevant layout change invalidates a stale conditional request.
    let l = layout_gen(&ws_remapped);
    let apply_move = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_b, 2),
        expected_layout_generation: l,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_move, "ok"));
    let txn_move = u64_field(&apply_move, "txn");
    wait_quiet(&sess, "after layout change");
    let l_new = layout_gen(&inspect_workspace(&sess));
    assert!(l_new > l);
    let stale_apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 3),
        expected_layout_generation: l,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&stale_apply, "ok"));
    assert_eq!(str_field(&stale_apply, "error"), "stale_layout_generation");
    let stale_validate = sess.control_cmd(&ControlCommand::Validate {
        action: move_action(id_a, 3),
        expected_layout_generation: Some(l),
        expected_session_id: Some(session.clone()),
    });
    assert!(!bool_field(&stale_validate, "valid"));
    assert!(array_field(&stale_validate, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("stale_layout_generation")));
    let rb_move = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn_move,
        expected_layout_generation: l_new,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&rb_move, "ok"));
    wait_quiet(&sess, "after restoring layout");

    // 6. Destroyed/retired target ids are rejected and never reused.
    let ws_ready = inspect_workspace(&sess);
    let l_ready = layout_gen(&ws_ready);
    drop(b);
    sess.wait_status(
        |s| s.get("wm_windows").is_some_and(|v| v == "1"),
        T,
        "b destroyed",
    );
    wait_quiet(&sess, "after b destroyed");
    let l_destroyed = layout_gen(&inspect_workspace(&sess));
    assert!(l_destroyed > l_ready, "destroy advances layout generation");
    let gone_apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_b, 2),
        expected_layout_generation: l_destroyed,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&gone_apply, "ok"));
    assert_eq!(str_field(&gone_apply, "error"), "unknown_window");
    let gone_validate = sess.control_cmd(&ControlCommand::Validate {
        action: move_action(id_b, 2),
        expected_layout_generation: Some(l_destroyed),
        expected_session_id: Some(session.clone()),
    });
    assert!(!bool_field(&gone_validate, "valid"));
    assert!(array_field(&gone_validate, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("unknown_window")));
    let mut c = WmFixtureClient::connect(&sess.socket_path, true).expect("connect c");
    c.commit_solid(COL_A, 320, 240, T).expect("c commit");
    wait_quiet(&sess, "after new window");
    let ws_new = inspect_workspace(&sess);
    let key_c = str_field(array_field(&ws_new, "windows").last().unwrap(), "key").to_string();
    let id_c = window_id_by_key(&ws_new, &key_c);
    assert!(id_c > id_b, "window ids are monotonic and never reused");
    let reused_target = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_b, 2),
        expected_layout_generation: layout_gen(&ws_new),
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&reused_target, "ok"));
    assert_eq!(str_field(&reused_target, "error"), "unknown_window");
    sess.quit();
}

#[test]
fn control_plane_renderer_restart_preserves_layout_generation_and_rollback_pixels() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "renderer restart initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let expected_ab = expected_ab();
    sess.wait_output_raw(1, &expected_ab, T, "renderer restart A+B");
    wait_quiet(&sess, "renderer restart quiet");
    let ws0 = inspect_workspace(&sess);
    let key_b = str_field(&array_field(&ws0, "windows")[1], "key").to_string();
    let id_b = window_id_by_key(&ws0, &key_b);
    let session = str_field(&ws0, "authority_session_id").to_string();
    let l0 = layout_gen(&ws0);
    let p0 = u64_field(&ws0, "presentation_seq");
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "renderer restart recovery",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(recovered_epoch, &expected_ab, T, "restored output");
    let ws_recovered = inspect_workspace(&sess);
    assert_eq!(
        layout_gen(&ws_recovered),
        l0,
        "restart preserves layout gen"
    );
    assert_eq!(str_field(&ws_recovered, "authority_session_id"), session);
    assert!(u64_field(&ws_recovered, "presentation_seq") >= p0);
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_b, 2),
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply, "ok"), "post-restart apply: {apply:?}");
    let txn = u64_field(&apply, "txn");
    assert_eq!(u64_field(&apply, "committed_layout_generation"), l0 + 1);
    let expected_a = expected_single_a();
    wait_quiet(&sess, "post-restart apply quiet");
    sess.wait_output_raw(1, &expected_a, T, "post-restart single A");
    let rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: l0 + 1,
        expected_session_id: session,
    });
    assert!(
        bool_field(&rollback, "ok"),
        "post-restart rollback: {rollback:?}"
    );
    wait_quiet(&sess, "post-restart rollback quiet");
    sess.wait_output_raw(1, &expected_ab, T, "post-restart rollback A+B");
    sess.quit();
}

#[test]
fn control_plane_presentation_confirmation_a_b_a_supersession() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "a-b-a initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    sess.wait_output_raw(1, &expected_ab(), T, "a-b-a A+B");
    wait_quiet(&sess, "a-b-a two-window quiet");
    let ws = inspect_workspace(&sess);
    let key_a = str_field(&array_field(&ws, "windows")[0], "key").to_string();
    let key_b = str_field(&array_field(&ws, "windows")[1], "key").to_string();
    let id_a = window_id_by_key(&ws, &key_a);
    let id_b = window_id_by_key(&ws, &key_b);
    let session = str_field(&ws, "authority_session_id").to_string();
    let l0 = layout_gen(&ws);
    let caps = sess.control_cmd(&ControlCommand::Capabilities);
    let generation = caps.field("generation").expect("generation");
    assert_eq!(
        str_field(generation, "presentation_outcomes"),
        "presented_or_presentation_superseded"
    );
    assert_eq!(
        str_field(generation, "presentation_binding"),
        "acked_scene_generation_gte_commit_and_unchanged_layout_generation_and_session_else_superseded"
    );
    assert!(array_field(&caps, "constraints").iter().any(|c| c.as_str()
        == Some(
            "presented_confirmation_requires_unchanged_committed_layout_generation_and_session"
        )));
    let paused_epoch = pause_replacement_worker(&sess, &expected_ab(), "a-b-a paused worker");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l0);
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");

    // A: move B to workspace 2 (visible A only). Accepted, pending worker ack.
    let apply_a = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_b, 2),
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_a, "ok"), "apply A: {apply_a:?}");
    let txn_a = u64_field(&apply_a, "txn");
    let g_a = u64_field(&apply_a, "committed_layout_generation");
    assert_eq!(g_a, l0 + 1);
    let scene_a = u64_field(&apply_a, "scene_generation");
    assert!(!bool_field(&apply_a, "presented_verified"));
    assert_eq!(str_field(&apply_a, "confirmation_level"), "accepted");
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "paused worker must not process scene A");
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 1);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 0);

    // B: move A to workspace 2 (visible empty). Supersedes pending A.
    let apply_b = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 2),
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_b, "ok"), "apply B: {apply_b:?}");
    let txn_b = u64_field(&apply_b, "txn");
    let g_b = u64_field(&apply_b, "committed_layout_generation");
    assert_eq!(g_b, g_a + 1);
    let scene_b = u64_field(&apply_b, "scene_generation");
    assert!(scene_b > scene_a);
    let superseded_a = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presentation_superseded")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn_a)
        },
        "superseded A",
    );
    assert_eq!(
        str_field(&superseded_a, "outcome"),
        "presentation_superseded"
    );
    assert_eq!(str_field(&superseded_a, "action"), "layout.move_window");
    assert_eq!(u64_field(&superseded_a, "scene_generation"), scene_a);
    assert_eq!(u64_field(&superseded_a, "committed_layout_generation"), g_a);
    assert_eq!(u64_field(&superseded_a, "current_layout_generation"), g_b);
    assert_eq!(u64_field(&superseded_a, "layout_generation"), g_b);
    assert_eq!(str_field(&superseded_a, "session_id"), session);
    assert!(
        superseded_a.field("confirmation_level").is_none(),
        "superseded must not carry a confirmation level: {superseded_a:?}"
    );

    // A2: restore A's layout (move A back to workspace 1). Supersedes B.
    let apply_a2 = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 1),
        expected_layout_generation: g_b,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply_a2, "ok"), "apply A2: {apply_a2:?}");
    let txn_a2 = u64_field(&apply_a2, "txn");
    let g_a2 = u64_field(&apply_a2, "committed_layout_generation");
    assert_eq!(g_a2, g_b + 1);
    let scene_a2 = u64_field(&apply_a2, "scene_generation");
    assert!(scene_a2 > scene_b);
    let superseded_b = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presentation_superseded")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn_b)
        },
        "superseded B",
    );
    assert_eq!(
        str_field(&superseded_b, "outcome"),
        "presentation_superseded"
    );
    assert_eq!(u64_field(&superseded_b, "scene_generation"), scene_b);
    assert_eq!(u64_field(&superseded_b, "committed_layout_generation"), g_b);
    assert_eq!(u64_field(&superseded_b, "current_layout_generation"), g_a2);
    assert_eq!(u64_field(&superseded_b, "layout_generation"), g_a2);
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 1);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 2);
    let scene_before = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(str_field(&scene_before, "confirmation_level"), "accepted");
    assert!(!bool_field(&scene_before, "parent_acknowledged"));
    assert!(!bool_field(&scene_before, "parent_presentation_confirmed"));
    assert_eq!(u64_field(&scene_before, "scene_generation"), scene_a2);
    for event in array_field(&events_since(&sess, seq), "events") {
        let kind = event.field("kind").and_then(JsonValue::as_str);
        let txn = event.field("txn").and_then(JsonValue::as_u64);
        assert!(
            !(kind == Some("control_transaction_presented")
                && (txn == Some(txn_a) || txn == Some(txn_b))),
            "superseded transaction must never confirm: {event:?}"
        );
    }

    // Release the paused worker: only A2 (current layout generation) confirms.
    sess.release_fault();
    let presented_a2 = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn_a2)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= scene_a2)
        },
        "presented A2 after release",
    );
    assert_eq!(str_field(&presented_a2, "outcome"), "presented");
    assert_eq!(
        str_field(&presented_a2, "confirmation_level"),
        "worker_confirmed"
    );
    assert_eq!(u64_field(&presented_a2, "layout_generation"), g_a2);
    assert_eq!(str_field(&presented_a2, "session_id"), session);
    wait_quiet(&sess, "a-b-a post-release quiet");
    sess.wait_output_raw(
        paused_epoch,
        &expected_single_a(),
        T,
        "a-b-a final single A",
    );
    for event in array_field(&events_since(&sess, seq), "events") {
        let kind = event.field("kind").and_then(JsonValue::as_str);
        let txn = event.field("txn").and_then(JsonValue::as_u64);
        assert!(
            !(kind == Some("control_transaction_presented")
                && (txn == Some(txn_a) || txn == Some(txn_b))),
            "superseded transaction must never confirm after release: {event:?}"
        );
    }
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 0);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 2);
    assert_eq!(u64_field(&metrics, "control_presented"), 1);
    let ws_final = inspect_workspace(&sess);
    assert_eq!(layout_gen(&ws_final), g_a2);
    assert_eq!(u64_field(window_by_key(&ws_final, &key_a), "workspace"), 1);
    assert!(bool_field(window_by_key(&ws_final, &key_a), "visible"));
    assert_eq!(u64_field(window_by_key(&ws_final, &key_b), "workspace"), 2);
    assert!(!bool_field(window_by_key(&ws_final, &key_b), "visible"));
    let scene_after = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(
        str_field(&scene_after, "confirmation_level"),
        "worker_confirmed"
    );
    assert!(!bool_field(&scene_after, "physical_presentation_confirmed"));
    assert!(u64_field(&scene_after, "scene_acked_generation") >= scene_a2);

    // Stale preconditions for superseded layout generations fail explicitly.
    for stale_gen in [g_a, g_b] {
        let apply = sess.control_cmd(&ControlCommand::Apply {
            action: move_action(id_b, 3),
            expected_layout_generation: stale_gen,
            expected_session_id: session.clone(),
        });
        assert!(!bool_field(&apply, "ok"));
        assert_eq!(str_field(&apply, "error"), "stale_layout_generation");
        let validate = sess.control_cmd(&ControlCommand::Validate {
            action: move_action(id_b, 3),
            expected_layout_generation: Some(stale_gen),
            expected_session_id: Some(session.clone()),
        });
        assert!(!bool_field(&validate, "valid"));
        assert!(array_field(&validate, "validation_errors")
            .iter()
            .any(|c| c.as_str() == Some("stale_layout_generation")));
    }
    let stale_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn_a,
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&stale_rollback, "ok"));
    assert_eq!(
        str_field(&stale_rollback, "error"),
        "stale_layout_generation"
    );
    let superseded_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn: txn_b,
        expected_layout_generation: g_a2,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&superseded_rollback, "ok"));
    assert_eq!(
        str_field(&superseded_rollback, "error"),
        "transaction_superseded"
    );
    sess.quit();
}

#[test]
fn control_plane_presentation_confirmation_lock_before_presentation() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "lock-before-presentation initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let expected_a = expected_single_a();
    sess.wait_output_raw(1, &expected_a, T, "lock-before-presentation single A");
    wait_quiet(&sess, "lock-before-presentation single quiet");
    let ws = inspect_workspace(&sess);
    let key_a = str_field(&array_field(&ws, "windows")[0], "key").to_string();
    let id_a = window_id_by_key(&ws, &key_a);
    let session = str_field(&ws, "authority_session_id").to_string();
    let l0 = layout_gen(&ws);
    pause_replacement_worker(&sess, &expected_a, "lock-before-presentation paused worker");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l0);
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 2),
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply, "ok"), "pre-lock apply: {apply:?}");
    let txn = u64_field(&apply, "txn");
    let g_a = u64_field(&apply, "committed_layout_generation");
    assert_eq!(g_a, l0 + 1);
    let scene_a = u64_field(&apply, "scene_generation");
    assert!(!bool_field(&apply, "presented_verified"));
    assert_eq!(str_field(&apply, "confirmation_level"), "accepted");
    let marker = sess.wait_fault_marker(T);
    assert!(
        marker.exists(),
        "pending scene must not be processed pre-lock"
    );

    // Lock engages before the pending transaction is presented.
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("locked").is_some_and(|v| v == "1")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "lock-before-presentation locked",
    );
    let superseded = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presentation_superseded")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
        },
        "pre-lock transaction superseded",
    );
    assert_eq!(str_field(&superseded, "outcome"), "presentation_superseded");
    assert_eq!(u64_field(&superseded, "scene_generation"), scene_a);
    assert_eq!(u64_field(&superseded, "committed_layout_generation"), g_a);
    assert_eq!(u64_field(&superseded, "current_layout_generation"), g_a + 1);
    assert_eq!(u64_field(&superseded, "layout_generation"), g_a + 1);
    assert!(superseded.field("confirmation_level").is_none());
    let locked_ws = inspect_workspace(&sess);
    let l_locked = layout_gen(&locked_ws);
    assert!(l_locked > g_a, "lock advances layout generation");
    let policies = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Policies,
    });
    assert!(bool_field(&policies, "locked"));
    let during_lock = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 1),
        expected_layout_generation: l_locked,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&during_lock, "ok"));
    assert_eq!(str_field(&during_lock, "error"), "locked");
    let during_lock_validate = sess.control_cmd(&ControlCommand::Validate {
        action: move_action(id_a, 1),
        expected_layout_generation: Some(g_a),
        expected_session_id: Some(session.clone()),
    });
    assert!(!bool_field(&during_lock_validate, "valid"));
    let lock_errors = array_field(&during_lock_validate, "validation_errors");
    assert!(lock_errors.iter().any(|c| c.as_str() == Some("locked")));
    assert!(lock_errors
        .iter()
        .any(|c| c.as_str() == Some("stale_layout_generation")));
    for event in array_field(&events_since(&sess, seq), "events") {
        assert!(
            !(event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)),
            "pre-lock transaction must not confirm during lock: {event:?}"
        );
    }

    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "lock-before-presentation unlocked",
    );
    wait_quiet(&sess, "lock-before-presentation post-unlock quiet");
    let unlocked_ws = inspect_workspace(&sess);
    let l_unlocked = layout_gen(&unlocked_ws);
    assert!(l_unlocked > l_locked, "unlock advances layout generation");
    assert!(l_unlocked > g_a);
    let stale_apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 1),
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&stale_apply, "ok"));
    assert_eq!(str_field(&stale_apply, "error"), "stale_layout_generation");
    let stale_rollback = sess.control_cmd(&ControlCommand::Rollback {
        txn,
        expected_layout_generation: g_a,
        expected_session_id: session.clone(),
    });
    assert!(!bool_field(&stale_rollback, "ok"));
    assert_eq!(
        str_field(&stale_rollback, "error"),
        "stale_layout_generation"
    );
    for event in array_field(&events_since(&sess, seq), "events") {
        assert!(
            !(event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)),
            "pre-lock transaction must not confirm after unlock: {event:?}"
        );
    }
    // A fresh post-unlock transaction still confirms normally.
    let apply_post = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 1),
        expected_layout_generation: l_unlocked,
        expected_session_id: session.clone(),
    });
    assert!(
        bool_field(&apply_post, "ok"),
        "post-unlock apply: {apply_post:?}"
    );
    let post_txn = u64_field(&apply_post, "txn");
    let post_scene = u64_field(&apply_post, "scene_generation");
    let presented = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(post_txn)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= post_scene)
        },
        "post-unlock presented transaction",
    );
    assert_eq!(
        str_field(&presented, "confirmation_level"),
        "worker_confirmed"
    );
    wait_quiet(&sess, "lock-before-presentation final quiet");
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 0);
    assert!(u64_field(&metrics, "control_presentation_superseded") >= 1);
    assert!(u64_field(&metrics, "control_presented") >= 1);
    for event in array_field(&events_since(&sess, seq), "events") {
        assert!(
            !(event.field("kind").and_then(JsonValue::as_str)
                == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)),
            "pre-lock transaction must never confirm: {event:?}"
        );
    }
    let final_ws = inspect_workspace(&sess);
    assert_eq!(layout_gen(&final_ws), l_unlocked + 1);
    assert_eq!(u64_field(window_by_key(&final_ws, &key_a), "workspace"), 1);
    assert!(bool_field(window_by_key(&final_ws, &key_a), "visible"));
    sess.wait_output_raw(1, &expected_a, T, "post-unlock visible A");
    sess.quit();
}

#[test]
fn control_plane_pending_presentation_survives_renderer_restart() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "pending-restart initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let expected_a = expected_single_a();
    sess.wait_output_raw(1, &expected_a, T, "pending-restart single A");
    wait_quiet(&sess, "pending-restart single quiet");
    let ws = inspect_workspace(&sess);
    let key_a = str_field(&array_field(&ws, "windows")[0], "key").to_string();
    let id_a = window_id_by_key(&ws, &key_a);
    let session = str_field(&ws, "authority_session_id").to_string();
    let l0 = layout_gen(&ws);
    let paused_epoch =
        pause_replacement_worker(&sess, &expected_a, "pending-restart paused worker");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l0);
    let seq = u64_field(&events_since(&sess, 0), "newest_sequence");
    let apply = sess.control_cmd(&ControlCommand::Apply {
        action: move_action(id_a, 2),
        expected_layout_generation: l0,
        expected_session_id: session.clone(),
    });
    assert!(bool_field(&apply, "ok"), "pending-restart apply: {apply:?}");
    let txn = u64_field(&apply, "txn");
    let g_a = u64_field(&apply, "committed_layout_generation");
    assert_eq!(g_a, l0 + 1);
    let scene_a = u64_field(&apply, "scene_generation");
    assert!(!bool_field(&apply, "presented_verified"));
    let marker = sess.wait_fault_marker(T);
    assert!(marker.exists(), "paused worker must not ack pending scene");
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 1);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 0);
    assert!(!bool_field(&events_since(&sess, seq), "resync_required"));

    // Kill the paused worker: renderer restart/recovery must not advance layout
    // generation or expire the pending presentation; the replacement worker's
    // covering restoration ack promotes the same transaction.
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > paused_epoch)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "pending-restart replacement worker",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    assert!(recovered_epoch > paused_epoch);
    let presented = wait_event(
        &sess,
        seq,
        |event| {
            event.field("kind").and_then(JsonValue::as_str) == Some("control_transaction_presented")
                && event.field("txn").and_then(JsonValue::as_u64) == Some(txn)
                && event
                    .field("acked_scene_generation")
                    .and_then(JsonValue::as_u64)
                    .is_some_and(|acked| acked >= scene_a)
        },
        "presented across renderer restart",
    );
    assert_eq!(str_field(&presented, "outcome"), "presented");
    assert_eq!(
        str_field(&presented, "confirmation_level"),
        "worker_confirmed"
    );
    assert_eq!(u64_field(&presented, "layout_generation"), g_a);
    assert_eq!(str_field(&presented, "session_id"), session);
    wait_quiet(&sess, "pending-restart recovered quiet");
    let ws_after = inspect_workspace(&sess);
    assert_eq!(layout_gen(&ws_after), g_a, "restart preserves layout gen");
    assert_eq!(str_field(&ws_after, "authority_session_id"), session);
    assert_eq!(u64_field(window_by_key(&ws_after, &key_a), "workspace"), 2);
    assert!(!bool_field(window_by_key(&ws_after, &key_a), "visible"));
    let metrics = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Metrics,
    });
    assert_eq!(u64_field(&metrics, "control_pending_presentations"), 0);
    assert_eq!(u64_field(&metrics, "control_presentation_superseded"), 0);
    assert_eq!(u64_field(&metrics, "control_presented"), 1);
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    assert_eq!(str_field(&scene, "confirmation_level"), "worker_confirmed");
    assert!(!bool_field(&scene, "physical_presentation_confirmed"));
    sess.quit();
}

#[test]
fn control_plane_shared_commands_ten_workspaces_float_fullscreen_focus_close() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "shared commands initial quiet");
    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_app_id("pikes.alpha");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_app_id("pikes.beta");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let expected_ab = expected_ab();
    sess.wait_output_raw(1, &expected_ab, T, "A+B tiled");
    wait_quiet(&sess, "shared commands two-window quiet");
    let ws = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws, "workspace"), 1);
    assert_eq!(u64_field(&ws, "workspace_count"), 10);
    let windows = array_field(&ws, "windows");
    assert_eq!(windows.len(), 2);
    let key_a = str_field(&windows[0], "key").to_string();
    let key_b = str_field(&windows[1], "key").to_string();
    let id_a = u64_field(&windows[0], "window_id");
    let id_b = u64_field(&windows[1], "window_id");
    for window in windows {
        assert!(!bool_field(window, "floating"));
        assert!(!bool_field(window, "fullscreen"));
    }
    let session = str_field(&ws, "authority_session_id").to_string();
    let mut l = layout_gen(&ws);
    let expected_b_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);

    // --- Move explicit window to workspace 10 with validate/apply/rollback ---
    let move_b = ControlAction::MoveWindow {
        window_id: id_b,
        target_workspace: 10,
        follow: false,
    };
    let validate = validate_action(&sess, move_b, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate workspace 10: {validate:?}"
    );
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l + 1);
    let delta = validate.field("delta").expect("move delta");
    assert_eq!(u64_field(delta, "to_workspace"), 10);
    assert_eq!(str_field(delta, "moved_window"), key_b);
    let apply = apply_action(&sess, move_b, l, &session);
    assert!(bool_field(&apply, "ok"), "apply workspace 10: {apply:?}");
    let txn_move = u64_field(&apply, "txn");
    assert_eq!(str_field(&apply, "status"), "committed");
    assert_eq!(u64_field(&apply, "committed_layout_generation"), l + 1);
    l += 1;
    wait_quiet(&sess, "quiet after move to workspace 10");
    sess.wait_output_raw(1, &expected_single_a(), T, "A alone after move to ws10");

    // --- Workspace switch to 10 with B restored, then rollback ---
    let switch_10 = ControlAction::SwitchWorkspace {
        target_workspace: 10,
    };
    let validate = validate_action(&sess, switch_10, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate switch 10: {validate:?}"
    );
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l + 1);
    let apply = apply_action(&sess, switch_10, l, &session);
    assert!(bool_field(&apply, "ok"), "apply switch 10: {apply:?}");
    let txn_switch = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after workspace switch 10");
    let ws10 = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws10, "workspace"), 10);
    assert_eq!(str_field(&ws10, "focus"), key_b);
    assert!(bool_field(window_by_key(&ws10, &key_b), "visible"));
    assert!(!bool_field(window_by_key(&ws10, &key_a), "visible"));
    sess.wait_output_raw(1, &expected_b_full, T, "B shows on workspace 10");
    let rb = rollback_action(&sess, txn_switch, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback switch 10: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after switch rollback");
    let ws_back = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws_back, "workspace"), 1);
    assert_eq!(str_field(&ws_back, "focus"), key_a);
    sess.wait_output_raw(1, &expected_single_a(), T, "A after switch rollback");
    let rb = rollback_action(&sess, txn_move, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback move ws10: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after move rollback");
    sess.wait_output_raw(1, &expected_ab, T, "A+B after move rollback");

    // --- Toggle floating A: deterministic rect, stacking, configure, rollback ---
    let float_a = ControlAction::ToggleFloat { window_id: id_a };
    let validate = validate_action(&sess, float_a, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate float A: {validate:?}"
    );
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l + 1);
    let apply = apply_action(&sess, float_a, l, &session);
    assert!(bool_field(&apply, "ok"), "apply float A: {apply:?}");
    assert!(bool_field(&apply, "reversible"));
    let txn_float = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after float A");
    let expected_float_a = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 320,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 53,
            y: 40,
            tile_w: 213,
            tile_h: 160,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
    ]);
    sess.wait_output_raw(1, &expected_float_a, T, "floating A over tiled B");
    a.wait_toplevel_configure(213, 160, false, T)
        .expect("floating A configure");
    b.wait_toplevel_configure(320, 240, true, T)
        .expect("tiled B full configure");
    let ws_float = inspect_workspace(&sess);
    let fa = window_by_key(&ws_float, &key_a);
    assert!(bool_field(fa, "floating"));
    assert!(!bool_field(fa, "fullscreen"));
    assert_eq!(u64_field(fa, "x"), 53);
    assert_eq!(u64_field(fa, "y"), 40);
    assert_eq!(u64_field(fa, "width"), 213);
    assert_eq!(u64_field(fa, "height"), 160);
    let fb = window_by_key(&ws_float, &key_b);
    assert_eq!(u64_field(fb, "width"), 320);
    let rb = rollback_action(&sess, txn_float, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback float A: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after float rollback");
    sess.wait_output_raw(1, &expected_ab, T, "A+B after float rollback");
    let ws_restored = inspect_workspace(&sess);
    assert!(!bool_field(window_by_key(&ws_restored, &key_a), "floating"));
    assert_eq!(u64_field(window_by_key(&ws_restored, &key_a), "width"), 160);

    // --- Toggle fullscreen B, worker recovery preserves geometry/focus/pixels ---
    let full_b = ControlAction::ToggleFullscreen { window_id: id_b };
    let validate = validate_action(&sess, full_b, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate fullscreen B: {validate:?}"
    );
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l + 1);
    let apply = apply_action(&sess, full_b, l, &session);
    assert!(bool_field(&apply, "ok"), "apply fullscreen B: {apply:?}");
    let txn_full = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after fullscreen B");
    sess.wait_output_raw(1, &expected_b_full, T, "fullscreen B covers output");
    b.wait_toplevel_configure(320, 240, true, T)
        .expect("fullscreen B configure");
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("tiled A keeps its dwindle tile behind fullscreen B");
    let ws_full = inspect_workspace(&sess);
    assert!(bool_field(window_by_key(&ws_full, &key_b), "fullscreen"));
    assert_eq!(u64_field(window_by_key(&ws_full, &key_b), "width"), 320);
    assert_eq!(u64_field(window_by_key(&ws_full, &key_b), "height"), 240);
    assert_eq!(u64_field(window_by_key(&ws_full, &key_a), "width"), 160);
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery with fullscreen",
    );
    let recovered_epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(
        recovered_epoch,
        &expected_b_full,
        T,
        "recovered fullscreen B",
    );
    wait_quiet(&sess, "quiet after fullscreen recovery");
    let ws_recovered = inspect_workspace(&sess);
    assert_eq!(layout_gen(&ws_recovered), l);
    assert!(bool_field(
        window_by_key(&ws_recovered, &key_b),
        "fullscreen"
    ));
    assert_eq!(str_field(&ws_recovered, "focus"), key_b);
    let rb = rollback_action(&sess, txn_full, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback fullscreen B: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after fullscreen rollback");
    sess.wait_output_raw(1, &expected_ab, T, "A+B after fullscreen rollback");
    assert!(!bool_field(
        window_by_key(&inspect_workspace(&sess), &key_b),
        "fullscreen"
    ));

    // --- Directional focus from explicit focused window; stale source rejects ---
    let focus_left = ControlAction::FocusDirection {
        window_id: id_b,
        direction: pikes::core::wm::Direction::Left,
    };
    let validate = validate_action(&sess, focus_left, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate focus left: {validate:?}"
    );
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l + 1);
    let apply = apply_action(&sess, focus_left, l, &session);
    assert!(bool_field(&apply, "ok"), "apply focus left: {apply:?}");
    let txn_focus = u64_field(&apply, "txn");
    l += 1;
    a.wait_toplevel_configure(160, 240, true, T)
        .expect("focused A configure");
    b.wait_toplevel_configure(160, 240, false, T)
        .expect("unfocused B configure");
    let wrong_source = validate_action(&sess, focus_left, l, &session);
    assert!(!bool_field(&wrong_source, "valid"));
    assert!(array_field(&wrong_source, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("not_focused")));
    let wrong_apply = apply_action(&sess, focus_left, l, &session);
    assert!(!bool_field(&wrong_apply, "ok"));
    assert_eq!(str_field(&wrong_apply, "error"), "not_focused");
    let rb = rollback_action(&sess, txn_focus, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback focus: {rb:?}");
    l += 1;
    b.wait_toplevel_configure(160, 240, true, T)
        .expect("restored focused B configure");
    a.wait_toplevel_configure(160, 240, false, T)
        .expect("restored unfocused A configure");

    // --- Directional swap of explicit window and rollback ---
    let swap_left = ControlAction::SwapWindow {
        window_id: id_b,
        direction: pikes::core::wm::Direction::Left,
    };
    let validate = validate_action(&sess, swap_left, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate swap: {validate:?}"
    );
    let apply = apply_action(&sess, swap_left, l, &session);
    assert!(bool_field(&apply, "ok"), "apply swap: {apply:?}");
    let txn_swap = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after swap");
    let expected_ba = expected_solid_scene(&[
        SolidLayer {
            x: 0,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_B,
        },
        SolidLayer {
            x: 160,
            y: 0,
            tile_w: 160,
            tile_h: 240,
            src_w: 320,
            src_h: 240,
            color: COL_A,
        },
    ]);
    sess.wait_output_raw(1, &expected_ba, T, "swapped B left");
    let ws_swap = inspect_workspace(&sess);
    let ws1 = array_field(&ws_swap, "workspaces")
        .iter()
        .find(|entry| u64_field(entry, "id") == 1)
        .expect("workspace 1");
    let order: Vec<&str> = array_field(ws1, "order")
        .iter()
        .filter_map(JsonValue::as_str)
        .collect();
    assert_eq!(order, vec![key_b.as_str(), key_a.as_str()]);
    let rb = rollback_action(&sess, txn_swap, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback swap: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after swap rollback");
    sess.wait_output_raw(1, &expected_ab, T, "A+B after swap rollback");

    // --- Focus explicit window on another workspace and rollback ---
    let move_a = ControlAction::MoveWindow {
        window_id: id_a,
        target_workspace: 10,
        follow: false,
    };
    let apply = apply_action(&sess, move_a, l, &session);
    assert!(bool_field(&apply, "ok"), "move A to ws10: {apply:?}");
    let txn_move_a = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after moving A hidden");
    let focus_a = ControlAction::FocusWindow { window_id: id_a };
    let validate = validate_action(&sess, focus_a, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate focus window: {validate:?}"
    );
    let apply = apply_action(&sess, focus_a, l, &session);
    assert!(bool_field(&apply, "ok"), "apply focus window: {apply:?}");
    let txn_focus_window = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after focus hidden window");
    sess.wait_output_raw(1, &expected_single_a(), T, "focus switches to ws10 A");
    let ws_focus = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws_focus, "workspace"), 10);
    assert_eq!(str_field(&ws_focus, "focus"), key_a);
    let rb = rollback_action(&sess, txn_focus_window, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback focus window: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after focus window rollback");
    let ws_after_focus = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws_after_focus, "workspace"), 1);
    assert_eq!(str_field(&ws_after_focus, "focus"), key_b);
    sess.wait_output_raw(1, &expected_b_full, T, "B visible after focus rollback");
    let rb = rollback_action(&sess, txn_move_a, l, &session);
    assert!(bool_field(&rb, "ok"), "rollback move A: {rb:?}");
    l += 1;
    wait_quiet(&sess, "quiet after move A rollback");
    sess.wait_output_raw(1, &expected_ab, T, "A+B after move A rollback");

    // --- Close: accepted request only, irreversible rollback, honest state ---
    let scene_before = expected_scene_fields(&sess);
    let close_b = ControlAction::CloseWindow { window_id: id_b };
    let validate = validate_action(&sess, close_b, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "validate close: {validate:?}"
    );
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l);
    assert_eq!(
        u64_field(&validate, "predicted_scene_generation"),
        scene_before
    );
    let apply = apply_action(&sess, close_b, l, &session);
    assert!(bool_field(&apply, "ok"), "apply close: {apply:?}");
    assert_eq!(str_field(&apply, "status"), "close_requested");
    assert!(!bool_field(&apply, "reversible"));
    assert_eq!(u64_field(&apply, "committed_layout_generation"), l);
    assert_eq!(u64_field(&apply, "scene_generation"), scene_before);
    let txn_close = u64_field(&apply, "txn");
    b.wait_close(T).expect("B receives xdg_toplevel.close");
    assert_eq!(b.close_count(), 1);
    let ws_closed = inspect_workspace(&sess);
    assert_eq!(u64_field(&ws_closed, "workspace_count"), 10);
    assert_eq!(array_field(&ws_closed, "windows").len(), 2);
    sess.wait_output_raw(1, &expected_ab, T, "ignored close leaves scene unchanged");
    let rb = rollback_action(&sess, txn_close, l, &session);
    assert!(!bool_field(&rb, "ok"));
    assert_eq!(str_field(&rb, "error"), "irreversible_transaction");
    wait_quiet(&sess, "quiet after rejected close rollback");

    // Client honoring close: A is closed then destroys/unmaps; layout updates.
    let close_a = ControlAction::CloseWindow { window_id: id_a };
    let apply = apply_action(&sess, close_a, l, &session);
    assert!(bool_field(&apply, "ok"), "apply close A: {apply:?}");
    a.wait_close(T).expect("A receives xdg_toplevel.close");
    a.destroy_surface().expect("A destroys toplevel");
    wait_quiet(&sess, "quiet after A destroy");
    sess.wait_output_raw(1, &expected_b_full, T, "B fills output after A gone");
    let deadline = Instant::now() + T;
    loop {
        let ws_removed = inspect_workspace(&sess);
        if array_field(&ws_removed, "windows").len() == 1 {
            assert_eq!(
                u64_field(&array_field(&ws_removed, "windows")[0], "window_id"),
                id_b
            );
            break;
        }
        assert!(Instant::now() < deadline, "A was not removed after destroy");
        thread::sleep(Duration::from_millis(2));
    }
    l = layout_gen(&inspect_workspace(&sess));
    let gone = apply_action(&sess, move_a, l, &session);
    assert!(!bool_field(&gone, "ok"));
    assert_eq!(str_field(&gone, "error"), "unknown_window");

    // --- Locked session rejects new commands on validate/apply/rollback ---
    let mut lock =
        LockFixtureClient::connect(&sess.lock_socket_path, true).expect("lock fixture client");
    lock.lock_and_commit(LOCK_COL, 320, 240, T)
        .expect("lock and commit");
    lock.wait_locked(T).expect("locked event");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "locked")
                && s.get("lock_outputs_secure_verified")
                    .is_some_and(|v| v == "1")
        },
        T,
        "locked verified",
    );
    let locked_ws = inspect_workspace(&sess);
    let l_locked = layout_gen(&locked_ws);
    let locked_session = str_field(&locked_ws, "authority_session_id").to_string();
    let locked_float = ControlAction::ToggleFloat { window_id: id_b };
    let locked_validate = validate_action(&sess, locked_float, l_locked, &locked_session);
    assert!(!bool_field(&locked_validate, "valid"));
    assert!(array_field(&locked_validate, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("locked")));
    let locked_apply = apply_action(&sess, locked_float, l_locked, &locked_session);
    assert!(!bool_field(&locked_apply, "ok"));
    assert_eq!(str_field(&locked_apply, "error"), "locked");
    let locked_rollback = rollback_action(&sess, txn_move, l_locked, &locked_session);
    assert!(!bool_field(&locked_rollback, "ok"));
    assert_eq!(str_field(&locked_rollback, "error"), "locked");
    lock.unlock_and_destroy().expect("unlock");
    sess.wait_status(
        |s| {
            s.get("lock_phase").is_some_and(|v| v == "unlocked")
                && s.get("locked").is_some_and(|v| v == "0")
        },
        T,
        "unlocked",
    );
    wait_quiet(&sess, "quiet after unlock");
    let after_unlock = inspect_workspace(&sess);
    assert_eq!(array_field(&after_unlock, "windows").len(), 1);
    assert!(!bool_field(
        window_by_key(&after_unlock, &key_b),
        "floating"
    ));
    sess.quit();
}

#[test]
fn control_plane_follow_move_and_fullscreen_focus_invariant() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    wait_quiet(&sess, "follow/invariant initial quiet");
    let policies = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Policies,
    });
    assert_eq!(str_field(&policies, "bindings_mode"), "default");
    assert!(bool_field(&policies, "bindings_defaults_active"));
    assert_eq!(u64_field(&policies, "bindings_generation"), 0);

    let mut a = WmFixtureClient::connect(&sess.socket_path, true).expect("connect a");
    a.set_app_id("pikes.alpha");
    a.commit_solid(COL_A, 320, 240, T).expect("a commit");
    let mut b = WmFixtureClient::connect(&sess.socket_path, true).expect("connect b");
    b.set_app_id("pikes.beta");
    b.commit_solid(COL_B, 320, 240, T).expect("b commit");
    let expected_ab = expected_ab();
    sess.wait_output_raw(1, &expected_ab, T, "a+b tiled");
    wait_quiet(&sess, "a+b quiet");
    let ws = inspect_workspace(&sess);
    let session = str_field(&ws, "authority_session_id").to_string();
    let key_a = str_field(&array_field(&ws, "windows")[0], "key").to_string();
    let key_b = str_field(&array_field(&ws, "windows")[1], "key").to_string();
    let id_a = window_id_by_key(&ws, &key_a);
    let id_b = window_id_by_key(&ws, &key_b);
    let mut l = layout_gen(&ws);

    // follow=true switches active workspace atomically with the move: one
    // scene transaction/generation bump and one composed frame.
    let scene_before_follow = expected_scene_fields(&sess);
    let (hdr_before_follow, _) = sess.read_output().expect("pre-follow output");
    let follow = move_action_follow(id_b, 2, true);
    let validate = validate_action(&sess, follow, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "follow validate: {validate:?}"
    );
    let delta = validate.field("delta").expect("follow delta");
    assert_eq!(u64_field(delta, "current_workspace_before"), 1);
    assert_eq!(u64_field(delta, "current_workspace_after"), 2);
    assert_eq!(str_field(delta, "focus_after"), key_b);
    assert_eq!(u64_field(&validate, "predicted_layout_generation"), l + 1);
    let apply = apply_action(&sess, follow, l, &session);
    assert!(bool_field(&apply, "ok"), "follow apply: {apply:?}");
    assert_eq!(
        u64_field(&apply, "scene_generation"),
        scene_before_follow + 1,
        "follow move must be one scene transaction"
    );
    let txn_follow = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after follow move");
    assert_eq!(expected_scene_fields(&sess), scene_before_follow + 1);
    let (hdr_after_follow, _) = sess.read_output().expect("post-follow output");
    assert_eq!(
        hdr_after_follow.seq,
        hdr_before_follow.seq + 1,
        "follow move must publish exactly one frame with no intermediate frame"
    );
    let moved = inspect_workspace(&sess);
    assert_eq!(u64_field(&moved, "workspace"), 2);
    assert_eq!(str_field(&moved, "focus"), key_b);
    assert!(!bool_field(window_by_key(&moved, &key_a), "visible"));
    assert!(bool_field(window_by_key(&moved, &key_b), "visible"));
    let expected_b_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_B,
    }]);
    sess.wait_output_raw(1, &expected_b_full, T, "follow moved B full");
    // Worker recovery after the follow move preserves workspace/focus/pixels
    // without advancing layout generation.
    let connections = sess.status()["active_connection_ids"].clone();
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
                && s.get("pending_callbacks").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery after follow move",
    );
    assert_eq!(recovered["active_connection_ids"], connections);
    assert_eq!(recovered["workspace"], "2");
    assert_eq!(recovered["wm_focus"], key_b);
    let epoch: u64 = recovered["epoch"].parse().expect("epoch");
    sess.wait_output_raw(epoch, &expected_b_full, T, "recovered follow B full");
    wait_quiet(&sess, "quiet after follow recovery");
    let after_recovery = inspect_workspace(&sess);
    assert_eq!(layout_gen(&after_recovery), l);
    assert_eq!(u64_field(&after_recovery, "workspace"), 2);
    assert_eq!(str_field(&after_recovery, "focus"), key_b);
    let rollback = rollback_action(&sess, txn_follow, l, &session);
    assert!(bool_field(&rollback, "ok"), "follow rollback: {rollback:?}");
    l += 1;
    wait_quiet(&sess, "quiet after follow rollback");
    let restored = inspect_workspace(&sess);
    assert_eq!(u64_field(&restored, "workspace"), 1);
    assert_eq!(str_field(&restored, "focus"), key_b);
    assert!(bool_field(window_by_key(&restored, &key_a), "visible"));
    sess.wait_output_raw(1, &expected_ab, T, "rollback restored A+B");

    // follow=false keeps the active workspace and deterministic focus fallback.
    let silent = move_action_follow(id_b, 2, false);
    let apply = apply_action(&sess, silent, l, &session);
    assert!(bool_field(&apply, "ok"), "silent move: {apply:?}");
    let txn_silent = u64_field(&apply, "txn");
    l += 1;
    wait_quiet(&sess, "quiet after no-follow move");
    let stay = inspect_workspace(&sess);
    assert_eq!(u64_field(&stay, "workspace"), 1);
    assert_eq!(str_field(&stay, "focus"), key_a);
    assert!(bool_field(window_by_key(&stay, &key_a), "visible"));
    assert!(!bool_field(window_by_key(&stay, &key_b), "visible"));
    let rollback = rollback_action(&sess, txn_silent, l, &session);
    assert!(bool_field(&rollback, "ok"), "silent rollback: {rollback:?}");
    l += 1;
    wait_quiet(&sess, "quiet after silent rollback");

    // Explicit fullscreen A while B is focused moves focus to the visible
    // fullscreen window; API focus/direction with no candidate is rejected.
    let full_a = ControlAction::ToggleFullscreen { window_id: id_a };
    let validate = validate_action(&sess, full_a, l, &session);
    assert!(
        bool_field(&validate, "valid"),
        "fullscreen A validate: {validate:?}"
    );
    let delta = validate.field("delta").expect("fullscreen delta");
    assert_eq!(str_field(delta, "focus_before"), key_b);
    assert_eq!(str_field(delta, "focus_after"), key_a);
    let apply = apply_action(&sess, full_a, l, &session);
    assert!(bool_field(&apply, "ok"), "fullscreen A apply: {apply:?}");
    l += 1;
    wait_quiet(&sess, "quiet after fullscreen A");
    let full = inspect_workspace(&sess);
    assert_eq!(str_field(&full, "focus"), key_a);
    assert!(bool_field(window_by_key(&full, &key_a), "fullscreen"));
    let expected_a_full = expected_solid_scene(&[SolidLayer {
        x: 0,
        y: 0,
        tile_w: 320,
        tile_h: 240,
        src_w: 320,
        src_h: 240,
        color: COL_A,
    }]);
    sess.wait_output_raw(1, &expected_a_full, T, "fullscreen A covers output");
    let direction = ControlAction::FocusDirection {
        window_id: id_a,
        direction: pikes::core::wm::Direction::Left,
    };
    let validate_dir = validate_action(&sess, direction, l, &session);
    assert!(!bool_field(&validate_dir, "valid"));
    assert!(array_field(&validate_dir, "validation_errors")
        .iter()
        .any(|code| code.as_str() == Some("no_target")));
    // Explicit focus.window targeting obscured B takes over fullscreen: it
    // validates as one atomic layout transaction, clears A and transfers
    // fullscreen to B.
    let focus_b = ControlAction::FocusWindow { window_id: id_b };
    let validate_b = validate_action(&sess, focus_b, l, &session);
    assert!(
        bool_field(&validate_b, "valid"),
        "focus B takeover validate: {validate_b:?}"
    );
    assert_eq!(u64_field(&validate_b, "predicted_layout_generation"), l + 1);
    let delta = validate_b.field("delta").expect("takeover delta");
    assert_eq!(str_field(delta, "focus_before"), key_a);
    assert_eq!(str_field(delta, "focus_after"), key_b);
    let apply_b = apply_action(&sess, focus_b, l, &session);
    assert!(
        bool_field(&apply_b, "ok"),
        "focus B takeover apply: {apply_b:?}"
    );
    let txn_takeover = u64_field(&apply_b, "txn");
    assert_eq!(u64_field(&apply_b, "committed_layout_generation"), l + 1);
    l += 1;
    wait_quiet(&sess, "quiet after focus takeover");
    let taken = inspect_workspace(&sess);
    assert_eq!(str_field(&taken, "focus"), key_b);
    assert!(!bool_field(window_by_key(&taken, &key_a), "fullscreen"));
    assert!(bool_field(window_by_key(&taken, &key_b), "fullscreen"));
    assert!(bool_field(window_by_key(&taken, &key_a), "visible"));
    assert!(bool_field(window_by_key(&taken, &key_b), "visible"));
    assert_eq!(layout_gen(&taken), l);
    sess.wait_output_raw(1, &expected_b_full, T, "takeover fullscreens B");
    let b_keys = b.key_events().len();
    let press = sess.ctl(&format!("synthetic-key {KEY_X} pressed"));
    assert!(press.starts_with("ok"), "key press after takeover: {press}");
    let release = sess.ctl(&format!("synthetic-key {KEY_X} released"));
    assert!(
        release.starts_with("ok"),
        "key release after takeover: {release}"
    );
    b.wait_key_count(b_keys + 2, T)
        .expect("takeover focuses input on B");
    // Worker kill/restore preserves the takeover result without advancing the
    // layout generation; rollback then restores fullscreen A exactly.
    let epoch_before = sess.epoch();
    sess.kill_worker(Signal::KILL);
    let recovered = sess.wait_status(
        |s| {
            s.get("phase").is_some_and(|v| v == "running")
                && s.get("epoch")
                    .and_then(|v| v.parse::<u64>().ok())
                    .is_some_and(|v| v > epoch_before)
                && s.get("restoring").is_some_and(|v| v == "0")
                && s.get("in_flight").is_some_and(|v| v == "0")
        },
        T,
        "worker recovery after takeover",
    );
    assert_eq!(recovered["wm_focus"], key_b);
    wait_quiet(&sess, "quiet after takeover recovery");
    assert_eq!(layout_gen(&inspect_workspace(&sess)), l);
    sess.wait_output_raw(1, &expected_b_full, T, "takeover result restored");
    let rollback = rollback_action(&sess, txn_takeover, l, &session);
    assert!(
        bool_field(&rollback, "ok"),
        "takeover rollback: {rollback:?}"
    );
    l += 1;
    wait_quiet(&sess, "quiet after takeover rollback");
    let restored = inspect_workspace(&sess);
    assert_eq!(str_field(&restored, "focus"), key_a);
    assert!(bool_field(window_by_key(&restored, &key_a), "fullscreen"));
    sess.wait_output_raw(1, &expected_a_full, T, "rollback restores fullscreen A");

    // Leaving fullscreen makes B focusable through the API again.
    let unfull = ControlAction::ToggleFullscreen { window_id: id_a };
    let apply = apply_action(&sess, unfull, l, &session);
    assert!(bool_field(&apply, "ok"), "unfullscreen: {apply:?}");
    l += 1;
    wait_quiet(&sess, "quiet after unfullscreen");
    let validate_b = validate_action(&sess, focus_b, l, &session);
    assert!(
        bool_field(&validate_b, "valid"),
        "focus B after unfull: {validate_b:?}"
    );
    let apply = apply_action(&sess, focus_b, l, &session);
    assert!(bool_field(&apply, "ok"), "focus B apply: {apply:?}");
    wait_quiet(&sess, "quiet after focus B");
    assert_eq!(str_field(&inspect_workspace(&sess), "focus"), key_b);
    sess.quit();
}

#[test]
fn native_protocol_v7_encodes_identifiers_and_generations_as_decimal_strings() {
    let mut sess = SessionProc::launch_wm(1000, 3000, None);
    sess.wait_epoch_running(1, T);
    let caps = sess.control_cmd(&ControlCommand::Capabilities);
    assert_eq!(u64_field(&caps, "protocol_version"), 7);
    let limits = caps.field("limits").expect("limits object");
    assert!(
        matches!(limits.field("max_windows"), Some(JsonValue::U64(_))),
        "bounded safe limits remain JSON numbers: {limits:?}"
    );
    let workspace = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Workspace,
    });
    for key in [
        "authority_state_generation",
        "layout_generation",
        "presentation_seq",
    ] {
        let value = workspace
            .field(key)
            .unwrap_or_else(|| panic!("missing {key}"));
        let text = value
            .as_str()
            .unwrap_or_else(|| panic!("{key} must be a canonical decimal string: {value:?}"));
        assert_eq!(value.as_u64(), Some(u64_field(&workspace, key)));
        assert!(!text.starts_with('0') || text == "0");
    }
    let scene = sess.control_cmd(&ControlCommand::Inspect {
        target: InspectTarget::Scene,
    });
    for key in ["scene_generation", "scene_acked_generation"] {
        let value = scene.field(key).unwrap_or_else(|| panic!("missing {key}"));
        assert!(
            value.as_str().is_some(),
            "{key} must be a decimal string: {value:?}"
        );
        assert_eq!(value.as_u64(), Some(u64_field(&scene, key)));
    }
    sess.quit();
}
