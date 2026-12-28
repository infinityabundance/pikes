//! Bounded, redacted, deterministic diagnostic journal.
//!
//! The journal is observational metadata only. It stores a closed set of typed
//! event kinds and fixed-size scalar fields in a preallocated overwrite-oldest
//! ring. There are no strings, pixels, keycodes/keysyms/buttons, clipboard
//! contents, credentials, environment values, file paths or file descriptors
//! in a record: redaction is structural because the event enum cannot carry
//! them.
//!
//! Recording is allocation-free and does not perform I/O. The snapshot read
//! path returns a bounded number of records (and the authority serializes only
//! those bounded records through the private control hook). This module is
//! pure deterministic state: it contains no clocks, protocol handles, renderer
//! handles, file descriptors or unsafe code.

use super::control::{
    ControlActionCode, ControlRollbackOutcome, ControlTransactionOutcome, InputActionKind,
};
use super::presenter::{FallbackReason, PresenterMode};
use super::{FailureReason, StateError};

/// Fixed capacity of the in-memory journal ring.
pub const JOURNAL_CAPACITY: usize = 128;
/// Maximum number of records returned by one snapshot read.
pub const MAX_SNAPSHOT_RECORDS: usize = 64;

/// Closed set of journal event kinds. Adding a variant is a schema change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum JournalKind {
    ClientConnected,
    ClientDisconnected,
    WorkerSpawnScheduled,
    WorkerSpawned,
    WorkerSpawnFailed,
    WorkerSpawnRefused,
    WorkerReady,
    WorkerFailed,
    WorkerRetired,
    EpochAdvanced,
    RestorationStarted,
    RestorationCompleted,
    OutputEstablishFailed,
    OutputInvalidated,
    StaleRejected,
    DuplicateIgnored,
    SnapshotRejected,
    SnapshotBudgetRefused,
    CommitRejected,
    IpcRejected,
    OutboundQueueFull,
    OutboundQueueDropped,
    WorkerFaultInjected,
    FaultReleased,
    InputFocusChanged,
    InputInjection,
    InputRejected,
    InputSource,
    SeatLifecycle,
    WmSceneTransaction,
    SessionLock,
    PresenterFallback,
    ControlTransaction,
    ControlRollback,
    ControlTransactionPresented,
    ControlTransactionPresentationSuperseded,
    BindingTable,
    Capture,
    AgentInput,
}

impl JournalKind {
    /// Bounded static label used by the control-socket snapshot formatter.
    pub fn label(self) -> &'static str {
        match self {
            Self::ClientConnected => "client_connected",
            Self::ClientDisconnected => "client_disconnected",
            Self::WorkerSpawnScheduled => "worker_spawn_scheduled",
            Self::WorkerSpawned => "worker_spawned",
            Self::WorkerSpawnFailed => "worker_spawn_failed",
            Self::WorkerSpawnRefused => "worker_spawn_refused",
            Self::WorkerReady => "worker_ready",
            Self::WorkerFailed => "worker_failed",
            Self::WorkerRetired => "worker_retired",
            Self::EpochAdvanced => "epoch_advanced",
            Self::RestorationStarted => "restoration_started",
            Self::RestorationCompleted => "restoration_completed",
            Self::OutputEstablishFailed => "output_establish_failed",
            Self::OutputInvalidated => "output_invalidated",
            Self::StaleRejected => "stale_rejected",
            Self::DuplicateIgnored => "duplicate_ignored",
            Self::SnapshotRejected => "snapshot_rejected",
            Self::SnapshotBudgetRefused => "snapshot_budget_refused",
            Self::CommitRejected => "commit_rejected",
            Self::IpcRejected => "ipc_rejected",
            Self::OutboundQueueFull => "outbound_queue_full",
            Self::OutboundQueueDropped => "outbound_queue_dropped",
            Self::WorkerFaultInjected => "worker_fault_injected",
            Self::FaultReleased => "fault_released",
            Self::InputFocusChanged => "input_focus_changed",
            Self::InputInjection => "input_injection",
            Self::InputRejected => "input_rejected",
            Self::InputSource => "input_source",
            Self::SeatLifecycle => "seat_lifecycle",
            Self::WmSceneTransaction => "wm_scene_transaction",
            Self::SessionLock => "session_lock",
            Self::PresenterFallback => "presenter_fallback",
            Self::ControlTransaction => "control_transaction",
            Self::ControlRollback => "control_rollback",
            Self::ControlTransactionPresented => "control_transaction_presented",
            Self::ControlTransactionPresentationSuperseded => {
                "control_transaction_presentation_superseded"
            }
            Self::BindingTable => "binding_table",
            Self::Capture => "capture",
            Self::AgentInput => "agent_input",
        }
    }

    pub const ALL: &'static [JournalKind] = &[
        Self::ClientConnected,
        Self::ClientDisconnected,
        Self::WorkerSpawnScheduled,
        Self::WorkerSpawned,
        Self::WorkerSpawnFailed,
        Self::WorkerSpawnRefused,
        Self::WorkerReady,
        Self::WorkerFailed,
        Self::WorkerRetired,
        Self::EpochAdvanced,
        Self::RestorationStarted,
        Self::RestorationCompleted,
        Self::OutputEstablishFailed,
        Self::OutputInvalidated,
        Self::StaleRejected,
        Self::DuplicateIgnored,
        Self::SnapshotRejected,
        Self::SnapshotBudgetRefused,
        Self::CommitRejected,
        Self::IpcRejected,
        Self::OutboundQueueFull,
        Self::OutboundQueueDropped,
        Self::WorkerFaultInjected,
        Self::FaultReleased,
        Self::InputFocusChanged,
        Self::InputInjection,
        Self::InputRejected,
        Self::InputSource,
        Self::SeatLifecycle,
        Self::WmSceneTransaction,
        Self::SessionLock,
        Self::PresenterFallback,
        Self::ControlTransaction,
        Self::ControlRollback,
        Self::ControlTransactionPresented,
        Self::ControlTransactionPresentationSuperseded,
        Self::BindingTable,
        Self::Capture,
        Self::AgentInput,
    ];
}

