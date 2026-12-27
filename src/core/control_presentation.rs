//! Presentation-only schema descriptions, capabilities documentation and
//! human/self-description rendering for the canonical control protocol.
//!
//! The authority's validation and mutation paths depend on the canonical
//! typed definitions in [`super::control`], not on this module. Only the
//! `capabilities` operation (and the CLI/local capabilities view) uses the
//! documentation tables and renderer here. Keeping prose descriptions and
//! capability self-description separate documents the presentation boundary
//! without splitting the single canonical protocol or requiring extra IPC.
#![deny(unsafe_code)]

use super::control::{
    SchemaBuilder, SchemaDef, ACTIONS, ACTION_SCHEMA, APPLY_SCHEMA, CAPABILITIES_SCHEMA,
    CAPABILITY_ACTION_SCHEMA, CAPABILITY_AUTHORIZATION_SCHEMA, CAPABILITY_CONFIRMATION_SCHEMA,
    CAPABILITY_GENERATION_SCHEMA, CAPABILITY_LIMITS_SCHEMA, CAPABILITY_OPERATION_SCHEMA,
    CAPABILITY_SCHEMA_SCHEMA, CONTROL_PROTOCOL, CONTROL_PROTOCOL_VERSION, DELTA_SCHEMA,
    DELTA_WINDOW_SCHEMA, DELTA_WORKSPACE_SCHEMA, ERROR_SCHEMA, EVENTS_SCHEMA, EVENT_RECORD_SCHEMA,
    INSPECT_METRICS_SCHEMA, INSPECT_POLICIES_SCHEMA, INSPECT_RECOVERY_SCHEMA,
    INSPECT_RENDERER_SCHEMA, INSPECT_RESOURCES_SCHEMA, INSPECT_SCENE_SCHEMA,
    INSPECT_SURFACE_SCHEMA, INSPECT_WORKSPACE_SCHEMA, MAX_CAPABILITIES_BYTES,
    MAX_CONTROL_REQUEST_BYTES, MAX_CONTROL_RESPONSE_BYTES, MAX_EVENTS_BYTES, MAX_EVENT_RECORDS,
    MAX_INSPECT_BYTES, MAX_MUTATION_RESPONSE_BYTES, MAX_SCENE_LAYERS_REPORTED,
    MAX_TRANSACTION_HISTORY, MAX_WINDOWS_REPORTED, OPERATIONS,
    PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE, RECT_SCHEMA, ROLLBACK_SCHEMA, SCENE_LAYER_SCHEMA,
    SURFACE_EXPLAIN_SCHEMA, VALIDATE_SCHEMA, WINDOW_ENTRY_SCHEMA, WORKSPACE_ENTRY_SCHEMA,
};

pub const UNSUPPORTED_ACTIONS: &[&str] = &[
    "config.set",
    "presenter.set_preference",
    "lock.takeover",
    "input.inject",
    "layout.swap_focused",
    "arbitrary_command",
];

pub const PERMISSIONS: &[&str] = &[
    "read:same_uid_private_runtime_dir_0700_ctl_socket",
    "mutate:same_uid_private_socket_plus_expected_session_id_wm_enabled_unlocked_expected_layout_generation_explicit_target",
    "local_same_uid_private_socket_cli_trust_only",
    "no_delegated_or_scoped_agent_permissions",
    "no_network_transport",
    "no_arbitrary_command_execution",
    "no_model_or_inference_in_core",
];

pub const AUTHORIZATION_MODEL: &str = "local_same_uid_private_socket_cli_trust_only";
pub const AUTHORIZATION_PEER_AUTH: &str = "same_uid_peer_credential_on_private_0700_ctl_sock";
pub const AUTHORIZATION_DELEGATED: &str = "none_not_implemented";
pub const AUTHORIZATION_SCOPED: &str = "none_not_implemented";
pub const AUTHORIZATION_AGENT_IDENTITY: &str = "not_supported_local_same_uid_only";
pub const AUTHORIZATION_NOTE: &str = "Only same-UID local processes with access to the private runtime directory and ctl.sock are trusted; no delegated, scoped, per-agent or role-based permission model is implemented or advertised.";

