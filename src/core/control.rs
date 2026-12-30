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

use super::input::{MAX_AXIS_VALUE, MAX_BUTTON_CODE, MAX_KEYCODE};
use super::wm::{Direction, TileRect, Wm, WmCommand, WORKSPACE_COUNT};
use super::{SurfaceKey, MAX_SURFACE_DIM};

/// Canonical protocol identifier.
pub const CONTROL_PROTOCOL: &str = "pikes-control";
/// Version of the request/response protocol and action schema.
pub const CONTROL_PROTOCOL_VERSION: u32 = 7;
/// Largest integer that is exactly representable as an IEEE-754 double (and
/// therefore as a JavaScript `Number`). Protocol integers outside
/// `[-(MAX_SAFE_JSON_INTEGER), MAX_SAFE_JSON_INTEGER]` are emitted as canonical
/// decimal strings so JSON consumers never lose precision.
pub const MAX_SAFE_JSON_INTEGER: u64 = 9_007_199_254_740_991;

/// Fields whose 64-bit value is an identifier, generation, epoch, transaction,
/// sequence cursor, timestamp or opaque event payload. These are always emitted
/// as canonical decimal strings regardless of magnitude.
const LOSSLESS_U64_TOKEN_FIELDS: &str = concat!(
    "window_id moved_window_id snapshot_id generation recovery_last_event_gen ",
    "bindings_generation lock_required_generation layer_generation content_generation ",
    "geometry_generation hierarchy_generation expected_hierarchy_generation ",
    "current_hierarchy_generation authority_state_generation layout_generation ",
    "scene_generation scene_acked_generation acked_scene_generation ",
    "committed_authority_state_generation committed_layout_generation ",
    "current_layout_generation expected_layout_generation predicted_layout_generation ",
    "predicted_authority_state_generation predicted_scene_generation ",
    "epoch worker_epoch output_epoch fallback_epoch recovery_last_event_epoch ",
    "txn new_txn target_txn rolled_back_txn seq capture_seq input_seq journal_last_seq ",
    "oldest_sequence newest_sequence since recovery_last_event_seq presentation_seq ",
    "last_detect_us last_recover_us uptime_ms a b c d"
);

pub fn is_lossless_u64_token_field(name: &str) -> bool {
    LOSSLESS_U64_TOKEN_FIELDS
        .split_ascii_whitespace()
        .any(|field| field == name)
}

/// Hard bound on one control request JSON line (fits the authority's 4112-byte
/// control line buffer with the `control ` prefix and newline). D204
/// deliberately revised 400 -> 4096 for bounded multiline/multi-phase text.
pub const MAX_CONTROL_REQUEST_BYTES: usize = 4096;
/// Hard bound on any control response (matches the authority response cap).
pub const MAX_CONTROL_RESPONSE_BYTES: usize = 32 * 1024;
/// Bound for the self-describing capabilities response (schema descriptors,
/// authorization/confirmation vocabulary and documentation tables). D189
/// deliberately revised 30 -> 32 KiB (same as the global response cap) for
/// the required bounded text-input contract/schema fields (measures ~31 KiB).
pub const MAX_CAPABILITIES_BYTES: usize = 32 * 1024;
/// Bound for any bounded inspect snapshot.
pub const MAX_INSPECT_BYTES: usize = 32 * 1024;
/// Bound for the bounded event history response.
pub const MAX_EVENTS_BYTES: usize = 32 * 1024;
/// Bound for validate/apply/rollback responses.
pub const MAX_MUTATION_RESPONSE_BYTES: usize = 16 * 1024;
/// Bound for capture metadata responses (pixels travel only through the
/// out-of-band descriptor, never in JSON).
pub const MAX_CAPTURE_RESPONSE_BYTES: usize = 4 * 1024;
/// Bound for authorized target-bound input responses.
pub const MAX_INPUT_RESPONSE_BYTES: usize = 4 * 1024;
/// Maximum depressed modifier bitmask accepted by an authorized key tap.
pub const MAX_INPUT_MODIFIERS: u32 = 0xff;
/// Maximum UTF-8 bytes in one layout-independent text input payload. D204
/// deliberately revised 64 -> 1024 for bounded multiline payloads.
pub const MAX_INPUT_TEXT_BYTES: usize = 1024;
/// Maximum distinct characters in one text input payload (nine bounded
/// ordinary-keycode keymap phases of 48 keycodes each).
pub const MAX_INPUT_TEXT_UNIQUE: usize = 432;
/// Bounded alphabet encoding a text input's keysym-index sequence.
pub const INPUT_TEXT_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
/// Reserve character introducing a two-alphabet-character index (indices
/// >=64) so legacy single-character sequence entries stay valid.
pub const INPUT_TEXT_SEQUENCE_ESCAPE: u8 = b'~';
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
    pub requires_expected_layout_generation: bool,
    pub requires_expected_session: bool,
    pub response_bound_bytes: usize,
    pub transport: &'static str,
}

pub const OPERATIONS: &[OperationDef] = &[
    OperationDef {
        name: "capabilities",
        permission: "read",
        read_only: true,
        requires_expected_layout_generation: false,
        requires_expected_session: false,
        response_bound_bytes: MAX_CAPABILITIES_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "inspect",
        permission: "read",
        read_only: true,
        requires_expected_layout_generation: false,
        requires_expected_session: false,
        response_bound_bytes: MAX_INSPECT_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "events",
        permission: "read",
        read_only: true,
        requires_expected_layout_generation: false,
        requires_expected_session: false,
        response_bound_bytes: MAX_EVENTS_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "validate",
        permission: "read",
        read_only: true,
        requires_expected_layout_generation: false,
        requires_expected_session: false,
        response_bound_bytes: MAX_MUTATION_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "apply",
        permission: "authorize_mutate",
        read_only: false,
        requires_expected_layout_generation: true,
        requires_expected_session: true,
        response_bound_bytes: MAX_MUTATION_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "rollback",
        permission: "authorize_mutate",
        read_only: false,
        requires_expected_layout_generation: true,
        requires_expected_session: true,
        response_bound_bytes: MAX_MUTATION_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "capture",
        permission: "authorize_capture",
        read_only: true,
        requires_expected_layout_generation: false,
        requires_expected_session: false,
        response_bound_bytes: MAX_CAPTURE_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
    },
    OperationDef {
        name: "input",
        permission: "authorize_input",
        read_only: false,
        requires_expected_layout_generation: false,
        requires_expected_session: true,
        response_bound_bytes: MAX_INPUT_RESPONSE_BYTES,
        transport: "local-unix-ctl-socket",
    },
];

/// Closed authorized target-bound input action vocabulary. Events and journal
/// records carry only these stable labels/codes, never raw input content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InputActionKind {
    PointerMove = 1,
    PointerClick = 2,
    PointerAxis = 3,
    Key = 4,
    Text = 5,
}

impl InputActionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::PointerMove => "pointer_move",
            Self::PointerClick => "pointer_click",
            Self::PointerAxis => "pointer_axis",
            Self::Key => "key",
            Self::Text => "text",
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::PointerMove),
            2 => Some(Self::PointerClick),
            3 => Some(Self::PointerAxis),
            4 => Some(Self::Key),
            5 => Some(Self::Text),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputAxis {
    Vertical,
    Horizontal,
}

impl InputAxis {
    pub fn label(self) -> &'static str {
        match self {
            Self::Vertical => "vertical",
            Self::Horizontal => "horizontal",
        }
    }

    pub fn from_label(value: &str) -> Option<Self> {
        match value {
            "vertical" => Some(Self::Vertical),
            "horizontal" => Some(Self::Horizontal),
            _ => None,
        }
    }
}

/// Bounded layout-independent text payload resolved outside the authority:
/// distinct allowed characters in first-occurrence order plus an ordered
/// sequence of indices into that table. The authority assigns bounded ordinary
/// keycodes across at most nine deterministic ONE_LEVEL XKB keymap phases; it
/// never interprets a human keyboard layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextInput {
    keys: Box<str>,
    sequence: Box<[u16]>,
}

fn input_alphabet_index(byte: u8) -> Result<usize, ControlErrorCode> {
    INPUT_TEXT_ALPHABET
        .iter()
        .position(|&symbol| symbol == byte)
        .ok_or(ControlErrorCode::InvalidAction)
}

impl TextInput {
    pub fn parse(keys: &str, sequence: &str) -> Result<Self, ControlErrorCode> {
        if keys.is_empty()
            || keys.len() > MAX_INPUT_TEXT_BYTES
            || sequence.is_empty()
            || sequence.len() > MAX_INPUT_TEXT_BYTES * 3
        {
            return Err(ControlErrorCode::InvalidAction);
        }
        let mut chars: Vec<char> = Vec::new();
        for ch in keys.chars() {
            if chars.len() >= MAX_INPUT_TEXT_UNIQUE
                || (ch.is_control() && ch != '\n' && ch != '\t')
                || chars.contains(&ch)
            {
                return Err(ControlErrorCode::InvalidAction);
            }
            chars.push(ch);
        }
        let symbol_count = chars.len();
        let mut sequence_out = [0u16; MAX_INPUT_TEXT_BYTES];
        let mut sequence_len = 0usize;
        let mut total = 0usize;
        let bytes = sequence.as_bytes();
        let mut pos = 0usize;
        while pos < bytes.len() {
            let byte = bytes[pos];
            let index = if byte == INPUT_TEXT_SEQUENCE_ESCAPE {
                if pos + 2 >= bytes.len() {
                    return Err(ControlErrorCode::InvalidAction);
                }
                let high = input_alphabet_index(bytes[pos + 1])?;
                let low = input_alphabet_index(bytes[pos + 2])?;
                pos += 3;
                high * 64 + low
            } else {
                pos += 1;
                input_alphabet_index(byte)?
            };
            if index >= symbol_count || sequence_len >= MAX_INPUT_TEXT_BYTES {
                return Err(ControlErrorCode::InvalidAction);
            }
            total = total
                .checked_add(chars[index].len_utf8())
                .ok_or(ControlErrorCode::InvalidAction)?;
            if total > MAX_INPUT_TEXT_BYTES {
                return Err(ControlErrorCode::InvalidAction);
            }
            sequence_out[sequence_len] = index as u16;
            sequence_len += 1;
        }
        Ok(Self {
            keys: keys.to_owned().into_boxed_str(),
            sequence: sequence_out[..sequence_len].to_vec().into_boxed_slice(),
        })
    }