/// Closed output-establishment failure stage codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum OutputFailureStage {
    CreateFault = 1,
    CreateIo = 2,
    InvalidateFault = 3,
    InvalidateIo = 4,
    PublishFault = 5,
    PublishIo = 6,
    DirectInvalidate = 7,
}

/// Closed snapshot rejection reason codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SnapshotRejectReason {
    UnsupportedFormat = 1,
    InvalidGeometry = 2,
    Stride = 3,
    Bounds = 4,
    OverLimit = 5,
    ArenaMissing = 6,
    ArenaExhausted = 7,
    ShmAccess = 8,
    OutputIo = 9,
    Other = 255,
}

/// Closed input command kind codes (types only; no keycode/button/coordinate).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InputCommandKind {
    Key = 1,
    Modifiers = 2,
    PointerMove = 3,
    PointerButton = 4,
    PointerAxis = 5,
}

/// Closed input command outcome codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InputOutcome {
    Applied = 1,
    NoFocus = 2,
    Duplicate = 3,
    Limit = 4,
    Ignored = 5,
    Rejected = 6,
    Consumed = 7,
}

/// Closed binding-table install outcomes (counts/generation only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum BindingTableOutcome {
    Installed = 1,
    Replaced = 2,
    Rejected = 3,
    Kept = 4,
}

/// Closed WM scene transaction outcomes (counts/metadata only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum WmSceneOutcome {
    Accepted = 1,
    Deferred = 2,
    Coalesced = 3,
}

/// Closed session-lock lifecycle event codes (counts/opaque ids only).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LockEventKind {
    Requested = 1,
    RejectedSecond = 2,
    SurfaceCreated = 3,
    SurfaceCommitted = 4,
    SurfaceDestroyed = 5,
    LockedSent = 6,
    Unlocked = 7,
    ClientLost = 8,
    WorkerFenced = 9,
    ProtocolRejected = 10,
    RejectedUnauthorized = 11,
    RejectedQuarantine = 12,
    TakeoverChallenge = 13,
    TakeoverAuthorized = 14,
    TakeoverRejected = 15,
    TakeoverStarted = 16,
}

/// Closed input-source lifecycle/event codes (opaque typed input delivery path;
/// never carries keycodes, buttons, coordinates or names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InputSourceEventKind {
    Attached = 1,
    Detached = 2,
    Rejected = 3,
    Delivered = 4,
}

/// Closed seat lifecycle event codes with counts only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SeatEventKind {
    Bind = 1,
    Release = 2,
    KeyboardGet = 3,
    KeyboardRelease = 4,
    PointerGet = 5,
    PointerRelease = 6,
    TouchRejected = 7,
    LimitRejected = 8,
}

/// Closed worker fault injection codes. Unknown names use `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FaultKind {
    None = 0,
    ExitStart = 1,
    BeforeReadyPause = 2,
    RecvPause = 3,
    AfterImportPause = 4,
    BeforeCompletionPause = 5,
    RestorePause = 6,
    AfterCompletionPause = 7,
    DuplicateCompletion = 8,
    StaleEpoch = 9,
    StaleSeq = 10,
    StaleExit = 11,
    Unknown = 255,
}