pub const CONSTRAINTS: &[&str] = &[
    "actions_require_wm_enabled_and_explicit_window_or_workspace_target",
    "mutations_require_unlocked_session",
    "mutations_require_expected_session_id_and_exact_expected_layout_generation",
    "validate_accepts_optional_expected_session_id_and_layout_generation_without_mutation",
    "layout_generation_excludes_content_presentation_and_renderer_restart",
    "presented_confirmation_requires_unchanged_committed_layout_generation_and_session",
    "close_is_irreversible_request_only_and_never_mutates_wm_state",
    "apply_rejects_busy_or_deferred_admission_without_state_change",
    "rollback_requires_committed_reversible_transaction_not_superseded",
    "rollback_requires_live_non_reused_window_and_same_layout_intent",
    "rollback_actions_are_irreversible",
    "event_history_is_poll_based_snapshot_no_per_watcher_stream",
    "untrusted_desktop_metadata_is_bounded_json_escaped_and_not_journaled",
    "no_pixels_clipboard_keys_credentials_environment_or_paths",
];

pub const UNSUPPORTED: &[&str] = &[
    "llm_inference",
    "network_transport",
    "arbitrary_command_execution",
    "general_config_transactions",
    "agent_proposal_engine",
    "delegated_agent_permissions",
    "scoped_agent_permissions",
    "lock_takeover_via_control_protocol",
    "input_injection_via_control_protocol",
    "pixel_or_clipboard_access",
    "shell_evaluation",
    "physical_presentation_confirmed_unavailable_software_nested_guest",
];

pub const GENERATION_SEMANTICS: &[(&str, &str)] = &[
    ("counter", "authority_state_generation"),
    ("layout_counter", "layout_generation"),
    ("presentation_counter", "presentation_seq"),
    ("property", "monotonic_saturating_counters"),
    ("session_counter", "authority_session_id"),
    (
        "inspect",
        "inspect_stamps_session_state_layout_and_presentation_counters",
    ),
    (
        "layout_advances_on",
        "window_layout_workspace_focus_output_layer_and_lock_security_changes",
    ),
    (
        "layout_excluded",
        "content_presentation_worker_restart_recovery_pointer_key_journal_control_reads",
    ),
    (
        "precondition",
        "apply_and_rollback_require_expected_session_id_and_exact_expected_layout_generation",
    ),
    (
        "session_precondition",
        "expected_session_id_matches_authority_session_id_or_stale_session",
    ),
    (
        "validate_check",
        "validate_accepts_optional_expected_session_id_and_expected_layout_generation_without_mutation",
    ),
    (
        "stale_error",
        "stale_layout_generation_on_mismatch_with_no_state_change",
    ),
    (
        "stale_session_error",
        "stale_session_on_mismatch_with_no_state_change_or_generation_advance",
    ),
    (
        "validate_prediction",
        "predicted_layout_generation_is_exact_layout_intent_delta_and_independent_of_presentation",
    ),
    (
        "presentation",
        "accepted_worker_parent_and_physical_confirmation_levels_are_distinct",
    ),
    (
        "window_identity",
        "monotonic_opaque_u64_never_reused_within_authority_session_stable_across_unmap_remap",
    ),
    (
        "presentation_binding",
        "acked_scene_generation_gte_commit_and_unchanged_layout_generation_and_session_else_superseded",
    ),
    (
        "presentation_outcomes",
        "presented_or_presentation_superseded",
    ),
];

const OPERATION_DESCRIPTIONS: &[(&str, &str)] = &[
    (
        "capabilities",
        "self-describing protocol, schemas, actions, permissions, constraints and bounds",
    ),
    (
        "inspect",
        "single-generation atomic snapshot of one authority target",
    ),
    (
        "events",
        "bounded monotonic journal-backed transition history with since and dropped/resync fields",
    ),
    (
        "validate",
        "side-effect-free dry-run of a closed typed action against current state",
    ),
    (
        "apply",
        "session-and-generation-checked atomic closed action through the existing WM transaction path",
    ),
    (
        "rollback",
        "session-and-generation-checked atomic inverse of a bounded reversible transaction",
    ),
];