    pub fn keys(&self) -> &str {
        &self.keys
    }

    pub fn sequence(&self) -> &[u16] {
        &self.sequence
    }

    pub fn char_count(&self) -> usize {
        self.sequence.len()
    }

    fn render_json(&self, out: &mut String) {
        out.push_str(",\"keys\":");
        push_json_string(out, self.keys());
        out.push_str(",\"sequence\":\"");
        for &index in self.sequence() {
            if (index as usize) < INPUT_TEXT_ALPHABET.len() {
                out.push(INPUT_TEXT_ALPHABET[index as usize] as char);
            } else {
                out.push(INPUT_TEXT_SEQUENCE_ESCAPE as char);
                out.push(INPUT_TEXT_ALPHABET[(index >> 6) as usize] as char);
                out.push(INPUT_TEXT_ALPHABET[(index & 63) as usize] as char);
            }
        }
        out.push('"');
    }
}

/// Closed, bounded action payload for one atomic authorized input request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputAction {
    PointerMove {
        x: i32,
        y: i32,
    },
    PointerClick {
        x: i32,
        y: i32,
        button: u32,
    },
    PointerAxis {
        x: i32,
        y: i32,
        axis: InputAxis,
        value: i32,
    },
    Key {
        keycode: u32,
        modifiers: u32,
    },
    Text(TextInput),
}

impl InputAction {
    pub fn kind(&self) -> InputActionKind {
        match self {
            Self::PointerMove { .. } => InputActionKind::PointerMove,
            Self::PointerClick { .. } => InputActionKind::PointerClick,
            Self::PointerAxis { .. } => InputActionKind::PointerAxis,
            Self::Key { .. } => InputActionKind::Key,
            Self::Text(_) => InputActionKind::Text,
        }
    }

    pub fn label(&self) -> &'static str {
        self.kind().label()
    }

    /// Canonical request action object (also used by the CLI).
    pub fn render_json(&self) -> String {
        let mut out = String::from("{\"action\":");
        push_json_string(&mut out, self.label());
        match self {
            Self::PointerMove { x, y } => {
                let _ = write!(out, ",\"x\":{x},\"y\":{y}");
            }
            Self::PointerClick { x, y, button } => {
                let _ = write!(out, ",\"x\":{x},\"y\":{y},\"button\":{button}");
            }
            Self::PointerAxis { x, y, axis, value } => {
                let _ = write!(out, ",\"x\":{x},\"y\":{y},\"axis\":");
                push_json_string(&mut out, axis.label());
                let _ = write!(out, ",\"value\":{value}");
            }
            Self::Key { keycode, modifiers } => {
                let _ = write!(out, ",\"keycode\":{keycode},\"modifiers\":{modifiers}");
            }
            Self::Text(input) => input.render_json(&mut out),
        }
        out.push('}');
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionDef {
    pub name: &'static str,
    pub permission: &'static str,
    pub reversible: bool,
    pub target_workspace_min: u64,
    pub target_workspace_max: u64,
    pub requires_window_id: bool,
    pub requires_expected_layout_generation: bool,
    pub requires_expected_session: bool,
    pub requires_wm: bool,
    pub requires_unlocked: bool,
    pub reverse_action: &'static str,
}

const fn action_def(
    name: &'static str,
    reversible: bool,
    target_workspace: bool,
    requires_window_id: bool,
    reverse_action: &'static str,
) -> ActionDef {
    ActionDef {
        name,
        permission: "authorize_mutate",
        reversible,
        target_workspace_min: if target_workspace { 1 } else { 0 },
        target_workspace_max: if target_workspace {
            WORKSPACE_COUNT as u64
        } else {
            0
        },
        requires_window_id,
        requires_expected_layout_generation: true,
        requires_expected_session: true,
        requires_wm: true,
        requires_unlocked: true,
        reverse_action,
    }
}

pub const ACTIONS: &[ActionDef] = &[
    action_def("layout.move_window", true, true, true, "rollback"),
    action_def("layout.swap_window", true, false, true, "rollback"),
    action_def("focus.window", true, false, true, "rollback"),
    action_def("focus.direction", true, false, true, "rollback"),
    action_def("workspace.switch", true, true, false, "rollback"),
    action_def("window.toggle_float", true, false, true, "rollback"),
    action_def("window.toggle_fullscreen", true, false, true, "rollback"),
    action_def("window.close", false, false, true, "none_irreversible"),
];

/// Closed confirmation vocabulary. A producer must never claim a stronger
/// level than the evidence it actually holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmationLevel {
    Accepted,
    WorkerConfirmed,
    ParentAcknowledged,
    ParentPresentationConfirmed,
    PhysicalPresentationConfirmed,
}

impl ConfirmationLevel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::WorkerConfirmed => "worker_confirmed",
            Self::ParentAcknowledged => "parent_acknowledged",
            Self::ParentPresentationConfirmed => "parent_presentation_confirmed",
            Self::PhysicalPresentationConfirmed => "physical_presentation_confirmed",
        }
    }

    pub const ALL: &'static [ConfirmationLevel] = &[
        Self::Accepted,
        Self::WorkerConfirmed,
        Self::ParentAcknowledged,
        Self::ParentPresentationConfirmed,
        Self::PhysicalPresentationConfirmed,
    ];
}

/// True only if this checkout has real hardware-backed physical presentation
/// evidence feeding the control plane. Software/nested/guest paths have none.
pub const PHYSICAL_PRESENTATION_EVIDENCE_AVAILABLE: bool = false;
/// True only when a parent-side presentation feedback protocol (for example
/// wp_presentation/presentation-time) is actually bound and reported. This
/// checkout binds none, so parent frame callback/buffer release is only
/// `parent_acknowledged`, never `parent_presentation_confirmed`.
pub const PARENT_PRESENTATION_EVIDENCE_AVAILABLE: bool = false;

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
    StaleLayoutGeneration,
    StaleHierarchyGeneration,
    StaleSession,
    UnknownWindow,
    SameWorkspace,
    NotFocused,
    NoTarget,
    NoChange,
    TransactionNotFound,
    AlreadyRolledBack,
    IrreversibleTransaction,
    WindowGone,
    TransactionSuperseded,
    StateRejected,
    ResponseTooLarge,
    CaptureTooLarge,
    CaptureUnavailable,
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
            Self::StaleLayoutGeneration => "stale_layout_generation",
            Self::StaleHierarchyGeneration => "stale_hierarchy_generation",
            Self::StaleSession => "stale_session",
            Self::UnknownWindow => "unknown_window",
            Self::SameWorkspace => "same_workspace",
            Self::NotFocused => "not_focused",
            Self::NoTarget => "no_target",
            Self::NoChange => "no_change",
            Self::TransactionNotFound => "transaction_not_found",
            Self::AlreadyRolledBack => "already_rolled_back",
            Self::IrreversibleTransaction => "irreversible_transaction",
            Self::WindowGone => "window_gone",
            Self::TransactionSuperseded => "transaction_superseded",
            Self::StateRejected => "state_rejected",
            Self::ResponseTooLarge => "response_too_large",
            Self::CaptureTooLarge => "capture_too_large",
            Self::CaptureUnavailable => "capture_unavailable",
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
        Self::StaleLayoutGeneration,
        Self::StaleHierarchyGeneration,
        Self::StaleSession,
        Self::UnknownWindow,
        Self::SameWorkspace,
        Self::NotFocused,
        Self::NoTarget,
        Self::NoChange,
        Self::TransactionNotFound,
        Self::AlreadyRolledBack,
        Self::IrreversibleTransaction,
        Self::WindowGone,
        Self::TransactionSuperseded,
        Self::StateRejected,
        Self::ResponseTooLarge,
        Self::CaptureTooLarge,
        Self::CaptureUnavailable,
        Self::InternalError,
    ];
}

/// Stable closed action codes stored in bounded journal records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ControlActionCode {
    MoveWindow = 1,
    Rollback = 2,
    SwapWindow = 3,
    FocusWindow = 4,
    FocusDirection = 5,
    SwitchWorkspace = 6,
    ToggleFloat = 7,
    ToggleFullscreen = 8,
    CloseWindow = 9,
}

impl ControlActionCode {
    pub fn label(self) -> &'static str {
        match self {
            Self::MoveWindow => "layout.move_window",
            Self::Rollback => "rollback",
            Self::SwapWindow => "layout.swap_window",
            Self::FocusWindow => "focus.window",
            Self::FocusDirection => "focus.direction",
            Self::SwitchWorkspace => "workspace.switch",
            Self::ToggleFloat => "window.toggle_float",
            Self::ToggleFullscreen => "window.toggle_fullscreen",
            Self::CloseWindow => "window.close",
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::MoveWindow),
            2 => Some(Self::Rollback),
            3 => Some(Self::SwapWindow),
            4 => Some(Self::FocusWindow),
            5 => Some(Self::FocusDirection),
            6 => Some(Self::SwitchWorkspace),
            7 => Some(Self::ToggleFloat),
            8 => Some(Self::ToggleFullscreen),
            9 => Some(Self::CloseWindow),
            _ => None,
        }
    }
}

/// Closed presentation outcome vocabulary recorded for control transactions.
/// `presentation_superseded` is distinct from `accepted` and
/// `worker_confirmed`: it records that a pending transaction can
/// never be promoted because its committed layout generation/session intent
/// was superseded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ControlPresentationOutcome {
    Presented = 1,
    PresentationSuperseded = 2,
}

impl ControlPresentationOutcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Presented => "presented",
            Self::PresentationSuperseded => "presentation_superseded",
        }
    }

    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::Presented),
            2 => Some(Self::PresentationSuperseded),
            _ => None,
        }
    }

    pub const ALL: &'static [Self] = &[Self::Presented, Self::PresentationSuperseded];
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

/// Closed action enum mapped onto the shared native command vocabulary.
/// Only variants documented here can be parsed or applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlAction {
    MoveWindow {
        window_id: u64,
        target_workspace: u64,
        follow: bool,
    },
    SwapWindow {
        window_id: u64,
        direction: Direction,
    },
    FocusWindow {
        window_id: u64,
    },
    FocusDirection {
        window_id: u64,
        direction: Direction,
    },
    SwitchWorkspace {
        target_workspace: u64,
    },
    ToggleFloat {
        window_id: u64,
    },
    ToggleFullscreen {
        window_id: u64,
    },
    CloseWindow {
        window_id: u64,
    },
}