/// Closed spawn-refusal reason codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SpawnRefuseReason {
    NoOutput = 1,
    AlreadyAttached = 2,
    QuarantineFull = 3,
}

/// Closed IPC rejection reason codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum IpcRejectReason {
    Protocol = 1,
    UnexpectedAuthorityMessage = 2,
}

/// Closed failure reason codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FailureCode {
    Exit = 1,
    Stall = 2,
    Protocol = 3,
    SpawnFailed = 4,
    WorkerError = 5,
    PresenterClosed = 6,
}

/// Closed state error codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum StateErrorCode {
    LayerLimit = 1,
    InFlightFull = 2,
    PendingCallbacksFull = 3,
    InvalidGeometry = 4,
    SequenceExhausted = 5,
    EpochExhausted = 6,
    Locked = 7,
}

pub fn failure_code(reason: FailureReason) -> FailureCode {
    match reason {
        FailureReason::Exit => FailureCode::Exit,
        FailureReason::Stall => FailureCode::Stall,
        FailureReason::Protocol => FailureCode::Protocol,
        FailureReason::SpawnFailed => FailureCode::SpawnFailed,
        FailureReason::WorkerError => FailureCode::WorkerError,
        FailureReason::PresenterClosed => FailureCode::PresenterClosed,
    }
}

pub fn state_error_code(err: &StateError) -> StateErrorCode {
    match err {
        StateError::LayerLimit => StateErrorCode::LayerLimit,
        StateError::InFlightFull => StateErrorCode::InFlightFull,
        StateError::PendingCallbacksFull => StateErrorCode::PendingCallbacksFull,
        StateError::InvalidGeometry => StateErrorCode::InvalidGeometry,
        StateError::SequenceExhausted => StateErrorCode::SequenceExhausted,
        StateError::EpochExhausted => StateErrorCode::EpochExhausted,
        StateError::Locked => StateErrorCode::Locked,
    }
}

/// Reverse closed label for a lock event code stored in a journal record.
pub fn lock_event_label(code: u64) -> &'static str {
    match code {
        1 => "requested",
        2 => "rejected_second",
        3 => "surface_created",
        4 => "surface_committed",
        5 => "surface_destroyed",
        6 => "locked_sent",
        7 => "unlocked",
        8 => "client_lost",
        9 => "worker_fenced",
        10 => "protocol_rejected",
        11 => "rejected_unauthorized",
        12 => "rejected_quarantine",
        13 => "takeover_challenge",
        14 => "takeover_authorized",
        15 => "takeover_rejected",
        16 => "takeover_started",
        _ => "unknown",
    }
}

/// Reverse closed label for a WM scene transaction outcome code.
pub fn wm_scene_outcome_label(code: u64) -> &'static str {
    match code {
        1 => "accepted",
        2 => "deferred",
        3 => "coalesced",
        _ => "unknown",
    }
}

/// Reverse closed label for a worker failure code.
pub fn failure_code_label(code: u64) -> &'static str {
    match code {
        1 => "exit",
        2 => "stall",
        3 => "protocol",
        4 => "spawn_failed",
        5 => "worker_error",
        6 => "presenter_closed",
        _ => "unknown",
    }
}

/// Reverse closed label for a presenter mode code.
pub fn presenter_mode_label(code: u64) -> &'static str {
    match code {
        1 => "software",
        2 => "accelerated",
        3 => "guest",
        4 => "nested",
        _ => "unknown",
    }
}

/// Reverse closed label for a presenter fallback reason code.
pub fn fallback_reason_label(code: u64) -> &'static str {
    match code {
        1 => "startup_failure",
        2 => "consecutive_failures",
        3 => "failure_rate",
        _ => "unknown",
    }
}

/// Closed capture outcome vocabulary recorded in the bounded journal (no
/// pixels, hashes or target paths are ever recorded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CaptureOutcome {
    Requested = 1,
    FreshWorker = 2,
    Unavailable = 3,
    Rejected = 4,
}

impl CaptureOutcome {
    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::Requested),
            2 => Some(Self::FreshWorker),
            3 => Some(Self::Unavailable),
            4 => Some(Self::Rejected),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::FreshWorker => "fresh_worker",
            Self::Unavailable => "unavailable",
            Self::Rejected => "rejected",
        }
    }
}

/// Closed outcome vocabulary for authorized target-bound agent input (no raw
/// keycodes, coordinates, buttons, modifiers or text are ever recorded).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum AgentInputOutcome {
    Dispatched = 1,
    Accepted = 2,
    Consumed = 3,
    Rejected = 4,
}

