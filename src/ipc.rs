//! Bounded local IPC between the session authority and presentation workers.
//!
//! Transport: `SOCK_SEQPACKET` Unix socketpair with `SCM_RIGHTS` descriptor
//! passing. Messages have a fixed 64-byte little-endian header and a bounded
//! payload (total <= 64 KiB). Descriptor counts are validated per message kind;
//! unexpected descriptors are closed, malformed messages are rejected.

use std::fmt;
use std::io::IoSlice;
use std::mem::MaybeUninit;
use std::os::fd::{BorrowedFd, OwnedFd};

use rustix::io::Errno;
use rustix::net::{
    recvmsg, sendmsg, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags,
};

use crate::arena::{ARENA_PAGE, MAX_ARENA_BYTES};
use crate::core::{
    capture_geometry_fits, BorderStyle, ClipRect, IpcRect, PixelFormat, SnapshotClass, SnapshotId,
    SurfaceKey, MAX_CAPTURE_FILE_BYTES, MAX_DAMAGE_RECTS, MAX_FDS_PER_MESSAGE, MAX_LAYERS,
    MAX_MESSAGE_BYTES, MAX_OUTPUT_DIM,
};

pub const IPC_MAGIC: u32 = 0x5049_4B53; // "PIKS" little endian
pub const IPC_VERSION: u16 = 12;
pub const IPC_HEADER_LEN: usize = 64;
const LAYER_RECORD_LEN: usize = 104;
const ARENA_LAYER_RECORD_LEN: usize = 120;
const DAMAGE_RECT_LEN: usize = 16;
const PRESENT_PAYLOAD_LEN: usize = 84;
const PRESENT_ARENA_PAYLOAD_LEN: usize = 96;
const PRESENTED_PAYLOAD_LEN: usize = 32;
const MAX_ERROR_TEXT: usize = 512;

pub const KIND_HELLO: u16 = 1;
pub const KIND_PRESENT: u16 = 2;
pub const KIND_REMOVE: u16 = 3;
pub const KIND_SHUTDOWN: u16 = 4;
pub const KIND_HELLO_ARENA: u16 = 5;
pub const KIND_PRESENT_ARENA: u16 = 6;
pub const KIND_SCENE: u16 = 7;
pub const KIND_SCENE_ARENA: u16 = 8;
pub const KIND_READY: u16 = 10;
pub const KIND_PRESENTED: u16 = 11;
pub const KIND_ERROR: u16 = 12;
pub const KIND_CAPTURE: u16 = 13;
pub const KIND_CAPTURE_ARENA: u16 = 14;
pub const KIND_CAPTURED: u16 = 15;
pub const KIND_CAPTURE_FAILED: u16 = 16;
/// Reserved `Message::Error` code for an intentional presenter close (parent
/// window close or nested escape), not a graphics/epoch failure.
pub const ERROR_CODE_PRESENTER_CLOSED: u32 = 0x5043;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerMeta {
    pub surface: SurfaceKey,
    /// Authority-owned snapshot identity. Reused together with the remaining
    /// content metadata to avoid re-importing unchanged layers.
    pub snapshot: SnapshotId,
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    /// Destination tile clip size at `(x, y)`. Equals source size for the
    /// unmanaged mode; downstream layers may be client surfaces bounded by
    /// `MAX_SURFACE_DIM` or output-sized internal/lock layers bounded by
    /// `MAX_OUTPUT_DIM` (client acquisition still enforces `MAX_SNAPSHOT_BYTES`).
    pub tile_width: u32,
    pub tile_height: u32,
    pub format: PixelFormat,
    /// Explicit authority stacking index (bottom = 0). Scene/Hello layer
    /// vectors are in authority order and carry the matching index; a single
    /// `Present` uses it to place/keep the layer at the authority's position.
    pub stack: u32,
    pub border: BorderStyle,
    /// Source origin inside the buffer mapped to the window-rectangle origin.
    pub src_x: i32,
    pub src_y: i32,
    /// Optional destination clip (zero width/height = unclipped).
    pub clip: ClipRect,
    /// Per-layer black overlay alpha (`0` normal, `153` = 0.6 dim).
    pub dim: u8,
    /// Per-layer opacity in thousandths (`0..=1000`; default `1000`).
    pub opacity: u16,
}

/// Presentation-path work counters reported with `Presented`. They are
/// bounded scalars used for receipts/status checks, never pixels or payloads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PresentedStats {
    /// Truthful recomposed output damage area (pixels actually composed after
    /// occlusion/fallback; 0 for skip).
    pub composed_pixels: u32,
    /// Layers whose imported snapshot was reused unchanged (not re-imported).
    pub reused_layers: u32,
    pub full_recompose: bool,
    pub damage_recompose: bool,
    pub skipped_compose: bool,
    /// Parent compositor acknowledged this submission (frame callback done or
    /// buffer release) when a parent-Wayland presenter supplies that evidence.
    /// This is parent-side progress, not proof of parent display/presentation.
    pub parent_acknowledged: bool,
    /// Actual headless output pixel payload bytes written for this frame (0
    /// when no output publication happened).
    pub output_pixel_bytes: u32,
    /// Actual output bytes written including the 64-byte header (0 skip).
    pub output_write_bytes: u32,
    /// Number of double-buffered output slots known content-valid (0..=2).
    pub output_slots_valid: u32,
    /// True when the output slot was updated via damage rows only.
    pub output_partial_write: bool,
    /// True when the whole output slot was written for this frame.
    pub output_full_write: bool,
}

impl PresentedStats {
    pub fn full() -> Self {
        Self::full_for(crate::core::OUTPUT_WIDTH, crate::core::OUTPUT_HEIGHT)
    }

    pub fn full_for(width: u32, height: u32) -> Self {
        Self {
            composed_pixels: width.saturating_mul(height),
            reused_layers: 0,
            full_recompose: true,
            damage_recompose: false,
            skipped_compose: false,
            parent_acknowledged: false,
            output_pixel_bytes: 0,
            output_write_bytes: 0,
            output_slots_valid: 0,
            output_partial_write: false,
            output_full_write: false,
        }
    }

    pub fn skipped(reused_layers: u32) -> Self {
        Self {
            composed_pixels: 0,
            reused_layers,
            full_recompose: false,
            damage_recompose: false,
            skipped_compose: true,
            parent_acknowledged: false,
            output_pixel_bytes: 0,
            output_write_bytes: 0,
            output_slots_valid: 0,
            output_partial_write: false,
            output_full_write: false,
        }
    }

    pub fn damage(reused_layers: u32, area: u32) -> Self {
        Self {
            composed_pixels: area,
            reused_layers,
            full_recompose: false,
            damage_recompose: true,
            skipped_compose: false,
            parent_acknowledged: false,
            output_pixel_bytes: 0,
            output_write_bytes: 0,
            output_slots_valid: 0,
            output_partial_write: false,
            output_full_write: false,
        }
    }

    pub fn set_output(&mut self, output: &crate::output::OutputPublication) {
        self.output_pixel_bytes = output.pixel_bytes;
        self.output_write_bytes = output.write_bytes;
        self.output_slots_valid = output.slots_valid;
        self.output_partial_write = output.partial;
        self.output_full_write = output.full;
    }

    pub fn with_output(mut self, output: &crate::output::OutputPublication) -> Self {
        self.set_output(output);
        self
    }

    fn flags(self) -> u32 {
        u32::from(self.full_recompose)
            | (u32::from(self.damage_recompose) << 1)
            | (u32::from(self.skipped_compose) << 2)
            | (u32::from(self.parent_acknowledged) << 3)
            | (u32::from(self.output_partial_write) << 4)
            | (u32::from(self.output_full_write) << 5)
    }
}

impl LayerMeta {
    /// Checked pixel bytes for one layer under an explicit snapshot class.
    pub fn pixel_len_for(&self, class: SnapshotClass) -> Option<usize> {
        if self.format.bytes_per_pixel() != 4 {
            return None;
        }
        class.limit_for(self.width, self.height)
    }