impl ControlAction {
    pub fn kind_label(self) -> &'static str {
        match self {
            Self::MoveWindow { .. } => "layout.move_window",
            Self::SwapWindow { .. } => "layout.swap_window",
            Self::FocusWindow { .. } => "focus.window",
            Self::FocusDirection { .. } => "focus.direction",
            Self::SwitchWorkspace { .. } => "workspace.switch",
            Self::ToggleFloat { .. } => "window.toggle_float",
            Self::ToggleFullscreen { .. } => "window.toggle_fullscreen",
            Self::CloseWindow { .. } => "window.close",
        }
    }

    pub fn code(self) -> ControlActionCode {
        match self {
            Self::MoveWindow { .. } => ControlActionCode::MoveWindow,
            Self::SwapWindow { .. } => ControlActionCode::SwapWindow,
            Self::FocusWindow { .. } => ControlActionCode::FocusWindow,
            Self::FocusDirection { .. } => ControlActionCode::FocusDirection,
            Self::SwitchWorkspace { .. } => ControlActionCode::SwitchWorkspace,
            Self::ToggleFloat { .. } => ControlActionCode::ToggleFloat,
            Self::ToggleFullscreen { .. } => ControlActionCode::ToggleFullscreen,
            Self::CloseWindow { .. } => ControlActionCode::CloseWindow,
        }
    }

    pub fn window_id(self) -> u64 {
        match self {
            Self::MoveWindow { window_id, .. }
            | Self::SwapWindow { window_id, .. }
            | Self::FocusWindow { window_id }
            | Self::FocusDirection { window_id, .. }
            | Self::ToggleFloat { window_id }
            | Self::ToggleFullscreen { window_id }
            | Self::CloseWindow { window_id } => window_id,
            Self::SwitchWorkspace { .. } => 0,
        }
    }

    pub fn target_workspace(self) -> Option<u64> {
        match self {
            Self::MoveWindow {
                target_workspace, ..
            }
            | Self::SwitchWorkspace { target_workspace } => Some(target_workspace),
            _ => None,
        }
    }

    pub fn direction(self) -> Option<Direction> {
        match self {
            Self::SwapWindow { direction, .. } | Self::FocusDirection { direction, .. } => {
                Some(direction)
            }
            _ => None,
        }
    }

    pub fn follow(self) -> Option<bool> {
        match self {
            Self::MoveWindow { follow, .. } => Some(follow),
            _ => None,
        }
    }

    pub fn reversible(self) -> bool {
        ACTIONS
            .iter()
            .find(|def| def.name == self.kind_label())
            .is_some_and(|def| def.reversible)
    }

    /// Render the canonical action object with only the fields the closed
    /// action consumes.
    pub fn render_json(self) -> String {
        let mut b = SchemaBuilder::new(&ACTION_SCHEMA);
        let _ = b.label("action", self.kind_label());
        let id = self.window_id();
        if id != 0 {
            let _ = b.u64("window_id", id);
        }
        if let Some(target) = self.target_workspace() {
            let _ = b.u64("target_workspace", target);
        }
        if let Some(direction) = self.direction() {
            let _ = b.label("direction", direction.label());
        }
        if let Some(follow) = self.follow() {
            let _ = b.bool("follow", follow);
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

#[derive(Clone, Debug, PartialEq, Eq)]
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
        expected_layout_generation: Option<u64>,
        expected_session_id: Option<String>,
    },
    Apply {
        action: ControlAction,
        expected_layout_generation: u64,
        expected_session_id: String,
    },
    Rollback {
        txn: u64,
        expected_layout_generation: u64,
        expected_session_id: String,
    },
    Capture {
        window_id: u64,
        expected_layout_generation: Option<u64>,
        expected_hierarchy_generation: Option<u64>,
        expected_session_id: Option<String>,
    },
    Input {
        window_id: u64,
        expected_layout_generation: Option<u64>,
        expected_hierarchy_generation: Option<u64>,
        expected_session_id: String,
        action: InputAction,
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
            Self::Capture { .. } => "capture",
            Self::Input { .. } => "input",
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
                push_json_u64_member(&mut out, "since", *since);
            }
            Self::Validate {
                action,
                expected_layout_generation,
                expected_session_id,
            } => {
                out.push_str(",\"action\":");
                out.push_str(&action.render_json());
                if let Some(expected) = expected_layout_generation {
                    push_json_u64_member(&mut out, "expected_layout_generation", *expected);
                }
                if let Some(session) = expected_session_id {
                    out.push_str(",\"expected_session_id\":");
                    push_json_string(&mut out, session);
                }
            }
            Self::Apply {
                action,
                expected_layout_generation,
                expected_session_id,
            } => {
                out.push_str(",\"action\":");
                out.push_str(&action.render_json());
                push_json_u64_member(
                    &mut out,
                    "expected_layout_generation",
                    *expected_layout_generation,
                );
                out.push_str(",\"expected_session_id\":");
                push_json_string(&mut out, expected_session_id);
            }
            Self::Rollback {
                txn,
                expected_layout_generation,
                expected_session_id,
            } => {
                push_json_u64_member(&mut out, "txn", *txn);
                push_json_u64_member(
                    &mut out,
                    "expected_layout_generation",
                    *expected_layout_generation,
                );
                out.push_str(",\"expected_session_id\":");
                push_json_string(&mut out, expected_session_id);
            }
            Self::Capture {
                window_id,
                expected_layout_generation,
                expected_hierarchy_generation,
                expected_session_id,
            } => {
                push_json_u64_member(&mut out, "window_id", *window_id);
                if let Some(expected) = expected_layout_generation {
                    push_json_u64_member(&mut out, "expected_layout_generation", *expected);
                }
                if let Some(expected) = expected_hierarchy_generation {
                    push_json_u64_member(&mut out, "expected_hierarchy_generation", *expected);
                }
                if let Some(session) = expected_session_id {
                    out.push_str(",\"expected_session_id\":");
                    push_json_string(&mut out, session);
                }
            }
            Self::Input {
                window_id,
                expected_layout_generation,
                expected_hierarchy_generation,
                expected_session_id,
                action,
            } => {
                push_json_u64_member(&mut out, "window_id", *window_id);
                if let Some(expected) = expected_layout_generation {
                    push_json_u64_member(&mut out, "expected_layout_generation", *expected);
                }
                if let Some(expected) = expected_hierarchy_generation {
                    push_json_u64_member(&mut out, "expected_hierarchy_generation", *expected);
                }
                out.push_str(",\"expected_session_id\":");
                push_json_string(&mut out, expected_session_id);
                out.push_str(",\"action\":");
                out.push_str(&action.render_json());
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
        f("requires_expected_layout_generation", "bool"),
        f("requires_expected_session", "bool"),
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
        f("requires_window_id", "bool"),
        f("requires_expected_layout_generation", "bool"),
        f("requires_expected_session", "bool"),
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
        f("max_capture_response_bytes", "u64"),
        f("max_capture_dim", "u64"),
        f("max_capture_pixels", "u64"),
        f("max_capture_file_bytes", "u64"),
        f("max_capture_working_bytes", "u64"),
        f("max_pending_captures", "u64"),
        f("max_pending_capture_bytes", "u64"),
        f("max_input_response_bytes", "u64"),
        f("max_input_text_bytes", "u64"),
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
        f("layout_counter", "label"),
        f("presentation_counter", "label"),
        f("property", "label"),
        f("session_counter", "label"),
        f("inspect", "label"),
        f("layout_advances_on", "label"),
        f("layout_excluded", "label"),
        f("precondition", "label"),
        f("session_precondition", "label"),
        f("validate_check", "label"),
        f("stale_error", "label"),
        f("stale_session_error", "label"),
        f("validate_prediction", "label"),
        f("presentation", "label"),
        f("window_identity", "label"),
        f("presentation_binding", "label"),
        f("presentation_outcomes", "label"),
        f("hierarchy_generation", "label"),
        f("hierarchy_generation_advances_on", "label"),
        f("hierarchy_generation_excluded", "label"),
        f("hierarchy_precondition", "label"),
        f("input_generation", "label"),
    ],
};

pub const CAPABILITY_AUTHORIZATION_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_authorization",
    fields: &[
        f("model", "label"),
        f("peer_authentication", "label"),
        f("delegated_agent_permissions", "label"),
        f("scoped_agent_permissions", "label"),
        f("agent_identity", "label"),
        fm("note", "text", 256),
    ],
};

pub const CAPABILITY_CONFIRMATION_SCHEMA: SchemaDef = SchemaDef {
    name: "capability_confirmation_level",
    fields: &[
        f("name", "label"),
        f("source", "label"),
        f("available", "bool"),
        f("evidence", "label"),
        fm("note", "text", 256),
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
        f("authorization", "object"),
        f("constraints", "array"),
        f("limits", "object"),
        f("generation", "object"),
        f("confirmation_levels", "array"),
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
        f("remembered_focus", "null_label"),
        f("window_count", "u64"),
        f("visible_count", "u64"),
        f("order", "array"),
    ],
};

