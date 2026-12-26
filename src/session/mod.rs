//! Session authority: owns Wayland connections, protocol state, committed
//! scene snapshots, worker epochs and recovery. Never renders frames.

mod wayland;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::fs::{fcntl_add_seals, ftruncate, memfd_create, MemfdFlags, SealFlags};
use rustix::io::{fcntl_setfd, FdFlags};
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};
use rustix::net::sockopt::socket_peercred;
use rustix::net::{socketpair, AddressFamily, SocketFlags, SocketType};
use rustix::process::geteuid;
use smithay::output::{Mode as OutputMode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::wayland_protocols_wlr::layer_shell::v1::server::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, DisconnectReason, ObjectId,
};
use smithay::reexports::wayland_server::protocol::{wl_buffer, wl_callback, wl_shm, wl_surface};
use smithay::reexports::wayland_server::{Display, DisplayHandle, ListeningSocket, Resource};
use smithay::utils::Transform;
use smithay::wayland::compositor::{
    with_states, BufferAssignment, CompositorClientState, CompositorState, SurfaceAttributes,
};
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::shm::{with_buffer_contents, ShmState};
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_surface_v1::{
    self, ExtSessionLockSurfaceV1,
};
use wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::{
    self, ExtSessionLockV1,
};
use wayland_protocols::xdg::shell::server::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::server::xdg_toplevel::XdgToplevel;
use wayland_protocols::xdg::shell::server::xdg_wm_base::XdgWmBase;

use crate::arena::{arena_capacity, AuthorityArena};
use crate::backend::software::{
    covered_by_opaque_layer, layer_rect, FrameComposer, LayerView, Rect,
};
use crate::backend::worker::FAULT_NAMES;
use crate::core::input::{InputRect, InputResult, InputState, LayerInputSurface, LockInputSurface};
use crate::core::journal::{
    failure_code, state_error_code, FaultKind, InputCommandKind, InputOutcome,
    InputSourceEventKind, IpcRejectReason, Journal, JournalEvent, OutputFailureStage,
    SnapshotRejectReason, SpawnRefuseReason, WmSceneOutcome, MAX_SNAPSHOT_RECORDS,
};
use crate::core::layer::{compute_geometry, LayerError, LayerKind, LayerRegistry, LayerState};
use crate::core::lock::{
    output_slot_for_index, LockSurfaceError, LockSurfaceHandshake, LOCK_OUTPUT_COUNT,
    MAX_LOCK_SURFACES, SECURE_BLANK_COLOR,
};
pub use crate::core::presenter::PresenterMode;
use crate::core::presenter::{
    FallbackReason, PresenterFallback, PresenterOutcome, FALLBACK_MAX_CONSECUTIVE_FAILURES,
};
use crate::core::theme::{
    parse_omarchy_colors, rgb_to_xrgb_bytes, xrgb_bytes_to_hex, ThemeColors, MAX_THEME_BYTES,
};
use crate::core::wm::{TileRect, Wm, WmCommand, WORKSPACE_COUNT};
use crate::core::{
    ConnectionId, Effect, Event, FailureReason, Layer, PixelFormat, SessionCore, SnapshotId,
    StateError, SurfaceKey, WorkerEpoch, WorkerPhase, MAX_AGGREGATE_SNAPSHOT_BYTES, MAX_LAYERS,
    MAX_SURFACE_DIM, OUTPUT_HEIGHT, OUTPUT_WIDTH,
};
use crate::ipc::{
    recv_message_into, send_message_into, ArenaLayer, IpcError, LayerMeta, Message, PresentedStats,
};
use crate::output::{
    create_output_file, invalidate_output, FrameWriterState, OutputHeader, OUTPUT_FORMAT_XRGB8888,
    OUTPUT_VERSION,
};

const DEFAULT_WORKER_STALL_MS: u64 = 500;
/// Reserved authority-owned surface key for the secure lock blank layer.
const SECURE_BLANK_SURFACE: SurfaceKey = SurfaceKey {
    connection: ConnectionId(0),
    surface: 0,
};
const DEFAULT_RETIRE_GRACE_MS: u64 = 3000;
/// Maximum retired worker processes kept in the non-blocking quarantine list.
/// A worker is quarantined (and its epoch/resources pinned) from retirement
/// until `try_wait` proves it reaped; at this bound new worker spawns and new
/// lock engagement are refused fail-closed until a quarantined worker reaps.
pub(crate) const MAX_RETIRED_WORKERS: usize = 8;
/// Poll interval used by the event loop while a quarantined worker is awaiting
/// non-blocking reap. Bounded timer wakeups only while a retired worker lives.
const RETIRED_POLL_INTERVAL: Duration = Duration::from_millis(10);
/// Maximum configured trusted-locker executable allowlist entries.
const MAX_TRUSTED_LOCKERS: usize = 8;
/// Bounded one-shot takeover challenge / authorization tables.
const MAX_TAKEOVER_CHALLENGES: usize = 4;
const MAX_TAKEOVER_AUTHORIZATIONS: usize = 4;
const TAKEOVER_TTL: Duration = Duration::from_secs(5);
/// xdg_toplevel `state` wire value for `activated` (xdg-shell v1/v5).
const XDG_TOPLEVEL_STATE_ACTIVATED: u8 = 4;
/// Upper bound for the one-line status layout description.
const MAX_WM_STATUS_BYTES: usize = 4096;
/// Upper bound for the native Omarchy adapter state response.
const MAX_OMARCHY_STATE_BYTES: usize = 16 * 1024;
/// Bounded xdg_toplevel title/app_id labels retained by the authority for
/// display to the native adapter (control characters stripped).
pub(crate) const MAX_TITLE_BYTES: usize = 128;
pub(crate) const MAX_APP_ID_BYTES: usize = 64;

/// Bounds for the nonblocking private control socket. Accepted connections are
/// served incrementally from the event loop; a slow or stalled control reader
/// never blocks input dispatch or presentation.
const MAX_CONTROL_CONNECTIONS: usize = 8;
const MAX_CONTROL_LINE_BYTES: usize = 512;
const MAX_CONTROL_RESPONSE_BYTES: usize = 32 * 1024;
/// Per-iteration work budgets for the control plane. Sustained connection
/// churn is accepted and serviced incrementally across event-loop iterations
/// so Wayland dispatch, input injection, presentation and recovery stay
/// responsive; leftover work resumes on the next iteration.
const MAX_CONTROL_ACCEPTS_PER_ITERATION: usize = 4;
const MAX_CONTROL_SERVICE_CONNECTIONS_PER_ITERATION: usize = 4;
const MAX_CONTROL_READ_CALLS_PER_CONNECTION: usize = 4;
const MAX_CONTROL_WRITE_BYTES_PER_ITERATION: usize = 16 * 1024;
const MAX_CONTROL_REAPS_PER_ITERATION: usize = 2;
/// A control connection that makes no progress within the monotonic idle
/// window, or exceeds the absolute lifetime cap, is closed and its slot freed.
/// This prevents idle accepted sockets or partial-line readers from holding
/// all control slots indefinitely without blocking the event loop.
const CONTROL_IDLE_TIMEOUT: Duration = Duration::from_millis(1000);
const CONTROL_MAX_LIFETIME: Duration = Duration::from_secs(5);

/// Bounds for the optional private input-source IPC (`input.sock`). The
/// authority accepts one active same-uid source connection at a time (a new
/// connection replaces the old one, releasing held physical input), reads at
/// most `MAX_INPUT_LINE_BYTES`-bounded lines incrementally from the event loop
/// and never blocks protocol/presentation dispatch on a stalled source.
const MAX_INPUT_LINE_BYTES: usize = 256;
const MAX_INPUT_READ_CALLS_PER_ITERATION: usize = 4;
const MAX_INPUT_EVENTS_PER_ITERATION: usize = 32;
const MAX_INPUT_BYTES_PER_ITERATION: usize = 2048;
const MAX_INPUT_NAME_LEN: usize = 31;
const INPUT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_INPUT_ACCEPTS_PER_ITERATION: usize = 2;

/// Peer credentials captured at accept time for a private control connection.
/// Used only to gate authenticated takeover commands; ordinary control
/// commands keep their existing trusted-local harness semantics.
#[derive(Clone, Copy, Debug)]
struct ControlPeer {
    pid: i32,
    uid: u32,
    trusted_locker: bool,
}

struct ControlConnection {
    stream: UnixStream,
    peer: Option<ControlPeer>,
    read_buf: [u8; MAX_CONTROL_LINE_BYTES],
    read_len: usize,
    response: Vec<u8>,
    response_offset: usize,
    responded: bool,
    accepted_at: Instant,
    deadline: Instant,
}

impl ControlConnection {
    fn new(stream: UnixStream, peer: Option<ControlPeer>, now: Instant) -> Self {
        Self {
            stream,
            peer,
            read_buf: [0u8; MAX_CONTROL_LINE_BYTES],
            read_len: 0,
            response: Vec::new(),
            response_offset: 0,
            responded: false,
            accepted_at: now,
            deadline: Self::deadline_after(now, now),
        }
    }

    fn deadline_after(accepted_at: Instant, last_progress: Instant) -> Instant {
        (last_progress + CONTROL_IDLE_TIMEOUT).min(accepted_at + CONTROL_MAX_LIFETIME)
    }

    fn note_progress(&mut self, now: Instant) {
        self.deadline = Self::deadline_after(self.accepted_at, now);
    }
}

/// One active private input-source connection (neutral normalized events only;
/// no device paths, keymap or device-driver state live in the authority).
struct InputSourceConnection {
    stream: UnixStream,
    read_buf: [u8; MAX_INPUT_LINE_BYTES],
    read_len: usize,
    hello_done: bool,
    caps_keyboard: bool,
    caps_pointer: bool,
    name: String,
    accepted_at: Instant,
}

impl InputSourceConnection {
    fn new(stream: UnixStream, now: Instant) -> Self {
        Self {
            stream,
            read_buf: [0u8; MAX_INPUT_LINE_BYTES],
            read_len: 0,
            hello_done: false,
            caps_keyboard: false,
            caps_pointer: false,
            name: String::new(),
            accepted_at: now,
        }
    }

    fn caps_label(&self) -> String {
        match (self.caps_keyboard, self.caps_pointer) {
            (true, true) => "keyboard,pointer".to_string(),
            (true, false) => "keyboard".to_string(),
            (false, true) => "pointer".to_string(),
            _ => "-".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotTransport {
    /// Copy client rows into a scratch buffer, write the memfd, seal it
    /// (measured faster for small frames).
    Copy,
    /// Copy client rows directly into a writable mapping of the memfd, unmap,
    /// seal it (fewer copies; measured slower for the 76.8 KiB lab fixture).
    Mapped,
    /// Persistent authority-owned snapshot arena: client rows are copied once
    /// directly into a page-aligned slot; the worker maps the arena read-only
    /// once and receives `(offset, len)` slices without per-frame memfd,
    /// mapping or descriptor transfer.
    Arena,
}

/// Test-only presenter failure injection kind. Never set unless explicitly
/// requested by the lab court; bounded and deterministic (no shell/path
/// evaluation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TestPresenterFailKind {
    /// `spawn_worker` refuses before starting a worker process.
    Spawn,
    /// The spawned worker exits before Ready (`exit_start` fault).
    ExitStart,
}

impl TestPresenterFailKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Spawn => "spawn",
            Self::ExitStart => "exit_start",
        }
    }
}

/// Bounded test-only fault injected into spawns of one presenter mode.
/// `remaining` decrements for each matching spawn attempt until exhausted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TestPresenterFail {
    pub mode: PresenterMode,
    pub kind: TestPresenterFailKind,
    pub remaining: u32,
}

impl TestPresenterFail {
    /// Parse `MODE[:KIND][:COUNT]` with MODE software|accelerated|guest,
    /// KIND spawn|exit_start, COUNT a positive bounded counter (default 1).
    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut parts = spec.split(':');
        let mode = match parts.next() {
            Some("software") => PresenterMode::Software,
            Some("accelerated") => PresenterMode::Accelerated,
            Some("guest") => PresenterMode::Guest,
            Some(other) => return Err(format!("unknown presenter mode in test fault: {other}")),
            None => return Err("empty test presenter fault spec".to_string()),
        };
        let second = parts.next();
        let third = parts.next();
        if parts.next().is_some() {
            return Err(format!("invalid test presenter fault spec: {spec}"));
        }
        let parse_kind = |value: &str| match value {
            "spawn" => Some(TestPresenterFailKind::Spawn),
            "exit_start" | "exit" => Some(TestPresenterFailKind::ExitStart),
            _ => None,
        };
        let parse_count = |value: &str| {
            value
                .parse::<u32>()
                .ok()
                .filter(|count| *count > 0)
                .ok_or_else(|| format!("invalid test presenter fault count: {value}"))
        };
        let (kind, remaining) = match (second, third) {
            (None, None) => (TestPresenterFailKind::Spawn, 1),
            (Some(value), None) => match parse_kind(value) {
                Some(kind) => (kind, 1),
                None => (TestPresenterFailKind::Spawn, parse_count(value)?),
            },
            (Some(kind), Some(count)) => {
                let kind = parse_kind(kind)
                    .ok_or_else(|| format!("unknown test presenter fault kind: {kind}"))?;
                (kind, parse_count(count)?)
            }
            _ => unreachable!("split parts exhausted"),
        };
        Ok(Self {
            mode,
            kind,
            remaining,
        })
    }

    pub fn label(&self) -> String {
        format!(
            "{}:{}:{}",
            self.mode.label(),
            self.kind.label(),
            self.remaining
        )
    }
}

/// Deterministic output-establishment failure injection for tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputFaultStage {
    /// Fail before creating the new epoch output file.
    Create,
    /// Fail after creating, before initializing (invalidating) its header.
    Invalidate,
    /// Fail after initializing, before publishing the output symlink.
    Publish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputFault {
    pub stage: OutputFaultStage,
    /// Rotation attempts to fail; `0` fails every attempt.
    pub remaining: u32,
}

#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub runtime_dir: PathBuf,
    pub socket_name: String,
    pub worker_stall_ms: u64,
    pub worker_retire_grace_ms: u64,
    /// Aggregate live snapshot memory budget in bytes, enforced before a
    /// commit copies or allocates snapshot storage.
    pub snapshot_budget_bytes: u64,
    pub snapshot_transport: SnapshotTransport,
    /// Worker presentation mode passed as a neutral command-line flag.
    pub presenter_mode: PresenterMode,
    /// Benchmark-only in-process presentation path (same protocol/snapshot
    /// code, composition in the authority, no worker process/IPC/memfd). Not a
    /// supported recovery/session mode; used only for the lab baseline.
    pub in_process_presenter: bool,
    /// Persistent fault injected into every spawned worker (crash-loop tests).
    pub worker_fault: Option<String>,
    /// Deterministic output-establishment failure injection (tests only).
    pub output_fault: Option<OutputFault>,
    /// Enable the M1.2 authority-owned minimal tiling/focus/workspace WM.
    /// Default off preserves the M0/M1 unmanaged stacked-toplevel contract.
    pub wm_enabled: bool,
    /// Optional pinned Omarchy `colors.toml` file. The authority reads it
    /// directly (bounded parse, no shell evaluation) to derive the output root
    /// background color; missing/malformed input falls back to the default.
    pub theme_path: Option<PathBuf>,
    /// XRGB output background/root clear color (updated from `theme_path`).
    pub background: [u8; 4],
    /// Configured trusted-locker executable allowlist (canonical paths). Empty
    /// defaults fail-closed: every session-lock request is rejected.
    pub trusted_lockers: Vec<PathBuf>,
    /// Test-only deterministic simulation hook: while this path exists, retired
    /// worker processes are kept quarantined without `try_wait` reaping to
    /// simulate an unreapable (D-state) child. Never set in production.
    pub test_quarantine_hold: Option<PathBuf>,
    /// Bind the optional private `input.sock` input-source IPC. Default off:
    /// the synthetic `ctl.sock` hooks remain the only default lab input path.
    pub input_source_enabled: bool,
    /// Test-only bounded presenter failure injection (never set in production).
    pub test_presenter_fail: Option<TestPresenterFail>,
}

impl SessionConfig {
    pub fn new(runtime_dir: PathBuf) -> Self {
        Self {
            runtime_dir,
            socket_name: "wayland-0".to_string(),
            worker_stall_ms: DEFAULT_WORKER_STALL_MS,
            worker_retire_grace_ms: DEFAULT_RETIRE_GRACE_MS,
            snapshot_budget_bytes: MAX_AGGREGATE_SNAPSHOT_BYTES,
            snapshot_transport: SnapshotTransport::Copy,
            presenter_mode: PresenterMode::Software,
            in_process_presenter: false,
            worker_fault: None,
            output_fault: None,
            wm_enabled: false,
            theme_path: None,
            background: crate::backend::software::BACKGROUND,
            trusted_lockers: Vec::new(),
            test_quarantine_hold: None,
            input_source_enabled: false,
            test_presenter_fail: None,
        }
    }
}

pub enum SnapshotStorage {
    Sealed(File),
    /// Benchmark-only in-process presenter storage; same authority-owned copy
    /// without memfd sealing or descriptor transfer.
    Memory(Vec<u8>),
    /// Slot in the authority-owned snapshot arena. `len` is the logical pixel
    /// length; `alloc_len` is the page-rounded allocation returned by the
    /// arena allocator.
    Arena {
        offset: usize,
        alloc_len: usize,
        len: usize,
    },
}

pub struct SnapshotEntry {
    pub storage: SnapshotStorage,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    /// For arena slots: every worker epoch to which a message referencing
    /// this slot was enqueued for sending (pinned before the socket send
    /// succeeds so backpressure cannot release the slot underneath a queued
    /// message). Retirement requires each such epoch either to have
    /// acknowledged a superseding operation that no longer references the slot
    /// (current epoch) or to have been conclusively reaped (superseded epoch).
    /// Conclusively reaped epochs are pruned so persistent snapshots stay
    /// bounded across worker recovery. Acknowledging the original publication
    /// alone is not sufficient: the worker may still retain the slot in a
    /// composed layer map.
    pub sent_epochs: BTreeSet<u64>,
}

impl SnapshotEntry {
    pub fn byte_len(&self) -> u64 {
        u64::from(self.width)
            .saturating_mul(u64::from(self.height))
            .saturating_mul(4)
    }

    pub fn file(&self) -> Option<&File> {
        match &self.storage {
            SnapshotStorage::Sealed(file) => Some(file),
            SnapshotStorage::Memory(_) | SnapshotStorage::Arena { .. } => None,
        }
    }

    pub fn memory(&self) -> Option<&[u8]> {
        match &self.storage {
            SnapshotStorage::Memory(pixels) => Some(pixels.as_slice()),
            SnapshotStorage::Sealed(_) | SnapshotStorage::Arena { .. } => None,
        }
    }

    /// `(offset, alloc_len, len)` for an arena-backed snapshot.
    pub fn arena(&self) -> Option<(usize, usize, usize)> {
        match &self.storage {
            SnapshotStorage::Arena {
                offset,
                alloc_len,
                len,
            } => Some((*offset, *alloc_len, *len)),
            SnapshotStorage::Sealed(_) | SnapshotStorage::Memory(_) => None,
        }
    }
}

#[derive(Clone)]
enum InProcessRenderOp {
    Hello(Vec<Layer>),
    Scene(Vec<Layer>),
    Present(Layer),
    Remove(SurfaceKey),
}

fn layer_meta_of(layer: &Layer, stack: u32) -> LayerMeta {
    LayerMeta {
        surface: layer.surface,
        snapshot: layer.snapshot,
        generation: layer.generation,
        width: layer.width,
        height: layer.height,
        x: layer.x,
        y: layer.y,
        tile_width: layer.tile_width,
        tile_height: layer.tile_height,
        format: layer.format,
        stack,
    }
}

/// Content identity used by the benchmark-only in-process presenter, matching
/// the worker's unchanged-layer reuse rule (stack ordering is separate).
fn in_process_meta_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
    a.surface == b.surface
        && a.snapshot == b.snapshot
        && a.generation == b.generation
        && a.width == b.width
        && a.height == b.height
        && a.x == b.x
        && a.y == b.y
        && a.tile_width == b.tile_width
        && a.tile_height == b.tile_height
        && a.format == b.format
}

fn in_process_reused_layers(old: &[LayerMeta], next: &[LayerMeta]) -> u32 {
    let mut remaining: Vec<LayerMeta> = old.to_vec();
    let mut reused = 0u32;
    for meta in next {
        if let Some(index) = remaining
            .iter()
            .position(|candidate| in_process_meta_eq(candidate, meta))
        {
            remaining.remove(index);
            reused = reused.saturating_add(1);
        }
    }
    reused
}

fn in_process_rect_area(rect: Rect, width: u32, height: u32) -> u32 {
    let clipped = rect.clip_to(width, height);
    if clipped.is_empty() {
        return 0;
    }
    let area = clipped.width().saturating_mul(clipped.height());
    u32::try_from(area).unwrap_or(u32::MAX)
}

pub(crate) struct XdgSurfaceRecord {
    pub xdg_surface: XdgSurface,
    pub toplevel: XdgToplevel,
    pub initial_configure_sent: bool,
    /// Last configure serial sent on this surface. Serial numbers are
    /// non-zero and strictly increasing per surface.
    pub serial: u32,
    /// Last acknowledged (consumed) configure serial; an ack consumes this and
    /// every earlier configure serial.
    pub acked_serial: Option<u32>,
    /// True once a valid initial configure ack has been received; a buffer may
    /// not be committed before this (xdg_surface.unconfigured_buffer).
    pub configured: bool,
    /// Last tile size sent by the minimal WM configure path.
    pub configured_size: Option<(u32, u32)>,
    /// Last configured activated state sent by the minimal WM path.
    pub configured_active: bool,
    /// Bounded, control-free xdg_toplevel title (M1.5 adapter display).
    pub title: String,
    /// Bounded, control-free xdg_toplevel app_id (M1.5 adapter display).
    pub app_id: String,
}

/// Bound a client-supplied label for authority storage: drop control
/// characters (no terminal/log injection) and truncate on a UTF-8 boundary to
/// at most `max_bytes`.
pub(super) fn bounded_label(input: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for ch in input.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        if ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    out
}

fn hex_encode(input: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.as_bytes() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Authority-owned layer-shell protocol surface state (minimal
/// `zwlr_layer_shell_v1` v4 subset). Double-buffered client state is kept here
/// as pending/applied; configure/ack tracking is per-surface with nonzero
/// monotonic serials.
/// Authority-owned session-lock phase. `Engaging` covers a granted lock whose
/// secure lock frame/locked event has not yet been confirmed; `Lost` is the
/// permanent fail-closed state after lock client/object loss without a valid
/// `unlock_and_destroy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SessionLockPhase {
    Unlocked,
    Engaging,
    Locked,
    Lost,
}

impl SessionLockPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unlocked => "unlocked",
            Self::Engaging => "engaging",
            Self::Locked => "locked",
            Self::Lost => "lost",
        }
    }
}

/// Policy decision for an `ext_session_lock_manager_v1.lock` request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockRequestDecision {
    AcceptNew,
    AcceptTakeover,
    RejectUnauthorized,
    RejectTakeoverUnauthorized,
    RejectBusy,
    RejectQuarantine,
}

/// Authority-owned lock surface protocol state (minimal
/// `ext_session_lock_surface_v1` subset).
pub(crate) struct LockSurfaceRecord {
    pub lock_surface: ExtSessionLockSurfaceV1,
    pub connection: ConnectionId,
    pub output: u32,
    pub surface_key: SurfaceKey,
    pub handshake: LockSurfaceHandshake,
}

/// Per-output lock evidence: at most one lock surface per relevant output.
struct LockOutputRecord {
    surface_id: ObjectId,
    surface_key: SurfaceKey,
    committed: bool,
}

pub(crate) struct LayerSurfaceRecord {
    pub layer_surface: ZwlrLayerSurfaceV1,
    pub initial_layer: LayerKind,
    pub pending: LayerState,
    pub applied: LayerState,
    pub serial: u32,
    pub acked_serial: Option<u32>,
    pub initial_configure_sent: bool,
    pub configured: bool,
    pub configured_size: Option<(u32, u32)>,
    pub mapped: bool,
}

/// One deferred layer-surface buffer commit held inside the single bounded
/// pending scene target while worker admission backpressure clears.
#[derive(Clone)]
struct PendingLayerCommit {
    layer: Layer,
    connection: ConnectionId,
    callbacks: Vec<wl_callback::WlCallback>,
}

/// Single coalesced desired scene/WM target deferred by D42 admission
/// backpressure. Bounded: at most one candidate exists; newer WM commands,
/// removals, layer state changes and (for the same surface) layer commits
/// coalesce into it instead of queueing.
#[derive(Clone)]
struct PendingTarget {
    wm: Wm,
    layers: LayerRegistry,
    removals: BTreeSet<SurfaceKey>,
    commit: Option<PendingLayerCommit>,
}

pub struct PikesClientData {
    pub connection: ConnectionId,
    pub compositor_state: CompositorClientState,
    pub registry: Arc<ClientRegistry>,
    /// True only for connections accepted on the private trusted-locker socket.
    pub trusted_locker_channel: bool,
}

impl fmt::Debug for PikesClientData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PikesClientData(conn={})", self.connection.0)
    }
}

impl ClientData for PikesClientData {
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {
        self.registry.disconnect(self.connection);
    }

    fn debug(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

#[derive(Default)]
pub struct ClientRegistry {
    inner: Mutex<RegistryInner>,
}

#[derive(Default)]
struct RegistryInner {
    next_connection: u64,
    pending_disconnect: Vec<ConnectionId>,
    disconnected_total: u64,
}

impl ClientRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn register(&self) -> ConnectionId {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.next_connection = inner.next_connection.saturating_add(1);
        ConnectionId(inner.next_connection)
    }

    fn disconnect(&self, connection: ConnectionId) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.disconnected_total = inner.disconnected_total.saturating_add(1);
        if inner.pending_disconnect.len() < 1024 {
            inner.pending_disconnect.push(connection);
        }
    }

    fn drain_disconnects(&self) -> Vec<ConnectionId> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut inner.pending_disconnect)
    }

    fn is_disconnect_pending(&self, connection: ConnectionId) -> bool {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.pending_disconnect.contains(&connection)
    }
}

struct RetiredWorker {
    ipc: Option<OwnedFd>,
    child: Option<Child>,
    /// Instant at which SIGKILL must be sent (immediate for failure/fence
    /// retirement; `worker_retire_grace_ms` after a stall retirement).
    deadline: Instant,
    /// Worker epoch this process belongs to (for arena slot quarantine).
    epoch: u64,
    /// True once SIGKILL has been signalled; the entry then remains quarantined
    /// until `try_wait` proves the child reaped.
    sigkill_sent: bool,
}

/// One-shot takeover challenge issued to a trusted-locker control connection.
struct TakeoverChallenge {
    nonce: u64,
    pid: u32,
    uid: u32,
    deadline: Instant,
}

/// One-shot takeover authorization bound to the peer pid/uid of a new trusted
/// locker connection. Consumed by the next Lost lock request from that peer.
struct TakeoverAuthorization {
    pid: u32,
    uid: u32,
    deadline: Instant,
}

/// An arena slot awaiting retirement. `reader_epochs` lists every worker epoch
/// that holds a reference to the slot; it is reusable only when each epoch has
/// acknowledged a superseding operation that no longer references the slot
/// (current epoch) or has no live retired worker process (superseded).
/// Conclusively reaped epochs are pruned here as well.
struct ArenaRetire {
    offset: usize,
    alloc_len: usize,
    reader_epochs: BTreeSet<u64>,
}

/// Worker-visible arena ownership and shadow-order effects for a message.
/// Applied when the message is enqueued (or directly sent), before socket
/// transmission succeeds, so a queued arena reference pins its slot and
/// shadow order matches queue/send order. Actual transmission counters are
/// accounted separately only when the socket write succeeds.
enum WorkerStateEffect {
    None,
    PresentArena {
        snapshot: SnapshotId,
        seq: u64,
        surface: SurfaceKey,
        offset: u64,
    },
    HelloArena {
        seq: u64,
        layers: Vec<(SnapshotId, SurfaceKey, u64)>,
    },
    SceneArena {
        seq: u64,
        layers: Vec<(SnapshotId, SurfaceKey, u64)>,
    },
    Remove {
        seq: u64,
        surface: SurfaceKey,
        arena: bool,
    },
}

/// One authority-to-worker message awaiting a writable socket. The queue is
/// FIFO and bounded by `MAX_OUTBOUND_WORKER_MESSAGES`; owned descriptors keep
/// non-arena snapshot resources alive until the message is sent or the epoch
/// ends (arena slots are pinned at enqueue time).
struct QueuedSend {
    message: Message,
    fds: Vec<OwnedFd>,
}

/// Hard cap on queued authority-to-worker messages. SessionCore bounds in-flight
/// commits to `MAX_IN_FLIGHT` and the scene to `MAX_LAYERS`, so reachable
/// protocol obligations for one epoch fit comfortably below this cap.
const MAX_OUTBOUND_WORKER_MESSAGES: usize = 256;