    /// Downstream layer transport envelope: accepts client surfaces
    /// (`SnapshotClass::Client`, now a superset of output-sized layers) and
    /// authority-owned output-sized layers. Client surface acquisition is
    /// still enforced by `create_snapshot(Client)` and the live aggregate.
    pub fn pixel_len(&self) -> Option<usize> {
        self.pixel_len_for(SnapshotClass::Client)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArenaLayer {
    pub meta: LayerMeta,
    pub offset: u64,
    pub len: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    Hello {
        epoch: u64,
        seq: u64,
        layers: Vec<LayerMeta>,
    },
    Present {
        epoch: u64,
        seq: u64,
        layer: LayerMeta,
        /// Bounded output-space damage hint for content-only updates.
        damage: Vec<IpcRect>,
        /// Bounded surface-local snapshot damage for incremental worker
        /// import of an in-place updated mutable snapshot. Empty or full
        /// sets fall back to a complete snapshot read.
        snapshot_damage: Vec<IpcRect>,
    },
    HelloArena {
        epoch: u64,
        seq: u64,
        layers: Vec<ArenaLayer>,
    },
    PresentArena {
        epoch: u64,
        seq: u64,
        layer: LayerMeta,
        offset: u64,
        len: u64,
        damage: Vec<IpcRect>,
    },
    /// Complete ordered visible scene applied atomically by the worker; one
    /// snapshot descriptor per layer.
    Scene {
        epoch: u64,
        seq: u64,
        layers: Vec<LayerMeta>,
        /// Bounded output-space damage hint for the atomic scene update.
        damage: Vec<IpcRect>,
    },
    /// Arena-transport complete ordered visible scene (zero descriptors).
    SceneArena {
        epoch: u64,
        seq: u64,
        layers: Vec<ArenaLayer>,
        damage: Vec<IpcRect>,
    },
    /// Authorized window-hierarchy capture request: snapshot layers in local
    /// window coordinates plus the last descriptor as the worker-owned raw
    /// output file. Materialized only by the replaceable worker.
    Capture {
        epoch: u64,
        capture_id: u64,
        width: u32,
        height: u32,
        layers: Vec<LayerMeta>,
    },
    CaptureArena {
        epoch: u64,
        capture_id: u64,
        width: u32,
        height: u32,
        layers: Vec<ArenaLayer>,
    },
    /// Worker-to-authority capture completion metadata (image bytes travel
    /// only through the authority-held output descriptor, never IPC payload).
    Captured {
        epoch: u64,
        capture_id: u64,
        width: u32,
        height: u32,
        byte_len: u64,
        hash: u64,
    },
    CaptureFailed {
        epoch: u64,
        capture_id: u64,
        code: u32,
    },
    Remove {
        epoch: u64,
        seq: u64,
        surface: SurfaceKey,
        generation: u64,
    },
    Shutdown {
        epoch: u64,
    },
    Ready {
        epoch: u64,
    },
    Presented {
        epoch: u64,
        seq: u64,
        frame_seq: u64,
        timestamp_ns: u64,
        stats: PresentedStats,
    },
    Error {
        epoch: u64,
        code: u32,
        message: String,
    },
}

impl Message {
    pub fn expected_fds(&self) -> usize {
        match self {
            Message::Hello { layers, .. } | Message::Scene { layers, .. } => layers.len(),
            Message::Present { .. } => 1,
            Message::HelloArena { .. }
            | Message::PresentArena { .. }
            | Message::SceneArena { .. } => 0,
            Message::Capture { layers, .. } => layers.len() + 1,
            Message::CaptureArena { .. } => 1,
            Message::Remove { .. }
            | Message::Shutdown { .. }
            | Message::Ready { .. }
            | Message::Presented { .. }
            | Message::Error { .. }
            | Message::Captured { .. }
            | Message::CaptureFailed { .. } => 0,
        }
    }

    pub fn kind(&self) -> u16 {
        match self {
            Message::Hello { .. } => KIND_HELLO,
            Message::Present { .. } => KIND_PRESENT,
            Message::Remove { .. } => KIND_REMOVE,
            Message::Shutdown { .. } => KIND_SHUTDOWN,
            Message::HelloArena { .. } => KIND_HELLO_ARENA,
            Message::PresentArena { .. } => KIND_PRESENT_ARENA,
            Message::Scene { .. } => KIND_SCENE,
            Message::SceneArena { .. } => KIND_SCENE_ARENA,
            Message::Ready { .. } => KIND_READY,
            Message::Presented { .. } => KIND_PRESENTED,
            Message::Error { .. } => KIND_ERROR,
            Message::Capture { .. } => KIND_CAPTURE,
            Message::CaptureArena { .. } => KIND_CAPTURE_ARENA,
            Message::Captured { .. } => KIND_CAPTURED,
            Message::CaptureFailed { .. } => KIND_CAPTURE_FAILED,
        }
    }

    pub fn epoch(&self) -> u64 {
        match self {
            Message::Hello { epoch, .. }
            | Message::Present { epoch, .. }
            | Message::HelloArena { epoch, .. }
            | Message::PresentArena { epoch, .. }
            | Message::Scene { epoch, .. }
            | Message::SceneArena { epoch, .. }
            | Message::Remove { epoch, .. }
            | Message::Shutdown { epoch }
            | Message::Ready { epoch }
            | Message::Presented { epoch, .. }
            | Message::Error { epoch, .. }
            | Message::Capture { epoch, .. }
            | Message::CaptureArena { epoch, .. }
            | Message::Captured { epoch, .. }
            | Message::CaptureFailed { epoch, .. } => *epoch,
        }
    }
}

#[derive(Debug)]
pub enum IpcError {
    Closed,
    WouldBlock,
    Io(Errno),
    Protocol(&'static str),
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpcError::Closed => write!(f, "peer closed"),
            IpcError::WouldBlock => write!(f, "would block"),
            IpcError::Io(e) => write!(f, "io: {e}"),
            IpcError::Protocol(reason) => write!(f, "protocol: {reason}"),
        }
    }
}

impl std::error::Error for IpcError {}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], IpcError> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or(IpcError::Protocol("cursor overflow"))?;
        if end > self.bytes.len() {
            return Err(IpcError::Protocol("short payload"));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
    fn u16(&mut self) -> Result<u16, IpcError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, IpcError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i32(&mut self) -> Result<i32, IpcError> {
        let b = self.take(4)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> Result<u64, IpcError> {
        let b = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(b);
        Ok(u64::from_le_bytes(a))
    }
    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }
}

fn validate_capture_dimensions(width: u32, height: u32) -> Result<(), IpcError> {
    if width == 0 || height == 0 {
        return Err(IpcError::Protocol("invalid capture dimensions"));
    }
    if !capture_geometry_fits(width, height) {
        return Err(IpcError::Protocol("capture dimensions over limit"));
    }
    Ok(())
}

fn validate_layer_meta(meta: &LayerMeta) -> Result<(), IpcError> {
    if meta.width == 0 || meta.height == 0 {
        return Err(IpcError::Protocol("zero surface dimension"));
    }
    // The IPC layer envelope carries both client layers (bounded at
    // acquisition to MAX_SURFACE_DIM/MAX_SNAPSHOT_BYTES) and authority-owned
    // output-sized layers (secure blank/lock, bounded by the output class).
    if meta.width > MAX_OUTPUT_DIM || meta.height > MAX_OUTPUT_DIM {
        return Err(IpcError::Protocol("surface dimension over limit"));
    }
    if meta.pixel_len().is_none() {
        return Err(IpcError::Protocol("snapshot over limit"));
    }
    if meta.tile_width == 0
        || meta.tile_height == 0
        || meta.tile_width > MAX_OUTPUT_DIM
        || meta.tile_height > MAX_OUTPUT_DIM
    {
        return Err(IpcError::Protocol("invalid tile dimension"));
    }
    if meta.stack as usize >= MAX_LAYERS {
        return Err(IpcError::Protocol("invalid stack index"));
    }
    if meta.border.width > 64 {
        return Err(IpcError::Protocol("invalid border width"));
    }
    if meta.src_x.unsigned_abs() > MAX_OUTPUT_DIM
        || meta.src_y.unsigned_abs() > MAX_OUTPUT_DIM
        || !meta.clip.validate_with_dim(MAX_OUTPUT_DIM)
    {
        return Err(IpcError::Protocol("invalid layer source/clip"));
    }
    if meta.opacity > crate::core::wm::MAX_WINDOW_OPACITY_MILLI {
        return Err(IpcError::Protocol("invalid opacity"));
    }
    Ok(())
}

fn validate_damage_rects(rects: &[IpcRect]) -> Result<(), IpcError> {
    if rects.len() > MAX_DAMAGE_RECTS {
        return Err(IpcError::Protocol("too many damage rects"));
    }
    if rects.iter().any(|rect| !rect.validate(MAX_OUTPUT_DIM)) {
        return Err(IpcError::Protocol("invalid damage rect"));
    }
    Ok(())
}

fn validate_snapshot_damage(rects: &[IpcRect], meta: &LayerMeta) -> Result<(), IpcError> {
    validate_damage_rects(rects)?;
    if rects
        .iter()
        .any(|rect| rect.clipped_to(meta.width, meta.height).as_ref() != Some(rect))
    {
        return Err(IpcError::Protocol("invalid snapshot damage rect"));
    }
    Ok(())
}

fn encode_damage_rects(out: &mut Vec<u8>, rects: &[IpcRect]) {
    for rect in rects {
        put_i32(out, rect.x);
        put_i32(out, rect.y);
        put_u32(out, rect.width);
        put_u32(out, rect.height);
    }
}

fn decode_damage_rects(cur: &mut Cursor<'_>, count: usize) -> Result<Vec<IpcRect>, IpcError> {
    if count > MAX_DAMAGE_RECTS {
        return Err(IpcError::Protocol("too many damage rects"));
    }
    let mut rects = Vec::with_capacity(count);
    for _ in 0..count {
        rects.push(IpcRect {
            x: cur.i32()?,
            y: cur.i32()?,
            width: cur.u32()?,
            height: cur.u32()?,
        });
    }
    validate_damage_rects(&rects)?;
    Ok(rects)
}

fn validate_arena_slice(meta: &LayerMeta, offset: u64, len: u64) -> Result<(), IpcError> {
    validate_layer_meta(meta)?;
    let expect = u64::try_from(
        meta.pixel_len()
            .ok_or(IpcError::Protocol("snapshot over limit"))?,
    )
    .map_err(|_| IpcError::Protocol("arena length"))?;
    if len != expect {
        return Err(IpcError::Protocol("arena slice length mismatch"));
    }
    if !offset.is_multiple_of(ARENA_PAGE as u64) {
        return Err(IpcError::Protocol("arena offset not page aligned"));
    }
    let end = offset
        .checked_add(len)
        .ok_or(IpcError::Protocol("arena slice overflow"))?;
    if end > MAX_ARENA_BYTES as u64 {
        return Err(IpcError::Protocol("arena slice over limit"));
    }
    Ok(())
}

