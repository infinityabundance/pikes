//! Pure session state and deterministic transitions.
//!
//! This module contains no protocol objects, file descriptors, renderer
//! handles, clocks or unsafe code. Every transition from a validated event
//! produces a bounded set of effects; the session authority executes them.
#![deny(unsafe_code)]

pub mod bindings;
pub mod control;
pub mod control_presentation;
pub mod damage;
pub mod diagnose;
pub mod idle;
pub mod input;
pub mod journal;
pub mod layer;
pub mod lock;
pub mod presenter;
pub mod session_supervisor;
pub mod surface;
pub mod theme;
pub mod wm;

use std::collections::{BTreeMap, BTreeSet};

pub use damage::{full_surface_damage, partial_surface_damage, IpcRect, MAX_DAMAGE_RECTS};

/// Default headless lab output geometry (startup-configurable within bounds).
pub const OUTPUT_WIDTH: u32 = 320;
pub const OUTPUT_HEIGHT: u32 = 240;

/// Checked XRGB8888 output frame bytes (`width * height * 4`).
///
/// This is a pure arithmetic helper; use [`output_frame_fits`] for the complete
/// output resource-class check (non-zero dimensions, `MAX_OUTPUT_DIM` per axis
/// and `MAX_OUTPUT_FRAME_BYTES`).
pub fn output_frame_bytes(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

/// Checked double-buffered output publication file bytes: header plus two
/// complete frame slots.
pub fn output_file_bytes(width: u32, height: u32) -> Option<usize> {
    output_frame_bytes(width, height)?
        .checked_mul(crate::output::OUTPUT_SLOT_COUNT)?
        .checked_add(crate::output::OUTPUT_HEADER_LEN)
}

/// True when output geometry fits the output-specific class: non-zero, each
/// axis within `MAX_OUTPUT_DIM` and one frame within `MAX_OUTPUT_FRAME_BYTES`.
pub fn output_frame_fits(width: u32, height: u32) -> bool {
    width > 0
        && height > 0
        && width <= MAX_OUTPUT_DIM
        && height <= MAX_OUTPUT_DIM
        && output_frame_bytes(width, height).is_some_and(|bytes| bytes <= MAX_OUTPUT_FRAME_BYTES)
}

/// True when output geometry fits both the frame class and the complete
/// double-buffered output file bound (`MAX_OUTPUT_FILE_BYTES`).
pub fn output_file_fits(width: u32, height: u32) -> bool {
    output_frame_fits(width, height)
        && output_file_bytes(width, height).is_some_and(|bytes| bytes <= MAX_OUTPUT_FILE_BYTES)
}

/// Validated output geometry. Bounded by the output-specific `MAX_OUTPUT_DIM`
/// per axis, `MAX_OUTPUT_FRAME_BYTES` per XRGB8888 frame and
/// `MAX_OUTPUT_FILE_BYTES` for the double-buffered publication file. Client
/// surface snapshots remain bounded independently by `MAX_SURFACE_DIM` and
/// `MAX_SNAPSHOT_BYTES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputGeometry {
    pub width: u32,
    pub height: u32,
}

impl OutputGeometry {
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        if width == 0 || height == 0 {
            return Err("output geometry must be non-zero".to_string());
        }
        if width > MAX_OUTPUT_DIM || height > MAX_OUTPUT_DIM {
            return Err(format!(
                "output geometry exceeds maximum dimension {MAX_OUTPUT_DIM}"
            ));
        }
        let Some(bytes) = output_frame_bytes(width, height) else {
            return Err("output geometry byte size overflow".to_string());
        };
        if bytes > MAX_OUTPUT_FRAME_BYTES {
            return Err(format!(
                "output geometry {width}x{height} exceeds output frame byte budget {MAX_OUTPUT_FRAME_BYTES}"
            ));
        }
        let Some(file_bytes) = output_file_bytes(width, height) else {
            return Err("output file byte size overflow".to_string());
        };
        if file_bytes > MAX_OUTPUT_FILE_BYTES {
            return Err(format!(
                "output geometry {width}x{height} exceeds output file byte budget {MAX_OUTPUT_FILE_BYTES}"
            ));
        }
        Ok(Self { width, height })
    }

    pub fn parse(spec: &str) -> Result<Self, String> {
        let (width, height) = spec
            .split_once('x')
            .ok_or_else(|| format!("invalid output size (expected WxH): {spec}"))?;
        let width = width
            .parse::<u32>()
            .map_err(|_| format!("invalid output width: {width}"))?;
        let height = height
            .parse::<u32>()
            .map_err(|_| format!("invalid output height: {height}"))?;
        Self::new(width, height)
    }

    pub fn frame_bytes(self) -> usize {
        output_frame_bytes(self.width, self.height).unwrap_or(0)
    }

    pub fn output_file_bytes(self) -> usize {
        output_file_bytes(self.width, self.height).unwrap_or(0)
    }

    /// Pure, validated resize plan (generation binding/apply is authority-owned;
    /// no runtime output resize is applied by this plan).
    pub fn plan_resize(self, target: Self) -> OutputResizePlan {
        OutputResizePlan {
            from: self,
            to: target,
            changed: self != target,
            frame_bytes: target.frame_bytes(),
            output_file_bytes: target.output_file_bytes(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputResizePlan {
    pub from: OutputGeometry,
    pub to: OutputGeometry,
    pub changed: bool,
    pub frame_bytes: usize,
    pub output_file_bytes: usize,
}

/// Hard limits. All arithmetic touching client input is checked against these.
pub const MAX_LAYERS: usize = 32;
/// Output dimension limit. Supports 5120x2880; 7680x4320 is rejected by
/// `MAX_OUTPUT_FRAME_BYTES` below.
pub const MAX_OUTPUT_DIM: u32 = 8192;
/// Client surface dimension limit (protocol buffers, layer surfaces, ordinary
/// scene layers and client snapshots). Equal to `MAX_OUTPUT_DIM` so scaled
/// surfaces and legitimate windows larger than one output fit: 5K width 5120
/// and 2x-scaled 4K width 7680. Bytes remain separately bounded below.
pub const MAX_SURFACE_DIM: u32 = MAX_OUTPUT_DIM;
/// Per-output XRGB8888 frame byte limit: 64 MiB. Supports 5120x2880
/// (58,982,400 B = 56.25 MiB) with 8,126,464 B (~7.75 MiB) headroom and
/// rejects arbitrary giant outputs such as 7680x4320 (126.56 MiB).
pub const MAX_OUTPUT_FRAME_BYTES: usize = 64 * 1024 * 1024;
/// Explicit double-buffered output publication file bound: 64-byte header plus
/// two `MAX_OUTPUT_FRAME_BYTES` slots (128 MiB + 64 B).
pub const MAX_OUTPUT_FILE_BYTES: usize =
    MAX_OUTPUT_FRAME_BYTES * crate::output::OUTPUT_SLOT_COUNT + crate::output::OUTPUT_HEADER_LEN;
/// Per-client-surface hard upper envelope: two output frames (128 MiB).
/// Covers 4K@2x (7680x4320 = 132,710,400 B) and 5K@1x (58,982,400 B). Actual
/// acquisition also charges the live aggregate budget below; this envelope is
/// only the hard per-surface ceiling. Historical name retained for callers.
pub const MAX_SNAPSHOT_BYTES: usize = 2 * MAX_OUTPUT_FRAME_BYTES;
/// Minimum aggregate budget over all live client surface snapshots (64 MiB,
/// overrideable with `--snapshot-budget-bytes`). The effective default scales
/// with the configured output via `default_snapshot_budget_for_output`.
pub const MAX_AGGREGATE_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
/// Aggregate client snapshot default cap (4 output frames = 256 MiB).
pub const MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES: u64 = 4 * MAX_OUTPUT_FRAME_BYTES as u64;
/// Aggregate budget over authority-owned output-sized snapshots (authority
/// secure blank + committed lock surface + one in-flight/retiring output
/// snapshot per output; at most three `MAX_OUTPUT_FRAME_BYTES` frames = 192
/// MiB). Client snapshots use the separate client aggregate budget above;
/// neither class silently consumes the other's allowance.
pub const MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES: u64 = 3 * MAX_OUTPUT_FRAME_BYTES as u64;
/// Upper bound for the authority-owned snapshot arena byte range: maximum
/// client snapshot aggregate plus output-sized snapshot aggregate (448 MiB),
/// so one arena can hold both classes independently.
pub const MAX_ARENA_BYTES: usize =
    (MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES + MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES) as usize;
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
pub const MAX_IN_FLIGHT: usize = 64;
pub const MAX_PENDING_CALLBACKS: usize = 128;
pub const MAX_FDS_PER_MESSAGE: usize = 33;
/// Resource class for authority-retained snapshots and downstream layer
/// validation. Ordinary client surfaces remain bounded by `MAX_SURFACE_DIM`
/// and `MAX_SNAPSHOT_BYTES`; authority-owned output-sized snapshots (the secure
/// blank and lock surfaces matching the configured output) are bounded by
/// `MAX_OUTPUT_DIM` and `MAX_OUTPUT_FRAME_BYTES`. Capture has a separate
/// independent resource class (`MAX_CAPTURE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotClass {
    Client,
    Output,
}

impl SnapshotClass {
    pub const fn max_dim(self) -> u32 {
        match self {
            Self::Client => MAX_SURFACE_DIM,
            Self::Output => MAX_OUTPUT_DIM,
        }
    }

    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Client => MAX_SNAPSHOT_BYTES,
            Self::Output => MAX_OUTPUT_FRAME_BYTES,
        }
    }

    /// Checked bytes for one snapshot of this class when non-zero dimensions,
    /// per-axis dimension and byte limits all hold.
    pub fn limit_for(self, width: u32, height: u32) -> Option<usize> {
        if width == 0 || height == 0 || width > self.max_dim() || height > self.max_dim() {
            return None;
        }
        output_frame_bytes(width, height).filter(|bytes| *bytes <= self.max_bytes())
    }

    pub fn fits(self, width: u32, height: u32) -> bool {
        self.limit_for(width, height).is_some()
    }
}

/// Checked bytes for one client surface snapshot (`width * height * 4` within
/// `MAX_SURFACE_DIM` and `MAX_SNAPSHOT_BYTES`).
pub fn client_snapshot_bytes(width: u32, height: u32) -> Option<usize> {
    SnapshotClass::Client.limit_for(width, height)
}

/// True when a client surface snapshot fits its hard per-surface envelope.
pub fn client_snapshot_fits(width: u32, height: u32) -> bool {
    SnapshotClass::Client.fits(width, height)
}

/// Effective default aggregate client snapshot budget for an output geometry:
/// `max(64 MiB, 4 * output_frame_bytes)` capped at
/// `MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES` (256 MiB). Four full-screen 4K or 5K
/// windows fit; small outputs retain the 64 MiB minimum.
pub fn default_snapshot_budget_for_output(width: u32, height: u32) -> u64 {
    let frame = output_frame_bytes(width, height)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .unwrap_or(0);
    MAX_AGGREGATE_SNAPSHOT_BYTES
        .max(frame.saturating_mul(4))
        .min(MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES)
}

/// Additional arena capacity reserved for output-sized snapshots when the
/// output exceeds the historical 8 MiB small-output tier (up to three output
/// frames, capped by `MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES`). Small outputs
/// keep the established arena sizing; larger outputs reserve output-class
/// frames explicitly so the two classes never silently share one allowance.
pub fn output_snapshot_arena_reserve(width: u32, height: u32) -> u64 {
    let frame = output_frame_bytes(width, height)
        .and_then(|bytes| u64::try_from(bytes).ok())
        .unwrap_or(MAX_OUTPUT_FRAME_BYTES as u64);
    if frame <= MAX_AGGREGATE_SNAPSHOT_BYTES / 8 {
        return 0;
    }
    frame
        .saturating_mul(3)
        .min(MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES)
}

/// Aggregate arena byte budget for one session: configured client snapshot
/// budget plus any output-snapshot reserve required by the output geometry.
pub fn arena_budget_for_output(
    client_budget_bytes: u64,
    output_width: u32,
    output_height: u32,
) -> u64 {
    client_budget_bytes.saturating_add(output_snapshot_arena_reserve(output_width, output_height))
}

/// Bounded authorized window-capture geometry/bytes. Capture is an explicit
/// on-demand agent primitive, not a continuous screenshot service and is a
/// separate resource class from client snapshots, output snapshots and output
/// frames. Dimensions, pixel count, PPM file size, worker working memory and
/// aggregate pending request bytes are bounded independently; larger windows
/// are rejected with `capture_too_large` (aggregate pending saturation with
/// `busy`).
pub const MAX_CAPTURE_DIM: u32 = MAX_OUTPUT_DIM;
pub const MAX_CAPTURE_PIXELS: usize = MAX_OUTPUT_FRAME_BYTES / 4;
pub const MAX_CAPTURE_BYTES: usize = MAX_CAPTURE_PIXELS * 3;
pub const MAX_CAPTURE_FILE_BYTES: usize = MAX_CAPTURE_BYTES + 64;
/// Worker working-memory bound for one capture request: the transient xRGB
/// compose buffer (`pixels * 4`) plus the bounded PPM image. Checked before the
/// worker allocates or composes; no permanent worker framebuffer is added.
pub const MAX_CAPTURE_WORKING_BYTES: usize = MAX_CAPTURE_PIXELS * 4 + MAX_CAPTURE_FILE_BYTES;
/// Maximum simultaneous pending capture requests (count). Additional requests
/// are rejected with `busy`.
pub const MAX_PENDING_CAPTURES: usize = 4;
/// Aggregate outstanding capture payload metadata bound (`width * height * 3`
/// per pending request): four maximum payloads, so multiple 5K captures fit.
/// The authority accounts metadata only and never allocates or stores pixels.
pub const MAX_PENDING_CAPTURE_BYTES: usize = 4 * MAX_CAPTURE_BYTES;

/// Checked RGB payload bytes for one capture (`width * height * 3`).
pub fn capture_payload_bytes(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(3)
}

/// Checked bounded PPM P6 file size for one capture, allowing 64 bytes of
/// canonical header (`P6\nW H\n255\n`).
pub fn capture_file_bytes(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(3)?
        .checked_add(64)
}

/// Checked worker working-memory estimate for one capture: transient xRGB
/// compose buffer plus the bounded PPM image.
pub fn capture_working_bytes(width: u32, height: u32) -> Option<usize> {
    let pixels = (width as usize).checked_mul(height as usize)?;
    let file_bytes = pixels.checked_mul(3)?.checked_add(64)?;
    pixels.checked_mul(4)?.checked_add(file_bytes)
}

/// True when capture geometry fits the independent dimension, pixel-count, PPM
/// file and worker working-memory bounds. Shared by the authority and
/// presentation worker so both enforce identical checked arithmetic.
pub fn capture_geometry_fits(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 || width > MAX_CAPTURE_DIM || height > MAX_CAPTURE_DIM {
        return false;
    }
    let Some(pixels) = (width as usize).checked_mul(height as usize) else {
        return false;
    };
    if pixels > MAX_CAPTURE_PIXELS {
        return false;
    }
    capture_file_bytes(width, height).is_some_and(|bytes| bytes <= MAX_CAPTURE_FILE_BYTES)
        && capture_working_bytes(width, height)
            .is_some_and(|bytes| bytes <= MAX_CAPTURE_WORKING_BYTES)
}

