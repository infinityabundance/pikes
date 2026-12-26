//! Canonical typed control protocol for the bounded native control plane.
//!
//! This module is the single source of truth for the versioned control
//! protocol: operation names, closed actions, response schemas (names, kinds,
//! required flags and limits), permissions, constraints, generation semantics
//! and error codes. The authority renders responses through [`SchemaBuilder`],
//! validates requests through [`parse_request_json`], and both the CLI and
//! external adapters consume the same definitions via [`render_capabilities`]
//! and [`CONTROL_PROTOCOL_VERSION`].
//!
//! Pure deterministic metadata + a bounded JSON reader/writer: no IO, clocks,
//! protocol handles, renderer handles or unsafe code.
#![deny(unsafe_code)]

use std::fmt::Write as _;

use super::wm::Wm;
use super::SurfaceKey;

/// Canonical protocol identifier.
pub const CONTROL_PROTOCOL: &str = "pikes-control";
/// Version of the request/response protocol and action schema.
pub const CONTROL_PROTOCOL_VERSION: u32 = 1;
/// Hard bound on one control request JSON line (fits the existing 512-byte
/// control line buffer with the `control ` prefix and newline).
pub const MAX_CONTROL_REQUEST_BYTES: usize = 400;
/// Hard bound on any control response (matches the authority response cap).
pub const MAX_CONTROL_RESPONSE_BYTES: usize = 32 * 1024;
/// Bound for the self-describing capabilities response.
pub const MAX_CAPABILITIES_BYTES: usize = 16 * 1024;
/// Bound for any bounded inspect snapshot.
pub const MAX_INSPECT_BYTES: usize = 32 * 1024;
/// Bound for the bounded event history response.
pub const MAX_EVENTS_BYTES: usize = 32 * 1024;
/// Bound for validate/apply/rollback responses.
pub const MAX_MUTATION_RESPONSE_BYTES: usize = 16 * 1024;
/// Maximum event records returned by one `events` read.
pub const MAX_EVENT_RECORDS: usize = 64;
/// Maximum stored reversible/rollback transaction history records.
pub const MAX_TRANSACTION_HISTORY: usize = 16;
/// Maximum scene layer records emitted in one inspect scene read.
pub const MAX_SCENE_LAYERS_REPORTED: usize = 32;
/// Maximum workspace windows emitted in one inspect read (authority bound).
pub const MAX_WINDOWS_REPORTED: usize = 16;
/// Bound on a standalone action JSON document accepted by the CLI.
pub const MAX_ACTION_JSON_BYTES: usize = 256;

// ---------------------------------------------------------------------------
// Canonical operation/action/error definitions.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationDef {
    pub name: &'static str,
    pub permission: &'static str,
    pub read_only: bool,
    pub requires_expected_generation: bool,
    pub response_bound_bytes: usize,
    pub transport: &'static str,
    pub description: &'static str,
}

pub const OPERATIONS: &[OperationDef] = &[
    OperationDef {
        name: "capabilities",
        permission: "read",
        read_only: true,
        requires_expected_generation: false,
        response_bound_bytes: MAX_CAPABILITIES_BYTES,
        transport: "local-unix-ctl-socket",
        description: "self-describing protocol, schemas, actions, permissions, constraints and bounds",
    },
    OperationDef {
        name: "inspect",
        permission: "read",
        read_only: true,
        requires_expected_generation: false,
        response_bound_bytes: MAX_INSPECT_BYTES,
        transport: "local-unix-ctl-socket",
        description: "single-generation atomic snapshot of one authority target",
    },
    OperationDef {
        name: "events",
        permission: "read",
        read_only: true,
        requires_expected_generation: false,
        response_bound_bytes: MAX_EVENTS_BYTES,
        transport: "local-unix-ctl-socket",
        description: "bounded monotonic journal-backed transition history with since and dropped/resync fields",
    },
    OperationDef {
        name: "validate",
        permission: "read",
        read_only: true,
        requires_expected_generation: false,
        response_bound_bytes: MAX_MUTATION_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
        description: "side-effect-free dry-run of a closed typed action against current state",
    },
    OperationDef {
        name: "apply",
        permission: "authorize_mutate",
        read_only: false,
        requires_expected_generation: true,
        response_bound_bytes: MAX_MUTATION_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
        description: "generation-checked atomic closed action through the existing WM transaction path",
    },
    OperationDef {
        name: "rollback",
        permission: "authorize_mutate",
        read_only: false,
        requires_expected_generation: true,
        response_bound_bytes: MAX_MUTATION_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
        description: "generation-checked atomic inverse of a bounded reversible transaction",
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionDef {
    pub name: &'static str,
    pub permission: &'static str,
    pub reversible: bool,
    pub target_workspace_min: u64,
    pub target_workspace_max: u64,
    pub requires_expected_generation: bool,
    pub requires_wm: bool,
    pub requires_unlocked: bool,
    pub reverse_action: &'static str,
    pub description: &'static str,
}

pub const ACTIONS: &[ActionDef] = &[ActionDef {
    name: "layout.move_focused_window",
    permission: "authorize_mutate",
    reversible: true,
    target_workspace_min: 1,
    target_workspace_max: 3,
    requires_expected_generation: true,
    requires_wm: true,
    requires_unlocked: true,
    reverse_action: "rollback",
    description: "move the focused window of the current workspace to another workspace (deterministic tail order/focus)",
}];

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
    "mutate:same_uid_private_socket_plus_wm_enabled_unlocked_expected_generation",
    "no_network_transport",
    "no_arbitrary_command_execution",
    "no_model_or_inference_in_core",
];

pub const CONSTRAINTS: &[&str] = &[
    "layout_actions_require_wm_enabled",
    "mutations_require_unlocked_session",
    "mutations_require_exact_expected_generation",
    "apply_rejects_busy_or_deferred_admission_without_state_change",
    "rollback_requires_committed_reversible_transaction_not_superseded",
    "rollback_requires_moved_window_alive_and_unchanged_wm_layout",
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
    "lock_takeover_via_control_protocol",
    "input_injection_via_control_protocol",
    "pixel_or_clipboard_access",
    "shell_evaluation",
];

pub const GENERATION_SEMANTICS: &[(&str, &str)] = &[
    ("counter", "authority_state_generation"),
    ("property", "monotonic_saturating_counter"),
    (
        "inspect",
        "every_inspect_snapshot_is_stamped_with_one_authority_generation",
    ),
    (
        "precondition",
        "apply_and_rollback_require_exact_expected_generation_matching_current_generation",
    ),
    (
        "stale_error",
        "stale_generation_on_mismatch_with_no_state_change",
    ),
    (
        "validate_prediction",
        "predicted_generation_is_current_plus_one_when_action_would_commit",
    ),
    (
        "presentation",
        "applied_and_presented_verified_are_distinct_milestones",
    ),
];

/// Closed error codes. Adding a code is a schema change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlErrorCode {
    InvalidRequest,
    UnsupportedVersion,
    Unauthorized,
    InvalidTarget,
    InvalidAction,
    UnsupportedAction,
    WmDisabled,
    Locked,
    Busy,
    Deferred,
    StaleGeneration,
    NoFocusedWindow,
    SameWorkspace,
    TransactionNotFound,
    AlreadyRolledBack,
    IrreversibleTransaction,
    WindowGone,
    TransactionSuperseded,
    StateRejected,
    ResponseTooLarge,
    InternalError,
}