fn encode_layer_meta(out: &mut Vec<u8>, meta: &LayerMeta) {
    put_u64(out, meta.surface.connection.0);
    put_u64(out, meta.surface.surface);
    put_u64(out, meta.snapshot.0);
    put_u64(out, meta.generation);
    put_u32(out, meta.width);
    put_u32(out, meta.height);
    put_u32(out, meta.tile_width);
    put_u32(out, meta.tile_height);
    put_i32(out, meta.x);
    put_i32(out, meta.y);
    put_u32(out, meta.format.to_wl());
    put_u32(out, meta.stack);
    put_u32(out, meta.border.width);
    put_u32(out, meta.border.rgb);
    put_i32(out, meta.src_x);
    put_i32(out, meta.src_y);
    put_i32(out, meta.clip.x);
    put_i32(out, meta.clip.y);
    put_u32(out, meta.clip.width);
    put_u32(out, meta.clip.height);
    put_u32(out, u32::from(meta.dim));
    put_u32(out, u32::from(meta.opacity));
}

fn decode_border(cur: &mut Cursor<'_>) -> Result<BorderStyle, IpcError> {
    Ok(BorderStyle {
        width: cur.u32()?,
        rgb: cur.u32()?,
    })
}

fn decode_layer_meta(cur: &mut Cursor<'_>) -> Result<LayerMeta, IpcError> {
    let connection = cur.u64()?;
    let surface = cur.u64()?;
    let snapshot = cur.u64()?;
    let generation = cur.u64()?;
    let width = cur.u32()?;
    let height = cur.u32()?;
    let tile_width = cur.u32()?;
    let tile_height = cur.u32()?;
    let x = cur.i32()?;
    let y = cur.i32()?;
    let format_raw = cur.u32()?;
    let stack = cur.u32()?;
    let border = decode_border(cur)?;
    let src_x = cur.i32()?;
    let src_y = cur.i32()?;
    let clip = ClipRect {
        x: cur.i32()?,
        y: cur.i32()?,
        width: cur.u32()?,
        height: cur.u32()?,
    };
    let dim = u8::try_from(cur.u32()?).map_err(|_| IpcError::Protocol("invalid dim"))?;
    let opacity = u16::try_from(cur.u32()?).map_err(|_| IpcError::Protocol("invalid opacity"))?;
    let format =
        PixelFormat::from_wl(format_raw).ok_or(IpcError::Protocol("unsupported pixel format"))?;
    let meta = LayerMeta {
        surface: SurfaceKey {
            connection: crate::core::ConnectionId(connection),
            surface,
        },
        snapshot: SnapshotId(snapshot),
        generation,
        width,
        height,
        x,
        y,
        tile_width,
        tile_height,
        format,
        stack,
        border,
        src_x,
        src_y,
        clip,
        dim,
        opacity,
    };
    validate_layer_meta(&meta)?;
    Ok(meta)
}

pub fn encode_message(msg: &Message) -> Result<Vec<u8>, IpcError> {
    let mut out = Vec::new();
    encode_message_into(msg, &mut out)?;
    Ok(out)
}

/// Encode `msg` into `out`, reusing its existing allocation. `out` is cleared
/// and contains the complete frame on success. An error may leave partial
/// bytes in `out`; the next call clears them.
pub fn encode_message_into(msg: &Message, out: &mut Vec<u8>) -> Result<(), IpcError> {
    out.clear();
    out.resize(IPC_HEADER_LEN, 0);
    let (kind, epoch, seq, arg0, arg1, arg2, arg3): (u16, u64, u64, u64, u64, u64, u64) = match msg
    {
        Message::Hello { epoch, seq, layers } => {
            if layers.len() > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            for (index, layer) in layers.iter().enumerate() {
                validate_layer_meta(layer)?;
                if layer.stack as usize != index {
                    return Err(IpcError::Protocol("hello layer stack order mismatch"));
                }
                encode_layer_meta(out, layer);
            }
            (KIND_HELLO, *epoch, *seq, layers.len() as u64, 0, 0, 0)
        }
        Message::Present {
            epoch,
            seq,
            layer,
            damage,
            snapshot_damage,
        } => {
            validate_layer_meta(layer)?;
            validate_damage_rects(damage)?;
            validate_snapshot_damage(snapshot_damage, layer)?;
            put_u32(out, layer.width);
            put_u32(out, layer.height);
            put_i32(out, layer.x);
            put_i32(out, layer.y);
            put_u32(out, layer.tile_width);
            put_u32(out, layer.tile_height);
            put_u32(out, layer.format.to_wl());
            put_u32(out, layer.stack);
            put_u32(out, layer.border.width);
            put_u32(out, layer.border.rgb);
            put_u64(out, layer.snapshot.0);
            put_i32(out, layer.src_x);
            put_i32(out, layer.src_y);
            put_i32(out, layer.clip.x);
            put_i32(out, layer.clip.y);
            put_u32(out, layer.clip.width);
            put_u32(out, layer.clip.height);
            put_u32(out, u32::from(layer.dim));
            put_u32(out, u32::from(layer.opacity));
            put_u32(out, snapshot_damage.len() as u32);
            encode_damage_rects(out, damage);
            encode_damage_rects(out, snapshot_damage);
            (
                KIND_PRESENT,
                *epoch,
                *seq,
                layer.surface.connection.0,
                layer.surface.surface,
                layer.generation,
                damage.len() as u64,
            )
        }
        Message::HelloArena { epoch, seq, layers } => {
            if layers.len() > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            for (index, layer) in layers.iter().enumerate() {
                validate_arena_slice(&layer.meta, layer.offset, layer.len)?;
                if layer.meta.stack as usize != index {
                    return Err(IpcError::Protocol("hello arena layer stack order mismatch"));
                }
                encode_layer_meta(out, &layer.meta);
                put_u64(out, layer.offset);
                put_u64(out, layer.len);
            }
            (KIND_HELLO_ARENA, *epoch, *seq, layers.len() as u64, 0, 0, 0)
        }
        Message::Scene {
            epoch,
            seq,
            layers,
            damage,
        } => {
            if layers.len() > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            validate_damage_rects(damage)?;
            for (index, layer) in layers.iter().enumerate() {
                validate_layer_meta(layer)?;
                if layer.stack as usize != index {
                    return Err(IpcError::Protocol("scene layer stack order mismatch"));
                }
                encode_layer_meta(out, layer);
            }
            encode_damage_rects(out, damage);
            (
                KIND_SCENE,
                *epoch,
                *seq,
                layers.len() as u64,
                damage.len() as u64,
                0,
                0,
            )
        }
        Message::SceneArena {
            epoch,
            seq,
            layers,
            damage,
        } => {
            if layers.len() > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            validate_damage_rects(damage)?;
            for (index, layer) in layers.iter().enumerate() {
                validate_arena_slice(&layer.meta, layer.offset, layer.len)?;
                if layer.meta.stack as usize != index {
                    return Err(IpcError::Protocol("scene arena layer stack order mismatch"));
                }
                encode_layer_meta(out, &layer.meta);
                put_u64(out, layer.offset);
                put_u64(out, layer.len);
            }
            encode_damage_rects(out, damage);
            (
                KIND_SCENE_ARENA,
                *epoch,
                *seq,
                layers.len() as u64,
                damage.len() as u64,
                0,
                0,
            )
        }
        Message::Capture {
            epoch,
            capture_id,
            width,
            height,
            layers,
        } => {
            validate_capture_dimensions(*width, *height)?;
            if layers.len() > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            for (index, layer) in layers.iter().enumerate() {
                validate_layer_meta(layer)?;
                if layer.stack as usize != index {
                    return Err(IpcError::Protocol("capture layer stack order mismatch"));
                }
                encode_layer_meta(out, layer);
            }
            (
                KIND_CAPTURE,
                *epoch,
                *capture_id,
                u64::from(*width),
                u64::from(*height),
                layers.len() as u64,
                0,
            )
        }
        Message::CaptureArena {
            epoch,
            capture_id,
            width,
            height,
            layers,
        } => {
            validate_capture_dimensions(*width, *height)?;
            if layers.len() > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            for (index, layer) in layers.iter().enumerate() {
                validate_arena_slice(&layer.meta, layer.offset, layer.len)?;
                if layer.meta.stack as usize != index {
                    return Err(IpcError::Protocol(
                        "capture arena layer stack order mismatch",
                    ));
                }
                encode_layer_meta(out, &layer.meta);
                put_u64(out, layer.offset);
                put_u64(out, layer.len);
            }
            (
                KIND_CAPTURE_ARENA,
                *epoch,
                *capture_id,
                u64::from(*width),
                u64::from(*height),
                layers.len() as u64,
                0,
            )
        }
        Message::Captured {
            epoch,
            capture_id,
            width,
            height,
            byte_len,
            hash,
        } => {
            validate_capture_dimensions(*width, *height)?;
            if *byte_len > MAX_CAPTURE_FILE_BYTES as u64 {
                return Err(IpcError::Protocol("capture byte length over limit"));
            }
            (
                KIND_CAPTURED,
                *epoch,
                *capture_id,
                u64::from(*width),
                u64::from(*height),
                *byte_len,
                *hash,
            )
        }
        Message::CaptureFailed {
            epoch,
            capture_id,
            code,
        } => (
            KIND_CAPTURE_FAILED,
            *epoch,
            *capture_id,
            u64::from(*code),
            0,
            0,
            0,
        ),
        Message::PresentArena {
            epoch,
            seq,
            layer,
            offset,
            len,
            damage,
        } => {
            validate_arena_slice(layer, *offset, *len)?;
            validate_damage_rects(damage)?;
            put_u32(out, layer.width);
            put_u32(out, layer.height);
            put_i32(out, layer.x);
            put_i32(out, layer.y);
            put_u32(out, layer.tile_width);
            put_u32(out, layer.tile_height);
            put_u32(out, layer.format.to_wl());
            put_u32(out, layer.stack);
            put_u32(out, layer.border.width);
            put_u32(out, layer.border.rgb);
            put_u64(out, layer.snapshot.0);
            put_i32(out, layer.src_x);
            put_i32(out, layer.src_y);
            put_i32(out, layer.clip.x);
            put_i32(out, layer.clip.y);
            put_u32(out, layer.clip.width);
            put_u32(out, layer.clip.height);
            put_u32(out, u32::from(layer.dim));
            put_u32(out, u32::from(layer.opacity));
            put_u64(out, *offset);
            put_u64(out, *len);
            encode_damage_rects(out, damage);
            (
                KIND_PRESENT_ARENA,
                *epoch,
                *seq,
                layer.surface.connection.0,
                layer.surface.surface,
                layer.generation,
                damage.len() as u64,
            )
        }
        Message::Remove {
            epoch,
            seq,
            surface,
            generation,
        } => (
            KIND_REMOVE,
            *epoch,
            *seq,
            surface.connection.0,
            surface.surface,
            *generation,
            0,
        ),
        Message::Shutdown { epoch } => (KIND_SHUTDOWN, *epoch, 0, 0, 0, 0, 0),
        Message::Ready { epoch } => (KIND_READY, *epoch, 0, 0, 0, 0, 0),
        Message::Presented {
            epoch,
            seq,
            frame_seq,
            timestamp_ns,
            stats,
        } => {
            put_u32(out, stats.composed_pixels);
            put_u32(out, stats.reused_layers);
            put_u32(out, stats.flags());
            put_u32(out, 0);
            put_u32(out, stats.output_pixel_bytes);
            put_u32(out, stats.output_write_bytes);
            put_u32(out, stats.output_slots_valid);
            put_u32(out, 0);
            (
                KIND_PRESENTED,
                *epoch,
                *seq,
                *frame_seq,
                *timestamp_ns,
                0,
                0,
            )
        }
        Message::Error {
            epoch,
            code,
            message,
        } => {
            if message.len() > MAX_ERROR_TEXT {
                return Err(IpcError::Protocol("error text too long"));
            }
            out.extend_from_slice(message.as_bytes());
            (KIND_ERROR, *epoch, 0, *code as u64, 0, 0, 0)
        }
    };
    let payload_len = out.len() - IPC_HEADER_LEN;
    if payload_len > MAX_MESSAGE_BYTES - IPC_HEADER_LEN {
        out.clear();
        return Err(IpcError::Protocol("payload over limit"));
    }
    let mut header = [0u8; IPC_HEADER_LEN];
    header[0..4].copy_from_slice(&IPC_MAGIC.to_le_bytes());
    header[4..6].copy_from_slice(&IPC_VERSION.to_le_bytes());
    header[6..8].copy_from_slice(&kind.to_le_bytes());
    header[8..16].copy_from_slice(&epoch.to_le_bytes());
    header[16..24].copy_from_slice(&seq.to_le_bytes());
    header[24..32].copy_from_slice(&arg0.to_le_bytes());
    header[32..40].copy_from_slice(&arg1.to_le_bytes());
    header[40..48].copy_from_slice(&arg2.to_le_bytes());
    header[48..56].copy_from_slice(&arg3.to_le_bytes());
    header[56..60].copy_from_slice(&(payload_len as u32).to_le_bytes());
    header[60..64].copy_from_slice(&(msg.expected_fds() as u32).to_le_bytes());
    out[..IPC_HEADER_LEN].copy_from_slice(&header);
    Ok(())
}