fn send_borrowed(
    ipc: Option<&OwnedFd>,
    buf: &mut Vec<u8>,
    message: &Message,
    fds: &[BorrowedFd<'_>],
) -> Result<(), IpcError> {
    let Some(ipc) = ipc else {
        return Err(IpcError::Closed);
    };
    send_message_into(ipc.as_fd(), message, fds, buf)
}

/// One successfully sent authority-to-worker message that changes the worker's
/// layer map, tagged with the session sequence that acknowledges it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum WorkerOpKind {
    /// Full layer map replacement: `(surface, arena offset)` in send order.
    Hello(Vec<(SurfaceKey, u64)>),
    /// Atomic visible-scene replacement: `(surface, arena offset)` in send order.
    Scene(Vec<(SurfaceKey, u64)>),
    Present {
        surface: SurfaceKey,
        offset: u64,
    },
    Remove {
        surface: SurfaceKey,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct WorkerOp {
    seq: u64,
    kind: WorkerOpKind,
}

/// Authority-side shadow of the current worker epoch's applied layer map.
///
/// The authority pushes every successfully sent layer-affecting arena message
/// in monotonically increasing `seq` order and applies it only when the worker
/// acknowledges that `seq` (or a later one). Until a send is acknowledged it
/// still counts as a possible reader of the arena offsets it references.
///
/// The shadow is cleared whenever the current worker ends; old epochs are
/// tracked conservatively through the retired-worker process list instead.
#[derive(Debug, Default)]
struct WorkerSceneShadow {
    pending: VecDeque<WorkerOp>,
    scene: BTreeMap<SurfaceKey, u64>,
}

impl WorkerSceneShadow {
    fn push(&mut self, seq: u64, kind: WorkerOpKind) {
        // In Running, seq allocation order equals send order. On restoration
        // completion, queued PendingPresents were allocated after the Hello seq
        // and before the removal seqs allocated at completion, so sends remain
        // monotonic; `apply_ack(seq)` may therefore drain a FIFO prefix.
        debug_assert!(
            self.pending.back().is_none_or(|back| back.seq < seq),
            "worker layer ops must be sent in increasing seq order"
        );
        self.pending.push_back(WorkerOp { seq, kind });
    }

    fn push_hello(&mut self, seq: u64, layers: Vec<(SurfaceKey, u64)>) {
        self.push(seq, WorkerOpKind::Hello(layers));
    }

    fn push_scene(&mut self, seq: u64, layers: Vec<(SurfaceKey, u64)>) {
        self.push(seq, WorkerOpKind::Scene(layers));
    }

    fn push_present(&mut self, seq: u64, surface: SurfaceKey, offset: u64) {
        self.push(seq, WorkerOpKind::Present { surface, offset });
    }

    fn push_remove(&mut self, seq: u64, surface: SurfaceKey) {
        self.push(seq, WorkerOpKind::Remove { surface });
    }

    /// Apply all pending ops acknowledged by `seq` (inclusive) in FIFO order.
    /// Duplicate or lower sequence acknowledgements are idempotent.
    fn apply_ack(&mut self, seq: u64) {
        while let Some(front) = self.pending.front() {
            if front.seq > seq {
                break;
            }
            let op = self.pending.pop_front().expect("front exists");
            match op.kind {
                WorkerOpKind::Hello(layers) | WorkerOpKind::Scene(layers) => {
                    self.scene = layers.into_iter().collect();
                }
                WorkerOpKind::Present { surface, offset } => {
                    self.scene.insert(surface, offset);
                }
                WorkerOpKind::Remove { surface } => {
                    self.scene.remove(&surface);
                }
            }
        }
    }

    fn clear(&mut self) {
        self.pending.clear();
        self.scene.clear();
    }

    /// True if the current worker may read `offset`: it is present in the
    /// applied layer map or referenced by any pending unacknowledged send.
    fn references_offset(&self, offset: u64) -> bool {
        self.scene.values().any(|&o| o == offset)
            || self.pending.iter().any(|op| match &op.kind {
                WorkerOpKind::Hello(layers) | WorkerOpKind::Scene(layers) => {
                    layers.iter().any(|(_, o)| *o == offset)
                }
                WorkerOpKind::Present { offset: o, .. } => *o == offset,
                WorkerOpKind::Remove { .. } => false,
            })
    }
}

/// Retain only reader epochs that are still live.
fn retain_live_reader_epochs(epochs: &mut BTreeSet<u64>, live: &BTreeSet<u64>) {
    epochs.retain(|epoch| live.contains(epoch));
}

/// True if an arena slot may be recycled. Every reader epoch must either have
/// no live retired worker (superseded epochs) or, for the current epoch, no
/// remaining reference in the shadow (applied scene or pending sends). A
/// retired worker of any epoch blocks conservatively, including the current
/// epoch. An empty reader set (never sent to any worker) is immediately safe.
fn arena_slot_reusable(
    offset: u64,
    reader_epochs: &BTreeSet<u64>,
    current_epoch: u64,
    shadow: &WorkerSceneShadow,
    retired_epochs: &BTreeSet<u64>,
) -> bool {
    reader_epochs.iter().all(|&epoch| {
        if retired_epochs.contains(&epoch) {
            false
        } else if epoch == current_epoch {
            !shadow.references_offset(offset)
        } else {
            true
        }
    })
}

struct WorkerRuntime {
    child: Option<Child>,
    /// Epoch whose replacement spawn was refused only because the retired
    /// quarantine list was full; retried when a quarantined worker reaps.
    quarantine_spawn_waiting: Option<u64>,
    ipc: Option<OwnedFd>,
    worker_pid: Option<u32>,
    started_at: Option<Instant>,
    pending_spawn: Option<(u64, Instant)>,
    retired: Vec<RetiredWorker>,
    pending_fault: Option<String>,
    current_fault_marker: Option<PathBuf>,
    fault_counter: u64,
    outstanding_since: Option<Instant>,
    last_progress: Instant,
    shadow: WorkerSceneShadow,
    test_presenter_fail: Option<TestPresenterFail>,
}

impl WorkerRuntime {
    fn new(now: Instant) -> Self {
        Self {
            child: None,
            quarantine_spawn_waiting: None,
            ipc: None,
            worker_pid: None,
            started_at: None,
            pending_spawn: None,
            retired: Vec::new(),
            pending_fault: None,
            current_fault_marker: None,
            fault_counter: 0,
            outstanding_since: None,
            last_progress: now,
            shadow: WorkerSceneShadow::default(),
            test_presenter_fail: None,
        }
    }
}

pub struct SessionState {
    pub core: SessionCore,
    pub compositor_state: CompositorState,
    pub shm_state: ShmState,
    #[allow(dead_code)]
    pub output_manager_state: OutputManagerState,
    #[allow(dead_code)]
    output: Output,
    pub display_handle: DisplayHandle,
    runtime_dir: PathBuf,
    output_path: PathBuf,
    epoch_output_path: PathBuf,
    output_epoch: u64,
    output_file: File,
    output_writer: FrameWriterState,
    output_fault: Option<OutputFault>,
    arena: Option<AuthorityArena>,
    arena_retire: Vec<ArenaRetire>,
    arena_quarantine_reclaims: u64,
    arena_direct_reclaims: u64,
    /// True when a core epoch or live retired/queued epoch set changed and
    /// reader-epoch metadata may contain conclusively reaped epochs.
    reader_epochs_dirty: bool,
    config: SessionConfig,
    snapshots: BTreeMap<SnapshotId, SnapshotEntry>,
    next_snapshot_id: u64,
    in_process_frame_seq: u64,
    in_process_composer: FrameComposer,
    /// Benchmark-only in-process presenter layer metas in presentation order,
    /// mirroring the worker's ordered imported-layer vector.
    in_process_layers: Vec<LayerMeta>,
    pub(crate) surfaces: BTreeMap<SurfaceKey, wl_surface::WlSurface>,
    pub(crate) surface_keys: std::collections::HashMap<ObjectId, SurfaceKey>,
    pub(crate) generations: BTreeMap<SurfaceKey, u64>,
    pub(crate) xdg_records: std::collections::HashMap<ObjectId, XdgSurfaceRecord>,
    pub(crate) layer_records: std::collections::HashMap<ObjectId, LayerSurfaceRecord>,
    /// Authority-owned ext-session-lock state (M1.4). Lock state survives
    /// worker replacement and is owned only by the session authority.
    pub(crate) lock_phase: SessionLockPhase,
    lock_owner_connection: Option<ConnectionId>,
    lock_owner_object: Option<ObjectId>,
    lock_owner: Option<ExtSessionLockV1>,
    pub(crate) lock_surface_records: std::collections::HashMap<ObjectId, LockSurfaceRecord>,
    lock_outputs: BTreeMap<u32, LockOutputRecord>,
    lock_content_order: Vec<SurfaceKey>,
    lock_required_generation: u64,
    lock_retain_on_loss: bool,
    secure_blank_layer: Option<Layer>,
    pre_lock_wm_focus: Option<SurfaceKey>,
    lock_rejected_requests: u64,
    lock_rejected_unauthorized: u64,
    lock_rejected_quarantine: u64,
    lock_lost_owner_connection: Option<ConnectionId>,
    lock_takeover_nonce_next: u64,
    lock_takeover_challenges: Vec<TakeoverChallenge>,
    lock_takeover_authorizations: Vec<TakeoverAuthorization>,
    lock_takeover_challenge_count: u64,
    lock_takeover_authorized_count: u64,
    lock_takeover_rejected_auth: u64,
    lock_takeovers: u64,
    quarantine_refusals: u64,
    lock_unlocks: u64,
    lock_surface_commits: u64,
    /// Surfaces that have performed at least one wl_surface commit (used for
    /// `get_layer_surface` already_constructed validation).
    pub(crate) committed_surfaces: BTreeSet<SurfaceKey>,
    /// Authority-owned seat/input state (headless synthetic M1 milestone).
    pub(crate) input: InputState,
    /// Authority-owned minimal layer-shell registry (protocol layer state,
    /// stable insertion order, geometry, struts and usable-area derivation).
    pub(crate) layer_stack: LayerRegistry,
    /// Authority-owned pure minimal WM state (M1.2, enabled by `--wm`).
    pub(crate) wm: Wm,
    /// Single coalesced desired scene/WM target deferred by scene admission
    /// backpressure. Bounded: at most one candidate exists; newer commands,
    /// removals, layer state changes and same-surface layer commits coalesce
    /// into it instead of queueing.
    pending_target: Option<PendingTarget>,
    /// Theme colors configured from a pinned Omarchy colors.toml, or `None`
    /// when the default background is in use. Only the three bounded hex
    /// values parsed by `core::theme` are retained.
    theme_background: Option<String>,
    theme_foreground: Option<String>,
    theme_accent: Option<String>,
    wm_commands: u64,
    wm_tx_accepted: u64,
    wm_tx_deferred: u64,
    wm_tx_coalesced: u64,
    wm_retry_active: bool,
    hidden_commits: u64,
    pub(crate) keyboards: Vec<wayland::KeyboardRecord>,
    pub(crate) pointers: Vec<wayland::PointerRecord>,
    seat_objects: u32,
    synthetic_input_events: u64,
    synthetic_input_ignored: u64,
    synthetic_input_rejected: u64,
    callbacks: BTreeMap<u64, (ConnectionId, Vec<wl_callback::WlCallback>)>,
    pub(crate) clients: Arc<ClientRegistry>,
    next_surface_id: u64,
    started: Instant,
    worker: WorkerRuntime,
    /// Bounded presenter preference/fallback state (authority-owned).
    presenter: PresenterFallback,
    /// Software worker spawns performed after a presenter fallback.
    fallback_spawns: u64,
    ctl_listener: UnixListener,
    control_pending: Vec<ControlConnection>,
    /// Other pending control connections while `service_control` holds the
    /// pending list locally (excludes the connection being serviced) so status
    /// reports an accurate pending count during command execution.
    control_in_service: usize,
    control_accepted: u64,
    control_reaped: u64,
    /// Optional private input-source listener and active connection (neutral
    /// normalized input events; broker-owned device access stays off-authority).
    input_source_listener: Option<UnixListener>,
    input_source: Option<InputSourceConnection>,
    input_source_accepted: u64,
    input_source_events: u64,
    input_source_rejected: u64,
    input_source_disconnects: u64,
    journal: Journal,
    state_generation: u64,
    quitting: bool,
    rejected_commits: u64,
    last_worker_error: String,
    last_detect_us: u64,
    last_recover_us: u64,
    detect_at: Option<Instant>,
    recovering_from_failure: bool,
    ipc_messages: u64,
    ipc_fds_passed: u64,
    worker_send_buf: Vec<u8>,
    worker_recv_buf: Vec<u8>,
    retired_recv_buf: Vec<u8>,
    worker_outbound: VecDeque<QueuedSend>,
    outbound_peak: usize,
    snapshot_bytes_copied: u64,
    snapshots_created: u64,
    output_failures: u64,
    workers_spawned: u64,
    spawn_refusals: u64,
    /// Worker-reported composition-path counters (from `Presented`).
    worker_full_recomposes: u64,
    worker_damage_recomposes: u64,
    worker_skipped_composes: u64,
    worker_reused_layers: u64,
    worker_composed_pixels: u64,
    worker_last_reused_layers: u32,
    worker_last_composed_pixels: u32,
}

impl SessionState {
    fn now_ms(&self) -> u32 {
        (self.started.elapsed().as_millis() & 0xFFFF_FFFF) as u32
    }

    fn set_last_error(&mut self, msg: impl Into<String>) {
        self.last_worker_error = msg.into();
    }

    fn record_journal(&mut self, event: JournalEvent) {
        let epoch = self.core.epoch.0;
        let generation = self.state_generation;
        self.journal.record(epoch, generation, event);
    }

    fn record_journal_at(&mut self, epoch: u64, event: JournalEvent) {
        let generation = self.state_generation;
        self.journal.record(epoch, generation, event);
    }

    fn bump_state_generation(&mut self) {
        self.state_generation = self.state_generation.saturating_add(1);
    }

    fn note_input_injection(&mut self, kind: InputCommandKind, outcome: InputOutcome) {
        self.record_journal(JournalEvent::InputInjection { kind, outcome });
    }

    fn note_input_rejected(&mut self, kind: InputCommandKind) {
        self.synthetic_input_rejected = self.synthetic_input_rejected.saturating_add(1);
        self.record_journal(JournalEvent::InputRejected { kind });
    }

    fn record_worker_stats(&mut self, stats: PresentedStats) {
        self.worker_last_reused_layers = stats.reused_layers;
        self.worker_last_composed_pixels = stats.composed_pixels;
        self.worker_reused_layers = self
            .worker_reused_layers
            .saturating_add(u64::from(stats.reused_layers));
        self.worker_composed_pixels = self
            .worker_composed_pixels
            .saturating_add(u64::from(stats.composed_pixels));
        if stats.full_recompose {
            self.worker_full_recomposes = self.worker_full_recomposes.saturating_add(1);
        }
        if stats.damage_recompose {
            self.worker_damage_recomposes = self.worker_damage_recomposes.saturating_add(1);
        }
        if stats.skipped_compose {
            self.worker_skipped_composes = self.worker_skipped_composes.saturating_add(1);
        }
    }

    fn usable_area_for(&self, layers: &LayerRegistry) -> TileRect {
        match layers.usable_area(OUTPUT_WIDTH, OUTPUT_HEIGHT) {
            Ok(rect) => TileRect::new(rect.x, rect.y, rect.width, rect.height),
            Err(_) => TileRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT),
        }
    }

    fn wm_tile_in(&self, wm: &Wm, layers: &LayerRegistry, key: SurfaceKey) -> Option<TileRect> {
        let area = self.usable_area_for(layers);
        wm.tile_for_area(key, area)
    }

    fn wm_layer_for_in(
        &self,
        wm: &Wm,
        layers: &LayerRegistry,
        key: SurfaceKey,
        base: Layer,
    ) -> Option<Layer> {
        let tile = self.wm_tile_in(wm, layers, key)?;
        if tile.is_empty() {
            return None;
        }
        let mut layer = base;
        layer.x = tile.x;
        layer.y = tile.y;
        layer.tile_width = tile.width;
        layer.tile_height = tile.height;
        Some(layer)
    }

    fn layer_layer_for_in(
        &self,
        layers: &LayerRegistry,
        key: SurfaceKey,
        base: Layer,
    ) -> Option<Layer> {
        let surface = layers.get(key)?;
        if !surface.mapped {
            return None;
        }
        let rect = compute_geometry(&surface.state, OUTPUT_WIDTH, OUTPUT_HEIGHT).ok()?;
        if rect.is_empty() {
            return None;
        }
        let mut layer = base;
        layer.x = rect.x;
        layer.y = rect.y;
        layer.tile_width = rect.width;
        layer.tile_height = rect.height;
        Some(layer)
    }

    /// Complete ordered visible scene (bottom to top) for a tentative WM and
    /// layer registry: background < bottom < regular windows < top < overlay.
    /// Within a layer surfaces keep stable authority insertion order; WM
    /// windows keep stable workspace order; unmanaged regular windows keep
    /// ascending `SurfaceKey` order. `commit` optionally supplies a layer that
    /// is not yet in `core.scene` (a just-snapshotted commit).
    fn visible_layers_for(
        &self,
        wm: &Wm,
        layers: &LayerRegistry,
        commit: Option<Layer>,
        removals: &BTreeSet<SurfaceKey>,
    ) -> Vec<Layer> {
        let mut out = Vec::new();
        let push_layer_surface = |key: SurfaceKey, out: &mut Vec<Layer>| {
            let base = match commit {
                Some(layer) if layer.surface == key => layer,
                _ => match self.core.scene.get(&key) {
                    Some(layer) => *layer,
                    None => return,
                },
            };
            if let Some(layer) = self.layer_layer_for_in(layers, key, base) {
                out.push(layer);
            }
        };
        for kind in [LayerKind::Background, LayerKind::Bottom] {
            for key in layers.mapped_in_layer(kind) {
                push_layer_surface(key, &mut out);
            }
        }
        if self.config.wm_enabled {
            for key in wm.visible_windows() {
                let base = match commit {
                    Some(layer) if layer.surface == key => layer,
                    _ => match self.core.scene.get(&key) {
                        Some(layer) => *layer,
                        None => continue,
                    },
                };
                if let Some(layer) = self.wm_layer_for_in(wm, layers, key, base) {
                    out.push(layer);
                }
            }
        } else {
            let lock_active = self.core.lock_active();
            let mut keys: Vec<SurfaceKey> = self
                .core
                .scene
                .keys()
                .filter(|key| {
                    // While locked, `core.visible` holds only the lock overlay;
                    // the retained ordinary visible set is reconstructed from
                    // the hidden ordinary scene entries (all non-layer mapped
                    // toplevels in unmanaged mode).
                    (if lock_active {
                        !self.core.is_lock_scene_key(**key)
                    } else {
                        self.core.visible.contains(*key)
                    }) && !layers.contains(**key)
                        && !removals.contains(*key)
                })
                .copied()
                .collect();
            if let Some(layer) = commit {
                if !layers.contains(layer.surface)
                    && !removals.contains(&layer.surface)
                    && !keys.contains(&layer.surface)
                    && !self.core.is_lock_scene_key(layer.surface)
                {
                    keys.push(layer.surface);
                }
            }
            keys.sort();
            for key in keys {
                if let Some(layer) = commit.filter(|l| l.surface == key) {
                    out.push(layer);
                } else if let Some(layer) = self.core.scene.get(&key) {
                    out.push(*layer);
                }
            }
        }
        for kind in [LayerKind::Top, LayerKind::Overlay] {
            for key in layers.mapped_in_layer(kind) {
                push_layer_surface(key, &mut out);
            }
        }
        out
    }

    fn wm_visible_layers_for(&self, wm: &Wm, commit: Option<Layer>) -> Vec<Layer> {
        self.visible_layers_for(wm, &self.layer_stack, commit, &BTreeSet::new())
    }

    fn wm_note_scene_journal(
        &mut self,
        outcome: WmSceneOutcome,
        before_generation: u64,
        before_coalesced: u64,
    ) {
        let generation = self.core.scene_generation;
        if generation != before_generation {
            self.record_journal(JournalEvent::WmSceneTransaction {
                outcome,
                generation,
            });
        }
        if self.core.scene_coalesced > before_coalesced {
            self.record_journal(JournalEvent::WmSceneTransaction {
                outcome: WmSceneOutcome::Coalesced,
                generation,
            });
        }
    }

    fn wm_error_deferrable(err: &StateError) -> bool {
        matches!(
            err,
            StateError::InFlightFull | StateError::PendingCallbacksFull
        )
    }

    fn layer_input_surfaces_for(&self, layers: &LayerRegistry) -> Vec<LayerInputSurface> {
        let mut out = Vec::new();
        for kind in [
            LayerKind::Background,
            LayerKind::Bottom,
            LayerKind::Top,
            LayerKind::Overlay,
        ] {
            for key in layers.mapped_in_layer(kind) {
                let Some(surface) = layers.get(key) else {
                    continue;
                };
                let Ok(rect) = compute_geometry(&surface.state, OUTPUT_WIDTH, OUTPUT_HEIGHT) else {
                    continue;
                };
                if rect.is_empty() {
                    continue;
                }
                out.push(LayerInputSurface {
                    surface: key,
                    rect: InputRect::new(rect.x, rect.y, rect.width, rect.height),
                    layer: kind,
                    keyboard: surface.state.keyboard_interactivity,
                    order: surface.order,
                });
            }
        }
        out
    }

    fn sync_layer_input(&mut self) {
        let inputs = self.layer_input_surfaces_for(&self.layer_stack);
        let delta = self.input.sync_layer_surfaces(inputs);
        self.apply_input_delta(delta);
    }

    /// Apply one complete scene/WM target transaction. Admission covers the
    /// whole target; an accepted target replaces accepted WM/layer state and
    /// advances input/configures together, a deferrable failure keeps the one
    /// bounded pending target, and a non-deferrable rejection releases any
    /// pending layer commit resources and changes nothing.
    fn apply_scene_target(
        &mut self,
        target: PendingTarget,
        superseded: bool,
        what: &'static str,
        count_tx: bool,
    ) -> Result<(), StateError> {
        let commit_layer = target.commit.as_ref().map(|commit| commit.layer);
        let visible =
            self.visible_layers_for(&target.wm, &target.layers, commit_layer, &target.removals);
        let removals: Vec<SurfaceKey> = target.removals.iter().copied().collect();
        let callback_pending = commit_layer.is_some();
        let before_generation = self.core.scene_generation;
        let before_coalesced = self.core.scene_coalesced;
        let result = self.core.reduce(Event::WmTransaction {
            commit: commit_layer,
            remove: removals,
            visible,
            callback_pending,
        });
        match result {
            Ok(effects) => {
                self.wm = target.wm;
                self.layer_stack = target.layers;
                self.pending_target = None;
                if count_tx {
                    self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                }
                if let Some(commit) = target.commit {
                    if !commit.callbacks.is_empty() {
                        if let Some(seq) = effects.iter().find_map(|effect| match effect {
                            Effect::Committed { seq } => Some(*seq),
                            _ => None,
                        }) {
                            self.callbacks
                                .insert(seq, (commit.connection, commit.callbacks));
                        } else {
                            self.complete_callbacks_now(commit.callbacks);
                        }
                    }
                }
                if self.core.scene_generation != before_generation
                    || self.core.scene_coalesced > before_coalesced
                {
                    self.bump_state_generation();
                    self.wm_note_scene_journal(
                        WmSceneOutcome::Accepted,
                        before_generation,
                        before_coalesced,
                    );
                }
                self.apply_effects(effects, 0);
                self.wm_sync_input();
                self.wm_sync_configures();
                Ok(())
            }
            Err(err) if Self::wm_error_deferrable(&err) => {
                self.pending_target = Some(target);
                if count_tx {
                    self.wm_tx_deferred = self.wm_tx_deferred.saturating_add(1);
                    if superseded {
                        self.wm_tx_coalesced = self.wm_tx_coalesced.saturating_add(1);
                    }
                }
                let outcome = if superseded {
                    WmSceneOutcome::Coalesced
                } else {
                    WmSceneOutcome::Deferred
                };
                self.record_journal(JournalEvent::WmSceneTransaction {
                    outcome,
                    generation: self.core.scene_generation,
                });
                Err(err)
            }
            Err(err) => {
                if let Some(commit) = target.commit {
                    if !commit.callbacks.is_empty() {
                        self.complete_callbacks_now(commit.callbacks);
                    }
                    self.release_snapshot(commit.layer.snapshot);
                }
                self.set_last_error(format!("{what} rejected: {err:?}"));
                Err(err)
            }
        }
    }

    /// Attempt one complete WM scene transaction for `candidate`. On success
    /// the candidate becomes the accepted WM state and input routing/configures
    /// advance only after the core accepted the resulting scene generation. On
    /// admission rejection the candidate is retained as the single bounded
    /// coalesced pending target; accepted WM state, input routing and configures
    /// are untouched until a later retry succeeds.
    fn wm_try_apply(
        &mut self,
        mut candidate: Wm,
        superseded_pending: bool,
    ) -> Result<(), StateError> {
        candidate.copy_consumed_from(&self.wm);
        let target = match self.pending_target.clone() {
            Some(mut pending) => {
                pending.wm = candidate;
                pending
            }
            None => PendingTarget {
                wm: candidate,
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            },
        };
        self.apply_scene_target(target, superseded_pending, "wm transaction", true)
    }

    /// Retry the single coalesced pending scene target after budget frees.
    fn wm_retry_pending(&mut self) -> bool {
        if self.wm_retry_active {
            return false;
        }
        let Some(target) = self.pending_target.clone() else {
            return false;
        };
        self.wm_retry_active = true;
        let result = self.apply_scene_target(target, false, "pending scene", true);
        self.wm_retry_active = false;
        match result {
            Ok(()) => true,
            Err(err) => {
                self.set_last_error(format!("pending scene deferred: {err:?}"));
                false
            }
        }
    }

    fn wm_sync_input(&mut self) {
        if self.config.wm_enabled {
            let area = self.usable_area_for(&self.layer_stack);
            let mut visible = Vec::new();
            for key in self.wm.visible_windows() {
                if let Some(tile) = self.wm.tile_for_area(key, area) {
                    if !tile.is_empty() {
                        visible
                            .push((key, InputRect::new(tile.x, tile.y, tile.width, tile.height)));
                    }
                }
            }
            let delta = self.input.sync_wm_toplevels(&visible, self.wm.focused());
            self.apply_input_delta(delta);
        }
        self.sync_layer_input();
    }

    fn wm_sync_configures(&mut self) {
        if !self.config.wm_enabled {
            return;
        }
        let focus = self.wm.focused();
        let area = self.usable_area_for(&self.layer_stack);
        let mut desired = Vec::new();
        for key in self.wm.visible_windows() {
            if let Some(tile) = self.wm.tile_for_area(key, area) {
                if !tile.is_empty() {
                    desired.push((key, tile.width, tile.height, focus == Some(key)));
                }
            }
        }
        for (key, width, height, active) in desired {
            let Some(surface) = self.surfaces.get(&key) else {
                continue;
            };
            let id = surface.id();
            let Some(record) = self.xdg_records.get_mut(&id) else {
                continue;
            };
            if record.configured_size == Some((width, height)) && record.configured_active == active
            {
                continue;
            }
            let states: Vec<u8> = if active {
                vec![XDG_TOPLEVEL_STATE_ACTIVATED]
            } else {
                Vec::new()
            };
            record
                .toplevel
                .configure(width as i32, height as i32, states);
            record.serial = record.serial.wrapping_add(1);
            if record.serial == 0 {
                record.serial = 1;
            }
            record.xdg_surface.configure(record.serial);
            record.configured_size = Some((width, height));
            record.configured_active = active;
        }
    }

    /// Remove a tracked WM window atomically: the retained scene retirement and
    /// the remaining workspace's final visible set are one transaction. Input
    /// routing and configures advance only when the core accepts it; otherwise
    /// the whole removal stays in the single coalesced pending target.
    fn wm_drop_window(&mut self, key: SurfaceKey) {
        if !self.config.wm_enabled {
            return;
        }
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            let mut candidate = self.wm.clone();
            candidate.remove_window(key);
            self.wm = candidate;
            if self.core.scene.contains_key(&key) {
                if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: key }) {
                    self.bump_state_generation();
                    self.apply_effects(effects, 0);
                }
            }
            self.wm_sync_input();
            return;
        }
        let had_pending = self.pending_target.is_some();
        let mut candidate = self
            .pending_target
            .as_ref()
            .map(|pending| pending.wm.clone())
            .unwrap_or_else(|| self.wm.clone());
        candidate.copy_consumed_from(&self.wm);
        candidate.remove_window(key);
        let mut target = match self.pending_target.clone() {
            Some(mut pending) => {
                pending.wm = candidate;
                pending
            }
            None => PendingTarget {
                wm: candidate,
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            },
        };
        if target.removals.len() < MAX_LAYERS {
            target.removals.insert(key);
        }
        if let Err(err) = self.apply_scene_target(target, had_pending, "wm removal", true) {
            if Self::wm_error_deferrable(&err) {
                self.set_last_error(format!("wm removal deferred: {err:?}"));
            } else {
                self.set_last_error(format!("wm removal rejected: {err:?}"));
            }
        }
    }

    fn wm_handle_command(&mut self, command: WmCommand) {
        if !self.config.wm_enabled {
            return;
        }
        if self.core.lock_active() {
            return;
        }
        self.wm_commands = self.wm_commands.saturating_add(1);
        let had_pending = self.pending_target.is_some();
        let mut candidate = self
            .pending_target
            .as_ref()
            .map(|pending| pending.wm.clone())
            .unwrap_or_else(|| self.wm.clone());
        let changed = candidate.apply_command(command);
        if !changed && !had_pending {
            return;
        }
        if let Err(err) = self.wm_try_apply(candidate, had_pending) {
            self.set_last_error(format!("wm transaction deferred: {err:?}"));
        }
    }

    /// One-line deterministic status description of every tracked window:
    /// `conn:surface:ws:x:y:tile_w:tile_h:src_w:src_h:cfg_w:cfg_h:cfg_active:focus:visible`
    /// separated by `;`, ordered by workspace then stable window order.
    fn wm_layout_status(&self) -> String {
        let current = self.wm.current_workspace();
        let mut entries = Vec::new();
        for workspace in 0..WORKSPACE_COUNT {
            let order = self.wm.workspace_windows(workspace);
            let area = self.usable_area_for(&self.layer_stack);
            let layout = self.wm.layout_in_area(workspace, area);
            for (index, key) in order.iter().enumerate() {
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let scene = self.core.scene.get(key);
                let src_w = scene.map(|layer| layer.width).unwrap_or(0);
                let src_h = scene.map(|layer| layer.height).unwrap_or(0);
                let record = self
                    .surfaces
                    .get(key)
                    .and_then(|surface| self.xdg_records.get(&surface.id()));
                let (cfg_w, cfg_h, cfg_active) = match record {
                    Some(record) => {
                        let (w, h) = record.configured_size.unwrap_or((0, 0));
                        (w, h, record.configured_active)
                    }
                    None => (0, 0, false),
                };
                let focused = self.wm.focused_in(workspace) == Some(*key);
                let visible = workspace == current && !tile.is_empty();
                entries.push(format!(
                    "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
                    key.connection.0,
                    key.surface,
                    workspace + 1,
                    tile.x,
                    tile.y,
                    tile.width,
                    tile.height,
                    src_w,
                    src_h,
                    cfg_w,
                    cfg_h,
                    u8::from(cfg_active),
                    u8::from(focused),
                    u8::from(visible),
                ));
            }
        }
        let mut text = entries.join(";");
        if text.len() > MAX_WM_STATUS_BYTES {
            // All fields are ASCII digits/separators; find a safe ASCII cut.
            let mut cut = MAX_WM_STATUS_BYTES;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        if text.is_empty() {
            "-".to_string()
        } else {
            text
        }
    }

    /// Bounded authority state snapshot for the native Omarchy adapter.
    ///
    /// Every value is authority-owned and either numeric, a validated label or
    /// hex-encoded text; untrusted client strings never appear raw. Lines are
    /// key=value and the whole response is capped at `MAX_OMARCHY_STATE_BYTES`.
    fn omarchy_state_text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let _ = writeln!(out, "v=1");
        let _ = writeln!(out, "wm={}", u8::from(self.config.wm_enabled));
        let current = self.wm.current_workspace();
        let _ = writeln!(out, "workspace={}", current + 1);
        let _ = writeln!(out, "workspace_count={WORKSPACE_COUNT}");
        for workspace in 0..WORKSPACE_COUNT {
            let _ = writeln!(
                out,
                "workspace_entry={},{},{}",
                workspace + 1,
                u8::from(workspace == current),
                self.wm.workspace_windows(workspace).len()
            );
        }
        let focus = self.wm.focused();
        let focus_key = focus
            .map(|key| format!("{}:{}", key.connection.0, key.surface))
            .unwrap_or_else(|| "-".to_string());
        let (focus_app, focus_title) = focus.map(|key| self.window_labels(key)).unwrap_or_default();
        let _ = writeln!(out, "focus_key={focus_key}");
        let _ = writeln!(out, "focus_app_hex={}", hex_encode(&focus_app));
        let _ = writeln!(out, "focus_title_hex={}", hex_encode(&focus_title));
        let _ = writeln!(
            out,
            "locked={}",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        );
        let _ = writeln!(out, "lock_phase={}", self.lock_phase.label());
        let _ = writeln!(
            out,
            "theme_source={}",
            if self.theme_background.is_some() {
                "file"
            } else {
                "default"
            }
        );
        let _ = writeln!(
            out,
            "theme_background={}",
            self.theme_background.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            out,
            "theme_foreground={}",
            self.theme_foreground.as_deref().unwrap_or("-")
        );
        let _ = writeln!(
            out,
            "theme_accent={}",
            self.theme_accent.as_deref().unwrap_or("-")
        );
        let area = self.usable_area_for(&self.layer_stack);
        let _ = writeln!(
            out,
            "usable_area={},{},{},{}",
            area.x, area.y, area.width, area.height
        );
        let _ = writeln!(out, "layers_mapped={}", self.layer_stack.mapped_count());
        let mut total = 0usize;
        let mut emitted = 0usize;
        let mut truncated = false;
        for workspace in 0..WORKSPACE_COUNT {
            let order = self.wm.workspace_windows(workspace);
            let layout = self.wm.layout_in_area(workspace, area);
            for (index, key) in order.iter().enumerate() {
                total += 1;
                if emitted >= MAX_LAYERS {
                    truncated = true;
                    continue;
                }
                let tile = layout.get(index).map(|(_, tile)| *tile).unwrap_or_default();
                let (app_id, title) = self.window_labels(*key);
                let focused = self.wm.focused_in(workspace) == Some(*key);
                let visible = workspace == current && !tile.is_empty();
                let line = format!(
                    "window={}:{},{},{},{},{},{},{},{},{},{}\n",
                    key.connection.0,
                    key.surface,
                    workspace + 1,
                    tile.x,
                    tile.y,
                    tile.width,
                    tile.height,
                    u8::from(focused),
                    u8::from(visible),
                    hex_encode(&app_id),
                    hex_encode(&title)
                );
                if out.len() + line.len() > MAX_OMARCHY_STATE_BYTES {
                    truncated = true;
                    continue;
                }
                out.push_str(&line);
                emitted += 1;
            }
        }
        let _ = writeln!(out, "windows_total={total}");
        let _ = writeln!(out, "windows_emitted={emitted}");
        let _ = writeln!(out, "truncated={}", u8::from(truncated));
        out
    }

    fn window_labels(&self, key: SurfaceKey) -> (String, String) {
        let Some(surface) = self.surfaces.get(&key) else {
            return (String::new(), String::new());
        };
        let Some(record) = self.xdg_records.get(&surface.id()) else {
            return (String::new(), String::new());
        };
        (record.app_id.clone(), record.title.clone())
    }

    fn journal_text(&self) -> String {
        use std::fmt::Write as _;
        let snapshot = self.journal.snapshot(MAX_SNAPSHOT_RECORDS);
        let mut out = String::new();
        let _ = writeln!(out, "ok");
        let _ = writeln!(out, "journal_capacity={}", snapshot.capacity);
        let _ = writeln!(out, "journal_total={}", snapshot.total);
        let _ = writeln!(out, "journal_dropped={}", snapshot.dropped);
        let _ = writeln!(out, "journal_stored={}", snapshot.stored);
        let _ = writeln!(out, "journal_omitted={}", snapshot.omitted);
        let _ = writeln!(out, "journal_truncated={}", u8::from(snapshot.truncated));
        let _ = writeln!(
            out,
            "journal_oldest_seq={}",
            snapshot.oldest_stored_seq.unwrap_or(0)
        );
        let _ = writeln!(
            out,
            "journal_newest_seq={}",
            snapshot.newest_stored_seq.unwrap_or(0)
        );
        let _ = writeln!(out, "journal_returned={}", snapshot.records.len());
        for record in &snapshot.records {
            let _ = writeln!(
                out,
                "record seq={} gen={} epoch={} kind={} a={} b={} c={} d={}",
                record.seq,
                record.state_generation,
                record.epoch,
                record.kind.label(),
                record.a,
                record.b,
                record.c,
                record.d
            );
        }
        let _ = writeln!(out, "end");
        out
    }

    fn dispatch_event(&mut self, event: Event, depth: u32) {
        if depth > 12 {
            self.set_last_error("event recursion bound reached");
            return;
        }
        let old_phase = self.core.phase;
        let old_epoch = self.core.epoch;
        let old_stale = self.core.stale_rejected;
        let old_duplicates = self.core.duplicates_ignored;
        let completion = match &event {
            Event::WorkerPresented { epoch, seq } => Some((*seq, epoch.0)),
            Event::WorkerReady { epoch } => Some((0, epoch.0)),
            Event::WorkerFailed { epoch, .. } => Some((0, epoch.0)),
            _ => None,
        };
        let client_event = match &event {
            Event::AcceptConnection { connection } => Some(Ok(connection.0)),
            Event::DisconnectConnection { connection } => Some(Err(connection.0)),
            _ => None,
        };
        let ready_epoch = match &event {
            Event::WorkerReady { epoch } => Some(epoch.0),
            _ => None,
        };
        let effects = match self.core.reduce(event) {
            Ok(effects) => effects,
            Err(err) => {
                self.set_last_error(format!("state transition rejected: {err:?}"));
                return;
            }
        };
        self.bump_state_generation();
        if self.core.epoch != old_epoch {
            self.reader_epochs_dirty = true;
            self.record_journal(JournalEvent::EpochAdvanced {
                from: old_epoch.0,
                to: self.core.epoch.0,
            });
        }
        if self.core.stale_rejected > old_stale {
            let (seq, epoch) = completion.unwrap_or((0, old_epoch.0));
            self.record_journal(JournalEvent::StaleRejected { seq, epoch });
        }
        if self.core.duplicates_ignored > old_duplicates {
            let (seq, _) = completion.unwrap_or((0, old_epoch.0));
            self.record_journal(JournalEvent::DuplicateIgnored { seq });
        }
        match client_event {
            Some(Ok(connection)) => {
                self.record_journal(JournalEvent::ClientConnected { connection });
            }
            Some(Err(connection)) => {
                self.record_journal(JournalEvent::ClientDisconnected { connection });
            }
            None => {}
        }
        if let Some(epoch) = ready_epoch {
            if epoch == old_epoch.0 && self.core.epoch == old_epoch {
                self.record_journal(JournalEvent::WorkerReady { epoch });
            }
        }
        let now = Instant::now();
        if old_phase != WorkerPhase::Running && self.core.phase == WorkerPhase::Running {
            let mut recover_us = self.last_recover_us;
            if self.recovering_from_failure {
                recover_us = self
                    .detect_at
                    .map(|d| now.saturating_duration_since(d).as_micros() as u64)
                    .unwrap_or(0);
                self.last_recover_us = recover_us;
            }
            self.recovering_from_failure = false;
            self.detect_at = None;
            self.worker.outstanding_since = None;
            self.worker.last_progress = now;
            self.presenter.on_worker_running();
            self.record_journal(JournalEvent::RestorationCompleted {
                seq: self.core.presented_seq,
                detect_us: self.last_detect_us,
                recover_us,
            });
        }
        self.apply_effects(effects, depth);
        if self.pending_target.is_some() && !self.wm_retry_active {
            let _ = self.wm_retry_pending();
        }
        self.maybe_confirm_lock();
    }

    fn apply_effects(&mut self, effects: Vec<Effect>, depth: u32) {
        let mut deferred: Vec<(WorkerEpoch, FailureReason)> = Vec::new();
        for effect in effects {
            match effect {
                Effect::Committed { .. } => {}
                Effect::SendPresent { seq, layer } => {
                    let epoch = self.core.epoch;
                    if self.config.in_process_presenter {
                        if self.render_scene_in_process(epoch, InProcessRenderOp::Present(layer)) {
                            self.dispatch_event(Event::WorkerPresented { epoch, seq }, depth + 1);
                        } else {
                            deferred.push((epoch, FailureReason::Protocol));
                        }
                    } else if !self.send_present(seq, layer) {
                        deferred.push((epoch, FailureReason::Protocol));
                    }
                }
                Effect::SendRemove { seq, surface } => {
                    let epoch = self.core.epoch;
                    if self.config.in_process_presenter {
                        if !self.render_scene_in_process(epoch, InProcessRenderOp::Remove(surface))
                        {
                            deferred.push((epoch, FailureReason::Protocol));
                        }
                    } else if !self.send_remove(seq, surface) {
                        deferred.push((epoch, FailureReason::Protocol));
                    }
                }
                Effect::SendScene { seq, layers } => {
                    let epoch = self.core.epoch;
                    if self.config.in_process_presenter {
                        if self.render_scene_in_process(epoch, InProcessRenderOp::Scene(layers)) {
                            self.dispatch_event(Event::WorkerPresented { epoch, seq }, depth + 1);
                        } else {
                            deferred.push((epoch, FailureReason::Protocol));
                        }
                    } else if !self.send_scene(seq, &layers) {
                        deferred.push((epoch, FailureReason::Protocol));
                    }
                }
                Effect::CompleteCallbacks { seq } => self.complete_callbacks(seq),
                Effect::ReleaseSnapshot(id) => {
                    self.release_snapshot(id);
                }
                Effect::SendHello { epoch, seq, layers } => {
                    if epoch == self.core.epoch {
                        self.record_journal(JournalEvent::RestorationStarted {
                            seq,
                            watermark: self.core.restore_watermark().unwrap_or(0),
                            layers: layers.len() as u64,
                        });
                    }
                    if self.config.in_process_presenter {
                        if epoch == self.core.epoch {
                            if self.render_scene_in_process(epoch, InProcessRenderOp::Hello(layers))
                            {
                                self.dispatch_event(
                                    Event::WorkerPresented { epoch, seq },
                                    depth + 1,
                                );
                            } else {
                                deferred.push((epoch, FailureReason::Protocol));
                            }
                        }
                    } else if !self.send_hello(epoch, seq, layers) {
                        deferred.push((epoch, FailureReason::Protocol));
                    }
                }
                Effect::SpawnWorker {
                    epoch,
                    attempt,
                    backoff_ms,
                } => {
                    self.record_journal(JournalEvent::WorkerSpawnScheduled {
                        attempt,
                        backoff_ms,
                    });
                    if backoff_ms == 0 {
                        if let Err(msg) = self.spawn_worker(epoch) {
                            self.set_last_error(msg);
                            self.record_journal_at(
                                epoch.0,
                                JournalEvent::WorkerSpawnFailed {
                                    reason: failure_code(FailureReason::SpawnFailed),
                                },
                            );
                            deferred.push((epoch, FailureReason::SpawnFailed));
                        }
                    } else {
                        let deadline = Instant::now() + Duration::from_millis(backoff_ms);
                        self.worker.pending_spawn = Some((epoch.0, deadline));
                    }
                }
                Effect::InvalidateOutput { epoch } => {
                    let result = if self.output_epoch != epoch.0 {
                        self.rotate_epoch_output(epoch.0)
                    } else {
                        invalidate_output(&self.output_file, epoch.0, OUTPUT_WIDTH, OUTPUT_HEIGHT)
                            .map_err(|e| format!("output invalidate: {e}"))
                    };
                    if let Err(e) = result {
                        // No output generation is established for any worker
                        // epoch. `spawn_worker` must refuse until a later
                        // rotation succeeds; the previously published file (if
                        // any) remains last-known-good but is never handed to a
                        // new epoch.
                        self.output_epoch = 0;
                        self.output_failures = self.output_failures.saturating_add(1);
                        self.record_journal_at(
                            epoch.0,
                            JournalEvent::OutputEstablishFailed {
                                stage: OutputFailureStage::DirectInvalidate,
                                epoch: epoch.0,
                            },
                        );
                        self.set_last_error(format!("output establish failed: {e}"));
                    } else {
                        self.record_journal_at(
                            epoch.0,
                            JournalEvent::OutputInvalidated { epoch: epoch.0 },
                        );
                    }
                }
            }
        }
        for (epoch, reason) in deferred {
            self.handle_worker_failure(epoch, reason, depth + 1);
        }
        self.flush_arena_retire();
    }

    /// Remove a snapshot and retire its arena slot (if any). A slot that was
    /// never sent to a worker is immediately reusable; a published slot waits
    /// until every reader epoch relinquishes it or is conclusively reaped.
    fn release_snapshot(&mut self, id: SnapshotId) {
        let Some(entry) = self.snapshots.remove(&id) else {
            return;
        };
        if let SnapshotStorage::Arena {
            offset, alloc_len, ..
        } = entry.storage
        {
            let reader_epochs = entry.sent_epochs;
            if reader_epochs.is_empty() {
                self.arena_direct_reclaims = self.arena_direct_reclaims.saturating_add(1);
                self.free_arena_slot(offset, alloc_len);
            } else {
                self.arena_retire.push(ArenaRetire {
                    offset,
                    alloc_len,
                    reader_epochs,
                });
                self.flush_arena_retire();
            }
        }
    }

    fn free_arena_slot(&mut self, offset: usize, alloc_len: usize) {
        if let Some(arena) = self.arena.as_mut() {
            arena.free_slot(offset, alloc_len);
        }
    }

    /// Epochs that may still read an arena slot: the current core epoch, every
    /// live retired worker epoch, and every epoch referenced by a queued
    /// outbound message. Any other epoch is conclusively reaped: epochs only
    /// increase on worker failure and retired entries are removed once killed
    /// and reaped.
    fn live_reader_epochs(&self) -> BTreeSet<u64> {
        let mut live = BTreeSet::new();
        live.insert(self.core.epoch.0);
        live.extend(self.worker.retired.iter().map(|r| r.epoch));
        live.extend(self.worker_outbound.iter().map(|q| q.message.epoch()));
        live
    }

    /// Prune conclusively reaped reader epochs from live snapshots and
    /// retiring arena slots so a persistent snapshot retains at most the
    /// current epoch plus live retired/queued epochs across recoveries.
    fn prune_reader_epochs(&mut self) {
        if !self.reader_epochs_dirty {
            return;
        }
        let live = self.live_reader_epochs();
        for entry in self.snapshots.values_mut() {
            retain_live_reader_epochs(&mut entry.sent_epochs, &live);
        }
        for record in &mut self.arena_retire {
            retain_live_reader_epochs(&mut record.reader_epochs, &live);
        }
        self.reader_epochs_dirty = false;
    }

    /// Return retired arena slots that no worker epoch can still read: either
    /// the current epoch's shadow no longer references the offset, or the
    /// superseded reader epoch has been conclusively reaped.
    fn flush_arena_retire(&mut self) {
        self.prune_reader_epochs();
        if self.arena.is_none() || self.arena_retire.is_empty() {
            return;
        }
        let current_epoch = self.core.epoch.0;
        let retired_epochs: BTreeSet<u64> = self.worker.retired.iter().map(|r| r.epoch).collect();
        let shadow = &self.worker.shadow;
        let mut keep = Vec::new();
        let mut free = Vec::new();
        for record in self.arena_retire.drain(..) {
            if arena_slot_reusable(
                record.offset as u64,
                &record.reader_epochs,
                current_epoch,
                shadow,
                &retired_epochs,
            ) {
                free.push((record.offset, record.alloc_len));
            } else {
                keep.push(record);
            }
        }
        self.arena_retire = keep;
        self.arena_quarantine_reclaims = self
            .arena_quarantine_reclaims
            .saturating_add(free.len() as u64);
        if let Some(arena) = self.arena.as_mut() {
            for (offset, alloc_len) in free {
                arena.free_slot(offset, alloc_len);
            }
        }
    }

    fn complete_callbacks(&mut self, seq: u64) {
        if let Some((_connection, callbacks)) = self.callbacks.remove(&seq) {
            let now = self.now_ms();
            for callback in callbacks {
                callback.done(now);
            }
        }
    }

    /// Account for a message that actually reached the worker socket. Arena
    /// ownership and shadow-order effects were applied at enqueue time, so
    /// this only records transmission counters and cannot duplicate those
    /// effects when a queued message is drained.
    fn note_worker_send(&mut self, message: &Message) {
        self.ipc_messages = self.ipc_messages.saturating_add(1);
        let fds = message.expected_fds() as u64;
        if fds > 0 {
            self.ipc_fds_passed = self.ipc_fds_passed.saturating_add(fds);
        }
    }

    /// Apply arena ownership and shadow-order effects for a message at enqueue
    /// (or direct-send completion) time so queued arena references pin their
    /// slots before the socket write succeeds.
    fn apply_worker_state_effect(&mut self, epoch: u64, effect: &WorkerStateEffect) {
        match effect {
            WorkerStateEffect::None => return,
            WorkerStateEffect::Remove { arena: false, .. } => return,
            _ => {}
        }
        self.prune_reader_epochs();
        match effect {
            WorkerStateEffect::None => {}
            WorkerStateEffect::PresentArena {
                snapshot,
                seq,
                surface,
                offset,
            } => {
                if let Some(entry) = self.snapshots.get_mut(snapshot) {
                    entry.sent_epochs.insert(epoch);
                }
                self.worker.shadow.push_present(*seq, *surface, *offset);
            }
            WorkerStateEffect::HelloArena { seq, layers } => {
                for (snapshot, _, _) in layers {
                    if let Some(entry) = self.snapshots.get_mut(snapshot) {
                        entry.sent_epochs.insert(epoch);
                    }
                }
                let pairs = layers
                    .iter()
                    .map(|(_, surface, offset)| (*surface, *offset))
                    .collect();
                self.worker.shadow.push_hello(*seq, pairs);
            }
            WorkerStateEffect::SceneArena { seq, layers } => {
                for (snapshot, _, _) in layers {
                    if let Some(entry) = self.snapshots.get_mut(snapshot) {
                        entry.sent_epochs.insert(epoch);
                    }
                }
                let pairs = layers
                    .iter()
                    .map(|(_, surface, offset)| (*surface, *offset))
                    .collect();
                self.worker.shadow.push_scene(*seq, pairs);
            }
            WorkerStateEffect::Remove {
                seq,
                surface,
                arena,
            } => {
                if *arena {
                    self.worker.shadow.push_remove(*seq, *surface);
                }
            }
        }
    }

    /// Complete a direct (non-queued) send: pin arena state for the message
    /// and account for actual transmission.
    fn complete_direct_send(&mut self, message: &Message, effect: &WorkerStateEffect) {
        self.apply_worker_state_effect(message.epoch(), effect);
        self.note_worker_send(message);
    }

    /// Drop all queued authority-to-worker messages. Clearing may make a
    /// queued epoch unreferenced, so mark reader-epoch metadata for pruning.
    fn clear_worker_outbound(&mut self) {
        if !self.worker_outbound.is_empty() {
            let dropped = self.worker_outbound.len() as u64;
            self.worker_outbound.clear();
            self.reader_epochs_dirty = true;
            self.record_journal(JournalEvent::OutboundQueueDropped { count: dropped });
        }
    }

    fn enqueue_worker_message(
        &mut self,
        message: Message,
        fds: Vec<OwnedFd>,
        effect: WorkerStateEffect,
    ) -> bool {
        if self.worker.ipc.is_none() {
            self.set_last_error("send without worker ipc");
            return false;
        }
        if self.worker_outbound.len() >= MAX_OUTBOUND_WORKER_MESSAGES {
            self.record_journal(JournalEvent::OutboundQueueFull {
                queued: self.worker_outbound.len() as u64,
            });
            self.set_last_error("worker outbound queue capacity exhausted");
            return false;
        }
        // Pin arena references and shadow order when the message enters the
        // queue; only transmission counters wait for the actual socket send.
        let epoch = message.epoch();
        self.apply_worker_state_effect(epoch, &effect);
        self.worker_outbound.push_back(QueuedSend { message, fds });
        self.outbound_peak = self.outbound_peak.max(self.worker_outbound.len());
        true
    }

    /// Hand queued authority-to-worker messages to the socket in FIFO order
    /// while it is writable. Backpressure (WouldBlock) leaves the remaining
    /// messages queued and is never treated as a worker failure.
    fn drain_worker_outbound(&mut self) {
        loop {
            if self.worker_outbound.is_empty() {
                return;
            }
            if self.worker.ipc.is_none() {
                self.clear_worker_outbound();
                return;
            }
            let result = {
                let front = self.worker_outbound.front().expect("front exists");
                let fds: Vec<BorrowedFd<'_>> = front.fds.iter().map(|f| f.as_fd()).collect();
                send_borrowed(
                    self.worker.ipc.as_ref(),
                    &mut self.worker_send_buf,
                    &front.message,
                    &fds,
                )
            };
            match result {
                Ok(()) => {
                    let q = self.worker_outbound.pop_front().expect("front exists");
                    if q.message.epoch() != self.core.epoch.0 {
                        self.reader_epochs_dirty = true;
                    }
                    self.note_worker_send(&q.message);
                }
                Err(IpcError::WouldBlock) => return,
                Err(e) => {
                    self.clear_worker_outbound();
                    self.set_last_error(format!("send queued worker message: {e}"));
                    let epoch = self.core.epoch;
                    self.handle_worker_failure(epoch, FailureReason::Protocol, 0);
                    return;
                }
            }
        }
    }

    fn send_present(&mut self, seq: u64, layer: Layer) -> bool {
        let epoch = self.core.epoch.0;
        if !self.snapshots.contains_key(&layer.snapshot) {
            self.set_last_error("present references missing snapshot");
            return false;
        }
        let stack = self.core.visible_stack_index(layer.surface).unwrap_or(0);
        let meta = layer_meta_of(&layer, stack);
        let arena_slice = self.snapshots.get(&layer.snapshot).and_then(|e| e.arena());
        if self.worker.ipc.is_none() {
            self.set_last_error("present without worker ipc");
            return false;
        }
        if let Some((offset, _alloc_len, len)) = arena_slice {
            let message = Message::PresentArena {
                epoch,
                seq,
                layer: meta,
                offset: offset as u64,
                len: len as u64,
            };
            let effect = WorkerStateEffect::PresentArena {
                snapshot: layer.snapshot,
                seq,
                surface: layer.surface,
                offset: offset as u64,
            };
            if !self.worker_outbound.is_empty() {
                return self.enqueue_worker_message(message, Vec::new(), effect);
            }
            let result = send_borrowed(
                self.worker.ipc.as_ref(),
                &mut self.worker_send_buf,
                &message,
                &[],
            );
            return match result {
                Ok(()) => {
                    self.complete_direct_send(&message, &effect);
                    true
                }
                Err(IpcError::WouldBlock) => {
                    self.enqueue_worker_message(message, Vec::new(), effect)
                }
                Err(e) => {
                    self.set_last_error(format!("send present: {e}"));
                    false
                }
            };
        }
        let Some(file) = self.snapshots.get(&layer.snapshot).and_then(|e| e.file()) else {
            self.set_last_error("present references non-file snapshot");
            return false;
        };
        let message = Message::Present {
            epoch,
            seq,
            layer: meta,
        };
        if !self.worker_outbound.is_empty() {
            let owned = match file.try_clone() {
                Ok(f) => OwnedFd::from(f),
                Err(e) => {
                    self.set_last_error(format!("present snapshot clone: {e}"));
                    return false;
                }
            };
            return self.enqueue_worker_message(message, vec![owned], WorkerStateEffect::None);
        }
        let result = send_borrowed(
            self.worker.ipc.as_ref(),
            &mut self.worker_send_buf,
            &message,
            &[file.as_fd()],
        );
        match result {
            Ok(()) => {
                self.note_worker_send(&message);
                true
            }
            Err(IpcError::WouldBlock) => {
                let owned = match file.try_clone() {
                    Ok(f) => OwnedFd::from(f),
                    Err(e) => {
                        self.set_last_error(format!("present snapshot clone: {e}"));
                        return false;
                    }
                };
                self.enqueue_worker_message(message, vec![owned], WorkerStateEffect::None)
            }
            Err(e) => {
                self.set_last_error(format!("send present: {e}"));
                false
            }
        }
    }

    fn send_remove(&mut self, seq: u64, surface: SurfaceKey) -> bool {
        let epoch = self.core.epoch.0;
        if self.worker.ipc.is_none() {
            self.set_last_error("remove without worker ipc");
            return false;
        }
        let message = Message::Remove {
            epoch,
            seq,
            surface,
            generation: 0,
        };
        let effect = WorkerStateEffect::Remove {
            seq,
            surface,
            arena: self.config.snapshot_transport == SnapshotTransport::Arena,
        };
        if !self.worker_outbound.is_empty() {
            return self.enqueue_worker_message(message, Vec::new(), effect);
        }
        let result = send_borrowed(
            self.worker.ipc.as_ref(),
            &mut self.worker_send_buf,
            &message,
            &[],
        );
        match result {
            Ok(()) => {
                self.complete_direct_send(&message, &effect);
                true
            }
            Err(IpcError::WouldBlock) => self.enqueue_worker_message(message, Vec::new(), effect),
            Err(e) => {
                self.set_last_error(format!("send remove: {e}"));
                false
            }
        }
    }

    fn send_hello(&mut self, epoch: WorkerEpoch, seq: u64, layers: Vec<Layer>) -> bool {
        if epoch != self.core.epoch {
            return true;
        }
        if self.config.snapshot_transport == SnapshotTransport::Arena {
            return self.send_hello_arena(epoch, seq, &layers);
        }
        let mut metas = Vec::with_capacity(layers.len());
        for (index, layer) in layers.iter().enumerate() {
            if !self.snapshots.contains_key(&layer.snapshot) {
                self.set_last_error("hello references missing snapshot");
                return false;
            }
            metas.push(layer_meta_of(layer, index as u32));
        }
        if self.worker.ipc.is_none() {
            self.set_last_error("hello without worker ipc");
            return false;
        }
        let files: Vec<&File> = layers
            .iter()
            .filter_map(|l| self.snapshots.get(&l.snapshot).and_then(|e| e.file()))
            .collect();
        if files.len() != metas.len() {
            self.set_last_error("hello snapshot resolution mismatch");
            return false;
        }
        let message = Message::Hello {
            epoch: epoch.0,
            seq,
            layers: metas,
        };
        if !self.worker_outbound.is_empty() {
            let mut owned = Vec::with_capacity(files.len());
            for file in &files {
                match file.try_clone() {
                    Ok(f) => owned.push(OwnedFd::from(f)),
                    Err(e) => {
                        self.set_last_error(format!("hello snapshot clone: {e}"));
                        return false;
                    }
                }
            }
            return self.enqueue_worker_message(message, owned, WorkerStateEffect::None);
        }
        let fds: Vec<BorrowedFd<'_>> = files.iter().map(|f| f.as_fd()).collect();
        let result = send_borrowed(
            self.worker.ipc.as_ref(),
            &mut self.worker_send_buf,
            &message,
            &fds,
        );
        match result {
            Ok(()) => {
                self.note_worker_send(&message);
                true
            }
            Err(IpcError::WouldBlock) => {
                let mut owned = Vec::with_capacity(files.len());
                for file in &files {
                    match file.try_clone() {
                        Ok(f) => owned.push(OwnedFd::from(f)),
                        Err(e) => {
                            self.set_last_error(format!("hello snapshot clone: {e}"));
                            return false;
                        }
                    }
                }
                self.enqueue_worker_message(message, owned, WorkerStateEffect::None)
            }
            Err(e) => {
                self.set_last_error(format!("send hello: {e}"));
                false
            }
        }
    }

    /// Send the complete visible scene atomically to the current worker. The
    /// worker replaces its layer map, composes one final frame and acknowledges
    /// `seq`; no intermediate mixed-scene frame is composed.
    fn send_scene(&mut self, seq: u64, layers: &[Layer]) -> bool {
        let epoch = self.core.epoch.0;
        if layers.len() > MAX_LAYERS {
            self.set_last_error("scene layer count over limit");
            return false;
        }
        for layer in layers {
            if !self.snapshots.contains_key(&layer.snapshot) {
                self.set_last_error("scene references missing snapshot");
                return false;
            }
        }
        if self.worker.ipc.is_none() {
            self.set_last_error("scene without worker ipc");
            return false;
        }
        if self.config.snapshot_transport == SnapshotTransport::Arena {
            return self.send_scene_arena(seq, layers);
        }
        let metas: Vec<LayerMeta> = layers
            .iter()
            .enumerate()
            .map(|(index, layer)| layer_meta_of(layer, index as u32))
            .collect();
        let files: Vec<&File> = layers
            .iter()
            .filter_map(|l| self.snapshots.get(&l.snapshot).and_then(|e| e.file()))
            .collect();
        if files.len() != metas.len() {
            self.set_last_error("scene snapshot resolution mismatch");
            return false;
        }
        let message = Message::Scene {
            epoch,
            seq,
            layers: metas,
        };
        if !self.worker_outbound.is_empty() {
            let mut owned = Vec::with_capacity(files.len());
            for file in &files {
                match file.try_clone() {
                    Ok(f) => owned.push(OwnedFd::from(f)),
                    Err(e) => {
                        self.set_last_error(format!("scene snapshot clone: {e}"));
                        return false;
                    }
                }
            }
            return self.enqueue_worker_message(message, owned, WorkerStateEffect::None);
        }
        let fds: Vec<BorrowedFd<'_>> = files.iter().map(|f| f.as_fd()).collect();
        match send_borrowed(
            self.worker.ipc.as_ref(),
            &mut self.worker_send_buf,
            &message,
            &fds,
        ) {
            Ok(()) => {
                self.note_worker_send(&message);
                true
            }
            Err(IpcError::WouldBlock) => {
                let mut owned = Vec::with_capacity(files.len());
                for file in &files {
                    match file.try_clone() {
                        Ok(f) => owned.push(OwnedFd::from(f)),
                        Err(e) => {
                            self.set_last_error(format!("scene snapshot clone: {e}"));
                            return false;
                        }
                    }
                }
                self.enqueue_worker_message(message, owned, WorkerStateEffect::None)
            }
            Err(e) => {
                self.set_last_error(format!("send scene: {e}"));
                false
            }
        }
    }

    fn send_scene_arena(&mut self, seq: u64, layers: &[Layer]) -> bool {
        let epoch = self.core.epoch.0;
        let mut metas = Vec::with_capacity(layers.len());
        let mut bookkeeping = Vec::with_capacity(layers.len());
        for (index, layer) in layers.iter().enumerate() {
            let Some((offset, _alloc_len, len)) =
                self.snapshots.get(&layer.snapshot).and_then(|e| e.arena())
            else {
                self.set_last_error("scene references non-arena snapshot");
                return false;
            };
            metas.push(ArenaLayer {
                meta: layer_meta_of(layer, index as u32),
                offset: offset as u64,
                len: len as u64,
            });
            bookkeeping.push((layer.snapshot, layer.surface, offset as u64));
        }
        let message = Message::SceneArena {
            epoch,
            seq,
            layers: metas,
        };
        let effect = WorkerStateEffect::SceneArena {
            seq,
            layers: bookkeeping,
        };
        if !self.worker_outbound.is_empty() {
            return self.enqueue_worker_message(message, Vec::new(), effect);
        }
        match send_borrowed(
            self.worker.ipc.as_ref(),
            &mut self.worker_send_buf,
            &message,
            &[],
        ) {
            Ok(()) => {
                self.complete_direct_send(&message, &effect);
                true
            }
            Err(IpcError::WouldBlock) => self.enqueue_worker_message(message, Vec::new(), effect),
            Err(e) => {
                self.set_last_error(format!("send scene arena: {e}"));
                false
            }
        }
    }

    fn send_hello_arena(&mut self, epoch: WorkerEpoch, seq: u64, layers: &[Layer]) -> bool {
        let mut metas = Vec::with_capacity(layers.len());
        let mut arena_bookkeeping = Vec::with_capacity(layers.len());
        for (index, layer) in layers.iter().enumerate() {
            if !self.snapshots.contains_key(&layer.snapshot) {
                self.set_last_error("hello references missing snapshot");
                return false;
            }
            let Some((offset, _alloc_len, len)) =
                self.snapshots.get(&layer.snapshot).and_then(|e| e.arena())
            else {
                self.set_last_error("hello references non-arena snapshot");
                return false;
            };
            metas.push(ArenaLayer {
                meta: layer_meta_of(layer, index as u32),
                offset: offset as u64,
                len: len as u64,
            });
            arena_bookkeeping.push((layer.snapshot, layer.surface, offset as u64));
        }
        if self.worker.ipc.is_none() {
            self.set_last_error("hello without worker ipc");
            return false;
        }
        let message = Message::HelloArena {
            epoch: epoch.0,
            seq,
            layers: metas,
        };
        let effect = WorkerStateEffect::HelloArena {
            seq,
            layers: arena_bookkeeping,
        };
        if !self.worker_outbound.is_empty() {
            return self.enqueue_worker_message(message, Vec::new(), effect);
        }
        let result = send_borrowed(
            self.worker.ipc.as_ref(),
            &mut self.worker_send_buf,
            &message,
            &[],
        );
        match result {
            Ok(()) => {
                self.complete_direct_send(&message, &effect);
                true
            }
            Err(IpcError::WouldBlock) => self.enqueue_worker_message(message, Vec::new(), effect),
            Err(e) => {
                self.set_last_error(format!("send hello arena: {e}"));
                false
            }
        }
    }

    /// Consume one injected output-establishment failure for `stage`, if armed.
    fn take_output_fault(&mut self, stage: OutputFaultStage) -> bool {
        let Some(fault) = self.output_fault else {
            return false;
        };
        if fault.stage != stage {
            return false;
        }
        if fault.remaining > 0 {
            let left = fault.remaining - 1;
            self.output_fault = if left == 0 {
                None
            } else {
                Some(OutputFault {
                    stage,
                    remaining: left,
                })
            };
        }
        true
    }

    /// Establish and publish the output generation for `epoch`. On any failure
    /// the previous output file, symlink and `output_epoch` remain unchanged
    /// (or `output_epoch` is cleared by the caller), so no worker can inherit a
    /// generation belonging to a different epoch.
    fn rotate_epoch_output(&mut self, epoch: u64) -> Result<(), String> {
        let new_path = epoch_output_path(&self.runtime_dir, epoch);
        if self.take_output_fault(OutputFaultStage::Create) {
            self.record_journal_at(
                epoch,
                JournalEvent::OutputEstablishFailed {
                    stage: OutputFailureStage::CreateFault,
                    epoch,
                },
            );
            return Err(format!("injected output create failure for epoch {epoch}"));
        }
        let file = match create_output_file(&new_path, OUTPUT_WIDTH, OUTPUT_HEIGHT) {
            Ok(file) => file,
            Err(e) => {
                self.record_journal_at(
                    epoch,
                    JournalEvent::OutputEstablishFailed {
                        stage: OutputFailureStage::CreateIo,
                        epoch,
                    },
                );
                return Err(format!("create epoch output: {e}"));
            }
        };
        if self.take_output_fault(OutputFaultStage::Invalidate) {
            let _ = fs::remove_file(&new_path);
            self.record_journal_at(
                epoch,
                JournalEvent::OutputEstablishFailed {
                    stage: OutputFailureStage::InvalidateFault,
                    epoch,
                },
            );
            return Err(format!(
                "injected output invalidate failure for epoch {epoch}"
            ));
        }
        if let Err(e) = invalidate_output(&file, epoch, OUTPUT_WIDTH, OUTPUT_HEIGHT) {
            drop(file);
            let _ = fs::remove_file(&new_path);
            self.record_journal_at(
                epoch,
                JournalEvent::OutputEstablishFailed {
                    stage: OutputFailureStage::InvalidateIo,
                    epoch,
                },
            );
            return Err(format!("invalidate epoch output: {e}"));
        }
        let writer = match FrameWriterState::new(&file, OUTPUT_WIDTH, OUTPUT_HEIGHT) {
            Ok(writer) => writer,
            Err(e) => {
                drop(file);
                let _ = fs::remove_file(&new_path);
                self.record_journal_at(
                    epoch,
                    JournalEvent::OutputEstablishFailed {
                        stage: OutputFailureStage::InvalidateIo,
                        epoch,
                    },
                );
                return Err(format!("output writer state: {e}"));
            }
        };
        if self.take_output_fault(OutputFaultStage::Publish) {
            drop(file);
            let _ = fs::remove_file(&new_path);
            self.record_journal_at(
                epoch,
                JournalEvent::OutputEstablishFailed {
                    stage: OutputFailureStage::PublishFault,
                    epoch,
                },
            );
            return Err(format!("injected output publish failure for epoch {epoch}"));
        }
        if let Err(e) =
            publish_output_symlink(&self.runtime_dir, &self.output_path, &new_path, epoch)
        {
            drop(file);
            let _ = fs::remove_file(&new_path);
            self.record_journal_at(
                epoch,
                JournalEvent::OutputEstablishFailed {
                    stage: OutputFailureStage::PublishIo,
                    epoch,
                },
            );
            return Err(e);
        }
        let old_path = std::mem::replace(&mut self.epoch_output_path, new_path);
        self.output_file = file;
        self.output_writer = writer;
        self.output_epoch = epoch;
        if old_path != self.epoch_output_path {
            let _ = fs::remove_file(&old_path);
        }
        Ok(())
    }

    fn spawn_worker(&mut self, epoch: WorkerEpoch) -> Result<(), String> {
        if epoch != self.core.epoch {
            return Ok(());
        }
        if self.output_epoch != epoch.0
            || self.epoch_output_path != epoch_output_path(&self.runtime_dir, epoch.0)
        {
            self.spawn_refusals = self.spawn_refusals.saturating_add(1);
            self.record_journal_at(
                epoch.0,
                JournalEvent::WorkerSpawnRefused {
                    reason: SpawnRefuseReason::NoOutput,
                    output_epoch: self.output_epoch,
                },
            );
            let msg = format!(
                "refusing to spawn worker epoch {}: no output established for that epoch (output_epoch={})",
                epoch.0, self.output_epoch
            );
            self.set_last_error(msg.clone());
            return Err(msg);
        }
        if self.worker.ipc.is_some() || self.worker.child.is_some() {
            self.record_journal_at(
                epoch.0,
                JournalEvent::WorkerSpawnRefused {
                    reason: SpawnRefuseReason::AlreadyAttached,
                    output_epoch: self.output_epoch,
                },
            );
            self.set_last_error("refusing to spawn while a worker is attached");
            return Err("worker already attached".to_string());
        }
        if self.worker.retired.len() >= MAX_RETIRED_WORKERS {
            self.note_quarantine_spawn_refused(epoch);
            return Ok(());
        }
        let current_presenter = self.presenter.current();
        let mut forced_exit_start = false;
        if let Some(fail) = self.worker.test_presenter_fail {
            if fail.mode == current_presenter && fail.remaining > 0 {
                let remaining = fail.remaining.saturating_sub(1);
                self.worker.test_presenter_fail = if remaining == 0 {
                    None
                } else {
                    Some(TestPresenterFail { remaining, ..fail })
                };
                match fail.kind {
                    TestPresenterFailKind::Spawn => {
                        let msg = format!(
                            "injected presenter spawn failure: presenter={} remaining={remaining}",
                            current_presenter.label()
                        );
                        self.set_last_error(msg.clone());
                        return Err(msg);
                    }
                    TestPresenterFailKind::ExitStart => {
                        forced_exit_start = true;
                    }
                }
            }
        }
        let (parent_fd, child_fd) = socketpair(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )
        .map_err(|e| format!("socketpair: {e}"))?;
        fcntl_setfd(&child_fd, FdFlags::empty()).map_err(|e| format!("clearing cloexec: {e}"))?;
        let child_raw = child_fd.as_raw_fd();
        // Each worker epoch receives its own authority-created output file
        // descriptor. The authority owns publication (the headless-0.frame
        // symlink); a retired worker can only write its own generation file.
        let child_output = self
            .output_file
            .try_clone()
            .map_err(|e| format!("clone epoch output fd: {e}"))?;
        fcntl_setfd(&child_output, FdFlags::empty())
            .map_err(|e| format!("clearing epoch output cloexec: {e}"))?;
        let child_output_raw = child_output.as_raw_fd();
        let child_arena = if self.config.snapshot_transport == SnapshotTransport::Arena {
            let Some(arena) = self.arena.as_ref() else {
                return Err("arena transport without an authority arena".to_string());
            };
            let fd = arena
                .file()
                .try_clone()
                .map_err(|e| format!("clone arena fd: {e}"))?;
            fcntl_setfd(&fd, FdFlags::empty())
                .map_err(|e| format!("clearing arena cloexec: {e}"))?;
            Some(fd)
        } else {
            None
        };
        let child_arena_raw = child_arena.as_ref().map(|fd| fd.as_raw_fd());
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;

        let fault = if forced_exit_start {
            Some(crate::backend::worker::FAULT_EXIT_START.to_string())
        } else {
            self.worker
                .pending_fault
                .take()
                .or_else(|| self.config.worker_fault.clone())
        };
        let injected_fault = fault.as_deref().map(fault_kind);
        self.worker.fault_counter = self.worker.fault_counter.saturating_add(1);
        let marker = if forced_exit_start {
            None
        } else {
            fault.as_ref().map(|_| {
                self.runtime_dir.join(format!(
                    "fault-{}-{}.marker",
                    epoch.0, self.worker.fault_counter
                ))
            })
        };

        let mut cmd = Command::new(exe);
        cmd.arg("worker")
            .arg("--ipc-fd")
            .arg(child_raw.to_string())
            .arg("--epoch")
            .arg(epoch.0.to_string())
            .arg("--output-fd")
            .arg(child_output_raw.to_string())
            .arg("--import-transport")
            .arg(match self.config.snapshot_transport {
                SnapshotTransport::Copy => "copy",
                SnapshotTransport::Mapped => "mapped",
                SnapshotTransport::Arena => "arena",
            })
            .arg("--presenter")
            .arg(current_presenter.label())
            .arg("--background")
            .arg(xrgb_bytes_to_hex(self.config.background));
        if let Some(raw) = child_arena_raw {
            cmd.arg("--arena-fd").arg(raw.to_string());
        }
        if let Some(name) = &fault {
            cmd.arg("--fault").arg(name);
            if let Some(marker) = &marker {
                cmd.arg("--fault-marker").arg(marker);
            }
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());

        let child = cmd.spawn().map_err(|e| format!("spawn worker: {e}"))?;
        // Parent's copies of the inherited child descriptors are no longer needed.
        drop(child_fd);
        drop(child_output);
        drop(child_arena);
        self.worker.worker_pid = Some(child.id());
        self.worker.child = Some(child);
        self.worker.ipc = Some(parent_fd);
        self.worker.started_at = Some(Instant::now());
        self.worker.current_fault_marker = marker;
        let now = Instant::now();
        self.worker.outstanding_since = None;
        self.worker.last_progress = now;
        self.workers_spawned = self.workers_spawned.saturating_add(1);
        if self.presenter.fallback_used() && self.presenter.current() == PresenterMode::Software {
            self.fallback_spawns = self.fallback_spawns.saturating_add(1);
        }
        if let Some(kind) = injected_fault {
            self.record_journal_at(epoch.0, JournalEvent::WorkerFaultInjected { fault: kind });
        }
        self.record_journal_at(
            epoch.0,
            JournalEvent::WorkerSpawned {
                attempt: self.core.consecutive_failures,
                fault: injected_fault.unwrap_or(FaultKind::None),
            },
        );
        Ok(())
    }

    fn quarantine_hold_active(&self) -> bool {
        self.config
            .test_quarantine_hold
            .as_deref()
            .is_some_and(|path| path.exists())
    }

    /// Non-blocking retire/reap of a worker child/ipc pair. Never waits on the
    /// child: if the child is conclusively reaped it is released immediately;
    /// otherwise SIGKILL is signalled (immediately or at the stall grace
    /// deadline) and the pair is moved into the bounded retired-worker
    /// quarantine list until a later `try_wait` proves reaping. Returns
    /// `(had_child, quarantined)`.
    fn quarantine_or_reap(
        &mut self,
        child: Option<Child>,
        ipc: Option<OwnedFd>,
        epoch: u64,
        kill_now: bool,
    ) -> (bool, bool) {
        let had_child = child.is_some();
        let had_ipc = ipc.is_some();
        let mut child = child;
        let mut ipc = ipc;
        let now = Instant::now();
        let hold = self.quarantine_hold_active();
        let mut alive = false;
        if let Some(handle) = child.as_mut() {
            if hold {
                alive = true;
            } else {
                match handle.try_wait() {
                    Ok(Some(_)) => {
                        child = None;
                    }
                    Ok(None) | Err(_) => {
                        alive = true;
                    }
                }
            }
        }
        if !alive {
            // No child handle, or the child is proven reaped. No quarantine
            // entry is needed; the parent IPC end is dropped (peer is gone).
            drop(ipc);
            return (had_child, false);
        }
        if kill_now {
            if let Some(handle) = child.as_mut() {
                let _ = handle.kill();
            }
        }
        let deadline = if kill_now {
            now
        } else {
            now + Duration::from_millis(self.config.worker_retire_grace_ms)
        };
        if self.worker.retired.len() >= MAX_RETIRED_WORKERS {
            // Invariant: spawn is refused at the bound, so a current worker (and
            // thus another retirement) cannot exist while the list is full. Keep
            // the defensive counter without ever dropping an unreaped child.
            self.quarantine_refusals = self.quarantine_refusals.saturating_add(1);
        }
        self.worker.retired.push(RetiredWorker {
            ipc: ipc.take(),
            child,
            deadline,
            epoch,
            sigkill_sent: kill_now,
        });
        let _ = had_ipc;
        (had_child, true)
    }

    fn note_quarantine_spawn_refused(&mut self, epoch: WorkerEpoch) {
        self.spawn_refusals = self.spawn_refusals.saturating_add(1);
        self.quarantine_refusals = self.quarantine_refusals.saturating_add(1);
        self.worker.quarantine_spawn_waiting = Some(epoch.0);
        self.record_journal_at(
            epoch.0,
            JournalEvent::WorkerSpawnRefused {
                reason: SpawnRefuseReason::QuarantineFull,
                output_epoch: self.output_epoch,
            },
        );
        self.set_last_error(format!(
            "refusing to spawn worker epoch {}: retired worker quarantine full ({}/{})",
            epoch.0,
            self.worker.retired.len(),
            MAX_RETIRED_WORKERS
        ));
    }

    /// Retry a spawn that was refused only because quarantined retired workers
    /// filled the bound. Called only after a retired entry is conclusively
    /// reaped; never blocks or spins.
    fn retry_quarantine_spawn(&mut self) {
        let Some(epoch) = self.worker.quarantine_spawn_waiting else {
            return;
        };
        if self.worker.retired.len() >= MAX_RETIRED_WORKERS {
            return;
        }
        if self.core.epoch.0 != epoch || self.core.phase != WorkerPhase::Recovering {
            self.worker.quarantine_spawn_waiting = None;
            return;
        }
        if self.worker.child.is_some() || self.worker.ipc.is_some() {
            self.worker.quarantine_spawn_waiting = None;
            return;
        }
        self.worker.quarantine_spawn_waiting = None;
        if let Err(msg) = self.spawn_worker(WorkerEpoch(epoch)) {
            self.set_last_error(msg);
            self.record_journal_at(
                epoch,
                JournalEvent::WorkerSpawnFailed {
                    reason: failure_code(FailureReason::SpawnFailed),
                },
            );
            self.handle_worker_failure(WorkerEpoch(epoch), FailureReason::SpawnFailed, 0);
        }
    }

    fn retire_or_kill_current(&mut self, reason: FailureReason) {
        // The current epoch can no longer apply pending layer operations.
        // Older epochs remain quarantined via `retired` until reaped.
        self.clear_worker_outbound();
        self.worker.shadow.clear();
        self.reader_epochs_dirty = true;
        self.worker.worker_pid = None;
        self.worker.started_at = None;
        self.worker.current_fault_marker = None;
        let child = self.worker.child.take();
        let ipc = self.worker.ipc.take();
        if child.is_none() && ipc.is_none() {
            return;
        }
        let code = failure_code(reason);
        let had_child = child.is_some();
        let had_ipc = ipc.is_some();
        let kill_now = reason != FailureReason::Stall;
        let (_, quarantined) = self.quarantine_or_reap(child, ipc, self.core.epoch.0, kill_now);
        let killed = if quarantined {
            kill_now || !had_ipc
        } else {
            had_child
        };
        self.record_journal(JournalEvent::WorkerRetired {
            reason: code,
            killed,
        });
    }

    fn handle_worker_failure(&mut self, epoch: WorkerEpoch, reason: FailureReason, depth: u32) {
        if epoch != self.core.epoch {
            return;
        }
        let now = Instant::now();
        let base = self.worker.outstanding_since.unwrap_or(now);
        self.last_detect_us = now.saturating_duration_since(base).as_micros() as u64;
        self.record_journal_at(
            epoch.0,
            JournalEvent::WorkerFailed {
                reason: failure_code(reason),
                detect_us: self.last_detect_us,
            },
        );
        self.detect_at = Some(now);
        self.recovering_from_failure = true;
        self.worker.pending_spawn = None;
        self.retire_or_kill_current(reason);
        if let Some(next_epoch) = self.core.epoch.0.checked_add(1) {
            if let PresenterOutcome::Fallback {
                from,
                to,
                reason: fallback_reason,
                failures,
                epoch: fallback_epoch,
            } = self.presenter.on_worker_failed(reason, next_epoch)
            {
                self.record_journal_at(
                    fallback_epoch,
                    JournalEvent::PresenterFallback {
                        from,
                        to,
                        reason: fallback_reason,
                        failures,
                    },
                );
                self.set_last_error(format!(
                    "presenter fallback {} -> {}: {} after {} failure(s)",
                    from.label(),
                    to.label(),
                    fallback_reason.label(),
                    failures
                ));
            }
        }
        self.dispatch_event(Event::WorkerFailed { epoch, reason }, depth);
        self.prune_reader_epochs();
    }

    fn handle_current_message(&mut self, msg: Message, fds: Vec<OwnedFd>) -> bool {
        let epoch = self.core.epoch;
        let now = Instant::now();
        match msg {
            Message::Ready { epoch: e } => {
                if e == epoch.0 {
                    self.worker.last_progress = now;
                }
                self.dispatch_event(
                    Event::WorkerReady {
                        epoch: WorkerEpoch(e),
                    },
                    0,
                );
                true
            }
            Message::Presented {
                epoch: e,
                seq,
                frame_seq: _,
                timestamp_ns: _,
                stats,
            } => {
                if e == epoch.0 {
                    self.worker.last_progress = now;
                    // Apply the acknowledged layer operations BEFORE the core
                    // dispatches so ReleaseSnapshot effects observe the new
                    // worker state. Unknown/duplicate/stale acks have no
                    // shadow or counters effect.
                    if self.core.awaits_completion(seq) {
                        self.worker.shadow.apply_ack(seq);
                        self.flush_arena_retire();
                        self.record_worker_stats(stats);
                    }
                }
                self.dispatch_event(
                    Event::WorkerPresented {
                        epoch: WorkerEpoch(e),
                        seq,
                    },
                    0,
                );
                true
            }
            Message::Error {
                epoch: e,
                code,
                message,
            } => {
                self.set_last_error(format!("worker error {code}: {message}"));
                if e == epoch.0 {
                    self.handle_worker_failure(WorkerEpoch(e), FailureReason::WorkerError, 0);
                }
                true
            }
            _ => {
                drop(fds);
                self.record_journal(JournalEvent::IpcRejected {
                    reason: IpcRejectReason::UnexpectedAuthorityMessage,
                });
                self.set_last_error("worker sent authority-only message");
                self.handle_worker_failure(epoch, FailureReason::Protocol, 0);
                true
            }
        }
    }

    /// Read at most one queued message from the current worker socket and
    /// handle it (including failure/EOF paths).
    fn drain_current_worker(&mut self) {
        // Level-triggered poll keeps any further queued message readable, so
        // processing one message per wakeup delivers every message without a
        // second nonblocking receive that would return `EAGAIN` every frame.
        // Bounded worker sends (1/frame, or 2-3 for fault injection) are
        // drained across subsequent event-loop iterations.
        let Some(ipc) = self.worker.ipc.as_ref() else {
            return;
        };
        match recv_message_into(ipc.as_fd(), true, &mut self.worker_recv_buf) {
            Ok(Some((msg, fds))) => {
                self.handle_current_message(msg, fds);
            }
            Ok(None) => {}
            Err(IpcError::Closed) => {
                self.handle_worker_failure(self.core.epoch, FailureReason::Exit, 0);
            }
            Err(IpcError::Protocol(reason)) => {
                self.record_journal(JournalEvent::IpcRejected {
                    reason: IpcRejectReason::Protocol,
                });
                self.set_last_error(format!("worker ipc protocol: {reason}"));
                self.handle_worker_failure(self.core.epoch, FailureReason::Protocol, 0);
            }
            Err(e) => {
                self.set_last_error(format!("worker ipc: {e}"));
                self.handle_worker_failure(self.core.epoch, FailureReason::Exit, 0);
            }
        }
    }

    fn drain_retired(&mut self, index: usize) {
        if index >= self.worker.retired.len() {
            return;
        }
        let mut entry = self.worker.retired.remove(index);
        let mut keep = true;
        let mut recv_buf = std::mem::take(&mut self.retired_recv_buf);
        if let Some(ipc) = entry.ipc.as_ref() {
            loop {
                match recv_message_into(ipc.as_fd(), true, &mut recv_buf) {
                    Ok(Some((msg, _fds))) => {
                        if let Message::Presented { epoch, seq, .. } = msg {
                            // Old epochs are rejected by the core with no
                            // effects; this exercises stale-completion safety.
                            let old_stale = self.core.stale_rejected;
                            let old_duplicates = self.core.duplicates_ignored;
                            let _ = self
                                .core
                                .reduce(Event::WorkerPresented {
                                    epoch: WorkerEpoch(epoch),
                                    seq,
                                })
                                .map(|effects| {
                                    // Any effect from a retired socket would be
                                    // a bug; never execute it.
                                    debug_assert!(effects.is_empty());
                                });
                            if self.core.stale_rejected > old_stale {
                                self.record_journal(JournalEvent::StaleRejected { seq, epoch });
                            } else if self.core.duplicates_ignored > old_duplicates {
                                self.record_journal(JournalEvent::DuplicateIgnored { seq });
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(IpcError::Closed) => {
                        entry.ipc = None;
                        break;
                    }
                    Err(_) => {
                        entry.ipc = None;
                        break;
                    }
                }
            }
        }
        let hold = self.quarantine_hold_active();
        if let Some(child) = entry.child.as_mut() {
            if !hold {
                if let Ok(Some(_)) = child.try_wait() {
                    entry.child = None;
                }
            }
        }
        if entry.ipc.is_none() && entry.child.is_none() {
            keep = false;
        }
        if keep && !entry.sigkill_sent && Instant::now() >= entry.deadline {
            if let Some(child) = entry.child.as_mut() {
                let _ = child.kill();
            }
            entry.sigkill_sent = true;
        }
        if keep {
            self.worker.retired.push(entry);
        } else {
            self.reader_epochs_dirty = true;
        }
        self.retired_recv_buf = recv_buf;
        self.flush_arena_retire();
        if !keep {
            self.retry_quarantine_spawn();
        }
    }

    fn accepted_connection(
        &mut self,
        listener: &ListeningSocket,
        trusted_locker_channel: bool,
        display: &mut Display<Self>,
    ) {
        loop {
            match listener.accept() {
                Ok(Some(stream)) => {
                    if let Err(e) = stream.set_nonblocking(true) {
                        self.set_last_error(format!("set client nonblocking: {e}"));
                        continue;
                    }
                    let connection = self.clients.register();
                    let data = Arc::new(PikesClientData {
                        connection,
                        compositor_state: CompositorClientState::default(),
                        registry: self.clients.clone(),
                        trusted_locker_channel,
                    });
                    match display.handle().insert_client(stream, data) {
                        Ok(_client) => {
                            self.dispatch_event(Event::AcceptConnection { connection }, 0);
                        }
                        Err(e) => {
                            self.set_last_error(format!("insert client: {e}"));
                            self.clients.disconnect(connection);
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    self.set_last_error(format!("accept: {e}"));
                    break;
                }
            }
        }
    }

    fn drain_disconnects(&mut self) {
        for connection in self.clients.drain_disconnects() {
            self.dispatch_event(Event::DisconnectConnection { connection }, 0);
            self.handle_lock_owner_lost(connection, true);
            self.forget_client_input(connection);
            let keys: Vec<SurfaceKey> = self
                .surfaces
                .keys()
                .filter(|k| k.connection == connection)
                .copied()
                .collect();
            for key in keys {
                self.remove_surface_key(key);
            }
            self.callbacks.retain(|_, (conn, _)| *conn != connection);
        }
    }

    pub(crate) fn remove_surface_key(&mut self, key: SurfaceKey) {
        self.committed_surfaces.remove(&key);
        let maybe_surface_id = self.surfaces.get(&key).map(|surface| surface.id());
        if let Some(surface_id) = maybe_surface_id {
            let is_lock_surface = self.lock_surface_records.contains_key(&surface_id)
                || self.lock_content_order.contains(&key);
            if is_lock_surface {
                let connection = key.connection;
                if self.lock_owner_connection == Some(connection)
                    && self.clients.is_disconnect_pending(connection)
                {
                    self.handle_lock_owner_lost(connection, true);
                }
                let retain = self.lock_phase == SessionLockPhase::Lost
                    && self.lock_retain_on_loss
                    && self.lock_content_order.contains(&key);
                if let Some(surface) = self.surfaces.remove(&key) {
                    let id = surface.id();
                    self.surface_keys.remove(&id);
                    self.xdg_records.remove(&id);
                    self.layer_records.remove(&id);
                }
                self.generations.remove(&key);
                if self.lock_surface_records.contains_key(&surface_id) {
                    self.drop_lock_surface_by_surface_id(&surface_id, retain);
                } else if !retain && self.lock_content_order.contains(&key) {
                    self.drop_lock_surface_by_key(key);
                }
                return;
            }
        }
        if self.is_layer_key(key) {
            if let Some(surface) = self.surfaces.remove(&key) {
                let id = surface.id();
                self.surface_keys.remove(&id);
                self.layer_records.remove(&id);
            }
            self.generations.remove(&key);
            self.drop_layer_key(key);
            return;
        }
        if self.config.wm_enabled {
            // WM removal emits input leave/enter while the surface proxy is
            // still live, retires the retained scene entry and re-tiles the
            // remaining visible workspace windows. A surface that was already
            // unmapped is no longer tracked; only retire its identity here.
            if self.wm.contains(key) || self.core.scene.contains_key(&key) {
                self.wm_drop_window(key);
            }
            if let Some(surface) = self.surfaces.remove(&key) {
                let id = surface.id();
                self.surface_keys.remove(&id);
                self.xdg_records.remove(&id);
                self.layer_records.remove(&id);
            }
            self.generations.remove(&key);
            self.committed_surfaces.remove(&key);
            return;
        }
        // Remove input focus/geometry while the surface proxy map still has
        // any live surface (so a legal leave can reference it), then retire the
        // surface and scene entry.
        if let Some(surface) = self.surfaces.remove(&key) {
            let id = surface.id();
            self.surface_keys.remove(&id);
            self.xdg_records.remove(&id);
        }
        self.generations.remove(&key);
        self.remove_unmanaged_surface_scene(key);
    }

    /// Unmap a mapped xdg_toplevel: remove it from the presented scene/WM
    /// layout, re-tile/focus-fallback, release presentation resources and reset
    /// per-mapping configure state, while preserving the wl_surface,
    /// xdg_surface and xdg_toplevel protocol identity so the client can remap
    /// with the same objects. Normative xdg-shell remap semantics: after an
    /// unmap the toplevel returns to its post-get_toplevel state, so the client
    /// must commit without a buffer and configure/ack again before attaching a
    /// buffer. Configure serial monotonicity and the consumed-ack watermark are
    /// preserved across the unmap so old serials remain invalid.
    pub(crate) fn unmap_surface_key(&mut self, key: SurfaceKey) {
        let mapped =
            self.core.scene.contains_key(&key) || (self.config.wm_enabled && self.wm.contains(key));
        if !mapped {
            return;
        }
        let surface_id = self.surfaces.get(&key).map(|surface| surface.id());
        if let Some(id) = surface_id {
            if let Some(record) = self.xdg_records.get_mut(&id) {
                record.initial_configure_sent = false;
                record.configured = false;
                record.configured_size = None;
                record.configured_active = false;
            }
        }
        if self.config.wm_enabled {
            self.wm_drop_window(key);
            return;
        }
        self.remove_unmanaged_surface_scene(key);
    }

    fn remove_unmanaged_surface_scene(&mut self, key: SurfaceKey) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            self.input_remove_toplevel(key);
            if self.core.scene.contains_key(&key) {
                if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: key }) {
                    self.bump_state_generation();
                    self.apply_effects(effects, 0);
                }
            }
            self.sync_layer_input();
            return;
        }
        self.input_remove_toplevel(key);
        if self.layer_stack.mapped_count() > 0 || self.pending_target.is_some() {
            let had_pending = self.pending_target.is_some();
            let mut target = match self.pending_target.clone() {
                Some(pending) => pending,
                None => PendingTarget {
                    wm: self.wm.clone(),
                    layers: self.layer_stack.clone(),
                    removals: BTreeSet::new(),
                    commit: None,
                },
            };
            if target.removals.len() < MAX_LAYERS {
                target.removals.insert(key);
            }
            if let Err(err) =
                self.apply_scene_target(target, had_pending, "unmanaged removal", true)
            {
                if !Self::wm_error_deferrable(&err) {
                    self.set_last_error(format!("unmanaged removal rejected: {err:?}"));
                }
            }
        } else {
            self.dispatch_event(Event::RemoveSurface { surface: key }, 0);
        }
    }

    /// Handle explicit xdg_toplevel destruction. The role object is gone, so
    /// the surface is unmapped and its presentation/WM membership retired; the
    /// wl_surface/xdg_surface identities are retired by their own destroy
    /// requests or client disconnect (`remove_surface_key`).
    pub(super) fn on_xdg_toplevel_destroy(&mut self, key: SurfaceKey) {
        if self.config.wm_enabled {
            if self.wm.contains(key) || self.core.scene.contains_key(&key) {
                self.wm_drop_window(key);
            }
        } else {
            self.remove_unmanaged_surface_scene(key);
        }
    }

    /*
     * M1.4 authority-owned ext-session-lock state and fail-closed policy.
     */

    /// True iff `pid_raw`/`uid` identify a trusted locker process: same uid as
    /// the authority and `/proc/<pid>/exe` resolves to a configured trusted
    /// executable path. Empty allowlist is fail-closed (always false).
    pub(super) fn peer_is_trusted_locker(&self, pid_raw: i32, uid: u32) -> bool {
        if self.config.trusted_lockers.is_empty() {
            return false;
        }
        if pid_raw <= 0 || uid != geteuid().as_raw() {
            return false;
        }
        let Ok(exe) = fs::read_link(format!("/proc/{pid_raw}/exe")) else {
            return false;
        };
        let exe = fs::canonicalize(&exe).unwrap_or(exe);
        self.config
            .trusted_lockers
            .iter()
            .any(|allowed| allowed == &exe)
    }

    fn quarantine_blocks_lock_acceptance(&self) -> bool {
        if self.config.in_process_presenter {
            return false;
        }
        if self.worker.retired.len() >= MAX_RETIRED_WORKERS {
            return true;
        }
        if self.needs_lock_fence() && self.worker.retired.len() + 1 >= MAX_RETIRED_WORKERS {
            return true;
        }
        false
    }

    fn prune_takeover_state(&mut self, now: Instant) {
        self.lock_takeover_challenges
            .retain(|challenge| now <= challenge.deadline);
        if self.lock_takeover_challenges.len() > MAX_TAKEOVER_CHALLENGES {
            let excess = self.lock_takeover_challenges.len() - MAX_TAKEOVER_CHALLENGES;
            self.lock_takeover_challenges.drain(..excess);
        }
        self.lock_takeover_authorizations
            .retain(|authorization| now <= authorization.deadline);
        if self.lock_takeover_authorizations.len() > MAX_TAKEOVER_AUTHORIZATIONS {
            let excess = self.lock_takeover_authorizations.len() - MAX_TAKEOVER_AUTHORIZATIONS;
            self.lock_takeover_authorizations.drain(..excess);
        }
    }

    fn has_takeover_authorization(&self, pid: u32, uid: u32, now: Instant) -> bool {
        self.lock_takeover_authorizations
            .iter()
            .any(|authorization| {
                authorization.pid == pid
                    && authorization.uid == uid
                    && now <= authorization.deadline
            })
    }

    fn consume_takeover_authorization(&mut self, pid: u32, uid: u32, now: Instant) -> bool {
        let Some(index) = self
            .lock_takeover_authorizations
            .iter()
            .position(|authorization| {
                authorization.pid == pid
                    && authorization.uid == uid
                    && now <= authorization.deadline
            })
        else {
            return false;
        };
        self.lock_takeover_authorizations.remove(index);
        true
    }

    /// Decide a session-lock request from verified peer identity/channel and
    /// current fail-closed lock state. Consumes a one-shot takeover
    /// authorization only when a takeover is actually accepted.
    pub(super) fn lock_request_decision(
        &mut self,
        channel_trusted: bool,
        pid_raw: i32,
        uid: u32,
        connection: ConnectionId,
    ) -> LockRequestDecision {
        let now = Instant::now();
        self.prune_takeover_state(now);
        let phase = self.lock_phase;
        let trusted = channel_trusted && self.peer_is_trusted_locker(pid_raw, uid);
        if !trusted {
            // Untrusted/bad-policy requests never change state or counters that
            // imply authorization; rejection accounting is recorded by caller.
            return LockRequestDecision::RejectUnauthorized;
        }
        if pid_raw <= 0 {
            return LockRequestDecision::RejectUnauthorized;
        }
        match phase {
            SessionLockPhase::Unlocked => {
                if self.quarantine_blocks_lock_acceptance() {
                    LockRequestDecision::RejectQuarantine
                } else {
                    LockRequestDecision::AcceptNew
                }
            }
            SessionLockPhase::Engaging | SessionLockPhase::Locked => {
                LockRequestDecision::RejectBusy
            }
            SessionLockPhase::Lost => {
                if self.lock_lost_owner_connection == Some(connection) {
                    return LockRequestDecision::RejectUnauthorized;
                }
                let pid = pid_raw as u32;
                if !self.has_takeover_authorization(pid, uid, now) {
                    return LockRequestDecision::RejectTakeoverUnauthorized;
                }
                if self.quarantine_blocks_lock_acceptance() {
                    return LockRequestDecision::RejectQuarantine;
                }
                if self.consume_takeover_authorization(pid, uid, now) {
                    LockRequestDecision::AcceptTakeover
                } else {
                    LockRequestDecision::RejectTakeoverUnauthorized
                }
            }
        }
    }

    pub(super) fn reject_lock_request(
        &mut self,
        connection: ConnectionId,
        decision: LockRequestDecision,
    ) {
        self.lock_rejected_requests = self.lock_rejected_requests.saturating_add(1);
        let event = match decision {
            LockRequestDecision::RejectUnauthorized => {
                self.lock_rejected_unauthorized = self.lock_rejected_unauthorized.saturating_add(1);
                self.set_last_error("session lock request rejected: untrusted locker");
                crate::core::journal::LockEventKind::RejectedUnauthorized
            }
            LockRequestDecision::RejectTakeoverUnauthorized => {
                self.lock_takeover_rejected_auth =
                    self.lock_takeover_rejected_auth.saturating_add(1);
                self.set_last_error(
                    "session lock request rejected: authenticated trusted takeover required",
                );
                crate::core::journal::LockEventKind::TakeoverRejected
            }
            LockRequestDecision::RejectQuarantine => {
                self.lock_rejected_quarantine = self.lock_rejected_quarantine.saturating_add(1);
                self.set_last_error(
                    "session lock request rejected: retired worker quarantine full",
                );
                crate::core::journal::LockEventKind::RejectedQuarantine
            }
            _ => {
                self.set_last_error("session lock request rejected: session already locked");
                crate::core::journal::LockEventKind::RejectedSecond
            }
        };
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event,
            connection: connection.0,
            count: self.lock_rejected_requests.min(u32::MAX as u64) as u32,
        });
    }

    fn control_peer_is_trusted(&self, peer: Option<ControlPeer>) -> Option<ControlPeer> {
        let peer = peer?;
        if peer.trusted_locker && self.peer_is_trusted_locker(peer.pid, peer.uid) {
            Some(peer)
        } else {
            None
        }
    }

    fn issue_takeover_challenge(&mut self, peer: Option<ControlPeer>) -> String {
        let now = Instant::now();
        let Some(peer) = self.control_peer_is_trusted(peer) else {
            self.lock_takeover_rejected_auth = self.lock_takeover_rejected_auth.saturating_add(1);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::TakeoverRejected,
                connection: 0,
                count: self.lock_takeover_rejected_auth.min(u32::MAX as u64) as u32,
            });
            return "err unauthorized trusted locker\n".to_string();
        };
        if self.lock_phase != SessionLockPhase::Lost {
            return "err no lost locked session\n".to_string();
        }
        self.prune_takeover_state(now);
        let nonce = self.lock_takeover_nonce_next.max(1);
        self.lock_takeover_nonce_next = nonce.saturating_add(1);
        let pid = peer.pid.max(0) as u32;
        self.lock_takeover_challenges.retain(|c| c.pid != pid);
        if self.lock_takeover_challenges.len() >= MAX_TAKEOVER_CHALLENGES {
            self.lock_takeover_challenges.remove(0);
        }
        self.lock_takeover_challenges.push(TakeoverChallenge {
            nonce,
            pid,
            uid: peer.uid,
            deadline: now + TAKEOVER_TTL,
        });
        self.lock_takeover_challenge_count = self.lock_takeover_challenge_count.saturating_add(1);
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::TakeoverChallenge,
            connection: 0,
            count: self.lock_takeover_challenges.len() as u32,
        });
        self.bump_state_generation();
        format!("ok nonce={nonce}\n")
    }

    fn authorize_takeover(&mut self, peer: Option<ControlPeer>, nonce: u64) -> String {
        let now = Instant::now();
        let Some(peer) = self.control_peer_is_trusted(peer) else {
            self.lock_takeover_rejected_auth = self.lock_takeover_rejected_auth.saturating_add(1);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::TakeoverRejected,
                connection: 0,
                count: self.lock_takeover_rejected_auth.min(u32::MAX as u64) as u32,
            });
            return "err unauthorized trusted locker\n".to_string();
        };
        if self.lock_phase != SessionLockPhase::Lost {
            return "err no lost locked session\n".to_string();
        }
        self.prune_takeover_state(now);
        let pid = peer.pid.max(0) as u32;
        // One-shot: any authorize attempt consumes this peer's outstanding
        // challenge, so wrong/duplicate/replayed nonces cannot be retried.
        let matched = self.lock_takeover_challenges.iter().any(|challenge| {
            challenge.pid == pid
                && challenge.uid == peer.uid
                && challenge.nonce == nonce
                && now <= challenge.deadline
        });
        self.lock_takeover_challenges.retain(|c| c.pid != pid);
        if !matched {
            self.lock_takeover_rejected_auth = self.lock_takeover_rejected_auth.saturating_add(1);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::TakeoverRejected,
                connection: 0,
                count: self.lock_takeover_rejected_auth.min(u32::MAX as u64) as u32,
            });
            self.bump_state_generation();
            return "err invalid or expired takeover nonce\n".to_string();
        }
        self.lock_takeover_authorizations.retain(|a| a.pid != pid);
        if self.lock_takeover_authorizations.len() >= MAX_TAKEOVER_AUTHORIZATIONS {
            self.lock_takeover_authorizations.remove(0);
        }
        self.lock_takeover_authorizations
            .push(TakeoverAuthorization {
                pid,
                uid: peer.uid,
                deadline: now + TAKEOVER_TTL,
            });
        self.lock_takeover_authorized_count = self.lock_takeover_authorized_count.saturating_add(1);
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::TakeoverAuthorized,
            connection: 0,
            count: self.lock_takeover_authorizations.len() as u32,
        });
        self.bump_state_generation();
        "ok authorized\n".to_string()
    }

    pub(super) fn lock_owner_object_is(&self, lock_id: &ObjectId) -> bool {
        self.lock_owner_object.as_ref() == Some(lock_id)
            && matches!(
                self.lock_phase,
                SessionLockPhase::Engaging | SessionLockPhase::Locked
            )
    }

    pub(super) fn lock_outputs_contains(&self, slot: u32) -> bool {
        self.lock_outputs.contains_key(&slot)
    }

    pub(super) fn lock_surface_limit_reached(&self) -> bool {
        self.lock_surface_records.len() >= MAX_LOCK_SURFACES
    }

    fn create_internal_solid_snapshot(
        &mut self,
        width: u32,
        height: u32,
        color: [u8; 4],
    ) -> Result<(SnapshotId, u32, u32), String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
            .ok_or_else(|| "internal snapshot overflow".to_string())?;
        if len == 0 || len > crate::core::MAX_SNAPSHOT_BYTES {
            return Err("internal snapshot over limit".to_string());
        }
        let row = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "internal row overflow".to_string())?;
        let mut pixels = vec![0u8; len];
        for chunk in pixels.as_chunks_mut::<4>().0 {
            chunk.copy_from_slice(&color);
        }
        let storage = if self.config.in_process_presenter {
            SnapshotStorage::Memory(pixels)
        } else if self.config.snapshot_transport == SnapshotTransport::Arena {
            let Some(arena) = self.arena.as_mut() else {
                return Err("snapshot arena missing".to_string());
            };
            let Some((offset, alloc_len)) = arena.alloc_slot(len) else {
                return Err("snapshot arena exhausted".to_string());
            };
            // SAFETY: `pixels` is a distinct allocation valid for `len` bytes;
            // the destination arena slot was just allocated and is not published
            // while being written; `copy_rows_volatile` handles the copy.
            if let Err(reason) = unsafe {
                arena.copy_rows_volatile(offset, pixels.as_ptr(), 0, row, row, height as usize)
            } {
                arena.free_slot(offset, alloc_len);
                return Err(reason.to_string());
            }
            SnapshotStorage::Arena {
                offset,
                alloc_len,
                len,
            }
        } else {
            let fd = memfd_create(
                "pikes-lock-blank",
                MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
            )
            .map_err(|e| format!("internal snapshot memfd: {e}"))?;
            ftruncate(&fd, len as u64).map_err(|e| format!("internal snapshot truncate: {e}"))?;
            let file = File::from(fd);
            file.write_all_at(&pixels, 0)
                .map_err(|e| format!("internal snapshot write: {e}"))?;
            fcntl_add_seals(
                &file,
                SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
            )
            .map_err(|e| format!("internal snapshot seal: {e}"))?;
            SnapshotStorage::Sealed(file)
        };
        let snapshot_id = SnapshotId(self.next_snapshot_id);
        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
        self.snapshots.insert(
            snapshot_id,
            SnapshotEntry {
                storage,
                width,
                height,
                format: PixelFormat::Xrgb8888,
                sent_epochs: BTreeSet::new(),
            },
        );
        self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(len as u64);
        self.snapshots_created = self.snapshots_created.saturating_add(1);
        Ok((snapshot_id, width, height))
    }

    fn ensure_secure_blank_layer(&mut self) -> Option<Layer> {
        if let Some(layer) = self.secure_blank_layer {
            return Some(layer);
        }
        match self.create_internal_solid_snapshot(OUTPUT_WIDTH, OUTPUT_HEIGHT, SECURE_BLANK_COLOR) {
            Ok((snapshot, width, height)) => {
                let layer = Layer {
                    surface: SECURE_BLANK_SURFACE,
                    snapshot,
                    generation: 1,
                    width,
                    height,
                    x: 0,
                    y: 0,
                    tile_width: OUTPUT_WIDTH,
                    tile_height: OUTPUT_HEIGHT,
                    format: PixelFormat::Xrgb8888,
                };
                self.secure_blank_layer = Some(layer);
                Some(layer)
            }
            Err(err) => {
                self.set_last_error(format!("secure blank snapshot failed: {err}"));
                None
            }
        }
    }

    fn lock_visible_layers(&self, override_layer: Option<Layer>) -> Vec<Layer> {
        let mut out = Vec::new();
        if let Some(blank) = self.secure_blank_layer {
            out.push(blank);
        }
        for key in &self.lock_content_order {
            if out.iter().any(|layer| layer.surface == *key) {
                continue;
            }
            let layer = override_layer
                .filter(|layer| layer.surface == *key)
                .or_else(|| self.core.scene.get(key).copied());
            if let Some(layer) = layer {
                out.push(layer);
            }
        }
        if let Some(layer) = override_layer {
            if !out
                .iter()
                .any(|candidate| candidate.surface == layer.surface)
            {
                out.push(layer);
            }
        }
        out
    }

    fn sync_lock_input(&mut self) {
        let mut surfaces = Vec::new();
        for record in self.lock_surface_records.values() {
            if output_slot_for_index(record.output).is_none() {
                continue;
            }
            surfaces.push(LockInputSurface {
                surface: record.surface_key,
                rect: InputRect::new(0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT),
                output: record.output,
                order: record.surface_key.surface,
            });
        }
        let delta = self.input.sync_lock_surfaces(surfaces);
        self.apply_input_delta(delta);
    }

    fn set_lock_input_active(&mut self, active: bool) {
        if active && self.config.wm_enabled {
            self.wm.clear_consumed();
        }
        let delta = self.input.set_lock_active(active);
        self.apply_input_delta(delta);
    }

    fn cancel_pending_target_for_lock(&mut self) {
        if let Some(target) = self.pending_target.take() {
            if let Some(commit) = target.commit {
                if !commit.callbacks.is_empty() {
                    self.complete_callbacks_now(commit.callbacks);
                }
                self.release_snapshot(commit.layer.snapshot);
            }
        }
    }

    fn needs_lock_fence(&self) -> bool {
        if self.config.in_process_presenter {
            return false;
        }
        if self.core.restore_in_progress()
            || self.core.pending_restore_commits() > 0
            || self.core.scene_pending()
            || self.core.override_scene_pending()
        {
            return true;
        }
        match self.core.phase {
            WorkerPhase::Running => {
                self.core.in_flight_len() > 0
                    || self.core.pending_removes() > 0
                    || !self.worker_outbound.is_empty()
            }
            WorkerPhase::Recovering => {
                self.core.pending_removes() > 0 || !self.worker_outbound.is_empty()
            }
            WorkerPhase::Starting | WorkerPhase::Degraded => false,
        }
    }

    fn fence_worker_for_lock(&mut self) {
        let epoch = self.core.epoch;
        self.clear_worker_outbound();
        self.worker.shadow.clear();
        self.reader_epochs_dirty = true;
        self.worker.worker_pid = None;
        self.worker.started_at = None;
        self.worker.current_fault_marker = None;
        self.worker.pending_spawn = None;
        // Non-blocking fence: signal SIGKILL and quarantine the old child/ipc
        // epoch until reaped. The epoch stays in `live_reader_epochs` so its
        // arena slots/resources cannot be recycled while the old worker might
        // still be alive.
        let child = self.worker.child.take();
        let ipc = self.worker.ipc.take();
        if child.is_some() || ipc.is_some() {
            let _ = self.quarantine_or_reap(child, ipc, epoch.0, true);
        }
        self.worker.outstanding_since = None;
        self.worker.last_progress = Instant::now();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::WorkerFenced,
            connection: self.lock_owner_connection.map(|c| c.0).unwrap_or(0),
            count: 0,
        });
        self.dispatch_event(Event::WorkerFence { epoch }, 0);
    }

    pub(super) fn begin_session_lock(&mut self, lock: &ExtSessionLockV1, connection: ConnectionId) {
        if self.lock_phase != SessionLockPhase::Unlocked {
            return;
        }
        self.lock_phase = SessionLockPhase::Engaging;
        self.lock_owner_connection = Some(connection);
        self.lock_owner_object = Some(lock.id());
        self.lock_owner = Some(lock.clone());
        self.lock_required_generation = 0;
        self.lock_retain_on_loss = false;
        self.lock_lost_owner_connection = None;
        self.lock_takeover_challenges.clear();
        self.lock_takeover_authorizations.clear();
        self.lock_content_order.clear();
        self.lock_outputs.clear();
        self.lock_surface_records.clear();
        self.pre_lock_wm_focus = self.wm.focused();
        self.cancel_pending_target_for_lock();
        // Immediately suppress ordinary input routing and emit leave events.
        self.set_lock_input_active(true);
        let blank = self.ensure_secure_blank_layer();
        // Evaluate fence against the pre-lock worker state before sending a lock
        // scene, then retire/kill the old epoch if it could still publish
        // unlocked content.
        let fence = self.needs_lock_fence();
        if fence {
            self.fence_worker_for_lock();
        }
        let visible = self.lock_visible_layers(None);
        let effects = match self.core.reduce(Event::LockScene {
            commit: blank,
            visible,
            callback_pending: false,
        }) {
            Ok(effects) => effects,
            Err(err) => {
                self.set_last_error(format!("lock scene rejected: {err:?}"));
                // Fail closed: at minimum switch the presented scene to an
                // empty secure frame (the worker background, never ordinary
                // client content).
                match self.core.reduce(Event::LockScene {
                    commit: None,
                    visible: Vec::new(),
                    callback_pending: false,
                }) {
                    Ok(effects) => effects,
                    Err(err) => {
                        self.set_last_error(format!("empty lock scene rejected: {err:?}"));
                        Vec::new()
                    }
                }
            }
        };
        self.lock_required_generation = self.core.scene_generation;
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::Requested,
            connection: connection.0,
            count: 0,
        });
        self.apply_effects(effects, 0);
        self.maybe_confirm_lock();
    }

    pub(super) fn register_lock_surface(
        &mut self,
        lock_surface: ExtSessionLockSurfaceV1,
        surface: wl_surface::WlSurface,
        connection: ConnectionId,
        output: u32,
    ) -> Result<(), String> {
        if output_slot_for_index(output).is_none() {
            return Err("invalid lock output slot".to_string());
        }
        if self.lock_surface_records.len() >= MAX_LOCK_SURFACES {
            return Err("lock surface limit reached".to_string());
        }
        let Some(key) = self.surface_keys.get(&surface.id()).copied() else {
            return Err("lock surface is not registered".to_string());
        };
        let (handshake, serial) = LockSurfaceHandshake::new(OUTPUT_WIDTH, OUTPUT_HEIGHT);
        let surface_id = surface.id();
        self.lock_surface_records.insert(
            surface_id.clone(),
            LockSurfaceRecord {
                lock_surface: lock_surface.clone(),
                connection,
                output,
                surface_key: key,
                handshake,
            },
        );
        self.lock_outputs.insert(
            output,
            LockOutputRecord {
                surface_id,
                surface_key: key,
                committed: false,
            },
        );
        self.sync_lock_input();
        lock_surface.configure(serial, OUTPUT_WIDTH, OUTPUT_HEIGHT);
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::SurfaceCreated,
            connection: connection.0,
            count: self.lock_surface_records.len() as u32,
        });
        Ok(())
    }

    pub(super) fn lock_surface_ack_configure(
        &mut self,
        surface_id: &ObjectId,
        serial: u32,
    ) -> Result<(), LockSurfaceError> {
        let Some(record) = self.lock_surface_records.get_mut(surface_id) else {
            return Ok(());
        };
        record.handshake.ack_configure(serial)
    }

    pub(super) fn lock_surface_protocol_error(
        &mut self,
        surface_id: &ObjectId,
        code: ext_session_lock_surface_v1::Error,
        message: &'static str,
    ) {
        let lock_surface = self
            .lock_surface_records
            .get(surface_id)
            .map(|record| record.lock_surface.clone());
        if let Some(lock_surface) = lock_surface {
            lock_surface.post_error(code, message);
        }
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::ProtocolRejected,
            connection: self
                .lock_surface_records
                .get(surface_id)
                .map(|record| record.connection.0)
                .unwrap_or(0),
            count: 0,
        });
    }

    fn lock_buffer_size(buffer: &wl_buffer::WlBuffer) -> Option<(u32, u32)> {
        with_buffer_contents(buffer, |_, _, data| {
            if data.width <= 0 || data.height <= 0 {
                return None;
            }
            u32::try_from(data.width)
                .ok()
                .zip(u32::try_from(data.height).ok())
        })
        .ok()
        .flatten()
    }

    fn on_lock_surface_commit(
        &mut self,
        surface: &wl_surface::WlSurface,
        key: SurfaceKey,
        buffer: Option<BufferAssignment>,
        callbacks: Vec<wl_callback::WlCallback>,
    ) {
        let surface_id = surface.id();
        let Some((lock_surface, handshake, connection, output)) =
            self.lock_surface_records.get(&surface_id).map(|record| {
                (
                    record.lock_surface.clone(),
                    record.handshake,
                    record.connection,
                    record.output,
                )
            })
        else {
            Self::release_buffer_assignment(buffer);
            self.complete_callbacks_now(callbacks);
            return;
        };
        if self.lock_owner_connection == Some(connection)
            && self.clients.is_disconnect_pending(connection)
        {
            self.handle_lock_owner_lost(connection, true);
        }
        let new_buffer = matches!(buffer, Some(BufferAssignment::NewBuffer(_)));
        let buffer_size = match &buffer {
            Some(BufferAssignment::NewBuffer(buffer)) => Self::lock_buffer_size(buffer),
            _ => None,
        };
        let validation = if new_buffer && buffer_size.is_none() {
            Err(LockSurfaceError::DimensionsMismatch)
        } else {
            handshake.validate_commit(if new_buffer { buffer_size } else { None })
        };
        if let Err(err) = validation {
            let (code, message) = match err {
                LockSurfaceError::CommitBeforeFirstAck => (
                    ext_session_lock_surface_v1::Error::CommitBeforeFirstAck,
                    "lock surface committed before first ack_configure",
                ),
                LockSurfaceError::NullBuffer => (
                    ext_session_lock_surface_v1::Error::NullBuffer,
                    "lock surface committed with a null buffer",
                ),
                LockSurfaceError::DimensionsMismatch => (
                    ext_session_lock_surface_v1::Error::DimensionsMismatch,
                    "lock surface buffer dimensions do not match configure",
                ),
                LockSurfaceError::InvalidSerial => (
                    ext_session_lock_surface_v1::Error::InvalidSerial,
                    "invalid lock surface configure serial",
                ),
            };
            lock_surface.post_error(code, message);
            Self::release_buffer_assignment(buffer);
            self.complete_callbacks_now(callbacks);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::ProtocolRejected,
                connection: connection.0,
                count: 0,
            });
            return;
        }
        if !matches!(
            self.lock_phase,
            SessionLockPhase::Engaging | SessionLockPhase::Locked
        ) {
            // Lock client/object lost: never present further updates; retain
            // the last secure lock presentation (or secure blank).
            Self::release_buffer_assignment(buffer);
            self.complete_callbacks_now(callbacks);
            return;
        }
        let Some(BufferAssignment::NewBuffer(buffer)) = &buffer else {
            Self::release_buffer_assignment(buffer);
            self.complete_callbacks_now(callbacks);
            return;
        };
        let live_bytes = self.live_snapshot_bytes();
        let budget = self.config.snapshot_budget_bytes;
        let snapshot_result = self.create_snapshot(buffer, live_bytes, budget);
        buffer.release();
        let (snapshot_id, width, height, format) = match snapshot_result {
            Ok(entry) => {
                let snapshot_id = SnapshotId(self.next_snapshot_id);
                self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
                let width = entry.width;
                let height = entry.height;
                let format = entry.format;
                self.snapshots.insert(snapshot_id, entry);
                (snapshot_id, width, height, format)
            }
            Err(reason) => {
                self.rejected_commits = self.rejected_commits.saturating_add(1);
                if reason == "aggregate snapshot budget exceeded" {
                    self.record_journal(JournalEvent::SnapshotBudgetRefused {
                        live_bytes,
                        budget_bytes: budget,
                    });
                } else {
                    self.record_journal(JournalEvent::SnapshotRejected {
                        reason: snapshot_reject_reason(&reason),
                    });
                }
                self.set_last_error(format!("lock snapshot rejected: {reason}"));
                self.complete_callbacks_now(callbacks);
                return;
            }
        };
        let generation = self
            .generations
            .entry(key)
            .and_modify(|g| *g = g.saturating_add(1))
            .or_insert(1);
        let generation = *generation;
        let layer = Layer {
            surface: key,
            snapshot: snapshot_id,
            generation,
            width,
            height,
            x: 0,
            y: 0,
            tile_width: OUTPUT_WIDTH,
            tile_height: OUTPUT_HEIGHT,
            format,
        };
        let visible = self.lock_visible_layers(Some(layer));
        let callback_pending = !callbacks.is_empty();
        match self.core.reduce(Event::LockScene {
            commit: Some(layer),
            visible,
            callback_pending,
        }) {
            Ok(effects) => {
                if let Some(record) = self.lock_surface_records.get_mut(&surface_id) {
                    record.handshake.mark_mapped();
                }
                if let Some(output_record) = self.lock_outputs.get_mut(&output) {
                    if output_record.surface_id == surface_id {
                        output_record.committed = true;
                    }
                }
                if !self.lock_content_order.contains(&key) {
                    let slot = self
                        .lock_outputs
                        .iter()
                        .find_map(|(slot, out)| (out.surface_key == key).then_some(*slot));
                    if let Some(slot) = slot {
                        self.lock_content_order.push(key);
                        self.lock_content_order.sort_by_key(|content_key| {
                            self.lock_outputs
                                .iter()
                                .find_map(|(out_slot, out)| {
                                    (out.surface_key == *content_key).then_some(*out_slot)
                                })
                                .unwrap_or(slot)
                        });
                    } else {
                        self.lock_content_order.push(key);
                    }
                }
                self.lock_surface_commits = self.lock_surface_commits.saturating_add(1);
                self.lock_required_generation = self.core.scene_generation;
                self.bump_state_generation();
                self.record_journal(JournalEvent::SessionLock {
                    event: crate::core::journal::LockEventKind::SurfaceCommitted,
                    connection: connection.0,
                    count: self.lock_surface_commits as u32,
                });
                if callback_pending {
                    if let Some(seq) = effects.iter().find_map(|effect| match effect {
                        Effect::Committed { seq } => Some(*seq),
                        _ => None,
                    }) {
                        self.callbacks.insert(seq, (connection, callbacks));
                    } else {
                        self.complete_callbacks_now(callbacks);
                    }
                }
                self.apply_effects(effects, 0);
                self.maybe_confirm_lock();
            }
            Err(err) => {
                self.rejected_commits = self.rejected_commits.saturating_add(1);
                self.record_journal(JournalEvent::CommitRejected {
                    reason: state_error_code(&err),
                });
                self.set_last_error(format!("lock commit rejected: {err:?}"));
                self.complete_callbacks_now(callbacks);
                self.release_snapshot(snapshot_id);
            }
        }
    }

    pub(super) fn maybe_confirm_lock(&mut self) {
        if self.lock_phase != SessionLockPhase::Engaging {
            return;
        }
        let Some(lock) = self.lock_owner.clone() else {
            return;
        };
        if self.core.phase != WorkerPhase::Running {
            return;
        }
        if self.core.scene_acked_generation < self.lock_required_generation {
            return;
        }
        for slot in 0..LOCK_OUTPUT_COUNT {
            let Some(output) = self.lock_outputs.get(&slot) else {
                return;
            };
            if !output.committed {
                return;
            }
            if !self.lock_surface_records.contains_key(&output.surface_id) {
                return;
            }
        }
        lock.locked();
        self.lock_phase = SessionLockPhase::Locked;
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::LockedSent,
            connection: self.lock_owner_connection.map(|c| c.0).unwrap_or(0),
            count: self.lock_surface_commits.min(u32::MAX as u64) as u32,
        });
    }

    /// Begin an authenticated trusted-locker takeover of a Lost lock. The
    /// previous Locked/Engaging owner is gone; its lock surfaces/content are
    /// retired (removed from the core lock scene and their snapshots released
    /// by the secure-blank-only LockScene) while the session stays fail-closed
    /// (secure blank/lock-only scene, ordinary input still suppressed). A fresh
    /// lock surface configure/ack/commit and `locked` event are required before
    /// the new owner can unlock.
    pub(super) fn begin_takeover_lock(
        &mut self,
        lock: &ExtSessionLockV1,
        connection: ConnectionId,
    ) {
        if self.lock_phase != SessionLockPhase::Lost {
            return;
        }
        self.lock_content_order.clear();
        self.lock_outputs.clear();
        self.lock_surface_records.clear();
        self.lock_lost_owner_connection = None;
        self.lock_takeover_challenges.clear();
        self.lock_takeover_authorizations.clear();
        self.lock_phase = SessionLockPhase::Engaging;
        self.lock_owner_connection = Some(connection);
        self.lock_owner_object = Some(lock.id());
        self.lock_owner = Some(lock.clone());
        self.lock_required_generation = 0;
        self.lock_retain_on_loss = false;
        // Input isolation was already active in Lost; keep it active.
        self.set_lock_input_active(true);
        let blank = self.ensure_secure_blank_layer();
        let fence = self.needs_lock_fence();
        if fence {
            self.fence_worker_for_lock();
        }
        let visible: Vec<Layer> = blank.into_iter().collect();
        let effects = match self.core.reduce(Event::LockScene {
            commit: blank,
            visible,
            callback_pending: false,
        }) {
            Ok(effects) => effects,
            Err(err) => {
                self.set_last_error(format!("takeover lock scene rejected: {err:?}"));
                match self.core.reduce(Event::LockScene {
                    commit: None,
                    visible: Vec::new(),
                    callback_pending: false,
                }) {
                    Ok(effects) => effects,
                    Err(err) => {
                        self.set_last_error(format!("takeover empty scene rejected: {err:?}"));
                        Vec::new()
                    }
                }
            }
        };
        self.lock_required_generation = self.core.scene_generation;
        self.lock_takeovers = self.lock_takeovers.saturating_add(1);
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::TakeoverStarted,
            connection: connection.0,
            count: self.lock_takeovers.min(u32::MAX as u64) as u32,
        });
        self.apply_effects(effects, 0);
        self.maybe_confirm_lock();
    }

    pub(super) fn handle_lock_owner_lost(&mut self, connection: ConnectionId, retain: bool) {
        if self.lock_owner_connection != Some(connection) {
            return;
        }
        if !matches!(
            self.lock_phase,
            SessionLockPhase::Engaging | SessionLockPhase::Locked
        ) {
            return;
        }
        self.lock_phase = SessionLockPhase::Lost;
        self.lock_retain_on_loss = retain;
        self.lock_lost_owner_connection = Some(connection);
        self.lock_takeover_challenges.clear();
        self.lock_takeover_authorizations.clear();
        self.lock_owner = None;
        self.lock_owner_object = None;
        self.lock_owner_connection = None;
        let delta = self.input.sync_lock_surfaces(Vec::new());
        self.apply_input_delta(delta);
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::ClientLost,
            connection: connection.0,
            count: u32::from(retain),
        });
    }

    fn drop_lock_surface_by_key(&mut self, key: SurfaceKey) {
        self.lock_content_order
            .retain(|content_key| *content_key != key);
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            let visible = self.lock_visible_layers(None);
            match self.core.reduce(Event::LockScene {
                commit: None,
                visible,
                callback_pending: false,
            }) {
                Ok(effects) => {
                    self.lock_required_generation = self.core.scene_generation;
                    self.apply_effects(effects, 0);
                }
                Err(err) => self.set_last_error(format!("lock scene removal rejected: {err:?}")),
            }
        }
        self.sync_lock_input();
        self.maybe_confirm_lock();
    }

    pub(super) fn drop_lock_surface_by_surface_id(
        &mut self,
        surface_id: &ObjectId,
        retain: bool,
    ) -> bool {
        let Some(record) = self.lock_surface_records.remove(surface_id) else {
            return false;
        };
        let key = record.surface_key;
        let output = record.output;
        if let Some(output_record) = self.lock_outputs.get(&output) {
            if output_record.surface_id == *surface_id {
                self.lock_outputs.remove(&output);
            }
        }
        if retain {
            // Retain the last committed lock layer in the authority scene; only
            // drop the protocol object mapping and clear input focus from it.
            self.sync_lock_input();
            return true;
        }
        self.lock_content_order
            .retain(|content_key| *content_key != key);
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            let visible = self.lock_visible_layers(None);
            match self.core.reduce(Event::LockScene {
                commit: None,
                visible,
                callback_pending: false,
            }) {
                Ok(effects) => {
                    self.lock_required_generation = self.core.scene_generation;
                    self.apply_effects(effects, 0);
                }
                Err(err) => self.set_last_error(format!("lock scene removal rejected: {err:?}")),
            }
        }
        self.sync_lock_input();
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::SurfaceDestroyed,
            connection: record.connection.0,
            count: u32::from(retain),
        });
        self.maybe_confirm_lock();
        true
    }

    pub(super) fn lock_surface_destroyed(&mut self, surface_id: &ObjectId) {
        let Some(connection) = self
            .lock_surface_records
            .get(surface_id)
            .map(|record| record.connection)
        else {
            return;
        };
        if self.lock_owner_connection == Some(connection)
            && self.clients.is_disconnect_pending(connection)
        {
            self.handle_lock_owner_lost(connection, true);
        }
        let retain = self.lock_phase == SessionLockPhase::Lost && self.lock_retain_on_loss;
        self.drop_lock_surface_by_surface_id(surface_id, retain);
    }

    pub(super) fn lock_object_destroyed(&mut self, lock_id: &ObjectId, connection: ConnectionId) {
        if self.lock_owner_object.as_ref() != Some(lock_id) {
            return;
        }
        let disconnect = self.clients.is_disconnect_pending(connection);
        let retain = disconnect || self.lock_phase == SessionLockPhase::Locked;
        self.handle_lock_owner_lost(connection, retain);
    }

    /// Valid `unlock_and_destroy`: only the owning lock object's connection
    /// after the `locked` event was sent unlocks the session.
    pub(super) fn unlock_session_lock(
        &mut self,
        lock_id: &ObjectId,
        connection: ConnectionId,
    ) -> Result<(), (ext_session_lock_v1::Error, &'static str)> {
        if self.lock_owner_object.as_ref() != Some(lock_id) {
            return Err((
                ext_session_lock_v1::Error::InvalidUnlock,
                "session lock object is not the active owner",
            ));
        }
        match self.lock_phase {
            SessionLockPhase::Engaging => {
                // Protocol error: unlock requested before locked was sent. The
                // offending connection is terminated; fail closed and retain.
                self.handle_lock_owner_lost(connection, true);
                Err((
                    ext_session_lock_v1::Error::InvalidUnlock,
                    "unlock requested before locked event was sent",
                ))
            }
            SessionLockPhase::Locked => {
                let visible =
                    self.visible_layers_for(&self.wm, &self.layer_stack, None, &BTreeSet::new());
                match self.core.reduce(Event::UnlockScene { visible }) {
                    Ok(effects) => {
                        self.lock_phase = SessionLockPhase::Unlocked;
                        self.lock_owner = None;
                        self.lock_owner_object = None;
                        self.lock_owner_connection = None;
                        self.lock_retain_on_loss = false;
                        self.lock_lost_owner_connection = None;
                        self.lock_takeover_challenges.clear();
                        self.lock_takeover_authorizations.clear();
                        self.lock_outputs.clear();
                        self.lock_surface_records.clear();
                        self.lock_content_order.clear();
                        self.lock_required_generation = 0;
                        self.secure_blank_layer = None;
                        if self.config.wm_enabled {
                            if let Some(saved) = self.pre_lock_wm_focus {
                                let _ = self.wm.focus_surface(saved);
                            }
                        }
                        self.pre_lock_wm_focus = None;
                        self.set_lock_input_active(false);
                        self.lock_unlocks = self.lock_unlocks.saturating_add(1);
                        self.bump_state_generation();
                        self.record_journal(JournalEvent::SessionLock {
                            event: crate::core::journal::LockEventKind::Unlocked,
                            connection: connection.0,
                            count: self.lock_unlocks.min(u32::MAX as u64) as u32,
                        });
                        self.apply_effects(effects, 0);
                        if self.config.wm_enabled {
                            self.wm_sync_input();
                            self.wm_sync_configures();
                        } else {
                            self.sync_layer_input();
                        }
                        Ok(())
                    }
                    Err(err) => {
                        self.set_last_error(format!("unlock scene rejected: {err:?}"));
                        Err((
                            ext_session_lock_v1::Error::InvalidUnlock,
                            "unlock scene could not be applied",
                        ))
                    }
                }
            }
            SessionLockPhase::Unlocked | SessionLockPhase::Lost => Err((
                ext_session_lock_v1::Error::InvalidUnlock,
                "unlock requested without an active locked session",
            )),
        }
    }

    pub(super) fn request_lock_destroy(
        &mut self,
        lock_id: &ObjectId,
        connection: ConnectionId,
    ) -> Option<(ext_session_lock_v1::Error, &'static str)> {
        if self.lock_owner_object.as_ref() != Some(lock_id) {
            return None;
        }
        match self.lock_phase {
            SessionLockPhase::Engaging => {
                // Destroy before locked is legal per spec, but a grant has
                // already committed the session to fail-closed locking.
                self.handle_lock_owner_lost(connection, false);
                None
            }
            SessionLockPhase::Locked => {
                // Protocol error: destroy is invalid after locked was sent.
                // Connection will be terminated; retain secure lock content.
                self.handle_lock_owner_lost(connection, true);
                Some((
                    ext_session_lock_v1::Error::InvalidDestroy,
                    "destroy requested while session is locked",
                ))
            }
            SessionLockPhase::Unlocked | SessionLockPhase::Lost => None,
        }
    }

    fn ensure_initial_configure(&mut self, surface: &wl_surface::WlSurface) {
        let Some(record) = self.xdg_records.get_mut(&surface.id()) else {
            return;
        };
        if record.initial_configure_sent {
            return;
        }
        // Initial configure with unconstrained size (0x0) and no states.
        record.toplevel.configure(0, 0, Vec::new());
        record.serial = record.serial.wrapping_add(1);
        if record.serial == 0 {
            record.serial = 1;
        }
        record.xdg_surface.configure(record.serial);
        record.initial_configure_sent = true;
    }

    fn layer_protocol_error(err: LayerError) -> zwlr_layer_surface_v1::Error {
        match err {
            LayerError::InvalidSize => zwlr_layer_surface_v1::Error::InvalidSize,
            LayerError::InvalidAnchor => zwlr_layer_surface_v1::Error::InvalidAnchor,
            LayerError::InvalidKeyboardInteractivity => {
                zwlr_layer_surface_v1::Error::InvalidKeyboardInteractivity
            }
            LayerError::InvalidExclusiveEdge => zwlr_layer_surface_v1::Error::InvalidExclusiveEdge,
            _ => zwlr_layer_surface_v1::Error::InvalidSurfaceState,
        }
    }

    fn release_buffer_assignment(buffer: Option<BufferAssignment>) {
        if let Some(BufferAssignment::NewBuffer(buffer)) = buffer {
            buffer.release();
        }
    }

    fn layer_state_transaction(
        &mut self,
        key: SurfaceKey,
        state: LayerState,
        mapped: bool,
        removal: bool,
    ) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            self.layer_stack.set_state(key, state);
            self.layer_stack.set_mapped(key, mapped);
            if removal {
                if self.core.scene.contains_key(&key) {
                    if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: key }) {
                        self.bump_state_generation();
                        self.apply_effects(effects, 0);
                    }
                }
            } else if mapped {
                if let Some(base) = self.core.scene.get(&key).copied() {
                    if let Some(layer) = self.layer_layer_for_in(&self.layer_stack, key, base) {
                        if layer != base {
                            if let Ok(effects) = self.core.reduce(Event::RetainCommit { layer }) {
                                self.apply_effects(effects, 0);
                            }
                        }
                    }
                }
            }
            self.sync_layer_input();
            return;
        }
        let had_pending = self.pending_target.is_some();
        let mut target = match self.pending_target.clone() {
            Some(pending) => pending,
            None => PendingTarget {
                wm: self.wm.clone(),
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            },
        };
        target.layers.set_state(key, state);
        target.layers.set_mapped(key, mapped);
        if removal {
            if let Some(commit) = target.commit.take() {
                if commit.layer.surface == key {
                    if !commit.callbacks.is_empty() {
                        self.complete_callbacks_now(commit.callbacks);
                    }
                    self.release_snapshot(commit.layer.snapshot);
                } else {
                    target.commit = Some(commit);
                }
            }
            if target.removals.len() < MAX_LAYERS {
                target.removals.insert(key);
            }
        } else {
            target.removals.remove(&key);
        }
        if let Err(err) = self.apply_scene_target(target, had_pending, "layer state", true) {
            if !Self::wm_error_deferrable(&err) {
                self.set_last_error(format!("layer state rejected: {err:?}"));
            }
        }
    }

    fn layer_commit_transaction(
        &mut self,
        key: SurfaceKey,
        layer: Layer,
        state: LayerState,
        connection: ConnectionId,
        callbacks: Vec<wl_callback::WlCallback>,
    ) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            match self.core.reduce(Event::RetainCommit { layer }) {
                Ok(effects) => {
                    self.layer_stack.set_state(key, state);
                    self.layer_stack.set_mapped(key, true);
                    self.hidden_commits = self.hidden_commits.saturating_add(1);
                    self.bump_state_generation();
                    self.apply_effects(effects, 0);
                    self.complete_callbacks_now(callbacks);
                    self.sync_layer_input();
                }
                Err(err) => {
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    self.record_journal(JournalEvent::CommitRejected {
                        reason: state_error_code(&err),
                    });
                    self.set_last_error(format!("layer commit rejected: {err:?}"));
                    self.complete_callbacks_now(callbacks);
                    self.release_snapshot(layer.snapshot);
                }
            }
            return;
        }
        let had_pending = self.pending_target.is_some();
        let mut target = match self.pending_target.clone() {
            Some(pending) => pending,
            None => PendingTarget {
                wm: self.wm.clone(),
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            },
        };
        if let Some(existing) = target.commit.as_ref() {
            if existing.layer.surface != key {
                // Bounded: at most one deferred layer buffer commit exists in
                // the single pending scene target; reject this commit atomically
                // without touching accepted or pending state.
                self.rejected_commits = self.rejected_commits.saturating_add(1);
                self.record_journal(JournalEvent::CommitRejected {
                    reason: state_error_code(&StateError::InFlightFull),
                });
                self.set_last_error(
                    "layer commit rejected: another deferred layer commit is pending",
                );
                self.complete_callbacks_now(callbacks);
                self.release_snapshot(layer.snapshot);
                return;
            }
        }
        if let Some(existing) = target.commit.take() {
            if !existing.callbacks.is_empty() {
                self.complete_callbacks_now(existing.callbacks);
            }
            self.release_snapshot(existing.layer.snapshot);
        }
        target.layers.set_state(key, state);
        target.layers.set_mapped(key, true);
        target.removals.remove(&key);
        target.commit = Some(PendingLayerCommit {
            layer,
            connection,
            callbacks,
        });
        if let Err(err) = self.apply_scene_target(target, had_pending, "layer commit", true) {
            if !Self::wm_error_deferrable(&err) {
                self.set_last_error(format!("layer commit rejected: {err:?}"));
            }
        }
    }

    /// Remove a destroyed layer-surface protocol object: unmap/retire its
    /// scene layer and drop its registry entry. Safe to call repeatedly and
    /// before or after the wl_surface is destroyed.
    pub(crate) fn remove_layer_record_by_surface_id(&mut self, surface_id: &ObjectId) {
        let key = self.surface_keys.get(surface_id).copied();
        let removed = self.layer_records.remove(surface_id).is_some();
        if let Some(key) = key {
            let pending_contains = self
                .pending_target
                .as_ref()
                .is_some_and(|pending| pending.layers.contains(key));
            if removed || self.layer_stack.contains(key) || pending_contains {
                self.drop_layer_key(key);
            }
        }
    }

    fn drop_layer_key(&mut self, key: SurfaceKey) {
        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked {
            self.layer_stack.remove(key);
            if self.core.scene.contains_key(&key) {
                if let Ok(effects) = self.core.reduce(Event::RemoveSurface { surface: key }) {
                    self.bump_state_generation();
                    self.apply_effects(effects, 0);
                }
            }
            self.sync_layer_input();
            return;
        }
        let had_pending = self.pending_target.is_some();
        let mut target = match self.pending_target.clone() {
            Some(pending) => pending,
            None => PendingTarget {
                wm: self.wm.clone(),
                layers: self.layer_stack.clone(),
                removals: BTreeSet::new(),
                commit: None,
            },
        };
        let existed = target.layers.remove(key).is_some();
        let mut dropped_commit = false;
        if let Some(commit) = target.commit.take() {
            if commit.layer.surface == key {
                if !commit.callbacks.is_empty() {
                    self.complete_callbacks_now(commit.callbacks);
                }
                self.release_snapshot(commit.layer.snapshot);
                dropped_commit = true;
            } else {
                target.commit = Some(commit);
            }
        }
        let in_scene = self.core.scene.contains_key(&key) || self.core.visible.contains(&key);
        if !existed && !dropped_commit && !in_scene && !target.removals.contains(&key) {
            return;
        }
        if target.removals.len() < MAX_LAYERS {
            target.removals.insert(key);
        }
        if let Err(err) = self.apply_scene_target(target, had_pending, "layer removal", true) {
            if !Self::wm_error_deferrable(&err) {
                self.set_last_error(format!("layer removal rejected: {err:?}"));
            }
        }
    }

    fn is_layer_key(&self, key: SurfaceKey) -> bool {
        let by_record = self
            .surfaces
            .get(&key)
            .is_some_and(|surface| self.layer_records.contains_key(&surface.id()));
        by_record
            || self.layer_stack.contains(key)
            || self
                .pending_target
                .as_ref()
                .is_some_and(|pending| pending.layers.contains(key))
    }

    fn on_layer_commit(
        &mut self,
        surface: &wl_surface::WlSurface,
        key: SurfaceKey,
        buffer: Option<BufferAssignment>,
        callbacks: Vec<wl_callback::WlCallback>,
    ) {
        let surface_id = surface.id();
        let Some((
            layer_surface,
            pending_state,
            applied_state,
            old_initial,
            old_serial,
            old_acked,
            mapped_before,
            initial_layer,
        )) = self.layer_records.get(&surface_id).map(|record| {
            (
                record.layer_surface.clone(),
                record.pending,
                record.applied,
                record.initial_configure_sent,
                record.serial,
                record.acked_serial,
                record.mapped,
                record.initial_layer,
            )
        })
        else {
            Self::release_buffer_assignment(buffer);
            self.complete_callbacks_now(callbacks);
            return;
        };
        let geometry = match compute_geometry(&pending_state, OUTPUT_WIDTH, OUTPUT_HEIGHT) {
            Ok(geometry) => geometry,
            Err(err) => {
                layer_surface.post_error(Self::layer_protocol_error(err), err.to_string());
                Self::release_buffer_assignment(buffer);
                self.complete_callbacks_now(callbacks);
                return;
            }
        };
        // Normative initial-mapping/configure handshake: the initial commit
        // must be bufferless; a buffer may only be committed after the latest
        // configure has been acknowledged.
        match &buffer {
            Some(BufferAssignment::NewBuffer(_)) => {
                if !old_initial {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "buffer committed before initial configure",
                    );
                    Self::release_buffer_assignment(buffer);
                    self.complete_callbacks_now(callbacks);
                    return;
                }
                if old_serial == 0 || old_acked != Some(old_serial) {
                    layer_surface.post_error(
                        zwlr_layer_surface_v1::Error::InvalidSurfaceState,
                        "buffer committed before configure ack",
                    );
                    Self::release_buffer_assignment(buffer);
                    self.complete_callbacks_now(callbacks);
                    return;
                }
            }
            Some(BufferAssignment::Removed) => {
                // Attaching a null buffer is a bufferless commit. It only
                // unmaps a surface that was actually mapped; before the first
                // configure (or while unmapped) it is a state-only commit,
                // which is how GTK/gtk-layer-shell performs its initial commit.
            }
            None => {}
        }
        let unmapping = matches!(buffer, Some(BufferAssignment::Removed)) && mapped_before;
        // Create the authority-owned snapshot before mutating protocol or
        // scene state so snapshot rejection is atomic.
        let mut new_snapshot: Option<(SnapshotId, u32, u32, PixelFormat)> = None;
        if let Some(BufferAssignment::NewBuffer(buffer)) = &buffer {
            let live_bytes = self.live_snapshot_bytes();
            let budget = self.config.snapshot_budget_bytes;
            let result = self.create_snapshot(buffer, live_bytes, budget);
            buffer.release();
            match result {
                Ok(entry) => {
                    let snapshot_id = SnapshotId(self.next_snapshot_id);
                    self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
                    let width = entry.width;
                    let height = entry.height;
                    let format = entry.format;
                    self.snapshots.insert(snapshot_id, entry);
                    new_snapshot = Some((snapshot_id, width, height, format));
                }
                Err(reason) => {
                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                    if reason == "aggregate snapshot budget exceeded" {
                        self.record_journal(JournalEvent::SnapshotBudgetRefused {
                            live_bytes,
                            budget_bytes: budget,
                        });
                    } else {
                        self.record_journal(JournalEvent::SnapshotRejected {
                            reason: snapshot_reject_reason(&reason),
                        });
                    }
                    self.set_last_error(format!("snapshot rejected: {reason}"));
                    self.complete_callbacks_now(callbacks);
                    return;
                }
            }
        }
        if unmapping {
            // Null buffer unmaps the layer surface and resets it to its
            // post-get_layer_surface state while preserving protocol identity
            // and serial/acked watermark monotonicity.
            if let Some(record) = self.layer_records.get_mut(&surface_id) {
                record.applied = LayerState {
                    layer: initial_layer,
                    ..LayerState::default()
                };
                record.pending = record.applied;
                record.initial_configure_sent = false;
                record.configured = false;
                record.configured_size = None;
                record.mapped = false;
            }
            self.layer_state_transaction(
                key,
                LayerState {
                    layer: initial_layer,
                    ..LayerState::default()
                },
                false,
                true,
            );
            self.complete_callbacks_now(callbacks);
            return;
        }
        let state_changed = !old_initial || pending_state != applied_state;
        let geometry_changed = match compute_geometry(&applied_state, OUTPUT_WIDTH, OUTPUT_HEIGHT) {
            Ok(old) => old != geometry,
            Err(_) => true,
        };
        let new_serial = if state_changed || !old_initial {
            let mut serial = old_serial.wrapping_add(1);
            if serial == 0 {
                serial = 1;
            }
            Some(serial)
        } else {
            None
        };
        if let Some(record) = self.layer_records.get_mut(&surface_id) {
            record.applied = pending_state;
            record.initial_configure_sent = true;
            if let Some(serial) = new_serial {
                record.serial = serial;
                record.configured_size = Some((geometry.width, geometry.height));
            }
            if new_snapshot.is_some() {
                record.mapped = true;
            }
        }
        if let Some(serial) = new_serial {
            layer_surface.configure(serial, geometry.width, geometry.height);
        }
        match new_snapshot {
            Some((snapshot_id, width, height, format)) => {
                let generation = self
                    .generations
                    .entry(key)
                    .and_modify(|g| *g = g.saturating_add(1))
                    .or_insert(1);
                let generation = *generation;
                let layer = Layer {
                    surface: key,
                    snapshot: snapshot_id,
                    generation,
                    width,
                    height,
                    x: geometry.x,
                    y: geometry.y,
                    tile_width: geometry.width,
                    tile_height: geometry.height,
                    format,
                };
                self.layer_commit_transaction(key, layer, pending_state, key.connection, callbacks);
            }
            None => {
                // State-only commit (initial bufferless configure, or a later
                // geometry/struts/interactivity update). Update the registry
                // and, when mapped, recompose the layer geometry in place.
                let mapped = self
                    .layer_records
                    .get(&surface_id)
                    .is_some_and(|record| record.mapped);
                if mapped || geometry_changed || old_initial {
                    self.layer_state_transaction(key, pending_state, mapped, false);
                }
                self.complete_callbacks_now(callbacks);
            }
        }
    }

    pub(crate) fn on_commit(&mut self, surface: &wl_surface::WlSurface) {
        let Some(key) = self.surface_keys.get(&surface.id()).copied() else {
            return;
        };
        self.committed_surfaces.insert(key);
        let (buffer, callbacks) = with_states(surface, |states| {
            let mut attrs = states.cached_state.get::<SurfaceAttributes>();
            let current = attrs.current();
            let buffer = current.buffer.take();
            let callbacks = std::mem::take(&mut current.frame_callbacks);
            let _ = std::mem::take(&mut current.damage);
            (buffer, callbacks)
        });
        if self.layer_records.contains_key(&surface.id()) {
            self.on_layer_commit(surface, key, buffer, callbacks);
            return;
        }
        if self.lock_surface_records.contains_key(&surface.id()) {
            self.on_lock_surface_commit(surface, key, buffer, callbacks);
            return;
        }
        let has_buffer = matches!(buffer, Some(BufferAssignment::NewBuffer(_)));
        if let Some((initial_configure_sent, configured, xdg_surface)) =
            self.xdg_records.get(&surface.id()).map(|record| {
                (
                    record.initial_configure_sent,
                    record.configured,
                    record.xdg_surface.clone(),
                )
            })
        {
            if has_buffer && !initial_configure_sent {
                // The initial commit must carry no buffer; a buffer attached
                // before the initial configure is an unconfigured surface.
                xdg_surface.post_error(
                    xdg_surface::Error::UnconfiguredBuffer,
                    "buffer committed before initial configure",
                );
                return;
            }
            if has_buffer && !configured {
                // A buffer may not be committed until the initial configure has
                // been acknowledged (xdg_surface.ack_configure).
                xdg_surface.post_error(
                    xdg_surface::Error::UnconfiguredBuffer,
                    "buffer committed before configure ack",
                );
                return;
            }
        }
        self.ensure_initial_configure(surface);
        let connection = key.connection;
        // Only mapped xdg_toplevel surfaces enter the committed scene. Other
        // client-visible roles (cursor surfaces, subsurfaces, roleless
        // surfaces) are not composited in this minimal subset: release the
        // buffer and complete callbacks immediately so a real client such as a
        // terminal is never blocked, but do not present them as top-level
        // scene layers. Subsurface semantics remain unsupported.
        if !self.xdg_records.contains_key(&surface.id()) {
            match buffer {
                Some(BufferAssignment::NewBuffer(buffer)) => {
                    buffer.release();
                    self.complete_callbacks_now(callbacks);
                }
                Some(BufferAssignment::Removed) => {
                    // Roleless/cursor surfaces never enter the scene; a null
                    // buffer only completes callbacks and preserves the
                    // wl_surface identity until the client destroys it.
                    self.complete_callbacks_now(callbacks);
                }
                None => self.complete_callbacks_now(callbacks),
            }
            return;
        }
        let Some(assignment) = buffer else {
            self.complete_callbacks_now(callbacks);
            return;
        };
        match assignment {
            BufferAssignment::Removed => {
                self.complete_callbacks_now(callbacks);
                self.unmap_surface_key(key);
            }
            BufferAssignment::NewBuffer(buffer) => {
                let live_bytes = self.live_snapshot_bytes();
                let budget = self.config.snapshot_budget_bytes;
                let snapshot_result = self.create_snapshot(&buffer, live_bytes, budget);
                // Authority owns an immutable copy now; client buffer is free.
                buffer.release();
                match snapshot_result {
                    Ok(entry) => {
                        let snapshot_id = SnapshotId(self.next_snapshot_id);
                        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
                        let generation = self
                            .generations
                            .entry(key)
                            .and_modify(|g| *g = g.saturating_add(1))
                            .or_insert(1);
                        let generation = *generation;
                        let width = entry.width;
                        let height = entry.height;
                        let format = entry.format;
                        let mut layer = Layer {
                            surface: key,
                            snapshot: snapshot_id,
                            generation,
                            width,
                            height,
                            x: 0,
                            y: 0,
                            tile_width: width,
                            tile_height: height,
                            format,
                        };
                        self.snapshots.insert(snapshot_id, entry);
                        if self.core.lock_active() && self.lock_phase != SessionLockPhase::Unlocked
                        {
                            // Ordinary client commits while locked retain state
                            // without presentation; callbacks complete now so
                            // invisible clients cannot drive repaint loops.
                            if self.config.wm_enabled {
                                let was_new = !self.wm.contains(key);
                                let mut candidate = self.wm.clone();
                                if was_new
                                    && !candidate.map_window(key, OUTPUT_WIDTH, OUTPUT_HEIGHT)
                                {
                                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                                    self.record_journal(JournalEvent::CommitRejected {
                                        reason: state_error_code(&StateError::LayerLimit),
                                    });
                                    self.set_last_error("commit rejected: LayerLimit");
                                    self.complete_callbacks_now(callbacks);
                                    self.release_snapshot(snapshot_id);
                                    return;
                                }
                                let area = self.usable_area_for(&self.layer_stack);
                                let tile = candidate.tile_for_area(key, area);
                                match tile {
                                    Some(tile) if !tile.is_empty() => {
                                        layer.x = tile.x;
                                        layer.y = tile.y;
                                        layer.tile_width = tile.width;
                                        layer.tile_height = tile.height;
                                    }
                                    _ => {
                                        layer.tile_width = width.max(1);
                                        layer.tile_height = height.max(1);
                                    }
                                }
                                match self.core.reduce(Event::RetainCommit { layer }) {
                                    Ok(effects) => {
                                        self.wm = candidate;
                                        self.hidden_commits = self.hidden_commits.saturating_add(1);
                                        self.bump_state_generation();
                                        self.apply_effects(effects, 0);
                                        self.complete_callbacks_now(callbacks);
                                        self.wm_sync_input();
                                    }
                                    Err(err) => {
                                        self.rejected_commits =
                                            self.rejected_commits.saturating_add(1);
                                        self.record_journal(JournalEvent::CommitRejected {
                                            reason: state_error_code(&err),
                                        });
                                        self.set_last_error(format!("commit rejected: {err:?}"));
                                        self.complete_callbacks_now(callbacks);
                                        self.release_snapshot(snapshot_id);
                                    }
                                }
                            } else {
                                match self.core.reduce(Event::RetainCommit { layer }) {
                                    Ok(effects) => {
                                        self.hidden_commits = self.hidden_commits.saturating_add(1);
                                        self.bump_state_generation();
                                        self.apply_effects(effects, 0);
                                        self.complete_callbacks_now(callbacks);
                                        self.update_input_after_commit(surface, key, &layer);
                                        self.sync_layer_input();
                                    }
                                    Err(err) => {
                                        self.rejected_commits =
                                            self.rejected_commits.saturating_add(1);
                                        self.record_journal(JournalEvent::CommitRejected {
                                            reason: state_error_code(&err),
                                        });
                                        self.set_last_error(format!("commit rejected: {err:?}"));
                                        self.complete_callbacks_now(callbacks);
                                        self.release_snapshot(snapshot_id);
                                    }
                                }
                            }
                            return;
                        }
                        if self.config.wm_enabled {
                            // Resolve a previously deferred WM target first; if it
                            // still cannot be admitted this client commit is
                            // rejected atomically without advancing WM, input,
                            // configures, scene or worker obligations.
                            if self.pending_target.is_some() {
                                let _ = self.wm_retry_pending();
                            }
                            if self.pending_target.is_some() {
                                self.rejected_commits = self.rejected_commits.saturating_add(1);
                                self.record_journal(JournalEvent::CommitRejected {
                                    reason: state_error_code(&StateError::InFlightFull),
                                });
                                self.set_last_error(
                                    "commit rejected: wm transaction pending under backpressure",
                                );
                                self.complete_callbacks_now(callbacks);
                                self.release_snapshot(snapshot_id);
                                return;
                            }
                            let was_new = !self.wm.contains(key);
                            let mut candidate = self.wm.clone();
                            if was_new && !candidate.map_window(key, OUTPUT_WIDTH, OUTPUT_HEIGHT) {
                                self.rejected_commits = self.rejected_commits.saturating_add(1);
                                self.record_journal(JournalEvent::CommitRejected {
                                    reason: state_error_code(&StateError::LayerLimit),
                                });
                                self.set_last_error("commit rejected: LayerLimit");
                                self.complete_callbacks_now(callbacks);
                                self.release_snapshot(snapshot_id);
                                return;
                            }
                            let area = self.usable_area_for(&self.layer_stack);
                            let tile = candidate.tile_for_area(key, area);
                            match tile {
                                Some(tile) if !tile.is_empty() => {
                                    layer.x = tile.x;
                                    layer.y = tile.y;
                                    layer.tile_width = tile.width;
                                    layer.tile_height = tile.height;
                                }
                                _ => {
                                    layer.tile_width = width.max(1);
                                    layer.tile_height = height.max(1);
                                }
                            }
                            let visible = candidate.is_visible(key)
                                && tile.is_some_and(|tile| !tile.is_empty());
                            let desired = self.wm_visible_layers_for(&candidate, Some(layer));
                            let before_generation = self.core.scene_generation;
                            let before_coalesced = self.core.scene_coalesced;
                            let result = self.core.reduce(Event::WmTransaction {
                                commit: Some(layer),
                                remove: Vec::new(),
                                visible: desired,
                                callback_pending: visible,
                            });
                            match result {
                                Ok(effects) => {
                                    self.wm = candidate;
                                    self.pending_target = None;
                                    self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                                    if !visible {
                                        self.hidden_commits = self.hidden_commits.saturating_add(1);
                                    }
                                    if let Some(seq) = effects.iter().find_map(|e| match e {
                                        Effect::Committed { seq } => Some(*seq),
                                        _ => None,
                                    }) {
                                        if !callbacks.is_empty() {
                                            self.callbacks.insert(seq, (connection, callbacks));
                                        }
                                    } else {
                                        // Hidden-workspace commits retain their
                                        // snapshot but are not presented; permit
                                        // client progress without blocking.
                                        self.complete_callbacks_now(callbacks);
                                    }
                                    if self.core.scene_generation != before_generation
                                        || self.core.scene_coalesced > before_coalesced
                                    {
                                        self.bump_state_generation();
                                        self.wm_note_scene_journal(
                                            WmSceneOutcome::Accepted,
                                            before_generation,
                                            before_coalesced,
                                        );
                                    }
                                    self.apply_effects(effects, 0);
                                    if visible || was_new {
                                        self.wm_sync_input();
                                        self.wm_sync_configures();
                                    }
                                    return;
                                }
                                Err(err) => {
                                    // The core changed nothing; keep the accepted
                                    // WM target and input routing unchanged.
                                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                                    self.record_journal(JournalEvent::CommitRejected {
                                        reason: state_error_code(&err),
                                    });
                                    self.set_last_error(format!("commit rejected: {err:?}"));
                                    self.complete_callbacks_now(callbacks);
                                    self.release_snapshot(snapshot_id);
                                    return;
                                }
                            }
                        }
                        if self.layer_stack.mapped_count() > 0 || self.pending_target.is_some() {
                            // Layer surfaces present in unmanaged mode: keep the
                            // explicit layer/regular stacking order in one
                            // complete-scene atomic transaction.
                            if self.pending_target.is_some() {
                                let _ = self.wm_retry_pending();
                            }
                            if self.pending_target.is_some() {
                                self.rejected_commits = self.rejected_commits.saturating_add(1);
                                self.record_journal(JournalEvent::CommitRejected {
                                    reason: state_error_code(&StateError::InFlightFull),
                                });
                                self.set_last_error(
                                    "commit rejected: pending scene transaction under backpressure",
                                );
                                self.complete_callbacks_now(callbacks);
                                self.release_snapshot(snapshot_id);
                                return;
                            }
                            let desired = self.visible_layers_for(
                                &self.wm,
                                &self.layer_stack,
                                Some(layer),
                                &BTreeSet::new(),
                            );
                            let before_generation = self.core.scene_generation;
                            let before_coalesced = self.core.scene_coalesced;
                            let result = self.core.reduce(Event::WmTransaction {
                                commit: Some(layer),
                                remove: Vec::new(),
                                visible: desired,
                                callback_pending: true,
                            });
                            match result {
                                Ok(effects) => {
                                    self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                                    if let Some(seq) = effects.iter().find_map(|e| match e {
                                        Effect::Committed { seq } => Some(*seq),
                                        _ => None,
                                    }) {
                                        if !callbacks.is_empty() {
                                            self.callbacks.insert(seq, (connection, callbacks));
                                        }
                                    } else {
                                        self.complete_callbacks_now(callbacks);
                                    }
                                    if self.core.scene_generation != before_generation
                                        || self.core.scene_coalesced > before_coalesced
                                    {
                                        self.bump_state_generation();
                                        self.wm_note_scene_journal(
                                            WmSceneOutcome::Accepted,
                                            before_generation,
                                            before_coalesced,
                                        );
                                    }
                                    self.apply_effects(effects, 0);
                                    self.update_input_after_commit(surface, key, &layer);
                                    self.sync_layer_input();
                                    return;
                                }
                                Err(err) => {
                                    self.rejected_commits = self.rejected_commits.saturating_add(1);
                                    self.record_journal(JournalEvent::CommitRejected {
                                        reason: state_error_code(&err),
                                    });
                                    self.set_last_error(format!("commit rejected: {err:?}"));
                                    self.complete_callbacks_now(callbacks);
                                    self.release_snapshot(snapshot_id);
                                    return;
                                }
                            }
                        }
                        let effects_result = self.core.reduce(Event::Commit { layer });
                        match effects_result {
                            Ok(effects) => {
                                self.bump_state_generation();
                                let has_committed = effects
                                    .iter()
                                    .any(|e| matches!(e, Effect::Committed { .. }));
                                if has_committed {
                                    if callbacks.is_empty() {
                                        // no callbacks to track
                                    } else {
                                        if let Some(seq) = effects.iter().find_map(|e| match e {
                                            Effect::Committed { seq } => Some(*seq),
                                            _ => None,
                                        }) {
                                            self.callbacks.insert(seq, (connection, callbacks));
                                        }
                                    }
                                } else {
                                    self.complete_callbacks_now(callbacks);
                                }
                                self.apply_effects(effects, 0);
                                if has_committed {
                                    self.update_input_after_commit(surface, key, &layer);
                                }
                                // The snapshot might never have been referenced
                                // if the commit was accepted but not presented
                                // (for example in Degraded state); it is still
                                // held by the scene in that case.
                            }
                            Err(err) => {
                                self.rejected_commits = self.rejected_commits.saturating_add(1);
                                self.record_journal(JournalEvent::CommitRejected {
                                    reason: state_error_code(&err),
                                });
                                self.set_last_error(format!("commit rejected: {err:?}"));
                                self.complete_callbacks_now(callbacks);
                                self.release_snapshot(snapshot_id);
                            }
                        }
                    }
                    Err(reason) => {
                        self.rejected_commits = self.rejected_commits.saturating_add(1);
                        if reason == "aggregate snapshot budget exceeded" {
                            self.record_journal(JournalEvent::SnapshotBudgetRefused {
                                live_bytes,
                                budget_bytes: budget,
                            });
                        } else {
                            self.record_journal(JournalEvent::SnapshotRejected {
                                reason: snapshot_reject_reason(&reason),
                            });
                        }
                        self.set_last_error(format!("snapshot rejected: {reason}"));
                        self.complete_callbacks_now(callbacks);
                    }
                }
            }
        }
    }

    fn complete_callbacks_now(&mut self, callbacks: Vec<wl_callback::WlCallback>) {
        if callbacks.is_empty() {
            return;
        }
        let now = self.now_ms();
        for callback in callbacks {
            callback.done(now);
        }
    }

    fn live_snapshot_bytes(&self) -> u64 {
        self.snapshots
            .values()
            .fold(0u64, |acc, entry| acc.saturating_add(entry.byte_len()))
    }

    fn create_snapshot(
        &mut self,
        buffer: &wl_buffer::WlBuffer,
        live_bytes: u64,
        budget_bytes: u64,
    ) -> Result<SnapshotEntry, String> {
        enum CopiedSnapshot {
            Memory(Vec<u8>),
            Mapped(File),
            Copy(Vec<u8>),
            Arena {
                offset: usize,
                alloc_len: usize,
                len: usize,
            },
        }
        self.flush_arena_retire();
        let snapshots_in_memory = self.config.in_process_presenter;
        let transport = self.config.snapshot_transport;
        let copied = with_buffer_contents(
            buffer,
            |ptr, len, data| -> Result<(CopiedSnapshot, u32, u32, PixelFormat), &'static str> {
                let format = match data.format {
                    wl_shm::Format::Argb8888 => PixelFormat::Argb8888,
                    wl_shm::Format::Xrgb8888 => PixelFormat::Xrgb8888,
                    _ => return Err("unsupported format"),
                };
                if data.width <= 0 || data.height <= 0 {
                    return Err("nonpositive dimension");
                }
                let width = data.width as u32;
                let height = data.height as u32;
                if width > MAX_SURFACE_DIM || height > MAX_SURFACE_DIM {
                    return Err("dimension over limit");
                }
                let row = width.checked_mul(4).ok_or("row overflow")?;
                let stride = u32::try_from(data.stride).map_err(|_| "negative stride")?;
                if stride < row {
                    return Err("stride smaller than row");
                }
                let offset = usize::try_from(data.offset).map_err(|_| "negative offset")?;
                let total = (stride as usize)
                    .checked_mul(height as usize)
                    .ok_or("size overflow")?;
                let end = offset.checked_add(total).ok_or("offset overflow")?;
                if end > len {
                    return Err("buffer exceeds pool");
                }
                let snap_len = (row as usize)
                    .checked_mul(height as usize)
                    .ok_or("snapshot overflow")?;
                if snap_len > crate::core::MAX_SNAPSHOT_BYTES {
                    return Err("snapshot over limit");
                }
                // Aggregate budget is enforced before allocating or copying
                // the snapshot bytes. New bytes are counted in addition to all
                // currently live snapshots (conservative; no release credit).
                if live_bytes.saturating_add(snap_len as u64) > budget_bytes {
                    return Err("aggregate snapshot budget exceeded");
                }
                let copied = if snapshots_in_memory {
                    let mut snap = vec![0u8; snap_len];
                    // SAFETY: `ptr` is valid for `len` bytes for the duration of
                    // this closure (Smithay contract) and the source bounds were
                    // checked above; `snap` is a distinct allocation of snap_len
                    // bytes; volatile accesses allow concurrent client mutation.
                    unsafe {
                        copy_rows_volatile(
                            ptr,
                            snap.as_mut_ptr(),
                            offset,
                            stride as usize,
                            row as usize,
                            height as usize,
                        );
                    }
                    CopiedSnapshot::Memory(snap)
                } else if transport == SnapshotTransport::Arena {
                    let Some(arena) = self.arena.as_mut() else {
                        return Err("snapshot arena missing");
                    };
                    let Some((slot_offset, alloc_len)) = arena.alloc_slot(snap_len) else {
                        return Err("snapshot arena exhausted");
                    };
                    // SAFETY: `ptr` is valid for `len` bytes for the duration of
                    // this closure (Smithay contract); source bounds were
                    // checked above; the destination slot was just allocated
                    // and is not published while being written.
                    if let Err(reason) = unsafe {
                        arena.copy_rows_volatile(
                            slot_offset,
                            ptr,
                            offset,
                            stride as usize,
                            row as usize,
                            height as usize,
                        )
                    } {
                        arena.free_slot(slot_offset, alloc_len);
                        return Err(reason);
                    }
                    CopiedSnapshot::Arena {
                        offset: slot_offset,
                        alloc_len,
                        len: snap_len,
                    }
                } else if transport == SnapshotTransport::Mapped {
                    CopiedSnapshot::Mapped(build_sealed_snapshot(
                        ptr,
                        offset,
                        stride as usize,
                        row as usize,
                        height as usize,
                        snap_len,
                    )?)
                } else {
                    let mut snap = vec![0u8; snap_len];
                    // SAFETY: same validated bounds as above; distinct Vec.
                    unsafe {
                        copy_rows_volatile(
                            ptr,
                            snap.as_mut_ptr(),
                            offset,
                            stride as usize,
                            row as usize,
                            height as usize,
                        );
                    }
                    CopiedSnapshot::Copy(snap)
                };
                Ok((copied, width, height, format))
            },
        );
        let (copied, width, height, format) = match copied {
            Ok(Ok(v)) => v,
            Ok(Err(reason)) => return Err(reason.to_string()),
            Err(e) => return Err(format!("shm access: {e}")),
        };
        let storage = match copied {
            CopiedSnapshot::Memory(pixels) => SnapshotStorage::Memory(pixels),
            CopiedSnapshot::Mapped(file) => SnapshotStorage::Sealed(file),
            CopiedSnapshot::Copy(pixels) => {
                let fd = memfd_create(
                    "pikes-snapshot",
                    MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
                )
                .map_err(|e| format!("snapshot memfd: {e}"))?;
                ftruncate(&fd, pixels.len() as u64)
                    .map_err(|e| format!("snapshot truncate: {e}"))?;
                let file = File::from(fd);
                file.write_all_at(&pixels, 0)
                    .map_err(|e| format!("snapshot write: {e}"))?;
                fcntl_add_seals(
                    &file,
                    SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
                )
                .map_err(|e| format!("snapshot seal: {e}"))?;
                SnapshotStorage::Sealed(file)
            }
            CopiedSnapshot::Arena {
                offset,
                alloc_len,
                len,
            } => SnapshotStorage::Arena {
                offset,
                alloc_len,
                len,
            },
        };
        let byte_len = u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(4);
        self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(byte_len);
        self.snapshots_created = self.snapshots_created.saturating_add(1);
        Ok(SnapshotEntry {
            storage,
            width,
            height,
            format,
            sent_epochs: BTreeSet::new(),
        })
    }

    fn start_in_process_presenter(&mut self) {
        let epoch = self.core.epoch;
        self.dispatch_event(Event::WorkerReady { epoch }, 0);
    }

    /// Benchmark-only in-process composition from authority memory snapshots.
    /// Mirrors the worker's ordered layer model, unchanged-layer reuse, damage/
    /// occlusion decisions, output publication and `PresentedStats` counters,
    /// without memfd creation, descriptor transfer or worker IPC.
    fn render_scene_in_process(&mut self, epoch: WorkerEpoch, op: InProcessRenderOp) -> bool {
        let mut composer = std::mem::take(&mut self.in_process_composer);
        let old_metas: Vec<LayerMeta> = self.in_process_layers.clone();
        let ordered: Vec<Layer> = match &op {
            InProcessRenderOp::Hello(layers) | InProcessRenderOp::Scene(layers) => layers.clone(),
            InProcessRenderOp::Present(_) | InProcessRenderOp::Remove(_) => {
                self.core.visible_layers_ordered()
            }
        };
        let new_metas: Vec<LayerMeta> = ordered
            .iter()
            .enumerate()
            .map(|(index, layer)| layer_meta_of(layer, index as u32))
            .collect();
        let mut stats = PresentedStats::skipped(0);
        let mut missing: Option<SnapshotId> = None;
        let mut ok = false;
        let mut publish = true;
        {
            let mut views: Vec<LayerView<'_>> = Vec::with_capacity(ordered.len());
            for (index, layer) in ordered.iter().enumerate() {
                let Some(entry) = self.snapshots.get(&layer.snapshot) else {
                    missing = Some(layer.snapshot);
                    break;
                };
                let Some(px) = entry.memory() else {
                    missing = Some(layer.snapshot);
                    break;
                };
                views.push(LayerView {
                    meta: layer_meta_of(layer, index as u32),
                    pixels: px,
                });
            }
            if missing.is_none() {
                ok = true;
                match &op {
                    InProcessRenderOp::Hello(_) => {
                        composer.invalidate();
                        ok = composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &views);
                        let reused = in_process_reused_layers(&old_metas, &new_metas);
                        stats = PresentedStats::full();
                        stats.reused_layers = reused;
                    }
                    InProcessRenderOp::Scene(_) => {
                        let reused = in_process_reused_layers(&old_metas, &new_metas);
                        let old_order: Vec<SurfaceKey> =
                            old_metas.iter().map(|meta| meta.surface).collect();
                        let new_order: Vec<SurfaceKey> =
                            new_metas.iter().map(|meta| meta.surface).collect();
                        if !composer.initialized || old_order != new_order {
                            ok = composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &views);
                            stats = PresentedStats::full();
                            stats.reused_layers = reused;
                        } else {
                            let mut damage = Rect::EMPTY;
                            for old in &old_metas {
                                let same = new_metas
                                    .iter()
                                    .find(|layer| layer.surface == old.surface)
                                    .is_some_and(|layer| in_process_meta_eq(old, layer));
                                if !same {
                                    damage = damage.union(layer_rect(old));
                                }
                            }
                            for layer in &new_metas {
                                let same = old_metas
                                    .iter()
                                    .find(|old| old.surface == layer.surface)
                                    .is_some_and(|old| in_process_meta_eq(old, layer));
                                if !same {
                                    damage = damage.union(layer_rect(layer));
                                }
                            }
                            let damage = damage.clip_to(OUTPUT_WIDTH, OUTPUT_HEIGHT);
                            if damage.is_empty() {
                                publish = false;
                                stats = PresentedStats::skipped(reused);
                            } else {
                                let visible = {
                                    let mut max_changed_new: Option<usize> = None;
                                    for (index, layer) in new_metas.iter().enumerate() {
                                        let same = old_metas
                                            .iter()
                                            .find(|old| old.surface == layer.surface)
                                            .is_some_and(|old| in_process_meta_eq(old, layer));
                                        if !same {
                                            max_changed_new = Some(
                                                max_changed_new.map_or(index, |m| m.max(index)),
                                            );
                                        }
                                    }
                                    let mut max_removed_old: Option<usize> = None;
                                    for (index, old) in old_metas.iter().enumerate() {
                                        if !new_metas
                                            .iter()
                                            .any(|layer| layer.surface == old.surface)
                                        {
                                            max_removed_old = Some(
                                                max_removed_old.map_or(index, |m| m.max(index)),
                                            );
                                        }
                                    }
                                    let higher_start = match (max_changed_new, max_removed_old) {
                                        (Some(changed), Some(removed)) => {
                                            (changed + 1).max(removed)
                                        }
                                        (Some(changed), None) => changed + 1,
                                        (None, Some(removed)) => removed,
                                        (None, None) => views.len(),
                                    }
                                    .min(views.len());
                                    !covered_by_opaque_layer(&views[higher_start..], damage)
                                };
                                if !visible {
                                    publish = false;
                                    stats = PresentedStats::skipped(reused);
                                } else {
                                    ok = composer.damage(
                                        OUTPUT_WIDTH,
                                        OUTPUT_HEIGHT,
                                        &views,
                                        damage,
                                    );
                                    publish = ok;
                                    stats = PresentedStats::damage(
                                        reused,
                                        in_process_rect_area(damage, OUTPUT_WIDTH, OUTPUT_HEIGHT),
                                    );
                                }
                            }
                        }
                    }
                    InProcessRenderOp::Present(layer) => {
                        let old_index = old_metas
                            .iter()
                            .position(|meta| meta.surface == layer.surface);
                        let old_meta = old_index.map(|index| old_metas[index]);
                        let new_index = new_metas
                            .iter()
                            .position(|meta| meta.surface == layer.surface);
                        let new_meta = new_index.map(|index| new_metas[index]);
                        let reused = u32::from(
                            old_meta
                                .zip(new_meta)
                                .is_some_and(|(old, new)| in_process_meta_eq(&old, &new)),
                        );
                        let order_changed = old_index
                            .zip(new_index)
                            .is_some_and(|(old, new)| old != new);
                        if !composer.initialized || order_changed {
                            ok = composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &views);
                            stats = PresentedStats::full();
                            stats.reused_layers = reused;
                        } else if reused == 1 {
                            publish = false;
                            stats = PresentedStats::skipped(reused);
                        } else {
                            let old_rect = old_meta
                                .map(|meta| layer_rect(&meta))
                                .unwrap_or(Rect::EMPTY);
                            let new_rect = new_meta
                                .map(|meta| layer_rect(&meta))
                                .unwrap_or(Rect::EMPTY);
                            let damage = old_rect
                                .union(new_rect)
                                .clip_to(OUTPUT_WIDTH, OUTPUT_HEIGHT);
                            if damage.is_empty() {
                                publish = false;
                                stats = PresentedStats::skipped(reused);
                            } else {
                                let visible = match new_index {
                                    Some(index) => {
                                        !covered_by_opaque_layer(&views[index + 1..], damage)
                                    }
                                    None => true,
                                };
                                if !visible {
                                    publish = false;
                                    stats = PresentedStats::skipped(reused);
                                } else {
                                    ok = composer.damage(
                                        OUTPUT_WIDTH,
                                        OUTPUT_HEIGHT,
                                        &views,
                                        damage,
                                    );
                                    publish = ok;
                                    stats = PresentedStats::damage(
                                        reused,
                                        in_process_rect_area(damage, OUTPUT_WIDTH, OUTPUT_HEIGHT),
                                    );
                                }
                            }
                        }
                    }
                    InProcessRenderOp::Remove(surface) => {
                        let old_index = old_metas.iter().position(|meta| meta.surface == *surface);
                        if !composer.initialized {
                            ok = composer.full(OUTPUT_WIDTH, OUTPUT_HEIGHT, &views);
                            stats = PresentedStats::full();
                        } else if let Some(old_meta) = old_index.map(|index| old_metas[index]) {
                            let damage = layer_rect(&old_meta).clip_to(OUTPUT_WIDTH, OUTPUT_HEIGHT);
                            if damage.is_empty() {
                                publish = false;
                                stats = PresentedStats::skipped(0);
                            } else {
                                let higher_start = old_index.unwrap_or(0).min(views.len());
                                let visible =
                                    !covered_by_opaque_layer(&views[higher_start..], damage);
                                if visible {
                                    ok = composer.damage(
                                        OUTPUT_WIDTH,
                                        OUTPUT_HEIGHT,
                                        &views,
                                        damage,
                                    );
                                    publish = ok;
                                    stats = PresentedStats::damage(
                                        0,
                                        in_process_rect_area(damage, OUTPUT_WIDTH, OUTPUT_HEIGHT),
                                    );
                                } else {
                                    publish = false;
                                    stats = PresentedStats::skipped(0);
                                }
                            }
                        } else {
                            publish = false;
                            stats = PresentedStats::skipped(0);
                        }
                    }
                }
            }
        }
        self.in_process_composer = composer;
        if missing.is_some() || !ok {
            self.in_process_composer.invalidate();
            self.set_last_error(format!(
                "in-process snapshot missing or not memory-backed: {missing:?}"
            ));
            return false;
        }
        if publish {
            let Some(frame_seq) = self.in_process_frame_seq.checked_add(1) else {
                self.set_last_error("in-process frame sequence exhausted");
                return false;
            };
            let header = OutputHeader {
                version: OUTPUT_VERSION,
                format: OUTPUT_FORMAT_XRGB8888,
                width: OUTPUT_WIDTH,
                height: OUTPUT_HEIGHT,
                epoch: epoch.0,
                seq: frame_seq,
                pid: std::process::id(),
            };
            if let Err(e) = self.output_writer.write_frame(
                &self.output_file,
                &header,
                &self.in_process_composer.buffer,
            ) {
                self.in_process_composer.invalidate();
                self.set_last_error(format!("in-process write_frame: {e}"));
                return false;
            }
            self.in_process_frame_seq = frame_seq;
        }
        self.in_process_layers = new_metas;
        self.record_worker_stats(stats);
        true
    }

    fn worker_busy(&self) -> bool {
        match self.core.phase {
            WorkerPhase::Starting => self.worker.child.is_some(),
            WorkerPhase::Recovering => {
                if self.worker.pending_spawn.is_some() {
                    false
                } else if self.core.restore_in_progress() {
                    true
                } else {
                    self.worker.child.is_some()
                }
            }
            WorkerPhase::Running => self.core.in_flight_len() > 0,
            WorkerPhase::Degraded => false,
        }
    }

    fn update_outstanding(&mut self, now: Instant) {
        if self.worker_busy() {
            if self.worker.outstanding_since.is_none() {
                self.worker.outstanding_since = Some(now);
                self.worker.last_progress = now;
            }
        } else {
            self.worker.outstanding_since = None;
        }
    }

    fn next_timeout(&mut self, now: Instant) -> Option<Duration> {
        let mut best: Option<Instant> = None;
        let mut consider = |deadline: Instant| {
            best = Some(match best {
                Some(b) => b.min(deadline),
                None => deadline,
            });
        };
        if let Some((_epoch, deadline)) = self.worker.pending_spawn {
            consider(deadline);
        }
        if self.worker.outstanding_since.is_some() {
            let deadline =
                self.worker.last_progress + Duration::from_millis(self.config.worker_stall_ms);
            consider(deadline);
        }
        for retired in &self.worker.retired {
            if retired.child.is_some() && !retired.sigkill_sent {
                consider(retired.deadline);
            } else {
                // Non-blocking reap poll timer (bounded wakeups only while a
                // quarantined worker remains unreaped).
                consider(now + RETIRED_POLL_INTERVAL);
            }
        }
        for conn in &self.control_pending {
            consider(conn.deadline);
        }
        if let Some(source) = self.input_source.as_ref() {
            if !source.hello_done {
                consider(source.accepted_at + INPUT_HANDSHAKE_TIMEOUT);
            }
        }
        best.map(|b| b.saturating_duration_since(now))
    }

    /// Close up to `MAX_CONTROL_REAPS_PER_ITERATION` control connections whose
    /// monotonic idle/lifetime deadline has elapsed, freeing their slots without
    /// blocking the event loop. Remaining expired connections are handled on
    /// subsequent zero-timeout iterations.
    fn reap_expired_control(&mut self, now: Instant) {
        if !self.control_pending.iter().any(|conn| now >= conn.deadline) {
            return;
        }
        let mut reaped = 0usize;
        let mut keep = Vec::with_capacity(self.control_pending.len());
        for conn in self.control_pending.drain(..) {
            if reaped < MAX_CONTROL_REAPS_PER_ITERATION && now >= conn.deadline {
                reaped += 1;
            } else {
                keep.push(conn);
            }
        }
        self.control_reaped = self.control_reaped.saturating_add(reaped as u64);
        self.control_pending = keep;
    }

    fn process_timers(&mut self, now: Instant) {
        self.reap_expired_control(now);
        self.expire_input_source_handshake(now);
        if let Some((epoch, deadline)) = self.worker.pending_spawn {
            if now >= deadline {
                self.worker.pending_spawn = None;
                if self.core.epoch.0 == epoch && self.core.phase == WorkerPhase::Recovering {
                    let epoch = WorkerEpoch(epoch);
                    if let Err(msg) = self.spawn_worker(epoch) {
                        self.set_last_error(msg);
                        self.record_journal_at(
                            epoch.0,
                            JournalEvent::WorkerSpawnFailed {
                                reason: failure_code(FailureReason::SpawnFailed),
                            },
                        );
                        self.handle_worker_failure(epoch, FailureReason::SpawnFailed, 0);
                    }
                }
            }
        }
        if self.worker.outstanding_since.is_some() {
            let deadline =
                self.worker.last_progress + Duration::from_millis(self.config.worker_stall_ms);
            if now >= deadline {
                self.handle_worker_failure(self.core.epoch, FailureReason::Stall, 0);
            }
        }
        let hold = self.quarantine_hold_active();
        let mut remove_indices = Vec::new();
        for (i, retired) in self.worker.retired.iter_mut().enumerate() {
            if let Some(child) = retired.child.as_mut() {
                if !hold {
                    if let Ok(Some(_)) = child.try_wait() {
                        retired.child = None;
                    }
                }
            }
            let done = retired.ipc.is_none() && retired.child.is_none();
            if !done && !retired.sigkill_sent && now >= retired.deadline {
                if let Some(child) = retired.child.as_mut() {
                    let _ = child.kill();
                }
                retired.sigkill_sent = true;
            }
            if done {
                remove_indices.push(i);
            }
        }
        if !remove_indices.is_empty() {
            self.reader_epochs_dirty = true;
        }
        for i in remove_indices.into_iter().rev() {
            self.worker.retired.remove(i);
        }
        self.flush_arena_retire();
        self.retry_quarantine_spawn();
    }

    /// Accept pending control connections without blocking, bounded to
    /// `MAX_CONTROL_ACCEPTS_PER_ITERATION` per event-loop iteration so sustained
    /// connection churn cannot monopolize an iteration. Excess connections
    /// beyond the bounded pending list are accepted and dropped (EOF) so the
    /// listener backlog cannot spin the loop.
    fn handle_control(&mut self, now: Instant) {
        for _ in 0..MAX_CONTROL_ACCEPTS_PER_ITERATION {
            match self.ctl_listener.accept() {
                Ok((stream, _addr)) => {
                    if let Err(e) = stream.set_nonblocking(true) {
                        self.set_last_error(format!("ctl nonblocking: {e}"));
                        continue;
                    }
                    if self.control_pending.len() >= MAX_CONTROL_CONNECTIONS {
                        // Bounded queue: drop excess connections; they see EOF.
                        continue;
                    }
                    self.control_accepted = self.control_accepted.saturating_add(1);
                    let peer = socket_peercred(&stream).ok().map(|cred| {
                        let pid = cred.pid.as_raw_pid();
                        let uid = cred.uid.as_raw();
                        ControlPeer {
                            pid,
                            uid,
                            trusted_locker: self.peer_is_trusted_locker(pid, uid),
                        }
                    });
                    self.control_pending
                        .push(ControlConnection::new(stream, peer, now));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    self.set_last_error(format!("ctl accept: {e}"));
                    break;
                }
            }
        }
    }

    /// Incrementally read one bounded command line per control connection and
    /// write its bounded response. Each event-loop iteration services at most
    /// `MAX_CONTROL_SERVICE_CONNECTIONS_PER_ITERATION` connections (round-robin,
    /// so no slot starves), at most `MAX_CONTROL_READ_CALLS_PER_CONNECTION` read
    /// calls per connection and at most `MAX_CONTROL_WRITE_BYTES_PER_ITERATION`
    /// response bytes in aggregate; leftover work resumes on the next iteration.
    /// Nonblocking reads/writes, the bounded pending list and per-connection
    /// monotonic deadlines guarantee a slow/stalled reader or connection churn
    /// cannot stall the authority input, presentation or protocol paths.
    fn service_control(&mut self, now: Instant) {
        if self.control_pending.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.control_pending);
        let total = pending.len();
        let mut keep = Vec::with_capacity(total);
        let mut deferred = Vec::new();
        let mut serviced = 0usize;
        let mut write_budget = MAX_CONTROL_WRITE_BYTES_PER_ITERATION;
        for (index, mut conn) in pending.into_iter().enumerate() {
            self.control_in_service = keep.len() + deferred.len() + (total - index - 1);
            if now >= conn.deadline {
                // Reaping is budgeted in `reap_expired_control`; leave expired
                // connections for `process_timers` without doing work here.
                deferred.push(conn);
                continue;
            }
            if serviced >= MAX_CONTROL_SERVICE_CONNECTIONS_PER_ITERATION
                || (conn.responded && write_budget == 0)
            {
                deferred.push(conn);
                continue;
            }
            serviced += 1;
            let mut done = false;
            if !conn.responded {
                let mut command: Option<String> = None;
                let mut too_long = false;
                for _ in 0..MAX_CONTROL_READ_CALLS_PER_CONNECTION {
                    match conn.stream.read(&mut conn.read_buf[conn.read_len..]) {
                        Ok(0) => {
                            if conn.read_len > 0 {
                                let text = String::from_utf8_lossy(&conn.read_buf[..conn.read_len]);
                                command = Some(text.trim().to_string());
                            } else {
                                done = true;
                            }
                            break;
                        }
                        Ok(n) => {
                            conn.read_len += n;
                            conn.note_progress(now);
                            let has_newline = conn.read_buf[..conn.read_len].contains(&b'\n');
                            if has_newline || conn.read_len == conn.read_buf.len() {
                                if has_newline {
                                    let text =
                                        String::from_utf8_lossy(&conn.read_buf[..conn.read_len]);
                                    command = Some(text.trim().to_string());
                                } else {
                                    too_long = true;
                                }
                                break;
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            done = true;
                            break;
                        }
                    }
                }
                if too_long {
                    conn.response = b"err control line too long\n".to_vec();
                    conn.responded = true;
                } else if let Some(command) = command {
                    let response = self.execute_control(&command, conn.peer);
                    conn.response = if response.len() > MAX_CONTROL_RESPONSE_BYTES {
                        b"err response too large\n".to_vec()
                    } else {
                        response.into_bytes()
                    };
                    conn.responded = true;
                }
            }
            if !done && conn.responded && write_budget > 0 {
                loop {
                    if conn.response_offset >= conn.response.len() {
                        done = true;
                        break;
                    }
                    if write_budget == 0 {
                        break;
                    }
                    let end = (conn.response_offset + write_budget).min(conn.response.len());
                    match conn.stream.write(&conn.response[conn.response_offset..end]) {
                        Ok(0) => {
                            done = true;
                            break;
                        }
                        Ok(n) => {
                            conn.response_offset += n;
                            write_budget -= n;
                            conn.note_progress(now);
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(_) => {
                            done = true;
                            break;
                        }
                    }
                }
            }
            if !done {
                keep.push(conn);
            }
        }
        self.control_in_service = 0;
        // Connections not serviced this iteration go first on the next one so
        // one busy or idle slot cannot starve the others.
        deferred.extend(keep);
        self.control_pending = deferred;
    }

    /// Drop an input source that has not completed the bounded `hello`
    /// handshake within `INPUT_HANDSHAKE_TIMEOUT` without blocking the loop.
    fn expire_input_source_handshake(&mut self, now: Instant) {
        let expired = self.input_source.as_ref().is_some_and(|source| {
            !source.hello_done && now.duration_since(source.accepted_at) >= INPUT_HANDSHAKE_TIMEOUT
        });
        if expired {
            self.reject_input_source("input source handshake timeout");
        }
    }

    /// Release every physically held key/button/modifier through the normal
    /// focused protocol path and clear the physical sets. Used when an input
    /// source disconnects/replaces/is rejected so no phantom held input leaks
    /// (D34); lock state is never changed by this transition.
    fn release_input_source_state(&mut self) {
        let held_keys: Vec<u32> = self.input.keys_down().iter().copied().collect();
        for key in held_keys {
            let _ = self.synthetic_key(key, false);
        }
        let held_buttons: Vec<u32> = self.input.buttons_down().iter().copied().collect();
        for button in held_buttons {
            let _ = self.synthetic_pointer_button(button, false);
        }
        let modifiers = self.input.modifiers();
        if modifiers.depressed != 0
            || modifiers.latched != 0
            || modifiers.locked != 0
            || modifiers.group != 0
        {
            let _ = self.synthetic_modifiers(0, 0, 0, 0);
        }
    }

    fn drop_input_source(&mut self, reason: &str) {
        if self.input_source.take().is_some() {
            self.input_source_disconnects = self.input_source_disconnects.saturating_add(1);
            self.release_input_source_state();
            self.record_journal(JournalEvent::InputSource {
                event: InputSourceEventKind::Detached,
                outcome: InputOutcome::Applied,
            });
            let _ = reason;
        }
    }

    fn reject_input_source(&mut self, _reason: &str) {
        self.input_source_rejected = self.input_source_rejected.saturating_add(1);
        self.record_journal(JournalEvent::InputSource {
            event: InputSourceEventKind::Rejected,
            outcome: InputOutcome::Rejected,
        });
        self.drop_input_source(_reason);
    }

    /// Accept at most `MAX_INPUT_ACCEPTS_PER_ITERATION` same-uid input-source
    /// connections without blocking. A valid new connection atomically replaces
    /// any existing source after releasing that source's held input state.
    fn handle_input_source_accept(&mut self, now: Instant) {
        let Some(listener) = self.input_source_listener.take() else {
            return;
        };
        for _ in 0..MAX_INPUT_ACCEPTS_PER_ITERATION {
            match listener.accept() {
                Ok((stream, _addr)) => {
                    let peer_ok = socket_peercred(&stream)
                        .map(|cred| cred.uid.as_raw() == geteuid().as_raw())
                        .unwrap_or(false);
                    if !peer_ok {
                        self.input_source_rejected = self.input_source_rejected.saturating_add(1);
                        self.record_journal(JournalEvent::InputSource {
                            event: InputSourceEventKind::Rejected,
                            outcome: InputOutcome::Rejected,
                        });
                        drop(stream);
                        continue;
                    }
                    if let Err(_e) = stream.set_nonblocking(true) {
                        self.input_source_rejected = self.input_source_rejected.saturating_add(1);
                        drop(stream);
                        continue;
                    }
                    self.drop_input_source("replaced by new input source");
                    self.input_source_accepted = self.input_source_accepted.saturating_add(1);
                    self.input_source = Some(InputSourceConnection::new(stream, now));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        self.input_source_listener = Some(listener);
    }

    /// Apply one bounded normalized input-source line. Protocol errors reject
    /// and drop the source fail-closed; capability violations reject too.
    fn handle_input_source_line(&mut self, line: &[u8]) {
        if line.len() > MAX_INPUT_LINE_BYTES {
            self.reject_input_source("input line too long");
            return;
        }
        if line.iter().any(|b| {
            !(b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b' ' | b'\t' | b'\r' | b'=' | b',' | b'_' | b'-' | b'.' | b'+'
                ))
        }) {
            self.reject_input_source("invalid input line bytes");
            return;
        }
        let Ok(text) = std::str::from_utf8(line) else {
            self.reject_input_source("invalid input line encoding");
            return;
        };
        let trimmed = text.trim_end_matches('\r').trim();
        if trimmed.is_empty() {
            return;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.is_empty() || tokens.len() > 6 {
            self.reject_input_source("invalid input token count");
            return;
        }
        let hello_done = self
            .input_source
            .as_ref()
            .is_some_and(|source| source.hello_done);
        if !hello_done {
            if tokens[0] != "hello" || tokens.len() != 3 {
                self.reject_input_source("input source hello required");
                return;
            }
            let mut caps_keyboard = false;
            let mut caps_pointer = false;
            let mut name: Option<&str> = None;
            for token in &tokens[1..] {
                if let Some(caps) = token.strip_prefix("caps=") {
                    if caps.is_empty() {
                        self.reject_input_source("empty input caps");
                        return;
                    }
                    for cap in caps.split(',') {
                        match cap {
                            "keyboard" if !caps_keyboard => caps_keyboard = true,
                            "pointer" if !caps_pointer => caps_pointer = true,
                            _ => {
                                self.reject_input_source("invalid input caps");
                                return;
                            }
                        }
                    }
                } else if let Some(value) = token.strip_prefix("name=") {
                    if value.is_empty()
                        || value.len() > MAX_INPUT_NAME_LEN
                        || !value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
                    {
                        self.reject_input_source("invalid input source name");
                        return;
                    }
                    name = Some(value);
                } else {
                    self.reject_input_source("unknown input hello field");
                    return;
                }
            }
            if (!caps_keyboard && !caps_pointer) || name.is_none() {
                self.reject_input_source("incomplete input hello");
                return;
            }
            if let Some(source) = self.input_source.as_mut() {
                source.hello_done = true;
                source.caps_keyboard = caps_keyboard;
                source.caps_pointer = caps_pointer;
                source.name = name.unwrap_or("-").to_string();
            }
            self.record_journal(JournalEvent::InputSource {
                event: InputSourceEventKind::Attached,
                outcome: InputOutcome::Applied,
            });
            return;
        }
        let (caps_keyboard, caps_pointer) = match self.input_source.as_ref() {
            Some(source) if source.hello_done => (source.caps_keyboard, source.caps_pointer),
            _ => return,
        };
        let outcome: InputResult = match tokens.as_slice() {
            ["key", code, direction] => {
                if !caps_keyboard {
                    self.reject_input_source("keyboard capability not announced");
                    return;
                }
                let (Some(code), Some(pressed)) = (
                    code.parse::<u32>().ok(),
                    match *direction {
                        "pressed" => Some(true),
                        "released" => Some(false),
                        _ => None,
                    },
                ) else {
                    self.reject_input_source("malformed key event");
                    return;
                };
                match self.synthetic_key(code, pressed) {
                    Ok(result) => result,
                    Err(_) => {
                        self.reject_input_source("key event rejected");
                        return;
                    }
                }
            }
            ["modifiers", depressed, latched, locked, group] => {
                if !caps_keyboard {
                    self.reject_input_source("keyboard capability not announced");
                    return;
                }
                let parsed: Option<Vec<u32>> = [depressed, latched, locked, group]
                    .iter()
                    .map(|v| v.parse::<u32>().ok())
                    .collect();
                let Some(values) = parsed else {
                    self.reject_input_source("malformed modifiers event");
                    return;
                };
                self.synthetic_modifiers(values[0], values[1], values[2], values[3])
            }
            ["pointer-move", x, y] => {
                if !caps_pointer {
                    self.reject_input_source("pointer capability not announced");
                    return;
                }
                let (Some(x), Some(y)) = (x.parse::<i32>().ok(), y.parse::<i32>().ok()) else {
                    self.reject_input_source("malformed pointer move");
                    return;
                };
                match self.synthetic_pointer_move(x, y) {
                    Ok(()) => InputResult::Applied,
                    Err(_) => {
                        self.reject_input_source("pointer move rejected");
                        return;
                    }
                }
            }
            ["pointer-button", button, direction] => {
                if !caps_pointer {
                    self.reject_input_source("pointer capability not announced");
                    return;
                }
                let (Some(button), Some(pressed)) = (
                    button.parse::<u32>().ok(),
                    match *direction {
                        "pressed" => Some(true),
                        "released" => Some(false),
                        _ => None,
                    },
                ) else {
                    self.reject_input_source("malformed pointer button");
                    return;
                };
                match self.synthetic_pointer_button(button, pressed) {
                    Ok(result) => result,
                    Err(_) => {
                        self.reject_input_source("pointer button rejected");
                        return;
                    }
                }
            }
            ["pointer-axis", axis, value] => {
                if !caps_pointer {
                    self.reject_input_source("pointer capability not announced");
                    return;
                }
                let (Some(axis), Some(value)) =
                    (axis.parse::<u32>().ok(), value.parse::<f64>().ok())
                else {
                    self.reject_input_source("malformed pointer axis");
                    return;
                };
                match self.synthetic_pointer_axis(axis, value) {
                    Ok(result) => result,
                    Err(_) => {
                        self.reject_input_source("pointer axis rejected");
                        return;
                    }
                }
            }
            _ => {
                self.reject_input_source("unknown or malformed input event");
                return;
            }
        };
        self.input_source_events = self.input_source_events.saturating_add(1);
        self.record_journal(JournalEvent::InputSource {
            event: InputSourceEventKind::Delivered,
            outcome: input_outcome(outcome),
        });
    }

    /// Incrementally service the active input source: read at most the bounded
    /// per-iteration byte/read/event budget, process complete bounded lines and
    /// drop the source on EOF/protocol violation without touching lock state.
    fn service_input_source(&mut self, _now: Instant) {
        let mut events_left = MAX_INPUT_EVENTS_PER_ITERATION;
        let mut read_calls = 0usize;
        let mut bytes_left = MAX_INPUT_BYTES_PER_ITERATION;
        while events_left > 0 && read_calls <= MAX_INPUT_READ_CALLS_PER_ITERATION {
            let line_pos = match self.input_source.as_ref() {
                Some(source) => source.read_buf[..source.read_len]
                    .iter()
                    .position(|&b| b == b'\n'),
                None => return,
            };
            if let Some(pos) = line_pos {
                let mut copy = [0u8; MAX_INPUT_LINE_BYTES];
                let line_len = pos.min(MAX_INPUT_LINE_BYTES);
                if let Some(source) = self.input_source.as_mut() {
                    copy[..line_len].copy_from_slice(&source.read_buf[..line_len]);
                    let remaining = source.read_len - (pos + 1);
                    source.read_buf.copy_within(pos + 1..source.read_len, 0);
                    source.read_len = remaining;
                }
                self.handle_input_source_line(&copy[..line_len]);
                events_left = events_left.saturating_sub(1);
                continue;
            }
            let (read_len, space_bound) = match self.input_source.as_ref() {
                Some(source) => (
                    source.read_len,
                    MAX_INPUT_LINE_BYTES.saturating_sub(source.read_len),
                ),
                None => return,
            };
            if read_len >= MAX_INPUT_LINE_BYTES {
                self.reject_input_source("input line too long");
                return;
            }
            if read_calls >= MAX_INPUT_READ_CALLS_PER_ITERATION || bytes_left == 0 {
                break;
            }
            let space = space_bound.min(bytes_left);
            if space == 0 {
                break;
            }
            read_calls += 1;
            let read_result = match self.input_source.as_mut() {
                Some(source) => {
                    let start = source.read_len;
                    let result = source
                        .stream
                        .read(&mut source.read_buf[start..start + space]);
                    match result {
                        Ok(n) => {
                            source.read_len += n;
                            Ok(n)
                        }
                        Err(e) => Err(e),
                    }
                }
                None => return,
            };
            match read_result {
                Ok(0) => {
                    self.drop_input_source("input source EOF");
                    return;
                }
                Ok(n) => {
                    bytes_left = bytes_left.saturating_sub(n);
                    continue;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    self.drop_input_source("input source read error");
                    return;
                }
            }
        }
    }

    fn input_source_status_name(&self) -> String {
        match self.input_source.as_ref() {
            Some(source) if source.hello_done => source.name.clone(),
            _ => "-".to_string(),
        }
    }

    fn input_source_status_caps(&self) -> String {
        match self.input_source.as_ref() {
            Some(source) if source.hello_done => source.caps_label(),
            _ => "-".to_string(),
        }
    }

    fn layer_layout_status(&self) -> String {
        let mut surfaces: Vec<&crate::core::layer::LayerSurface> =
            self.layer_stack.iter_surfaces().collect();
        surfaces.sort_by_key(|surface| (surface.order, surface.key));
        let mut entries = Vec::new();
        for surface in surfaces {
            let record = self
                .surfaces
                .get(&surface.key)
                .and_then(|wl_surface| self.layer_records.get(&wl_surface.id()));
            let (serial, acked, configured, initial) = match record {
                Some(record) => (
                    record.serial,
                    record
                        .acked_serial
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "-".to_string()),
                    record.configured,
                    record.initial_configure_sent,
                ),
                None => (0, "-".to_string(), false, false),
            };
            let geometry = compute_geometry(&surface.state, OUTPUT_WIDTH, OUTPUT_HEIGHT);
            let (x, y, w, h) = match geometry {
                Ok(rect) => (rect.x, rect.y, rect.width, rect.height),
                Err(_) => (0, 0, 0, 0),
            };
            let state = surface.state;
            entries.push(format!(
                "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
                surface.key.connection.0,
                surface.key.surface,
                surface.order,
                state.layer.as_u32(),
                state.anchor.bits(),
                state.width,
                state.height,
                state.exclusive_zone,
                state.margin.top,
                state.margin.right,
                state.margin.bottom,
                state.margin.left,
                state.keyboard_interactivity.as_u32(),
                x,
                y,
                w,
                h,
                u8::from(surface.mapped),
                u8::from(initial),
                u8::from(configured),
                serial,
                acked,
                surface.namespace.len()
            ));
        }
        let mut text = entries.join(";");
        if text.len() > MAX_WM_STATUS_BYTES {
            let mut cut = MAX_WM_STATUS_BYTES;
            while cut > 0 && !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        if text.is_empty() {
            "-".to_string()
        } else {
            text
        }
    }

    fn status_text(&self) -> String {
        let mut out = String::new();
        let phase = match self.core.phase {
            WorkerPhase::Starting => "starting",
            WorkerPhase::Running => "running",
            WorkerPhase::Recovering => "recovering",
            WorkerPhase::Degraded => "degraded",
        };
        out.push_str(&format!("phase={phase}\n"));
        out.push_str(&format!(
            "presenter={}\n",
            if self.config.in_process_presenter {
                "in-process"
            } else {
                "worker"
            }
        ));
        out.push_str(&format!(
            "worker_presenter={}\n",
            self.presenter.current().label()
        ));
        out.push_str(&format!(
            "presenter_preferred={}\n",
            self.presenter.preferred().label()
        ));
        out.push_str(&format!(
            "presenter_transitions={}\n",
            self.presenter.transitions()
        ));
        out.push_str(&format!(
            "presenter_failures={}\n",
            self.presenter.preferred_failures()
        ));
        out.push_str(&format!(
            "fallback_threshold={FALLBACK_MAX_CONSECUTIVE_FAILURES}\n"
        ));
        out.push_str(&format!(
            "fallback_used={}\n",
            u8::from(self.presenter.fallback_used())
        ));
        out.push_str(&format!(
            "fallback_reason={}\n",
            self.presenter
                .fallback_reason()
                .map(FallbackReason::label)
                .unwrap_or("-")
        ));
        out.push_str(&format!(
            "fallback_epoch={}\n",
            self.presenter.fallback_epoch().unwrap_or(0)
        ));
        out.push_str(&format!("fallback_spawns={}\n", self.fallback_spawns));
        out.push_str(&format!(
            "test_presenter_fail={}\n",
            self.worker
                .test_presenter_fail
                .map(|fail| fail.label())
                .unwrap_or_else(|| "-".to_string())
        ));
        out.push_str(&format!("epoch={}\n", self.core.epoch.0));
        out.push_str(&format!(
            "worker_pid={}\n",
            self.worker.worker_pid.unwrap_or(0)
        ));
        out.push_str(&format!("restarts={}\n", self.core.restart_attempts));
        out.push_str(&format!(
            "consecutive_failures={}\n",
            self.core.consecutive_failures
        ));
        out.push_str(&format!(
            "accepted_connections={}\n",
            self.core.accepted_total
        ));
        out.push_str(&format!("active_connections={}\n", self.core.active.len()));
        let ids: Vec<String> = self.core.active.iter().map(|c| c.0.to_string()).collect();
        out.push_str(&format!("active_connection_ids={}\n", ids.join(",")));
        out.push_str(&format!("commits={}\n", self.core.commits));
        out.push_str(&format!("rejected_commits={}\n", self.rejected_commits));
        out.push_str(&format!("presented_seq={}\n", self.core.presented_seq));
        out.push_str(&format!("stale_rejected={}\n", self.core.stale_rejected));
        out.push_str(&format!(
            "duplicates_ignored={}\n",
            self.core.duplicates_ignored
        ));
        out.push_str(&format!("in_flight={}\n", self.core.in_flight_len()));
        out.push_str(&format!(
            "pending_callbacks={}\n",
            self.core.pending_callbacks()
        ));
        out.push_str(&format!("snapshots={}\n", self.snapshots.len()));
        out.push_str(&format!(
            "snapshot_budget_bytes={}\n",
            self.config.snapshot_budget_bytes
        ));
        out.push_str(&format!(
            "live_snapshot_bytes={}\n",
            self.live_snapshot_bytes()
        ));
        if let Some(arena) = self.arena.as_ref() {
            out.push_str(&format!("arena_bytes={}\n", arena.len()));
            out.push_str(&format!("arena_free_bytes={}\n", arena.free_bytes()));
            out.push_str(&format!("arena_allocations={}\n", arena.allocations()));
            out.push_str(&format!("arena_reuses={}\n", arena.reuses()));
        } else {
            out.push_str(
                "arena_bytes=0\narena_free_bytes=0\narena_allocations=0\narena_reuses=0\n",
            );
        }
        out.push_str(&format!(
            "arena_retiring_slots={}\n",
            self.arena_retire.len()
        ));
        out.push_str(&format!(
            "arena_quarantine_reclaims={}\n",
            self.arena_quarantine_reclaims
        ));
        out.push_str(&format!(
            "arena_direct_reclaims={}\n",
            self.arena_direct_reclaims
        ));
        // Total historical reader-epoch entries retained across live snapshots
        // and retiring arena slots. Pruning keeps this bounded by the current
        // epoch plus live retired/queued epochs across repeated recovery.
        let reader_epoch_entries: usize = self
            .snapshots
            .values()
            .map(|entry| entry.sent_epochs.len())
            .sum::<usize>()
            + self
                .arena_retire
                .iter()
                .map(|record| record.reader_epochs.len())
                .sum::<usize>();
        out.push_str(&format!("reader_epoch_entries={reader_epoch_entries}\n"));
        out.push_str(&format!("output_path={}\n", self.output_path.display()));
        out.push_str(&format!("output_epoch={}\n", self.output_epoch));
        out.push_str(&format!("output_failures={}\n", self.output_failures));
        out.push_str(&format!("workers_spawned={}\n", self.workers_spawned));
        out.push_str(&format!("spawn_refusals={}\n", self.spawn_refusals));
        out.push_str(&format!(
            "worker_full_recomposes={}\n",
            self.worker_full_recomposes
        ));
        out.push_str(&format!(
            "worker_damage_recomposes={}\n",
            self.worker_damage_recomposes
        ));
        out.push_str(&format!(
            "worker_skipped_composes={}\n",
            self.worker_skipped_composes
        ));
        out.push_str(&format!(
            "worker_reused_layers={}\n",
            self.worker_reused_layers
        ));
        out.push_str(&format!(
            "worker_composed_pixels={}\n",
            self.worker_composed_pixels
        ));
        out.push_str(&format!(
            "worker_last_reused_layers={}\n",
            self.worker_last_reused_layers
        ));
        out.push_str(&format!(
            "worker_last_composed_pixels={}\n",
            self.worker_last_composed_pixels
        ));
        out.push_str(&format!(
            "restoring={}\n",
            u8::from(self.core.restore_in_progress())
        ));
        out.push_str(&format!(
            "restore_watermark={}\n",
            self.core.restore_watermark().unwrap_or(0)
        ));
        out.push_str(&format!(
            "pending_restore_commits={}\n",
            self.core.pending_restore_commits()
        ));
        out.push_str(&format!(
            "pending_removes={}\n",
            self.core.pending_removes()
        ));
        out.push_str(&format!(
            "fault_armed={}\n",
            self.worker.pending_fault.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "fault_marker={}\n",
            self.worker
                .current_fault_marker
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "-".to_string())
        ));
        out.push_str(&format!("last_detect_us={}\n", self.last_detect_us));
        out.push_str(&format!("last_recover_us={}\n", self.last_recover_us));
        out.push_str(&format!(
            "last_worker_error={}\n",
            if self.last_worker_error.is_empty() {
                "-"
            } else {
                self.last_worker_error.as_str()
            }
        ));
        out.push_str(&format!("retired_workers={}\n", self.worker.retired.len()));
        out.push_str(&format!("retired_quarantine_cap={MAX_RETIRED_WORKERS}\n"));
        out.push_str(&format!(
            "quarantine_full_refusals={}\n",
            self.quarantine_refusals
        ));
        out.push_str(&format!(
            "quarantine_hold={}\n",
            u8::from(self.quarantine_hold_active())
        ));
        out.push_str(&format!(
            "quarantine_spawn_waiting={}\n",
            self.worker.quarantine_spawn_waiting.unwrap_or(0)
        ));
        out.push_str(&format!("outbound_queued={}\n", self.worker_outbound.len()));
        out.push_str(&format!("outbound_peak={}\n", self.outbound_peak));
        out.push_str(&format!("ipc_messages={}\n", self.ipc_messages));
        out.push_str(&format!("ipc_fds_passed={}\n", self.ipc_fds_passed));
        out.push_str(&format!(
            "snapshot_bytes_copied={}\n",
            self.snapshot_bytes_copied
        ));
        out.push_str(&format!("snapshots_created={}\n", self.snapshots_created));
        let focus_label = |focus: Option<SurfaceKey>| match focus {
            Some(key) => format!("{}:{}", key.connection.0, key.surface),
            None => "-".to_string(),
        };
        out.push_str(&format!(
            "keyboard_focus={}\n",
            focus_label(self.input.keyboard_focus())
        ));
        out.push_str(&format!(
            "pointer_focus={}\n",
            focus_label(self.input.pointer_focus())
        ));
        let (pointer_x, pointer_y) = self.input.pointer_position();
        out.push_str(&format!("pointer_x={pointer_x}\npointer_y={pointer_y}\n"));
        let modifiers = self.input.modifiers();
        out.push_str(&format!(
            "modifiers={}:{}:{}:{}\n",
            modifiers.depressed, modifiers.latched, modifiers.locked, modifiers.group
        ));
        out.push_str(&format!("keys_down={}\n", self.input.keys_down().len()));
        out.push_str(&format!(
            "pointer_buttons={}\n",
            self.input.buttons_down().len()
        ));
        out.push_str(&format!(
            "input_serial_next={}\n",
            self.input.next_serial_preview()
        ));
        out.push_str(&format!("seat_objects={}\n", self.seat_objects));
        out.push_str(&format!("seat_keyboard_objects={}\n", self.keyboards.len()));
        out.push_str(&format!("seat_pointer_objects={}\n", self.pointers.len()));
        out.push_str(&format!(
            "wm_enabled={}\n",
            u8::from(self.config.wm_enabled)
        ));
        out.push_str(&format!("workspace={}\n", self.wm.current_workspace() + 1));
        out.push_str(&format!("workspace_count={WORKSPACE_COUNT}\n"));
        out.push_str(&format!("wm_windows={}\n", self.wm.window_count()));
        out.push_str(&format!("wm_visible={}\n", self.wm.visible_windows().len()));
        out.push_str(&format!("wm_focus={}\n", focus_label(self.wm.focused())));
        out.push_str(&format!("wm_commands={}\n", self.wm_commands));
        out.push_str(&format!("wm_tx_accepted={}\n", self.wm_tx_accepted));
        out.push_str(&format!("wm_tx_deferred={}\n", self.wm_tx_deferred));
        out.push_str(&format!("wm_tx_coalesced={}\n", self.wm_tx_coalesced));
        out.push_str(&format!(
            "wm_tx_pending={}\n",
            u8::from(self.pending_target.is_some())
        ));
        out.push_str(&format!("hidden_commits={}\n", self.hidden_commits));
        out.push_str(&format!(
            "scene_generation={}\n",
            self.core.scene_generation
        ));
        out.push_str(&format!(
            "scene_acked_generation={}\n",
            self.core.scene_acked_generation
        ));
        out.push_str(&format!(
            "scene_pending={}\n",
            u8::from(self.core.scene_pending())
        ));
        out.push_str(&format!("scene_coalesced={}\n", self.core.scene_coalesced));
        out.push_str(&format!(
            "pending_scene_callbacks={}\n",
            self.core.pending_scene_callbacks()
        ));
        out.push_str(&format!("wm_layout={}\n", self.wm_layout_status()));
        out.push_str(&format!("layer_count={}\n", self.layer_records.len()));
        out.push_str(&format!(
            "layer_mapped={}\n",
            self.layer_stack.mapped_count()
        ));
        out.push_str(&format!(
            "layer_configured={}\n",
            self.layer_records
                .values()
                .filter(|record| record.configured)
                .count()
        ));
        let area = self.usable_area_for(&self.layer_stack);
        out.push_str(&format!(
            "usable_area={},{},{},{}\n",
            area.x, area.y, area.width, area.height
        ));
        out.push_str(&format!("layer_layout={}\n", self.layer_layout_status()));
        out.push_str(&format!("lock_phase={}\n", self.lock_phase.label()));
        out.push_str(&format!(
            "locked={}\n",
            u8::from(self.lock_phase != SessionLockPhase::Unlocked)
        ));
        out.push_str(&format!(
            "lock_owner={}\n",
            self.lock_owner_connection
                .map(|connection| connection.0.to_string())
                .unwrap_or_else(|| "-".to_string())
        ));
        out.push_str(&format!(
            "lock_surfaces={}\n",
            self.lock_surface_records.len()
        ));
        let mut lock_surface_keys: Vec<String> = self
            .lock_surface_records
            .values()
            .map(|record| format!("{}:{}", record.connection.0, record.surface_key.surface))
            .collect();
        lock_surface_keys.sort();
        out.push_str(&format!(
            "lock_surface_keys={}\n",
            if lock_surface_keys.is_empty() {
                "-".to_string()
            } else {
                lock_surface_keys.join(",")
            }
        ));
        out.push_str(&format!("lock_outputs={}\n", self.lock_outputs.len()));
        out.push_str(&format!(
            "lock_outputs_secure={}\n",
            self.lock_outputs
                .values()
                .filter(|output| output.committed)
                .count()
        ));
        out.push_str(&format!(
            "lock_content_layers={}\n",
            self.lock_content_order.len()
        ));
        out.push_str(&format!(
            "lock_required_generation={}\n",
            self.lock_required_generation
        ));
        out.push_str(&format!(
            "lock_retain_on_loss={}\n",
            u8::from(self.lock_retain_on_loss)
        ));
        out.push_str(&format!(
            "lock_rejected_requests={}\n",
            self.lock_rejected_requests
        ));
        out.push_str(&format!(
            "lock_rejected_unauthorized={}\n",
            self.lock_rejected_unauthorized
        ));
        out.push_str(&format!(
            "lock_rejected_quarantine={}\n",
            self.lock_rejected_quarantine
        ));
        out.push_str(&format!(
            "trusted_locker_policy={}\n",
            if self.config.trusted_lockers.is_empty() {
                "none"
            } else {
                "configured"
            }
        ));
        out.push_str(&format!(
            "trusted_lockers={}\n",
            self.config.trusted_lockers.len()
        ));
        out.push_str(&format!(
            "lock_takeover_challenges={}\n",
            self.lock_takeover_challenge_count
        ));
        out.push_str(&format!(
            "lock_takeover_authorized={}\n",
            self.lock_takeover_authorized_count
        ));
        out.push_str(&format!(
            "lock_takeover_rejected_auth={}\n",
            self.lock_takeover_rejected_auth
        ));
        out.push_str(&format!("lock_takeovers={}\n", self.lock_takeovers));
        out.push_str(&format!("lock_unlocks={}\n", self.lock_unlocks));
        out.push_str(&format!(
            "lock_surface_commits={}\n",
            self.lock_surface_commits
        ));
        out.push_str(&format!(
            "theme_background={}\n",
            self.theme_background.as_deref().unwrap_or("default")
        ));
        out.push_str(&format!(
            "theme_foreground={}\n",
            self.theme_foreground.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "theme_accent={}\n",
            self.theme_accent.as_deref().unwrap_or("-")
        ));
        out.push_str(&format!(
            "theme_source={}\n",
            if self.theme_background.is_some() {
                "file"
            } else {
                "default"
            }
        ));
        out.push_str(&format!(
            "synthetic_input_events={}\n",
            self.synthetic_input_events
        ));
        out.push_str(&format!(
            "synthetic_input_ignored={}\n",
            self.synthetic_input_ignored
        ));
        out.push_str(&format!(
            "synthetic_input_rejected={}\n",
            self.synthetic_input_rejected
        ));
        out.push_str(&format!(
            "control_pending={}\n",
            self.control_pending.len() + self.control_in_service
        ));
        out.push_str(&format!("control_accepted={}\n", self.control_accepted));
        out.push_str(&format!("control_reaped={}\n", self.control_reaped));
        out.push_str(&format!(
            "input_source_enabled={}\n",
            u8::from(self.config.input_source_enabled)
        ));
        out.push_str(&format!(
            "input_source_connected={}\n",
            u8::from(
                self.input_source
                    .as_ref()
                    .is_some_and(|source| source.hello_done)
            )
        ));
        out.push_str(&format!(
            "input_source_name={}\n",
            self.input_source_status_name()
        ));
        out.push_str(&format!(
            "input_source_caps={}\n",
            self.input_source_status_caps()
        ));
        out.push_str(&format!(
            "input_source_accepted={}\n",
            self.input_source_accepted
        ));
        out.push_str(&format!(
            "input_source_events={}\n",
            self.input_source_events
        ));
        out.push_str(&format!(
            "input_source_rejected={}\n",
            self.input_source_rejected
        ));
        out.push_str(&format!(
            "input_source_disconnects={}\n",
            self.input_source_disconnects
        ));
        out.push_str(&format!("journal_capacity={}\n", self.journal.capacity()));
        out.push_str(&format!(
            "journal_total={}\n",
            self.journal.total_recorded()
        ));
        out.push_str(&format!("journal_stored={}\n", self.journal.len()));
        out.push_str(&format!("journal_dropped={}\n", self.journal.dropped()));
        out
    }

    fn execute_control(&mut self, command: &str, peer: Option<ControlPeer>) -> String {
        let mut parts = command.split_whitespace();
        match parts.next() {
            Some("status") => format!("ok\n{}end\n", self.status_text()),
            Some("omarchy-state") => {
                if parts.next().is_some() {
                    return "err usage: omarchy-state\n".to_string();
                }
                format!("ok\n{}end\n", self.omarchy_state_text())
            }
            Some("omarchy-workspace") => {
                let value = parts.next();
                let extra = parts.next();
                let (Some(value), None) = (value, extra) else {
                    return "err usage: omarchy-workspace N\n".to_string();
                };
                let Ok(workspace) = value.parse::<usize>() else {
                    return "err invalid workspace\n".to_string();
                };
                if workspace == 0 || workspace > WORKSPACE_COUNT {
                    return "err workspace out of range\n".to_string();
                }
                if !self.config.wm_enabled {
                    return "err wm disabled\n".to_string();
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    return "err locked\n".to_string();
                }
                self.wm_handle_command(WmCommand::SwitchWorkspace(workspace - 1));
                format!("ok wm-workspace {workspace}\n")
            }
            Some("omarchy-focus") => {
                let direction = parts.next();
                let extra = parts.next();
                let (Some(direction), None) = (direction, extra) else {
                    return "err usage: omarchy-focus next|prev\n".to_string();
                };
                let command = match direction {
                    "next" => WmCommand::FocusNext,
                    "prev" => WmCommand::FocusPrev,
                    _ => return "err invalid focus direction\n".to_string(),
                };
                if !self.config.wm_enabled {
                    return "err wm disabled\n".to_string();
                }
                if self.core.lock_active() || self.lock_phase != SessionLockPhase::Unlocked {
                    return "err locked\n".to_string();
                }
                self.wm_handle_command(command);
                format!("ok wm-focus {direction}\n")
            }
            Some("journal") => {
                if parts.next().is_some() {
                    return "err usage: journal\n".to_string();
                }
                self.journal_text()
            }
            Some("arm-fault") => {
                let name = parts.next().unwrap_or("");
                if name.is_empty() || name == "none" {
                    self.worker.pending_fault = None;
                    return "ok cleared\n".to_string();
                }
                if !FAULT_NAMES.contains(&name) {
                    return "err unknown fault\n".to_string();
                }
                self.worker.pending_fault = Some(name.to_string());
                format!("ok armed {name}\n")
            }
            Some("arm-output-fault") => {
                let spec = parts.next().unwrap_or("");
                match parse_output_fault_spec(spec) {
                    Ok(fault) => {
                        self.output_fault = Some(fault);
                        format!("ok armed output fault {spec}\n")
                    }
                    Err(e) => format!("err {e}\n"),
                }
            }
            Some("synthetic-key") => {
                let key = parts.next().and_then(|value| value.parse::<u32>().ok());
                let direction = parts.next();
                let pressed = match direction {
                    Some("pressed") => Some(true),
                    Some("released") => Some(false),
                    _ => None,
                };
                let (Some(key), Some(pressed), None) = (key, pressed, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::Key);
                    return "err usage: synthetic-key KEYCODE pressed|released\n".to_string();
                };
                match self.synthetic_key(key, pressed) {
                    Ok(InputResult::Applied) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(InputCommandKind::Key, InputOutcome::Applied);
                        "ok synthetic-key applied\n".to_string()
                    }
                    Ok(InputResult::Consumed) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(InputCommandKind::Key, InputOutcome::Consumed);
                        "ok synthetic-key consumed\n".to_string()
                    }
                    Ok(result) => {
                        self.synthetic_input_ignored =
                            self.synthetic_input_ignored.saturating_add(1);
                        self.note_input_injection(InputCommandKind::Key, input_outcome(result));
                        format!("ok synthetic-key {}\n", input_result_label(result))
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::Key);
                        format!("err {err}\n")
                    }
                }
            }
            Some("synthetic-modifiers") => {
                let values: Option<Vec<u32>> = (0..4)
                    .map(|_| parts.next().and_then(|value| value.parse::<u32>().ok()))
                    .collect();
                let Some(values) = values else {
                    self.note_input_rejected(InputCommandKind::Modifiers);
                    return "err usage: synthetic-modifiers DEPRESSED LATCHED LOCKED GROUP\n"
                        .to_string();
                };
                let result = self.synthetic_modifiers(values[0], values[1], values[2], values[3]);
                if result == InputResult::Applied {
                    self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                    self.note_input_injection(InputCommandKind::Modifiers, InputOutcome::Applied);
                    "ok synthetic-modifiers applied\n".to_string()
                } else {
                    self.synthetic_input_ignored = self.synthetic_input_ignored.saturating_add(1);
                    self.note_input_injection(InputCommandKind::Modifiers, input_outcome(result));
                    format!("ok synthetic-modifiers {}\n", input_result_label(result))
                }
            }
            Some("synthetic-pointer-move") => {
                let x = parts.next().and_then(|value| value.parse::<i32>().ok());
                let y = parts.next().and_then(|value| value.parse::<i32>().ok());
                let (Some(x), Some(y), None) = (x, y, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::PointerMove);
                    return "err usage: synthetic-pointer-move X Y\n".to_string();
                };
                match self.synthetic_pointer_move(x, y) {
                    Ok(()) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerMove,
                            InputOutcome::Applied,
                        );
                        "ok synthetic-pointer-move applied\n".to_string()
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::PointerMove);
                        format!("err {err}\n")
                    }
                }
            }
            Some("synthetic-pointer-button") => {
                let button = parts.next().and_then(|value| value.parse::<u32>().ok());
                let pressed = match parts.next() {
                    Some("pressed") => Some(true),
                    Some("released") => Some(false),
                    _ => None,
                };
                let (Some(button), Some(pressed), None) = (button, pressed, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::PointerButton);
                    return "err usage: synthetic-pointer-button BUTTON pressed|released\n"
                        .to_string();
                };
                match self.synthetic_pointer_button(button, pressed) {
                    Ok(InputResult::Applied) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerButton,
                            InputOutcome::Applied,
                        );
                        "ok synthetic-pointer-button applied\n".to_string()
                    }
                    Ok(result) => {
                        self.synthetic_input_ignored =
                            self.synthetic_input_ignored.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerButton,
                            input_outcome(result),
                        );
                        format!(
                            "ok synthetic-pointer-button {}\n",
                            input_result_label(result)
                        )
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::PointerButton);
                        format!("err {err}\n")
                    }
                }
            }
            Some("synthetic-pointer-axis") => {
                let axis = parts.next().and_then(|value| value.parse::<u32>().ok());
                let value = parts.next().and_then(|value| value.parse::<f64>().ok());
                let (Some(axis), Some(value), None) = (axis, value, parts.next()) else {
                    self.note_input_rejected(InputCommandKind::PointerAxis);
                    return "err usage: synthetic-pointer-axis AXIS VALUE\n".to_string();
                };
                match self.synthetic_pointer_axis(axis, value) {
                    Ok(InputResult::Applied) => {
                        self.synthetic_input_events = self.synthetic_input_events.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerAxis,
                            InputOutcome::Applied,
                        );
                        "ok synthetic-pointer-axis applied\n".to_string()
                    }
                    Ok(result) => {
                        self.synthetic_input_ignored =
                            self.synthetic_input_ignored.saturating_add(1);
                        self.note_input_injection(
                            InputCommandKind::PointerAxis,
                            input_outcome(result),
                        );
                        format!("ok synthetic-pointer-axis {}\n", input_result_label(result))
                    }
                    Err(err) => {
                        self.note_input_rejected(InputCommandKind::PointerAxis);
                        format!("err {err}\n")
                    }
                }
            }
            Some("lock-takeover-challenge") => {
                if parts.next().is_some() {
                    return "err usage: lock-takeover-challenge\n".to_string();
                }
                self.issue_takeover_challenge(peer)
            }
            Some("lock-takeover-authorize") => {
                let nonce = parts.next().and_then(|v| v.parse::<u64>().ok());
                let (Some(nonce), None) = (nonce, parts.next()) else {
                    return "err usage: lock-takeover-authorize NONCE\n".to_string();
                };
                self.authorize_takeover(peer, nonce)
            }
            Some("release-fault") => {
                let result = match &self.worker.current_fault_marker {
                    Some(marker) => {
                        let mut release = marker.as_os_str().to_os_string();
                        release.push(".release");
                        Some(fs::write(PathBuf::from(release), b"go\n"))
                    }
                    None => None,
                };
                match result {
                    Some(Ok(())) => {
                        self.record_journal(JournalEvent::FaultReleased { released: true });
                        "ok released\n".to_string()
                    }
                    Some(Err(e)) => {
                        self.record_journal(JournalEvent::FaultReleased { released: false });
                        format!("err {e}\n")
                    }
                    None => {
                        self.record_journal(JournalEvent::FaultReleased { released: false });
                        "err no fault marker\n".to_string()
                    }
                }
            }
            Some("test-presenter-fail") => {
                let spec = parts.next().unwrap_or("");
                if parts.next().is_some() {
                    return "err usage: test-presenter-fail MODE[:KIND][:COUNT]|none\n".to_string();
                }
                if spec.is_empty() || spec == "none" || spec == "off" {
                    self.worker.test_presenter_fail = None;
                    return "ok test-presenter-fail cleared\n".to_string();
                }
                match TestPresenterFail::parse(spec) {
                    Ok(fail) => {
                        self.worker.test_presenter_fail = Some(fail);
                        format!("ok test-presenter-fail {spec}\n")
                    }
                    Err(e) => format!("err {e}\n"),
                }
            }
            Some("quit") => {
                self.quitting = true;
                "ok bye\n".to_string()
            }
            _ => "err unknown command\n".to_string(),
        }
    }

    fn cleanup(&mut self) {
        self.clear_worker_outbound();
        // Non-blocking shutdown: signal SIGKILL and drop handles without
        // waiting. The authority process is exiting; orphans are reaped by
        // the container/session init and no resource is reused.
        if let Some(mut child) = self.worker.child.take() {
            let _ = child.kill();
        }
        self.worker.ipc = None;
        while let Some(mut entry) = self.worker.retired.pop() {
            if let Some(mut child) = entry.child.take() {
                let _ = child.kill();
            }
            drop(entry.ipc.take());
        }
        let lock_socket_path = self
            .runtime_dir
            .join(format!("{}-lock", self.config.socket_name));
        let _ = fs::remove_file(self.runtime_dir.join("ready"));
        let _ = fs::remove_file(self.runtime_dir.join("ctl.sock"));
        let _ = fs::remove_file(self.runtime_dir.join("input.sock"));
        self.input_source = None;
        let _ = fs::remove_file(self.runtime_dir.join(&self.config.socket_name));
        let _ = fs::remove_file(&lock_socket_path);
        let _ = fs::remove_file(
            self.runtime_dir
                .join(format!("{}.lock", self.config.socket_name)),
        );
        let _ = self.display_handle.flush_clients();
    }
}