impl ControlErrorCode {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::UnsupportedVersion => "unsupported_version",
            Self::Unauthorized => "unauthorized",
            Self::InvalidTarget => "invalid_target",
            Self::InvalidAction => "invalid_action",
            Self::UnsupportedAction => "unsupported_action",
            Self::WmDisabled => "wm_disabled",
            Self::Locked => "locked",
            Self::Busy => "busy",
            Self::Deferred => "deferred",
            Self::StaleGeneration => "stale_generation",
            Self::NoFocusedWindow => "no_focused_window",
            Self::SameWorkspace => "same_workspace",
            Self::TransactionNotFound => "transaction_not_found",
            Self::AlreadyRolledBack => "already_rolled_back",
            Self::IrreversibleTransaction => "irreversible_transaction",
            Self::WindowGone => "window_gone",
            Self::TransactionSuperseded => "transaction_superseded",
            Self::StateRejected => "state_rejected",
            Self::ResponseTooLarge => "response_too_large",
            Self::InternalError => "internal_error",
        }
    }

    pub const ALL: &'static [ControlErrorCode] = &[
        Self::InvalidRequest,
        Self::UnsupportedVersion,
        Self::Unauthorized,
        Self::InvalidTarget,
        Self::InvalidAction,
        Self::UnsupportedAction,
        Self::WmDisabled,
        Self::Locked,
        Self::Busy,
        Self::Deferred,
        Self::StaleGeneration,
        Self::NoFocusedWindow,
        Self::SameWorkspace,
        Self::TransactionNotFound,
        Self::AlreadyRolledBack,
        Self::IrreversibleTransaction,
        Self::WindowGone,
        Self::TransactionSuperseded,
        Self::StateRejected,
        Self::ResponseTooLarge,
        Self::InternalError,
    ];
}

/// Stable closed action codes stored in bounded journal records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ControlActionCode {
    MoveFocusedWindow = 1,
    Rollback = 2,
}

impl ControlActionCode {
    pub fn label(self) -> &'static str {
        match self {
            Self::MoveFocusedWindow => "layout.move_focused_window",
            Self::Rollback => "rollback",
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::MoveFocusedWindow),
            2 => Some(Self::Rollback),
            _ => None,
        }
    }
}

/// Closed apply outcome codes stored in bounded journal records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ControlTransactionOutcome {
    Applied = 1,
    Rejected = 2,
}

impl ControlTransactionOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Rejected => "rejected",
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::Applied),
            2 => Some(Self::Rejected),
            _ => None,
        }
    }
}

/// Closed rollback outcome codes stored in bounded journal records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ControlRollbackOutcome {
    RolledBack = 1,
    Rejected = 2,
}

impl ControlRollbackOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::RolledBack => "rolled_back",
            Self::Rejected => "rejected",
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::RolledBack),
            2 => Some(Self::Rejected),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Closed typed actions and typed commands.
// ---------------------------------------------------------------------------

/// Closed action enum. Only variants documented here can be parsed or applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAction {
    MoveFocusedWindow { target_workspace: u64 },
}

impl ControlAction {
    pub fn kind_label(self) -> &'static str {
        match self {
            Self::MoveFocusedWindow { .. } => "layout.move_focused_window",
        }
    }

    pub fn code(self) -> ControlActionCode {
        match self {
            Self::MoveFocusedWindow { .. } => ControlActionCode::MoveFocusedWindow,
        }
    }

    pub fn target_workspace(self) -> Option<u64> {
        match self {
            Self::MoveFocusedWindow { target_workspace } => Some(target_workspace),
        }
    }

    /// Render the canonical action object (`{"action":...,"target_workspace":...}`).
    pub fn render_json(self) -> String {
        let mut b = SchemaBuilder::new(&ACTION_SCHEMA);
        let _ = b.label("action", self.kind_label());
        if let Some(target) = self.target_workspace() {
            let _ = b.u64("target_workspace", target);
        }
        b.finish().unwrap_or_else(|_| "{}".to_string())
    }
}

/// Closed typed command after request parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceRef {
    pub connection: u64,
    pub surface: u64,
}

impl SurfaceRef {
    pub fn key(self) -> SurfaceKey {
        SurfaceKey {
            connection: super::ConnectionId(self.connection),
            surface: self.surface,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectTarget {
    Workspace,
    Scene,
    Renderer,
    Resources,
    Policies,
    Recovery,
    Metrics,
    Surface { surface: SurfaceRef, explain: bool },
}

impl InspectTarget {
    pub fn label(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::Scene => "scene",
            Self::Renderer => "renderer",
            Self::Resources => "resources",
            Self::Policies => "policies",
            Self::Recovery => "recovery",
            Self::Metrics => "metrics",
            Self::Surface { .. } => "surface",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlCommand {
    Capabilities,
    Inspect {
        target: InspectTarget,
    },
    Events {
        since: u64,
    },
    Validate {
        action: ControlAction,
        expected_generation: Option<u64>,
    },
    Apply {
        action: ControlAction,
        expected_generation: u64,
    },
    Rollback {
        txn: u64,
        expected_generation: u64,
    },
}

impl ControlCommand {
    pub fn op_label(&self) -> &'static str {
        match self {
            Self::Capabilities => "capabilities",
            Self::Inspect { .. } => "inspect",
            Self::Events { .. } => "events",
            Self::Validate { .. } => "validate",
            Self::Apply { .. } => "apply",
            Self::Rollback { .. } => "rollback",
        }
    }

    pub fn is_mutation(&self) -> bool {
        matches!(self, Self::Apply { .. } | Self::Rollback { .. })
    }

    /// Deterministic JSON request body (without the `control ` prefix) used by
    /// the CLI and documented for external local adapters.
    pub fn render_request_json(&self) -> String {
        let mut out = String::new();
        out.push('{');
        let _ = write!(out, "\"protocol_version\":{CONTROL_PROTOCOL_VERSION}");
        let _ = write!(out, ",\"op\":");
        push_json_string(&mut out, self.op_label());
        match self {
            Self::Capabilities => {}
            Self::Inspect { target } => match target {
                InspectTarget::Surface { surface, explain } => {
                    out.push_str(",\"target\":\"surface\",\"surface\":");
                    push_json_string(
                        &mut out,
                        &format!("{}:{}", surface.connection, surface.surface),
                    );
                    let _ = write!(out, ",\"explain\":{explain}");
                }
                other => {
                    out.push_str(",\"target\":");
                    push_json_string(&mut out, other.label());
                }
            },
            Self::Events { since } => {
                let _ = write!(out, ",\"since\":{since}");
            }
            Self::Validate {
                action,
                expected_generation,
            } => {
                out.push_str(",\"action\":");
                out.push_str(&action.render_json());
                if let Some(expected) = expected_generation {
                    let _ = write!(out, ",\"expected_generation\":{expected}");
                }
            }
            Self::Apply {
                action,
                expected_generation,
            } => {
                out.push_str(",\"action\":");
                out.push_str(&action.render_json());
                let _ = write!(out, ",\"expected_generation\":{expected_generation}");
            }
            Self::Rollback {
                txn,
                expected_generation,
            } => {
                let _ = write!(
                    out,
                    ",\"txn\":{txn},\"expected_generation\":{expected_generation}"
                );
            }
        }
        out.push('}');
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RequestError {
    pub code: ControlErrorCode,
    pub op: &'static str,
}

fn request_error(code: ControlErrorCode, op: &'static str) -> RequestError {
    RequestError { code, op }
}

// ---------------------------------------------------------------------------
// Canonical response schemas (single source for names/kinds/required/bounds).
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldDef {
    pub name: &'static str,
    pub kind: &'static str,
    pub required: bool,
    pub max: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchemaDef {
    pub name: &'static str,
    pub fields: &'static [FieldDef],
}

const fn f(name: &'static str, kind: &'static str) -> FieldDef {
    FieldDef {
        name,
        kind,
        required: true,
        max: 0,
    }
}

const fn fo(name: &'static str, kind: &'static str) -> FieldDef {
    FieldDef {
        name,
        kind,
        required: false,
        max: 0,
    }
}

const fn fm(name: &'static str, kind: &'static str, max: u32) -> FieldDef {
    FieldDef {
        name,
        kind,
        required: true,
        max,
    }
}

pub const CAPABILITY_OPERATION_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_operation",
    fields: &[
        f("name", "label"),
        f("permission", "label"),
        f("read_only", "bool"),
        f("requires_expected_generation", "bool"),
        f("response_bound_bytes", "u64"),
        f("transport", "label"),
        fm("description", "text", 256),
    ],
};

pub const CAPABILITY_ACTION_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_action",
    fields: &[
        f("name", "label"),
        f("permission", "label"),
        f("reversible", "bool"),
        f("target_workspace_min", "u64"),
        f("target_workspace_max", "u64"),
        f("requires_expected_generation", "bool"),
        f("requires_wm", "bool"),
        f("requires_unlocked", "bool"),
        f("reverse_action", "label"),
        fm("description", "text", 256),
    ],
};

pub const CAPABILITY_LIMITS_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_limits",
    fields: &[
        f("max_request_bytes", "u64"),
        f("max_response_bytes", "u64"),
        f("max_capabilities_bytes", "u64"),
        f("max_inspect_bytes", "u64"),
        f("max_events_bytes", "u64"),
        f("max_mutation_response_bytes", "u64"),
        f("max_event_records", "u64"),
        f("max_transaction_history", "u64"),
        f("max_scene_layers", "u64"),
        f("max_windows", "u64"),
    ],
};

pub const CAPABILITY_GENERATION_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_generation",
    fields: &[
        f("counter", "label"),
        f("property", "label"),
        f("inspect", "label"),
        f("precondition", "label"),
        f("stale_error", "label"),
        f("validate_prediction", "label"),
        f("presentation", "label"),
    ],
};

pub const CAPABILITY_SCHEMA_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_schema",
    fields: &[f("name", "label"), f("fields", "array")],
};

pub const CAPABILITIES_SCHEMA: SchemaDef = SchemaDef {
    name: "capabilities",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("operations", "array"),
        f("actions", "array"),
        f("unsupported_actions", "array"),
        f("permissions", "array"),
        f("constraints", "array"),
        f("limits", "object"),
        f("generation", "object"),
        f("schemas", "array"),
        f("unsupported", "array"),
    ],
};

pub const RECT_SCHEMA: SchemaDef = SchemaDef {
    name: "rect",
    fields: &[
        f("x", "i64"),
        f("y", "i64"),
        f("width", "u64"),
        f("height", "u64"),
    ],
};

pub const WORKSPACE_ENTRY_SCHEMA: SchemaDef = SchemaDef {
    name: "workspace_entry",
    fields: &[
        f("id", "u64"),
        f("active", "bool"),
        f("focus", "null_label"),
        f("window_count", "u64"),
        f("visible_count", "u64"),
        f("order", "array"),
    ],
};

pub const WINDOW_ENTRY_SCHEMA: SchemaDef = SchemaDef {
    name: "window_entry",
    fields: &[
        f("key", "label"),
        f("workspace", "u64"),
        f("index", "u64"),
        f("x", "i64"),
        f("y", "i64"),
        f("width", "u64"),
        f("height", "u64"),
        f("src_width", "u64"),
        f("src_height", "u64"),
        f("configured_width", "u64"),
        f("configured_height", "u64"),
        f("configured_active", "bool"),
        f("focused", "bool"),
        f("visible", "bool"),
        f("scene_present", "bool"),
        f("scene_generation", "u64"),
        f("app_id", "text"),
        f("title", "text"),
    ],
};

pub const INSPECT_WORKSPACE_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_workspace",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("workspace", "u64"),
        f("workspace_count", "u64"),
        f("focus", "null_label"),
        f("usable_area", "object"),
        f("metadata_policy", "label"),
        f("windows_total", "u64"),
        f("windows_emitted", "u64"),
        f("truncated", "bool"),
        f("workspaces", "array"),
        f("windows", "array"),
    ],
};