pub fn decode_message(
    bytes: &[u8],
    fds: Vec<OwnedFd>,
) -> Result<(Message, Vec<OwnedFd>), IpcError> {
    // `fds` is dropped on every error path, closing any unexpected descriptors.
    if bytes.len() < IPC_HEADER_LEN {
        return Err(IpcError::Protocol("short header"));
    }
    let mut cur = Cursor::new(bytes);
    let magic = cur.u32()?;
    if magic != IPC_MAGIC {
        return Err(IpcError::Protocol("bad magic"));
    }
    let version = cur.u16()?;
    if version != IPC_VERSION {
        return Err(IpcError::Protocol("bad version"));
    }
    let kind = cur.u16()?;
    let epoch = cur.u64()?;
    let seq = cur.u64()?;
    let arg0 = cur.u64()?;
    let arg1 = cur.u64()?;
    let arg2 = cur.u64()?;
    let arg3 = cur.u64()?;
    let payload_len = cur.u32()? as usize;
    let fd_count = cur.u32()? as usize;
    if bytes.len() != IPC_HEADER_LEN + payload_len {
        return Err(IpcError::Protocol("length mismatch"));
    }
    if fd_count > MAX_FDS_PER_MESSAGE {
        return Err(IpcError::Protocol("fd count over limit"));
    }
    let mut payload = Cursor::new(&bytes[IPC_HEADER_LEN..]);

    let msg = match kind {
        KIND_HELLO => {
            if arg1 != 0 || arg2 != 0 || arg3 != 0 {
                return Err(IpcError::Protocol("nonzero hello fields"));
            }
            let count = usize::try_from(arg0).map_err(|_| IpcError::Protocol("layer count"))?;
            if count > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            if payload_len != count * LAYER_RECORD_LEN {
                return Err(IpcError::Protocol("hello payload length"));
            }
            let mut layers = Vec::with_capacity(count);
            for index in 0..count {
                let meta = decode_layer_meta(&mut payload)?;
                if meta.stack as usize != index {
                    return Err(IpcError::Protocol("hello layer stack order mismatch"));
                }
                layers.push(meta);
            }
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing hello bytes"));
            }
            Message::Hello { epoch, seq, layers }
        }
        KIND_PRESENT => {
            let damage_count =
                usize::try_from(arg3).map_err(|_| IpcError::Protocol("damage count"))?;
            if damage_count > MAX_DAMAGE_RECTS {
                return Err(IpcError::Protocol("too many damage rects"));
            }
            if payload_len < PRESENT_PAYLOAD_LEN + damage_count * DAMAGE_RECT_LEN {
                return Err(IpcError::Protocol("present payload length"));
            }
            let width = payload.u32()?;
            let height = payload.u32()?;
            let x = payload.i32()?;
            let y = payload.i32()?;
            let tile_width = payload.u32()?;
            let tile_height = payload.u32()?;
            let format_raw = payload.u32()?;
            let stack = payload.u32()?;
            let border = decode_border(&mut payload)?;
            let snapshot = payload.u64()?;
            let src_x = payload.i32()?;
            let src_y = payload.i32()?;
            let clip = ClipRect {
                x: payload.i32()?,
                y: payload.i32()?,
                width: payload.u32()?,
                height: payload.u32()?,
            };
            let dim =
                u8::try_from(payload.u32()?).map_err(|_| IpcError::Protocol("invalid dim"))?;
            let opacity =
                u16::try_from(payload.u32()?).map_err(|_| IpcError::Protocol("invalid opacity"))?;
            let snapshot_damage_count = usize::try_from(payload.u32()?)
                .map_err(|_| IpcError::Protocol("snapshot damage count"))?;
            if snapshot_damage_count > MAX_DAMAGE_RECTS {
                return Err(IpcError::Protocol("too many damage rects"));
            }
            if payload_len
                != PRESENT_PAYLOAD_LEN + (damage_count + snapshot_damage_count) * DAMAGE_RECT_LEN
            {
                return Err(IpcError::Protocol("present payload length"));
            }
            let format = PixelFormat::from_wl(format_raw)
                .ok_or(IpcError::Protocol("unsupported pixel format"))?;
            let layer = LayerMeta {
                surface: SurfaceKey {
                    connection: crate::core::ConnectionId(arg0),
                    surface: arg1,
                },
                snapshot: SnapshotId(snapshot),
                generation: arg2,
                width,
                height,
                x,
                y,
                tile_width,
                tile_height,
                format,
                stack,
                border,
                src_x,
                src_y,
                clip,
                dim,
                opacity,
            };
            validate_layer_meta(&layer)?;
            let damage = decode_damage_rects(&mut payload, damage_count)?;
            let snapshot_damage = decode_damage_rects(&mut payload, snapshot_damage_count)?;
            validate_snapshot_damage(&snapshot_damage, &layer)?;
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing present bytes"));
            }
            Message::Present {
                epoch,
                seq,
                layer,
                damage,
                snapshot_damage,
            }
        }
        KIND_HELLO_ARENA => {
            if arg1 != 0 || arg2 != 0 || arg3 != 0 {
                return Err(IpcError::Protocol("nonzero hello arena fields"));
            }
            let count = usize::try_from(arg0).map_err(|_| IpcError::Protocol("layer count"))?;
            if count > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            if payload_len != count * ARENA_LAYER_RECORD_LEN {
                return Err(IpcError::Protocol("hello arena payload length"));
            }
            let mut layers = Vec::with_capacity(count);
            for index in 0..count {
                let meta = decode_layer_meta(&mut payload)?;
                if meta.stack as usize != index {
                    return Err(IpcError::Protocol("hello arena layer stack order mismatch"));
                }
                let offset = payload.u64()?;
                let len = payload.u64()?;
                validate_arena_slice(&meta, offset, len)?;
                layers.push(ArenaLayer { meta, offset, len });
            }
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing hello arena bytes"));
            }
            Message::HelloArena { epoch, seq, layers }
        }
        KIND_SCENE => {
            if arg2 != 0 || arg3 != 0 {
                return Err(IpcError::Protocol("nonzero scene fields"));
            }
            let count = usize::try_from(arg0).map_err(|_| IpcError::Protocol("layer count"))?;
            if count > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            let damage_count =
                usize::try_from(arg1).map_err(|_| IpcError::Protocol("damage count"))?;
            if damage_count > MAX_DAMAGE_RECTS {
                return Err(IpcError::Protocol("too many damage rects"));
            }
            if payload_len != count * LAYER_RECORD_LEN + damage_count * DAMAGE_RECT_LEN {
                return Err(IpcError::Protocol("scene payload length"));
            }
            let mut layers = Vec::with_capacity(count);
            for index in 0..count {
                let meta = decode_layer_meta(&mut payload)?;
                if meta.stack as usize != index {
                    return Err(IpcError::Protocol("scene layer stack order mismatch"));
                }
                layers.push(meta);
            }
            let damage = decode_damage_rects(&mut payload, damage_count)?;
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing scene bytes"));
            }
            Message::Scene {
                epoch,
                seq,
                layers,
                damage,
            }
        }
        KIND_SCENE_ARENA => {
            if arg2 != 0 || arg3 != 0 {
                return Err(IpcError::Protocol("nonzero scene arena fields"));
            }
            let count = usize::try_from(arg0).map_err(|_| IpcError::Protocol("layer count"))?;
            if count > MAX_LAYERS {
                return Err(IpcError::Protocol("too many layers"));
            }
            let damage_count =
                usize::try_from(arg1).map_err(|_| IpcError::Protocol("damage count"))?;
            if damage_count > MAX_DAMAGE_RECTS {
                return Err(IpcError::Protocol("too many damage rects"));
            }
            if payload_len != count * ARENA_LAYER_RECORD_LEN + damage_count * DAMAGE_RECT_LEN {
                return Err(IpcError::Protocol("scene arena payload length"));
            }
            let mut layers = Vec::with_capacity(count);
            for index in 0..count {
                let meta = decode_layer_meta(&mut payload)?;
                if meta.stack as usize != index {
                    return Err(IpcError::Protocol("scene arena layer stack order mismatch"));
                }
                let offset = payload.u64()?;
                let len = payload.u64()?;
                validate_arena_slice(&meta, offset, len)?;
                layers.push(ArenaLayer { meta, offset, len });
            }
            let damage = decode_damage_rects(&mut payload, damage_count)?;
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing scene arena bytes"));
            }
            Message::SceneArena {
                epoch,
                seq,
                layers,
                damage,
            }
        }
        KIND_PRESENT_ARENA => {
            let damage_count =
                usize::try_from(arg3).map_err(|_| IpcError::Protocol("damage count"))?;
            if damage_count > MAX_DAMAGE_RECTS {
                return Err(IpcError::Protocol("too many damage rects"));
            }
            if payload_len != PRESENT_ARENA_PAYLOAD_LEN + damage_count * DAMAGE_RECT_LEN {
                return Err(IpcError::Protocol("present arena payload length"));
            }
            let width = payload.u32()?;
            let height = payload.u32()?;
            let x = payload.i32()?;
            let y = payload.i32()?;
            let tile_width = payload.u32()?;
            let tile_height = payload.u32()?;
            let format_raw = payload.u32()?;
            let stack = payload.u32()?;
            let border = decode_border(&mut payload)?;
            let snapshot = payload.u64()?;
            let src_x = payload.i32()?;
            let src_y = payload.i32()?;
            let clip = ClipRect {
                x: payload.i32()?,
                y: payload.i32()?,
                width: payload.u32()?,
                height: payload.u32()?,
            };
            let dim =
                u8::try_from(payload.u32()?).map_err(|_| IpcError::Protocol("invalid dim"))?;
            let opacity =
                u16::try_from(payload.u32()?).map_err(|_| IpcError::Protocol("invalid opacity"))?;
            let offset = payload.u64()?;
            let len = payload.u64()?;
            let format = PixelFormat::from_wl(format_raw)
                .ok_or(IpcError::Protocol("unsupported pixel format"))?;
            let layer = LayerMeta {
                surface: SurfaceKey {
                    connection: crate::core::ConnectionId(arg0),
                    surface: arg1,
                },
                snapshot: SnapshotId(snapshot),
                generation: arg2,
                width,
                height,
                x,
                y,
                tile_width,
                tile_height,
                format,
                stack,
                border,
                src_x,
                src_y,
                clip,
                dim,
                opacity,
            };
            validate_arena_slice(&layer, offset, len)?;
            let damage = decode_damage_rects(&mut payload, damage_count)?;
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing present arena bytes"));
            }
            Message::PresentArena {
                epoch,
                seq,
                layer,
                offset,
                len,
                damage,
            }
        }
        KIND_REMOVE => {
            if payload_len != 0 || arg3 != 0 {
                return Err(IpcError::Protocol("remove trailing data"));
            }
            Message::Remove {
                epoch,
                seq,
                surface: SurfaceKey {
                    connection: crate::core::ConnectionId(arg0),
                    surface: arg1,
                },
                generation: arg2,
            }
        }
        KIND_SHUTDOWN => {
            if seq != 0 || arg0 != 0 || arg1 != 0 || arg2 != 0 || arg3 != 0 || payload_len != 0 {
                return Err(IpcError::Protocol("shutdown trailing data"));
            }
            Message::Shutdown { epoch }
        }
        KIND_READY => {
            if seq != 0 || arg0 != 0 || arg1 != 0 || arg2 != 0 || arg3 != 0 || payload_len != 0 {
                return Err(IpcError::Protocol("ready trailing data"));
            }
            Message::Ready { epoch }
        }
        KIND_PRESENTED => {
            if arg2 != 0 || arg3 != 0 || payload_len != PRESENTED_PAYLOAD_LEN {
                return Err(IpcError::Protocol("presented payload length"));
            }
            let composed_pixels = payload.u32()?;
            let reused_layers = payload.u32()?;
            let flags = payload.u32()?;
            let reserved = payload.u32()?;
            if reserved != 0 {
                return Err(IpcError::Protocol("nonzero presented reserved"));
            }
            if flags & !0b11_1111 != 0 {
                return Err(IpcError::Protocol("invalid presented flags"));
            }
            let output_pixel_bytes = payload.u32()?;
            let output_write_bytes = payload.u32()?;
            let output_slots_valid = payload.u32()?;
            let output_reserved = payload.u32()?;
            if output_reserved != 0 {
                return Err(IpcError::Protocol("nonzero presented output reserved"));
            }
            if output_slots_valid > 2 {
                return Err(IpcError::Protocol("invalid presented output slots"));
            }
            let stats = PresentedStats {
                composed_pixels,
                reused_layers,
                full_recompose: flags & 1 != 0,
                damage_recompose: flags & 2 != 0,
                skipped_compose: flags & 4 != 0,
                parent_acknowledged: flags & 8 != 0,
                output_pixel_bytes,
                output_write_bytes,
                output_slots_valid,
                output_partial_write: flags & 16 != 0,
                output_full_write: flags & 32 != 0,
            };
            Message::Presented {
                epoch,
                seq,
                frame_seq: arg0,
                timestamp_ns: arg1,
                stats,
            }
        }
        KIND_CAPTURE => {
            if arg3 != 0 {
                return Err(IpcError::Protocol("nonzero capture field"));
            }
            let width = u32::try_from(arg0).map_err(|_| IpcError::Protocol("capture width"))?;
            let height = u32::try_from(arg1).map_err(|_| IpcError::Protocol("capture height"))?;
            validate_capture_dimensions(width, height)?;
            if arg2 > MAX_LAYERS as u64 {
                return Err(IpcError::Protocol("too many layers"));
            }
            let count = arg2 as usize;
            if payload_len != count * LAYER_RECORD_LEN {
                return Err(IpcError::Protocol("capture payload length"));
            }
            let mut layers = Vec::with_capacity(count);
            for index in 0..count {
                let meta = decode_layer_meta(&mut payload)?;
                if meta.stack as usize != index {
                    return Err(IpcError::Protocol("capture layer stack order mismatch"));
                }
                layers.push(meta);
            }
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing capture bytes"));
            }
            Message::Capture {
                epoch,
                capture_id: seq,
                width,
                height,
                layers,
            }
        }
        KIND_CAPTURE_ARENA => {
            if arg3 != 0 {
                return Err(IpcError::Protocol("nonzero capture arena field"));
            }
            let width = u32::try_from(arg0).map_err(|_| IpcError::Protocol("capture width"))?;
            let height = u32::try_from(arg1).map_err(|_| IpcError::Protocol("capture height"))?;
            validate_capture_dimensions(width, height)?;
            if arg2 > MAX_LAYERS as u64 {
                return Err(IpcError::Protocol("too many layers"));
            }
            let count = arg2 as usize;
            if payload_len != count * ARENA_LAYER_RECORD_LEN {
                return Err(IpcError::Protocol("capture arena payload length"));
            }
            let mut layers = Vec::with_capacity(count);
            for index in 0..count {
                let meta = decode_layer_meta(&mut payload)?;
                if meta.stack as usize != index {
                    return Err(IpcError::Protocol(
                        "capture arena layer stack order mismatch",
                    ));
                }
                let offset = payload.u64()?;
                let len = payload.u64()?;
                validate_arena_slice(&meta, offset, len)?;
                layers.push(ArenaLayer { meta, offset, len });
            }
            if payload.remaining() != 0 {
                return Err(IpcError::Protocol("trailing capture arena bytes"));
            }
            Message::CaptureArena {
                epoch,
                capture_id: seq,
                width,
                height,
                layers,
            }
        }
        KIND_CAPTURED => {
            if payload_len != 0 {
                return Err(IpcError::Protocol("captured trailing data"));
            }
            let width = u32::try_from(arg0).map_err(|_| IpcError::Protocol("capture width"))?;
            let height = u32::try_from(arg1).map_err(|_| IpcError::Protocol("capture height"))?;
            validate_capture_dimensions(width, height)?;
            let byte_len = arg2;
            if byte_len > MAX_CAPTURE_FILE_BYTES as u64 {
                return Err(IpcError::Protocol("capture byte length over limit"));
            }
            Message::Captured {
                epoch,
                capture_id: seq,
                width,
                height,
                byte_len,
                hash: arg3,
            }
        }
        KIND_CAPTURE_FAILED => {
            if arg1 != 0 || arg2 != 0 || arg3 != 0 || payload_len != 0 {
                return Err(IpcError::Protocol("capture failed trailing data"));
            }
            Message::CaptureFailed {
                epoch,
                capture_id: seq,
                code: u32::try_from(arg0).map_err(|_| IpcError::Protocol("capture error code"))?,
            }
        }
        KIND_ERROR => {
            if seq != 0 || arg1 != 0 || arg2 != 0 || arg3 != 0 {
                return Err(IpcError::Protocol("error trailing fields"));
            }
            if payload_len > MAX_ERROR_TEXT {
                return Err(IpcError::Protocol("error text too long"));
            }
            let text = std::str::from_utf8(&bytes[IPC_HEADER_LEN..])
                .map_err(|_| IpcError::Protocol("error text not utf8"))?;
            Message::Error {
                epoch,
                code: arg0 as u32,
                message: text.to_owned(),
            }
        }
        _ => return Err(IpcError::Protocol("unknown message kind")),
    };

    if fds.len() != msg.expected_fds() {
        return Err(IpcError::Protocol("descriptor count mismatch"));
    }
    Ok((msg, fds))
}