/// Copy `height` rows of `row` bytes from client shared memory into a private
/// destination using volatile accesses, because the client may mutate its SHM
/// concurrently and no Rust reference into client memory is permitted.
///
/// # Safety
/// `src` must be valid for reads up to `offset + stride * height` bytes for the
/// duration of the call; `dst` must be valid for writes of `row * height`
/// bytes; the two regions must not overlap and must not contain references that
/// promise immutability.
unsafe fn copy_rows_volatile(
    src: *const u8,
    dst: *mut u8,
    offset: usize,
    stride: usize,
    row: usize,
    height: usize,
) {
    crate::arena::copy_rows_volatile(src.add(offset), dst, stride, row, height);
}

/// Build an immutable authority snapshot directly in a sealed memfd: map the
/// fresh memfd writable, copy client rows into it, unmap, then apply seals.
/// This avoids an intermediate authority `Vec` and a file write.
fn build_sealed_snapshot(
    src: *const u8,
    offset: usize,
    stride: usize,
    row: usize,
    height: usize,
    snap_len: usize,
) -> Result<File, &'static str> {
    let fd = memfd_create(
        "pikes-snapshot",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )
    .map_err(|_| "snapshot memfd failed")?;
    ftruncate(&fd, snap_len as u64).map_err(|_| "snapshot truncate failed")?;
    // SAFETY: fresh memfd has snap_len bytes; mapping is owned by this call.
    let map = unsafe {
        mmap(
            std::ptr::null_mut(),
            snap_len,
            ProtFlags::READ | ProtFlags::WRITE,
            MapFlags::SHARED,
            &fd,
            0,
        )
    }
    .map_err(|_| "snapshot mmap failed")?;
    // SAFETY: validated source bounds; mapping is snap_len bytes; distinct
    // regions; volatile row copy handles concurrent client mutation.
    unsafe {
        copy_rows_volatile(src, map.cast::<u8>(), offset, stride, row, height);
    }
    // F_SEAL_WRITE requires that no writable mapping exists.
    // SAFETY: map is the pointer returned above for snap_len bytes.
    unsafe { munmap(map, snap_len) }.map_err(|_| "snapshot munmap failed")?;
    let file = File::from(fd);
    fcntl_add_seals(
        &file,
        SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
    )
    .map_err(|_| "snapshot seal failed")?;
    Ok(file)
}