pub const SCENE_LAYER_SCHEMA: SchemaDef = SchemaDef {
    name: "scene_layer",
    fields: &[
        f("stack_index", "u64"),
        f("surface", "label"),
        f("kind", "label"),
        f("x", "i64"),
        f("y", "i64"),
        f("tile_width", "u64"),
        f("tile_height", "u64"),
        f("src_width", "u64"),
        f("src_height", "u64"),
        f("generation", "u64"),
        f("snapshot_id", "u64"),
        f("visible", "bool"),
    ],
};

pub const INSPECT_SCENE_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_scene",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("scene_generation", "u64"),
        f("scene_acked_generation", "u64"),
        f("presented_seq", "u64"),
        f("locked", "bool"),
        f("visible_count", "u64"),
        f("retained_count", "u64"),
        f("hidden_retained", "u64"),
        f("truncated", "bool"),
        f("layers", "array"),
    ],
};

pub const INSPECT_RENDERER_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_renderer",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("presentation_mode", "label"),
        f("worker_presenter", "label"),
        f("presenter_preferred", "label"),
        f("worker_phase", "label"),
        f("worker_epoch", "u64"),
        f("output_epoch", "u64"),
        f("worker_spawns", "u64"),
        f("worker_spawn_refusals", "u64"),
        f("worker_restarts", "u64"),
        f("worker_consecutive_failures", "u64"),
        f("worker_retired", "u64"),
        f("worker_retired_cap", "u64"),
        f("presenter_transitions", "u64"),
        f("presenter_failures", "u64"),
        f("fallback_used", "bool"),
        f("fallback_reason", "label"),
        f("fallback_epoch", "u64"),
        f("fallback_threshold", "u64"),
        f("fallback_failures_in_window", "u64"),
        f("fallback_window_ms", "u64"),
        f("fallback_budget", "u64"),
        f("wm_enabled", "bool"),
        f("scene_generation", "u64"),
        f("scene_acked_generation", "u64"),
    ],
};

pub const INSPECT_RESOURCES_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_resources",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("snapshots", "u64"),
        f("live_snapshot_bytes", "u64"),
        f("snapshot_budget_bytes", "u64"),
        f("snapshot_transport", "label"),
        f("in_flight", "u64"),
        f("pending_callbacks", "u64"),
        f("pending_removes", "u64"),
        f("pending_scene_callbacks", "u64"),
        f("scene_pending", "bool"),
        f("restoring", "bool"),
        f("arena_bytes", "u64"),
        f("arena_free_bytes", "u64"),
        f("arena_allocations", "u64"),
        f("arena_reuses", "u64"),
        f("arena_retiring_slots", "u64"),
        f("arena_quarantine_reclaims", "u64"),
        f("arena_direct_reclaims", "u64"),
        f("reader_epoch_entries", "u64"),
        f("accepted_connections", "u64"),
        f("active_connections", "u64"),
        f("retired_workers", "u64"),
        f("quarantine_refusals", "u64"),
        f("quarantine_hold", "bool"),
    ],
};

pub const INSPECT_POLICIES_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_policies",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("wm_enabled", "bool"),
        f("workspace_count", "u64"),
        f("snapshot_transport", "label"),
        f("snapshot_budget_bytes", "u64"),
        f("fallback_threshold", "u64"),
        f("fallback_window_ms", "u64"),
        f("fallback_budget", "u64"),
        f("lock_phase", "label"),
        f("locked", "bool"),
        f("lock_outputs", "u64"),
        f("lock_outputs_committed", "u64"),
        f("lock_outputs_secure_verified", "u64"),
        f("lock_required_generation", "u64"),
        f("trusted_locker_policy", "label"),
        f("trusted_lockers", "u64"),
        f("input_source_policy", "label"),
        f("input_source_enabled", "bool"),
        f("input_source_trusted_sources", "u64"),
        f("theme_source", "label"),
    ],
};

pub const INSPECT_RECOVERY_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_recovery",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("worker_epoch", "u64"),
        f("output_epoch", "u64"),
        f("fault_last_class", "label"),
        f("recovery_in_progress", "bool"),
        f("recovery_last_event", "label"),
        f("recovery_last_event_seq", "u64"),
        f("recovery_last_event_gen", "u64"),
        f("recovery_last_event_epoch", "u64"),
        f("last_detect_us", "u64"),
        f("last_recover_us", "u64"),
        f("restore_watermark", "u64"),
        f("presenter_transitions", "u64"),
        f("presenter_failures", "u64"),
        f("fallback_used", "bool"),
        f("fallback_reason", "label"),
        f("journal_capacity", "u64"),
        f("journal_total", "u64"),
        f("journal_stored", "u64"),
        f("journal_dropped", "u64"),
        f("journal_last_seq", "u64"),
    ],
};

