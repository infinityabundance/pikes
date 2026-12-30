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
    CAPABILITY_SCHEMA_SCHEMA, CAPTURE_SCHEMA, CONTROL_PROTOCOL, CONTROL_PROTOCOL_VERSION,
    DELTA_SCHEMA, DELTA_WINDOW_SCHEMA, DELTA_WORKSPACE_SCHEMA, ERROR_SCHEMA, EVENTS_SCHEMA,
    EVENT_RECORD_SCHEMA, INPUT_SCHEMA, INSPECT_METRICS_SCHEMA, INSPECT_POLICIES_SCHEMA,
    INSPECT_RECOVERY_SCHEMA, INSPECT_RENDERER_SCHEMA, INSPECT_RESOURCES_SCHEMA,
    INSPECT_SCENE_SCHEMA, INSPECT_SURFACE_SCHEMA, INSPECT_WORKSPACE_SCHEMA, MAX_CAPABILITIES_BYTES,
    MAX_CAPTURE_RESPONSE_BYTES, MAX_CONTROL_REQUEST_BYTES, MAX_CONTROL_RESPONSE_BYTES,
    MAX_EVENTS_BYTES, MAX_EVENT_RECORDS, MAX_INPUT_RESPONSE_BYTES, MAX_INPUT_TEXT_BYTES,
    MAX_INSPECT_BYTES, MAX_MUTATION_RESPONSE_BYTES, MAX_SCENE_LAYERS_REPORTED,
    MAX_TRANSACTION_HISTORY, MAX_WINDOWS_REPORTED, OPERATIONS,
    PARENT_PRESENTATION_EVIDENCE_AVAILABLE, PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE, RECT_SCHEMA,
    ROLLBACK_SCHEMA, SCENE_LAYER_SCHEMA, SURFACE_EXPLAIN_SCHEMA, VALIDATE_SCHEMA,
    WINDOW_ENTRY_SCHEMA, WORKSPACE_ENTRY_SCHEMA,
};
use super::{
    MAX_CAPTURE_DIM, MAX_CAPTURE_FILE_BYTES, MAX_CAPTURE_PIXELS, MAX_CAPTURE_WORKING_BYTES,
    MAX_PENDING_CAPTURES, MAX_PENDING_CAPTURE_BYTES,
};
use std::sync::OnceLock;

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
    "capture:explicit_trusted_controller_executable_plus_capability_same_uid_unlocked",
    "input:explicit_trusted_controller_executable_plus_capability_same_uid_unlocked_target_bound",
    "local_same_uid_private_socket_cli_trust_only",
    "no_delegated_or_scoped_agent_permissions",
    "scoped_capture_and_input_explicit_controller_capabilities_no_delegated_identity",
    "no_network_transport",
    "no_arbitrary_command_execution",
    "no_model_or_inference_in_core",
];

pub const AUTHORIZATION_MODEL: &str = "local_same_uid_private_socket_cli_trust_only";
pub const AUTHORIZATION_PEER_AUTH: &str = "same_uid_peer_credential_on_private_0700_ctl_sock";
pub const AUTHORIZATION_DELEGATED: &str = "none_not_implemented";
pub const AUTHORIZATION_SCOPED: &str =
    "explicit_trusted_controller_exe_capabilities_capture_and_input";