const ACTION_DESCRIPTIONS: &[(&str, &str)] = &[
    (
        "layout.move_window",
        "move one explicit stable window id to another workspace 1..=10 (deterministic tail order/focus)",
    ),
    (
        "layout.swap_window",
        "swap one explicit stable window id with its directional neighbor in stable order",
    ),
    (
        "focus.window",
        "focus one explicit stable window id (switching to its workspace when hidden)",
    ),
    (
        "focus.direction",
        "move focus directionally from the explicitly identified currently focused window",
    ),
    (
        "workspace.switch",
        "switch the active workspace to explicit target 1..=10, restoring remembered focus",
    ),
    (
        "window.toggle_float",
        "toggle one explicit stable window id between tiled and floating geometry",
    ),
    (
        "window.toggle_fullscreen",
        "toggle one explicit stable window id between tiled/floating and full-output fullscreen",
    ),
    (
        "window.close",
        "send xdg_toplevel.close to one explicit stable window id (irreversible request; not a rollbackable removal)",
    ),
];

struct ConfirmationInfo {
    name: &'static str,
    source: &'static str,
    available: bool,
    evidence: &'static str,
    note: &'static str,
}

const CONFIRMATION_INFOS: &[ConfirmationInfo] = &[
    ConfirmationInfo {
        name: "accepted",
        source: "authority_atomic_apply",
        available: true,
        evidence: "authority_transaction_commit_and_generation",
        note: "Authority atomically applied the closed action; no presentation or scanout claim.",
    },
    ConfirmationInfo {
        name: "worker_confirmed",
        source: "worker_scene_ack_at_or_beyond_committed_scene_generation",
        available: true,
        evidence: "scene_acked_generation_gte_transaction_scene_generation_with_unchanged_layout_and_session",
        note: "Worker scene-ack covering committed scene generation with unchanged layout, session and intent; layout/security changes record presentation_superseded; local composition+submission only, never parent or physical.",
    },
    ConfirmationInfo {
        name: "parent_presentation_confirmed",
        source: "parent_compositor_frame_callback_or_buffer_release",
        available: cfg!(feature = "nested-presenter"),
        evidence: if cfg!(feature = "nested-presenter") {
            "worker_reported_parent_compositor_confirmation_for_submission"
        } else {
            "not_available_without_nested_presenter_feature"
        },
        note: "Reported only when the replaceable parent-Wayland presenter receives a parent frame callback or wl_buffer release for the submitted frame; unavailable when absent; never physical.",
    },
    ConfirmationInfo {
        name: "physical_presentation_confirmed",
        source: "hardware_backed_physical_presentation",
        available: PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE,
        evidence: "not_available_software_nested_guest_paths",
        note: "Requires hardware-backed physical presentation/scanout evidence; never emitted on software headless, nested or synthetic guest paths.",
    },
];

fn operation_description(name: &str) -> &'static str {
    OPERATION_DESCRIPTIONS
        .iter()
        .find(|(op, _)| *op == name)
        .map(|(_, description)| *description)
        .unwrap_or("")
}

fn action_description(name: &str) -> &'static str {
    ACTION_DESCRIPTIONS
        .iter()
        .find(|(action, _)| *action == name)
        .map(|(_, description)| *description)
        .unwrap_or("")
}

pub const SCHEMAS: &[&SchemaDef] = &[
    &CAPABILITIES_SCHEMA,
    &CAPABILITY_OPERATION_SCHEMA,
    &CAPABILITY_ACTION_SCHEMA,
    &CAPABILITY_LIMITS_SCHEMA,
    &CAPABILITY_GENERATION_SCHEMA,
    &CAPABILITY_AUTHORIZATION_SCHEMA,
    &CAPABILITY_CONFIRMATION_SCHEMA,
    &CAPABILITY_SCHEMA_SCHEMA,
    &RECT_SCHEMA,
    &WORKSPACE_ENTRY_SCHEMA,
    &WINDOW_ENTRY_SCHEMA,
    &INSPECT_WORKSPACE_SCHEMA,
    &SCENE_LAYER_SCHEMA,
    &INSPECT_SCENE_SCHEMA,
    &INSPECT_RENDERER_SCHEMA,
    &INSPECT_RESOURCES_SCHEMA,
    &INSPECT_POLICIES_SCHEMA,
    &INSPECT_RECOVERY_SCHEMA,
    &INSPECT_METRICS_SCHEMA,
    &SURFACE_EXPLAIN_SCHEMA,
    &INSPECT_SURFACE_SCHEMA,
    &EVENT_RECORD_SCHEMA,
    &EVENTS_SCHEMA,
    &ACTION_SCHEMA,
    &DELTA_WINDOW_SCHEMA,
    &DELTA_WORKSPACE_SCHEMA,
    &DELTA_SCHEMA,
    &VALIDATE_SCHEMA,
    &APPLY_SCHEMA,
    &ROLLBACK_SCHEMA,
    &ERROR_SCHEMA,
];