pub const INSPECT_METRICS_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_metrics",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("uptime_ms", "u64"),
        f("commits", "u64"),
        f("rejected_commits", "u64"),
        f("stale_rejected", "u64"),
        f("duplicates_ignored", "u64"),
        f("accepted_connections", "u64"),
        f("active_connections", "u64"),
        f("worker_spawns", "u64"),
        f("worker_restarts", "u64"),
        f("worker_full_recomposes", "u64"),
        f("worker_damage_recomposes", "u64"),
        f("worker_skipped_composes", "u64"),
        f("worker_reused_layers", "u64"),
        f("worker_composed_pixels", "u64"),
        f("wm_commands", "u64"),
        f("wm_tx_accepted", "u64"),
        f("wm_tx_deferred", "u64"),
        f("wm_tx_coalesced", "u64"),
        f("wm_tx_pending", "bool"),
        f("hidden_commits", "u64"),
        f("ipc_messages", "u64"),
        f("ipc_fds_passed", "u64"),
        f("snapshots_created", "u64"),
        f("snapshot_bytes_copied", "u64"),
        f("control_accepted", "u64"),
        f("control_reaped", "u64"),
        f("control_pending", "u64"),
        f("control_applied", "u64"),
        f("control_rejected", "u64"),
        f("control_rolled_back", "u64"),
        f("control_rollback_rejected", "u64"),
        f("control_presented", "u64"),
        f("control_history_stored", "u64"),
        f("control_history_dropped", "u64"),
    ],
};

pub const SURFACE_EXPLAIN_SCHEMA: SchemaDef = SchemaDef {
    name: "surface_explain",
    fields: &[
        f("decision_codes", "array"),
        f("hidden_reason", "label"),
        f("tile_rect_verified", "bool"),
        f("tile_rect", "object"),
        f("focus_verified", "bool"),
        f("focus_reason", "label"),
        f("configure_verified", "bool"),
        f("configured_width", "u64"),
        f("configured_height", "u64"),
        f("configured_active", "bool"),
        f("configure_matches_tile", "bool"),
        f("buffer_verified", "bool"),
        f("buffer_transport", "label"),
        f("snapshot_id", "u64"),
        f("layer_generation", "u64"),
        f("stacking_verified", "bool"),
        f("stack_index", "u64"),
        f("present_verified", "bool"),
        f("scene_generation", "u64"),
        f("scene_acked_generation", "u64"),
        f("unavailable", "array"),
    ],
};

pub const INSPECT_SURFACE_SCHEMA: SchemaDef = SchemaDef {
    name: "inspect_surface",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("target", "label"),
        f("surface", "label"),
        f("tracked", "bool"),
        f("wm_enabled", "bool"),
        f("locked", "bool"),
        f("metadata_policy", "label"),
        fo("workspace", "u64"),
        fo("index", "u64"),
        fo("x", "i64"),
        fo("y", "i64"),
        fo("width", "u64"),
        fo("height", "u64"),
        fo("src_width", "u64"),
        fo("src_height", "u64"),
        fo("focused", "bool"),
        fo("visible", "bool"),
        fo("scene_present", "bool"),
        fo("scene_generation", "u64"),
        fo("configured_width", "u64"),
        fo("configured_height", "u64"),
        fo("configured_active", "bool"),
        fo("stack_index", "u64"),
        fo("app_id", "text"),
        fo("title", "text"),
        fo("explain", "object"),
    ],
};

pub const EVENT_RECORD_SCHEMA: SchemaDef = SchemaDef {
    name: "event_record",
    fields: &[
        f("seq", "u64"),
        f("epoch", "u64"),
        f("generation", "u64"),
        f("kind", "label"),
        f("a", "u64"),
        f("b", "u64"),
        f("c", "u64"),
        f("d", "u64"),
        fo("action", "label"),
        fo("outcome", "label"),
        fo("event", "label"),
        fo("txn", "u64"),
        fo("target_txn", "u64"),
        fo("scene_generation", "u64"),
        fo("from", "label"),
        fo("to", "label"),
        fo("reason", "label"),
        fo("new_txn", "u64"),
    ],
};

pub const EVENTS_SCHEMA: SchemaDef = SchemaDef {
    name: "events",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("since", "u64"),
        f("capacity", "u64"),
        f("oldest_sequence", "u64"),
        f("newest_sequence", "u64"),
        f("dropped_total", "u64"),
        f("missed", "u64"),
        f("resync_required", "bool"),
        f("has_more", "bool"),
        f("returned", "u64"),
        f("events", "array"),
    ],
};

pub const ACTION_SCHEMA: SchemaDef = SchemaDef {
    name: "action",
    fields: &[f("action", "label"), fo("target_workspace", "u64")],
};

pub const DELTA_WINDOW_SCHEMA: SchemaDef = SchemaDef {
    name: "delta_window",
    fields: &[
        f("key", "label"),
        f("index", "u64"),
        f("x", "i64"),
        f("y", "i64"),
        f("width", "u64"),
        f("height", "u64"),
        f("focused", "bool"),
        f("visible", "bool"),
        f("configured_width", "u64"),
        f("configured_height", "u64"),
        f("configured_active", "bool"),
    ],
};

pub const DELTA_WORKSPACE_SCHEMA: SchemaDef = SchemaDef {
    name: "delta_workspace",
    fields: &[
        f("id", "u64"),
        f("order_before", "array"),
        f("order_after", "array"),
        f("focus_before", "null_label"),
        f("focus_after", "null_label"),
        f("layout_after", "array"),
    ],
};

pub const DELTA_SCHEMA: SchemaDef = SchemaDef {
    name: "delta",
    fields: &[
        f("current_workspace_before", "u64"),
        f("current_workspace_after", "u64"),
        f("focus_before", "null_label"),
        f("focus_after", "null_label"),
        f("moved_window", "label"),
        f("from_workspace", "u64"),
        f("to_workspace", "u64"),
        f("from_index", "u64"),
        f("to_index", "u64"),
        f("visible_windows_after", "array"),
        f("workspaces", "array"),
    ],
};

pub const VALIDATE_SCHEMA: SchemaDef = SchemaDef {
    name: "validate",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("valid", "bool"),
        f("would_apply", "bool"),
        f("current_generation", "u64"),
        fo("expected_generation", "u64"),
        fo("predicted_generation", "u64"),
        fo("predicted_scene_generation", "u64"),
        f("action", "object"),
        f("validation_errors", "array"),
        fo("delta", "object"),
    ],
};

pub const APPLY_SCHEMA: SchemaDef = SchemaDef {
    name: "apply",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("txn", "u64"),
        f("status", "label"),
        f("action", "object"),
        f("committed_generation", "u64"),
        f("scene_generation", "u64"),
        f("presented_verified", "bool"),
        f("reversible", "bool"),
        f("history_capacity", "u64"),
        f("history_stored", "u64"),
        f("history_dropped", "u64"),
    ],
};

pub const ROLLBACK_SCHEMA: SchemaDef = SchemaDef {
    name: "rollback",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("txn", "u64"),
        f("rolled_back_txn", "u64"),
        f("status", "label"),
        f("committed_generation", "u64"),
        f("scene_generation", "u64"),
        f("presented_verified", "bool"),
        f("reversible", "bool"),
        f("history_capacity", "u64"),
        f("history_stored", "u64"),
        f("history_dropped", "u64"),
    ],
};

pub const ERROR_SCHEMA: SchemaDef = SchemaDef {
    name: "error",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("error", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        fo("expected_generation", "u64"),
        fo("current_generation", "u64"),
        fo("supported_actions", "array"),
    ],
};

pub const SCHEMAS: &[&SchemaDef] = &[
    &CAPABILITIES_SCHEMA,
    &CAPABILITY_OPERATION_SCHEMA,
    &CAPABILITY_ACTION_SCHEMA,
    &CAPABILITY_LIMITS_SCHEMA,
    &CAPABILITY_GENERATION_SCHEMA,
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

// ---------------------------------------------------------------------------
// Bounded JSON writer + schema-validating object builder.
// ---------------------------------------------------------------------------

pub fn push_json_string(out: &mut String, value: &str) {
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn valid_label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'_' | b'-' | b'.' | b':' | b'/' | b'=' | b',' | b'+')
        })
}