impl AgentInputOutcome {
    pub fn from_code(code: u64) -> Option<Self> {
        match code {
            1 => Some(Self::Dispatched),
            2 => Some(Self::Accepted),
            3 => Some(Self::Consumed),
            4 => Some(Self::Rejected),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dispatched => "dispatched",
            Self::Accepted => "accepted",
            Self::Consumed => "consumed",
            Self::Rejected => "rejected",
        }
    }
}

/// Closed set of typed journal events. Every variant carries only bounded
/// scalar metadata or an opaque authority identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JournalEvent {
    ClientConnected {
        connection: u64,
    },
    ClientDisconnected {
        connection: u64,
    },
    WorkerSpawnScheduled {
        attempt: u32,
        backoff_ms: u64,
    },
    WorkerSpawned {
        attempt: u32,
        fault: FaultKind,
    },
    WorkerSpawnFailed {
        reason: FailureCode,
    },
    WorkerSpawnRefused {
        reason: SpawnRefuseReason,
        output_epoch: u64,
    },
    WorkerReady {
        epoch: u64,
    },
    WorkerFailed {
        reason: FailureCode,
        detect_us: u64,
    },
    WorkerRetired {
        reason: FailureCode,
        killed: bool,
    },
    EpochAdvanced {
        from: u64,
        to: u64,
    },
    RestorationStarted {
        seq: u64,
        watermark: u64,
        layers: u64,
    },
    RestorationCompleted {
        seq: u64,
        detect_us: u64,
        recover_us: u64,
    },
    OutputEstablishFailed {
        stage: OutputFailureStage,
        epoch: u64,
    },
    OutputInvalidated {
        epoch: u64,
    },
    StaleRejected {
        seq: u64,
        epoch: u64,
    },
    DuplicateIgnored {
        seq: u64,
    },
    SnapshotRejected {
        reason: SnapshotRejectReason,
    },
    SnapshotBudgetRefused {
        live_bytes: u64,
        budget_bytes: u64,
    },
    CommitRejected {
        reason: StateErrorCode,
    },
    IpcRejected {
        reason: IpcRejectReason,
    },
    OutboundQueueFull {
        queued: u64,
    },
    OutboundQueueDropped {
        count: u64,
    },
    WorkerFaultInjected {
        fault: FaultKind,
    },
    FaultReleased {
        released: bool,
    },
    InputFocusChanged {
        mask: u8,
        keyboard_connection: u64,
        pointer_connection: u64,
    },
    InputInjection {
        kind: InputCommandKind,
        outcome: InputOutcome,
    },
    InputRejected {
        kind: InputCommandKind,
    },
    InputSource {
        event: InputSourceEventKind,
        outcome: InputOutcome,
    },
    SeatLifecycle {
        event: SeatEventKind,
        count: u32,
    },
    WmSceneTransaction {
        outcome: WmSceneOutcome,
        generation: u64,
    },
    SessionLock {
        event: LockEventKind,
        connection: u64,
        count: u32,
    },
    PresenterFallback {
        from: PresenterMode,
        to: PresenterMode,
        reason: FallbackReason,
        failures: u32,
    },
    ControlTransaction {
        action: ControlActionCode,
        outcome: ControlTransactionOutcome,
        txn: u64,
        generation: u64,
    },
    ControlRollback {
        outcome: ControlRollbackOutcome,
        target_txn: u64,
        new_txn: u64,
        generation: u64,
    },
    ControlTransactionPresented {
        txn: u64,
        scene_generation: u64,
        action: ControlActionCode,
        acked_scene_generation: u64,
    },
    ControlTransactionPresentationSuperseded {
        txn: u64,
        scene_generation: u64,
        action: ControlActionCode,
        committed_layout_generation: u64,
    },
    BindingTable {
        outcome: BindingTableOutcome,
        generation: u64,
        records: u64,
        defaults_active: bool,
    },
    Capture {
        outcome: CaptureOutcome,
        window_id: u64,
        width: u32,
        height: u32,
    },
    AgentInput {
        outcome: AgentInputOutcome,
        action: InputActionKind,
        window_id: u64,
    },
}