/// Checked aggregate pending-capture payload accounting (metadata only).
pub fn capture_pending_budget_allows(outstanding_bytes: usize, width: u32, height: u32) -> bool {
    let Some(add) = capture_payload_bytes(width, height) else {
        return false;
    };
    outstanding_bytes
        .checked_add(add)
        .is_some_and(|total| total <= MAX_PENDING_CAPTURE_BYTES)
}

/// Number of replacement worker attempts allowed after the initial worker
/// fails before the authority enters `Degraded`.
pub const MAX_RESTART_ATTEMPTS: u32 = 4;

/// Session epoch identifying one presentation worker generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkerEpoch(pub u64);

/// Per-connection identity assigned by the authority at accept time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConnectionId(pub u64);

/// Stable identity of a committed surface: owning connection plus a
/// monotonically increasing per-session surface number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SurfaceKey {
    pub connection: ConnectionId,
    pub surface: u64,
}

/// Authority-owned snapshot resource identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SnapshotId(pub u64);

/// Pixel layouts accepted in the M0 software path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    Argb8888,
    Xrgb8888,
}

impl PixelFormat {
    pub fn from_wl(value: u32) -> Option<Self> {
        match value {
            0 => Some(Self::Argb8888),
            1 => Some(Self::Xrgb8888),
            _ => None,
        }
    }

    pub fn to_wl(self) -> u32 {
        match self {
            Self::Argb8888 => 0,
            Self::Xrgb8888 => 1,
        }
    }

    pub fn bytes_per_pixel(self) -> u32 {
        4
    }
}

/// Solid border ring drawn around a layer's destination tile (0 = none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BorderStyle {
    pub width: u32,
    pub rgb: u32,
}

/// Optional destination-space clip rectangle. A zero width or height means
/// unclipped (only the output bounds apply in the renderer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClipRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl ClipRect {
    pub const NONE: Self = Self {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };

    pub fn is_none(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn validate(self) -> bool {
        self.validate_with_dim(MAX_SURFACE_DIM)
    }

    /// Validate clip bounds against an explicit per-axis limit (client
    /// surfaces use `MAX_SURFACE_DIM`; output-sized internal/lock layers use
    /// `MAX_OUTPUT_DIM`).
    pub fn validate_with_dim(self, max_dim: u32) -> bool {
        if self.is_none() {
            return true;
        }
        max_dim > 0
            && self.width <= max_dim
            && self.height <= max_dim
            && self.x.unsigned_abs() <= max_dim.saturating_mul(4)
            && self.y.unsigned_abs() <= max_dim.saturating_mul(4)
    }
}

/// One composited layer described entirely by metadata and resource ids.
/// `(x, y, tile_width, tile_height)` is the logical window rectangle (and
/// border box); `(src_x, src_y)` is the source pixel in the buffer mapped to
/// the window-rectangle origin (window geometry offsets / negative cuts).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layer {
    pub surface: SurfaceKey,
    pub snapshot: SnapshotId,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    /// Destination tile clip size at `(x, y)` for the minimal WM. For the
    /// unmanaged mode this equals the window geometry or `(width, height)`.
    pub tile_width: u32,
    pub tile_height: u32,
    pub format: PixelFormat,
    pub border: BorderStyle,
    pub src_x: i32,
    pub src_y: i32,
    pub clip: ClipRect,
    /// Black overlay alpha applied to this layer only (`0` normal, `153`
    /// pinned Omarchy `decoration:dim_special = 0.6`). Bounded `u8`.
    pub dim: u8,
    /// Per-layer opacity in thousandths (`0..=1000`; default `1000`).
    pub opacity: u16,
}

impl Layer {
    /// Validate an ordinary client surface layer (client snapshot class:
    /// `MAX_SURFACE_DIM`/`MAX_SNAPSHOT_BYTES`).
    pub fn validate(&self) -> Result<(), StateError> {
        self.validate_for(SnapshotClass::Client)
    }

    /// Validate a downstream layer that may be an authority-owned output-sized
    /// snapshot (secure blank or lock surface matching the configured output:
    /// `MAX_OUTPUT_DIM`/`MAX_OUTPUT_FRAME_BYTES`).
    pub fn validate_output(&self) -> Result<(), StateError> {
        self.validate_for(SnapshotClass::Output)
    }

    fn validate_for(&self, class: SnapshotClass) -> Result<(), StateError> {
        let source_max_dim = class.max_dim();
        if self.width == 0 || self.height == 0 {
            return Err(StateError::InvalidGeometry);
        }
        if self.width > source_max_dim || self.height > source_max_dim {
            return Err(StateError::InvalidGeometry);
        }
        // Destination tile and clip live in output coordinates and may reach
        // the output dimension limit even for an ordinary smaller client
        // surface snapshot (for example a 320x240 client placed in a 5120x2880
        // tiled rectangle). Source dimensions remain class-specific.
        if self.tile_width == 0
            || self.tile_height == 0
            || self.tile_width > MAX_OUTPUT_DIM
            || self.tile_height > MAX_OUTPUT_DIM
            || self.border.width > 64
            || self.src_x.unsigned_abs() > source_max_dim
            || self.src_y.unsigned_abs() > source_max_dim
            || !self.clip.validate_with_dim(MAX_OUTPUT_DIM)
            || self.opacity > crate::core::wm::MAX_WINDOW_OPACITY_MILLI
        {
            return Err(StateError::InvalidGeometry);
        }
        let bytes = (self.width as u64)
            .checked_mul(self.height as u64)
            .and_then(|p| p.checked_mul(self.format.bytes_per_pixel() as u64))
            .ok_or(StateError::InvalidGeometry)?;
        if bytes > class.max_bytes() as u64 {
            return Err(StateError::InvalidGeometry);
        }
        Ok(())
    }
}

/// Explicit lifecycle of the replaceable presentation worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerPhase {
    Starting,
    Running,
    Recovering,
    Degraded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureReason {
    Exit,
    Stall,
    Protocol,
    SpawnFailed,
    WorkerError,
    /// Intentional presenter termination (for example parent window close or
    /// nested escape): stop the worker lifetime without recovery/recreation.
    PresenterClosed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StateError {
    LayerLimit,
    InFlightFull,
    PendingCallbacksFull,
    InvalidGeometry,
    SequenceExhausted,
    EpochExhausted,
    Locked,
}

/// Validated inputs to the deterministic reducer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    AcceptConnection {
        connection: ConnectionId,
    },
    DisconnectConnection {
        connection: ConnectionId,
    },
    Commit {
        layer: Layer,
    },
    RemoveSurface {
        surface: SurfaceKey,
    },
    /// Atomic scene transaction. `visible` is the complete ordered target
    /// visible layer set; `commits` inserts/updates one or more retained scene
    /// layers atomically (for example a synchronized surface tree) and `remove`
    /// retires a bounded set of retained entries. All changes apply together or
    /// not at all: the reducer validates and admits the whole target first,
    /// advances `scene_generation` once, and emits a single `SendScene` effect
    /// in Running (or one coalesced deferred scene during restoration). When
    /// `callback_pending` is true the first commit is visible and its frame
    /// callbacks complete with the presentation of this transaction.
    WmTransaction {
        commits: Vec<Layer>,
        remove: Vec<SurfaceKey>,
        visible: Vec<Layer>,
        callback_pending: bool,
    },
    /// Lock-mode complete scene replacement. `visible` is the complete ordered
    /// secure scene (authority secure blank plus any committed lock surface
    /// layers); old lock-scene keys absent from `visible` are retired from the
    /// retained scene and their snapshots released. Ordinary retained scene
    /// entries stay in `scene` but are never visible while locked.
    LockScene {
        commit: Option<Layer>,
        visible: Vec<Layer>,
        callback_pending: bool,
    },
    /// Unlock transition: retire every lock-scene key from the retained scene
    /// and present the complete ordered normal desktop `visible` set again.
    UnlockScene {
        visible: Vec<Layer>,
    },
    /// Retain one ordinary client commit in the hidden ordinary scene while
    /// the session is locked (no worker effect, no scene-generation bump).
    RetainCommit {
        layer: Layer,
    },
    /// Atomically retain a synchronized commit batch (parent plus children)
    /// and/or retire unmapped ordinary surface keys while locked. Validates
    /// every layer, removal, overlap and the aggregate `MAX_LAYERS` limit
    /// before mutating the retained ordinary scene; snapshots of replaced or
    /// removed entries are released only when no other use references them.
    RetainCommits {
        layers: Vec<Layer>,
        remove: Vec<SurfaceKey>,
    },
    WorkerReady {
        epoch: WorkerEpoch,
    },
    WorkerPresented {
        epoch: WorkerEpoch,
        seq: u64,
    },
    WorkerFailed {
        epoch: WorkerEpoch,
        reason: FailureReason,
    },
    /// Controlled lock-acquisition worker fence: retire the current worker and
    /// advance to a fresh epoch without counting a failure or restart attempt.
    /// Used when a lock request arrives while the old epoch still has queued
    /// unlocked content that could otherwise be published after the request.
    WorkerFence {
        epoch: WorkerEpoch,
    },
}

/// Effects the authority must execute. Effects never carry pixel payloads or
/// protocol handles; the authority resolves snapshot ids and callback objects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Committed {
        seq: u64,
    },
    SendPresent {
        seq: u64,
        layer: Layer,
    },
    SendRemove {
        seq: u64,
        surface: SurfaceKey,
    },
    /// Apply the complete ordered visible scene atomically in the worker and
    /// compose/publish at most one frame for it.
    SendScene {
        seq: u64,
        layers: Vec<Layer>,
    },
    CompleteCallbacks {
        seq: u64,
    },
    ReleaseSnapshot(SnapshotId),
    SendHello {
        epoch: WorkerEpoch,
        seq: u64,
        layers: Vec<Layer>,
    },
    SpawnWorker {
        epoch: WorkerEpoch,
        attempt: u32,
        backoff_ms: u64,
    },
    InvalidateOutput {
        epoch: WorkerEpoch,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InFlight {
    pub snapshot: SnapshotId,
    pub surface: SurfaceKey,
    pub generation: u64,
    pub scene_generation: u64,
}

/// In-progress restoration of a restarted worker. `watermark` is the highest
/// sequence allocated before the restoration `Hello` snapshot was captured;
/// only those pending callbacks are satisfied by the restored frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restoration {
    pub seq: u64,
    pub watermark: u64,
    /// Accepted visible scene generation captured by the restoration `Hello`.
    pub scene_generation: u64,
}

/// One accepted atomic visible-scene transaction awaiting worker completion.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SceneInFlight {
    generation: u64,
    snapshots: Vec<SnapshotId>,
    callbacks: Vec<u64>,
}

/// Single coalesced WM scene transaction deferred while a restoration `Hello`
/// is in flight. Repeated transitions replace `layers`/`generation` and bound
/// the callback list by the global pending-callback limit.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingScene {
    layers: Vec<Layer>,
    generation: u64,
    callbacks: Vec<u64>,
}

/// A commit accepted while restoration was in flight, after the `Hello`
/// snapshot was sent. It is presented once the restored frame completes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PendingPresent {
    pub seq: u64,
    pub layer: Layer,
}

/// Deterministic, single-writer session core.
#[derive(Debug)]
pub struct SessionCore {
    pub epoch: WorkerEpoch,
    pub phase: WorkerPhase,
    pub scene: BTreeMap<SurfaceKey, Layer>,
    /// Subset of `scene` currently presented to the worker (all scene entries
    /// in unmanaged mode; only the current workspace's windows in WM mode).
    pub visible: BTreeSet<SurfaceKey>,
    /// Accepted WM visible order (used to detect order-only changes and to
    /// derive complete scene targets deterministically).
    visible_order: Vec<SurfaceKey>,
    /// Accepted atomic visible-scene target generation and last presentation
    /// acknowledgement observed from a worker.
    pub scene_generation: u64,
    pub scene_acked_generation: u64,
    pub scene_coalesced: u64,
    /// Geometry-only visible layer updates deferred until restoration completes.
    restore_synth: BTreeMap<SurfaceKey, Layer>,
    in_flight: BTreeMap<u64, InFlight>,
    scene_in_flight: BTreeMap<u64, SceneInFlight>,
    pending_scene: Option<PendingScene>,
    /// True while the authority owns a granted/pending/lost session lock. Lock
    /// scene keys are tracked separately from retained ordinary scene entries.
    lock_active: bool,
    /// Scene keys currently belonging to the lock overlay scene (secure blank
    /// plus committed lock surface layers). Ordinary keys never appear here.
    lock_keys: BTreeSet<SurfaceKey>,
    /// Single coalesced lock/unlock scene deferred in Running because the
    /// in-flight budget was full. Bounded: newer lock/unlock scenes replace
    /// `layers`/`generation` and only callback sequence ids accumulate.
    pending_override_scene: Option<PendingScene>,
    uncompleted: BTreeSet<u64>,
    pending_removes: BTreeSet<u64>,
    restore: Option<Restoration>,
    restore_commits: Vec<PendingPresent>,
    restore_removes: Vec<SurfaceKey>,
    next_seq: u64,
    pub accepted_total: u64,
    pub active: BTreeSet<ConnectionId>,
    pub commits: u64,
    pub presented_seq: u64,
    pub stale_rejected: u64,
    pub duplicates_ignored: u64,
    pub restart_attempts: u32,
    pub consecutive_failures: u32,
    pub last_failure: Option<FailureReason>,
}

impl SessionCore {
    pub fn new(initial_epoch: WorkerEpoch) -> Self {
        Self {
            epoch: initial_epoch,
            phase: WorkerPhase::Starting,
            scene: BTreeMap::new(),
            visible: BTreeSet::new(),
            visible_order: Vec::new(),
            scene_generation: 0,
            scene_acked_generation: 0,
            scene_coalesced: 0,
            scene_in_flight: BTreeMap::new(),
            pending_scene: None,
            lock_active: false,
            lock_keys: BTreeSet::new(),
            pending_override_scene: None,
            restore_synth: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            uncompleted: BTreeSet::new(),
            pending_removes: BTreeSet::new(),
            restore: None,
            restore_commits: Vec::new(),
            restore_removes: Vec::new(),
            next_seq: 1,
            accepted_total: 0,
            active: BTreeSet::new(),
            commits: 0,
            presented_seq: 0,
            stale_rejected: 0,
            duplicates_ignored: 0,
            restart_attempts: 0,
            consecutive_failures: 0,
            last_failure: None,
        }
    }