/// Canonical self-describing capabilities document.
pub fn render_capabilities() -> String {
    let mut operation_items = Vec::new();
    for op in OPERATIONS {
        let mut b = SchemaBuilder::new(&CAPABILITY_OPERATION_SCHEMA);
        b.label("name", op.name);
        b.label("permission", op.permission);
        b.bool("read_only", op.read_only);
        b.bool(
            "requires_expected_layout_generation",
            op.requires_expected_layout_generation,
        );
        b.bool("requires_expected_session", op.requires_expected_session);
        b.u64("response_bound_bytes", op.response_bound_bytes as u64);
        b.label("transport", op.transport);
        b.text("description", operation_description(op.name));
        if let Ok(item) = b.finish() {
            operation_items.push(item);
        }
    }
    let mut action_items = Vec::new();
    for action in ACTIONS {
        let mut b = SchemaBuilder::new(&CAPABILITY_ACTION_SCHEMA);
        b.label("name", action.name);
        b.label("permission", action.permission);
        b.bool("reversible", action.reversible);
        b.u64("target_workspace_min", action.target_workspace_min);
        b.u64("target_workspace_max", action.target_workspace_max);
        b.bool("requires_window_id", action.requires_window_id);
        b.bool(
            "requires_expected_layout_generation",
            action.requires_expected_layout_generation,
        );
        b.bool(
            "requires_expected_session",
            action.requires_expected_session,
        );
        b.bool("requires_wm", action.requires_wm);
        b.bool("requires_unlocked", action.requires_unlocked);
        b.label("reverse_action", action.reverse_action);
        b.text("description", action_description(action.name));
        if let Ok(item) = b.finish() {
            action_items.push(item);
        }
    }
    let mut limits = SchemaBuilder::new(&CAPABILITY_LIMITS_SCHEMA);
    limits.u64("max_request_bytes", MAX_CONTROL_REQUEST_BYTES as u64);
    limits.u64("max_response_bytes", MAX_CONTROL_RESPONSE_BYTES as u64);
    limits.u64("max_capabilities_bytes", MAX_CAPABILITIES_BYTES as u64);
    limits.u64("max_inspect_bytes", MAX_INSPECT_BYTES as u64);
    limits.u64("max_events_bytes", MAX_EVENTS_BYTES as u64);
    limits.u64(
        "max_mutation_response_bytes",
        MAX_MUTATION_RESPONSE_BYTES as u64,
    );
    limits.u64("max_event_records", MAX_EVENT_RECORDS as u64);
    limits.u64("max_transaction_history", MAX_TRANSACTION_HISTORY as u64);
    limits.u64("max_scene_layers", MAX_SCENE_LAYERS_REPORTED as u64);
    limits.u64("max_windows", MAX_WINDOWS_REPORTED as u64);
    let limits_json = limits.finish().unwrap_or_else(|_| "{}".to_string());
    let mut generation = SchemaBuilder::new(&CAPABILITY_GENERATION_SCHEMA);
    for &(key, value) in GENERATION_SEMANTICS {
        match key {
            "counter" => {
                generation.label("counter", value);
            }
            "layout_counter" => {
                generation.label("layout_counter", value);
            }
            "presentation_counter" => {
                generation.label("presentation_counter", value);
            }
            "property" => {
                generation.label("property", value);
            }
            "session_counter" => {
                generation.label("session_counter", value);
            }
            "inspect" => {
                generation.label("inspect", value);
            }
            "layout_advances_on" => {
                generation.label("layout_advances_on", value);
            }
            "layout_excluded" => {
                generation.label("layout_excluded", value);
            }
            "precondition" => {
                generation.label("precondition", value);
            }
            "session_precondition" => {
                generation.label("session_precondition", value);
            }
            "validate_check" => {
                generation.label("validate_check", value);
            }
            "stale_error" => {
                generation.label("stale_error", value);
            }
            "stale_session_error" => {
                generation.label("stale_session_error", value);
            }
            "validate_prediction" => {
                generation.label("validate_prediction", value);
            }
            "presentation" => {
                generation.label("presentation", value);
            }
            "window_identity" => {
                generation.label("window_identity", value);
            }
            "presentation_binding" => {
                generation.label("presentation_binding", value);
            }
            "presentation_outcomes" => {
                generation.label("presentation_outcomes", value);
            }
            _ => {}
        }
    }
    let generation_json = generation.finish().unwrap_or_else(|_| "{}".to_string());
    let mut authorization = SchemaBuilder::new(&CAPABILITY_AUTHORIZATION_SCHEMA);
    authorization.label("model", AUTHORIZATION_MODEL);
    authorization.label("peer_authentication", AUTHORIZATION_PEER_AUTH);
    authorization.label("delegated_agent_permissions", AUTHORIZATION_DELEGATED);
    authorization.label("scoped_agent_permissions", AUTHORIZATION_SCOPED);
    authorization.label("agent_identity", AUTHORIZATION_AGENT_IDENTITY);
    authorization.text("note", AUTHORIZATION_NOTE);
    let authorization_json = authorization.finish().unwrap_or_else(|_| "{}".to_string());
    let mut confirmation_items = Vec::new();
    for info in CONFIRMATION_INFOS {
        let mut b = SchemaBuilder::new(&CAPABILITY_CONFIRMATION_SCHEMA);
        b.label("name", info.name);
        b.label("source", info.source);
        b.bool("available", info.available);
        b.label("evidence", info.evidence);
        b.text("note", info.note);
        if let Ok(item) = b.finish() {
            confirmation_items.push(item);
        }
    }
    let mut schema_items = Vec::new();
    for schema in SCHEMAS {
        let mut descriptors = Vec::new();
        for field in schema.fields {
            descriptors.push(format!(
                "{}:{}:{}:{}",
                field.name,
                field.kind,
                u8::from(field.required),
                field.max
            ));
        }
        let mut b = SchemaBuilder::new(&CAPABILITY_SCHEMA_SCHEMA);
        b.label("name", schema.name);
        b.array_labels(
            "fields",
            &descriptors.iter().map(String::as_str).collect::<Vec<_>>(),
        );
        if let Ok(item) = b.finish() {
            schema_items.push(item);
        }
    }
    let unsupported_actions: Vec<&str> = UNSUPPORTED_ACTIONS.to_vec();
    let permissions: Vec<&str> = PERMISSIONS.to_vec();
    let constraints: Vec<&str> = CONSTRAINTS.to_vec();
    let unsupported: Vec<&str> = UNSUPPORTED.to_vec();
    let mut b = SchemaBuilder::new(&CAPABILITIES_SCHEMA);
    b.bool("ok", true);
    b.label("protocol", CONTROL_PROTOCOL);
    b.u64("protocol_version", u64::from(CONTROL_PROTOCOL_VERSION));
    b.label("op", "capabilities");
    b.array_objects("operations", &operation_items);
    b.array_objects("actions", &action_items);
    b.array_labels("unsupported_actions", &unsupported_actions);
    b.array_labels("permissions", &permissions);
    b.raw("authorization", "object", &authorization_json);
    b.array_labels("constraints", &constraints);
    b.raw("limits", "object", &limits_json);
    b.raw("generation", "object", &generation_json);
    b.array_objects("confirmation_levels", &confirmation_items);
    b.array_objects("schemas", &schema_items);
    b.array_labels("unsupported", &unsupported);
    b.finish().unwrap_or_else(|_| {
        format!(
            "{{\"ok\":false,\"protocol\":\"{CONTROL_PROTOCOL}\",\"protocol_version\":{CONTROL_PROTOCOL_VERSION},\"op\":\"capabilities\",\"error\":\"internal_error\"}}"
        )
    })
}