impl JournalEvent {
    fn encode(self) -> (JournalKind, [u64; 4]) {
        match self {
            Self::ClientConnected { connection } => {
                (JournalKind::ClientConnected, [connection, 0, 0, 0])
            }
            Self::ClientDisconnected { connection } => {
                (JournalKind::ClientDisconnected, [connection, 0, 0, 0])
            }
            Self::WorkerSpawnScheduled {
                attempt,
                backoff_ms,
            } => (
                JournalKind::WorkerSpawnScheduled,
                [u64::from(attempt), backoff_ms, 0, 0],
            ),
            Self::WorkerSpawned { attempt, fault } => (
                JournalKind::WorkerSpawned,
                [u64::from(attempt), fault as u64, 0, 0],
            ),
            Self::WorkerSpawnFailed { reason } => {
                (JournalKind::WorkerSpawnFailed, [reason as u64, 0, 0, 0])
            }
            Self::WorkerSpawnRefused {
                reason,
                output_epoch,
            } => (
                JournalKind::WorkerSpawnRefused,
                [reason as u64, output_epoch, 0, 0],
            ),
            Self::WorkerReady { epoch } => (JournalKind::WorkerReady, [epoch, 0, 0, 0]),
            Self::WorkerFailed { reason, detect_us } => {
                (JournalKind::WorkerFailed, [reason as u64, detect_us, 0, 0])
            }
            Self::WorkerRetired { reason, killed } => (
                JournalKind::WorkerRetired,
                [reason as u64, u64::from(killed), 0, 0],
            ),
            Self::EpochAdvanced { from, to } => (JournalKind::EpochAdvanced, [from, to, 0, 0]),
            Self::RestorationStarted {
                seq,
                watermark,
                layers,
            } => (JournalKind::RestorationStarted, [seq, watermark, layers, 0]),
            Self::RestorationCompleted {
                seq,
                detect_us,
                recover_us,
            } => (
                JournalKind::RestorationCompleted,
                [seq, detect_us, recover_us, 0],
            ),
            Self::OutputEstablishFailed { stage, epoch } => (
                JournalKind::OutputEstablishFailed,
                [stage as u64, epoch, 0, 0],
            ),
            Self::OutputInvalidated { epoch } => (JournalKind::OutputInvalidated, [epoch, 0, 0, 0]),
            Self::StaleRejected { seq, epoch } => (JournalKind::StaleRejected, [seq, epoch, 0, 0]),
            Self::DuplicateIgnored { seq } => (JournalKind::DuplicateIgnored, [seq, 0, 0, 0]),
            Self::SnapshotRejected { reason } => {
                (JournalKind::SnapshotRejected, [reason as u64, 0, 0, 0])
            }
            Self::SnapshotBudgetRefused {
                live_bytes,
                budget_bytes,
            } => (
                JournalKind::SnapshotBudgetRefused,
                [live_bytes, budget_bytes, 0, 0],
            ),
            Self::CommitRejected { reason } => {
                (JournalKind::CommitRejected, [reason as u64, 0, 0, 0])
            }
            Self::IpcRejected { reason } => (JournalKind::IpcRejected, [reason as u64, 0, 0, 0]),
            Self::OutboundQueueFull { queued } => {
                (JournalKind::OutboundQueueFull, [queued, 0, 0, 0])
            }
            Self::OutboundQueueDropped { count } => {
                (JournalKind::OutboundQueueDropped, [count, 0, 0, 0])
            }
            Self::WorkerFaultInjected { fault } => {
                (JournalKind::WorkerFaultInjected, [fault as u64, 0, 0, 0])
            }
            Self::FaultReleased { released } => {
                (JournalKind::FaultReleased, [u64::from(released), 0, 0, 0])
            }
            Self::InputFocusChanged {
                mask,
                keyboard_connection,
                pointer_connection,
            } => (
                JournalKind::InputFocusChanged,
                [u64::from(mask), keyboard_connection, pointer_connection, 0],
            ),
            Self::InputInjection { kind, outcome } => (
                JournalKind::InputInjection,
                [kind as u64, outcome as u64, 0, 0],
            ),
            Self::InputRejected { kind } => (JournalKind::InputRejected, [kind as u64, 0, 0, 0]),
            Self::InputSource { event, outcome } => (
                JournalKind::InputSource,
                [event as u64, outcome as u64, 0, 0],
            ),
            Self::SeatLifecycle { event, count } => (
                JournalKind::SeatLifecycle,
                [event as u64, u64::from(count), 0, 0],
            ),
            Self::WmSceneTransaction {
                outcome,
                generation,
            } => (
                JournalKind::WmSceneTransaction,
                [outcome as u64, generation, 0, 0],
            ),
            Self::SessionLock {
                event,
                connection,
                count,
            } => (
                JournalKind::SessionLock,
                [event as u64, connection, u64::from(count), 0],
            ),
            Self::PresenterFallback {
                from,
                to,
                reason,
                failures,
            } => (
                JournalKind::PresenterFallback,
                [from.code(), to.code(), reason.code(), u64::from(failures)],
            ),
            Self::ControlTransaction {
                action,
                outcome,
                txn,
                generation,
            } => (
                JournalKind::ControlTransaction,
                [action as u64, outcome as u64, txn, generation],
            ),
            Self::ControlRollback {
                outcome,
                target_txn,
                new_txn,
                generation,
            } => (
                JournalKind::ControlRollback,
                [outcome as u64, target_txn, new_txn, generation],
            ),
            Self::ControlTransactionPresented {
                txn,
                scene_generation,
                action,
                acked_scene_generation,
            } => (
                JournalKind::ControlTransactionPresented,
                [txn, scene_generation, action as u64, acked_scene_generation],
            ),
            Self::ControlTransactionPresentationSuperseded {
                txn,
                scene_generation,
                action,
                committed_layout_generation,
            } => (
                JournalKind::ControlTransactionPresentationSuperseded,
                [
                    txn,
                    scene_generation,
                    action as u64,
                    committed_layout_generation,
                ],
            ),
            Self::BindingTable {
                outcome,
                generation,
                records,
                defaults_active,
            } => (
                JournalKind::BindingTable,
                [
                    outcome as u64,
                    generation,
                    records,
                    u64::from(defaults_active),
                ],
            ),
            Self::Capture {
                outcome,
                window_id,
                width,
                height,
            } => (
                JournalKind::Capture,
                [
                    outcome as u64,
                    window_id,
                    u64::from(width),
                    u64::from(height),
                ],
            ),
            Self::AgentInput {
                outcome,
                action,
                window_id,
            } => (
                JournalKind::AgentInput,
                [outcome as u64, action as u64, window_id, 0],
            ),
        }
    }
}