pub const WINDOW_ENTRY_SCHEMA: SchemaDef = SchemaDef {
    name: "window_entry",
    fields: &[
        f("key", "label"),
        f("window_id", "u64"),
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
        f("remembered_focus", "bool"),
        f("floating", "bool"),
        f("fullscreen", "bool"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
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
        fo("window_id", "u64"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("target", "label"),
        f("scene_generation", "u64"),
        f("scene_acked_generation", "u64"),
        f("confirmation_level", "label"),
        f("parent_acknowledged", "bool"),
        f("parent_presentation_confirmed", "bool"),
        f("physical_presentation_confirmed", "bool"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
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
        f("presenter_closed", "bool"),
        f("worker_confirmed", "bool"),
        f("parent_acknowledged", "bool"),
        f("parent_presentation_confirmed", "bool"),
        f("physical_presentation_confirmed", "bool"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("target", "label"),
        f("wm_enabled", "bool"),
        f("wm_layout_policy", "label"),
        f("wm_gaps_in", "u64"),
        f("wm_gaps_out", "u64"),
        f("wm_border_size", "u64"),
        f("wm_col_active_border", "label"),
        f("wm_col_inactive_border", "label"),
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
        f("bindings_mode", "label"),
        f("bindings_generation", "u64"),
        f("bindings_records", "u64"),
        f("bindings_defaults_active", "bool"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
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
        f("control_presentation_superseded", "u64"),
        f("control_pending_presentations", "u64"),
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
        f("worker_confirmed", "bool"),
        f("parent_acknowledged", "bool"),
        f("parent_presentation_confirmed", "bool"),
        f("physical_presentation_confirmed", "bool"),
        f("confirmation_level", "label"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("target", "label"),
        f("surface", "label"),
        fo("window_id", "u64"),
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
        fo("floating", "bool"),
        fo("fullscreen", "bool"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("session_id", "label"),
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
        fo("acked_scene_generation", "u64"),
        fo("committed_layout_generation", "u64"),
        fo("current_layout_generation", "u64"),
        fo("from", "label"),
        fo("to", "label"),
        fo("reason", "label"),
        fo("new_txn", "u64"),
        fo("confirmation_level", "label"),
        fo("window_id", "u64"),
        fo("width", "u64"),
        fo("height", "u64"),
        fo("input_action", "label"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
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
    fields: &[
        f("action", "label"),
        fo("window_id", "u64"),
        fo("target_workspace", "u64"),
        fo("direction", "label"),
        fo("follow", "bool"),
    ],
};

pub const DELTA_WINDOW_SCHEMA: SchemaDef = SchemaDef {
    name: "delta_window",
    fields: &[
        f("key", "label"),
        f("window_id", "u64"),
        f("index", "u64"),
        f("x", "i64"),
        f("y", "i64"),
        f("width", "u64"),
        f("height", "u64"),
        f("focused", "bool"),
        f("floating", "bool"),
        f("fullscreen", "bool"),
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
        f("remembered_focus_before", "null_label"),
        f("remembered_focus_after", "null_label"),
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
        fo("moved_window", "label"),
        fo("moved_window_id", "u64"),
        fo("from_workspace", "u64"),
        fo("to_workspace", "u64"),
        fo("from_index", "u64"),
        fo("to_index", "u64"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("valid", "bool"),
        f("would_apply", "bool"),
        f("presentation_independent", "bool"),
        f("current_layout_generation", "u64"),
        fo("expected_layout_generation", "u64"),
        fo("expected_session_id", "label"),
        fo("predicted_layout_generation", "u64"),
        fo("predicted_authority_state_generation", "u64"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("txn", "u64"),
        f("status", "label"),
        f("action", "object"),
        f("committed_authority_state_generation", "u64"),
        f("committed_layout_generation", "u64"),
        f("scene_generation", "u64"),
        f("confirmation_level", "label"),
        f("parent_acknowledged", "bool"),
        f("parent_presentation_confirmed", "bool"),
        f("physical_presentation_confirmed", "bool"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("txn", "u64"),
        f("rolled_back_txn", "u64"),
        f("status", "label"),
        f("committed_authority_state_generation", "u64"),
        f("committed_layout_generation", "u64"),
        f("scene_generation", "u64"),
        f("confirmation_level", "label"),
        f("parent_acknowledged", "bool"),
        f("parent_presentation_confirmed", "bool"),
        f("physical_presentation_confirmed", "bool"),
        f("presented_verified", "bool"),
        f("reversible", "bool"),
        f("history_capacity", "u64"),
        f("history_stored", "u64"),
        f("history_dropped", "u64"),
    ],
};

pub const CAPTURE_SCHEMA: SchemaDef = SchemaDef {
    name: "capture",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("window_id", "u64"),
        f("width", "u64"),
        f("height", "u64"),
        f("origin_x", "i64"),
        f("origin_y", "i64"),
        f("hierarchy_generation", "u64"),
        f("format", "label"),
        f("hash_algorithm", "label"),
        f("image_hash", "label"),
        f("image_bytes", "u64"),
        f("capture_seq", "u64"),
        f("content_generation", "u64"),
        f("geometry_generation", "u64"),
        f("worker_epoch", "u64"),
        f("freshness", "label"),
        f("materializer", "label"),
        f("layers", "u64"),
        f("fd_mode", "label"),
    ],
};

pub const INPUT_SCHEMA: SchemaDef = SchemaDef {
    name: "input",
    fields: &[
        f("ok", "bool"),
        f("protocol", "label"),
        f("protocol_version", "u64"),
        f("op", "label"),
        f("authority_session_id", "label"),
        f("authority_state_generation", "u64"),
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        f("window_id", "u64"),
        f("input_action", "label"),
        f("status", "label"),
        f("dispatched", "bool"),
        f("dispatched_events", "u64"),
        f("input_seq", "u64"),
        f("content_generation", "u64"),
        f("geometry_generation", "u64"),
        f("hierarchy_generation", "u64"),
        fo("delivery", "label"),
        fo("acceptance", "label"),
        fo("text_chars", "u64"),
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
        f("layout_generation", "u64"),
        f("presentation_seq", "u64"),
        fo("expected_layout_generation", "u64"),
        fo("current_layout_generation", "u64"),
        fo("expected_hierarchy_generation", "u64"),
        fo("current_hierarchy_generation", "u64"),
        fo("supported_actions", "array"),
        fo("freshness", "label"),
    ],
};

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

/// Append one lossless 64-bit integer JSON value (no key or separator).
pub fn push_json_u64(out: &mut String, name: &str, value: u64) {
    if is_lossless_u64_token_field(name) || value > MAX_SAFE_JSON_INTEGER {
        let _ = write!(out, "\"{value}\"");
    } else {
        let _ = write!(out, "{value}");
    }
}

/// Append `"name":value` where token fields are always quoted decimal strings
/// and other 64-bit integers are quoted only when outside safe-number range.
fn push_json_u64_member(out: &mut String, name: &str, value: u64) {
    out.push(',');
    push_json_string(out, name);
    out.push(':');
    push_json_u64(out, name, value);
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
            push_json_u64(&mut self.out, name, value);
        }
        self
    }

    pub fn i64(&mut self, name: &str, value: i64) -> &mut Self {
        if self.begin(name, "i64") {
            if value.unsigned_abs() > MAX_SAFE_JSON_INTEGER {
                let _ = write!(self.out, "\"{value}\"");
            } else {
                let _ = write!(self.out, "{value}");
            }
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

/// Canonical bounded error response.
#[allow(clippy::too_many_arguments)]
pub fn render_error_json(
    op: &str,
    code: ControlErrorCode,
    session_id: &str,
    generation: u64,
    layout_generation: u64,
    presentation_seq: u64,
    expected_layout_generation: Option<u64>,
    expected_hierarchy_generation: Option<u64>,
    current_hierarchy_generation: Option<u64>,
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
    b.u64("layout_generation", layout_generation);
    b.u64("presentation_seq", presentation_seq);
    if let Some(expected) = expected_layout_generation {
        b.u64("expected_layout_generation", expected);
    }
    b.u64("current_layout_generation", layout_generation);
    if let Some(expected) = expected_hierarchy_generation {
        b.u64("expected_hierarchy_generation", expected);
    }
    if let Some(current) = current_hierarchy_generation {
        b.u64("current_hierarchy_generation", current);
    }
    if code == ControlErrorCode::UnsupportedAction {
        let supported: Vec<&str> = ACTIONS.iter().map(|action| action.name).collect();
        b.array_labels("supported_actions", &supported);
    }
    b.finish().unwrap_or_else(|_| {
        format!(
            "{{\"ok\":false,\"protocol\":\"{CONTROL_PROTOCOL}\",\"protocol_version\":{CONTROL_PROTOCOL_VERSION},\"op\":\"unknown\",\"error\":\"internal_error\",\"authority_session_id\":\"{session_id}\",\"authority_state_generation\":\"{generation}\",\"layout_generation\":\"{layout_generation}\",\"presentation_seq\":\"{presentation_seq}\"}}"
        )
    })
}

// ---------------------------------------------------------------------------
// Bounded JSON parser (requests + CLI response validation/human rendering).
// ---------------------------------------------------------------------------

const MAX_JSON_DEPTH: usize = 12;
const MAX_JSON_ITEMS: usize = 4096;
const MAX_JSON_STRING_BYTES: usize = MAX_CONTROL_REQUEST_BYTES;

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
            JsonValue::Str(text) => parse_canonical_u64_str(text),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::I64(value) => Some(*value),
            JsonValue::U64(value) => i64::try_from(*value).ok(),
            JsonValue::Str(text) => parse_canonical_i64_str(text),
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

/// Parse only canonical unsigned decimal strings (`0` or `[1-9][0-9]*`).
fn parse_canonical_u64_str(text: &str) -> Option<u64> {
    if text.is_empty() || text.len() > 20 {
        return None;
    }
    if text != "0" && (text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    if text == "0" {
        return Some(0);
    }
    text.parse::<u64>().ok()
}

/// Parse only canonical signed decimal strings (`-` optionally followed by a
/// canonical unsigned decimal, rejecting `-0`).
fn parse_canonical_i64_str(text: &str) -> Option<i64> {
    let Some(rest) = text.strip_prefix('-') else {
        let magnitude = parse_canonical_u64_str(text)?;
        return i64::try_from(magnitude).ok();
    };
    if rest == "0" {
        return None;
    }
    let magnitude = parse_canonical_u64_str(rest)?;
    if magnitude > (i64::MAX as u64).checked_add(1)? {
        return None;
    }
    if magnitude == (i64::MAX as u64) + 1 {
        Some(i64::MIN)
    } else {
        Some(-(magnitude as i64))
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
    let mut window_id: Option<u64> = None;
    let mut target: Option<u64> = None;
    let mut direction_raw: Option<&str> = None;
    let mut follow: Option<bool> = None;
    for (key, val) in entries {
        match key.as_str() {
            "action" => {
                action_name = Some(val.as_str().ok_or(ControlErrorCode::InvalidAction)?);
            }
            "window_id" => {
                window_id = Some(val.as_u64().ok_or(ControlErrorCode::InvalidTarget)?);
            }
            "target_workspace" => {
                target = Some(val.as_u64().ok_or(ControlErrorCode::InvalidTarget)?);
            }
            "direction" => {
                direction_raw = Some(val.as_str().ok_or(ControlErrorCode::InvalidTarget)?);
            }
            "follow" => {
                follow = Some(val.as_bool().ok_or(ControlErrorCode::InvalidAction)?);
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
    let direction = match direction_raw {
        Some(raw) => Some(Direction::from_label(raw).ok_or(ControlErrorCode::InvalidTarget)?),
        None => None,
    };
    let id = || -> Result<u64, ControlErrorCode> {
        let id = window_id.ok_or(ControlErrorCode::InvalidAction)?;
        if id == 0 {
            return Err(ControlErrorCode::InvalidTarget);
        }
        Ok(id)
    };
    let workspace = || -> Result<u64, ControlErrorCode> {
        let target = target.ok_or(ControlErrorCode::InvalidAction)?;
        if target == 0 || target > WORKSPACE_COUNT as u64 {
            return Err(ControlErrorCode::InvalidTarget);
        }
        Ok(target)
    };
    let dir = || direction.ok_or(ControlErrorCode::InvalidAction);
    match action_name {
        "layout.move_window" => {
            if direction.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::MoveWindow {
                window_id: id()?,
                target_workspace: workspace()?,
                follow: follow.unwrap_or(false),
            })
        }
        "layout.swap_window" => {
            if target.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::SwapWindow {
                window_id: id()?,
                direction: dir()?,
            })
        }
        "focus.window" => {
            if target.is_some() || direction.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::FocusWindow { window_id: id()? })
        }
        "focus.direction" => {
            if target.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::FocusDirection {
                window_id: id()?,
                direction: dir()?,
            })
        }
        "workspace.switch" => {
            if window_id.is_some() || direction.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::SwitchWorkspace {
                target_workspace: workspace()?,
            })
        }
        "window.toggle_float" => {
            if target.is_some() || direction.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::ToggleFloat { window_id: id()? })
        }
        "window.toggle_fullscreen" => {
            if target.is_some() || direction.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::ToggleFullscreen { window_id: id()? })
        }
        "window.close" => {
            if target.is_some() || direction.is_some() || follow.is_some() {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(ControlAction::CloseWindow { window_id: id()? })
        }
        _ => Err(ControlErrorCode::UnsupportedAction),
    }
}

fn parse_session_id_value(value: &JsonValue) -> Result<String, ControlErrorCode> {
    let session = value.as_str().ok_or(ControlErrorCode::InvalidRequest)?;
    if session.is_empty()
        || session.len() > 64
        || !session.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return Err(ControlErrorCode::InvalidRequest);
    }
    Ok(session.to_string())
}

/// Parse a standalone action JSON object (CLI `validate`/`apply` input).
pub fn parse_action_json(input: &str) -> Result<ControlAction, ControlErrorCode> {
    let value =
        parse_json(input, MAX_ACTION_JSON_BYTES).map_err(|_| ControlErrorCode::InvalidAction)?;
    parse_action_value(&value)
}

fn parse_input_coord(value: &JsonValue) -> Result<i32, ControlErrorCode> {
    let coord = value.as_i64().ok_or(ControlErrorCode::InvalidAction)?;
    if coord.unsigned_abs() > u64::from(MAX_SURFACE_DIM) {
        return Err(ControlErrorCode::InvalidAction);
    }
    i32::try_from(coord).map_err(|_| ControlErrorCode::InvalidAction)
}

fn parse_input_action_value(value: &JsonValue) -> Result<InputAction, ControlErrorCode> {
    let Some(entries) = value.as_object() else {
        return Err(ControlErrorCode::InvalidAction);
    };
    let mut name: Option<&str> = None;
    let mut x: Option<i32> = None;
    let mut y: Option<i32> = None;
    let mut button: Option<u32> = None;
    let mut axis: Option<InputAxis> = None;
    let mut axis_value: Option<i32> = None;
    let mut keycode: Option<u32> = None;
    let mut modifiers: Option<u32> = None;
    let mut keys: Option<&str> = None;
    let mut sequence: Option<&str> = None;
    for (key, val) in entries {
        match key.as_str() {
            "action" => {
                name = Some(val.as_str().ok_or(ControlErrorCode::InvalidAction)?);
            }
            "x" => x = Some(parse_input_coord(val)?),
            "y" => y = Some(parse_input_coord(val)?),
            "button" => {
                let code = val.as_u64().ok_or(ControlErrorCode::InvalidAction)?;
                if code > u64::from(MAX_BUTTON_CODE) {
                    return Err(ControlErrorCode::InvalidAction);
                }
                button = Some(code as u32);
            }
            "axis" => {
                let label = val.as_str().ok_or(ControlErrorCode::InvalidAction)?;
                axis = Some(InputAxis::from_label(label).ok_or(ControlErrorCode::InvalidAction)?);
            }
            "value" => {
                let raw = val.as_i64().ok_or(ControlErrorCode::InvalidAction)?;
                if raw == 0
                    || raw.unsigned_abs() > MAX_AXIS_VALUE as u64
                    || i32::try_from(raw).is_err()
                {
                    return Err(ControlErrorCode::InvalidAction);
                }
                axis_value = Some(raw as i32);
            }
            "keycode" => {
                let code = val.as_u64().ok_or(ControlErrorCode::InvalidAction)?;
                if code == 0 || code > u64::from(MAX_KEYCODE) {
                    return Err(ControlErrorCode::InvalidAction);
                }
                keycode = Some(code as u32);
            }
            "modifiers" => {
                let mask = val.as_u64().ok_or(ControlErrorCode::InvalidAction)?;
                if mask > u64::from(MAX_INPUT_MODIFIERS) {
                    return Err(ControlErrorCode::InvalidAction);
                }
                modifiers = Some(mask as u32);
            }
            "keys" => {
                keys = Some(val.as_str().ok_or(ControlErrorCode::InvalidAction)?);
            }
            "sequence" => {
                sequence = Some(val.as_str().ok_or(ControlErrorCode::InvalidAction)?);
            }
            _ => return Err(ControlErrorCode::InvalidAction),
        }
    }
    let Some(name) = name else {
        return Err(ControlErrorCode::InvalidAction);
    };
    match name {
        "pointer_move" => {
            if button.is_some()
                || axis.is_some()
                || axis_value.is_some()
                || keycode.is_some()
                || modifiers.is_some()
                || keys.is_some()
                || sequence.is_some()
            {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(InputAction::PointerMove {
                x: x.ok_or(ControlErrorCode::InvalidAction)?,
                y: y.ok_or(ControlErrorCode::InvalidAction)?,
            })
        }
        "pointer_click" => {
            if axis.is_some()
                || axis_value.is_some()
                || keycode.is_some()
                || modifiers.is_some()
                || keys.is_some()
                || sequence.is_some()
            {
                return Err(ControlErrorCode::InvalidAction);
            }
            let button = button.ok_or(ControlErrorCode::InvalidAction)?;
            Ok(InputAction::PointerClick {
                x: x.ok_or(ControlErrorCode::InvalidAction)?,
                y: y.ok_or(ControlErrorCode::InvalidAction)?,
                button,
            })
        }
        "pointer_axis" => {
            if button.is_some()
                || keycode.is_some()
                || modifiers.is_some()
                || keys.is_some()
                || sequence.is_some()
            {
                return Err(ControlErrorCode::InvalidAction);
            }
            let axis = axis.ok_or(ControlErrorCode::InvalidAction)?;
            let value = axis_value.ok_or(ControlErrorCode::InvalidAction)?;
            Ok(InputAction::PointerAxis {
                x: x.ok_or(ControlErrorCode::InvalidAction)?,
                y: y.ok_or(ControlErrorCode::InvalidAction)?,
                axis,
                value,
            })
        }
        "key" => {
            if x.is_some()
                || y.is_some()
                || button.is_some()
                || axis.is_some()
                || axis_value.is_some()
                || keys.is_some()
                || sequence.is_some()
            {
                return Err(ControlErrorCode::InvalidAction);
            }
            Ok(InputAction::Key {
                keycode: keycode.ok_or(ControlErrorCode::InvalidAction)?,
                modifiers: modifiers.unwrap_or(0),
            })
        }
        "text" => {
            if x.is_some()
                || y.is_some()
                || button.is_some()
                || axis.is_some()
                || axis_value.is_some()
                || keycode.is_some()
                || modifiers.is_some()
            {
                return Err(ControlErrorCode::InvalidAction);
            }
            let input = TextInput::parse(
                keys.ok_or(ControlErrorCode::InvalidAction)?,
                sequence.ok_or(ControlErrorCode::InvalidAction)?,
            )?;
            Ok(InputAction::Text(input))
        }
        _ => Err(ControlErrorCode::InvalidAction),
    }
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
        Some("capture") => "capture",
        Some("input") => "input",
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
                &[
                    "protocol_version",
                    "op",
                    "action",
                    "expected_layout_generation",
                    "expected_session_id",
                ],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let action = value
                .field("action")
                .ok_or_else(|| err(ControlErrorCode::InvalidAction))?;
            let action = parse_action_value(action).map_err(&err)?;
            let expected_layout_generation = match value.field("expected_layout_generation") {
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                ),
                None => None,
            };
            let expected_session_id = match value.field("expected_session_id") {
                Some(v) => Some(parse_session_id_value(v).map_err(&err)?),
                None => None,
            };
            Ok(ControlCommand::Validate {
                action,
                expected_layout_generation,
                expected_session_id,
            })
        }
        "apply" => {
            if check_keys(
                &value,
                &[
                    "protocol_version",
                    "op",
                    "action",
                    "expected_layout_generation",
                    "expected_session_id",
                ],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let action = value
                .field("action")
                .ok_or_else(|| err(ControlErrorCode::InvalidAction))?;
            let action = parse_action_value(action).map_err(&err)?;
            let expected_layout_generation = value
                .field("expected_layout_generation")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            let expected_session_id = value
                .field("expected_session_id")
                .map(parse_session_id_value)
                .transpose()
                .map_err(&err)?
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            Ok(ControlCommand::Apply {
                action,
                expected_layout_generation,
                expected_session_id,
            })
        }
        "rollback" => {
            if check_keys(
                &value,
                &[
                    "protocol_version",
                    "op",
                    "txn",
                    "expected_layout_generation",
                    "expected_session_id",
                ],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let txn = value
                .field("txn")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            let expected_layout_generation = value
                .field("expected_layout_generation")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            let expected_session_id = value
                .field("expected_session_id")
                .map(parse_session_id_value)
                .transpose()
                .map_err(&err)?
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            Ok(ControlCommand::Rollback {
                txn,
                expected_layout_generation,
                expected_session_id,
            })
        }
        "capture" => {
            if check_keys(
                &value,
                &[
                    "protocol_version",
                    "op",
                    "window_id",
                    "expected_layout_generation",
                    "expected_hierarchy_generation",
                    "expected_session_id",
                ],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let window_id = value
                .field("window_id")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidTarget))?;
            if window_id == 0 {
                return Err(err(ControlErrorCode::InvalidTarget));
            }
            let expected_layout_generation = match value.field("expected_layout_generation") {
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                ),
                None => None,
            };
            let expected_hierarchy_generation = match value.field("expected_hierarchy_generation") {
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                ),
                None => None,
            };
            let expected_session_id = match value.field("expected_session_id") {
                Some(v) => Some(parse_session_id_value(v).map_err(&err)?),
                None => None,
            };
            Ok(ControlCommand::Capture {
                window_id,
                expected_layout_generation,
                expected_hierarchy_generation,
                expected_session_id,
            })
        }
        "input" => {
            if check_keys(
                &value,
                &[
                    "protocol_version",
                    "op",
                    "window_id",
                    "expected_layout_generation",
                    "expected_hierarchy_generation",
                    "expected_session_id",
                    "action",
                ],
            )
            .is_err()
            {
                return Err(err(ControlErrorCode::InvalidRequest));
            }
            let window_id = value
                .field("window_id")
                .and_then(JsonValue::as_u64)
                .ok_or_else(|| err(ControlErrorCode::InvalidTarget))?;
            if window_id == 0 {
                return Err(err(ControlErrorCode::InvalidTarget));
            }
            let expected_session_id = value
                .field("expected_session_id")
                .map(parse_session_id_value)
                .transpose()
                .map_err(&err)?
                .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?;
            let expected_layout_generation = match value.field("expected_layout_generation") {
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                ),
                None => None,
            };
            let expected_hierarchy_generation = match value.field("expected_hierarchy_generation") {
                Some(v) => Some(
                    v.as_u64()
                        .ok_or_else(|| err(ControlErrorCode::InvalidRequest))?,
                ),
                None => None,
            };
            let action = value
                .field("action")
                .ok_or_else(|| err(ControlErrorCode::InvalidAction))?;
            let action = parse_input_action_value(action).map_err(&err)?;
            Ok(ControlCommand::Input {
                window_id,
                expected_layout_generation,
                expected_hierarchy_generation,
                expected_session_id,
                action,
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
    pub window_id: u64,
    pub target_window: Option<SurfaceKey>,
    pub close_target: Option<SurfaceKey>,
    pub moved_window: Option<SurfaceKey>,
    pub from_workspace: usize,
    pub to_workspace: usize,
    pub from_index: usize,
    pub to_index: usize,
    pub reversible: bool,
}

fn action_workspace(target_workspace: u64) -> Result<usize, ControlErrorCode> {
    if target_workspace == 0 || target_workspace > WORKSPACE_COUNT as u64 {
        return Err(ControlErrorCode::InvalidTarget);
    }
    Ok((target_workspace - 1) as usize)
}

fn simulate_command(
    before: &Wm,
    command: WmCommand,
    output: TileRect,
    area: TileRect,
) -> (Wm, Option<SurfaceKey>) {
    let mut after = before.clone();
    let outcome = after.apply_command_in(command, output, area);
    let close = match outcome {
        super::wm::CommandOutcome::Close(surface) => Some(surface),
        _ => None,
    };
    (after, close)
}

/// Apply a closed action through the shared typed command reducer on a cloned
/// WM state without touching authority state. `resolve_window` maps an
/// authority-assigned stable window id to its live protocol surface key;
/// unknown/retired ids fail `unknown_window`. Explicit targets and explicit
/// preconditions (focused source for directional focus, current workspace for
/// workspace switch) are enforced here; physical dispatch resolves implicit
/// focus at dispatch time instead.
pub fn simulate_action(
    action: ControlAction,
    wm: &Wm,
    resolve_window: &dyn Fn(u64) -> Option<SurfaceKey>,
    output: TileRect,
    area: TileRect,
) -> Result<ActionSimulation, ControlErrorCode> {
    let reversible = action.reversible();
    let window_id = action.window_id();
    let target_window = if window_id == 0 {
        None
    } else {
        let surface = resolve_window(window_id).ok_or(ControlErrorCode::UnknownWindow)?;
        if !wm.contains(surface) {
            return Err(ControlErrorCode::UnknownWindow);
        }
        Some(surface)
    };
    let mut simulation = ActionSimulation {
        before: wm.clone(),
        after: wm.clone(),
        window_id,
        target_window,
        close_target: None,
        moved_window: None,
        from_workspace: 0,
        to_workspace: 0,
        from_index: 0,
        to_index: 0,
        reversible,
    };
    match action {
        ControlAction::MoveWindow {
            target_workspace,
            follow,
            ..
        } => {
            let target = action_workspace(target_workspace)?;
            let moved = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            let from_workspace = wm
                .workspace_of(moved)
                .ok_or(ControlErrorCode::UnknownWindow)?;
            if target == from_workspace {
                return Err(ControlErrorCode::SameWorkspace);
            }
            let from_index = wm
                .workspace_windows(from_workspace)
                .iter()
                .position(|key| *key == moved)
                .ok_or(ControlErrorCode::UnknownWindow)?;
            let to_index = wm.workspace_windows(target).len();
            let (after, _) = simulate_command(
                wm,
                WmCommand::MoveToWorkspace {
                    window: Some(moved),
                    target,
                    follow,
                },
                output,
                area,
            );
            if after.workspace_of(moved) != Some(target) {
                return Err(ControlErrorCode::UnknownWindow);
            }
            simulation.after = after;
            simulation.moved_window = Some(moved);
            simulation.from_workspace = from_workspace;
            simulation.to_workspace = target;
            simulation.from_index = from_index;
            simulation.to_index = to_index;
        }
        ControlAction::SwapWindow { direction, .. } => {
            let target = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            let (after, _) = simulate_command(
                wm,
                WmCommand::SwapDirection {
                    window: Some(target),
                    direction,
                },
                output,
                area,
            );
            if after.layout_equal(wm) {
                return Err(ControlErrorCode::NoTarget);
            }
            simulation.after = after;
        }
        ControlAction::FocusWindow { .. } => {
            let target = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            let (after, _) = simulate_command(wm, WmCommand::FocusWindow(target), output, area);
            if after.layout_equal(wm) {
                return Err(ControlErrorCode::NoChange);
            }
            simulation.after = after;
        }
        ControlAction::FocusDirection { direction, .. } => {
            let target = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            if wm.focused() != Some(target) {
                return Err(ControlErrorCode::NotFocused);
            }
            let (after, _) =
                simulate_command(wm, WmCommand::FocusDirection(direction), output, area);
            if after.layout_equal(wm) {
                return Err(ControlErrorCode::NoTarget);
            }
            simulation.after = after;
        }
        ControlAction::SwitchWorkspace { target_workspace } => {
            let target = action_workspace(target_workspace)?;
            let (after, _) = simulate_command(wm, WmCommand::SwitchWorkspace(target), output, area);
            if after.layout_equal(wm) {
                return Err(ControlErrorCode::SameWorkspace);
            }
            simulation.after = after;
        }
        ControlAction::ToggleFloat { .. } => {
            let target = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            let (after, _) =
                simulate_command(wm, WmCommand::ToggleFloat(Some(target)), output, area);
            if after.layout_equal(wm) {
                return Err(ControlErrorCode::StateRejected);
            }
            simulation.after = after;
        }
        ControlAction::ToggleFullscreen { .. } => {
            let target = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            let (after, _) =
                simulate_command(wm, WmCommand::ToggleFullscreen(Some(target)), output, area);
            if after.layout_equal(wm) {
                return Err(ControlErrorCode::StateRejected);
            }
            simulation.after = after;
        }
        ControlAction::CloseWindow { .. } => {
            let target = target_window.ok_or(ControlErrorCode::UnknownWindow)?;
            let (after, close) = simulate_command(wm, WmCommand::Close(Some(target)), output, area);
            if close != Some(target) {
                return Err(ControlErrorCode::UnknownWindow);
            }
            simulation.after = after;
            simulation.close_target = close;
        }
    }
    Ok(simulation)
}

/// Structural WM layout equality used for rollback supersession checks. Live
/// consumed-shortcut key tracking is intentionally ignored.
pub fn wm_layout_equal(a: &Wm, b: &Wm) -> bool {
    a.layout_equal(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::control_presentation::render_capabilities;
    use crate::core::wm::Wm;
    use crate::core::{
        MAX_CAPTURE_DIM, MAX_CAPTURE_FILE_BYTES, MAX_CAPTURE_PIXELS, MAX_CAPTURE_WORKING_BYTES,
        MAX_PENDING_CAPTURES, MAX_PENDING_CAPTURE_BYTES,
    };

    #[test]
    fn capabilities_are_bounded_canonical_and_closed() {
        let caps = render_capabilities();
        assert!(
            caps.len() <= MAX_CAPABILITIES_BYTES,
            "capabilities length {} exceeds bound {MAX_CAPABILITIES_BYTES}",
            caps.len()
        );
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
                "rollback",
                "capture",
                "input"
            ]
        );
        let actions = value
            .field("actions")
            .and_then(JsonValue::as_array)
            .unwrap();
        assert_eq!(actions.len(), ACTIONS.len());
        assert_eq!(
            actions[0].field("name").and_then(JsonValue::as_str),
            Some("layout.move_window")
        );
        let action_names: Vec<&str> = actions
            .iter()
            .filter_map(|action| action.field("name").and_then(JsonValue::as_str))
            .collect();
        assert_eq!(
            action_names,
            vec![
                "layout.move_window",
                "layout.swap_window",
                "focus.window",
                "focus.direction",
                "workspace.switch",
                "window.toggle_float",
                "window.toggle_fullscreen",
                "window.close"
            ]
        );
        assert!(!actions[7]
            .field("reversible")
            .and_then(JsonValue::as_bool)
            .unwrap_or(true));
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
        assert_eq!(
            limits
                .field("max_input_response_bytes")
                .and_then(JsonValue::as_u64),
            Some(MAX_INPUT_RESPONSE_BYTES as u64)
        );
        assert_eq!(
            limits.field("max_capture_dim").and_then(JsonValue::as_u64),
            Some(u64::from(MAX_CAPTURE_DIM))
        );
        assert_eq!(
            limits
                .field("max_capture_pixels")
                .and_then(JsonValue::as_u64),
            Some(MAX_CAPTURE_PIXELS as u64)
        );
        assert_eq!(
            limits
                .field("max_capture_file_bytes")
                .and_then(JsonValue::as_u64),
            Some(MAX_CAPTURE_FILE_BYTES as u64)
        );
        assert_eq!(
            limits
                .field("max_capture_working_bytes")
                .and_then(JsonValue::as_u64),
            Some(MAX_CAPTURE_WORKING_BYTES as u64)
        );
        assert_eq!(
            limits
                .field("max_pending_captures")
                .and_then(JsonValue::as_u64),
            Some(MAX_PENDING_CAPTURES as u64)
        );
        assert_eq!(
            limits
                .field("max_pending_capture_bytes")
                .and_then(JsonValue::as_u64),
            Some(MAX_PENDING_CAPTURE_BYTES as u64)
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
        let authorization = value.field("authorization").expect("authorization");
        assert_eq!(
            authorization.field("model").and_then(JsonValue::as_str),
            Some("local_same_uid_private_socket_cli_trust_only")
        );
        assert_eq!(
            authorization
                .field("delegated_agent_permissions")
                .and_then(JsonValue::as_str),
            Some("none_not_implemented")
        );
        let confirmations = value
            .field("confirmation_levels")
            .and_then(JsonValue::as_array)
            .unwrap();
        let confirmation_names: Vec<&str> = confirmations
            .iter()
            .filter_map(|entry| entry.field("name").and_then(JsonValue::as_str))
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
        assert_eq!(
            confirmations[3]
                .field("available")
                .and_then(JsonValue::as_bool),
            Some(false)
        );
    }

    #[test]
    fn request_and_action_parsing_is_closed_and_bounded() {
        let session = "0123456789abcdef".to_string();
        let cmd = parse_request_json(
            &ControlCommand::Apply {
                action: ControlAction::MoveWindow {
                    window_id: 9,
                    target_workspace: 2,
                    follow: true,
                },
                expected_layout_generation: 7,
                expected_session_id: session.clone(),
            }
            .render_request_json(),
        )
        .expect("round trip apply");
        assert_eq!(
            cmd,
            ControlCommand::Apply {
                action: ControlAction::MoveWindow {
                    window_id: 9,
                    target_workspace: 2,
                    follow: true
                },
                expected_layout_generation: 7,
                expected_session_id: session,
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
        let version = r#"{"protocol_version":1,"op":"events","since":1}"#;
        assert_eq!(
            parse_request_json(version).unwrap_err().code,
            ControlErrorCode::UnsupportedVersion
        );
        let unsupported =
            r#"{"op":"apply","action":{"action":"config.set"},"expected_layout_generation":1}"#;
        assert_eq!(
            parse_request_json(unsupported).unwrap_err().code,
            ControlErrorCode::UnsupportedAction
        );
        let bad_target = r#"{"op":"validate","action":{"action":"layout.move_window","window_id":9,"target_workspace":11}}"#;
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
                r#"{"action":"layout.move_window","window_id":9,"target_workspace":1,"extra":1}"#
            ),
            Err(ControlErrorCode::InvalidAction)
        );
        assert_eq!(
            parse_action_json(
                r#"{"action":"layout.move_window","window_id":9,"target_workspace":2}"#
            ),
            Ok(ControlAction::MoveWindow {
                window_id: 9,
                target_workspace: 2,
                follow: false
            })
        );
        assert_eq!(
            parse_action_json(
                r#"{"action":"layout.move_window","window_id":9,"target_workspace":2,"follow":true}"#
            ),
            Ok(ControlAction::MoveWindow {
                window_id: 9,
                target_workspace: 2,
                follow: true
            })
        );
        assert_eq!(
            parse_action_json(r#"{"action":"layout.move_window","target_workspace":2}"#),
            Err(ControlErrorCode::InvalidAction)
        );
        assert_eq!(
            parse_action_json(
                r#"{"action":"layout.move_window","window_id":0,"target_workspace":2}"#
            ),
            Err(ControlErrorCode::InvalidTarget)
        );
        let missing_session = r#"{"op":"apply","action":{"action":"layout.move_window","window_id":9,"target_workspace":2},"expected_layout_generation":1}"#;
        assert_eq!(
            parse_request_json(missing_session).unwrap_err().code,
            ControlErrorCode::InvalidRequest
        );
        let bad_session = r#"{"op":"apply","action":{"action":"layout.move_window","window_id":9,"target_workspace":2},"expected_layout_generation":1,"expected_session_id":"bad session"}"#;
        assert_eq!(
            parse_request_json(bad_session).unwrap_err().code,
            ControlErrorCode::InvalidRequest
        );
    }

    #[test]
    fn input_parsing_is_closed_bounded_and_round_trips() {
        let session = "0123456789abcdef".to_string();
        for action in [
            InputAction::PointerMove { x: 10, y: 20 },
            InputAction::PointerClick {
                x: 3,
                y: 4,
                button: 272,
            },
            InputAction::PointerAxis {
                x: 1,
                y: 2,
                axis: InputAxis::Vertical,
                value: -5,
            },
            InputAction::Key {
                keycode: 30,
                modifiers: 1,
            },
            InputAction::Text(TextInput::parse("Hi {a}", "AABBCCCDD").expect("valid text input")),
        ] {
            let command = ControlCommand::Input {
                window_id: 9,
                expected_layout_generation: Some(7),
                expected_hierarchy_generation: Some(11),
                expected_session_id: session.clone(),
                action,
            };
            let rendered = command.render_request_json();
            assert!(rendered.len() <= MAX_CONTROL_REQUEST_BYTES);
            assert_eq!(parse_request_json(&rendered), Ok(command));
        }
        let unicode = ControlCommand::Input {
            window_id: 9,
            expected_layout_generation: None,
            expected_hierarchy_generation: None,
            expected_session_id: session.clone(),
            action: InputAction::Text(
                TextInput::parse("ß ü@€", "ABCBDBE").expect("unicode text input"),
            ),
        };
        let rendered = unicode.render_request_json();
        assert!(rendered.len() <= MAX_CONTROL_REQUEST_BYTES, "{rendered}");
        assert_eq!(parse_request_json(&rendered), Ok(unicode));

        // D204: 1..=1024-byte payloads and >64 distinct symbols use the
        // backwards-compatible escape encoding for indices >=64.
        let wide_keys: String = (0..70u32)
            .map(|index| char::from_u32(0x0100 + index).expect("symbol"))
            .collect();
        let mut wide_sequence = String::from("A~");
        wide_sequence.push(INPUT_TEXT_ALPHABET[1] as char);
        wide_sequence.push(INPUT_TEXT_ALPHABET[5] as char);
        let wide = TextInput::parse(&wide_keys, &wide_sequence).expect("escaped sequence");
        assert_eq!(wide.sequence(), &[0, 69]);
        let wide_action = ControlCommand::Input {
            window_id: 9,
            expected_layout_generation: None,
            expected_hierarchy_generation: None,
            expected_session_id: session.clone(),
            action: InputAction::Text(wide),
        };
        let wide_rendered = wide_action.render_request_json();
        assert!(
            wide_rendered.contains("\"sequence\":\"A~BF\""),
            "{wide_rendered}"
        );
        assert!(wide_rendered.len() <= MAX_CONTROL_REQUEST_BYTES);
        assert_eq!(parse_request_json(&wide_rendered), Ok(wide_action));
        let max_text =
            TextInput::parse("x", &"A".repeat(MAX_INPUT_TEXT_BYTES)).expect("1024-byte payload");
        assert_eq!(max_text.char_count(), MAX_INPUT_TEXT_BYTES);
        let max_command = ControlCommand::Input {
            window_id: 9,
            expected_layout_generation: None,
            expected_hierarchy_generation: None,
            expected_session_id: session.clone(),
            action: InputAction::Text(max_text),
        };
        let max_rendered = max_command.render_request_json();
        assert!(max_rendered.len() <= MAX_CONTROL_REQUEST_BYTES);
        assert_eq!(parse_request_json(&max_rendered), Ok(max_command));
        let too_many_keys: String = (0..(MAX_INPUT_TEXT_UNIQUE as u32 + 1))
            .map(|index| char::from_u32(0x00a1 + index).expect("unique symbol"))
            .collect();
        assert_eq!(
            TextInput::parse(&too_many_keys, "A"),
            Err(ControlErrorCode::InvalidAction)
        );
        assert_eq!(
            TextInput::parse("ab", "A~"),
            Err(ControlErrorCode::InvalidAction)
        );
        let base = r#"{"op":"input","window_id":9,"expected_session_id":"s","action":"#;
        let parse = |action: &str| parse_request_json(&format!("{base}{action}}}"));
        assert_eq!(
            parse(r#"{"action":"pointer_move","x":1,"y":2,"extra":1}"#)
                .unwrap_err()
                .code,
            ControlErrorCode::InvalidAction
        );
        assert_eq!(
            parse(r#"{"action":"pointer_move","x":-1,"y":2}"#)
                .unwrap()
                .op_label(),
            "input"
        );
        assert_eq!(
            parse(r#"{"action":"pointer_move","x":-5000,"y":2}"#)
                .unwrap_err()
                .code,
            ControlErrorCode::InvalidAction
        );
        assert_eq!(
            parse(r#"{"action":"pointer_click","x":1,"y":2,"button":70000}"#)
                .unwrap_err()
                .code,
            ControlErrorCode::InvalidAction
        );
        assert_eq!(
            parse(r#"{"action":"pointer_axis","x":1,"y":2,"axis":"diagonal","value":1}"#)
                .unwrap_err()
                .code,
            ControlErrorCode::InvalidAction
        );
        assert_eq!(
            parse(r#"{"action":"pointer_axis","x":1,"y":2,"axis":"vertical","value":0}"#)
                .unwrap_err()
                .code,
            ControlErrorCode::InvalidAction
        );
        assert_eq!(
            parse(r#"{"action":"key","keycode":0}"#).unwrap_err().code,
            ControlErrorCode::InvalidAction
        );
        assert_eq!(
            parse(r#"{"action":"key","keycode":30,"modifiers":256}"#)
                .unwrap_err()
                .code,
            ControlErrorCode::InvalidAction
        );
        let missing_session = r#"{"protocol_version":7,"op":"input","window_id":9,"action":{"action":"key","keycode":30}}"#;
        assert_eq!(
            parse_request_json(missing_session).unwrap_err().code,
            ControlErrorCode::InvalidRequest
        );
        let wrong_version = r#"{"protocol_version":4,"op":"input","window_id":9,"expected_session_id":"s","action":{"action":"key","keycode":30}}"#;
        assert_eq!(
            parse_request_json(wrong_version).unwrap_err().code,
            ControlErrorCode::UnsupportedVersion
        );
        for bad in [
            r#"{"action":"text","keys":"aa","sequence":"AA"}"#,
            r#"{"action":"text","keys":"a","sequence":"B"}"#,
            r#"{"action":"text","keys":"a\u0001","sequence":"AA"}"#,
            r#"{"action":"text","keys":"","sequence":"A"}"#,
            r#"{"action":"text","keys":"a","sequence":"!"}"#,
            r#"{"action":"text","keys":"a","sequence":"A","x":1}"#,
            r#"{"action":"text","keys":"abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijkl","sequence":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#,
            r#"{"action":"key","keycode":30,"keys":"a","sequence":"A"}"#,
        ] {
            assert_eq!(
                parse(bad).unwrap_err().code,
                ControlErrorCode::InvalidAction,
                "must reject malformed text action {bad}"
            );
        }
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
        let ids = |id: u64| match id {
            1 => Some(a),
            2 => Some(b),
            _ => None,
        };
        let geom = TileRect::new(0, 0, 320, 240);
        let sim = simulate_action(
            ControlAction::MoveWindow {
                window_id: 2,
                target_workspace: 2,
                follow: false,
            },
            &wm,
            &ids,
            geom,
            geom,
        )
        .expect("valid move");
        assert!(wm_layout_equal(&wm, &original));
        assert_eq!(sim.window_id, 2);
        assert_eq!(sim.moved_window, Some(b));
        assert_eq!(sim.from_workspace, 0);
        assert_eq!(sim.to_workspace, 1);
        assert_eq!(sim.from_index, 1);
        assert_eq!(sim.to_index, 0);
        assert_eq!(sim.after.workspace_of(b), Some(1));
        assert_eq!(sim.before.workspace_of(b), Some(0));
        // Moving an explicit non-focused window preserves current focus.
        let sim_a = simulate_action(
            ControlAction::MoveWindow {
                window_id: 1,
                target_workspace: 2,
                follow: false,
            },
            &wm,
            &ids,
            geom,
            geom,
        )
        .expect("valid non-focused move");
        assert_eq!(sim_a.moved_window, Some(a));
        assert_eq!(sim_a.after.focused(), Some(b));
        assert_eq!(
            simulate_action(
                ControlAction::MoveWindow {
                    window_id: 2,
                    target_workspace: 1,
                    follow: false
                },
                &wm,
                &ids,
                geom,
                geom
            )
            .unwrap_err(),
            ControlErrorCode::SameWorkspace
        );
        let empty = Wm::new();
        assert_eq!(
            simulate_action(
                ControlAction::MoveWindow {
                    window_id: 2,
                    target_workspace: 2,
                    follow: false
                },
                &empty,
                &ids,
                geom,
                geom
            )
            .unwrap_err(),
            ControlErrorCode::UnknownWindow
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
            r#"{"ok":true,"protocol":"pikes-control","protocol_version":1}"#
        )
        .is_err());
        assert!(validate_response_envelope(r#"{"ok":true,"protocol":"pikes-control"}"#).is_err());
        let huge = format!(
            "{{\"ok\":true,\"protocol\":\"pikes-control\",\"protocol_version\":7,\"x\":\"{}\"}}",
            "a".repeat(MAX_CONTROL_RESPONSE_BYTES)
        );
        assert!(validate_response_envelope(&huge).is_err());
        assert!(validate_response_envelope(
            r#"{"ok":true,"protocol":"pikes-control","protocol_version":7,"extra":[1,2,3]}"#
        )
        .is_ok());
    }

    #[test]
    fn lossless_json_64bit_integers_round_trip_at_maximum_values() {
        // Token fields (identifiers, generations, epochs, transactions, sequence
        // cursors, timestamps and opaque event payloads) are always canonical
        // decimal strings, even when the value is small.
        let mut b = SchemaBuilder::new(&ACTION_SCHEMA);
        b.label("action", "layout.move_window");
        b.u64("window_id", u64::MAX);
        b.u64("target_workspace", u64::MAX);
        let action = b.finish().expect("max action json");
        assert!(
            action.contains("\"window_id\":\"18446744073709551615\""),
            "{action}"
        );
        assert!(
            action.contains("\"target_workspace\":\"18446744073709551615\""),
            "{action}"
        );
        let parsed = parse_json(&action, MAX_CONTROL_REQUEST_BYTES).expect("parse action");
        assert_eq!(
            parsed.field("window_id").and_then(JsonValue::as_u64),
            Some(u64::MAX)
        );
        assert_eq!(
            parsed.field("target_workspace").and_then(JsonValue::as_u64),
            Some(u64::MAX)
        );

        // Non-token integers stay JSON numbers inside the IEEE-754 safe range
        // and become canonical decimal strings outside it, so a JavaScript
        // Number consumer never sees an inexact numeric literal.
        let mut r = SchemaBuilder::new(&RECT_SCHEMA);
        r.i64("x", 12);
        r.i64("y", -i64::MAX);
        r.u64("width", 80);
        r.u64("height", MAX_SAFE_JSON_INTEGER + 1);
        let rect = r.finish().expect("rect json");
        assert!(rect.contains("\"x\":12,"), "{rect}");
        assert!(rect.contains("\"y\":\"-9223372036854775807\""), "{rect}");
        assert!(rect.contains("\"width\":80,"), "{rect}");
        assert!(rect.contains("\"height\":\"9007199254740992\""), "{rect}");
        let parsed = parse_json(&rect, 512).expect("parse rect");
        assert_eq!(parsed.field("x").and_then(JsonValue::as_i64), Some(12));
        assert_eq!(
            parsed.field("y").and_then(JsonValue::as_i64),
            Some(-i64::MAX)
        );
        assert_eq!(parsed.field("width").and_then(JsonValue::as_u64), Some(80));
        assert_eq!(
            parsed.field("height").and_then(JsonValue::as_u64),
            Some(MAX_SAFE_JSON_INTEGER + 1)
        );

        // Signed extremes and the safe numeric boundary round-trip exactly.
        let mut r = SchemaBuilder::new(&RECT_SCHEMA);
        r.i64("x", i64::MIN);
        r.i64("y", i64::MAX);
        r.u64("width", MAX_SAFE_JSON_INTEGER);
        r.u64("height", 0);
        let rect = r.finish().expect("i64 extremes");
        assert!(rect.contains("\"x\":\"-9223372036854775808\""), "{rect}");
        assert!(rect.contains("\"y\":\"9223372036854775807\""), "{rect}");
        assert!(
            rect.contains(&format!("\"width\":{MAX_SAFE_JSON_INTEGER},")),
            "{rect}"
        );
        assert!(rect.contains("\"height\":0}"), "{rect}");
        let parsed = parse_json(&rect, 512).expect("parse extremes");
        assert_eq!(
            parsed.field("x").and_then(JsonValue::as_i64),
            Some(i64::MIN)
        );
        assert_eq!(
            parsed.field("y").and_then(JsonValue::as_i64),
            Some(i64::MAX)
        );
        assert_eq!(
            parsed.field("width").and_then(JsonValue::as_u64),
            Some(MAX_SAFE_JSON_INTEGER)
        );

        // Only canonical decimal strings parse back; hostile spellings reject.
        let hostile = parse_json(
            r#"{"a":"01","b":"+1","c":"-0","d":"-9223372036854775808"}"#,
            128,
        )
        .expect("parse hostile");
        assert!(hostile.field("a").and_then(JsonValue::as_u64).is_none());
        assert!(hostile.field("b").and_then(JsonValue::as_u64).is_none());
        assert!(hostile.field("c").and_then(JsonValue::as_i64).is_none());
        assert_eq!(
            hostile.field("d").and_then(JsonValue::as_i64),
            Some(i64::MIN)
        );

        // JS `Number` (IEEE-754 double) is exact through MAX_SAFE_JSON_INTEGER
        // and cannot distinguish the next integers; that is why they are
        // strings. Pinned-image runtime checks are recorded separately.
        assert_eq!(MAX_SAFE_JSON_INTEGER as f64, 9_007_199_254_740_991.0);
        assert_eq!(
            (MAX_SAFE_JSON_INTEGER + 1) as f64,
            (MAX_SAFE_JSON_INTEGER + 2) as f64
        );
    }

    #[test]
    fn schema_builder_fails_closed_on_mismatch() {
        let mut b = SchemaBuilder::new(&ACTION_SCHEMA);
        b.label("action", "layout.move_window");
        b.u64("window_id", 9);
        b.u64("target_workspace", 2);
        let ok = b.finish().expect("canonical action");
        assert!(ok.starts_with('{') && ok.ends_with('}'));
        let mut bad = SchemaBuilder::new(&ACTION_SCHEMA);
        bad.label("action", "layout.move_window");
        bad.u64("window_id", 9);
        bad.label("target_workspace", "2");
        assert!(bad.finish().is_err());
        let incomplete = SchemaBuilder::new(&ACTION_SCHEMA);
        assert!(incomplete.finish().is_err(), "action label is required");
        let mut order = SchemaBuilder::new(&ACTION_SCHEMA);
        order.u64("target_workspace", 2);
        order.label("action", "layout.move_window");
        assert!(order.finish().is_err());
    }
}