fn input_result_label(result: InputResult) -> &'static str {
    match result {
        InputResult::Applied => "applied",
        InputResult::NoFocus => "no-focus",
        InputResult::Duplicate => "duplicate",
        InputResult::Limit => "limit",
        InputResult::Ignored => "ignored",
        InputResult::Consumed => "consumed",
    }
}

fn input_outcome(result: InputResult) -> InputOutcome {
    match result {
        InputResult::Applied => InputOutcome::Applied,
        InputResult::NoFocus => InputOutcome::NoFocus,
        InputResult::Duplicate => InputOutcome::Duplicate,
        InputResult::Limit => InputOutcome::Limit,
        InputResult::Ignored => InputOutcome::Ignored,
        InputResult::Consumed => InputOutcome::Consumed,
    }
}

fn fault_kind(name: &str) -> FaultKind {
    match name {
        "exit_start" => FaultKind::ExitStart,
        "before_ready_pause" => FaultKind::BeforeReadyPause,
        "recv_pause" => FaultKind::RecvPause,
        "after_import_pause" => FaultKind::AfterImportPause,
        "before_completion_pause" => FaultKind::BeforeCompletionPause,
        "restore_pause" => FaultKind::RestorePause,
        "after_completion_pause" => FaultKind::AfterCompletionPause,
        "before_completion_duplicate" => FaultKind::DuplicateCompletion,
        "before_completion_stale_epoch" => FaultKind::StaleEpoch,
        "before_completion_stale_seq" => FaultKind::StaleSeq,
        "before_completion_stale_exit" => FaultKind::StaleExit,
        _ => FaultKind::Unknown,
    }
}