/// Validating canonical JSON object builder. Fields must appear in schema
/// order, all required fields must be present and every value kind/charset is
/// checked. Any internal mismatch fails closed (`Err`) instead of panicking.
pub struct SchemaBuilder {
    schema: &'static SchemaDef,
    out: String,
    cursor: usize,
    first: bool,
    failed: bool,
}

impl SchemaBuilder {
    pub fn new(schema: &'static SchemaDef) -> Self {
        Self {
            schema,
            out: String::new(),
            cursor: 0,
            first: true,
            failed: false,
        }
    }

    fn begin(&mut self, name: &str, kind: &str) -> bool {
        if self.failed {
            return false;
        }
        let fields = self.schema.fields;
        let mut index = None;
        for (i, field) in fields.iter().enumerate().skip(self.cursor) {
            if field.name == name {
                index = Some(i);
                break;
            }
        }
        let Some(index) = index else {
            self.failed = true;
            return false;
        };
        for field in &fields[self.cursor..index] {
            if field.required {
                self.failed = true;
                return false;
            }
        }
        let field = &fields[index];
        if field.kind != kind {
            self.failed = true;
            return false;
        }
        if !self.first {
            self.out.push(',');
        }
        self.first = false;
        self.out.push('"');
        self.out.push_str(name);
        self.out.push_str("\":");
        self.cursor = index + 1;
        true
    }

    pub fn u64(&mut self, name: &str, value: u64) -> &mut Self {
        if self.begin(name, "u64") {
            let _ = write!(self.out, "{value}");
        }
        self
    }

    pub fn i64(&mut self, name: &str, value: i64) -> &mut Self {
        if self.begin(name, "i64") {
            let _ = write!(self.out, "{value}");
        }
        self
    }

    pub fn bool(&mut self, name: &str, value: bool) -> &mut Self {
        if self.begin(name, "bool") {
            self.out.push_str(if value { "true" } else { "false" });
        }
        self
    }

    pub fn label(&mut self, name: &str, value: &str) -> &mut Self {
        if self.begin(name, "label") {
            if !valid_label(value) {
                self.failed = true;
            } else {
                push_json_string(&mut self.out, value);
            }
        }
        self
    }

    pub fn null_label(&mut self, name: &str, value: Option<&str>) -> &mut Self {
        if self.begin(name, "null_label") {
            match value {
                Some(value) if valid_label(value) => push_json_string(&mut self.out, value),
                Some(_) => self.failed = true,
                None => self.out.push_str("null"),
            }
        }
        self
    }

    pub fn text(&mut self, name: &str, value: &str) -> &mut Self {
        if self.begin(name, "text") {
            let max = self
                .schema
                .fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.max)
                .unwrap_or(0) as usize;
            if (max > 0 && value.len() > max) || value.len() > 1024 {
                self.failed = true;
            } else {
                push_json_string(&mut self.out, value);
            }
        }
        self
    }

    pub fn raw(&mut self, name: &str, kind: &str, raw: &str) -> &mut Self {
        if self.begin(name, kind) {
            self.out.push_str(raw);
        }
        self
    }

    pub fn array_objects(&mut self, name: &str, items: &[String]) -> &mut Self {
        if self.begin(name, "array") {
            self.out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    self.out.push(',');
                }
                self.out.push_str(item);
            }
            self.out.push(']');
        }
        self
    }

    pub fn array_labels(&mut self, name: &str, items: &[&str]) -> &mut Self {
        if self.begin(name, "array") {
            self.out.push('[');
            let mut ok = true;
            for (index, item) in items.iter().enumerate() {
                if !valid_label(item) {
                    ok = false;
                    break;
                }
                if index > 0 {
                    self.out.push(',');
                }
                push_json_string(&mut self.out, item);
            }
            if !ok {
                self.failed = true;
                return self;
            }
            self.out.push(']');
        }
        self
    }

    pub fn finish(mut self) -> Result<String, String> {
        if self.failed {
            return Err("schema builder failed".to_string());
        }
        for field in &self.schema.fields[self.cursor..] {
            if field.required {
                return Err(format!(
                    "schema {} missing required field {}",
                    self.schema.name, field.name
                ));
            }
        }
        self.out.insert(0, '{');
        self.out.push('}');
        Ok(self.out)
    }
}

// ---------------------------------------------------------------------------
// Canonical capabilities renderer.
// ---------------------------------------------------------------------------

pub fn render_capabilities() -> String {
    let mut operation_items = Vec::new();
    for op in OPERATIONS {
        let mut b = SchemaBuilder::new(&CAPABILITY_OPERATION_SCHEMA);
        b.label("name", op.name);
        b.label("permission", op.permission);
        b.bool("read_only", op.read_only);
        b.bool(
            "requires_expected_generation",
            op.requires_expected_generation,
        );
        b.u64("response_bound_bytes", op.response_bound_bytes as u64);
        b.label("transport", op.transport);
        b.text("description", op.description);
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
        b.bool(
            "requires_expected_generation",
            action.requires_expected_generation,
        );
        b.bool("requires_wm", action.requires_wm);
        b.bool("requires_unlocked", action.requires_unlocked);
        b.label("reverse_action", action.reverse_action);
        b.text("description", action.description);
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
            "property" => {
                generation.label("property", value);
            }
            "inspect" => {
                generation.label("inspect", value);
            }
            "precondition" => {
                generation.label("precondition", value);
            }
            "stale_error" => {
                generation.label("stale_error", value);
            }
            "validate_prediction" => {
                generation.label("validate_prediction", value);
            }
            "presentation" => {
                generation.label("presentation", value);
            }
            _ => {}
        }
    }
    let generation_json = generation.finish().unwrap_or_else(|_| "{}".to_string());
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
    b.array_labels("constraints", &constraints);
    b.raw("limits", "object", &limits_json);
    b.raw("generation", "object", &generation_json);
    b.array_objects("schemas", &schema_items);
    b.array_labels("unsupported", &unsupported);
    b.finish().unwrap_or_else(|_| {
        format!(
            "{{\"ok\":false,\"protocol\":\"{CONTROL_PROTOCOL}\",\"protocol_version\":{CONTROL_PROTOCOL_VERSION},\"op\":\"capabilities\",\"error\":\"internal_error\"}}"
        )
    })
}

/// Canonical bounded error response.
pub fn render_error_json(
    op: &str,
    code: ControlErrorCode,
    session_id: &str,
    generation: u64,
    expected_generation: Option<u64>,
    current_generation: Option<u64>,
    include_supported_actions: bool,
) -> String {
    let mut b = SchemaBuilder::new(&ERROR_SCHEMA);
    b.bool("ok", false);
    b.label("protocol", CONTROL_PROTOCOL);
    b.u64("protocol_version", u64::from(CONTROL_PROTOCOL_VERSION));
    let op_label = if valid_label(op) { op } else { "unknown" };
    b.label("op", op_label);
    b.label("error", code.code());
    b.label("authority_session_id", session_id);
    b.u64("authority_state_generation", generation);
    if let Some(expected) = expected_generation {
        b.u64("expected_generation", expected);
    }
    if let Some(current) = current_generation {
        b.u64("current_generation", current);
    }
    if include_supported_actions {
        let supported: Vec<&str> = ACTIONS.iter().map(|action| action.name).collect();
        b.array_labels("supported_actions", &supported);
    }
    b.finish().unwrap_or_else(|_| {
        format!(
            "{{\"ok\":false,\"protocol\":\"{CONTROL_PROTOCOL}\",\"protocol_version\":{CONTROL_PROTOCOL_VERSION},\"op\":\"unknown\",\"error\":\"internal_error\",\"authority_session_id\":\"{session_id}\",\"authority_state_generation\":{generation}}}"
        )
    })
}

// ---------------------------------------------------------------------------
// Bounded JSON parser (requests + CLI response validation/human rendering).
// ---------------------------------------------------------------------------