    fn alloc_seq(&mut self) -> Result<u64, StateError> {
        let seq = self.next_seq;
        self.next_seq = seq.checked_add(1).ok_or(StateError::SequenceExhausted)?;
        Ok(seq)
    }

    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len() + self.scene_in_flight.len()
    }

    /// True while a single coalesced WM scene transaction is deferred behind
    /// an in-flight restoration `Hello`.
    pub fn scene_pending(&self) -> bool {
        self.pending_scene.is_some()
    }

    pub fn pending_scene_callbacks(&self) -> usize {
        self.pending_scene
            .as_ref()
            .map(|p| p.callbacks.len())
            .unwrap_or(0)
    }

    pub fn lock_active(&self) -> bool {
        self.lock_active
    }

    pub fn lock_key_count(&self) -> usize {
        self.lock_keys.len()
    }

    pub fn is_lock_scene_key(&self, key: SurfaceKey) -> bool {
        self.lock_keys.contains(&key)
    }

    pub fn override_scene_pending(&self) -> bool {
        self.pending_override_scene.is_some()
    }

    fn regular_scene_len(&self) -> usize {
        self.scene
            .keys()
            .filter(|key| !self.lock_keys.contains(key))
            .count()
    }

    pub fn pending_callbacks(&self) -> usize {
        self.uncompleted.len()
    }

    pub fn restore_in_progress(&self) -> bool {
        self.restore.is_some()
    }

    /// True if `seq` is a currently pending completion for the current epoch:
    /// the active restoration `Hello`, an in-flight presentation, or a removal
    /// acknowledgement. Unknown, duplicate or stale sequences are not pending.
    pub fn awaits_completion(&self, seq: u64) -> bool {
        (self.phase == WorkerPhase::Recovering && self.restore.map(|r| r.seq) == Some(seq))
            || self.in_flight.contains_key(&seq)
            || self.scene_in_flight.contains_key(&seq)
            || self.pending_removes.contains(&seq)
    }

    /// Highest sequence covered by the in-progress restoration `Hello`, if any.
    pub fn restore_watermark(&self) -> Option<u64> {
        self.restore.map(|r| r.watermark)
    }

    pub fn pending_removes(&self) -> usize {
        self.pending_removes.len()
    }

    pub fn pending_restore_commits(&self) -> usize {
        self.restore_commits.len()
    }

    /// Complete visible layer set in the authority's explicit stacking order
    /// (bottom to top). WM transactions carry the WM window order; the
    /// unmanaged mode keeps the documented deterministic ascending
    /// `SurfaceKey` convention. Used for `Hello` restoration, the in-process
    /// presenter and tests.
    pub fn visible_layers_ordered(&self) -> Vec<Layer> {
        if !self.visible_order.is_empty() {
            return self
                .visible_order
                .iter()
                .filter(|key| self.visible.contains(key))
                .filter_map(|key| self.scene.get(key).copied())
                .collect();
        }
        self.scene
            .iter()
            .filter(|(key, _)| self.visible.contains(key))
            .map(|(_, layer)| *layer)
            .collect()
    }

    /// Explicit stacking index (bottom = 0) of a visible surface, if present.
    pub fn visible_stack_index(&self, surface: SurfaceKey) -> Option<u32> {
        if !self.visible_order.is_empty() {
            let mut index = 0u32;
            for key in &self.visible_order {
                if !self.visible.contains(key) {
                    continue;
                }
                if *key == surface {
                    return Some(index);
                }
                index = index.saturating_add(1);
            }
            return None;
        }
        let mut index = 0u32;
        for key in self.scene.keys() {
            if !self.visible.contains(key) {
                continue;
            }
            if *key == surface {
                return Some(index);
            }
            index = index.saturating_add(1);
        }
        None
    }

    fn for_each_pending_reader(&self, f: &mut dyn FnMut(SnapshotId)) {
        self.in_flight.values().for_each(|u| f(u.snapshot));
        for scene in self.scene_in_flight.values() {
            scene.snapshots.iter().for_each(|&s| f(s));
        }
        for pending in [&self.pending_scene, &self.pending_override_scene] {
            if let Some(pending) = pending.as_ref() {
                pending.layers.iter().for_each(|l| f(l.snapshot));
            }
        }
        let commits = &self.restore_commits;
        commits.iter().for_each(|p| f(p.layer.snapshot));
        self.restore_synth.values().for_each(|l| f(l.snapshot));
    }

    fn pending_readers_refer(&self, snapshot: SnapshotId) -> bool {
        let mut found = false;
        self.for_each_pending_reader(&mut |id| found |= id == snapshot);
        found
    }

    /// True when no in-flight/pending presentation, restoration, deferred
    /// scene or unaccounted pending callback can still read `snapshot`. The
    /// accepted `scene` entry for the owning surface is checked separately by
    /// the caller and is not itself a reader.
    pub fn snapshot_rewrite_readers_clear(&self, snapshot: SnapshotId) -> bool {
        !self.pending_readers_refer(snapshot)
            && self.uncompleted.iter().all(|seq| {
                self.in_flight
                    .get(seq)
                    .is_some_and(|u| u.snapshot != snapshot)
                    || self
                        .scene_in_flight
                        .get(seq)
                        .is_some_and(|s| !s.snapshots.contains(&snapshot))
            })
    }

    /// Snapshots still referenced by the scene, an in-flight use or an
    /// intervening commit waiting to be presented after restoration.
    pub fn live_snapshots(&self) -> BTreeSet<SnapshotId> {
        let mut live: BTreeSet<SnapshotId> = self.scene.values().map(|l| l.snapshot).collect();
        self.for_each_pending_reader(&mut |snapshot| {
            live.insert(snapshot);
        });
        live
    }

    fn snapshot_referenced(&self, snapshot: SnapshotId) -> bool {
        self.scene.values().any(|l| l.snapshot == snapshot) || self.pending_readers_refer(snapshot)
    }

    /// Deterministic, bounded backoff for replacement workers.
    pub fn backoff_ms(attempt: u32) -> u64 {
        match attempt {
            0 | 1 => 0,
            2 => 25,
            3 => 50,
            4 => 100,
            _ => 200,
        }
    }

    pub fn reduce(&mut self, event: Event) -> Result<Vec<Effect>, StateError> {
        let mut effects = Vec::new();
        match event {
            Event::AcceptConnection { connection } => {
                self.accepted_total = self
                    .accepted_total
                    .checked_add(1)
                    .ok_or(StateError::SequenceExhausted)?;
                self.active.insert(connection);
            }
            Event::DisconnectConnection { connection } => {
                self.active.remove(&connection);
            }
            Event::Commit { layer } => {
                if self.lock_active || self.pending_override_scene.is_some() {
                    return Err(StateError::Locked);
                }
                layer.validate()?;
                if !self.scene.contains_key(&layer.surface)
                    && self.regular_scene_len() >= MAX_LAYERS
                {
                    return Err(StateError::LayerLimit);
                }
                let restoring = self.restore.is_some();
                if (self.phase == WorkerPhase::Running || restoring)
                    && self.in_flight.len() + self.restore_commits.len() >= MAX_IN_FLIGHT
                {
                    return Err(StateError::InFlightFull);
                }
                if self.uncompleted.len() >= MAX_PENDING_CALLBACKS {
                    return Err(StateError::PendingCallbacksFull);
                }
                let seq = self.alloc_seq()?;
                let old = self.scene.insert(layer.surface, layer);
                self.visible.insert(layer.surface);
                if !self.visible_order.is_empty() && !self.visible_order.contains(&layer.surface) {
                    let at = self
                        .visible_order
                        .partition_point(|key| *key < layer.surface);
                    self.visible_order.insert(at, layer.surface);
                }
                self.commits += 1;
                self.uncompleted.insert(seq);
                effects.push(Effect::Committed { seq });
                if self.phase == WorkerPhase::Running {
                    self.in_flight.insert(
                        seq,
                        InFlight {
                            snapshot: layer.snapshot,
                            surface: layer.surface,
                            generation: layer.generation,
                            scene_generation: 0,
                        },
                    );
                    effects.push(Effect::SendPresent { seq, layer });
                } else if restoring {
                    // The restoration Hello already captured an earlier scene
                    // and watermark. This commit is not in that frame; keep it
                    // queued and present it only after restoration completes.
                    self.restore_commits.push(PendingPresent { seq, layer });
                    self.restore_removes.retain(|s| *s != layer.surface);
                }
                if let Some(old) = old {
                    if old.snapshot != layer.snapshot && !self.snapshot_referenced(old.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(old.snapshot));
                    }
                }
            }
            Event::RemoveSurface { surface } => {
                let was_visible = self.visible.remove(&surface);
                self.visible_order.retain(|key| *key != surface);
                self.restore_synth.remove(&surface);
                if let Some(old) = self.scene.remove(&surface) {
                    if was_visible {
                        if self.phase == WorkerPhase::Running {
                            let seq = self.alloc_seq()?;
                            self.pending_removes.insert(seq);
                            effects.push(Effect::SendRemove { seq, surface });
                        } else if self.restore.is_some() && !self.restore_removes.contains(&surface)
                        {
                            self.restore_removes.push(surface);
                        }
                    }
                    if !self.snapshot_referenced(old.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(old.snapshot));
                    }
                }
            }
            Event::WmTransaction {
                commits,
                remove,
                visible,
                callback_pending,
            } => {
                let effects =
                    self.apply_wm_transaction(commits, remove, visible, callback_pending)?;
                return Ok(effects);
            }
            Event::LockScene {
                commit,
                visible,
                callback_pending,
            } => {
                let effects = self.apply_lock_scene(commit, visible, callback_pending)?;
                return Ok(effects);
            }
            Event::UnlockScene { visible } => {
                let effects = self.apply_unlock_scene(visible)?;
                return Ok(effects);
            }
            Event::RetainCommit { layer } => {
                layer.validate()?;
                if !self.lock_active {
                    return Err(StateError::InvalidGeometry);
                }
                if self.lock_keys.contains(&layer.surface) {
                    return Err(StateError::InvalidGeometry);
                }
                if !self.scene.contains_key(&layer.surface)
                    && self.regular_scene_len() >= MAX_LAYERS
                {
                    return Err(StateError::LayerLimit);
                }
                let old = self.scene.insert(layer.surface, layer);
                self.commits = self.commits.saturating_add(1);
                if let Some(old) = old {
                    if old.snapshot != layer.snapshot && !self.snapshot_referenced(old.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(old.snapshot));
                    }
                }
            }
            Event::RetainCommits { layers, remove } => {
                if !self.lock_active {
                    return Err(StateError::InvalidGeometry);
                }
                if layers.len() > MAX_LAYERS || remove.len() > MAX_LAYERS {
                    return Err(StateError::LayerLimit);
                }
                let mut remove_set = BTreeSet::new();
                for surface in &remove {
                    if !remove_set.insert(*surface) || self.lock_keys.contains(surface) {
                        return Err(StateError::InvalidGeometry);
                    }
                }
                let mut seen = BTreeSet::new();
                let mut new_keys = BTreeSet::new();
                for layer in &layers {
                    layer.validate()?;
                    if self.lock_keys.contains(&layer.surface)
                        || remove_set.contains(&layer.surface)
                        || !seen.insert(layer.surface)
                    {
                        return Err(StateError::InvalidGeometry);
                    }
                    if !self.scene.contains_key(&layer.surface) {
                        new_keys.insert(layer.surface);
                    }
                }
                let remove_present = remove_set
                    .iter()
                    .filter(|surface| self.scene.contains_key(surface))
                    .count();
                if self
                    .regular_scene_len()
                    .saturating_sub(remove_present)
                    .saturating_add(new_keys.len())
                    > MAX_LAYERS
                {
                    return Err(StateError::LayerLimit);
                }
                // All validation passed: apply the complete batch atomically.
                let mut old_snapshots = BTreeSet::new();
                for surface in remove {
                    if let Some(old) = self.scene.remove(&surface) {
                        old_snapshots.insert(old.snapshot);
                    }
                    self.visible.remove(&surface);
                    self.restore_synth.remove(&surface);
                    self.restore_removes.retain(|key| *key != surface);
                }
                for layer in layers {
                    let old = self.scene.insert(layer.surface, layer);
                    self.commits = self.commits.saturating_add(1);
                    self.restore_synth.remove(&layer.surface);
                    if let Some(old) = old {
                        old_snapshots.insert(old.snapshot);
                    }
                }
                for snapshot in old_snapshots {
                    if !self.snapshot_referenced(snapshot) {
                        effects.push(Effect::ReleaseSnapshot(snapshot));
                    }
                }
            }
            Event::WorkerFence { epoch } => {
                if epoch != self.epoch {
                    return Ok(effects);
                }
                let mut releasable = BTreeSet::new();
                let old_in_flight: Vec<InFlight> = self.in_flight.values().copied().collect();
                let old_scene_in_flight: Vec<SceneInFlight> =
                    self.scene_in_flight.values().cloned().collect();
                let old_pending: Vec<PendingPresent> = std::mem::take(&mut self.restore_commits);
                let old_synth: Vec<Layer> = std::mem::take(&mut self.restore_synth)
                    .into_values()
                    .collect();
                let old_pending_scene = self.pending_scene.take();
                let old_override = self.pending_override_scene.take();
                self.restore = None;
                self.restore_removes.clear();
                self.pending_removes.clear();
                self.in_flight.clear();
                self.scene_in_flight.clear();
                for snapshot in old_in_flight
                    .iter()
                    .map(|u| u.snapshot)
                    .chain(
                        old_scene_in_flight
                            .iter()
                            .flat_map(|s| s.snapshots.iter().copied()),
                    )
                    .chain(old_pending.iter().map(|p| p.layer.snapshot))
                    .chain(old_synth.iter().map(|l| l.snapshot))
                    .chain(
                        old_pending_scene
                            .iter()
                            .flat_map(|p| p.layers.iter().map(|l| l.snapshot)),
                    )
                    .chain(
                        old_override
                            .iter()
                            .flat_map(|p| p.layers.iter().map(|l| l.snapshot)),
                    )
                {
                    if !self.snapshot_referenced(snapshot) {
                        releasable.insert(snapshot);
                    }
                }
                let new_epoch = match self.epoch.0.checked_add(1) {
                    Some(next) => WorkerEpoch(next),
                    None => {
                        self.phase = WorkerPhase::Degraded;
                        effects.push(Effect::InvalidateOutput { epoch: self.epoch });
                        return Ok(effects);
                    }
                };
                self.epoch = new_epoch;
                self.phase = WorkerPhase::Recovering;
                effects.push(Effect::InvalidateOutput { epoch: new_epoch });
                effects.push(Effect::SpawnWorker {
                    epoch: new_epoch,
                    attempt: 0,
                    backoff_ms: 0,
                });
                for snapshot in releasable {
                    effects.push(Effect::ReleaseSnapshot(snapshot));
                }
            }
            Event::WorkerReady { epoch } => {
                if epoch != self.epoch {
                    self.stale_rejected += 1;
                    return Ok(effects);
                }
                if matches!(self.phase, WorkerPhase::Starting | WorkerPhase::Recovering) {
                    // A fresh Hello supersedes any earlier restoration capture;
                    // queued intervening commits are now part of the scene.
                    let mut superseded: BTreeSet<SnapshotId> = self
                        .restore_commits
                        .iter()
                        .map(|p| p.layer.snapshot)
                        .collect();
                    if let Some(pending) = self.pending_scene.take() {
                        superseded.extend(pending.layers.iter().map(|l| l.snapshot));
                    }
                    if let Some(pending) = self.pending_override_scene.take() {
                        superseded.extend(pending.layers.iter().map(|l| l.snapshot));
                    }
                    self.restore_commits.clear();
                    self.restore_removes.clear();
                    self.restore_synth.clear();
                    self.pending_removes.clear();
                    let watermark = self.next_seq.saturating_sub(1);
                    let seq = self.alloc_seq()?;
                    self.restore = Some(Restoration {
                        seq,
                        watermark,
                        scene_generation: self.scene_generation,
                    });
                    self.phase = WorkerPhase::Recovering;
                    let layers = self.visible_layers_ordered();
                    effects.push(Effect::SendHello { epoch, seq, layers });
                    for snapshot in superseded {
                        if !self.snapshot_referenced(snapshot) {
                            effects.push(Effect::ReleaseSnapshot(snapshot));
                        }
                    }
                }
            }
            Event::WorkerPresented { epoch, seq } => {
                if epoch != self.epoch {
                    self.stale_rejected += 1;
                    return Ok(effects);
                }
                let active_restore = self
                    .restore
                    .filter(|r| r.seq == seq && self.phase == WorkerPhase::Recovering);
                if let Some(restoration) = active_restore {
                    self.restore = None;
                    self.phase = WorkerPhase::Running;
                    self.consecutive_failures = 0;
                    self.presented_seq = self.presented_seq.max(seq);
                    // Only commits covered by the restoration Hello's watermark
                    // are satisfied by the restored frame.
                    let covered: Vec<u64> = self
                        .uncompleted
                        .range(..=restoration.watermark)
                        .copied()
                        .collect();
                    for pending_seq in covered {
                        self.uncompleted.remove(&pending_seq);
                        effects.push(Effect::CompleteCallbacks { seq: pending_seq });
                    }
                    // Intervening commits are presented after the restored
                    // frame, keeping their callbacks pending until then.
                    let pending = std::mem::take(&mut self.restore_commits);
                    for PendingPresent { seq: pseq, layer } in pending {
                        self.in_flight.insert(
                            pseq,
                            InFlight {
                                snapshot: layer.snapshot,
                                surface: layer.surface,
                                generation: layer.generation,
                                scene_generation: 0,
                            },
                        );
                        effects.push(Effect::SendPresent { seq: pseq, layer });
                    }
                    // WM geometry-only updates deferred during restoration are
                    // sent after queued commit presents and before removals.
                    let synth = std::mem::take(&mut self.restore_synth);
                    for (surface, layer) in synth {
                        if self.visible.contains(&surface)
                            && self.scene.get(&surface) == Some(&layer)
                        {
                            let sseq = self.alloc_seq()?;
                            self.in_flight.insert(
                                sseq,
                                InFlight {
                                    snapshot: layer.snapshot,
                                    surface: layer.surface,
                                    generation: layer.generation,
                                    scene_generation: 0,
                                },
                            );
                            effects.push(Effect::SendPresent { seq: sseq, layer });
                        }
                    }
                    // Removals observed during restoration are reconciled
                    // against the current visible set after pending presents.
                    let removes = std::mem::take(&mut self.restore_removes);
                    for surface in removes {
                        if !self.visible.contains(&surface) {
                            let rseq = self.alloc_seq()?;
                            self.pending_removes.insert(rseq);
                            effects.push(Effect::SendRemove { seq: rseq, surface });
                        }
                    }
                    // A coalesced WM scene transaction accepted while the Hello
                    // was in flight is presented as one atomic scene now, after
                    // the restored frame. Its callback sequence numbers are above
                    // the Hello watermark and complete on this scene's ack.
                    self.scene_acked_generation = self
                        .scene_acked_generation
                        .max(restoration.scene_generation);
                    if let Some(pending) = self.pending_scene.take() {
                        let seq = self.alloc_seq()?;
                        let snapshots: Vec<SnapshotId> = pending
                            .layers
                            .iter()
                            .map(|l| l.snapshot)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect();
                        self.scene_in_flight.insert(
                            seq,
                            SceneInFlight {
                                generation: pending.generation,
                                snapshots,
                                callbacks: pending.callbacks,
                            },
                        );
                        effects.push(Effect::SendScene {
                            seq,
                            layers: pending.layers,
                        });
                    }
                } else if let Some(scene_use) = self.scene_in_flight.remove(&seq) {
                    self.presented_seq = self.presented_seq.max(seq);
                    self.scene_acked_generation =
                        self.scene_acked_generation.max(scene_use.generation);
                    for callback in scene_use.callbacks {
                        if self.uncompleted.remove(&callback) {
                            effects.push(Effect::CompleteCallbacks { seq: callback });
                        }
                    }
                    for snapshot in scene_use.snapshots {
                        if !self.snapshot_referenced(snapshot) {
                            effects.push(Effect::ReleaseSnapshot(snapshot));
                        }
                    }
                } else if let Some(use_) = self.in_flight.remove(&seq) {
                    self.scene_acked_generation =
                        self.scene_acked_generation.max(use_.scene_generation);
                    self.presented_seq = self.presented_seq.max(seq);
                    if self.uncompleted.remove(&seq) {
                        effects.push(Effect::CompleteCallbacks { seq });
                    }
                    if !self.snapshot_referenced(use_.snapshot) {
                        effects.push(Effect::ReleaseSnapshot(use_.snapshot));
                    }
                } else if self.pending_removes.remove(&seq) {
                    // Removal acknowledgement; no callback is associated with it.
                    // It still advances the worker acknowledgement watermark.
                    self.presented_seq = self.presented_seq.max(seq);
                } else {
                    // Duplicate, unknown or out-of-order completion: idempotent.
                    self.duplicates_ignored += 1;
                }
                self.flush_pending_override(&mut effects)?;
            }
            Event::WorkerFailed { epoch, reason } => {
                if epoch != self.epoch {
                    self.stale_rejected += 1;
                    return Ok(effects);
                }
                self.last_failure = Some(reason);
                self.restore = None;
                let old_in_flight: Vec<InFlight> = self.in_flight.values().copied().collect();
                let old_scene_in_flight: Vec<SceneInFlight> =
                    self.scene_in_flight.values().cloned().collect();
                let old_pending: Vec<PendingPresent> = std::mem::take(&mut self.restore_commits);
                let old_synth: Vec<Layer> = std::mem::take(&mut self.restore_synth)
                    .into_values()
                    .collect();
                let old_pending_scene = self.pending_scene.take();
                let old_override = self.pending_override_scene.take();
                self.restore_removes.clear();
                self.pending_removes.clear();
                self.in_flight.clear();
                self.scene_in_flight.clear();
                // Scene snapshots stay alive for restoration; retired uses are
                // released once nothing else references them.
                let mut releasable = BTreeSet::new();
                for snapshot in old_in_flight
                    .iter()
                    .map(|u| u.snapshot)
                    .chain(
                        old_scene_in_flight
                            .iter()
                            .flat_map(|s| s.snapshots.iter().copied()),
                    )
                    .chain(old_pending.iter().map(|p| p.layer.snapshot))
                    .chain(old_synth.iter().map(|l| l.snapshot))
                    .chain(
                        old_pending_scene
                            .iter()
                            .flat_map(|p| p.layers.iter().map(|l| l.snapshot)),
                    )
                    .chain(
                        old_override
                            .iter()
                            .flat_map(|p| p.layers.iter().map(|l| l.snapshot)),
                    )
                {
                    if !self.snapshot_referenced(snapshot) {
                        releasable.insert(snapshot);
                    }
                }
                if reason == FailureReason::PresenterClosed {
                    self.phase = WorkerPhase::Degraded;
                    for snapshot in releasable {
                        effects.push(Effect::ReleaseSnapshot(snapshot));
                    }
                    return Ok(effects);
                }
                let new_epoch = match self.epoch.0.checked_add(1) {
                    Some(next) => WorkerEpoch(next),
                    None => {
                        self.phase = WorkerPhase::Degraded;
                        effects.push(Effect::InvalidateOutput { epoch: self.epoch });
                        return Ok(effects);
                    }
                };
                self.epoch = new_epoch;
                self.consecutive_failures = self.consecutive_failures.saturating_add(1);
                effects.push(Effect::InvalidateOutput { epoch: new_epoch });
                if self.consecutive_failures > MAX_RESTART_ATTEMPTS {
                    self.phase = WorkerPhase::Degraded;
                } else {
                    self.phase = WorkerPhase::Recovering;
                    self.restart_attempts = self.restart_attempts.saturating_add(1);
                    effects.push(Effect::SpawnWorker {
                        epoch: new_epoch,
                        attempt: self.consecutive_failures,
                        backoff_ms: Self::backoff_ms(self.consecutive_failures),
                    });
                }
                for snapshot in releasable {
                    effects.push(Effect::ReleaseSnapshot(snapshot));
                }
            }
        }
        Ok(effects)
    }

    /// Atomic WM layout/visibility/commit transaction. `visible` is the
    /// complete ordered target visible layer set; `commit` optionally inserts
    /// or updates one retained scene layer and `remove` optionally retires one
    /// retained scene entry. Validation and admission cover the whole target
    /// before any state is mutated, so a rejected transaction leaves the
    /// scene, visibility, generation, callbacks and worker obligations exactly
    /// as they were. An accepted visible change advances `scene_generation`
    /// once and emits a single `SendScene` (or one coalesced deferred scene
    /// while a restoration `Hello` is in flight). Hidden-only commits/removals
    /// update retained scene state without a generation bump, worker effect or
    /// callback sequence.
    fn apply_wm_transaction(
        &mut self,
        commits: Vec<Layer>,
        remove: Vec<SurfaceKey>,
        visible: Vec<Layer>,
        callback_pending: bool,
    ) -> Result<Vec<Effect>, StateError> {
        if self.lock_active || self.pending_override_scene.is_some() {
            return Err(StateError::Locked);
        }
        let mut effects = Vec::new();
        if visible.len() > MAX_LAYERS || remove.len() > MAX_LAYERS || commits.len() > MAX_LAYERS {
            return Err(StateError::LayerLimit);
        }
        let mut remove_set = BTreeSet::new();
        for surface in &remove {
            if !remove_set.insert(*surface) {
                return Err(StateError::InvalidGeometry);
            }
        }
        let mut commit_map = BTreeMap::new();
        for layer in &commits {
            layer.validate()?;
            if remove_set.contains(&layer.surface)
                || self.lock_keys.contains(&layer.surface)
                || commit_map.insert(layer.surface, *layer).is_some()
            {
                return Err(StateError::InvalidGeometry);
            }
        }
        let mut desired_keys = BTreeSet::new();
        for layer in &visible {
            layer.validate()?;
            if !desired_keys.insert(layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
        }
        if callback_pending {
            let Some(commit_layer) = commits.first() else {
                return Err(StateError::InvalidGeometry);
            };
            if !desired_keys.contains(&commit_layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
        }
        let remove_present = remove_set
            .iter()
            .filter(|surface| self.scene.contains_key(surface) && !self.lock_keys.contains(surface))
            .count();
        let commit_new = commits
            .iter()
            .filter(|c| {
                !self.scene.contains_key(&c.surface) && !self.lock_keys.contains(&c.surface)
            })
            .count();
        let new_len = self.regular_scene_len() - remove_present + commit_new;
        if new_len > MAX_LAYERS {
            return Err(StateError::LayerLimit);
        }
        for layer in &visible {
            if remove_set.contains(&layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
            let reference = match commit_map.get(&layer.surface) {
                Some(commit_layer) => *commit_layer,
                None => match self.scene.get(&layer.surface) {
                    Some(existing) if !remove_set.contains(&layer.surface) => *existing,
                    _ => return Err(StateError::InvalidGeometry),
                },
            };
            if reference.snapshot != layer.snapshot
                || reference.width != layer.width
                || reference.height != layer.height
                || reference.generation != layer.generation
                || reference.format != layer.format
            {
                return Err(StateError::InvalidGeometry);
            }
        }
        let old_order: Vec<SurfaceKey> = if self.visible_order.is_empty() {
            self.visible.iter().copied().collect()
        } else {
            self.visible_order.clone()
        };
        let desired_order: Vec<SurfaceKey> = visible.iter().map(|l| l.surface).collect();
        let mut visible_changed = old_order != desired_order;
        let mut changed_layer = None;
        let mut changed_count = 0u8;
        if !visible_changed {
            for layer in &visible {
                if self.scene.get(&layer.surface) != Some(layer) {
                    visible_changed = true;
                    changed_count = changed_count.saturating_add(1);
                    if changed_count == 1 {
                        changed_layer = Some(*layer);
                    }
                }
            }
        }
        if callback_pending {
            visible_changed = true;
        }
        let present_only = (self.phase == WorkerPhase::Running
            && commits.len() == 1
            && remove_set.is_empty()
            && old_order == desired_order
            && self.visible == desired_keys
            && changed_count == 1
            && changed_layer.is_some_and(|layer| layer.surface == commits[0].surface))
        .then_some(())
        .and(changed_layer);
        if callback_pending && self.uncompleted.len() >= MAX_PENDING_CALLBACKS {
            return Err(StateError::PendingCallbacksFull);
        }
        let restoring = self.phase == WorkerPhase::Recovering && self.restore.is_some();
        // Pre-check sequence availability and admission before mutating state.
        let alloc_count = match self.phase {
            WorkerPhase::Running if visible_changed => 1,
            WorkerPhase::Recovering if restoring => usize::from(callback_pending),
            _ => usize::from(callback_pending && visible_changed),
        };
        if alloc_count > 0 && self.next_seq.checked_add(alloc_count as u64).is_none() {
            return Err(StateError::SequenceExhausted);
        }
        if self.phase == WorkerPhase::Running
            && visible_changed
            && self.in_flight_len() >= MAX_IN_FLIGHT
        {
            return Err(StateError::InFlightFull);
        }

        // All-or-nothing state mutation begins after admission succeeded.
        let mut old_snapshots = BTreeSet::new();
        for surface in remove {
            if let Some(old) = self.scene.remove(&surface) {
                old_snapshots.insert(old.snapshot);
            }
            self.visible.remove(&surface);
            self.restore_synth.remove(&surface);
            self.restore_removes.retain(|s| *s != surface);
        }
        for layer in &commits {
            let old = self.scene.insert(layer.surface, *layer);
            self.commits = self.commits.saturating_add(1);
            self.restore_synth.remove(&layer.surface);
            if let Some(old) = old {
                old_snapshots.insert(old.snapshot);
            }
        }
        for layer in &visible {
            self.scene.insert(layer.surface, *layer);
        }
        self.visible = desired_keys;
        self.visible_order = desired_order;
        if visible_changed {
            self.scene_generation = self
                .scene_generation
                .checked_add(1)
                .ok_or(StateError::SequenceExhausted)?;
        }
        let generation = self.scene_generation;
        match self.phase {
            WorkerPhase::Running => {
                if visible_changed {
                    let seq = self.alloc_seq()?;
                    if let Some(layer) = present_only {
                        if callback_pending {
                            self.uncompleted.insert(seq);
                            effects.push(Effect::Committed { seq });
                        }
                        self.in_flight.insert(
                            seq,
                            InFlight {
                                snapshot: layer.snapshot,
                                surface: layer.surface,
                                generation: layer.generation,
                                scene_generation: generation,
                            },
                        );
                        effects.push(Effect::SendPresent { seq, layer });
                    } else {
                        let mut callbacks = Vec::new();
                        if callback_pending {
                            self.uncompleted.insert(seq);
                            effects.push(Effect::Committed { seq });
                            callbacks.push(seq);
                        }
                        let snapshots: Vec<SnapshotId> = visible
                            .iter()
                            .map(|l| l.snapshot)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect();
                        self.scene_in_flight.insert(
                            seq,
                            SceneInFlight {
                                generation,
                                snapshots,
                                callbacks,
                            },
                        );
                        effects.push(Effect::SendScene {
                            seq,
                            layers: visible.clone(),
                        });
                    }
                }
            }
            WorkerPhase::Recovering if restoring => {
                if visible_changed {
                    let mut callbacks = Vec::new();
                    if callback_pending {
                        let seq = self.alloc_seq()?;
                        self.uncompleted.insert(seq);
                        effects.push(Effect::Committed { seq });
                        callbacks.push(seq);
                    }
                    match self.pending_scene.take() {
                        Some(mut pending) => {
                            self.scene_coalesced = self.scene_coalesced.saturating_add(1);
                            pending.layers = visible.clone();
                            pending.generation = generation;
                            pending.callbacks.extend(callbacks);
                            self.pending_scene = Some(pending);
                        }
                        None => {
                            self.pending_scene = Some(PendingScene {
                                layers: visible.clone(),
                                generation,
                                callbacks,
                            });
                        }
                    }
                }
            }
            _ => {
                if callback_pending && visible_changed {
                    let seq = self.alloc_seq()?;
                    self.uncompleted.insert(seq);
                    effects.push(Effect::Committed { seq });
                }
            }
        }
        for snapshot in old_snapshots {
            if !self.snapshot_referenced(snapshot) {
                effects.push(Effect::ReleaseSnapshot(snapshot));
            }
        }
        Ok(effects)
    }

    fn layer_ref_matches(a: &Layer, b: &Layer) -> bool {
        a.snapshot == b.snapshot
            && a.width == b.width
            && a.height == b.height
            && a.generation == b.generation
            && a.format == b.format
    }

    /// Lock-mode complete secure-scene replacement. Ordinary retained scene
    /// entries remain in `scene` but hidden; only `lock_keys` are visible and
    /// presented. A full in-flight budget in Running coalesces into one bounded
    /// pending override scene instead of rejecting the lock transition.
    fn apply_lock_scene(
        &mut self,
        commit: Option<Layer>,
        visible: Vec<Layer>,
        callback_pending: bool,
    ) -> Result<Vec<Effect>, StateError> {
        use crate::core::lock::MAX_LOCK_SCENE_LAYERS;
        let mut effects = Vec::new();
        if visible.len() > MAX_LOCK_SCENE_LAYERS {
            return Err(StateError::LayerLimit);
        }
        if let Some(layer) = commit {
            layer.validate_output()?;
        }
        let mut desired_keys = BTreeSet::new();
        for layer in &visible {
            layer.validate_output()?;
            if !desired_keys.insert(layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
            let reference = match commit {
                Some(commit_layer) if commit_layer.surface == layer.surface => commit_layer,
                _ => match self.scene.get(&layer.surface) {
                    Some(existing) if self.lock_keys.contains(&layer.surface) => *existing,
                    _ => return Err(StateError::InvalidGeometry),
                },
            };
            if !Self::layer_ref_matches(&reference, layer) {
                return Err(StateError::InvalidGeometry);
            }
        }
        if let Some(commit_layer) = commit {
            if !desired_keys.contains(&commit_layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
            if self.scene.contains_key(&commit_layer.surface)
                && !self.lock_keys.contains(&commit_layer.surface)
            {
                return Err(StateError::InvalidGeometry);
            }
        }
        if callback_pending && self.uncompleted.len() >= MAX_PENDING_CALLBACKS {
            return Err(StateError::PendingCallbacksFull);
        }
        let old_order: Vec<SurfaceKey> = self.visible_order.clone();
        let desired_order: Vec<SurfaceKey> = visible.iter().map(|l| l.surface).collect();
        let mut visible_changed = old_order != desired_order;
        if !visible_changed {
            for layer in &visible {
                if self.scene.get(&layer.surface) != Some(layer) {
                    visible_changed = true;
                    break;
                }
            }
        }
        if callback_pending {
            visible_changed = true;
        }
        let restoring = self.phase == WorkerPhase::Recovering && self.restore.is_some();
        let alloc_count = if self.phase == WorkerPhase::Running && visible_changed {
            if self.in_flight_len() >= MAX_IN_FLIGHT {
                usize::from(callback_pending)
            } else {
                1
            }
        } else {
            usize::from(callback_pending && visible_changed)
        };
        if alloc_count > 0 && self.next_seq.checked_add(alloc_count as u64).is_none() {
            return Err(StateError::SequenceExhausted);
        }
        let mut carried_callbacks = if visible_changed {
            self.pending_override_scene
                .take()
                .map(|pending| pending.callbacks)
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut candidate_snapshots = BTreeSet::new();
        let old_lock_keys = self.lock_keys.clone();
        for key in old_lock_keys.iter() {
            if !desired_keys.contains(key) {
                if let Some(old) = self.scene.remove(key) {
                    candidate_snapshots.insert(old.snapshot);
                }
            }
        }
        if let Some(layer) = commit {
            if let Some(old) = self.scene.insert(layer.surface, layer) {
                if old.snapshot != layer.snapshot {
                    candidate_snapshots.insert(old.snapshot);
                }
            }
        }
        for layer in &visible {
            if let Some(old) = self.scene.insert(layer.surface, *layer) {
                if old.snapshot != layer.snapshot {
                    candidate_snapshots.insert(old.snapshot);
                }
            }
        }
        self.visible = desired_keys.clone();
        self.visible_order = desired_order;
        self.lock_keys = desired_keys;
        self.lock_active = true;
        if visible_changed {
            self.scene_generation = self
                .scene_generation
                .checked_add(1)
                .ok_or(StateError::SequenceExhausted)?;
        }
        let generation = self.scene_generation;
        match self.phase {
            WorkerPhase::Running => {
                if visible_changed {
                    if self.in_flight_len() >= MAX_IN_FLIGHT {
                        let mut callbacks = std::mem::take(&mut carried_callbacks);
                        if callback_pending {
                            let seq = self.alloc_seq()?;
                            self.uncompleted.insert(seq);
                            effects.push(Effect::Committed { seq });
                            callbacks.push(seq);
                        }
                        match self.pending_override_scene.take() {
                            Some(mut pending) => {
                                pending.layers = visible.clone();
                                pending.generation = generation;
                                pending.callbacks.extend(callbacks);
                                self.pending_override_scene = Some(pending);
                            }
                            None => {
                                self.pending_override_scene = Some(PendingScene {
                                    layers: visible.clone(),
                                    generation,
                                    callbacks,
                                });
                            }
                        }
                    } else {
                        let seq = self.alloc_seq()?;
                        let mut callbacks = std::mem::take(&mut carried_callbacks);
                        if callback_pending {
                            self.uncompleted.insert(seq);
                            effects.push(Effect::Committed { seq });
                            callbacks.push(seq);
                        }
                        let snapshots: Vec<SnapshotId> = visible
                            .iter()
                            .map(|l| l.snapshot)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect();
                        self.scene_in_flight.insert(
                            seq,
                            SceneInFlight {
                                generation,
                                snapshots,
                                callbacks,
                            },
                        );
                        effects.push(Effect::SendScene {
                            seq,
                            layers: visible.clone(),
                        });
                    }
                }
            }
            WorkerPhase::Recovering if restoring => {
                if visible_changed {
                    let mut callbacks = std::mem::take(&mut carried_callbacks);
                    if callback_pending {
                        let seq = self.alloc_seq()?;
                        self.uncompleted.insert(seq);
                        effects.push(Effect::Committed { seq });
                        callbacks.push(seq);
                    }
                    match self.pending_scene.take() {
                        Some(mut pending) => {
                            self.scene_coalesced = self.scene_coalesced.saturating_add(1);
                            pending.layers = visible.clone();
                            pending.generation = generation;
                            pending.callbacks.extend(callbacks);
                            self.pending_scene = Some(pending);
                        }
                        None => {
                            self.pending_scene = Some(PendingScene {
                                layers: visible.clone(),
                                generation,
                                callbacks,
                            });
                        }
                    }
                }
            }
            _ => {
                if callback_pending && visible_changed {
                    let seq = self.alloc_seq()?;
                    self.uncompleted.insert(seq);
                    effects.push(Effect::Committed { seq });
                }
            }
        }
        for snapshot in candidate_snapshots {
            if !self.snapshot_referenced(snapshot) {
                effects.push(Effect::ReleaseSnapshot(snapshot));
            }
        }
        Ok(effects)
    }

    /// Unlock transition: remove every lock-scene entry from the retained scene
    /// and present the complete normal desktop visible set again.
    fn apply_unlock_scene(&mut self, visible: Vec<Layer>) -> Result<Vec<Effect>, StateError> {
        let mut effects = Vec::new();
        if visible.len() > MAX_LAYERS {
            return Err(StateError::LayerLimit);
        }
        let mut desired_keys = BTreeSet::new();
        for layer in &visible {
            layer.validate()?;
            if !desired_keys.insert(layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
            if self.lock_keys.contains(&layer.surface) {
                return Err(StateError::InvalidGeometry);
            }
            let Some(existing) = self.scene.get(&layer.surface) else {
                return Err(StateError::InvalidGeometry);
            };
            if !Self::layer_ref_matches(existing, layer) {
                return Err(StateError::InvalidGeometry);
            }
        }
        let old_order: Vec<SurfaceKey> = self.visible_order.clone();
        let desired_order: Vec<SurfaceKey> = visible.iter().map(|l| l.surface).collect();
        let mut visible_changed = old_order != desired_order;
        if !visible_changed {
            for layer in &visible {
                if self.scene.get(&layer.surface) != Some(layer) {
                    visible_changed = true;
                    break;
                }
            }
        }
        let restoring = self.phase == WorkerPhase::Recovering && self.restore.is_some();
        let alloc_count = if self.phase == WorkerPhase::Running && visible_changed {
            usize::from(self.in_flight_len() < MAX_IN_FLIGHT)
        } else {
            0
        };
        if alloc_count > 0 && self.next_seq.checked_add(alloc_count as u64).is_none() {
            return Err(StateError::SequenceExhausted);
        }
        let mut carried_callbacks = if visible_changed {
            self.pending_override_scene
                .take()
                .map(|pending| pending.callbacks)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mut candidate_snapshots = BTreeSet::new();
        let old_lock_keys = std::mem::take(&mut self.lock_keys);
        for key in old_lock_keys {
            if let Some(old) = self.scene.remove(&key) {
                candidate_snapshots.insert(old.snapshot);
            }
        }
        for layer in &visible {
            if let Some(old) = self.scene.insert(layer.surface, *layer) {
                if old.snapshot != layer.snapshot {
                    candidate_snapshots.insert(old.snapshot);
                }
            }
        }
        self.visible = desired_keys;
        self.visible_order = desired_order;
        self.lock_active = false;
        if visible_changed {
            self.scene_generation = self
                .scene_generation
                .checked_add(1)
                .ok_or(StateError::SequenceExhausted)?;
        }
        let generation = self.scene_generation;
        match self.phase {
            WorkerPhase::Running => {
                if visible_changed {
                    if self.in_flight_len() >= MAX_IN_FLIGHT {
                        match self.pending_override_scene.take() {
                            Some(mut pending) => {
                                pending.layers = visible.clone();
                                pending.generation = generation;
                                pending
                                    .callbacks
                                    .extend(std::mem::take(&mut carried_callbacks));
                                self.pending_override_scene = Some(pending);
                            }
                            None => {
                                self.pending_override_scene = Some(PendingScene {
                                    layers: visible.clone(),
                                    generation,
                                    callbacks: std::mem::take(&mut carried_callbacks),
                                });
                            }
                        }
                    } else {
                        let seq = self.alloc_seq()?;
                        let snapshots: Vec<SnapshotId> = visible
                            .iter()
                            .map(|l| l.snapshot)
                            .collect::<BTreeSet<_>>()
                            .into_iter()
                            .collect();
                        self.scene_in_flight.insert(
                            seq,
                            SceneInFlight {
                                generation,
                                snapshots,
                                callbacks: std::mem::take(&mut carried_callbacks),
                            },
                        );
                        effects.push(Effect::SendScene {
                            seq,
                            layers: visible.clone(),
                        });
                    }
                }
            }
            WorkerPhase::Recovering if restoring && visible_changed => {
                match self.pending_scene.take() {
                    Some(mut pending) => {
                        self.scene_coalesced = self.scene_coalesced.saturating_add(1);
                        pending.layers = visible.clone();
                        pending.generation = generation;
                        pending
                            .callbacks
                            .extend(std::mem::take(&mut carried_callbacks));
                        self.pending_scene = Some(pending);
                    }
                    None => {
                        self.pending_scene = Some(PendingScene {
                            layers: visible.clone(),
                            generation,
                            callbacks: std::mem::take(&mut carried_callbacks),
                        });
                    }
                }
            }
            _ => {}
        }
        for snapshot in candidate_snapshots {
            if !self.snapshot_referenced(snapshot) {
                effects.push(Effect::ReleaseSnapshot(snapshot));
            }
        }
        Ok(effects)
    }

    /// Flush the one coalesced lock/unlock override scene once the in-flight
    /// budget frees. Keeps worker messages bounded while converging to the
    /// latest authority-visible scene.
    fn flush_pending_override(&mut self, effects: &mut Vec<Effect>) -> Result<(), StateError> {
        if self.phase != WorkerPhase::Running || self.in_flight_len() >= MAX_IN_FLIGHT {
            return Ok(());
        }
        let Some(pending) = self.pending_override_scene.take() else {
            return Ok(());
        };
        let seq = self.alloc_seq()?;
        let snapshots: Vec<SnapshotId> = pending
            .layers
            .iter()
            .map(|l| l.snapshot)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        self.scene_in_flight.insert(
            seq,
            SceneInFlight {
                generation: pending.generation,
                snapshots,
                callbacks: pending.callbacks,
            },
        );
        effects.push(Effect::SendScene {
            seq,
            layers: pending.layers,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(id: u64) -> ConnectionId {
        ConnectionId(id)
    }

    fn layer(surface: u64, snapshot: u64, generation: u64) -> Layer {
        Layer {
            surface: SurfaceKey {
                connection: conn(1),
                surface,
            },
            snapshot: SnapshotId(snapshot),
            generation,
            width: 16,
            height: 16,
            x: 0,
            y: 0,
            tile_width: 16,
            tile_height: 16,
            format: PixelFormat::Xrgb8888,
            border: BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            clip: ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        }
    }

    fn ready_and_restore(core: &mut SessionCore) -> Vec<Effect> {
        let epoch = core.epoch;
        let mut effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("hello");
        effects.extend(core.reduce(Event::WorkerPresented { epoch, seq }).unwrap());
        effects
    }

    #[test]
    fn commit_presents_and_completes_once() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        assert_eq!(core.phase, WorkerPhase::Running);

        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 10, 1),
            })
            .unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        assert!(effects.contains(&Effect::SendPresent {
            seq,
            layer: layer(1, 10, 1)
        }));

        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert_eq!(effects, vec![Effect::CompleteCallbacks { seq }]);
        // Duplicate completion is ignored.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(core.duplicates_ignored, 1);
    }

    #[test]
    fn snapshot_survives_worker_failure_and_new_commit_releases_it() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        // Worker dies while idle: scene snapshot 10 must be released by nobody.
        let effects = core
            .reduce(Event::WorkerFailed {
                epoch: WorkerEpoch(1),
                reason: FailureReason::Exit,
            })
            .unwrap();
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(10)))));
        assert_eq!(core.epoch, WorkerEpoch(2));
        let effects = ready_and_restore(&mut core);
        let hello_layers = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .unwrap();
        assert_eq!(hello_layers, vec![layer(1, 10, 1)]);

        // New commit replaces layer; snapshot 10 has no remaining scene or
        // in-flight reference after the failed epoch's uses were discarded, so
        // the new commit releases it while snapshot 11 becomes current.
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 11, 2),
            })
            .unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        assert!(effects.contains(&Effect::ReleaseSnapshot(SnapshotId(10))));
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(2),
                seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq }));
        assert!(!effects.contains(&Effect::ReleaseSnapshot(SnapshotId(11))));
    }

    #[test]
    fn stale_epoch_completion_is_rejected_without_effects() {
        let mut core = SessionCore::new(WorkerEpoch(2));
        ready_and_restore(&mut core);
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq: 1,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(core.stale_rejected, 1);
    }

    #[test]
    fn callbacks_deferred_across_failure_complete_after_restore() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 10, 1),
            })
            .unwrap();
        let seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        let effects = core
            .reduce(Event::WorkerFailed {
                epoch: WorkerEpoch(1),
                reason: FailureReason::Exit,
            })
            .unwrap();
        assert!(effects.contains(&Effect::SpawnWorker {
            epoch: WorkerEpoch(2),
            attempt: 1,
            backoff_ms: 0
        }));
        let effects = ready_and_restore(&mut core);
        assert!(effects.contains(&Effect::CompleteCallbacks { seq }));
        assert_eq!(core.phase, WorkerPhase::Running);
    }

    #[test]
    fn commit_during_restore_is_presented_only_after_watermark_callbacks() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        // Frame A commits while the first worker is starting; the Hello captures
        // A and its callback at watermark = seq(A).
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 10, 1),
            })
            .unwrap();
        let seq_a = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, layers, .. } => {
                    assert_eq!(layers, &vec![layer(1, 10, 1)]);
                    Some(*seq)
                }
                _ => None,
            })
            .expect("hello");
        assert_eq!(core.restore_watermark(), Some(seq_a));

        // Frame B arrives after the Hello was sent, while restoration is in flight.
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 11, 2),
            })
            .unwrap();
        let seq_b = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .unwrap();
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::SendPresent { .. })),
            "intervening commit must wait for restoration"
        );
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::CompleteCallbacks { .. })));
        assert_eq!(core.pending_restore_commits(), 1);

        // The restored frame (A) satisfies only the watermark callback. B is
        // queued for presentation and its callback stays pending.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: hello_seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq: seq_a }));
        assert!(!effects.contains(&Effect::CompleteCallbacks { seq: seq_b }));
        assert!(effects.contains(&Effect::SendPresent {
            seq: seq_b,
            layer: layer(1, 11, 2),
        }));
        assert_eq!(core.phase, WorkerPhase::Running);
        assert_eq!(core.in_flight_len(), 1);
        assert_eq!(core.pending_callbacks(), 1);

        // B completes once its own presentation is reported, not before.
        let effects = core
            .reduce(Event::WorkerPresented { epoch, seq: seq_b })
            .unwrap();
        assert_eq!(effects, vec![Effect::CompleteCallbacks { seq: seq_b }]);
        assert_eq!(core.in_flight_len(), 0);
        assert_eq!(core.pending_callbacks(), 0);
    }

    #[test]
    fn remove_during_restore_is_reconciled_after_restore() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        let surface = SurfaceKey {
            connection: conn(1),
            surface: 1,
        };
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("hello");

        // Surface disappears while the Hello restore is in flight.
        let effects = core.reduce(Event::RemoveSurface { surface }).unwrap();
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::SendRemove { .. })),
            "remove waits for restoration"
        );

        // Restore completion reconciles the removal against the current scene.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: hello_seq,
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::CompleteCallbacks { .. })));
        let remove_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendRemove { seq, surface: s } => {
                    assert_eq!(*s, surface);
                    Some(*seq)
                }
                _ => None,
            })
            .expect("send remove");
        assert_eq!(core.pending_removes(), 1);

        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: remove_seq,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(
            core.duplicates_ignored, 0,
            "removal acknowledgement is not a duplicate"
        );
        assert_eq!(core.pending_removes(), 0);
    }

    #[test]
    fn fresh_hello_supersedes_queued_restore_commits() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        core.reduce(Event::WorkerReady { epoch }).unwrap();
        let effects = core
            .reduce(Event::Commit {
                layer: layer(1, 11, 2),
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(10)))));
        // A second Ready supersedes the earlier capture with the current scene.
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_layers = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .expect("hello");
        assert_eq!(hello_layers, vec![layer(1, 11, 2)]);
        assert_eq!(core.pending_restore_commits(), 0);
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(11)))));
    }

    #[test]
    fn crash_loop_caps_restarts_and_degrades() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let mut restarts = 0;
        for _ in 0..10 {
            let epoch = core.epoch;
            let effects = core
                .reduce(Event::WorkerFailed {
                    epoch,
                    reason: FailureReason::SpawnFailed,
                })
                .unwrap();
            if effects
                .iter()
                .any(|e| matches!(e, Effect::SpawnWorker { .. }))
            {
                restarts += 1;
            }
            if core.phase == WorkerPhase::Degraded {
                break;
            }
        }
        assert_eq!(core.phase, WorkerPhase::Degraded);
        assert_eq!(restarts, MAX_RESTART_ATTEMPTS);
        assert_eq!(core.consecutive_failures, MAX_RESTART_ATTEMPTS + 1);
    }

    #[test]
    fn remove_surface_releases_its_snapshot_when_unused() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        core.reduce(Event::Commit {
            layer: layer(1, 10, 1),
        })
        .unwrap();
        let effects = core
            .reduce(Event::RemoveSurface {
                surface: SurfaceKey {
                    connection: conn(1),
                    surface: 1,
                },
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SendRemove { .. })));
        // Snapshot is still referenced by the in-flight present.
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::ReleaseSnapshot(SnapshotId(10)))));
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }
    }

    fn tiled(surface: u64, snapshot: u64, generation: u64, x: i32, width: u32) -> Layer {
        let mut l = layer(surface, snapshot, generation);
        l.x = x;
        l.tile_width = width;
        l.tile_height = 16;
        l
    }

    fn send_scene(effects: &[Effect]) -> Option<(u64, Vec<Layer>)> {
        let mut found = None;
        for effect in effects {
            if let Effect::SendScene { seq, layers } = effect {
                assert!(found.is_none(), "more than one SendScene in one transition");
                found = Some((*seq, layers.clone()));
            }
        }
        found
    }

    fn send_present(effects: &[Effect]) -> Option<(u64, Layer)> {
        let mut found = None;
        for effect in effects {
            if let Effect::SendPresent { seq, layer } = effect {
                assert!(
                    found.is_none(),
                    "more than one SendPresent in one transition"
                );
                found = Some((*seq, *layer));
            }
        }
        found
    }

    fn wm_transaction(
        core: &mut SessionCore,
        commit: Option<Layer>,
        remove: Vec<SurfaceKey>,
        visible: Vec<Layer>,
        callback_pending: bool,
    ) -> Result<Vec<Effect>, StateError> {
        core.reduce(Event::WmTransaction {
            commits: commit.into_iter().collect(),
            remove,
            visible,
            callback_pending,
        })
    }

    #[test]
    fn wm_visibility_retains_hidden_layers_and_sends_only_visible_on_restore() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let a = layer(1, 10, 1);
        let b = layer(2, 20, 1);

        // Commit a visible, then b hidden on another workspace: only a is sent.
        let effects = wm_transaction(&mut core, Some(a), vec![], vec![a], false).unwrap();
        let (seq, layers) = send_scene(&effects).expect("visible transaction scene");
        assert_eq!(layers, vec![a]);
        assert!(!effects.iter().any(|e| matches!(
            e,
            Effect::SendPresent { .. } | Effect::SendRemove { .. } | Effect::Committed { .. }
        )));
        assert_eq!(core.in_flight_len(), 1);
        assert_eq!(core.scene_generation, 1);
        assert_eq!(core.scene_acked_generation, 0);
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(core.scene_acked_generation, 1);
        assert_eq!(core.in_flight_len(), 0);

        let effects = wm_transaction(&mut core, Some(b), vec![], vec![a], false).unwrap();
        assert!(!effects.iter().any(|e| matches!(
            e,
            Effect::SendScene { .. }
                | Effect::SendPresent { .. }
                | Effect::SendRemove { .. }
                | Effect::Committed { .. }
        )));
        assert_eq!(core.scene_generation, 1, "hidden-only commit bumps nothing");
        assert_eq!(core.scene.len(), 2);
        assert!(!core.visible.contains(&b.surface));

        // Workspace switch: one scene transaction replaces the visible set;
        // a stays retained in the authority scene; b is presented from its
        // retained snapshot.
        let effects = wm_transaction(&mut core, None, vec![], vec![b], false).unwrap();
        let (seq, layers) = send_scene(&effects).expect("workspace scene");
        assert_eq!(layers, vec![b]);
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::SendPresent { .. } | Effect::SendRemove { .. })));
        assert_eq!(core.scene_generation, 2);
        assert!(core.scene.contains_key(&a.surface));
        core.reduce(Event::WorkerPresented {
            epoch: WorkerEpoch(1),
            seq,
        })
        .unwrap();
        assert_eq!(core.scene_acked_generation, 2);

        // Recovery Hello sends only the currently visible workspace layer.
        let effects = core
            .reduce(Event::WorkerFailed {
                epoch: WorkerEpoch(1),
                reason: FailureReason::Exit,
            })
            .unwrap();
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::SpawnWorker { epoch, .. } if *epoch == WorkerEpoch(2))));
        let effects = core
            .reduce(Event::WorkerReady {
                epoch: WorkerEpoch(2),
            })
            .unwrap();
        let hello = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .expect("hello");
        assert_eq!(hello, vec![b]);
        // Hidden a's snapshot remains retained in the authority scene.
        assert!(core.scene.contains_key(&a.surface));
        assert_eq!(core.scene.get(&a.surface).copied(), Some(a));
    }

    #[test]
    fn wm_content_only_update_presents_only_the_changed_layer() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let a = tiled(1, 10, 1, 0, 8);
        let b = tiled(2, 20, 1, 8, 8);
        for (layer, visible) in [(a, vec![a]), (b, vec![a, b])] {
            let effects =
                wm_transaction(&mut core, Some(layer), vec![], visible.clone(), true).unwrap();
            let (seq, layers) = send_scene(&effects).expect("new window scene");
            assert_eq!(layers, visible);
            core.reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        }
        assert_eq!(core.scene_generation, 2);
        assert_eq!(core.scene_acked_generation, 2);

        let a2 = tiled(1, 11, 2, 0, 8);
        let effects = wm_transaction(&mut core, Some(a2), vec![], vec![a2, b], true).unwrap();
        let (seq, layer) = send_present(&effects).expect("single-layer present");
        assert_eq!(layer, a2);
        assert!(send_scene(&effects).is_none());
        assert!(effects.contains(&Effect::Committed { seq }));
        assert_eq!(core.scene_generation, 3);
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq }));
        assert_eq!(core.scene_acked_generation, 3);
        assert_eq!(core.in_flight_len(), 0);

        let a3 = tiled(1, 12, 3, 0, 16);
        let mut b3 = b;
        b3.x = 16;
        let effects = wm_transaction(&mut core, Some(a3), vec![], vec![a3, b3], true).unwrap();
        let (_, layers) = send_scene(&effects).expect("multi-layer geometry change scene");
        assert_eq!(layers, vec![a3, b3]);
        assert!(send_present(&effects).is_none());
    }

    #[test]
    fn wm_scene_transaction_is_all_or_nothing_single_generation_and_rejects_budget() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let a = tiled(1, 10, 1, 0, 8);
        let b = tiled(2, 20, 1, 8, 8);
        let a_again = tiled(1, 11, 2, 0, 8);

        // One visible commit is one atomic scene effect and one generation.
        let effects = wm_transaction(&mut core, Some(a), vec![], vec![a], true).unwrap();
        let (seq, layers) = send_scene(&effects).expect("single scene");
        assert_eq!(layers, vec![a]);
        assert!(effects.contains(&Effect::Committed { seq }));
        assert!(!effects
            .iter()
            .any(|e| matches!(e, Effect::SendPresent { .. } | Effect::SendRemove { .. })));
        assert_eq!(core.scene_generation, 1);
        assert_eq!(core.in_flight_len(), 1);
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch: WorkerEpoch(1),
                seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq }));
        assert_eq!(core.scene_acked_generation, 1);
        assert_eq!(core.in_flight_len(), 0);

        // Hidden retained layer, then a combined visible switch and removal
        // are each single all-or-nothing transactions.
        let effects = wm_transaction(&mut core, Some(b), vec![], vec![a], false).unwrap();
        assert!(effects.is_empty());
        assert_eq!(core.scene_generation, 1);
        let effects =
            wm_transaction(&mut core, Some(a_again), vec![], vec![a_again], false).unwrap();
        let (seq1, layer) = send_present(&effects).expect("a_again single-layer present");
        assert_eq!(layer, a_again);
        assert!(send_scene(&effects).is_none());
        assert_eq!(core.scene_generation, 2);
        let effects =
            wm_transaction(&mut core, None, vec![b.surface], vec![a_again], false).unwrap();
        assert!(effects
            .iter()
            .all(|e| !matches!(e, Effect::SendScene { .. } | Effect::SendPresent { .. })));
        assert_eq!(core.scene.len(), 1);
        assert!(!core.scene.contains_key(&b.surface));
        assert_eq!(core.scene_generation, 2);
        core.reduce(Event::WorkerPresented {
            epoch: WorkerEpoch(1),
            seq: seq1,
        })
        .unwrap();
        assert_eq!(core.scene_acked_generation, 2);

        // Saturate the in-flight budget with visible single-layer updates.
        let mut pending_seqs = Vec::new();
        let mut current = a_again;
        for generation in 3..=(MAX_IN_FLIGHT as u64 + 2) {
            current = tiled(1, 10 + generation, generation, 0, 8);
            let effects = wm_transaction(&mut core, Some(current), vec![], vec![current], false)
                .expect("fill in-flight");
            let (seq, layer) = send_present(&effects).expect("fill present");
            assert_eq!(layer, current);
            pending_seqs.push(seq);
        }
        assert_eq!(core.in_flight_len(), MAX_IN_FLIGHT);
        let generation_before = core.scene_generation;
        let rejected_layer = tiled(1, 9999, 9999, 0, 8);
        assert_eq!(
            wm_transaction(
                &mut core,
                Some(rejected_layer),
                vec![],
                vec![rejected_layer],
                true
            ),
            Err(StateError::InFlightFull)
        );
        // Rejected transaction mutated nothing: scene, visible, generation,
        // callbacks and in-flight obligations are unchanged.
        assert_eq!(core.scene_generation, generation_before);
        assert_eq!(core.scene.get(&current.surface), Some(&current));
        assert_eq!(core.in_flight_len(), MAX_IN_FLIGHT);
        assert_eq!(core.pending_callbacks(), 0);
        // Free one slot, then the identical whole transaction is admitted once.
        core.reduce(Event::WorkerPresented {
            epoch: WorkerEpoch(1),
            seq: pending_seqs[0],
        })
        .unwrap();
        assert_eq!(core.in_flight_len(), MAX_IN_FLIGHT - 1);
        let effects = wm_transaction(
            &mut core,
            Some(rejected_layer),
            vec![],
            vec![rejected_layer],
            true,
        )
        .unwrap();
        let (seq, layer) = send_present(&effects).expect("retry present");
        assert_eq!(layer, rejected_layer);
        assert!(effects.contains(&Effect::Committed { seq }));
        assert_eq!(core.scene_generation, generation_before + 1);
        assert_eq!(core.in_flight_len(), MAX_IN_FLIGHT);
        assert_eq!(
            core.scene.get(&rejected_layer.surface),
            Some(&rejected_layer)
        );
    }

    #[test]
    fn wm_scene_transactions_coalesce_during_restoration_and_ack_generation() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        let epoch = core.epoch;
        let effects = core.reduce(Event::WorkerReady { epoch }).unwrap();
        let hello_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, .. } => Some(*seq),
                _ => None,
            })
            .expect("hello");
        let a = tiled(1, 10, 1, 0, 8);
        let b = tiled(2, 20, 1, 8, 8);

        // A visible commit and repeated workspace switches during restoration
        // are coalesced into one pending scene and never sent piecemeal.
        let effects = wm_transaction(&mut core, Some(a), vec![], vec![a], true).unwrap();
        let callback_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::Committed { seq } => Some(*seq),
                _ => None,
            })
            .expect("committed callback");
        assert!(
            send_scene(&effects).is_none(),
            "scene waits for restoration"
        );
        assert!(core.scene_pending());
        assert_eq!(core.pending_scene_callbacks(), 1);
        assert_eq!(core.scene_generation, 1);

        let effects = wm_transaction(&mut core, Some(b), vec![], vec![a], false).unwrap();
        assert!(send_scene(&effects).is_none());
        assert_eq!(core.scene_generation, 1, "hidden commit during restore");
        let effects = wm_transaction(&mut core, None, vec![], vec![b], false).unwrap();
        assert!(send_scene(&effects).is_none());
        assert_eq!(core.scene_generation, 2);
        assert_eq!(core.scene_coalesced, 1);
        let effects = wm_transaction(&mut core, None, vec![], vec![a], false).unwrap();
        assert!(send_scene(&effects).is_none());
        assert_eq!(core.scene_generation, 3);
        assert_eq!(core.scene_coalesced, 2);
        assert_eq!(core.pending_scene_callbacks(), 1);

        // The restored Hello frame satisfies only callbacks at its watermark;
        // the coalesced scene is sent once with the final visible set.
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: hello_seq,
            })
            .unwrap();
        assert!(!effects.contains(&Effect::CompleteCallbacks { seq: callback_seq }));
        let (scene_seq, layers) = send_scene(&effects).expect("coalesced scene after restore");
        assert_eq!(layers, vec![a]);
        assert!(!core.scene_pending());
        assert_eq!(core.phase, WorkerPhase::Running);
        assert_eq!(core.scene_acked_generation, 0);
        let effects = core
            .reduce(Event::WorkerPresented {
                epoch,
                seq: scene_seq,
            })
            .unwrap();
        assert!(effects.contains(&Effect::CompleteCallbacks { seq: callback_seq }));
        assert_eq!(core.scene_acked_generation, 3);
        assert_eq!(core.in_flight_len(), 0);
        assert_eq!(core.pending_callbacks(), 0);
        assert_eq!(core.scene.get(&a.surface), Some(&a));
        assert_eq!(core.scene.get(&b.surface), Some(&b));
    }

    #[test]
    fn seeded_event_streams_preserve_reducer_invariants() {
        for seed in 1u64..=32 {
            let mut rng = Rng(seed.wrapping_mul(0xD1B5_4A32_D192_ED03));
            let mut core = SessionCore::new(WorkerEpoch(1));
            let mut next_snapshot = 1u64;
            let mut max_snapshot_ever = 0u64;
            let mut committed_seqs: Vec<u64> = Vec::new();
            let mut restore_seq: Option<u64> = None;
            let mut model_in_flight: BTreeSet<u64> = BTreeSet::new();
            let mut model_uncompleted: BTreeSet<u64> = BTreeSet::new();
            let mut completed: BTreeSet<u64> = BTreeSet::new();
            let mut released: BTreeSet<SnapshotId> = BTreeSet::new();

            for step in 0..400u64 {
                let epoch_before = core.epoch;
                let phase_before = core.phase;
                let stale_before = core.stale_rejected;
                let kind = rng.below(10);
                let event = match kind {
                    0 | 1 => Event::AcceptConnection {
                        connection: conn(rng.below(5) + 1),
                    },
                    2 => Event::DisconnectConnection {
                        connection: conn(rng.below(5) + 1),
                    },
                    3..=5 => {
                        let snapshot_id = next_snapshot;
                        next_snapshot += 1;
                        max_snapshot_ever = snapshot_id;
                        let width = match rng.below(12) {
                            0 => 0,
                            1 => 5000,
                            2 => 4096,
                            _ => (rng.below(64) + 1) as u32,
                        };
                        let height = if width == 4096 {
                            4096
                        } else {
                            (rng.below(64) + 1) as u32
                        };
                        Event::Commit {
                            layer: Layer {
                                surface: SurfaceKey {
                                    connection: conn(rng.below(5) + 1),
                                    surface: rng.below(4) + 1,
                                },
                                snapshot: SnapshotId(snapshot_id),
                                generation: rng.below(5) + 1,
                                width,
                                height,
                                x: (rng.below(21) as i32) - 10,
                                y: (rng.below(21) as i32) - 10,
                                tile_width: width,
                                tile_height: height,
                                format: if rng.below(2) == 0 {
                                    PixelFormat::Xrgb8888
                                } else {
                                    PixelFormat::Argb8888
                                },
                                border: BorderStyle::default(),
                                src_x: 0,
                                src_y: 0,
                                clip: ClipRect::NONE,
                                dim: 0,
                                opacity: 1000,
                            },
                        }
                    }
                    6 => {
                        let epoch = if rng.below(6) == 0 {
                            WorkerEpoch(epoch_before.0.wrapping_add(rng.below(3) + 1))
                        } else {
                            epoch_before
                        };
                        Event::WorkerReady { epoch }
                    }
                    7 | 8 if core.phase != WorkerPhase::Degraded => {
                        let stale = rng.below(7) == 0;
                        let epoch = if stale {
                            WorkerEpoch(epoch_before.0.wrapping_add(1))
                        } else {
                            epoch_before
                        };
                        let seq = if stale {
                            if committed_seqs.is_empty() {
                                1
                            } else {
                                committed_seqs[rng.below(committed_seqs.len() as u64) as usize]
                            }
                        } else if let Some(seq) = restore_seq.take() {
                            seq
                        } else if rng.below(3) == 0 || committed_seqs.is_empty() {
                            rng.below(200) + 1
                        } else {
                            committed_seqs[rng.below(committed_seqs.len() as u64) as usize]
                        };
                        Event::WorkerPresented { epoch, seq }
                    }
                    _ => {
                        if core.phase == WorkerPhase::Degraded {
                            Event::AcceptConnection {
                                connection: conn(rng.below(5) + 1),
                            }
                        } else {
                            let epoch = if rng.below(8) == 0 {
                                WorkerEpoch(epoch_before.0.wrapping_add(1))
                            } else {
                                epoch_before
                            };
                            let reason = match rng.below(5) {
                                0 => FailureReason::Exit,
                                1 => FailureReason::Stall,
                                2 => FailureReason::Protocol,
                                3 => FailureReason::SpawnFailed,
                                _ => FailureReason::WorkerError,
                            };
                            Event::WorkerFailed { epoch, reason }
                        }
                    }
                };

                match core.reduce(event.clone()) {
                    Ok(effects) => {
                        if let Event::WorkerReady { epoch }
                        | Event::WorkerPresented { epoch, .. }
                        | Event::WorkerFailed { epoch, .. } = &event
                        {
                            if *epoch != epoch_before {
                                assert!(
                                    effects.is_empty(),
                                    "stale event produced effects: seed={seed} step={step}"
                                );
                                assert_eq!(core.epoch, epoch_before);
                                assert_eq!(core.phase, phase_before);
                                assert_eq!(core.stale_rejected, stale_before + 1);
                            }
                        }
                        for effect in &effects {
                            match effect {
                                Effect::Committed { seq } => {
                                    committed_seqs.push(*seq);
                                    assert!(
                                        model_uncompleted.insert(*seq),
                                        "duplicate commit seq {seq}"
                                    );
                                }
                                Effect::SendPresent { seq, layer } => {
                                    assert!(
                                        model_in_flight.insert(*seq),
                                        "SendPresent for already in-flight seq {seq}"
                                    );
                                    assert!(
                                        core.snapshot_referenced(layer.snapshot),
                                        "presented snapshot not referenced"
                                    );
                                }
                                Effect::SendScene { seq, layers } => {
                                    assert!(
                                        model_in_flight.insert(*seq),
                                        "SendScene for already in-flight seq {seq}"
                                    );
                                    for layer in layers {
                                        assert!(
                                            core.snapshot_referenced(layer.snapshot),
                                            "scene snapshot not referenced"
                                        );
                                    }
                                }
                                Effect::CompleteCallbacks { seq } => {
                                    assert!(
                                        model_uncompleted.remove(seq),
                                        "callback completed for non-pending seq {seq}: seed={seed} step={step}"
                                    );
                                    assert!(
                                        completed.insert(*seq),
                                        "seq {seq} completed twice: seed={seed} step={step}"
                                    );
                                    model_in_flight.remove(seq);
                                }
                                Effect::ReleaseSnapshot(id) => {
                                    assert!(released.insert(*id), "snapshot {id:?} released twice");
                                    assert!(
                                        !core.snapshot_referenced(*id),
                                        "released referenced snapshot {id:?}: seed={seed} step={step}"
                                    );
                                }
                                Effect::SendHello { seq, layers, .. } => {
                                    restore_seq = Some(*seq);
                                    for layer in layers {
                                        assert!(core.snapshot_referenced(layer.snapshot));
                                    }
                                }
                                Effect::SpawnWorker { .. }
                                | Effect::InvalidateOutput { .. }
                                | Effect::SendRemove { .. } => {}
                            }
                        }
                        if let Event::WorkerFailed { epoch, .. } = &event {
                            if *epoch == epoch_before {
                                assert!(effects
                                    .iter()
                                    .any(|e| matches!(e, Effect::InvalidateOutput { .. })));
                                model_in_flight.clear();
                                restore_seq = None;
                            }
                        }
                    }
                    Err(_) => {
                        assert!(
                            matches!(event, Event::Commit { .. }),
                            "unexpected reducer error for non-commit: seed={seed} step={step}"
                        );
                        assert_eq!(core.epoch, epoch_before);
                        assert_eq!(core.phase, phase_before);
                        assert_eq!(core.stale_rejected, stale_before);
                        assert_eq!(core.in_flight_len(), model_in_flight.len());
                        assert_eq!(core.pending_callbacks(), model_uncompleted.len());
                    }
                }

                // restart_attempts is a lifetime counter; the crash-loop bound
                // applies to consecutive failures.
                assert!(core.consecutive_failures <= MAX_RESTART_ATTEMPTS + 1);
                assert!(core.in_flight_len() <= MAX_IN_FLIGHT);
                assert!(core.pending_callbacks() <= MAX_PENDING_CALLBACKS);
                assert!(core.scene.len() <= MAX_LAYERS);
                assert_eq!(
                    core.in_flight_len(),
                    model_in_flight.len(),
                    "in-flight model mismatch: seed={seed} step={step}"
                );
                assert_eq!(
                    core.pending_callbacks(),
                    model_uncompleted.len(),
                    "callback model mismatch: seed={seed} step={step}"
                );
                if core.phase == WorkerPhase::Running {
                    assert!(!core.restore_in_progress());
                }
                if core.phase == WorkerPhase::Degraded {
                    assert_eq!(core.consecutive_failures, MAX_RESTART_ATTEMPTS + 1);
                }
                for layer in core.scene.values() {
                    assert!(layer.snapshot.0 <= max_snapshot_ever);
                }
                for use_ in core.in_flight.values() {
                    assert!(use_.snapshot.0 <= max_snapshot_ever);
                }
            }
        }
    }

    #[test]
    fn explicit_wm_order_is_preserved_across_scene_updates_and_hello() {
        let mut core = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut core);
        let a = layer(1, 10, 1);
        let b = layer(2, 20, 1);
        let effects = wm_transaction(&mut core, Some(a), vec![], vec![a], false).unwrap();
        let (seq, _) = send_scene(&effects).expect("a scene");
        core.reduce(Event::WorkerPresented {
            epoch: WorkerEpoch(1),
            seq,
        })
        .unwrap();
        // WM visible order [b(surface 2), a(surface 1)] is deliberately opposite
        // to the ascending surface-id order.
        let effects = wm_transaction(&mut core, Some(b), vec![], vec![b, a], false).unwrap();
        let (seq, layers) = send_scene(&effects).expect("reordered scene");
        assert_eq!(layers, vec![b, a]);
        assert_eq!(core.visible_stack_index(b.surface), Some(0));
        assert_eq!(core.visible_stack_index(a.surface), Some(1));
        assert_eq!(core.visible_layers_ordered(), vec![b, a]);
        core.reduce(Event::WorkerPresented {
            epoch: WorkerEpoch(1),
            seq,
        })
        .unwrap();
        // Recovery Hello preserves the authority's explicit order.
        core.reduce(Event::WorkerFailed {
            epoch: WorkerEpoch(1),
            reason: FailureReason::Exit,
        })
        .unwrap();
        let effects = core
            .reduce(Event::WorkerReady {
                epoch: WorkerEpoch(2),
            })
            .unwrap();
        let hello = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { layers, .. } => Some(layers.clone()),
                _ => None,
            })
            .expect("hello");
        assert_eq!(hello, vec![b, a]);
        let restore_seq = effects
            .iter()
            .find_map(|e| match e {
                Effect::SendHello { seq, .. } => Some(*seq),
                _ => None,
            })
            .unwrap();
        core.reduce(Event::WorkerPresented {
            epoch: WorkerEpoch(2),
            seq: restore_seq,
        })
        .unwrap();
        // Reversing the explicit order is a real scene-order change.
        let effects = wm_transaction(&mut core, None, vec![], vec![a, b], false).unwrap();
        let (_, layers) = send_scene(&effects).expect("reverse scene");
        assert_eq!(layers, vec![a, b]);

        // Unmanaged commits retain the documented deterministic ascending
        // SurfaceKey stacking convention independent of commit order.
        let mut unmanaged = SessionCore::new(WorkerEpoch(1));
        ready_and_restore(&mut unmanaged);
        let high = layer(9, 90, 1);
        let low = layer(2, 20, 1);
        unmanaged.reduce(Event::Commit { layer: high }).unwrap();
        unmanaged.reduce(Event::Commit { layer: low }).unwrap();
        assert_eq!(unmanaged.visible_layers_ordered(), vec![low, high]);
        assert_eq!(unmanaged.visible_stack_index(low.surface), Some(0));
        assert_eq!(unmanaged.visible_stack_index(high.surface), Some(1));
    }

    #[test]
    fn capture_bounds_allow_up_to_full_output_pixels_but_reject_overages() {
        let max_w = MAX_CAPTURE_DIM;
        let max_h = (MAX_CAPTURE_PIXELS as u32) / MAX_CAPTURE_DIM;
        for (w, h) in [
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (4096, 2048),
            (5120, 2880),
            (max_w, max_h),
        ] {
            assert!(capture_geometry_fits(w, h), "expected {w}x{h} to fit");
        }
        for (w, h) in [
            (0, 1),
            (1, 0),
            (MAX_CAPTURE_DIM + 1, 1),
            (1, MAX_CAPTURE_DIM + 1),
            (max_w, max_h + 1),
            (4096, 4097),
            (7680, 4320),
            (u32::MAX, u32::MAX),
        ] {
            assert!(!capture_geometry_fits(w, h), "expected {w}x{h} rejected");
        }
        assert_eq!(
            capture_payload_bytes(max_w, max_h),
            Some(MAX_CAPTURE_PIXELS * 3)
        );
        assert_eq!(
            capture_file_bytes(max_w, max_h),
            Some(MAX_CAPTURE_FILE_BYTES)
        );
        assert_eq!(
            capture_working_bytes(max_w, max_h),
            Some(MAX_CAPTURE_WORKING_BYTES)
        );
        assert_eq!(capture_payload_bytes(u32::MAX, u32::MAX), None);
        assert_eq!(capture_file_bytes(u32::MAX, u32::MAX), None);
        assert_eq!(capture_working_bytes(u32::MAX, u32::MAX), None);
        assert_eq!(MAX_CAPTURE_PIXELS, MAX_OUTPUT_FRAME_BYTES / 4);
        assert_eq!(MAX_CAPTURE_DIM, MAX_OUTPUT_DIM);

        // 5K capture fits comfortably inside every independent bound.
        let four_k = capture_payload_bytes(3840, 2160).unwrap();
        let five_k = capture_payload_bytes(5120, 2880).unwrap();
        assert!(five_k < MAX_CAPTURE_BYTES);
        assert!(capture_file_bytes(5120, 2880).unwrap() < MAX_CAPTURE_FILE_BYTES);
        assert!(capture_working_bytes(5120, 2880).unwrap() < MAX_CAPTURE_WORKING_BYTES);

        // Aggregate pending metadata scales to four maximum payloads; two 5K
        // captures fit and a fifth maximum request saturates the bound.
        let max_payload = MAX_CAPTURE_BYTES;
        assert_eq!(MAX_PENDING_CAPTURE_BYTES, 4 * max_payload);
        assert!(capture_pending_budget_allows(0, max_w, max_h));
        assert!(capture_pending_budget_allows(max_payload * 3, max_w, max_h));
        assert!(!capture_pending_budget_allows(
            max_payload * 4,
            max_w,
            max_h
        ));
        assert!(capture_pending_budget_allows(five_k, 5120, 2880));
        assert!(capture_pending_budget_allows(five_k * 2, 5120, 2880));
        assert!(capture_pending_budget_allows(four_k * 4, 3840, 2160));
        assert!(!capture_pending_budget_allows(usize::MAX, 1920, 1080));
        assert!(!capture_pending_budget_allows(0, u32::MAX, u32::MAX));
    }

    fn output_layer(width: u32, height: u32) -> Layer {
        Layer {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 1,
            },
            snapshot: SnapshotId(1),
            generation: 1,
            width,
            height,
            x: 0,
            y: 0,
            tile_width: width,
            tile_height: height,
            format: PixelFormat::Xrgb8888,
            border: BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            clip: ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        }
    }

    #[test]
    fn output_geometry_resolutions_are_resolution_aware_and_bounded() {
        for (w, h) in [
            (320, 240),
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (5120, 2880),
        ] {
            let geometry = OutputGeometry::new(w, h).expect("output resolution accepted");
            assert_eq!(geometry.width, w);
            assert_eq!(geometry.height, h);
            let frame = output_frame_bytes(w, h).unwrap();
            assert_eq!(geometry.frame_bytes(), frame);
            assert_eq!(
                geometry.output_file_bytes(),
                crate::output::OUTPUT_HEADER_LEN + crate::output::OUTPUT_SLOT_COUNT * frame
            );
            assert!(frame <= MAX_OUTPUT_FRAME_BYTES);
            assert!(geometry.output_file_bytes() <= MAX_OUTPUT_FILE_BYTES);
            assert!(output_frame_fits(w, h));
            assert!(output_file_fits(w, h));
        }
        assert_eq!(output_frame_bytes(5120, 2880), Some(58_982_400));
        assert_eq!(output_file_bytes(5120, 2880), Some(117_964_864));
        assert_eq!(output_frame_bytes(1920, 1080), Some(8_294_400));
        assert_eq!(output_frame_bytes(2560, 1440), Some(14_745_600));
        assert_eq!(output_frame_bytes(3840, 2160), Some(33_177_600));
        const {
            assert!(MAX_OUTPUT_FILE_BYTES > 117_964_864);
            assert!(MAX_OUTPUT_FILE_BYTES == 2 * MAX_OUTPUT_FRAME_BYTES + 64);
        }

        // Arbitrary giant outputs, over-dimension, nonpositive and overflow
        // are rejected explicitly by the output-specific checks.
        for (w, h) in [
            (7680, 4320),
            (8193, 1),
            (1, 8193),
            (0, 240),
            (240, 0),
            (u32::MAX, u32::MAX),
        ] {
            assert!(OutputGeometry::new(w, h).is_err(), "{w}x{h} accepted");
            assert!(!output_frame_fits(w, h), "{w}x{h} fits");
            assert!(!output_file_fits(w, h));
        }
        assert_eq!(output_frame_bytes(u32::MAX, u32::MAX), None);
        assert_eq!(output_file_bytes(u32::MAX, u32::MAX), None);
        // 4096x4096 is exactly 64 MiB and fits; one more row exceeds the frame
        // byte cap even though both axes remain within MAX_OUTPUT_DIM.
        assert!(OutputGeometry::new(4096, 4096).is_ok());
        assert!(OutputGeometry::new(4096, 4097).is_err());
        assert!(OutputGeometry::parse("5120x2880").is_ok());
        assert!(OutputGeometry::parse("7680x4320").is_err());
        assert!(OutputGeometry::parse("0x240").is_err());
        assert!(OutputGeometry::parse("640x0").is_err());
        assert!(OutputGeometry::parse("axb").is_err());
        let plan = OutputGeometry::new(320, 240)
            .unwrap()
            .plan_resize(OutputGeometry::new(5120, 2880).unwrap());
        assert!(plan.changed);
        assert_eq!(plan.frame_bytes, 58_982_400);
        assert_eq!(plan.output_file_bytes, 117_964_864);
    }

    #[test]
    fn snapshot_classes_separate_client_and_output_limits() {
        for (w, h) in [
            (1920, 1080),
            (2048, 1024),
            (2560, 1440),
            (3840, 2160),
            (5120, 2880),
            (5000, 1),
            (7680, 4320),
            (8192, 4096),
        ] {
            assert!(client_snapshot_fits(w, h), "{w}x{h} client");
            assert_eq!(client_snapshot_bytes(w, h), output_frame_bytes(w, h));
        }
        for (w, h) in [
            (8193, 1),
            (1, 8193),
            (8192, 4097),
            (0, 1),
            (1, 0),
            (u32::MAX, u32::MAX),
        ] {
            assert!(!client_snapshot_fits(w, h), "{w}x{h} client accepted");
            assert_eq!(client_snapshot_bytes(w, h), None);
        }
        assert!(MAX_SNAPSHOT_BYTES == SnapshotClass::Client.max_bytes());
        assert_eq!(MAX_SNAPSHOT_BYTES, 2 * MAX_OUTPUT_FRAME_BYTES);
        assert_eq!(SnapshotClass::Client.max_dim(), MAX_SURFACE_DIM);
        assert_eq!(MAX_SURFACE_DIM, MAX_OUTPUT_DIM);
        assert_eq!(SnapshotClass::Output.max_dim(), MAX_OUTPUT_DIM);
        assert_eq!(SnapshotClass::Output.max_bytes(), MAX_OUTPUT_FRAME_BYTES);

        for (w, h) in [
            (1920, 1080),
            (2560, 1440),
            (3840, 2160),
            (5120, 2880),
            (5000, 1),
        ] {
            assert!(SnapshotClass::Output.fits(w, h), "{w}x{h} output");
            assert_eq!(
                SnapshotClass::Output.limit_for(w, h),
                output_frame_bytes(w, h)
            );
        }
        assert_eq!(
            SnapshotClass::Output.limit_for(4096, 4096),
            Some(67_108_864)
        );
        assert!(!SnapshotClass::Output.fits(4096, 4097));
        assert!(!SnapshotClass::Output.fits(7680, 4320));
        assert!(!SnapshotClass::Output.fits(8193, 1));
        assert!(!SnapshotClass::Output.fits(0, 1));
    }

    #[test]
    fn layer_validation_accepts_full_resolution_clients_within_class_envelopes() {
        // 2048x1024, 1440p, 4K and 5K are ordinary full-resolution client
        // surfaces as well as valid output layers.
        for (w, h) in [
            (2048, 1024),
            (2049, 1024),
            (2560, 1440),
            (3840, 2160),
            (5120, 2880),
            (5000, 1),
            (7680, 4320),
        ] {
            let layer = output_layer(w, h);
            assert!(layer.validate().is_ok(), "client {w}x{h} rejected");
            if output_frame_bytes(w, h).unwrap() <= MAX_OUTPUT_FRAME_BYTES {
                assert!(layer.validate_output().is_ok(), "output {w}x{h} rejected");
            } else {
                assert!(layer.validate_output().is_err(), "output {w}x{h} accepted");
            }
        }
        // Per-class envelopes still reject over-dimension and over-envelope
        // surfaces.
        assert!(output_layer(8193, 1).validate().is_err());
        assert!(output_layer(8193, 1).validate_output().is_err());
        assert!(output_layer(8192, 4097).validate().is_err());
        assert!(output_layer(7680, 4320).validate_output().is_err());
        assert!(output_layer(4096, 4097).validate_output().is_err());
        // Destination tile/clip are output-space bounds shared by client and
        // output layers; source dimensions remain class-specific.
        let mut wide_tile = output_layer(320, 240);
        wide_tile.tile_width = 5120;
        wide_tile.tile_height = 2880;
        assert!(wide_tile.validate().is_ok());
        assert!(wide_tile.validate_output().is_ok());
        let mut too_wide_tile = output_layer(320, 240);
        too_wide_tile.tile_width = MAX_OUTPUT_DIM + 1;
        assert!(too_wide_tile.validate().is_err());
        assert!(too_wide_tile.validate_output().is_err());
        let mut wide_clip = output_layer(320, 240);
        wide_clip.clip = ClipRect {
            x: 0,
            y: 0,
            width: 5120,
            height: 2880,
        };
        assert!(wide_clip.validate().is_ok());
        assert!(wide_clip.validate_output().is_ok());
        let mut too_wide_clip = output_layer(320, 240);
        too_wide_clip.clip = ClipRect {
            x: 0,
            y: 0,
            width: MAX_OUTPUT_DIM + 1,
            height: 1,
        };
        assert!(too_wide_clip.validate().is_err());
        assert!(too_wide_clip.validate_output().is_err());
        assert!(ClipRect::NONE.validate_with_dim(MAX_OUTPUT_DIM));
    }

    #[test]
    fn aggregate_snapshot_policy_and_arena_reserve_are_separate_and_bounded() {
        const OUT_FRAME: u64 = MAX_OUTPUT_FRAME_BYTES as u64;
        assert_eq!(MAX_AGGREGATE_SNAPSHOT_BYTES, 64 * 1024 * 1024);
        assert_eq!(MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES, 4 * OUT_FRAME);
        assert_eq!(MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES, 3 * OUT_FRAME);
        let secure_5k = output_frame_bytes(5120, 2880).unwrap() as u64;
        let lock_5k = secure_5k;
        assert!(secure_5k < MAX_SNAPSHOT_BYTES as u64);
        assert!(secure_5k + lock_5k <= MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES);
        assert!(3 * secure_5k <= MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES);
        assert_eq!(
            MAX_ARENA_BYTES as u64,
            MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES + MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES
        );
        // Default client aggregate budget scales with output, preserves the
        // 64 MiB small-output minimum, and caps at four output frames.
        assert_eq!(
            default_snapshot_budget_for_output(320, 240),
            64 * 1024 * 1024
        );
        assert_eq!(
            default_snapshot_budget_for_output(1920, 1080),
            64 * 1024 * 1024
        );
        assert_eq!(
            default_snapshot_budget_for_output(2560, 1440),
            64 * 1024 * 1024
        );
        assert_eq!(
            default_snapshot_budget_for_output(3840, 2160),
            4 * 33_177_600
        );
        assert_eq!(
            default_snapshot_budget_for_output(5120, 2880),
            4 * 58_982_400
        );
        assert_eq!(
            default_snapshot_budget_for_output(7680, 4320),
            MAX_AGGREGATE_CLIENT_SNAPSHOT_BYTES
        );
        assert_eq!(
            default_snapshot_budget_for_output(u32::MAX, u32::MAX),
            64 * 1024 * 1024
        );
        // Small/1080p outputs keep the established arena sizing unchanged.
        assert_eq!(output_snapshot_arena_reserve(320, 240), 0);
        assert_eq!(output_snapshot_arena_reserve(1920, 1080), 0);
        assert_eq!(
            arena_budget_for_output(1000, 320, 240),
            1000,
            "existing small-output arena budget must remain exact"
        );
        // Higher resolutions reserve up to three output frames explicitly.
        assert_eq!(output_snapshot_arena_reserve(2560, 1440), 3 * 14_745_600);
        assert_eq!(output_snapshot_arena_reserve(3840, 2160), 3 * 33_177_600);
        assert_eq!(output_snapshot_arena_reserve(5120, 2880), 3 * 58_982_400);
        assert!(
            arena_budget_for_output(default_snapshot_budget_for_output(5120, 2880), 5120, 2880)
                <= MAX_ARENA_BYTES as u64
        );
        assert_eq!(
            output_snapshot_arena_reserve(7680, 4320),
            MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES
        );
    }

    #[test]
    fn full_resolution_client_admission_is_proportional_and_fail_closed() {
        // 1440p/4K/5K/2x-4K surfaces fit the hard envelope; a single 8192-wide
        // surface over the live aggregate budget is rejected by budget.
        let five_k = output_frame_bytes(5120, 2880).unwrap() as u64;
        let four_k = output_frame_bytes(3840, 2160).unwrap() as u64;
        let default_5k = default_snapshot_budget_for_output(5120, 2880);
        assert!(five_k * 4 <= default_5k);
        assert!(five_k * 5 > default_5k);
        let default_4k = default_snapshot_budget_for_output(3840, 2160);
        assert!(four_k * 4 <= default_4k);
        let wide = output_frame_bytes(8192, 2880).unwrap() as u64;
        assert!(client_snapshot_fits(8192, 2880));
        assert!(wide <= SnapshotClass::Client.max_bytes() as u64);
        assert!(wide > default_snapshot_budget_for_output(320, 240));
        assert!(wide > default_snapshot_budget_for_output(5120, 2880) / 4);
        assert!(client_snapshot_fits(7680, 4320));
        assert!(
            output_frame_bytes(7680, 4320).unwrap() as u64
                > default_snapshot_budget_for_output(320, 240)
        );
        // Zero, overflow and over-dimension never fit any class.
        for (w, h) in [
            (0, 0),
            (0, 240),
            (240, 0),
            (8193, 1),
            (1, 8193),
            (u32::MAX, u32::MAX),
        ] {
            assert!(!client_snapshot_fits(w, h), "{w}x{h} fits client");
            assert!(!SnapshotClass::Output.fits(w, h), "{w}x{h} fits output");
        }
        assert_eq!(client_snapshot_bytes(u32::MAX, u32::MAX), None);
    }

    #[test]
    fn capture_limits_derive_from_output_frame_without_sharing_snapshot_budget() {
        // Capture now covers full-output 1440p/4K/5K geometries within the
        // derived pixel bound (64 MiB / 4) independent of retained snapshots.
        for (w, h) in [(2560, 1440), (3840, 2160), (5120, 2880)] {
            assert!(SnapshotClass::Output.fits(w, h));
            assert!(client_snapshot_fits(w, h));
            assert!(capture_geometry_fits(w, h));
        }
        // Over the derived pixel/dimension bounds remain explicit rejection.
        assert!(!capture_geometry_fits(8192, 2049));
        assert!(!capture_geometry_fits(7680, 4320));
        assert!(!capture_geometry_fits(8193, 1));
        assert!(capture_geometry_fits(1920, 1080));
        // Working/file bounds remain capture-specific, not snapshot bounds.
        assert!(capture_file_bytes(5120, 2880).unwrap() > MAX_SNAPSHOT_BYTES / 4);
        const { assert!(MAX_CAPTURE_WORKING_BYTES <= MAX_SNAPSHOT_BYTES) };
    }
}