pub const AUTHORIZATION_AGENT_IDENTITY: &str = "not_supported_local_same_uid_only";
pub const AUTHORIZATION_NOTE: &str = "Local same-UID private-socket trust only; capture and input also require an explicit trusted-controller executable allowlist + capability + unlocked session. Executable trust is not hostile same-UID isolation; no delegated or per-agent identity model.";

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
    "no_pixels_clipboard_keys_credentials_environment_or_paths_in_status_journal_or_control_metadata",
    "capture_is_worker_materialized_fd_delivery_only_no_authority_pixel_logging_or_continuous_service",
    "capture_bounds_cover_signed_mapped_hierarchy_including_popups",
    "hierarchy_generation_includes_input_routing",
    "input_requires_explicit_trusted_controller_input_capability_same_uid_unlocked_and_expected_session_id",
    "input_signed_window_relative_target_bound_atomic",
    "input_does_not_imply_content_commit_application_success_or_presentation",
    "input_journal_records_action_kind_outcome_and_window_id_only_no_coordinates_keys_buttons_or_text",
    "input_works_during_worker_recovery_and_is_rejected_while_lock_phase_not_unlocked",
    "input_text_is_bounded_layout_independent_and_resolved_outside_the_authority",
    "input_text_requires_unlocked_actual_focused_ordinary_window_and_keyboard_object",
    "input_text_uses_atomic_scoped_ordinary_keycode_phase_keymaps_restoring_human_keymap_modifiers_and_held_state",
    "input_reports_delivery_only_and_never_confirms_application_acceptance",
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
    "unbounded_input_injection_or_general_agent_access",
    "application_level_input_success_confirmation",
    "continuous_screenshot_service",
    "gpu_backed_capture",
    "clipboard_history_or_sync",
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
        "accepted_worker_parent_acknowledged_parent_presentation_and_physical_levels_are_distinct",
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
    (
        "hierarchy_generation",
        "geometry_and_input_routing_fingerprint",
    ),
    (
        "hierarchy_generation_advances_on",
        "popup_subsurface_root_geometry_or_input_region_change",
    ),
    (
        "hierarchy_generation_excluded",
        "content_snapshot_worker_recovery_desktop_placement",
    ),
    (
        "hierarchy_precondition",
        "expected_hierarchy_generation_else_stale_hierarchy_generation",
    ),
    (
        "input_generation",
        "input_response_stamps_pre_dispatch_content_generation_and_layout_generation_without_claiming_commit_or_presentation",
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
    (
        "capture",
        "authorized unlocked signed hierarchy capture materialized by the replaceable worker",
    ),
    (
        "input",
        "authorized unlocked target-bound signed window-relative input, bounded layout-independent atomic text, delivery-only reporting",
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
        name: "parent_acknowledged",
        source: "parent_compositor_frame_callback_or_buffer_release",
        available: cfg!(feature = "nested-presenter"),
        evidence: if cfg!(feature = "nested-presenter") {
            "worker_reported_parent_compositor_acknowledgement_for_submission"
        } else {
            "not_available_without_nested_presenter_feature"
        },
        note: "Parent-side progress (frame callback or wl_buffer release) for the submitted frame; absent evidence stays worker_confirmed; never proof of display or physical scanout.",
    },
    ConfirmationInfo {
        name: "parent_presentation_confirmed",
        source: "parent_compositor_presentation_feedback_protocol",
        available: PARENT_PRESENTATION_EVIDENCE_AVAILABLE,
        evidence: "not_available_parent_presentation_feedback_protocol_not_bound",
        note: "Requires actual parent presentation feedback (for example wp_presentation/presentation-time) where the parent supports it; this checkout binds none, so never emitted.",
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
    &CAPTURE_SCHEMA,
    &INPUT_SCHEMA,
    &ERROR_SCHEMA,
];

static CAPABILITIES: OnceLock<String> = OnceLock::new();

/// Canonical self-describing capabilities document. Derived only from static
/// protocol descriptors, so it is built once and reused per request.
pub fn render_capabilities() -> String {
    CAPABILITIES.get_or_init(build_capabilities).clone()
}

fn build_capabilities() -> String {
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
    limits.u64(
        "max_capture_response_bytes",
        MAX_CAPTURE_RESPONSE_BYTES as u64,
    );
    limits.u64("max_capture_dim", u64::from(MAX_CAPTURE_DIM));
    limits.u64("max_capture_pixels", MAX_CAPTURE_PIXELS as u64);
    limits.u64("max_capture_file_bytes", MAX_CAPTURE_FILE_BYTES as u64);
    limits.u64(
        "max_capture_working_bytes",
        MAX_CAPTURE_WORKING_BYTES as u64,
    );
    limits.u64("max_pending_captures", MAX_PENDING_CAPTURES as u64);
    limits.u64(
        "max_pending_capture_bytes",
        MAX_PENDING_CAPTURE_BYTES as u64,
    );
    limits.u64("max_input_response_bytes", MAX_INPUT_RESPONSE_BYTES as u64);
    limits.u64("max_input_text_bytes", MAX_INPUT_TEXT_BYTES as u64);
    limits.u64("max_event_records", MAX_EVENT_RECORDS as u64);
    limits.u64("max_transaction_history", MAX_TRANSACTION_HISTORY as u64);
    limits.u64("max_scene_layers", MAX_SCENE_LAYERS_REPORTED as u64);
    limits.u64("max_windows", MAX_WINDOWS_REPORTED as u64);
    let limits_json = limits.finish().unwrap_or_else(|_| "{}".to_string());
    let mut generation = SchemaBuilder::new(&CAPABILITY_GENERATION_SCHEMA);
    for &(key, value) in GENERATION_SEMANTICS {
        generation.label(key, value);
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