fn snapshot_reject_reason(reason: &str) -> SnapshotRejectReason {
    match reason {
        "unsupported format" => SnapshotRejectReason::UnsupportedFormat,
        "nonpositive dimension" | "dimension over limit" => SnapshotRejectReason::InvalidGeometry,
        "row overflow" | "negative stride" | "stride smaller than row" => {
            SnapshotRejectReason::Stride
        }
        "negative offset" | "size overflow" | "offset overflow" | "buffer exceeds pool" => {
            SnapshotRejectReason::Bounds
        }
        "snapshot overflow" | "snapshot over limit" => SnapshotRejectReason::OverLimit,
        "snapshot arena missing" => SnapshotRejectReason::ArenaMissing,
        "snapshot arena exhausted" => SnapshotRejectReason::ArenaExhausted,
        "snapshot memfd"
        | "snapshot truncate"
        | "snapshot write"
        | "snapshot seal"
        | "snapshot mmap failed"
        | "snapshot munmap failed"
        | "snapshot memfd failed"
        | "snapshot truncate failed"
        | "snapshot seal failed" => SnapshotRejectReason::OutputIo,
        other if other.starts_with("shm access:") => SnapshotRejectReason::ShmAccess,
        _ => SnapshotRejectReason::Other,
    }
}

/// Parse a control-socket output-fault specification. Test-only hook used to
/// arm one deterministic output-establishment failure before a recovery.
fn parse_output_fault_spec(spec: &str) -> Result<OutputFault, String> {
    let mut parts = spec.splitn(2, ':');
    let stage = match parts.next() {
        Some("create") => OutputFaultStage::Create,
        Some("invalidate") => OutputFaultStage::Invalidate,
        Some("publish") => OutputFaultStage::Publish,
        _ => return Err(format!("unknown output fault stage: {spec}")),
    };
    let remaining = match parts.next() {
        None => 1,
        Some("always") => 0,
        Some(raw) => {
            let count: u32 = raw
                .parse()
                .map_err(|_| format!("invalid output fault count: {raw}"))?;
            if count == 0 {
                return Err("output fault count must be positive (use 'always')".to_string());
            }
            count
        }
    };
    Ok(OutputFault { stage, remaining })
}