pub fn send_message(
    socket: BorrowedFd<'_>,
    msg: &Message,
    fds: &[BorrowedFd<'_>],
) -> Result<(), IpcError> {
    let mut buf = Vec::new();
    send_message_into(socket, msg, fds, &mut buf)
}

/// Send `msg` using `buf` as a reusable encoding buffer (no steady-state heap
/// allocation once the buffer has grown to the message size).
pub fn send_message_into(
    socket: BorrowedFd<'_>,
    msg: &Message,
    fds: &[BorrowedFd<'_>],
    buf: &mut Vec<u8>,
) -> Result<(), IpcError> {
    if fds.len() != msg.expected_fds() {
        return Err(IpcError::Protocol("descriptor count mismatch on send"));
    }
    encode_message_into(msg, buf)?;
    let mut cmsg_space =
        [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS_PER_MESSAGE))];
    let mut ctrl = SendAncillaryBuffer::new(&mut cmsg_space);
    if !fds.is_empty() && !ctrl.push(SendAncillaryMessage::ScmRights(fds)) {
        return Err(IpcError::Protocol("ancillary buffer full"));
    }
    let iov = [IoSlice::new(buf)];
    loop {
        match sendmsg(
            socket,
            &iov,
            &mut ctrl,
            SendFlags::DONTWAIT | SendFlags::NOSIGNAL,
        ) {
            Ok(n) if n == buf.len() => return Ok(()),
            Ok(_) => return Err(IpcError::Protocol("short send")),
            Err(Errno::INTR) => continue,
            Err(Errno::AGAIN) => return Err(IpcError::WouldBlock),
            Err(e) => return Err(IpcError::Io(e)),
        }
    }
}