/// One fixed-size journal record. `a..d` are kind-specific bounded scalars;
/// unused fields are zero. No record field can hold a variable-length value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalRecord {
    pub seq: u64,
    /// Worker generation/epoch at the time of the event.
    pub epoch: u64,
    /// Authority state generation (non-decreasing across accepted transitions).
    pub state_generation: u64,
    /// Layout intent generation at the time of the event.
    pub layout_generation: u64,
    /// Presentation sequence watermark at the time of the event.
    pub presentation_seq: u64,
    pub kind: JournalKind,
    pub a: u64,
    pub b: u64,
    pub c: u64,
    pub d: u64,
}

/// Bounded snapshot returned by a read of the ring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalSnapshot {
    /// At most `min(limit, MAX_SNAPSHOT_RECORDS)` most recent stored records in
    /// chronological (oldest-to-newest) order.
    pub records: Vec<JournalRecord>,
    pub capacity: usize,
    /// Total records ever recorded (including overwritten ones).
    pub total: u64,
    /// Records evicted from storage by the overwrite-oldest policy.
    pub dropped: u64,
    /// Records currently retained in the ring.
    pub stored: usize,
    /// Older retained records omitted by this bounded read.
    pub omitted: usize,
    pub truncated: bool,
    pub oldest_stored_seq: Option<u64>,
    pub newest_stored_seq: Option<u64>,
}

/// Fixed-capacity overwrite-oldest journal ring. Recording never allocates.
#[derive(Clone, Debug)]
pub struct Journal {
    records: [Option<JournalRecord>; JOURNAL_CAPACITY],
    write: usize,
    len: usize,
    next_seq: u64,
    total: u64,
    dropped: u64,
}