fn epoch_output_path(runtime_dir: &Path, epoch: u64) -> PathBuf {
    runtime_dir.join(format!("headless-0.epoch-{epoch}.frame"))
}

/// Atomically make `link_path` point at the current epoch's output file.
fn publish_output_symlink(
    runtime_dir: &Path,
    link_path: &Path,
    target: &Path,
    epoch: u64,
) -> Result<(), String> {
    let Some(name) = target.file_name() else {
        return Err("epoch output path has no file name".to_string());
    };
    let tmp = runtime_dir.join(format!(".headless-link-{}-{}", epoch, std::process::id()));
    let _ = fs::remove_file(&tmp);
    std::os::unix::fs::symlink(name, &tmp).map_err(|e| format!("output symlink: {e}"))?;
    if let Err(e) = fs::rename(&tmp, link_path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("publish output link: {e}"));
    }
    Ok(())
}

/// Read a pinned Omarchy `colors.toml` with a strict byte cap and deterministic
/// parsing. Missing, oversized or malformed input returns `None` (default
/// background fallback); no shell evaluation or external command is used.
fn load_theme_colors(path: &Path) -> Option<ThemeColors> {
    let file = File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take((MAX_THEME_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_THEME_BYTES {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    parse_omarchy_colors(text)
}

/// Run the session authority event loop until `quit` or a fatal setup error.
pub fn run_session(mut config: SessionConfig) -> Result<(), String> {
    if config.trusted_lockers.len() > MAX_TRUSTED_LOCKERS {
        return Err(format!(
            "too many --trusted-locker paths: {} > {MAX_TRUSTED_LOCKERS}",
            config.trusted_lockers.len()
        ));
    }
    // Canonicalize configured trusted-locker executable paths once; an
    // unresolved path stays as-is (canonicalization failure -> never matches
    // /proc/<pid>/exe, fail-closed).
    config.trusted_lockers = config
        .trusted_lockers
        .iter()
        .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
        .collect();
    let mut theme_background = None;
    let mut theme_foreground = None;
    let mut theme_accent = None;
    if let Some(path) = config.theme_path.clone() {
        if let Some(colors) = load_theme_colors(&path) {
            let background = rgb_to_xrgb_bytes(colors.background);
            config.background = background;
            theme_background = Some(xrgb_bytes_to_hex(background));
            theme_foreground = Some(xrgb_bytes_to_hex(rgb_to_xrgb_bytes(colors.foreground)));
            theme_accent = Some(xrgb_bytes_to_hex(rgb_to_xrgb_bytes(colors.accent)));
        }
    }
    fs::create_dir_all(&config.runtime_dir).map_err(|e| format!("create runtime dir: {e}"))?;
    fs::set_permissions(&config.runtime_dir, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("chmod runtime dir: {e}"))?;

    let output_path = config.runtime_dir.join("headless-0.frame");
    let initial_output_epoch = 1u64;
    let epoch_path = epoch_output_path(&config.runtime_dir, initial_output_epoch);
    let output_file = create_output_file(&epoch_path, OUTPUT_WIDTH, OUTPUT_HEIGHT)
        .map_err(|e| format!("create output: {e}"))?;
    invalidate_output(
        &output_file,
        initial_output_epoch,
        OUTPUT_WIDTH,
        OUTPUT_HEIGHT,
    )
    .map_err(|e| format!("initialize output epoch: {e}"))?;
    let output_writer = FrameWriterState::new(&output_file, OUTPUT_WIDTH, OUTPUT_HEIGHT)
        .map_err(|e| format!("output writer state: {e}"))?;
    publish_output_symlink(
        &config.runtime_dir,
        &output_path,
        &epoch_path,
        initial_output_epoch,
    )?;

    let wayland_path = config.runtime_dir.join(&config.socket_name);
    let _ = fs::remove_file(&wayland_path);
    let listener = ListeningSocket::bind_absolute(wayland_path)
        .map_err(|e| format!("bind wayland socket: {e}"))?;

    // Private trusted-locker channel: separate socket with restrictive
    // permissions (runtime dir is 0700). Connections here are only eligible for
    // session-lock authorization when their peer executable also matches the
    // configured trusted-locker allowlist and same-uid policy (fail-closed).
    let lock_socket_path = config
        .runtime_dir
        .join(format!("{}-lock", config.socket_name));
    let _ = fs::remove_file(&lock_socket_path);
    let trusted_listener = ListeningSocket::bind_absolute(lock_socket_path.clone())
        .map_err(|e| format!("bind trusted-locker socket: {e}"))?;
    let _ = fs::set_permissions(&lock_socket_path, fs::Permissions::from_mode(0o600));

    let ctl_path = config.runtime_dir.join("ctl.sock");
    let _ = fs::remove_file(&ctl_path);
    let ctl_listener = UnixListener::bind(&ctl_path).map_err(|e| format!("bind ctl: {e}"))?;
    ctl_listener
        .set_nonblocking(true)
        .map_err(|e| format!("ctl nonblocking: {e}"))?;

    // Optional private input-source IPC: same runtime directory (0700) and a
    // 0600 socket; same-uid peer credentials are verified at accept time. No
    // device node is ever opened by the authority.
    let input_source_listener = if config.input_source_enabled {
        let input_path = config.runtime_dir.join("input.sock");
        let _ = fs::remove_file(&input_path);
        let listener =
            UnixListener::bind(&input_path).map_err(|e| format!("bind input source: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("input source nonblocking: {e}"))?;
        let _ = fs::set_permissions(&input_path, fs::Permissions::from_mode(0o600));
        Some(listener)
    } else {
        None
    };

    let mut display = Display::<SessionState>::new().map_err(|e| format!("display: {e}"))?;
    let dh = display.handle();
    let arena = if config.snapshot_transport == SnapshotTransport::Arena {
        let capacity = arena_capacity(config.snapshot_budget_bytes);
        Some(AuthorityArena::create(capacity).map_err(|e| format!("create snapshot arena: {e}"))?)
    } else {
        None
    };
    let compositor_state = CompositorState::new::<SessionState>(&dh);
    let shm_state = ShmState::new::<SessionState>(&dh, []);
    let _xdg_wm_base_global = dh.create_global::<SessionState, XdgWmBase, ()>(1, ());
    wayland::create_seat_global(&dh);
    wayland::create_data_device_manager_global(&dh);
    wayland::create_layer_shell_global(&dh);
    wayland::create_session_lock_global(&dh);
    let output_manager_state = OutputManagerState::new_with_xdg_output::<SessionState>(&dh);

    let output = Output::new(
        "HEADLESS-1".to_string(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Pikes".to_string(),
            model: "Software Headless".to_string(),
        },
    );
    let _ = output.create_global::<SessionState>(&dh);
    let mode = OutputMode {
        size: (OUTPUT_WIDTH as i32, OUTPUT_HEIGHT as i32).into(),
        refresh: 60_000,
    };
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);

    let now = Instant::now();
    let mut state = SessionState {
        core: SessionCore::new(WorkerEpoch(1)),
        compositor_state,
        shm_state,
        output_manager_state,
        output,
        display_handle: dh,
        runtime_dir: config.runtime_dir.clone(),
        output_path: output_path.clone(),
        epoch_output_path: epoch_path,
        output_epoch: initial_output_epoch,
        output_file,
        output_writer,
        output_fault: config.output_fault,
        arena,
        arena_retire: Vec::new(),
        arena_quarantine_reclaims: 0,
        arena_direct_reclaims: 0,
        reader_epochs_dirty: false,
        config: config.clone(),
        snapshots: BTreeMap::new(),
        next_snapshot_id: 1,
        in_process_frame_seq: 0,
        in_process_composer: FrameComposer::with_background(config.background),
        in_process_layers: Vec::new(),
        surfaces: BTreeMap::new(),
        surface_keys: std::collections::HashMap::new(),
        generations: BTreeMap::new(),
        xdg_records: std::collections::HashMap::new(),
        layer_records: std::collections::HashMap::new(),
        lock_phase: SessionLockPhase::Unlocked,
        lock_owner_connection: None,
        lock_owner_object: None,
        lock_owner: None,
        lock_surface_records: std::collections::HashMap::new(),
        lock_outputs: BTreeMap::new(),
        lock_content_order: Vec::new(),
        lock_required_generation: 0,
        lock_retain_on_loss: false,
        lock_lost_owner_connection: None,
        lock_takeover_nonce_next: 1,
        lock_takeover_challenges: Vec::new(),
        lock_takeover_authorizations: Vec::new(),
        secure_blank_layer: None,
        pre_lock_wm_focus: None,
        lock_rejected_requests: 0,
        lock_rejected_unauthorized: 0,
        lock_rejected_quarantine: 0,
        lock_takeover_challenge_count: 0,
        lock_takeover_authorized_count: 0,
        lock_takeover_rejected_auth: 0,
        lock_takeovers: 0,
        quarantine_refusals: 0,
        lock_unlocks: 0,
        lock_surface_commits: 0,
        committed_surfaces: BTreeSet::new(),
        input: InputState::new(),
        layer_stack: LayerRegistry::new(),
        wm: Wm::new(),
        pending_target: None,
        theme_background,
        theme_foreground,
        theme_accent,
        wm_commands: 0,
        wm_tx_accepted: 0,
        wm_tx_deferred: 0,
        wm_tx_coalesced: 0,
        wm_retry_active: false,
        hidden_commits: 0,
        keyboards: Vec::new(),
        pointers: Vec::new(),
        seat_objects: 0,
        synthetic_input_events: 0,
        synthetic_input_ignored: 0,
        synthetic_input_rejected: 0,
        callbacks: BTreeMap::new(),
        clients: Arc::new(ClientRegistry::new()),
        next_surface_id: 1,
        started: now,
        worker: {
            let mut worker = WorkerRuntime::new(now);
            worker.test_presenter_fail = config.test_presenter_fail;
            worker
        },
        presenter: PresenterFallback::new(config.presenter_mode),
        fallback_spawns: 0,
        ctl_listener,
        control_pending: Vec::new(),
        control_in_service: 0,
        control_accepted: 0,
        control_reaped: 0,
        input_source_listener,
        input_source: None,
        input_source_accepted: 0,
        input_source_events: 0,
        input_source_rejected: 0,
        input_source_disconnects: 0,
        journal: Journal::new(),
        state_generation: 0,
        quitting: false,
        rejected_commits: 0,
        last_worker_error: String::new(),
        last_detect_us: 0,
        last_recover_us: 0,
        detect_at: None,
        recovering_from_failure: false,
        ipc_messages: 0,
        ipc_fds_passed: 0,
        worker_send_buf: Vec::new(),
        worker_recv_buf: Vec::new(),
        retired_recv_buf: Vec::new(),
        worker_outbound: VecDeque::new(),
        outbound_peak: 0,
        snapshot_bytes_copied: 0,
        snapshots_created: 0,
        output_failures: 0,
        workers_spawned: 0,
        spawn_refusals: 0,
        worker_full_recomposes: 0,
        worker_damage_recomposes: 0,
        worker_skipped_composes: 0,
        worker_reused_layers: 0,
        worker_composed_pixels: 0,
        worker_last_reused_layers: 0,
        worker_last_composed_pixels: 0,
    };

    // Initial worker attempt or benchmark-only in-process presenter.
    let initial_epoch = state.core.epoch;
    if state.config.in_process_presenter {
        state.start_in_process_presenter();
    } else if let Err(msg) = state.spawn_worker(initial_epoch) {
        state.set_last_error(msg);
        state.record_journal_at(
            initial_epoch.0,
            JournalEvent::WorkerSpawnFailed {
                reason: failure_code(FailureReason::SpawnFailed),
            },
        );
        state.handle_worker_failure(initial_epoch, FailureReason::SpawnFailed, 0);
    }

    fs::write(
        config.runtime_dir.join("ready"),
        format!("pid={}\n", std::process::id()),
    )
    .map_err(|e| format!("write ready marker: {e}"))?;

    let loop_result: Result<(), String> = (|| {
        while !state.quitting {
            state.drain_worker_outbound();
            let now = Instant::now();
            state.process_timers(now);
            state.update_outstanding(now);

            let timeout = state.next_timeout(now);
            let timeout_ts = timeout.and_then(|d| Timespec::try_from(d).ok());

            let (targets, revents) = {
                let mut targets = Vec::new();
                let mut pfds: Vec<PollFd<'_>> = Vec::new();
                pfds.push(PollFd::new(&display, PollFlags::IN));
                targets.push(PollTarget::Display);
                pfds.push(PollFd::new(&listener, PollFlags::IN));
                targets.push(PollTarget::WaylandAccept);
                pfds.push(PollFd::new(&trusted_listener, PollFlags::IN));
                targets.push(PollTarget::TrustedLockerAccept);
                pfds.push(PollFd::new(&state.ctl_listener, PollFlags::IN));
                targets.push(PollTarget::Control);
                if let Some(listener) = state.input_source_listener.as_ref() {
                    pfds.push(PollFd::new(listener, PollFlags::IN));
                    targets.push(PollTarget::InputSourceAccept);
                }
                if let Some(source) = state.input_source.as_ref() {
                    pfds.push(PollFd::new(&source.stream, PollFlags::IN));
                    targets.push(PollTarget::InputSource);
                }
                for conn in &state.control_pending {
                    let flags = if conn.responded {
                        PollFlags::OUT
                    } else {
                        PollFlags::IN
                    };
                    pfds.push(PollFd::new(&conn.stream, flags));
                    targets.push(PollTarget::ControlPending);
                }
                if let Some(ipc) = state.worker.ipc.as_ref() {
                    let mut flags = PollFlags::IN;
                    if !state.worker_outbound.is_empty() {
                        flags |= PollFlags::OUT;
                    }
                    pfds.push(PollFd::new(ipc, flags));
                    targets.push(PollTarget::WorkerIpc);
                }
                for (i, retired) in state.worker.retired.iter().enumerate() {
                    if let Some(ipc) = retired.ipc.as_ref() {
                        pfds.push(PollFd::new(ipc, PollFlags::IN));
                        targets.push(PollTarget::Retired(i));
                    }
                }
                match poll(&mut pfds, timeout_ts.as_ref()) {
                    Ok(_) => {}
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(e) => return Err(format!("poll: {e}")),
                }
                let revents: Vec<PollFlags> = pfds.iter().map(|p| p.revents()).collect();
                (targets, revents)
            };

            let mut retired_index: Option<usize> = None;
            for (target, revents) in targets.into_iter().zip(revents) {
                if !revents
                    .intersects(PollFlags::IN | PollFlags::OUT | PollFlags::HUP | PollFlags::ERR)
                {
                    continue;
                }
                match target {
                    PollTarget::Display => match display.dispatch_clients(&mut state) {
                        Ok(_) => {}
                        Err(e) => state.set_last_error(format!("dispatch: {e}")),
                    },
                    PollTarget::WaylandAccept => {
                        state.accepted_connection(&listener, false, &mut display);
                    }
                    PollTarget::TrustedLockerAccept => {
                        state.accepted_connection(&trusted_listener, true, &mut display);
                    }
                    PollTarget::Control => {
                        state.handle_control(Instant::now());
                    }
                    PollTarget::InputSourceAccept => {
                        state.handle_input_source_accept(Instant::now());
                    }
                    PollTarget::InputSource => {
                        state.service_input_source(Instant::now());
                    }
                    PollTarget::ControlPending => {}
                    PollTarget::WorkerIpc => {
                        state.drain_current_worker();
                    }
                    PollTarget::Retired(i) => {
                        if retired_index.is_none() {
                            retired_index = Some(i);
                        }
                    }
                }
            }
            if let Some(i) = retired_index {
                state.drain_retired(i);
            }
            state.drain_disconnects();
            state.drain_worker_outbound();
            state.service_control(Instant::now());
            state.service_input_source(Instant::now());
            if let Err(e) = display.flush_clients() {
                state.set_last_error(format!("flush: {e}"));
            }
        }
        Ok(())
    })();

    state.cleanup();
    loop_result
}

enum PollTarget {
    Display,
    WaylandAccept,
    TrustedLockerAccept,
    Control,
    InputSourceAccept,
    InputSource,
    ControlPending,
    WorkerIpc,
    Retired(usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{ConnectionId, SurfaceKey};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_UNIT_DIR: AtomicU64 = AtomicU64::new(1);

    fn skey(connection: u64, surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection: ConnectionId(connection),
            surface,
        }
    }

    #[test]
    fn client_registry_allocates_and_tracks_disconnect() {
        let reg = ClientRegistry::new();
        let a = reg.register();
        let b = reg.register();
        assert_ne!(a, b);
        reg.disconnect(a);
        assert_eq!(reg.drain_disconnects(), vec![a]);
    }

    #[test]
    fn arena_slot_retirement_requires_superseding_ack_or_reaped_worker() {
        let s1 = skey(1, 1);
        let s2 = skey(2, 2);
        let mut shadow = WorkerSceneShadow::default();
        let no_readers = BTreeSet::new();
        let no_retired = BTreeSet::new();
        let mut readers = BTreeSet::new();
        readers.insert(1u64);

        // A slot never sent to any worker is immediately reusable.
        assert!(arena_slot_reusable(0, &no_readers, 1, &shadow, &no_retired));

        // A pending Hello (not acknowledged) still references its offsets.
        shadow.push_hello(1, vec![(s1, 0), (s2, 100)]);
        assert!(!arena_slot_reusable(0, &readers, 1, &shadow, &no_retired));
        // Even a never-sent reader set frees immediately regardless of shadow.
        assert!(arena_slot_reusable(0, &no_readers, 1, &shadow, &no_retired));
        // After the Hello ack the applied scene still references the offset.
        shadow.apply_ack(1);
        assert!(!arena_slot_reusable(0, &readers, 1, &shadow, &no_retired));

        // Superseding Present sent but not acknowledged: old slot stays blocked,
        // and the new offset is already referenced by the pending send.
        shadow.push_present(2, s1, 200);
        assert!(!arena_slot_reusable(0, &readers, 1, &shadow, &no_retired));
        assert!(!arena_slot_reusable(200, &readers, 1, &shadow, &no_retired));
        // Lower/duplicate acknowledgements are idempotent and do not apply the
        // still-pending superseding Present.
        shadow.apply_ack(1);
        assert!(!arena_slot_reusable(0, &readers, 1, &shadow, &no_retired));
        // Superseding acknowledgement releases the old slot and references the new.
        shadow.apply_ack(2);
        assert!(arena_slot_reusable(0, &readers, 1, &shadow, &no_retired));
        assert!(!arena_slot_reusable(200, &readers, 1, &shadow, &no_retired));
        // Out-of-order/low ack is idempotent after the superseding ack.
        shadow.apply_ack(2);
        assert!(arena_slot_reusable(0, &readers, 1, &shadow, &no_retired));

        // A replacement Hello swaps the whole map; old offsets drop only once
        // the Hello is acknowledged.
        shadow.push_hello(3, vec![(s1, 300)]);
        assert!(!arena_slot_reusable(300, &readers, 1, &shadow, &no_retired));
        assert!(!arena_slot_reusable(200, &readers, 1, &shadow, &no_retired));
        shadow.apply_ack(3);
        assert!(!arena_slot_reusable(300, &readers, 1, &shadow, &no_retired));
        assert!(arena_slot_reusable(200, &readers, 1, &shadow, &no_retired));

        // Removal acknowledgement drops the surface's offset.
        shadow.push_present(4, s2, 400);
        shadow.apply_ack(4);
        shadow.push_remove(5, s2);
        assert!(!arena_slot_reusable(400, &readers, 1, &shadow, &no_retired));
        shadow.apply_ack(5);
        assert!(arena_slot_reusable(400, &readers, 1, &shadow, &no_retired));

        // A superseded epoch reader blocks while a retired worker of that
        // epoch is still alive, and unblocks once conclusively reaped. The
        // current epoch no longer references offset 5.
        let mut old_readers = BTreeSet::new();
        old_readers.insert(7u64);
        old_readers.insert(1u64);
        let mut retired = BTreeSet::new();
        retired.insert(7u64);
        assert!(!arena_slot_reusable(5, &old_readers, 1, &shadow, &retired));
        assert!(arena_slot_reusable(
            5,
            &old_readers,
            1,
            &shadow,
            &no_retired
        ));
        // A retired worker of the current epoch also blocks conservatively.
        let mut retired_current = BTreeSet::new();
        retired_current.insert(1u64);
        let mut current_readers = BTreeSet::new();
        current_readers.insert(1u64);
        assert!(!arena_slot_reusable(
            5,
            &current_readers,
            1,
            &shadow,
            &retired_current
        ));

        shadow.clear();
        assert!(shadow.pending.is_empty() && shadow.scene.is_empty());
    }

    #[test]
    fn reader_epoch_pruning_keeps_current_retired_and_queued_epochs() {
        let mut sent: BTreeSet<u64> = [1, 2, 3, 4, 5].into_iter().collect();
        // Current epoch 5, a live retired worker at epoch 3, and a queued
        // outbound message still referencing epoch 4 survive; older reaped
        // epochs 1 and 2 are pruned.
        let live: BTreeSet<u64> = [3, 4, 5].into_iter().collect();
        retain_live_reader_epochs(&mut sent, &live);
        assert_eq!(sent, live);

        // A persistent snapshot across many recoveries retains only the live
        // epoch rather than one entry per historical recovery.
        let mut persistent: BTreeSet<u64> = (1..=1000).collect();
        retain_live_reader_epochs(&mut persistent, &BTreeSet::from([1000]));
        assert_eq!(persistent, BTreeSet::from([1000]));

        // Retired/queued epochs are retained only while live in their set.
        let mut retired_and_queued: BTreeSet<u64> = [1, 2, 3].into_iter().collect();
        retain_live_reader_epochs(&mut retired_and_queued, &BTreeSet::from([3, 4]));
        assert_eq!(retired_and_queued, BTreeSet::from([3]));
    }

    fn test_session_arena() -> (SessionState, Display<SessionState>, PathBuf) {
        let runtime_dir = std::env::temp_dir().join(format!(
            "pikes-unit-{}-{}",
            std::process::id(),
            NEXT_UNIT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&runtime_dir);
        fs::create_dir_all(&runtime_dir).expect("create unit runtime dir");
        let output_path = runtime_dir.join("headless-0.frame");
        let epoch_path = epoch_output_path(&runtime_dir, 1);
        let output_file = create_output_file(&epoch_path, OUTPUT_WIDTH, OUTPUT_HEIGHT)
            .expect("create unit output");
        let output_writer = FrameWriterState::new(&output_file, OUTPUT_WIDTH, OUTPUT_HEIGHT)
            .expect("create unit output writer");
        let ctl_listener = UnixListener::bind(runtime_dir.join("ctl.sock")).expect("bind unit ctl");
        ctl_listener
            .set_nonblocking(true)
            .expect("unit ctl nonblocking");
        let display = Display::<SessionState>::new().expect("unit display");
        let dh = display.handle();
        let mut config = SessionConfig::new(runtime_dir.clone());
        config.snapshot_transport = SnapshotTransport::Arena;
        config.snapshot_budget_bytes = 64 * 1024;
        let capacity = arena_capacity(config.snapshot_budget_bytes);
        let arena = Some(AuthorityArena::create(capacity).expect("unit arena"));
        let compositor_state = CompositorState::new::<SessionState>(&dh);
        let shm_state = ShmState::new::<SessionState>(&dh, []);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<SessionState>(&dh);
        let output = Output::new(
            "HEADLESS-1".to_string(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Pikes".to_string(),
                model: "Software Headless".to_string(),
            },
        );
        let now = Instant::now();
        let state = SessionState {
            core: SessionCore::new(WorkerEpoch(1)),
            compositor_state,
            shm_state,
            output_manager_state,
            output,
            display_handle: dh,
            runtime_dir: runtime_dir.clone(),
            output_path,
            epoch_output_path: epoch_path,
            output_epoch: 1,
            output_file,
            output_writer,
            output_fault: None,
            arena,
            arena_retire: Vec::new(),
            arena_quarantine_reclaims: 0,
            arena_direct_reclaims: 0,
            reader_epochs_dirty: false,
            config: config.clone(),
            snapshots: BTreeMap::new(),
            next_snapshot_id: 1,
            in_process_frame_seq: 0,
            in_process_composer: FrameComposer::with_background(config.background),
            in_process_layers: Vec::new(),
            surfaces: BTreeMap::new(),
            surface_keys: std::collections::HashMap::new(),
            generations: BTreeMap::new(),
            xdg_records: std::collections::HashMap::new(),
            layer_records: std::collections::HashMap::new(),
            lock_phase: SessionLockPhase::Unlocked,
            lock_owner_connection: None,
            lock_owner_object: None,
            lock_owner: None,
            lock_surface_records: std::collections::HashMap::new(),
            lock_outputs: BTreeMap::new(),
            lock_content_order: Vec::new(),
            lock_required_generation: 0,
            lock_retain_on_loss: false,
            lock_lost_owner_connection: None,
            lock_takeover_nonce_next: 1,
            lock_takeover_challenges: Vec::new(),
            lock_takeover_authorizations: Vec::new(),
            secure_blank_layer: None,
            pre_lock_wm_focus: None,
            lock_rejected_requests: 0,
            lock_rejected_unauthorized: 0,
            lock_rejected_quarantine: 0,
            lock_takeover_challenge_count: 0,
            lock_takeover_authorized_count: 0,
            lock_takeover_rejected_auth: 0,
            lock_takeovers: 0,
            quarantine_refusals: 0,
            lock_unlocks: 0,
            lock_surface_commits: 0,
            committed_surfaces: BTreeSet::new(),
            input: InputState::new(),
            layer_stack: LayerRegistry::new(),
            wm: Wm::new(),
            pending_target: None,
            theme_background: None,
            theme_foreground: None,
            theme_accent: None,
            wm_commands: 0,
            wm_tx_accepted: 0,
            wm_tx_deferred: 0,
            wm_tx_coalesced: 0,
            wm_retry_active: false,
            hidden_commits: 0,
            keyboards: Vec::new(),
            pointers: Vec::new(),
            seat_objects: 0,
            synthetic_input_events: 0,
            synthetic_input_ignored: 0,
            synthetic_input_rejected: 0,
            callbacks: BTreeMap::new(),
            clients: Arc::new(ClientRegistry::new()),
            next_surface_id: 1,
            started: now,
            worker: WorkerRuntime::new(now),
            presenter: PresenterFallback::new(config.presenter_mode),
            fallback_spawns: 0,
            ctl_listener,
            control_pending: Vec::new(),
            control_in_service: 0,
            control_accepted: 0,
            control_reaped: 0,
            input_source_listener: None,
            input_source: None,
            input_source_accepted: 0,
            input_source_events: 0,
            input_source_rejected: 0,
            input_source_disconnects: 0,
            journal: Journal::new(),
            state_generation: 0,
            quitting: false,
            rejected_commits: 0,
            last_worker_error: String::new(),
            last_detect_us: 0,
            last_recover_us: 0,
            detect_at: None,
            recovering_from_failure: false,
            ipc_messages: 0,
            ipc_fds_passed: 0,
            worker_send_buf: Vec::new(),
            worker_recv_buf: Vec::new(),
            retired_recv_buf: Vec::new(),
            worker_outbound: VecDeque::new(),
            outbound_peak: 0,
            snapshot_bytes_copied: 0,
            snapshots_created: 0,
            output_failures: 0,
            workers_spawned: 0,
            spawn_refusals: 0,
            worker_full_recomposes: 0,
            worker_damage_recomposes: 0,
            worker_skipped_composes: 0,
            worker_reused_layers: 0,
            worker_composed_pixels: 0,
            worker_last_reused_layers: 0,
            worker_last_composed_pixels: 0,
        };
        (state, display, runtime_dir)
    }

    fn attach_unit_worker_socket(state: &mut SessionState) -> OwnedFd {
        let (parent, peer) = socketpair(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )
        .expect("unit socketpair");
        state.worker.ipc = Some(parent);
        peer
    }

    fn unit_layer_meta(surface: SurfaceKey) -> LayerMeta {
        LayerMeta {
            surface,
            snapshot: SnapshotId(1),
            generation: 1,
            width: 4,
            height: 4,
            x: 0,
            y: 0,
            tile_width: 4,
            tile_height: 4,
            format: PixelFormat::Xrgb8888,
            stack: 0,
        }
    }

    #[test]
    fn queued_arena_message_pins_slot_until_drained_acked_or_reaped() {
        let (mut state, display, runtime_dir) = test_session_arena();
        let peer = attach_unit_worker_socket(&mut state);
        let surface = skey(1, 1);
        let len = 64usize;
        let capacity = state.arena.as_ref().expect("arena").len();

        // Queue a PresentArena and verify the slot is pinned before send.
        let (offset, alloc_len) = state
            .arena
            .as_mut()
            .expect("arena")
            .alloc_slot(len)
            .expect("slot 1");
        let snapshot1 = SnapshotId(1);
        state.snapshots.insert(
            snapshot1,
            SnapshotEntry {
                storage: SnapshotStorage::Arena {
                    offset,
                    alloc_len,
                    len,
                },
                width: 4,
                height: 4,
                format: PixelFormat::Xrgb8888,
                sent_epochs: BTreeSet::new(),
            },
        );
        let meta = unit_layer_meta(surface);
        assert!(state.enqueue_worker_message(
            Message::PresentArena {
                epoch: 1,
                seq: 1,
                layer: meta,
                offset: offset as u64,
                len: len as u64,
            },
            Vec::new(),
            WorkerStateEffect::PresentArena {
                snapshot: snapshot1,
                seq: 1,
                surface,
                offset: offset as u64,
            },
        ));
        assert_eq!(state.worker_outbound.len(), 1);
        assert_eq!(state.ipc_messages, 0, "queued send must not count as sent");
        assert_eq!(state.snapshots[&snapshot1].sent_epochs.len(), 1);
        assert!(state.worker.shadow.references_offset(offset as u64));

        // Release the snapshot before the queued message is sent/acked.
        state.release_snapshot(snapshot1);
        assert_eq!(
            state.arena_retire.len(),
            1,
            "queued reference must pin slot"
        );
        assert_eq!(
            state.arena.as_ref().unwrap().free_bytes(),
            capacity - alloc_len,
            "slot must not be reclaimed while message is queued"
        );

        // Drain sends the message once; the pending shadow op still pins it.
        state.drain_worker_outbound();
        assert!(state.worker_outbound.is_empty());
        assert_eq!(state.ipc_messages, 1, "transmission counted once");
        assert_eq!(state.arena_retire.len(), 1);
        assert_eq!(
            state.arena.as_ref().unwrap().free_bytes(),
            capacity - alloc_len
        );
        state.drain_worker_outbound();
        assert_eq!(state.ipc_messages, 1, "drain must not double count");

        // Acknowledge the publication; the applied worker scene still reads it.
        state.worker.shadow.apply_ack(1);
        state.flush_arena_retire();
        assert_eq!(state.arena_retire.len(), 1);

        // Superseding Present at a different slot releases the old slot once acked.
        let (offset2, alloc_len2) = state
            .arena
            .as_mut()
            .expect("arena")
            .alloc_slot(len)
            .expect("slot 2");
        let snapshot2 = SnapshotId(2);
        state.snapshots.insert(
            snapshot2,
            SnapshotEntry {
                storage: SnapshotStorage::Arena {
                    offset: offset2,
                    alloc_len: alloc_len2,
                    len,
                },
                width: 4,
                height: 4,
                format: PixelFormat::Xrgb8888,
                sent_epochs: BTreeSet::new(),
            },
        );
        assert!(state.enqueue_worker_message(
            Message::PresentArena {
                epoch: 1,
                seq: 2,
                layer: meta,
                offset: offset2 as u64,
                len: len as u64,
            },
            Vec::new(),
            WorkerStateEffect::PresentArena {
                snapshot: snapshot2,
                seq: 2,
                surface,
                offset: offset2 as u64,
            },
        ));
        state.drain_worker_outbound();
        assert_eq!(state.ipc_messages, 2);
        state.worker.shadow.apply_ack(2);
        state.flush_arena_retire();
        assert!(
            state.arena_retire.is_empty(),
            "superseded slot must be freed"
        );
        assert_eq!(
            state.arena.as_ref().unwrap().free_bytes(),
            capacity - alloc_len2
        );

        // Queue a HelloArena referencing a newly allocated slot, release it
        // before send, then verify a live retired epoch keeps it pinned and
        // reaping that epoch reclaims it without any acknowledgement.
        let (offset3, alloc_len3) = state
            .arena
            .as_mut()
            .expect("arena")
            .alloc_slot(len)
            .expect("slot 3");
        let snapshot3 = SnapshotId(3);
        state.snapshots.insert(
            snapshot3,
            SnapshotEntry {
                storage: SnapshotStorage::Arena {
                    offset: offset3,
                    alloc_len: alloc_len3,
                    len,
                },
                width: 4,
                height: 4,
                format: PixelFormat::Xrgb8888,
                sent_epochs: BTreeSet::new(),
            },
        );
        assert!(state.enqueue_worker_message(
            Message::HelloArena {
                epoch: 1,
                seq: 3,
                layers: vec![ArenaLayer {
                    meta,
                    offset: offset3 as u64,
                    len: len as u64,
                }],
            },
            Vec::new(),
            WorkerStateEffect::HelloArena {
                seq: 3,
                layers: vec![(snapshot3, surface, offset3 as u64)],
            },
        ));
        assert_eq!(state.snapshots[&snapshot3].sent_epochs.len(), 1);
        state.release_snapshot(snapshot3);
        assert_eq!(state.arena_retire.len(), 1);
        assert_eq!(
            state.arena.as_ref().unwrap().free_bytes(),
            capacity - alloc_len2 - alloc_len3
        );

        // Simulate failure before the queued Hello is sent: clear the queue and
        // shadow, move to epoch 2, and keep epoch 1 alive as a retired worker.
        state.clear_worker_outbound();
        state.worker.shadow.clear();
        state.core.epoch = WorkerEpoch(2);
        state.worker.retired.push(RetiredWorker {
            ipc: None,
            child: None,
            deadline: Instant::now() + Duration::from_secs(60),
            epoch: 1,
            sigkill_sent: true,
        });
        state.reader_epochs_dirty = true;
        state.prune_reader_epochs();
        state.flush_arena_retire();
        assert_eq!(
            state.arena_retire.len(),
            1,
            "live retired epoch must keep queued Hello slot pinned"
        );
        assert_eq!(
            state.arena.as_ref().unwrap().free_bytes(),
            capacity - alloc_len2 - alloc_len3
        );

        // Reaping the retired worker prunes its epoch and frees the slot.
        state.worker.retired.clear();
        state.reader_epochs_dirty = true;
        state.prune_reader_epochs();
        state.flush_arena_retire();
        assert!(
            state.arena_retire.is_empty(),
            "reaped epoch must release queued Hello slot"
        );
        assert_eq!(
            state.arena.as_ref().unwrap().free_bytes(),
            capacity - alloc_len2
        );
        assert_eq!(
            state.status_text().matches("reader_epoch_entries=").count(),
            1
        );
        assert!(state.status_text().contains(&format!(
            "reader_epoch_entries={}",
            state
                .snapshots
                .values()
                .map(|e| e.sent_epochs.len())
                .sum::<usize>()
                + state
                    .arena_retire
                    .iter()
                    .map(|r| r.reader_epochs.len())
                    .sum::<usize>()
        )));

        drop(state);
        drop(peer);
        drop(display);
        let _ = fs::remove_dir_all(&runtime_dir);
    }
}