const MAX_JSON_DEPTH: usize = 12;
const MAX_JSON_ITEMS: usize = 4096;
const MAX_JSON_STRING_BYTES: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    U64(u64),
    I64(i64),
    Str(String),
    Array(Vec<JsonValue>),
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    pub fn field(&self, name: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries
                .iter()
                .find_map(|(key, value)| (key == name).then_some(value)),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            JsonValue::U64(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::I64(value) => Some(*value),
            JsonValue::U64(value) => i64::try_from(*value).ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::Str(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, JsonValue)]> {
        match self {
            JsonValue::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    items: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
            items: 0,
        }
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        Some(b)
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.bump() == Some(byte) {
            Ok(())
        } else {
            Err("unexpected JSON token".to_string())
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, String> {
        if depth > MAX_JSON_DEPTH {
            return Err("JSON depth bound exceeded".to_string());
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'"') => self.parse_string().map(JsonValue::Str),
            Some(b't') => self.parse_literal("true", JsonValue::Bool(true)),
            Some(b'f') => self.parse_literal("false", JsonValue::Bool(false)),
            Some(b'n') => self.parse_literal("null", JsonValue::Null),
            Some(b'-') | Some(b'0'..=b'9') => self.parse_number(),
            _ => Err("unexpected JSON value".to_string()),
        }
    }

    fn parse_literal(&mut self, text: &str, value: JsonValue) -> Result<JsonValue, String> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err("malformed JSON literal".to_string())
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        let negative = self.peek() == Some(b'-');
        if negative {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        let digits = &self.bytes[digits_start..self.pos];
        if digits.is_empty() || digits.len() > 20 {
            return Err("malformed JSON number".to_string());
        }
        if matches!(self.peek(), Some(b'.') | Some(b'e') | Some(b'E')) {
            return Err("non-integer JSON number rejected".to_string());
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| "invalid number bytes".to_string())?;
        if negative {
            let value: i64 = text
                .parse()
                .map_err(|_| "JSON integer out of range".to_string())?;
            Ok(JsonValue::I64(value))
        } else {
            let value: u64 = text
                .parse()
                .map_err(|_| "JSON integer out of range".to_string())?;
            Ok(JsonValue::U64(value))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let b = self
                .bump()
                .ok_or_else(|| "unterminated JSON string".to_string())?;
            match b {
                b'"' => break,
                b'\\' => {
                    let esc = self
                        .bump()
                        .ok_or_else(|| "unterminated JSON escape".to_string())?;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDFFF).contains(&code) {
                                return Err("surrogate JSON escape rejected".to_string());
                            }
                            let ch = char::from_u32(code)
                                .ok_or_else(|| "invalid Unicode escape".to_string())?;
                            out.push(ch);
                        }
                        _ => return Err("invalid JSON escape".to_string()),
                    }
                }
                0x00..=0x1f => return Err("control byte in JSON string".to_string()),
                _ => {
                    // Copy one UTF-8 scalar value; validate continuation bytes.
                    let start = self.pos - 1;
                    let len = utf8_len(b);
                    if len == 0 {
                        return Err("invalid UTF-8 in JSON string".to_string());
                    }
                    if start + len > self.bytes.len() {
                        return Err("truncated UTF-8 in JSON string".to_string());
                    }
                    let text = std::str::from_utf8(&self.bytes[start..start + len])
                        .map_err(|_| "invalid UTF-8 in JSON string".to_string())?;
                    self.pos = start + len;
                    out.push_str(text);
                }
            }
            if out.len() > MAX_JSON_STRING_BYTES {
                return Err("JSON string bound exceeded".to_string());
            }
        }
        Ok(out)
    }

    fn parse_hex4(&mut self) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..4 {
            let b = self
                .bump()
                .ok_or_else(|| "truncated Unicode escape".to_string())?;
            let digit = match b {
                b'0'..=b'9' => u32::from(b - b'0'),
                b'a'..=b'f' => u32::from(b - b'a' + 10),
                b'A'..=b'F' => u32::from(b - b'A' + 10),
                _ => return Err("invalid Unicode escape".to_string()),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn count_item(&mut self) -> Result<(), String> {
        self.items += 1;
        if self.items > MAX_JSON_ITEMS {
            Err("JSON item bound exceeded".to_string())
        } else {
            Ok(())
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            self.count_item()?;
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b']') => break,
                _ => return Err("malformed JSON array".to_string()),
            }
        }
        Ok(JsonValue::Array(items))
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, String> {
        self.expect(b'{')?;
        let mut entries: Vec<(String, JsonValue)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(entries));
        }
        loop {
            self.count_item()?;
            self.skip_ws();
            let key = self.parse_string()?;
            if entries.iter().any(|(existing, _)| existing == &key) {
                return Err("duplicate JSON key".to_string());
            }
            self.skip_ws();
            self.expect(b':')?;
            let value = self.parse_value(depth)?;
            entries.push((key, value));
            self.skip_ws();
            match self.bump() {
                Some(b',') => continue,
                Some(b'}') => break,
                _ => return Err("malformed JSON object".to_string()),
            }
        }
        Ok(JsonValue::Object(entries))
    }
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first & 0xE0 == 0xC0 {
        2
    } else if first & 0xF0 == 0xE0 {
        3
    } else if first & 0xF8 == 0xF0 {
        4
    } else {
        0
    }
}