impl Journal {
    pub const fn new() -> Self {
        Self {
            records: [None; JOURNAL_CAPACITY],
            write: 0,
            len: 0,
            next_seq: 1,
            total: 0,
            dropped: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        JOURNAL_CAPACITY
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn total_recorded(&self) -> u64 {
        self.total
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Append one typed event. Allocation-free: writes one fixed slot in the
    /// preallocated ring and overwrites the oldest record when full.
    pub fn record(&mut self, epoch: u64, state_generation: u64, event: JournalEvent) -> u64 {
        self.record_full(epoch, state_generation, 0, 0, event)
    }

    /// Append one typed event with explicit layout-generation and presentation
    /// sequence stamps.
    pub fn record_full(
        &mut self,
        epoch: u64,
        state_generation: u64,
        layout_generation: u64,
        presentation_seq: u64,
        event: JournalEvent,
    ) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        let (kind, fields) = event.encode();
        let record = JournalRecord {
            seq,
            epoch,
            state_generation,
            layout_generation,
            presentation_seq,
            kind,
            a: fields[0],
            b: fields[1],
            c: fields[2],
            d: fields[3],
        };
        if self.len == JOURNAL_CAPACITY {
            self.dropped = self.dropped.saturating_add(1);
        } else {
            self.len += 1;
        }
        self.records[self.write] = Some(record);
        self.write = (self.write + 1) % JOURNAL_CAPACITY;
        self.total = self.total.saturating_add(1);
        seq
    }

    fn oldest_index(&self) -> usize {
        if self.len < JOURNAL_CAPACITY {
            0
        } else {
            self.write
        }
    }

    fn record_at(&self, chrono_index: usize) -> Option<JournalRecord> {
        if chrono_index >= self.len {
            return None;
        }
        let index = (self.oldest_index() + chrono_index) % JOURNAL_CAPACITY;
        self.records[index]
    }

    pub fn oldest_stored_seq(&self) -> Option<u64> {
        self.record_at(0).map(|r| r.seq)
    }

    pub fn newest_stored_seq(&self) -> Option<u64> {
        if self.len == 0 {
            None
        } else {
            self.record_at(self.len - 1).map(|r| r.seq)
        }
    }

    /// Chronological iterator over currently retained records (bounded by
    /// `JOURNAL_CAPACITY`).
    pub fn iter(&self) -> impl Iterator<Item = JournalRecord> + '_ {
        (0..self.len).filter_map(|i| self.record_at(i))
    }

    /// Most recent retained record whose kind satisfies `predicate`, scanning
    /// newest first. Bounded by `JOURNAL_CAPACITY` and allocation-free.
    pub fn last_matching<F>(&self, mut predicate: F) -> Option<JournalRecord>
    where
        F: FnMut(JournalKind) -> bool,
    {
        for i in (0..self.len).rev() {
            if let Some(record) = self.record_at(i) {
                if predicate(record.kind) {
                    return Some(record);
                }
            }
        }
        None
    }

    /// Bounded read: at most `min(max_records, MAX_SNAPSHOT_RECORDS)` most
    /// recent records in chronological order. Allocates only on this read path.
    pub fn snapshot(&self, max_records: usize) -> JournalSnapshot {
        let limit = max_records.min(MAX_SNAPSHOT_RECORDS);
        let count = limit.min(self.len);
        let omitted = self.len - count;
        let start = self.oldest_index();
        let mut records = Vec::with_capacity(count);
        for i in omitted..self.len {
            let index = (start + i) % JOURNAL_CAPACITY;
            if let Some(record) = self.records[index] {
                records.push(record);
            }
        }
        JournalSnapshot {
            records,
            capacity: JOURNAL_CAPACITY,
            total: self.total,
            dropped: self.dropped,
            stored: self.len,
            omitted,
            truncated: omitted > 0,
            oldest_stored_seq: self.oldest_stored_seq(),
            newest_stored_seq: self.newest_stored_seq(),
        }
    }
}

impl Default for Journal {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(kind: u64) -> JournalEvent {
        match kind % 4 {
            0 => JournalEvent::ClientConnected { connection: kind },
            1 => JournalEvent::DuplicateIgnored { seq: kind },
            2 => JournalEvent::WorkerFailed {
                reason: FailureCode::Exit,
                detect_us: kind,
            },
            _ => JournalEvent::SnapshotRejected {
                reason: SnapshotRejectReason::ArenaExhausted,
            },
        }
    }

    #[test]
    fn ring_overwrites_oldest_and_accounts_dropped_records() {
        let mut journal = Journal::new();
        assert!(journal.is_empty());
        assert_eq!(journal.capacity(), JOURNAL_CAPACITY);
        assert_eq!(journal.snapshot(MAX_SNAPSHOT_RECORDS).records.len(), 0);

        let extra = 7u64;
        for i in 0..(JOURNAL_CAPACITY as u64 + extra) {
            let seq = journal.record(10 + i, i, sample(i));
            assert_eq!(seq, i + 1, "sequence starts at one and increases by one");
        }
        assert_eq!(journal.len(), JOURNAL_CAPACITY);
        assert_eq!(journal.total_recorded(), JOURNAL_CAPACITY as u64 + extra);
        assert_eq!(journal.dropped(), extra);
        assert_eq!(
            journal.oldest_stored_seq(),
            Some(extra + 1),
            "overwrite-oldest retains the newest capacity records"
        );
        assert_eq!(
            journal.newest_stored_seq(),
            Some(JOURNAL_CAPACITY as u64 + extra)
        );

        let all = journal.iter().collect::<Vec<_>>();
        assert_eq!(all.len(), JOURNAL_CAPACITY);
        for pair in all.windows(2) {
            assert_eq!(pair[1].seq, pair[0].seq + 1);
        }
        assert_eq!(all[0].seq, extra + 1);
        assert_eq!(
            all.last().map(|r| r.seq),
            Some(JOURNAL_CAPACITY as u64 + extra)
        );
    }