pub fn recv_message(
    socket: BorrowedFd<'_>,
    nonblocking: bool,
) -> Result<Option<(Message, Vec<OwnedFd>)>, IpcError> {
    let mut buf = Vec::new();
    recv_message_into(socket, nonblocking, &mut buf)
}

/// Receive one message using `buf` as a reusable receive buffer. The buffer is
/// sized to `MAX_MESSAGE_BYTES` once and reused thereafter; decoded messages
/// own their fields so `buf` is free for the next receive.
pub fn recv_message_into(
    socket: BorrowedFd<'_>,
    nonblocking: bool,
    buf: &mut Vec<u8>,
) -> Result<Option<(Message, Vec<OwnedFd>)>, IpcError> {
    if buf.len() != MAX_MESSAGE_BYTES {
        buf.resize(MAX_MESSAGE_BYTES, 0);
    }
    let mut cmsg_space =
        [MaybeUninit::<u8>::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS_PER_MESSAGE))];
    let mut ctrl = RecvAncillaryBuffer::new(&mut cmsg_space);
    let mut flags = RecvFlags::TRUNC | RecvFlags::CMSG_CLOEXEC;
    if nonblocking {
        flags |= RecvFlags::DONTWAIT;
    }
    let result = loop {
        let mut iov = [std::io::IoSliceMut::new(buf.as_mut_slice())];
        match recvmsg(socket, &mut iov, &mut ctrl, flags) {
            Ok(r) => break r,
            Err(Errno::INTR) => continue,
            Err(Errno::AGAIN) if nonblocking => return Ok(None),
            Err(Errno::AGAIN) => continue,
            Err(e) => return Err(IpcError::Io(e)),
        }
    };
    // Drain descriptors; dropping this vector closes them on any error path.
    let mut fds: Vec<OwnedFd> = Vec::new();
    let mut bad_ancillary = false;
    for ancillary in ctrl.drain() {
        match ancillary {
            RecvAncillaryMessage::ScmRights(iter) => {
                for fd in iter {
                    if fds.len() >= MAX_FDS_PER_MESSAGE {
                        bad_ancillary = true;
                    }
                    fds.push(fd);
                }
            }
            _ => bad_ancillary = true,
        }
    }
    if result.bytes == 0 {
        return Err(IpcError::Closed);
    }
    if result.flags.contains(ReturnFlags::CTRUNC) || bad_ancillary {
        return Err(IpcError::Protocol("ancillary data truncated or unexpected"));
    }
    if result.bytes > buf.len() || result.flags.contains(ReturnFlags::TRUNC) {
        return Err(IpcError::Protocol("message truncated"));
    }
    decode_message(&buf[..result.bytes], fds).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: crate::core::ConnectionId(1),
                surface: 2,
            },
            snapshot: SnapshotId(11),
            generation: 3,
            width: 16,
            height: 8,
            x: 4,
            y: -2,
            tile_width: 12,
            tile_height: 6,
            format: PixelFormat::Xrgb8888,
            stack: 0,
            border: BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            clip: ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        }
    }

    #[test]
    fn presented_stats_roundtrip_and_stack_order_validation() {
        let stats = PresentedStats {
            composed_pixels: 1234,
            reused_layers: 2,
            full_recompose: false,
            damage_recompose: true,
            skipped_compose: false,
            parent_acknowledged: true,
            output_pixel_bytes: 1200,
            output_write_bytes: 1264,
            output_slots_valid: 2,
            output_partial_write: true,
            output_full_write: false,
        };
        let msg = Message::Presented {
            epoch: 1,
            seq: 2,
            frame_seq: 3,
            timestamp_ns: 4,
            stats,
        };
        let bytes = encode_message(&msg).unwrap();
        let (decoded, fds) = decode_message(&bytes, vec![]).unwrap();
        assert!(fds.is_empty());
        assert_eq!(decoded, msg);

        // Presented output telemetry fields are strictly bounded and reserved
        // words must stay zero.
        let mut bad_slots = bytes.clone();
        let iface = IPC_HEADER_LEN + 24;
        bad_slots[iface..iface + 4].copy_from_slice(&3u32.to_le_bytes());
        assert!(matches!(
            decode_message(&bad_slots, vec![]),
            Err(IpcError::Protocol("invalid presented output slots"))
        ));
        let mut bad_reserved = bytes.clone();
        let iface = IPC_HEADER_LEN + 28;
        bad_reserved[iface..iface + 4].copy_from_slice(&1u32.to_le_bytes());
        assert!(matches!(
            decode_message(&bad_reserved, vec![]),
            Err(IpcError::Protocol("nonzero presented output reserved"))
        ));
        let mut bad_flags = bytes.clone();
        let iface = IPC_HEADER_LEN + 8;
        bad_flags[iface..iface + 4].copy_from_slice(&64u32.to_le_bytes());
        assert!(matches!(
            decode_message(&bad_flags, vec![]),
            Err(IpcError::Protocol("invalid presented flags"))
        ));

        // Scene layer vectors must carry the matching authority stack index.
        let other = LayerMeta {
            surface: SurfaceKey {
                connection: crate::core::ConnectionId(1),
                surface: 3,
            },
            ..meta()
        };
        let ordered = Message::Scene {
            epoch: 1,
            seq: 2,
            layers: vec![meta(), LayerMeta { stack: 1, ..other }],
            damage: Vec::new(),
        };
        let bytes = encode_message(&ordered).unwrap();
        let fd1 = rustix::fs::memfd_create("stack1", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let fd2 = rustix::fs::memfd_create("stack2", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        assert_eq!(decode_message(&bytes, vec![fd1, fd2]).unwrap().0, ordered);
        let wrong = Message::Scene {
            epoch: 1,
            seq: 2,
            layers: vec![meta(), other],
            damage: Vec::new(),
        };
        assert!(matches!(
            encode_message(&wrong),
            Err(IpcError::Protocol("scene layer stack order mismatch"))
        ));
    }

    #[test]
    fn damage_rects_roundtrip_and_reject_malformed_or_oversized() {
        let damage = vec![
            IpcRect {
                x: 1,
                y: 2,
                width: 3,
                height: 4,
            },
            IpcRect {
                x: -5,
                y: 6,
                width: 7,
                height: 8,
            },
        ];
        let present = Message::Present {
            epoch: 1,
            seq: 2,
            layer: meta(),
            damage: damage.clone(),
            snapshot_damage: Vec::new(),
        };
        let bytes = encode_message(&present).unwrap();
        let fd =
            rustix::fs::memfd_create("damage-present", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let (decoded, _fds) = decode_message(&bytes, vec![fd]).unwrap();
        assert_eq!(decoded, present);

        let pixel_len = u64::from(meta().width * meta().height * 4);
        let present_arena = Message::PresentArena {
            epoch: 1,
            seq: 3,
            layer: meta(),
            offset: ARENA_PAGE as u64,
            len: pixel_len,
            damage: damage.clone(),
        };
        let bytes = encode_message(&present_arena).unwrap();
        let (decoded, _fds) = decode_message(&bytes, vec![]).unwrap();
        assert_eq!(decoded, present_arena);

        let scene = Message::Scene {
            epoch: 1,
            seq: 4,
            layers: vec![meta()],
            damage: damage.clone(),
        };
        let bytes = encode_message(&scene).unwrap();
        let fd = rustix::fs::memfd_create("damage-scene", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let (decoded, _fds) = decode_message(&bytes, vec![fd]).unwrap();
        assert_eq!(decoded, scene);

        let scene_arena = Message::SceneArena {
            epoch: 1,
            seq: 5,
            layers: vec![ArenaLayer {
                meta: meta(),
                offset: ARENA_PAGE as u64,
                len: pixel_len,
            }],
            damage,
        };
        let bytes = encode_message(&scene_arena).unwrap();
        let (decoded, _fds) = decode_message(&bytes, vec![]).unwrap();
        assert_eq!(decoded, scene_arena);

        let too_many: Vec<IpcRect> = (0..=MAX_DAMAGE_RECTS)
            .map(|i| IpcRect {
                x: i as i32,
                y: 0,
                width: 1,
                height: 1,
            })
            .collect();
        assert!(matches!(
            encode_message(&Message::Present {
                epoch: 1,
                seq: 2,
                layer: meta(),
                damage: too_many,
                snapshot_damage: Vec::new(),
            }),
            Err(IpcError::Protocol("too many damage rects"))
        ));
        for bad in [
            IpcRect {
                x: 0,
                y: 0,
                width: 0,
                height: 1,
            },
            IpcRect {
                x: 0,
                y: 0,
                width: 1,
                height: 0,
            },
            IpcRect {
                x: 0,
                y: 0,
                width: MAX_OUTPUT_DIM + 1,
                height: 1,
            },
            IpcRect {
                x: i32::MAX,
                y: 0,
                width: 1,
                height: 1,
            },
        ] {
            assert!(matches!(
                encode_message(&Message::Scene {
                    epoch: 1,
                    seq: 2,
                    layers: vec![meta()],
                    damage: vec![bad],
                }),
                Err(IpcError::Protocol("invalid damage rect"))
            ));
        }

        // Decode rejects an oversized damage count and a malformed rect field.
        let present = Message::Present {
            epoch: 1,
            seq: 2,
            layer: meta(),
            damage: vec![IpcRect {
                x: 1,
                y: 2,
                width: 3,
                height: 4,
            }],
            snapshot_damage: Vec::new(),
        };
        let mut corrupt = encode_message(&present).unwrap();
        let count_at = 48;
        corrupt[count_at..count_at + 8]
            .copy_from_slice(&((MAX_DAMAGE_RECTS + 1) as u64).to_le_bytes());
        assert!(matches!(
            decode_message(&corrupt, vec![]),
            Err(IpcError::Protocol("too many damage rects"))
        ));
        let mut corrupt = encode_message(&present).unwrap();
        let width_at = IPC_HEADER_LEN + PRESENT_PAYLOAD_LEN + 8;
        corrupt[width_at..width_at + 4].copy_from_slice(&0u32.to_le_bytes());
        assert!(matches!(
            decode_message(&corrupt, vec![]),
            Err(IpcError::Protocol("invalid damage rect"))
        ));
    }

    #[test]
    fn snapshot_damage_roundtrips_and_rejects_outside_surface() {
        let damage = vec![IpcRect {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        }];
        let present = Message::Present {
            epoch: 1,
            seq: 2,
            layer: meta(),
            damage: Vec::new(),
            snapshot_damage: damage.clone(),
        };
        let bytes = encode_message(&present).unwrap();
        let fd =
            rustix::fs::memfd_create("snapshot-damage-present", rustix::fs::MemfdFlags::CLOEXEC)
                .unwrap();
        let (decoded, _fds) = decode_message(&bytes, vec![fd]).unwrap();
        assert_eq!(decoded, present);
        for bad in [
            IpcRect {
                x: -1,
                y: 0,
                width: 2,
                height: 2,
            },
            IpcRect {
                x: 15,
                y: 0,
                width: 2,
                height: 2,
            },
            IpcRect {
                x: 0,
                y: 7,
                width: 2,
                height: 2,
            },
        ] {
            assert!(matches!(
                encode_message(&Message::Present {
                    epoch: 1,
                    seq: 2,
                    layer: meta(),
                    damage: Vec::new(),
                    snapshot_damage: vec![bad],
                }),
                Err(IpcError::Protocol("invalid snapshot damage rect"))
            ));
        }
        let too_many: Vec<IpcRect> = (0..=MAX_DAMAGE_RECTS)
            .map(|i| IpcRect {
                x: i as i32 % 8,
                y: 0,
                width: 1,
                height: 1,
            })
            .collect();
        assert!(matches!(
            encode_message(&Message::Present {
                epoch: 1,
                seq: 2,
                layer: meta(),
                damage: Vec::new(),
                snapshot_damage: too_many,
            }),
            Err(IpcError::Protocol("too many damage rects"))
        ));
    }

    #[test]
    fn encode_decode_roundtrip() {
        let msg = Message::Present {
            epoch: 7,
            seq: 9,
            layer: meta(),
            damage: Vec::new(),
            snapshot_damage: Vec::new(),
        };
        let bytes = encode_message(&msg).unwrap();
        assert_eq!(
            decode_message(&bytes, vec![]).unwrap_err().to_string(),
            "protocol: descriptor count mismatch"
        );
        let mut fd = rustix::fs::memfd_create("test", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let _ = &mut fd;
        let (decoded, _fds) = decode_message(&bytes, vec![fd]).unwrap();
        assert_eq!(decoded, msg);
    }

    #[test]
    fn scene_messages_roundtrip_and_validate() {
        let scene = Message::Scene {
            epoch: 5,
            seq: 6,
            layers: vec![meta()],
            damage: Vec::new(),
        };
        let bytes = encode_message(&scene).unwrap();
        let fd =
            rustix::fs::memfd_create("scene-test-fd", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        let (decoded, fds) = decode_message(&bytes, vec![fd]).unwrap();
        assert_eq!(fds.len(), 1);
        assert_eq!(decoded, scene);
        // Empty scenes carry zero descriptors and remain valid.
        let empty = Message::Scene {
            epoch: 5,
            seq: 7,
            layers: Vec::new(),
            damage: Vec::new(),
        };
        let bytes = encode_message(&empty).unwrap();
        let (decoded, fds) = decode_message(&bytes, vec![]).unwrap();
        assert!(fds.is_empty());
        assert_eq!(decoded, empty);
        // Descriptor count mismatch is rejected.
        let bytes = encode_message(&scene).unwrap();
        assert!(matches!(
            decode_message(&bytes, vec![]),
            Err(IpcError::Protocol("descriptor count mismatch"))
        ));
        let pixel_len = u64::from(meta().width * meta().height * 4);
        let arena = Message::SceneArena {
            epoch: 5,
            seq: 8,
            layers: vec![ArenaLayer {
                meta: meta(),
                offset: ARENA_PAGE as u64,
                len: pixel_len,
            }],
            damage: Vec::new(),
        };
        let bytes = encode_message(&arena).unwrap();
        let (decoded, fds) = decode_message(&bytes, vec![]).unwrap();
        assert!(fds.is_empty());
        assert_eq!(decoded, arena);
    }

    #[test]
    fn arena_messages_roundtrip_and_validate_slices() {
        let pixel_len = u64::from(meta().width * meta().height * 4);
        assert_eq!(pixel_len, 512);
        let present = Message::PresentArena {
            epoch: 3,
            seq: 4,
            layer: meta(),
            offset: ARENA_PAGE as u64,
            len: pixel_len,
            damage: Vec::new(),
        };
        let bytes = encode_message(&present).unwrap();
        let (decoded, fds) = decode_message(&bytes, vec![]).unwrap();
        assert!(fds.is_empty());
        assert_eq!(decoded, present);

        let hello = Message::HelloArena {
            epoch: 3,
            seq: 5,
            layers: vec![ArenaLayer {
                meta: meta(),
                offset: ARENA_PAGE as u64,
                len: pixel_len,
            }],
        };
        let bytes = encode_message(&hello).unwrap();
        let (decoded, fds) = decode_message(&bytes, vec![]).unwrap();
        assert!(fds.is_empty());
        assert_eq!(decoded, hello);

        // Length must match geometry; offsets must be page aligned and in range.
        for bad in [
            Message::PresentArena {
                epoch: 3,
                seq: 4,
                layer: meta(),
                offset: ARENA_PAGE as u64,
                len: pixel_len - 1,
                damage: Vec::new(),
            },
            Message::PresentArena {
                epoch: 3,
                seq: 4,
                layer: meta(),
                offset: 1,
                len: pixel_len,
                damage: Vec::new(),
            },
            Message::PresentArena {
                epoch: 3,
                seq: 4,
                layer: meta(),
                offset: MAX_ARENA_BYTES as u64,
                len: pixel_len,
                damage: Vec::new(),
            },
        ] {
            assert!(matches!(encode_message(&bad), Err(IpcError::Protocol(_))));
        }

        // A descriptor passed with an arena message is rejected and closed.
        let fd =
            rustix::fs::memfd_create("arena-test-fd", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        assert!(matches!(
            decode_message(&bytes, vec![fd]),
            Err(IpcError::Protocol("descriptor count mismatch"))
        ));

        // Decoding rejects a corrupted unaligned offset.
        let mut corrupt = encode_message(&present).unwrap();
        let offset_at = IPC_HEADER_LEN + PRESENT_ARENA_PAYLOAD_LEN - 16;
        corrupt[offset_at..offset_at + 8].copy_from_slice(&1u64.to_le_bytes());
        assert!(matches!(
            decode_message(&corrupt, vec![]),
            Err(IpcError::Protocol("arena offset not page aligned"))
        ));
    }

    #[test]
    fn rejects_bad_magic_and_trailing_bytes() {
        let msg = Message::Ready { epoch: 1 };
        let mut bytes = encode_message(&msg).unwrap();
        bytes[0] ^= 0xff;
        assert!(matches!(
            decode_message(&bytes, vec![]),
            Err(IpcError::Protocol("bad magic"))
        ));
        let mut bytes = encode_message(&msg).unwrap();
        bytes.push(0);
        assert!(matches!(
            decode_message(&bytes, vec![]),
            Err(IpcError::Protocol("length mismatch"))
        ));
    }

    #[test]
    fn rejects_wrong_fd_count() {
        let msg = Message::Hello {
            epoch: 1,
            seq: 1,
            layers: vec![meta()],
        };
        let bytes = encode_message(&msg).unwrap();
        let err = decode_message(&bytes, vec![]).unwrap_err();
        assert!(matches!(
            err,
            IpcError::Protocol("descriptor count mismatch")
        ));
    }

    #[test]
    fn bounded_fuzz_decoder_never_panics_or_accepts_invalid_frames() {
        struct Rng(u64);
        impl Rng {
            fn next(&mut self) -> u64 {
                self.0 ^= self.0 << 13;
                self.0 ^= self.0 >> 7;
                self.0 ^= self.0 << 17;
                self.0
            }
            fn byte(&mut self) -> u8 {
                self.next() as u8
            }
            fn below(&mut self, n: usize) -> usize {
                (self.next() as usize) % n
            }
        }

        // Seeds for a small deterministic corpus of structurally valid frames.
        let corpus: Vec<Vec<u8>> = vec![
            encode_message(&Message::Hello {
                epoch: 1,
                seq: 2,
                layers: vec![],
            })
            .unwrap(),
            encode_message(&Message::Hello {
                epoch: 1,
                seq: 2,
                layers: vec![meta()],
            })
            .unwrap(),
            encode_message(&Message::Present {
                epoch: 1,
                seq: 2,
                layer: meta(),
                damage: Vec::new(),
                snapshot_damage: Vec::new(),
            })
            .unwrap(),
            encode_message(&Message::Remove {
                epoch: 1,
                seq: 2,
                surface: meta().surface,
                generation: 3,
            })
            .unwrap(),
            encode_message(&Message::Shutdown { epoch: 1 }).unwrap(),
            encode_message(&Message::Ready { epoch: 1 }).unwrap(),
            encode_message(&Message::Presented {
                epoch: 1,
                seq: 2,
                frame_seq: 3,
                timestamp_ns: 4,
                stats: PresentedStats::full(),
            })
            .unwrap(),
            encode_message(&Message::Error {
                epoch: 1,
                code: 9,
                message: "detail".to_string(),
            })
            .unwrap(),
        ];

        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let started = std::time::Instant::now();
        let deadline = started + std::time::Duration::from_millis(250);
        let mut iterations = 0usize;
        let mut accepted = 0usize;
        while iterations < 20_000 && std::time::Instant::now() < deadline {
            iterations += 1;
            let mut buf: Vec<u8> = if rng.below(3) == 0 {
                let len = rng.below(160);
                (0..len).map(|_| rng.byte()).collect()
            } else {
                let mut b = corpus[rng.below(corpus.len())].clone();
                match rng.below(5) {
                    0 => {
                        // Flip 1-4 random bytes.
                        for _ in 0..=(rng.below(4)) {
                            if b.is_empty() {
                                break;
                            }
                            let i = rng.below(b.len());
                            b[i] ^= rng.byte();
                        }
                    }
                    1 => {
                        // Truncate.
                        let n = rng.below(b.len().max(1));
                        b.truncate(n);
                    }
                    2 => {
                        // Append garbage.
                        for _ in 0..=(rng.below(32)) {
                            b.push(rng.byte());
                        }
                    }
                    3 => {
                        // Corrupt header only, preserving magic/version.
                        if b.len() >= IPC_HEADER_LEN {
                            let i = 8 + rng.below(IPC_HEADER_LEN - 8);
                            b[i] = rng.byte();
                        }
                    }
                    _ => {
                        // Force a plausible header magic/version on random data.
                        b.clear();
                        b.extend_from_slice(&IPC_MAGIC.to_le_bytes());
                        b.extend_from_slice(&IPC_VERSION.to_le_bytes());
                        let kind = (rng.below(14) as u16).to_le_bytes();
                        b.extend_from_slice(&kind);
                        for _ in 0..146 {
                            b.push(rng.byte());
                        }
                    }
                }
                b
            };
            // Occasionally extend to a large-ish frame while staying bounded.
            if rng.below(50) == 0 {
                buf.resize(IPC_HEADER_LEN + 1024, 0);
            }
            match decode_message(&buf, vec![]) {
                Ok((msg, fds)) => {
                    accepted += 1;
                    assert!(fds.is_empty());
                    assert_eq!(msg.expected_fds(), 0);
                    // Any accepted frame must re-encode and decode identically
                    // (with its required descriptors supplied).
                    let re = encode_message(&msg).expect("accepted frame must re-encode");
                    if msg.expected_fds() == 0 {
                        let (again, _) =
                            decode_message(&re, vec![]).expect("re-encoded frame must decode");
                        assert_eq!(again, msg);
                    }
                }
                Err(IpcError::Protocol(_)) | Err(IpcError::Closed) => {}
                Err(other) => panic!("unexpected decoder error: {other:?}"),
            }
        }
        assert!(iterations > 0, "fuzz loop did not execute");
        assert!(
            accepted < iterations,
            "decoder accepted every random mutation ({accepted}/{iterations})"
        );
    }

    #[test]
    fn capture_messages_enforce_shared_geometry_bounds() {
        for (width, height) in [(8193u32, 1u32), (8192, 2049), (7680, 4320)] {
            assert!(matches!(
                encode_message(&Message::Capture {
                    epoch: 1,
                    capture_id: 1,
                    width,
                    height,
                    layers: vec![],
                }),
                Err(IpcError::Protocol("capture dimensions over limit"))
            ));
            assert!(matches!(
                encode_message(&Message::Captured {
                    epoch: 1,
                    capture_id: 1,
                    width,
                    height,
                    byte_len: 0,
                    hash: 0,
                }),
                Err(IpcError::Protocol("capture dimensions over limit"))
            ));
        }
        let captured = Message::Captured {
            epoch: 1,
            capture_id: 2,
            width: 1920,
            height: 1080,
            byte_len: 6_220_817,
            hash: 7,
        };
        let bytes = encode_message(&captured).expect("1080p captured metadata fits");
        let (decoded, fds) = decode_message(&bytes, vec![]).expect("decode captured");
        assert!(fds.is_empty());
        assert_eq!(decoded, captured);
    }

    #[test]
    fn layer_meta_accepts_output_sized_internal_layers_and_keeps_class_bounds() {
        let mut output_sized = meta();
        output_sized.width = 5120;
        output_sized.height = 2880;
        output_sized.tile_width = 5120;
        output_sized.tile_height = 2880;
        assert_eq!(output_sized.pixel_len(), Some(58_982_400));
        assert_eq!(
            output_sized.pixel_len_for(SnapshotClass::Output),
            Some(58_982_400)
        );
        assert_eq!(
            output_sized.pixel_len_for(SnapshotClass::Client),
            Some(58_982_400)
        );
        let bytes = encode_message(&Message::Present {
            epoch: 1,
            seq: 1,
            layer: output_sized,
            damage: Vec::new(),
            snapshot_damage: Vec::new(),
        })
        .expect("output-sized layer metadata accepted");
        let file = std::fs::File::open("/dev/null").expect("open /dev/null");
        let (decoded, fds) =
            decode_message(&bytes, vec![OwnedFd::from(file)]).expect("decode output layer meta");
        assert_eq!(fds.len(), 1);
        assert_eq!(
            decoded,
            Message::Present {
                epoch: 1,
                seq: 1,
                layer: output_sized,
                damage: Vec::new(),
                snapshot_damage: Vec::new(),
            }
        );

        let mut client_over_limit = meta();
        client_over_limit.width = 8192;
        client_over_limit.height = 4097;
        client_over_limit.tile_width = 8192;
        client_over_limit.tile_height = 4097;
        assert_eq!(client_over_limit.pixel_len_for(SnapshotClass::Client), None);
        assert_eq!(client_over_limit.pixel_len(), None);

        for (width, height) in [(8193u32, 1u32), (8192, 4097), (1, 8193)] {
            let mut bad = meta();
            bad.width = width;
            bad.height = height;
            assert!(
                encode_message(&Message::Present {
                    epoch: 1,
                    seq: 2,
                    layer: bad,
                    damage: Vec::new(),
                    snapshot_damage: Vec::new(),
                })
                .is_err(),
                "{width}x{height} layer accepted"
            );
        }
    }
}