/// Parse one bounded JSON document. Rejects oversized input, duplicate keys,
/// non-integer numbers, excessive depth/items and control bytes in strings.
pub fn parse_json(input: &str, max_bytes: usize) -> Result<JsonValue, String> {
    if input.len() > max_bytes {
        return Err("JSON input bound exceeded".to_string());
    }
    let mut parser = JsonParser::new(input);
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err("trailing data after JSON value".to_string());
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Closed request/action parsing.
// ---------------------------------------------------------------------------

fn check_keys(value: &JsonValue, allowed: &[&str]) -> Result<(), ()> {
    let Some(entries) = value.as_object() else {
        return Err(());
    };
    for (key, _) in entries {
        if !allowed.contains(&key.as_str()) {
            return Err(());
        }
    }
    Ok(())
}

pub fn parse_surface_ref(value: &str) -> Result<SurfaceRef, String> {
    if value.is_empty() || value.len() > 41 {
        return Err("invalid surface key length".to_string());
    }
    let mut parts = value.split(':');
    let conn = parts
        .next()
        .ok_or_else(|| "invalid surface key".to_string())?;
    let surf = parts
        .next()
        .ok_or_else(|| "invalid surface key".to_string())?;
    if parts.next().is_some() || conn.is_empty() || surf.is_empty() {
        return Err("invalid surface key".to_string());
    }
    if !conn.bytes().all(|b| b.is_ascii_digit()) || !surf.bytes().all(|b| b.is_ascii_digit()) {
        return Err("invalid surface key".to_string());
    }
    let connection: u64 = conn
        .parse()
        .map_err(|_| "invalid surface connection".to_string())?;
    let surface: u64 = surf.parse().map_err(|_| "invalid surface id".to_string())?;
    Ok(SurfaceRef {
        connection,
        surface,
    })
}

fn parse_action_value(value: &JsonValue) -> Result<ControlAction, ControlErrorCode> {
    let Some(entries) = value.as_object() else {
        return Err(ControlErrorCode::InvalidAction);
    };
    let mut action_name: Option<&str> = None;
    let mut target: Option<u64> = None;
    for (key, val) in entries {
        match key.as_str() {
            "action" => {
                action_name = Some(val.as_str().ok_or(ControlErrorCode::InvalidAction)?);
            }
            "target_workspace" => {
                target = Some(val.as_u64().ok_or(ControlErrorCode::InvalidTarget)?);
            }
            _ => return Err(ControlErrorCode::InvalidAction),
        }
    }
    let Some(action_name) = action_name else {
        return Err(ControlErrorCode::InvalidAction);
    };
    if !ACTIONS.iter().any(|def| def.name == action_name) {
        return Err(ControlErrorCode::UnsupportedAction);
    }
    match action_name {
        "layout.move_focused_window" => {
            let target = target.ok_or(ControlErrorCode::InvalidAction)?;
            if !(1..=3).contains(&target) {
                return Err(ControlErrorCode::InvalidTarget);
            }
            Ok(ControlAction::MoveFocusedWindow {
                target_workspace: target,
            })
        }
        _ => Err(ControlErrorCode::UnsupportedAction),
    }
}

/// Parse a standalone action JSON object (CLI `validate`/`apply` input).
pub fn parse_action_json(input: &str) -> Result<ControlAction, ControlErrorCode> {
    let value =
        parse_json(input, MAX_ACTION_JSON_BYTES).map_err(|_| ControlErrorCode::InvalidAction)?;
    parse_action_value(&value)
}

/// Parse the `control` wire request JSON into a closed typed command.
pub fn parse_request_json(input: &str) -> Result<ControlCommand, RequestError> {
    let value = parse_json(input, MAX_CONTROL_REQUEST_BYTES)
        .map_err(|_| request_error(ControlErrorCode::InvalidRequest, "unknown"))?;
    let Some(entries) = value.as_object() else {
        return Err(request_error(ControlErrorCode::InvalidRequest, "unknown"));
    };
    let mut op: Option<&str> = None;
    for (key, val) in entries {
        if key == "op" {
            op = Some(
                val.as_str()
                    .ok_or_else(|| request_error(ControlErrorCode::InvalidRequest, "unknown"))?,
            );
        }
    }
    let op_label = match op {
        Some("capabilities") => "capabilities",
        Some("inspect") => "inspect",
        Some("events") => "events",
        Some("validate") => "validate",
        Some("apply") => "apply",
        Some("rollback") => "rollback",
        _ => "unknown",
    };
    let err = |code: ControlErrorCode| request_error(code, op_label);
    if let Some(version) = value.field("protocol_version") {
        let version = version
            .as_u64()
            .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
        if version != u64::from(CONTROL_PROTOCOL_VERSION) {
            return Err(err(ControlErrorCode::UnsupportedVersion));
        }
    }
    let op = op.ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
    match op {
        "capabilities" => {
            if check_keys(&value, &["protocol_version", "op"]).is_err() {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            Ok(ControlCommand::Capabilities)
        }
        "inspect" => {
            if check_keys(
                &value,
                &["protocol_version", "op", "target", "surface", "explain"],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let target = value
                .field("target")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| err(ControlErrorCode::InvalidTarget))?;
            let inspect = match target {
                "workspace" | "workspaces" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Workspace
                }
                "scene" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Scene
                }
                "renderer" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Renderer
                }
                "resources" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Resources
                }
                "policies" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Policies
                }
                "recovery" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Recovery
                }
                "metrics" => {
                    if value.field("surface").is_some() || value.field("explain").is_some() {
                        return Err(err(ControlErrorCode::InvalidRequest));
                    }
                    InspectTarget::Metrics
                }
                "surface" => {
                    let surface = value
                        .field("surface")
                        .and_then(JsonValue::as_str)
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
                    let surface = parse_surface_ref(surface)
                        .map_err(|_| err(ControlErrorCode::InvalidTarget))?;
                    let explain = match value.field("explain") {
                        Some(v) => v
                            .as_bool()
                            .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                        None => false,
                    };
                    InspectTarget::Surface { surface, explain }
                }
                _ => return Err(err(ControlErrorCode::InvalidTarget)),
            };
            Ok(ControlCommand::Inspect { target: inspect })
        }
        "events" => {
            if check_keys(&value, &["protocol_version", "op", "since"]).is_err() {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let since = match value.field("since") {
                Some(v) => v
                    .as_u64()
                    .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                None => 0,
            };
            Ok(ControlCommand::Events { since })
        }
        "validate" => {
            if check_keys(
                &value,
                &["protocol_version", "op", "action", "expected_generation"],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let action = value
                .field("action")
                .ok_or_else(|| err(ControlErrorCode::InvalidAction))?;
            let action = parse_action_value(action).map_err(&err)?;
            let expected_generation = match value.field("expected_generation") {
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                ),
                None => None,
            };
            Ok(ControlCommand::Validate {
                action,
                expected_generation,
            })
        }
        "apply" => {
            if check_keys(
                &value,
                &["protocol_version", "op", "action", "expected_generation"],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let action = value
                .field("action")
                .ok_or_else(|| err(ControlErrorCode::InvalidAction))?;
            let action = parse_action_value(action).map_err(&err)?;
            let expected_generation = value
                .field("expected_generation")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            Ok(ControlCommand::Apply {
                action,
                expected_generation,
            })
        }
        "rollback" => {
            if check_keys(
                &value,
                &["protocol_version", "op", "txn", "expected_generation"],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let txn = value
                .field("txn")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            let expected_generation = value
                .field("expected_generation")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            Ok(ControlCommand::Rollback {
                txn,
                expected_generation,
            })
        }
        _ => Err(err(ControlErrorCode::InvalidRequest)),
    }
}

/// Validate that a CLI-received response is a bounded canonical envelope.
pub fn validate_response_envelope(response: &str) -> Result<JsonValue, String> {
    let value = parse_json(response, MAX_CONTROL_RESPONSE_BYTES)?;
    let entries = value
        .as_object()
        .ok_or_else(|| "control response is not a JSON object".to_string())?;
    let mut seen_ok = false;
    let mut seen_protocol = false;
    let mut seen_version = false;
    for (key, val) in entries {
        match key.as_str() {
            "ok" => {
                val.as_bool()
                    .ok_or_else(|| "response ok is not a bool".to_string())?;
                seen_ok = true;
            }
            "protocol" => {
                if val.as_str() != Some(CONTROL_PROTOCOL) {
                    return Err("response protocol mismatch".to_string());
                }
                seen_protocol = true;
            }
            "protocol_version" => {
                if val.as_u64() != Some(u64::from(CONTROL_PROTOCOL_VERSION)) {
                    return Err("response protocol_version mismatch".to_string());
                }
                seen_version = true;
            }
            _ => {}
        }
    }
    if !seen_ok || !seen_protocol || !seen_version {
        return Err("response missing canonical envelope".to_string());
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Pure action simulation shared by validate and apply.
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct ActionSimulation {
    pub before: Wm,
    pub after: Wm,
    pub moved_window: SurfaceKey,
    pub from_workspace: usize,
    pub to_workspace: usize,
    pub from_index: usize,
    pub to_index: usize,
}

/// Apply a closed action to a cloned WM state without touching authority state.
pub fn simulate_action(
    action: ControlAction,
    wm: &Wm,
) -> Result<ActionSimulation, ControlErrorCode> {
    match action {
        ControlAction::MoveFocusedWindow { target_workspace } => {
            if !(1..=3).contains(&target_workspace) {
                return Err(ControlErrorCode::InvalidTarget);
            }
            let target = (target_workspace - 1) as usize;
            let from_workspace = wm.current_workspace();
            if target == from_workspace {
                return Err(ControlErrorCode::SameWorkspace);
            }
            let moved = wm.focused().ok_or(ControlErrorCode::NoFocusedWindow)?;
            let from_index = wm
                .workspace_windows(from_workspace)
                .iter()
                .position(|key| *key == moved)
                .ok_or(ControlErrorCode::NoFocusedWindow)?;
            let to_index = wm.workspace_windows(target).len();
            let before = wm.clone();
            let mut after = wm.clone();
            if !after.move_focused_to_workspace(target) {
                return Err(ControlErrorCode::NoFocusedWindow);
            }
            if after.workspace_of(moved) != Some(target) {
                return Err(ControlErrorCode::NoFocusedWindow);
            }
            Ok(ActionSimulation {
                before,
                after,
                moved_window: moved,
                from_workspace,
                to_workspace: target,
                from_index,
                to_index,
            })
        }
    }
}

/// Structural WM layout equality used for rollback supersession checks. Live
/// consumed-shortcut key tracking is intentionally ignored.
pub fn wm_layout_equal(a: &Wm, b: &Wm) -> bool {
    if a.current_workspace() != b.current_workspace() || a.window_count() != b.window_count() {
        return false;
    }
    for workspace in 0..super::wm::WORKSPACE_COUNT {
        if a.workspace_windows(workspace) != b.workspace_windows(workspace)
            || a.focused_in(workspace) != b.focused_in(workspace)
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::wm::Wm;

    #[test]
    fn capabilities_are_bounded_canonical_and_closed() {
        let caps = render_capabilities();
        assert!(caps.len() <= MAX_CAPABILITIES_BYTES);
        let value = validate_response_envelope(&caps).expect("valid capabilities envelope");
        assert_eq!(
            value.field("op").and_then(JsonValue::as_str),
            Some("capabilities")
        );
        let ops = value
            .field("operations")
            .and_then(JsonValue::as_array)
            .unwrap();
        let names: Vec<&str> = ops
            .iter()
            .filter_map(|op| op.field("name").and_then(JsonValue::as_str))
            .collect();
        assert_eq!(
            names,
            vec![
                "capabilities",
                "inspect",
                "events",
                "validate",
                "apply",
                "rollback"
            ]
        );
        let actions = value
            .field("actions")
            .and_then(JsonValue::as_array)
            .unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(
            actions[0].field("name").and_then(JsonValue::as_str),
            Some("layout.move_focused_window")
        );
        assert_eq!(
            actions[0].field("reversible").and_then(JsonValue::as_bool),
            Some(true)
        );
        let limits = value.field("limits").unwrap();
        assert_eq!(
            limits
                .field("max_event_records")
                .and_then(JsonValue::as_u64),
            Some(MAX_EVENT_RECORDS as u64)
        );
        assert!(
            value
                .field("unsupported")
                .unwrap()
                .as_array()
                .unwrap()
                .len()
                >= 5
        );
        assert!(!value
            .field("unsupported_actions")
            .unwrap()
            .as_array()
            .unwrap()
            .is_empty());
        let schemas = value
            .field("schemas")
            .and_then(JsonValue::as_array)
            .unwrap();
        assert!(schemas.len() >= 20);
    }

    #[test]
    fn request_and_action_parsing_is_closed_and_bounded() {
        let cmd = parse_request_json(
            &ControlCommand::Apply {
                action: ControlAction::MoveFocusedWindow {
                    target_workspace: 2,
                },
                expected_generation: 7,
            }
            .render_request_json(),
        )
        .expect("round trip apply");
        assert_eq!(
            cmd,
            ControlCommand::Apply {
                action: ControlAction::MoveFocusedWindow {
                    target_workspace: 2
                },
                expected_generation: 7
            }
        );
        let inspect = parse_request_json(
            &ControlCommand::Inspect {
                target: InspectTarget::Surface {
                    surface: SurfaceRef {
                        connection: 2,
                        surface: 7,
                    },
                    explain: true,
                },
            }
            .render_request_json(),
        )
        .expect("round trip surface inspect");
        assert_eq!(
            inspect,
            ControlCommand::Inspect {
                target: InspectTarget::Surface {
                    surface: SurfaceRef {
                        connection: 2,
                        surface: 7
                    },
                    explain: true
                }
            }
        );
        // Unknown fields, duplicate keys, wrong versions and unsupported
        // actions are rejected explicitly.
        let unknown = r#"{"op":"inspect","target":"scene","extra":1}"#;
        assert_eq!(
            parse_request_json(unknown).unwrap_err().code,
            ControlErrorCode::InvalidRequest
        );
        let duplicate = r#"{"op":"events","op":"events"}"#;
        assert_eq!(
            parse_request_json(duplicate).unwrap_err().code,
            ControlErrorCode::InvalidRequest
        );
        let version = r#"{"protocol_version":2,"op":"events","since":1}"#;
        assert_eq!(
            parse_request_json(version).unwrap_err().code,
            ControlErrorCode::UnsupportedVersion
        );
        let unsupported =
            r#"{"op":"apply","action":{"action":"config.set"},"expected_generation":1}"#;
        assert_eq!(
            parse_request_json(unsupported).unwrap_err().code,
            ControlErrorCode::UnsupportedAction
        );
        let bad_target = r#"{"op":"validate","action":{"action":"layout.move_focused_window","target_workspace":4}}"#;
        assert_eq!(
            parse_request_json(bad_target).unwrap_err().code,
            ControlErrorCode::InvalidTarget
        );
        let oversized = format!("{{\"op\":\"events\",\"since\":{}}}", "9".repeat(500));
        assert_eq!(
            parse_request_json(&oversized).unwrap_err().code,
            ControlErrorCode::InvalidRequest
        );
        assert_eq!(
            parse_action_json(
                r#"{"action":"layout.move_focused_window","target_workspace":1,"extra":1}"#
            ),
            Err(ControlErrorCode::InvalidAction)
        );
        assert_eq!(
            parse_action_json(r#"{"action":"layout.move_focused_window","target_workspace":2}"#),
            Ok(ControlAction::MoveFocusedWindow {
                target_workspace: 2
            })
        );
    }

    #[test]
    fn action_simulation_is_pure_and_deterministic() {
        let mut wm = Wm::new();
        let a = SurfaceKey {
            connection: crate::core::ConnectionId(1),
            surface: 1,
        };
        let b = SurfaceKey {
            connection: crate::core::ConnectionId(1),
            surface: 2,
        };
        wm.map_window(a, 320, 240);
        wm.map_window(b, 320, 240);
        let original = wm.clone();
        let sim = simulate_action(
            ControlAction::MoveFocusedWindow {
                target_workspace: 2,
            },
            &wm,
        )
        .expect("valid move");
        assert!(wm_layout_equal(&wm, &original));
        assert_eq!(sim.moved_window, b);
        assert_eq!(sim.from_workspace, 0);
        assert_eq!(sim.to_workspace, 1);
        assert_eq!(sim.from_index, 1);
        assert_eq!(sim.to_index, 0);
        assert_eq!(sim.after.workspace_of(b), Some(1));
        assert_eq!(sim.before.workspace_of(b), Some(0));
        assert_eq!(
            simulate_action(
                ControlAction::MoveFocusedWindow {
                    target_workspace: 1
                },
                &wm
            )
            .unwrap_err(),
            ControlErrorCode::SameWorkspace
        );
        let empty = Wm::new();
        assert_eq!(
            simulate_action(
                ControlAction::MoveFocusedWindow {
                    target_workspace: 2
                },
                &empty
            )
            .unwrap_err(),
            ControlErrorCode::NoFocusedWindow
        );
    }

    #[test]
    fn response_envelope_rejects_corrupt_and_hostile_input() {
        assert!(validate_response_envelope("not json").is_err());
        assert!(validate_response_envelope("[]").is_err());
        assert!(validate_response_envelope(
            r#"{"ok":true,"protocol":"other","protocol_version":1}"#
        )
        .is_err());
        assert!(validate_response_envelope(
            r#"{"ok":true,"protocol":"pikes-control","protocol_version":2}"#
        )
        .is_err());
        assert!(validate_response_envelope(r#"{"ok":true,"protocol":"pikes-control"}"#).is_err());
        let huge = format!(
            "{{\"ok\":true,\"protocol\":\"pikes-control\",\"protocol_version\":1,\"x\":\"{}\"}}",
            "a".repeat(MAX_CONTROL_RESPONSE_BYTES)
        );
        assert!(validate_response_envelope(&huge).is_err());
        assert!(validate_response_envelope(
            r#"{"ok":true,"protocol":"pikes-control","protocol_version":1,"extra":[1,2,3]}"#
        )
        .is_ok());
    }

    #[test]
    fn schema_builder_fails_closed_on_mismatch() {
        let mut b = SchemaBuilder::new(&ACTION_SCHEMA);
        b.label("action", "layout.move_focused_window");
        b.u64("target_workspace", 2);
        let ok = b.finish().expect("canonical action");
        assert!(ok.starts_with('{') && ok.ends_with('}'));
        let mut bad = SchemaBuilder::new(&ACTION_SCHEMA);
        bad.label("target_workspace", "2");
        assert!(bad.finish().is_err());
        let mut incomplete = SchemaBuilder::new(&ACTION_SCHEMA);
        incomplete.label("action", "layout.move_focused_window");
        assert!(incomplete.finish().is_ok(), "optional target workspace");
        let mut order = SchemaBuilder::new(&ACTION_SCHEMA);
        order.u64("target_workspace", 2);
        order.label("action", "layout.move_focused_window");
        assert!(order.finish().is_err());
    }
}