    #[test]
    fn snapshot_is_most_recent_bounded_and_ordered() {
        let mut journal = Journal::new();
        for i in 0..(JOURNAL_CAPACITY as u64 + 5) {
            journal.record(1, i, sample(i));
        }
        let snap = journal.snapshot(4);
        assert_eq!(snap.records.len(), 4);
        assert_eq!(snap.capacity, JOURNAL_CAPACITY);
        assert_eq!(snap.stored, JOURNAL_CAPACITY);
        assert_eq!(snap.dropped, 5);
        assert_eq!(snap.omitted, JOURNAL_CAPACITY - 4);
        assert!(snap.truncated);
        let seqs: Vec<u64> = snap.records.iter().map(|r| r.seq).collect();
        let last = JOURNAL_CAPACITY as u64 + 5;
        assert_eq!(seqs, vec![last - 3, last - 2, last - 1, last]);
        for pair in snap.records.windows(2) {
            assert!(pair[1].seq > pair[0].seq);
            assert!(pair[1].state_generation >= pair[0].state_generation);
        }
        assert_eq!(snap.oldest_stored_seq, Some(6));
        assert_eq!(snap.newest_stored_seq, Some(last));

        // A larger request is capped at the snapshot bound, not ring capacity.
        let capped = journal.snapshot(usize::MAX);
        assert_eq!(capped.records.len(), MAX_SNAPSHOT_RECORDS);
        assert!(capped.truncated);
        assert_eq!(capped.omitted, JOURNAL_CAPACITY - MAX_SNAPSHOT_RECORDS);

        let empty = journal.snapshot(0);
        assert!(empty.records.is_empty());
        assert_eq!(empty.omitted, JOURNAL_CAPACITY);
        assert!(empty.truncated);
    }

    #[test]
    fn generation_and_epoch_are_preserved_per_record() {
        let mut journal = Journal::new();
        journal.record(1, 0, JournalEvent::WorkerReady { epoch: 1 });
        journal.record(
            2,
            3,
            JournalEvent::WorkerFailed {
                reason: FailureCode::Stall,
                detect_us: 42,
            },
        );
        journal.record(
            3,
            4,
            JournalEvent::RestorationCompleted {
                seq: 9,
                detect_us: 42,
                recover_us: 77,
            },
        );
        let records: Vec<JournalRecord> = journal.iter().collect();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].seq, 1);
        assert_eq!((records[0].epoch, records[0].state_generation), (1, 0));
        assert_eq!((records[1].epoch, records[1].state_generation), (2, 3));
        assert_eq!(records[1].kind, JournalKind::WorkerFailed);
        assert_eq!((records[1].a, records[1].b), (2, 42));
        assert_eq!((records[2].epoch, records[2].state_generation), (3, 4));
        assert_eq!(records[2].kind, JournalKind::RestorationCompleted);
        assert_eq!((records[2].a, records[2].b, records[2].c), (9, 42, 77));
        assert!(records.windows(2).all(|w| w[0].seq < w[1].seq));
        assert!(records
            .windows(2)
            .all(|w| w[0].state_generation <= w[1].state_generation));
    }

    #[test]
    fn every_kind_has_a_unique_bounded_label() {
        let mut seen = std::collections::BTreeSet::new();
        for &kind in JournalKind::ALL {
            let label = kind.label();
            assert!(!label.is_empty());
            assert!(label.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
            assert!(seen.insert(label), "duplicate journal label: {label}");
        }
        assert_eq!(seen.len(), JournalKind::ALL.len());
    }

    #[test]
    fn event_field_layout_is_closed_and_carries_no_strings() {
        let mut journal = Journal::new();
        journal.record(
            2,
            5,
            JournalEvent::InputInjection {
                kind: InputCommandKind::PointerAxis,
                outcome: InputOutcome::NoFocus,
            },
        );
        journal.record(
            2,
            5,
            JournalEvent::SeatLifecycle {
                event: SeatEventKind::Bind,
                count: 3,
            },
        );
        journal.record(
            2,
            5,
            JournalEvent::InputFocusChanged {
                mask: 3,
                keyboard_connection: 7,
                pointer_connection: 7,
            },
        );
        let records: Vec<JournalRecord> = journal.iter().collect();
        assert_eq!(
            (records[0].kind, records[0].a, records[0].b),
            (JournalKind::InputInjection, 5, 2)
        );
        // Unused scalar fields are zero.
        assert_eq!((records[0].c, records[0].d), (0, 0));
        assert_eq!(
            (records[1].kind, records[1].a, records[1].b),
            (JournalKind::SeatLifecycle, 1, 3)
        );
        assert_eq!(
            (records[2].a, records[2].b, records[2].c, records[2].d),
            (3, 7, 7, 0)
        );
    }
}
