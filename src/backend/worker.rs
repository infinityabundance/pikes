//! Presentation worker process: imports authorized snapshots and composes the
//! headless output. It owns no protocol objects and holds no client
//! connections; it can be killed and replaced at any point.

use std::fs::File;
#[cfg(feature = "lab-hooks")]
use std::fs::OpenOptions;
use std::io;
#[cfg(feature = "lab-hooks")]
use std::io::Write;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
#[cfg(feature = "lab-hooks")]
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::fs::{fcntl_get_seals, SealFlags};
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};

use crate::arena::WorkerArenaMap;
use crate::backend::software::{
    compose_views_with_background, covered_by_opaque_layer, layer_meta_content_eq, layer_rect,
    placement_eq, sanitize_damage_hint, scene_changes, FrameComposer, LayerView, Rect,
};
use crate::core::{
    capture_geometry_fits, capture_payload_bytes, IpcRect, SurfaceKey, MAX_CAPTURE_FILE_BYTES,
    MAX_LAYERS,
};
use crate::ipc::{
    recv_message_into, send_message_into, ArenaLayer, IpcError, LayerMeta, Message, PresentedStats,
    ERROR_CODE_PRESENTER_CLOSED,
};
use crate::output::{
    FrameWriterState, OutputDamage, OutputHeader, OutputPublication, OUTPUT_FORMAT_XRGB8888,
    OUTPUT_VERSION,
};

#[cfg(feature = "lab-hooks")]
pub const FAULT_EXIT_START: &str = "exit_start";
#[cfg(feature = "lab-hooks")]
pub const FAULT_BEFORE_READY_PAUSE: &str = "before_ready_pause";
#[cfg(feature = "lab-hooks")]
pub const FAULT_RECV_PAUSE: &str = "recv_pause";
#[cfg(feature = "lab-hooks")]
pub const FAULT_AFTER_IMPORT_PAUSE: &str = "after_import_pause";
#[cfg(feature = "lab-hooks")]
pub const FAULT_BEFORE_COMPLETION_PAUSE: &str = "before_completion_pause";
#[cfg(feature = "lab-hooks")]
pub const FAULT_RESTORE_PAUSE: &str = "restore_pause";
#[cfg(feature = "lab-hooks")]
pub const FAULT_AFTER_COMPLETION_PAUSE: &str = "after_completion_pause";
#[cfg(feature = "lab-hooks")]
pub const FAULT_DUPLICATE_COMPLETION: &str = "before_completion_duplicate";
#[cfg(feature = "lab-hooks")]
pub const FAULT_STALE_EPOCH: &str = "before_completion_stale_epoch";
#[cfg(feature = "lab-hooks")]
pub const FAULT_STALE_SEQ: &str = "before_completion_stale_seq";
#[cfg(feature = "lab-hooks")]
pub const FAULT_STALE_EXIT: &str = "before_completion_stale_exit";
#[cfg(feature = "lab-hooks")]
pub const FAULT_PRESENTER_CLOSE: &str = "presenter_close";
const PRESENTER_CLOSED_ERROR: &str = "presenter_intentional_close";

#[cfg(feature = "lab-hooks")]
pub const FAULT_NAMES: &[&str] = &[
    FAULT_EXIT_START,
    FAULT_BEFORE_READY_PAUSE,
    FAULT_RECV_PAUSE,
    FAULT_AFTER_IMPORT_PAUSE,
    FAULT_BEFORE_COMPLETION_PAUSE,
    FAULT_RESTORE_PAUSE,
    FAULT_AFTER_COMPLETION_PAUSE,
    FAULT_DUPLICATE_COMPLETION,
    FAULT_STALE_EPOCH,
    FAULT_STALE_SEQ,
    FAULT_STALE_EXIT,
    FAULT_PRESENTER_CLOSE,
];

#[derive(Debug, Clone)]
pub struct WorkerOptions {
    pub ipc_fd: RawFd,
    pub epoch: u64,
    /// Authority-created, epoch-specific output file descriptor (inherited).
    pub output_fd: RawFd,
    /// Use read-only mmap for snapshot import (false = read into reusable Vec).
    pub import_mapped: bool,
    /// Inherited read-only snapshot arena descriptor (arena transport only).
    pub arena_fd: Option<RawFd>,
    pub fault: Option<String>,
    pub fault_marker: Option<PathBuf>,
    /// XRGB output background/root clear color derived from the pinned theme
    /// (default `BACKGROUND` when no valid theme is configured).
    pub background: [u8; 4],
    /// Validated startup output geometry (must match the inherited output file).
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FaultPoint {
    BeforeReady,
    Recv,
    AfterImport,
    BeforeCompletion,
    RestoreCompletion,
    AfterCompletion,
}

#[cfg(not(feature = "lab-hooks"))]
pub(crate) struct FaultState;

#[cfg(not(feature = "lab-hooks"))]
impl FaultState {
    pub(crate) fn new(_name: Option<String>, _marker: Option<PathBuf>) -> Result<Self, String> {
        Ok(Self)
    }

    pub(crate) fn hit(&mut self, _point: FaultPoint, _epoch: u64) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(feature = "lab-hooks")]
pub(crate) struct FaultState {
    name: Option<String>,
    marker: Option<PathBuf>,
    fired: bool,
}

#[cfg(feature = "lab-hooks")]
impl FaultState {
    pub(crate) fn new(name: Option<String>, marker: Option<PathBuf>) -> Result<Self, String> {
        if let Some(name) = &name {
            if !FAULT_NAMES.contains(&name.as_str()) {
                return Err(format!("unknown fault name: {name}"));
            }
            if name != FAULT_EXIT_START && name != FAULT_PRESENTER_CLOSE && marker.is_none() {
                return Err("fault marker path required".to_string());
            }
        }
        Ok(Self {
            name,
            marker,
            fired: false,
        })
    }

    fn point_for(name: &str) -> Option<FaultPoint> {
        let point = match name {
            FAULT_BEFORE_READY_PAUSE => FaultPoint::BeforeReady,
            FAULT_RECV_PAUSE => FaultPoint::Recv,
            FAULT_AFTER_IMPORT_PAUSE => FaultPoint::AfterImport,
            FAULT_BEFORE_COMPLETION_PAUSE
            | FAULT_DUPLICATE_COMPLETION
            | FAULT_STALE_EPOCH
            | FAULT_STALE_SEQ
            | FAULT_STALE_EXIT => FaultPoint::BeforeCompletion,
            FAULT_RESTORE_PAUSE => FaultPoint::RestoreCompletion,
            FAULT_AFTER_COMPLETION_PAUSE => FaultPoint::AfterCompletion,
            _ => return None,
        };
        Some(point)
    }

    /// Called at each boundary. On the armed boundary, writes the marker and
    /// waits for the test harness to create `<marker>.release`.
    pub(crate) fn hit(&mut self, point: FaultPoint, epoch: u64) -> Result<(), String> {
        if self.fired {
            return Ok(());
        }
        let Some(name) = &self.name else {
            return Ok(());
        };
        if Self::point_for(name) != Some(point) {
            return Ok(());
        }
        self.fired = true;
        let marker = self
            .marker
            .as_ref()
            .ok_or_else(|| "fault marker missing".to_string())?;
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(marker)
            .map_err(|e| format!("open marker: {e}"))?;
        writeln!(
            f,
            "epoch={} pid={} point={:?}",
            epoch,
            std::process::id(),
            point
        )
        .map_err(|e| format!("write marker: {e}"))?;
        drop(f);

        let release = release_path(marker);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !release.exists() {
            if Instant::now() >= deadline {
                return Err("fault release timed out".to_string());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// Consume the name of a fired one-shot fault. A later frame from the same
    /// worker must not replay duplicate/stale completion injection.
    pub(crate) fn take_triggered_name(&mut self) -> Option<String> {
        if self.fired {
            self.name.take()
        } else {
            None
        }
    }
}

#[cfg(feature = "lab-hooks")]
fn release_path(marker: &Path) -> PathBuf {
    let mut s = marker.as_os_str().to_os_string();
    s.push(".release");
    PathBuf::from(s)
}

/// Read-only mapping of an authority-sealed snapshot. The mapping owns no copy
/// of the pixels and is unmapped on drop.
pub(crate) struct MappedPixels {
    ptr: *mut u8,
    len: usize,
}

impl MappedPixels {
    pub(crate) fn from_fd(fd: OwnedFd, need: usize) -> WorkerResult<Self> {
        if need == 0 {
            return Err("zero snapshot length".to_string());
        }
        let file = File::from(fd);
        let required = SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL;
        let seals = fcntl_get_seals(&file).map_err(|e| format!("snapshot seals: {e}"))?;
        if !seals.contains(required) {
            return Err("snapshot is not sealed immutable".to_string());
        }
        let file_len = file
            .metadata()
            .map_err(|e| format!("snapshot metadata: {e}"))?
            .len();
        if file_len < need as u64 {
            return Err(format!(
                "snapshot shorter than geometry: have {file_len} need {need}"
            ));
        }
        // SAFETY: the file is sealed against writes/resizes and is mapped
        // read-only; `need` was checked against the file length; the mapping
        // is unmapped once in Drop and lives for `self`.
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                need,
                ProtFlags::READ,
                MapFlags::SHARED,
                &file,
                0,
            )
        }
        .map_err(|e| format!("snapshot mmap: {e}"))?
        .cast::<u8>();
        Ok(Self { ptr, len: need })
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` is valid for `len` bytes for the lifetime of `self`;
        // the underlying file is sealed and mapped read-only, so it cannot be
        // mutated while this reference exists.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for MappedPixels {
    fn drop(&mut self) {
        // SAFETY: `ptr`/`len` came from mmap in from_fd and are unmapped once.
        let _ = unsafe { munmap(self.ptr.cast(), self.len) };
    }
}

pub(crate) enum ImportedPixels {
    Mapped(MappedPixels),
    Owned(Vec<u8>),
    /// Borrowed slice of the worker's read-only arena mapping.
    Arena {
        offset: usize,
        len: usize,
    },
}

impl ImportedPixels {
    pub(crate) fn as_slice<'a>(&'a self, arena: Option<&'a WorkerArenaMap>) -> Option<&'a [u8]> {
        match self {
            ImportedPixels::Mapped(mapped) => Some(mapped.as_slice()),
            ImportedPixels::Owned(buf) => Some(buf.as_slice()),
            ImportedPixels::Arena { offset, len } => {
                arena.and_then(|mapping| mapping.slice(*offset, *len))
            }
        }
    }
}

pub(crate) struct ImportedLayer {
    pub(crate) meta: LayerMeta,
    pub(crate) pixels: ImportedPixels,
}

pub(crate) type WorkerResult<T> = Result<T, String>;

/// Optional replaceable presentation sink used by non-headless worker backends
/// (currently the nested parent-Wayland presenter). The worker still owns
/// snapshot import, damage composition, headless output publication and IPC
/// completions; a sink only submits the already-composed frame and pumps its
/// own event source while IPC is idle.
pub(crate) trait FramePresenter {
    fn present_frame(
        &mut self,
        width: u32,
        height: u32,
        frame_seq: u64,
        pixels: &[u8],
    ) -> WorkerResult<()>;
    /// Damage-aware presentation hook. The default preserves compatibility by
    /// delegating to the full-frame `present_frame`; presenters that can
    /// publish incrementally override it. `None` means full-frame conservative.
    fn present_frame_damage(
        &mut self,
        width: u32,
        height: u32,
        frame_seq: u64,
        pixels: &[u8],
        damage: Option<OutputDamage>,
    ) -> WorkerResult<()> {
        let _ = damage;
        self.present_frame(width, height, frame_seq, pixels)
    }
    fn pump(&mut self) -> WorkerResult<()>;
    /// Static reason when the presenter ended intentionally (parent close or
    /// scoped escape); worker-reported errors then become an intentional-close
    /// message instead of a fatal graphics failure.
    fn close_reason(&self) -> Option<&'static str> {
        None
    }
    /// Consume parent-compositor acknowledgement (frame callback/buffer
    /// release) for the submitted frame (false when absent). This is not
    /// proof of parent display presentation.
    fn take_parent_acknowledgement(&mut self) -> bool {
        false
    }
}

/// Send one authority/worker IPC message with a bounded short retry on
/// backpressure. Shared by the software and feature-gated accelerated workers.
pub(crate) fn worker_send(
    ipc: BorrowedFd<'_>,
    msg: &Message,
    fds: &[BorrowedFd<'_>],
    send_buf: &mut Vec<u8>,
) -> WorkerResult<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match send_message_into(ipc, msg, fds, send_buf) {
            Ok(()) => return Ok(()),
            Err(IpcError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err("ipc send timeout".to_string());
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(e) => return Err(format!("ipc send failed: {e}")),
        }
    }
}

/// Send a `Presented` completion for the current frame. Shared fault-reporting
/// paths use the same message construction and bounded send timeout.
pub(crate) fn send_completion_message(
    ipc: BorrowedFd<'_>,
    send_buf: &mut Vec<u8>,
    epoch: u64,
    seq: u64,
    frame_seq: u64,
    started: Instant,
    stats: PresentedStats,
) -> WorkerResult<()> {
    let msg = Message::Presented {
        epoch,
        seq,
        frame_seq,
        timestamp_ns: started.elapsed().as_nanos() as u64,
        stats,
    };
    worker_send(ipc, &msg, &[], send_buf)
}

/// Report completion of a presentation already rendered to the output.
/// Shared by the software and accelerated workers (both descriptor and arena
/// transports) so fault injection semantics, including one-shot duplicate and
/// stale-completion injection, stay identical.
#[allow(clippy::too_many_arguments)]
pub(crate) fn report_presentation_with_fault(
    ipc: BorrowedFd<'_>,
    send_buf: &mut Vec<u8>,
    fault: &mut FaultState,
    epoch: u64,
    seq: u64,
    frame_seq: u64,
    started: Instant,
    stats: PresentedStats,
) -> WorkerResult<Option<String>> {
    fault.hit(FaultPoint::BeforeCompletion, epoch)?;
    #[cfg(feature = "lab-hooks")]
    {
        let name = fault.take_triggered_name();
        match name.as_deref() {
            Some(FAULT_STALE_EXIT) => {
                // Represents a superseded worker reporting completion after
                // the authority moved on to a newer epoch.
                send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
                return Ok(Some("stale_exit".to_string()));
            }
            Some(FAULT_DUPLICATE_COMPLETION) => {
                send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
                send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
            }
            Some(FAULT_STALE_EPOCH) => {
                let stale = Message::Presented {
                    epoch: epoch.wrapping_add(100),
                    seq,
                    frame_seq,
                    timestamp_ns: started.elapsed().as_nanos() as u64,
                    stats,
                };
                worker_send(ipc, &stale, &[], send_buf)?;
                send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
            }
            Some(FAULT_STALE_SEQ) => {
                let stale = Message::Presented {
                    epoch,
                    seq: seq.wrapping_add(1000),
                    frame_seq,
                    timestamp_ns: started.elapsed().as_nanos() as u64,
                    stats,
                };
                worker_send(ipc, &stale, &[], send_buf)?;
                send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
            }
            _ => {
                send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
            }
        }
    }
    #[cfg(not(feature = "lab-hooks"))]
    send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started, stats)?;
    fault.hit(FaultPoint::AfterCompletion, epoch)?;
    Ok(None)
}

/// Load snapshot pixels according to the negotiated import transport.
pub(crate) fn load_pixels(
    meta: &LayerMeta,
    fd: OwnedFd,
    import_mapped: bool,
    reuse: Option<Vec<u8>>,
) -> WorkerResult<ImportedPixels> {
    let need = meta
        .pixel_len()
        .ok_or_else(|| "invalid snapshot length".to_string())?;
    if import_mapped {
        return Ok(ImportedPixels::Mapped(MappedPixels::from_fd(fd, need)?));
    }
    let file = File::from(fd);
    let file_len = file
        .metadata()
        .map_err(|e| format!("snapshot metadata: {e}"))?
        .len();
    if file_len < need as u64 {
        return Err(format!(
            "snapshot shorter than geometry: have {file_len} need {need}"
        ));
    }
    let mut buf = reuse.unwrap_or_default();
    buf.resize(need, 0);
    file.read_exact_at(&mut buf, 0)
        .map_err(|e| format!("snapshot read: {e}"))?;
    Ok(ImportedPixels::Owned(buf))
}

/// Import a Present snapshot in copy mode, reading only surface-local damage
/// rows when the previous layer owned a matching-size buffer. The present fd
/// carries a compact damage-row descriptor when its length equals the damage
/// row bytes, otherwise a full snapshot read at absolute offsets. Any
/// mismatch or uncertainty falls back to a full read.
fn load_present_pixels(
    meta: &LayerMeta,
    fd: OwnedFd,
    import_mapped: bool,
    old: Option<&LayerMeta>,
    reuse: Option<Vec<u8>>,
    damage: &[IpcRect],
) -> WorkerResult<ImportedPixels> {
    let Some(mut buf) = reuse else {
        return load_pixels(meta, fd, import_mapped, None);
    };
    let need = meta
        .pixel_len()
        .ok_or_else(|| "invalid snapshot length".to_string())?;
    let base_ok = !import_mapped
        && old.is_some_and(|o| {
            (o.width, o.height, o.format) == (meta.width, meta.height, meta.format)
        })
        && crate::core::partial_surface_damage(damage, meta.width, meta.height);
    if !base_ok || buf.len() != need {
        return load_pixels(meta, fd, import_mapped, Some(buf));
    }
    let file = File::from(fd);
    let file_len = file
        .metadata()
        .map_err(|e| format!("snapshot metadata: {e}"))?
        .len();
    let compact_len = damage
        .iter()
        .try_fold(0usize, |total, rect| -> Option<usize> {
            let row = (rect.width as usize).checked_mul(4)?;
            total.checked_add(row.checked_mul(rect.height as usize)?)
        });
    let compact = compact_len.and_then(|len| u64::try_from(len).ok()) == Some(file_len);
    if !compact && file_len < need as u64 {
        return Err(format!("snapshot short: {file_len} < {need}"));
    }
    let mut pos = 0u64;
    for rect in damage {
        let seg = rect.width as usize * 4;
        for dy in 0..rect.height as usize {
            let off = ((rect.y as usize + dy) * meta.width as usize + rect.x as usize) * 4;
            let src = if compact { pos } else { off as u64 };
            file.read_exact_at(&mut buf[off..off + seg], src)
                .map_err(|e| format!("snapshot partial read: {e}"))?;
            pos += seg as u64;
        }
    }
    Ok(ImportedPixels::Owned(buf))
}

/// True when two layer metas describe identical content and placement.
/// `stack` is authority ordering metadata, tracked by the ordered layer vector
/// separately from content reuse.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn meta_content_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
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
        && a.border == b.border
        && a.src_x == b.src_x
        && a.src_y == b.src_y
        && a.src_width == b.src_width
        && a.src_height == b.src_height
        && a.clip == b.clip
        && a.dim == b.dim
        && a.opacity == b.opacity
}

/// True when two layer metas reference identical imported pixel bytes
/// (same surface snapshot, generation, dimensions and format); placement
/// and presentation style are applied by the composer and do not change
/// the imported pixels.
fn pixel_content_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
    a.surface == b.surface
        && a.snapshot == b.snapshot
        && a.generation == b.generation
        && a.width == b.width
        && a.height == b.height
        && a.format == b.format
}

fn rect_area(rect: Rect, width: u32, height: u32) -> u32 {
    let clipped = rect.clip_to(width, height);
    if clipped.is_empty() {
        return 0;
    }
    let area = clipped.width().saturating_mul(clipped.height());
    u32::try_from(area).unwrap_or(u32::MAX)
}

fn arena_layer_slice(
    arena: &WorkerArenaMap,
    meta: &LayerMeta,
    offset: u64,
    len: u64,
) -> WorkerResult<(usize, usize)> {
    let need = meta
        .pixel_len()
        .ok_or_else(|| "invalid snapshot length".to_string())?;
    let offset = usize::try_from(offset).map_err(|_| "arena offset out of range".to_string())?;
    let len = usize::try_from(len).map_err(|_| "arena length out of range".to_string())?;
    if len != need || arena.slice(offset, len).is_none() {
        return Err("arena slice out of bounds".to_string());
    }
    Ok((offset, len))
}

fn import_arena_layers(
    old: &mut Vec<ImportedLayer>,
    layers: Vec<ArenaLayer>,
    arena: &WorkerArenaMap,
    duplicate: &'static str,
) -> WorkerResult<(Vec<ImportedLayer>, u32)> {
    let mut next = Vec::with_capacity(layers.len());
    let mut seen: Vec<SurfaceKey> = Vec::with_capacity(layers.len());
    let mut reused = 0u32;
    for layer in layers {
        if seen.contains(&layer.meta.surface) {
            return Err(duplicate.to_string());
        }
        seen.push(layer.meta.surface);
        let (offset, len) = arena_layer_slice(arena, &layer.meta, layer.offset, layer.len)?;
        let reusable = old.iter().position(|candidate| {
            pixel_content_eq(&candidate.meta, &layer.meta)
                && matches!(
                    &candidate.pixels,
                    ImportedPixels::Arena { offset: o, len: l }
                        if *o == offset && *l == len
                )
        });
        if let Some(index) = reusable {
            let prior = old.remove(index);
            next.push(ImportedLayer {
                meta: layer.meta,
                pixels: prior.pixels,
            });
            reused = reused.saturating_add(1);
        } else {
            next.push(ImportedLayer {
                meta: layer.meta,
                pixels: ImportedPixels::Arena { offset, len },
            });
        }
    }
    Ok((next, reused))
}

struct Worker {
    epoch: u64,
    width: u32,
    height: u32,
    ipc: OwnedFd,
    output: File,
    output_state: FrameWriterState,
    /// Layers in explicit authority stacking order (bottom to top). Never
    /// reordered by surface identifier.
    layers: Vec<ImportedLayer>,
    import_mapped: bool,
    arena: Option<WorkerArenaMap>,
    composer: FrameComposer,
    recv_buf: Vec<u8>,
    send_buf: Vec<u8>,
    frame_seq: u64,
    started: Instant,
    fault: FaultState,
    presenter: Option<Box<dyn FramePresenter>>,
    presented_frame_pending: bool,
}

impl Worker {
    fn send(&mut self, msg: &Message, fds: &[BorrowedFd<'_>]) -> WorkerResult<()> {
        worker_send(self.ipc.as_fd(), msg, fds, &mut self.send_buf)
    }

    fn take_presented_frame_acknowledgement(&mut self, stats: &mut PresentedStats) {
        if !self.presented_frame_pending {
            return;
        }
        self.presented_frame_pending = false;
        if self
            .presenter
            .as_mut()
            .is_some_and(|presenter| presenter.take_parent_acknowledgement())
        {
            stats.parent_acknowledged = true;
        }
    }

    fn send_completion(&mut self, seq: u64, mut stats: PresentedStats) -> WorkerResult<()> {
        self.take_presented_frame_acknowledgement(&mut stats);
        send_completion_message(
            self.ipc.as_fd(),
            &mut self.send_buf,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
            stats,
        )
    }

    fn build_views<'a>(
        layers: &'a [ImportedLayer],
        arena: Option<&'a WorkerArenaMap>,
    ) -> WorkerResult<Vec<LayerView<'a>>> {
        let mut views = Vec::with_capacity(layers.len());
        for layer in layers {
            let pixels = layer
                .pixels
                .as_slice(arena)
                .ok_or_else(|| "arena slice unavailable".to_string())?;
            views.push(LayerView {
                meta: layer.meta,
                pixels,
            });
        }
        Ok(views)
    }

    fn write_output_frame(
        &mut self,
        damage: Option<OutputDamage>,
    ) -> WorkerResult<OutputPublication> {
        let next = self
            .frame_seq
            .checked_add(1)
            .ok_or_else(|| "frame sequence exhausted".to_string())?;
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: self.width,
            height: self.height,
            epoch: self.epoch,
            seq: next,
            pid: std::process::id(),
        };
        let publication = self
            .output_state
            .write_frame_damage(&self.output, &header, &self.composer.buffer, damage)
            .map_err(|e| format!("output write failed: {e}"))?;
        self.presented_frame_pending = false;
        if let Some(presenter) = self.presenter.as_mut() {
            if let Err(e) = presenter.present_frame_damage(
                self.width,
                self.height,
                next,
                &self.composer.buffer,
                damage,
            ) {
                return Err(if presenter.close_reason().is_some() {
                    PRESENTER_CLOSED_ERROR.to_string()
                } else {
                    e
                });
            }
            self.presented_frame_pending = true;
        }
        self.frame_seq = next;
        Ok(publication)
    }

    fn compose_full(&mut self) -> WorkerResult<OutputPublication> {
        let ok = {
            let views = Self::build_views(&self.layers, self.arena.as_ref())?;
            self.composer.full(self.width, self.height, &views)
        };
        if !ok {
            return Err("composition buffer size mismatch".to_string());
        }
        self.write_output_frame(None)
    }

    fn finish_scene(
        &mut self,
        seq: u64,
        next: Vec<ImportedLayer>,
        old_metas: &[LayerMeta],
        reused_layers: u32,
        damage_hint: &[IpcRect],
    ) -> WorkerResult<Option<String>> {
        let next_metas: Vec<LayerMeta> = next.iter().map(|layer| layer.meta).collect();
        let changes = scene_changes(old_metas, &next_metas);
        if !self.composer.initialized || changes.order_changed {
            self.layers = next;
            let publication = self.compose_full()?;
            let mut stats = PresentedStats::full_for(self.width, self.height);
            stats.reused_layers = reused_layers;
            stats.set_output(&publication);
            return self.report_presentation(seq, stats);
        }
        let mut damage = Rect::EMPTY;
        if changes.full_output {
            damage = Rect::from_xywh(0, 0, i64::from(self.width), i64::from(self.height));
        } else {
            for rect in &changes.fixed {
                damage = damage.union(*rect);
            }
            if !changes.content_only.is_empty() {
                let fallback = changes
                    .content_only
                    .iter()
                    .fold(Rect::EMPTY, |acc, meta| acc.union(layer_rect(meta)));
                match sanitize_damage_hint(damage_hint, self.width, self.height) {
                    Some(hint) => {
                        let clipped = hint.intersect(fallback);
                        damage = damage.union(if clipped.is_empty() {
                            fallback
                        } else {
                            clipped
                        });
                    }
                    None => damage = damage.union(fallback),
                }
            }
        }
        let damage = damage.clip_to(self.width, self.height);
        if damage.is_empty() || !changes.changed {
            self.layers = next;
            let stats = PresentedStats::skipped(reused_layers);
            return self.report_presentation(seq, stats);
        }
        let visible = {
            let views = Self::build_views(&next, self.arena.as_ref())?;
            let mut max_changed_new: Option<usize> = None;
            for (index, layer) in next.iter().enumerate() {
                let same = old_metas
                    .iter()
                    .find(|old| old.surface == layer.meta.surface)
                    .is_some_and(|old| layer_meta_content_eq(old, &layer.meta));
                if !same {
                    max_changed_new = Some(max_changed_new.map_or(index, |m| m.max(index)));
                }
            }
            let mut max_removed_old: Option<usize> = None;
            for (index, old) in old_metas.iter().enumerate() {
                if !next.iter().any(|layer| layer.meta.surface == old.surface) {
                    max_removed_old = Some(max_removed_old.map_or(index, |m| m.max(index)));
                }
            }
            let higher_start = match (max_changed_new, max_removed_old) {
                (Some(changed), Some(removed)) => (changed + 1).max(removed),
                (Some(changed), None) => changed + 1,
                (None, Some(removed)) => removed,
                (None, None) => views.len(),
            }
            .min(views.len());
            !covered_by_opaque_layer(&views[higher_start..], damage)
        };
        if !visible {
            self.layers = next;
            let stats = PresentedStats::skipped(reused_layers);
            return self.report_presentation(seq, stats);
        }
        let ok = {
            let views = Self::build_views(&next, self.arena.as_ref())?;
            self.composer
                .damage(self.width, self.height, &views, damage)
        };
        if !ok {
            return Err("composition buffer size mismatch".to_string());
        }
        self.layers = next;
        let output_damage = OutputDamage::from_xyxy(
            damage.x0,
            damage.y0,
            damage.x1,
            damage.y1,
            self.width,
            self.height,
        );
        let publication = self.write_output_frame(output_damage)?;
        let mut stats =
            PresentedStats::damage(reused_layers, rect_area(damage, self.width, self.height));
        stats.set_output(&publication);
        self.report_presentation(seq, stats)
    }

    /// Finish a single-layer `Present`/`PresentArena` update after inserting the
    /// new layer at its authority stack position. Reuses the previous pixel
    /// import when the content identity/meta is unchanged, recomposes only the
    /// old/new damage union when ordering is stable, falls back to a full
    /// recomposition when ordering changed or history was invalid, and skips
    /// composition/publication entirely for an identical or fully occluded
    /// update.
    fn finish_single_update(
        &mut self,
        seq: u64,
        old_meta: Option<LayerMeta>,
        new_meta: LayerMeta,
        order_changed: bool,
        reused: bool,
        damage_hint: &[IpcRect],
    ) -> WorkerResult<Option<String>> {
        // Retained unchanged layers are reused too; `reused` covers the update.
        let reused_layers = (self.layers.len().saturating_sub(1) + usize::from(reused)) as u32;
        if !self.composer.initialized || order_changed {
            let publication = self.compose_full()?;
            let mut stats = PresentedStats::full_for(self.width, self.height);
            stats.reused_layers = reused_layers;
            stats.set_output(&publication);
            return self.report_presentation(seq, stats);
        }
        let identical =
            old_meta.is_some_and(|old| meta_content_eq(&old, &new_meta)) && !order_changed;
        if identical {
            let stats = PresentedStats::skipped(reused_layers);
            return self.report_presentation(seq, stats);
        }
        let old_rect = old_meta
            .map(|meta| layer_rect(&meta))
            .unwrap_or(Rect::EMPTY);
        let new_rect = layer_rect(&new_meta);
        let fallback = old_rect.union(new_rect).clip_to(self.width, self.height);
        let content_only = old_meta.is_some_and(|old| placement_eq(&old, &new_meta));
        let damage = if content_only {
            let allowed = new_rect.clip_to(self.width, self.height);
            match sanitize_damage_hint(damage_hint, self.width, self.height) {
                Some(hint) => {
                    let clipped = hint.intersect(allowed);
                    if clipped.is_empty() {
                        fallback
                    } else {
                        clipped
                    }
                }
                None => fallback,
            }
        } else {
            fallback
        };
        if damage.is_empty() {
            let stats = PresentedStats::skipped(reused_layers);
            return self.report_presentation(seq, stats);
        }
        let visible = {
            let views = Self::build_views(&self.layers, self.arena.as_ref())?;
            match self
                .layers
                .iter()
                .position(|layer| layer.meta.surface == new_meta.surface)
            {
                Some(index) => !covered_by_opaque_layer(&views[index + 1..], damage),
                None => true,
            }
        };
        if !visible {
            let stats = PresentedStats::skipped(reused_layers);
            return self.report_presentation(seq, stats);
        }
        let ok = {
            let views = Self::build_views(&self.layers, self.arena.as_ref())?;
            self.composer
                .damage(self.width, self.height, &views, damage)
        };
        if !ok {
            return Err("composition buffer size mismatch".to_string());
        }
        let output_damage = OutputDamage::from_xyxy(
            damage.x0,
            damage.y0,
            damage.x1,
            damage.y1,
            self.width,
            self.height,
        );
        let publication = self.write_output_frame(output_damage)?;
        let mut stats =
            PresentedStats::damage(reused_layers, rect_area(damage, self.width, self.height));
        stats.set_output(&publication);
        self.report_presentation(seq, stats)
    }

    fn handle_hello(
        &mut self,
        seq: u64,
        metas: Vec<LayerMeta>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<()> {
        if fds.len() != metas.len() {
            return Err("hello fd count mismatch".to_string());
        }
        let mut old = std::mem::take(&mut self.layers);
        let mut next = Vec::with_capacity(metas.len());
        let mut seen: Vec<SurfaceKey> = Vec::with_capacity(metas.len());
        let mut reused = 0u32;
        for (meta, fd) in metas.into_iter().zip(fds) {
            if seen.contains(&meta.surface) {
                return Err("duplicate hello surface".to_string());
            }
            seen.push(meta.surface);
            if let Some(index) = old.iter().position(|l| pixel_content_eq(&l.meta, &meta)) {
                let layer = old.remove(index);
                next.push(ImportedLayer {
                    meta,
                    pixels: layer.pixels,
                });
                reused = reused.saturating_add(1);
                drop(fd);
            } else {
                let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
                next.push(ImportedLayer { meta, pixels });
            }
        }
        self.layers = next;
        self.composer.invalidate();
        let publication = self.compose_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        let mut stats = PresentedStats::full_for(self.width, self.height);
        stats.reused_layers = reused;
        stats.set_output(&publication);
        self.send_completion(seq, stats)?;
        Ok(())
    }

    fn handle_hello_arena(
        &mut self,
        seq: u64,
        layers: Vec<ArenaLayer>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<()> {
        if !fds.is_empty() {
            return Err("hello arena fd count mismatch".to_string());
        }
        let mut old = std::mem::take(&mut self.layers);
        let Some(arena) = self.arena.as_ref() else {
            return Err("arena message without arena mapping".to_string());
        };
        let (next, reused) =
            import_arena_layers(&mut old, layers, arena, "duplicate hello surface")?;
        self.layers = next;
        self.composer.invalidate();
        let publication = self.compose_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        let mut stats = PresentedStats::full_for(self.width, self.height);
        stats.reused_layers = reused;
        stats.set_output(&publication);
        self.send_completion(seq, stats)?;
        Ok(())
    }

    /// Report completion of a presentation already rendered to the output.
    /// Shared by descriptor and arena transports so fault behaviour is equal.
    fn report_presentation(
        &mut self,
        seq: u64,
        mut stats: PresentedStats,
    ) -> WorkerResult<Option<String>> {
        self.take_presented_frame_acknowledgement(&mut stats);
        report_presentation_with_fault(
            self.ipc.as_fd(),
            &mut self.send_buf,
            &mut self.fault,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
            stats,
        )
    }

    /// Replace the whole visible layer map atomically with the authority's
    /// explicit ordered vector, reusing unchanged snapshot imports and
    /// recomposing only affected damage when ordering/visibility is safe.
    fn handle_scene(
        &mut self,
        seq: u64,
        metas: Vec<LayerMeta>,
        damage: &[IpcRect],
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != metas.len() {
            return Err("scene fd count mismatch".to_string());
        }
        if metas.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let old_metas: Vec<LayerMeta> = self.layers.iter().map(|l| l.meta).collect();
        let mut old = std::mem::take(&mut self.layers);
        let mut next = Vec::with_capacity(metas.len());
        let mut seen: Vec<SurfaceKey> = Vec::with_capacity(metas.len());
        let mut reused = 0u32;
        for (meta, fd) in metas.into_iter().zip(fds) {
            if seen.contains(&meta.surface) {
                return Err("duplicate scene surface".to_string());
            }
            seen.push(meta.surface);
            if let Some(index) = old.iter().position(|l| pixel_content_eq(&l.meta, &meta)) {
                let layer = old.remove(index);
                next.push(ImportedLayer {
                    meta,
                    pixels: layer.pixels,
                });
                reused = reused.saturating_add(1);
                drop(fd);
            } else {
                let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
                next.push(ImportedLayer { meta, pixels });
            }
        }
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_scene(seq, next, &old_metas, reused, damage)
    }

    fn handle_scene_arena(
        &mut self,
        seq: u64,
        layers: Vec<ArenaLayer>,
        damage: &[IpcRect],
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("scene arena fd count mismatch".to_string());
        }
        if layers.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let old_metas: Vec<LayerMeta> = self.layers.iter().map(|l| l.meta).collect();
        let mut old = std::mem::take(&mut self.layers);
        let Some(arena) = self.arena.as_ref() else {
            return Err("arena message without arena mapping".to_string());
        };
        let (next, reused) =
            import_arena_layers(&mut old, layers, arena, "duplicate scene surface")?;
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_scene(seq, next, &old_metas, reused, damage)
    }

    fn handle_present(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        damage: &[IpcRect],
        snapshot_damage: &[IpcRect],
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != 1 {
            return Err("present fd count mismatch".to_string());
        }
        let Some(fd) = fds.into_iter().next() else {
            return Err("present missing fd".to_string());
        };
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == meta.surface);
        if old_index.is_none() && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let old_meta = old_index.map(|index| self.layers[index].meta);
        let pixels_unchanged = old_meta.is_some_and(|old| pixel_content_eq(&old, &meta));
        let order_changed = old_index.is_some_and(|index| index != meta.stack as usize);
        let old_layer = old_index.map(|index| self.layers.remove(index));
        let layer = if pixels_unchanged {
            let old = old_layer.expect("pixels unchanged requires old layer");
            drop(fd);
            ImportedLayer {
                meta,
                pixels: old.pixels,
            }
        } else {
            // In copy-import mode reuse the surface's previous buffer to avoid
            // a per-frame allocation; mapped imports own their mapping instead.
            let reuse = match old_layer {
                Some(ImportedLayer {
                    pixels: ImportedPixels::Owned(buf),
                    ..
                }) => Some(buf),
                _ => None,
            };
            let pixels = load_present_pixels(
                &meta,
                fd,
                self.import_mapped,
                old_meta.as_ref(),
                reuse,
                snapshot_damage,
            )?;
            ImportedLayer { meta, pixels }
        };
        let stack = meta.stack as usize;
        if stack > self.layers.len() {
            return Err("present stack index out of range".to_string());
        }
        self.layers.insert(stack, layer);
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_single_update(seq, old_meta, meta, order_changed, pixels_unchanged, damage)
    }

    fn handle_present_arena(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        offset: u64,
        len: u64,
        damage: &[IpcRect],
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("present arena fd count mismatch".to_string());
        }
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == meta.surface);
        if old_index.is_none() && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let old_meta = old_index.map(|index| self.layers[index].meta);
        let pixels_unchanged = old_meta.is_some_and(|old| pixel_content_eq(&old, &meta));
        let order_changed = old_index.is_some_and(|index| index != meta.stack as usize);
        let off = usize::try_from(offset).map_err(|_| "arena offset out of range".to_string())?;
        let ln = usize::try_from(len).map_err(|_| "arena length out of range".to_string())?;
        {
            let Some(arena) = self.arena.as_ref() else {
                return Err("arena message without arena mapping".to_string());
            };
            let need = meta
                .pixel_len()
                .ok_or_else(|| "invalid snapshot length".to_string())?;
            if ln != need || arena.slice(off, ln).is_none() {
                return Err("arena slice out of bounds".to_string());
            }
        }
        let old_layer = old_index.map(|index| self.layers.remove(index));
        let can_reuse = pixels_unchanged
            && old_layer.as_ref().is_some_and(|layer| {
                matches!(
                    &layer.pixels,
                    ImportedPixels::Arena { offset: o, len: l } if *o == off && *l == ln
                )
            });
        let layer = if can_reuse {
            let old = old_layer.expect("reuse requires old layer");
            ImportedLayer {
                meta,
                pixels: old.pixels,
            }
        } else {
            ImportedLayer {
                meta,
                pixels: ImportedPixels::Arena {
                    offset: off,
                    len: ln,
                },
            }
        };
        let stack = meta.stack as usize;
        if stack > self.layers.len() {
            return Err("present stack index out of range".to_string());
        }
        self.layers.insert(stack, layer);
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_single_update(seq, old_meta, meta, order_changed, can_reuse, damage)
    }

    fn handle_remove(&mut self, seq: u64, surface: SurfaceKey) -> WorkerResult<()> {
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == surface);
        let old_layer = old_index.map(|index| self.layers.remove(index));
        if !self.composer.initialized {
            let publication = self.compose_full()?;
            let stats = PresentedStats::full_for(self.width, self.height).with_output(&publication);
            self.send_completion(seq, stats)?;
            return Ok(());
        }
        if let Some(old) = old_layer {
            let damage = layer_rect(&old.meta).clip_to(self.width, self.height);
            if !damage.is_empty() {
                let visible = {
                    let views = Self::build_views(&self.layers, self.arena.as_ref())?;
                    let higher_start = old_index.unwrap_or(0).min(self.layers.len());
                    !covered_by_opaque_layer(&views[higher_start..], damage)
                };
                if visible {
                    let ok = {
                        let views = Self::build_views(&self.layers, self.arena.as_ref())?;
                        self.composer
                            .damage(self.width, self.height, &views, damage)
                    };
                    if !ok {
                        return Err("composition buffer size mismatch".to_string());
                    }
                    let output_damage = OutputDamage::from_xyxy(
                        damage.x0,
                        damage.y0,
                        damage.x1,
                        damage.y1,
                        self.width,
                        self.height,
                    );
                    let publication = self.write_output_frame(output_damage)?;
                    let area = rect_area(damage, self.width, self.height);
                    let stats = PresentedStats::damage(0, area).with_output(&publication);
                    self.send_completion(seq, stats)?;
                    return Ok(());
                }
            }
        }
        self.send_completion(seq, PresentedStats::skipped(0))?;
        Ok(())
    }

    fn handle_capture(
        &mut self,
        capture_id: u64,
        width: u32,
        height: u32,
        background: u32,
        metas: Vec<LayerMeta>,
        mut fds: Vec<OwnedFd>,
    ) -> WorkerResult<()> {
        if fds.len() != metas.len() + 1 {
            return Err("capture fd count mismatch".to_string());
        }
        let output = fds
            .pop()
            .ok_or_else(|| "capture missing output fd".to_string())?;
        let mut layers = Vec::with_capacity(metas.len());
        for (meta, fd) in metas.into_iter().zip(fds) {
            let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
            layers.push(ImportedLayer { meta, pixels });
        }
        self.finish_capture(capture_id, width, height, background, &layers, output)
    }

    fn handle_capture_arena(
        &mut self,
        capture_id: u64,
        width: u32,
        height: u32,
        background: u32,
        layers: Vec<ArenaLayer>,
        mut fds: Vec<OwnedFd>,
    ) -> WorkerResult<()> {
        if fds.len() != 1 {
            return Err("capture arena fd count mismatch".to_string());
        }
        let output = fds
            .pop()
            .ok_or_else(|| "capture missing output fd".to_string())?;
        let Some(arena) = self.arena.as_ref() else {
            return Err("arena capture without mapping".to_string());
        };
        let mut imported = Vec::with_capacity(layers.len());
        for layer in layers {
            let (offset, len) = arena_layer_slice(arena, &layer.meta, layer.offset, layer.len)?;
            imported.push(ImportedLayer {
                meta: layer.meta,
                pixels: ImportedPixels::Arena { offset, len },
            });
        }
        self.finish_capture(capture_id, width, height, background, &imported, output)
    }

    fn finish_capture(
        &mut self,
        capture_id: u64,
        width: u32,
        height: u32,
        background: u32,
        layers: &[ImportedLayer],
        output: OwnedFd,
    ) -> WorkerResult<()> {
        // Checks MAX_CAPTURE_DIM, MAX_CAPTURE_PIXELS, MAX_CAPTURE_FILE_BYTES and
        // MAX_CAPTURE_WORKING_BYTES (xRGB compose + PPM image) before allocating
        // or composing. Capture working buffers are request-scoped and dropped
        // after the image is written; no permanent framebuffer is retained.
        if !capture_geometry_fits(width, height) {
            return Err("capture dimensions over limit".to_string());
        }
        let xrgb = {
            let views = Self::build_views(layers, self.arena.as_ref())?;
            compose_views_with_background(width, height, &views, background.to_le_bytes())
        };
        let header = format!("P6\n{width} {height}\n255\n");
        let payload = capture_payload_bytes(width, height)
            .ok_or_else(|| "capture image over limit".to_string())?;
        let mut image = Vec::with_capacity(header.len().saturating_add(payload));
        image.extend_from_slice(header.as_bytes());
        for pixel in xrgb.as_chunks::<4>().0 {
            image.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
        if image.len() > MAX_CAPTURE_FILE_BYTES {
            return Err("capture image over limit".to_string());
        }
        let file = File::from(output);
        file.set_len(image.len() as u64)
            .map_err(|e| format!("capture output size: {e}"))?;
        file.write_all_at(&image, 0)
            .map_err(|e| format!("capture output write: {e}"))?;
        let hash = fnv1a64(&image);
        self.send(
            &Message::Captured {
                epoch: self.epoch,
                capture_id,
                width,
                height,
                byte_len: image.len() as u64,
                hash,
            },
            &[],
        )
    }

    fn wait_message(&mut self) -> WorkerResult<Option<(Message, Vec<OwnedFd>)>> {
        if self.presenter.is_none() {
            loop {
                match recv_message_into(self.ipc.as_fd(), false, &mut self.recv_buf) {
                    Ok(Some(r)) => return Ok(Some(r)),
                    Ok(None) => continue,
                    Err(IpcError::Closed) => return Ok(None),
                    Err(e) => return Err(format!("ipc receive failed: {e}")),
                }
            }
        }
        loop {
            if let Some(presenter) = self.presenter.as_mut() {
                if let Err(e) = presenter.pump() {
                    return Err(if presenter.close_reason().is_some() {
                        PRESENTER_CLOSED_ERROR.to_string()
                    } else {
                        e
                    });
                }
            }
            match recv_message_into(self.ipc.as_fd(), true, &mut self.recv_buf) {
                Ok(Some(r)) => return Ok(Some(r)),
                Ok(None) => {}
                Err(IpcError::Closed) => return Ok(None),
                Err(e) => return Err(format!("ipc receive failed: {e}")),
            }
            let mut pfds = [PollFd::new(&self.ipc, PollFlags::IN)];
            let ts = Timespec {
                tv_sec: 0,
                tv_nsec: 10_000_000,
            };
            match poll(&mut pfds, Some(&ts)) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => {}
                Err(e) => return Err(format!("ipc poll failed: {e}")),
            }
        }
    }

    fn run_loop(&mut self) -> WorkerResult<()> {
        loop {
            let Some((msg, fds)) = self.wait_message()? else {
                return Ok(());
            };
            match msg {
                Message::Hello { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("hello epoch mismatch".to_string());
                    }
                    self.handle_hello(seq, layers, fds)?;
                }
                Message::Present {
                    epoch,
                    seq,
                    layer,
                    damage,
                    snapshot_damage,
                } => {
                    if epoch != self.epoch {
                        return Err("present epoch mismatch".to_string());
                    }
                    if self
                        .handle_present(seq, layer, &damage, &snapshot_damage, fds)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                Message::HelloArena { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("hello arena epoch mismatch".to_string());
                    }
                    self.handle_hello_arena(seq, layers, fds)?;
                }
                Message::PresentArena {
                    epoch,
                    seq,
                    layer,
                    offset,
                    len,
                    damage,
                } => {
                    if epoch != self.epoch {
                        return Err("present arena epoch mismatch".to_string());
                    }
                    if self
                        .handle_present_arena(seq, layer, offset, len, &damage, fds)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                Message::Scene {
                    epoch,
                    seq,
                    layers,
                    damage,
                } => {
                    if epoch != self.epoch {
                        return Err("scene epoch mismatch".to_string());
                    }
                    if self.handle_scene(seq, layers, &damage, fds)?.is_some() {
                        return Ok(());
                    }
                }
                Message::SceneArena {
                    epoch,
                    seq,
                    layers,
                    damage,
                } => {
                    if epoch != self.epoch {
                        return Err("scene arena epoch mismatch".to_string());
                    }
                    if self
                        .handle_scene_arena(seq, layers, &damage, fds)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                Message::Remove {
                    epoch,
                    seq,
                    surface,
                    generation: _,
                } => {
                    if epoch != self.epoch {
                        return Err("remove epoch mismatch".to_string());
                    }
                    self.handle_remove(seq, surface)?;
                }
                Message::Capture {
                    epoch,
                    capture_id,
                    width,
                    height,
                    background,
                    layers,
                } => {
                    if epoch == self.epoch {
                        if self
                            .handle_capture(capture_id, width, height, background, layers, fds)
                            .is_err()
                        {
                            self.send(
                                &Message::CaptureFailed {
                                    epoch: self.epoch,
                                    capture_id,
                                    code: 1,
                                },
                                &[],
                            )?;
                        }
                    } else {
                        drop(fds);
                        self.send(
                            &Message::CaptureFailed {
                                epoch: self.epoch,
                                capture_id,
                                code: 2,
                            },
                            &[],
                        )?;
                    }
                }
                Message::CaptureArena {
                    epoch,
                    capture_id,
                    width,
                    height,
                    background,
                    layers,
                } => {
                    if epoch == self.epoch {
                        if self
                            .handle_capture_arena(
                                capture_id, width, height, background, layers, fds,
                            )
                            .is_err()
                        {
                            self.send(
                                &Message::CaptureFailed {
                                    epoch: self.epoch,
                                    capture_id,
                                    code: 1,
                                },
                                &[],
                            )?;
                        }
                    } else {
                        drop(fds);
                        self.send(
                            &Message::CaptureFailed {
                                epoch: self.epoch,
                                capture_id,
                                code: 2,
                            },
                            &[],
                        )?;
                    }
                }
                Message::Shutdown { epoch } => {
                    if epoch == self.epoch {
                        return Ok(());
                    }
                }
                Message::Ready { .. }
                | Message::Presented { .. }
                | Message::Error { .. }
                | Message::Captured { .. }
                | Message::CaptureFailed { .. } => {
                    return Err("authority sent worker-only message".to_string());
                }
            }
        }
    }
}

/// Run the presentation worker until shutdown, authority disconnect, or error.
pub fn run_worker(opts: WorkerOptions) -> Result<(), String> {
    run_worker_with_presenter(opts, None)
}

/// Run the presentation worker with an optional presentation sink (nested
/// parent-Wayland backend). All composition, output publication, restoration
/// and epoch accounting remain shared with the software worker.
pub(crate) fn run_worker_with_presenter(
    opts: WorkerOptions,
    presenter: Option<Box<dyn FramePresenter>>,
) -> Result<(), String> {
    let fault = FaultState::new(opts.fault.clone(), opts.fault_marker.clone())?;
    #[cfg(feature = "lab-hooks")]
    if opts.fault.as_deref() == Some(FAULT_EXIT_START) {
        // Crash-loop fixture: exit before becoming ready.
        return Ok(());
    }
    // SAFETY: both descriptors are open, inherited from the authority for
    // this epoch and this process only; ownership is transferred here once.
    let ipc = unsafe { OwnedFd::from_raw_fd(opts.ipc_fd) };
    let output = File::from(unsafe { OwnedFd::from_raw_fd(opts.output_fd) });
    crate::core::OutputGeometry::new(opts.width, opts.height)?;
    let output_state = FrameWriterState::new(&output, opts.width, opts.height)
        .map_err(|e| format!("output writer state: {e}"))?;
    let arena = match opts.arena_fd {
        Some(raw) => {
            // SAFETY: inherited arena descriptor owned by this worker process.
            let fd = unsafe { OwnedFd::from_raw_fd(raw) };
            Some(WorkerArenaMap::map(File::from(fd))?)
        }
        None => None,
    };
    let mut worker = Worker {
        epoch: opts.epoch,
        width: opts.width,
        height: opts.height,
        ipc,
        output,
        output_state,
        layers: Vec::new(),
        import_mapped: opts.import_mapped,
        arena,
        composer: FrameComposer::with_background(opts.background),
        recv_buf: Vec::new(),
        send_buf: Vec::new(),
        frame_seq: 0,
        started: Instant::now(),
        fault,
        presenter,
        presented_frame_pending: false,
    };
    worker.fault.hit(FaultPoint::BeforeReady, opts.epoch)?;
    worker.send(&Message::Ready { epoch: opts.epoch }, &[])?;
    #[cfg(feature = "lab-hooks")]
    if opts.fault.as_deref() == Some(FAULT_PRESENTER_CLOSE) {
        // Complete the Ready/Hello handshake before reporting intentional close
        // so the authority sees the same ordering as a post-configure presenter.
        let _ = worker.wait_message()?;
        worker.send(
            &Message::Error {
                epoch: opts.epoch,
                code: ERROR_CODE_PRESENTER_CLOSED,
                message: "test_presenter_close".to_string(),
            },
            &[],
        )?;
        return Ok(());
    }
    let result = worker.run_loop();
    if result
        .as_ref()
        .is_err_and(|error| error == PRESENTER_CLOSED_ERROR)
    {
        let reason = worker
            .presenter
            .as_ref()
            .and_then(|presenter| presenter.close_reason())
            .unwrap_or("closed");
        let _ = worker.send(
            &Message::Error {
                epoch: worker.epoch,
                code: ERROR_CODE_PRESENTER_CLOSED,
                message: reason.to_string(),
            },
            &[],
        );
        return Ok(());
    }
    result
}

/// Helper for tests and CLI: check whether a descriptor is an inherited IPC fd.
///
/// # Safety contract
/// The caller must guarantee `fd` is an open descriptor owned by this process
/// and not owned by any other `OwnedFd`; ownership is transferred to the
/// returned value. This is only used at the process-boundary argument edge.
pub fn inherited_fd_from_raw(fd: RawFd) -> io::Result<OwnedFd> {
    if fd < 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "negative fd"));
    }
    // SAFETY: see the function contract above.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::software::tests::scalar_render;
    use crate::backend::software::LayerPixels;
    use crate::core::{ConnectionId, SnapshotId, OUTPUT_HEIGHT, OUTPUT_WIDTH};
    use crate::ipc::{recv_message, send_message};
    use crate::output::{create_output_file, read_frame, OutputHeader};
    use rustix::fs::{ftruncate, memfd_create, MemfdFlags};
    use rustix::net::{socketpair, AddressFamily, SocketFlags, SocketType};
    use std::os::unix::fs::FileExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    static FRAME_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn make_worker() -> (Worker, OwnedFd) {
        let (parent, peer) = socketpair(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )
        .expect("socketpair");
        let path = std::env::temp_dir().join(format!(
            "pikes-worker-unit-{}-{}.frame",
            std::process::id(),
            FRAME_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let output = create_output_file(&path, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("output");
        let _ = std::fs::remove_file(&path);
        let output_state =
            FrameWriterState::new(&output, OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("writer state");
        let worker = Worker {
            epoch: 1,
            width: OUTPUT_WIDTH,
            height: OUTPUT_HEIGHT,
            ipc: parent,
            output,
            output_state,
            layers: Vec::new(),
            import_mapped: false,
            arena: None,
            composer: FrameComposer::new(),
            recv_buf: Vec::new(),
            send_buf: Vec::new(),
            frame_seq: 0,
            started: Instant::now(),
            fault: FaultState::new(None, None).expect("fault state"),
            presenter: None,
            presented_frame_pending: false,
        };
        (worker, peer)
    }

    fn memfd_fd(pixels: &[u8]) -> OwnedFd {
        let fd = memfd_create("pikes-worker-unit", MemfdFlags::CLOEXEC).expect("memfd");
        ftruncate(&fd, pixels.len() as u64).expect("truncate");
        let file = File::from(fd);
        file.write_all_at(pixels, 0).expect("write pixels");
        OwnedFd::from(file)
    }

    #[allow(clippy::too_many_arguments)]
    fn layer_meta(
        surface: u64,
        snapshot: u64,
        generation: u64,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        stack: u32,
    ) -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface,
            },
            snapshot: SnapshotId(snapshot),
            generation,
            width,
            height,
            x,
            y,
            tile_width: width,
            tile_height: height,
            format: crate::core::PixelFormat::Xrgb8888,
            stack,
            border: crate::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: crate::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        }
    }

    fn solid_pixels(meta: &LayerMeta, color: [u8; 4]) -> Vec<u8> {
        let count = meta.width as usize * meta.height as usize;
        let mut out = Vec::with_capacity(count * 4);
        for _ in 0..count {
            out.extend_from_slice(&color);
        }
        out
    }

    fn recv_presented(peer: &OwnedFd) -> PresentedStats {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match recv_message(peer.as_fd(), true) {
                Ok(Some((Message::Presented { stats, .. }, _))) => return stats,
                Ok(Some(_)) => continue,
                Ok(None) => {}
                Err(e) => panic!("recv presented failed: {e}"),
            }
            assert!(Instant::now() < deadline, "timeout waiting for Presented");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn output_frame(worker: &Worker) -> (OutputHeader, Vec<u8>) {
        read_frame(&worker.output, (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize)
            .expect("read output")
            .expect("published output frame")
    }

    #[test]
    fn finish_capture_rejects_over_bound_geometry_before_allocating_output() {
        let (mut worker, _peer) = make_worker();
        for (capture_id, width, height) in [
            (1, crate::core::MAX_CAPTURE_DIM + 1, 1),
            (
                2,
                crate::core::MAX_CAPTURE_DIM,
                (crate::core::MAX_CAPTURE_PIXELS as u32) / crate::core::MAX_CAPTURE_DIM + 1,
            ),
        ] {
            let output = memfd_fd(&[]);
            let check = output.try_clone().expect("clone output fd");
            let err = worker
                .finish_capture(capture_id, width, height, 0, &[], output)
                .expect_err("over-bound capture must be rejected");
            assert!(
                err.contains("over limit"),
                "unexpected capture rejection: {err}"
            );
            assert_eq!(
                File::from(check).metadata().expect("output metadata").len(),
                0,
                "rejected capture must not write output bytes"
            );
        }
    }

    #[test]
    fn scene_preserves_explicit_order_reuses_unchanged_and_damages_only_change() {
        let (mut worker, peer) = make_worker();
        // Surface 9 is intentionally below surface 2 (opposite identifier order).
        let bottom = layer_meta(9, 101, 1, 10, 10, 80, 60, 0);
        let top = layer_meta(2, 102, 1, 20, 20, 80, 60, 1);
        let bottom_px = solid_pixels(&bottom, [0x10, 0x20, 0x30, 0xFF]);
        let top_px = solid_pixels(&top, [0xA0, 0xB0, 0xC0, 0xFF]);
        worker
            .handle_scene(
                1,
                vec![bottom, top],
                &[],
                vec![memfd_fd(&bottom_px), memfd_fd(&top_px)],
            )
            .expect("scene 1");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose && stats.reused_layers == 0);
        let (_, pixels) = output_frame(&worker);
        let expected = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[
                LayerPixels {
                    meta: bottom,
                    pixels: bottom_px.clone(),
                },
                LayerPixels {
                    meta: top,
                    pixels: top_px.clone(),
                },
            ],
        );
        assert_eq!(pixels, expected, "explicit authority order must win");

        // Hello/restoration with the same explicit order keeps the order and
        // reuses unchanged imports.
        worker
            .handle_hello(
                2,
                vec![bottom, top],
                vec![memfd_fd(&bottom_px), memfd_fd(&top_px)],
            )
            .expect("hello");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);
        assert_eq!(stats.reused_layers, 2, "Hello reuses unchanged layers");
        let (_, pixels) = output_frame(&worker);
        assert_eq!(pixels, expected);

        // Update the top layer only. The unchanged bottom layer must be reused
        // (its incoming fd contents are deliberately different and must not be
        // imported), and composition is limited to the changed layer rect.
        let top2 = layer_meta(2, 103, 2, 20, 20, 80, 60, 1);
        let top2_px = solid_pixels(&top2, [0x50, 0x60, 0x70, 0xFF]);
        let junk_bottom = solid_pixels(&bottom, [0xEE, 0xEE, 0xEE, 0xEE]);
        worker
            .handle_scene(
                3,
                vec![bottom, top2],
                &[],
                vec![memfd_fd(&junk_bottom), memfd_fd(&top2_px)],
            )
            .expect("scene 2");
        let stats = recv_presented(&peer);
        assert!(!stats.full_recompose);
        assert!(stats.damage_recompose);
        assert_eq!(stats.reused_layers, 1);
        assert_eq!(stats.composed_pixels, 80 * 60);
        let (_, pixels) = output_frame(&worker);
        let expected2 = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[
                LayerPixels {
                    meta: bottom,
                    pixels: bottom_px.clone(),
                },
                LayerPixels {
                    meta: top2,
                    pixels: top2_px.clone(),
                },
            ],
        );
        assert_eq!(pixels, expected2, "unchanged layer pixels must be reused");

        // Identical scene: no recomposition, no output publication, ack still
        // arrives and all layers are reused.
        let (hdr_before, pixels_before) = output_frame(&worker);
        worker
            .handle_scene(
                4,
                vec![bottom, top2],
                &[],
                vec![memfd_fd(&junk_bottom), memfd_fd(&top2_px)],
            )
            .expect("scene identical");
        let stats = recv_presented(&peer);
        assert!(stats.skipped_compose);
        assert_eq!(stats.composed_pixels, 0);
        assert_eq!(stats.reused_layers, 2);
        let (hdr_after, pixels_after) = output_frame(&worker);
        assert_eq!(hdr_after.seq, hdr_before.seq, "no phantom frame");
        assert_eq!(pixels_after, pixels_before);

        // Reordering the explicit stack is unsafe for damage: full recompose.
        let top_low_stack = LayerMeta { stack: 0, ..top2 };
        let bottom_high_stack = LayerMeta { stack: 1, ..bottom };
        worker
            .handle_scene(
                5,
                vec![top_low_stack, bottom_high_stack],
                &[],
                vec![memfd_fd(&top2_px), memfd_fd(&bottom_px)],
            )
            .expect("scene reordered");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);
        assert_eq!(stats.composed_pixels, OUTPUT_WIDTH * OUTPUT_HEIGHT);
        assert_eq!(stats.reused_layers, 2);
        let (_, pixels) = output_frame(&worker);
        let expected3 = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[
                LayerPixels {
                    meta: top_low_stack,
                    pixels: top2_px.clone(),
                },
                LayerPixels {
                    meta: bottom_high_stack,
                    pixels: bottom_px.clone(),
                },
            ],
        );
        assert_eq!(pixels, expected3);
        assert_ne!(pixels, expected2, "a swap must visibly change overlap");
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct RecordedFrame {
        width: u32,
        height: u32,
        frame_seq: u64,
        bytes: usize,
        digest: u8,
        damage: Option<OutputDamage>,
    }
    struct RecordingPresenter {
        frames: Arc<Mutex<Vec<RecordedFrame>>>,
        pumps: Arc<AtomicU64>,
    }

    impl FramePresenter for RecordingPresenter {
        fn present_frame(
            &mut self,
            width: u32,
            height: u32,
            frame_seq: u64,
            pixels: &[u8],
        ) -> WorkerResult<()> {
            self.present_frame_damage(width, height, frame_seq, pixels, None)
        }

        fn present_frame_damage(
            &mut self,
            width: u32,
            height: u32,
            frame_seq: u64,
            pixels: &[u8],
            damage: Option<OutputDamage>,
        ) -> WorkerResult<()> {
            let digest = pixels.iter().fold(0u8, |acc, byte| acc ^ byte);
            self.frames
                .lock()
                .expect("frames lock")
                .push(RecordedFrame {
                    width,
                    height,
                    frame_seq,
                    bytes: pixels.len(),
                    digest,
                    damage,
                });
            Ok(())
        }

        fn pump(&mut self) -> WorkerResult<()> {
            self.pumps.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn frame_presenter_receives_published_frame_and_pumps_when_idle() {
        let (mut worker, peer) = make_worker();
        let frames = Arc::new(Mutex::new(Vec::new()));
        let pumps = Arc::new(AtomicU64::new(0));
        worker.presenter = Some(Box::new(RecordingPresenter {
            frames: Arc::clone(&frames),
            pumps: Arc::clone(&pumps),
        }));
        let layer = layer_meta(1, 303, 1, 10, 10, 64, 48, 0);
        let px = solid_pixels(&layer, [0x11, 0x22, 0x33, 0xFF]);
        worker
            .handle_scene(1, vec![layer], &[], vec![memfd_fd(&px)])
            .expect("scene with presenter");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);
        let (hdr, pixels) = output_frame(&worker);
        let recorded = frames.lock().expect("frames lock").clone();
        assert_eq!(
            recorded.len(),
            1,
            "presenter sees exactly one published frame"
        );
        assert_eq!(
            recorded[0],
            RecordedFrame {
                width: OUTPUT_WIDTH,
                height: OUTPUT_HEIGHT,
                frame_seq: hdr.seq,
                bytes: pixels.len(),
                digest: pixels.iter().fold(0u8, |acc, byte| acc ^ byte),
                damage: None,
            }
        );
        assert_eq!(
            pumps.load(Ordering::Relaxed),
            0,
            "presenter pumps in the idle IPC wait, not inside frame publication"
        );
        send_message(peer.as_fd(), &Message::Shutdown { epoch: 1 }, &[]).expect("send shutdown");
        let (msg, fds) = worker
            .wait_message()
            .expect("wait message")
            .expect("shutdown message");
        assert!(fds.is_empty());
        assert!(matches!(msg, Message::Shutdown { epoch: 1 }));
        assert!(pumps.load(Ordering::Relaxed) >= 1);
    }

    #[test]
    fn worker_publishes_damage_telemetry_and_damage_aware_presenter() {
        let (mut worker, peer) = make_worker();
        let frames = Arc::new(Mutex::new(Vec::new()));
        worker.presenter = Some(Box::new(RecordingPresenter {
            frames: Arc::clone(&frames),
            pumps: Arc::new(AtomicU64::new(0)),
        }));
        let color_a = [0x10, 0x20, 0x30, 0xFF];
        let color_b = [0x40, 0x50, 0x60, 0xFF];
        let color_c = [0x70, 0x80, 0x90, 0xFF];
        let base = layer_meta(1, 400, 1, 10, 10, 40, 30, 0);
        let px_a = solid_pixels(&base, color_a);
        worker
            .handle_scene(1, vec![base], &[], vec![memfd_fd(&px_a)])
            .expect("initial full scene");
        let s1 = recv_presented(&peer);
        assert!(s1.full_recompose && s1.output_full_write && !s1.output_partial_write);
        assert_eq!(s1.output_slots_valid, 1);
        assert_eq!(s1.output_pixel_bytes, OUTPUT_WIDTH * OUTPUT_HEIGHT * 4);

        let mut px_b = px_a.clone();
        paint_rect(&mut px_b, 40, 5, 4, 10, 10, color_b);
        let meta_b = layer_meta(1, 401, 2, 10, 10, 40, 30, 0);
        let hint = [IpcRect {
            x: 15,
            y: 14,
            width: 10,
            height: 10,
        }];
        worker
            .handle_scene(2, vec![meta_b], &hint, vec![memfd_fd(&px_b)])
            .expect("second frame");
        let s2 = recv_presented(&peer);
        assert!(s2.damage_recompose && s2.output_full_write);
        assert_eq!(s2.output_slots_valid, 2);

        let mut px_c = px_b.clone();
        paint_rect(&mut px_c, 40, 5, 4, 10, 10, color_c);
        let meta_c = layer_meta(1, 402, 3, 10, 10, 40, 30, 0);
        worker
            .handle_scene(3, vec![meta_c], &hint, vec![memfd_fd(&px_c)])
            .expect("third partial frame");
        let s3 = recv_presented(&peer);
        assert!(s3.damage_recompose && s3.output_partial_write && !s3.output_full_write);
        assert_eq!(s3.output_slots_valid, 2);
        assert_eq!(s3.output_pixel_bytes, 10 * 10 * 4);
        assert_eq!(s3.output_write_bytes, 10 * 10 * 4 + 64);
        assert_eq!(s3.composed_pixels, 10 * 10);

        let recorded = frames.lock().expect("frames lock").clone();
        assert_eq!(recorded.len(), 3);
        assert!(
            recorded[0].damage.is_none(),
            "full compose passes no partial hint"
        );
        assert_eq!(
            recorded[1].damage,
            OutputDamage::from_xyxy(15, 14, 25, 24, OUTPUT_WIDTH, OUTPUT_HEIGHT)
        );
        assert_eq!(
            recorded[2].damage,
            OutputDamage::from_xyxy(15, 14, 25, 24, OUTPUT_WIDTH, OUTPUT_HEIGHT)
        );
        let (_, pixels) = output_frame(&worker);
        let oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: meta_c,
                pixels: px_c,
            }],
        );
        assert_eq!(pixels, oracle);
    }

    fn paint_rect(pixels: &mut [u8], width: u32, x: u32, y: u32, w: u32, h: u32, color: [u8; 4]) {
        for oy in y..y + h {
            for ox in x..x + w {
                let index = ((oy * width + ox) * 4) as usize;
                pixels[index..index + 4].copy_from_slice(&color);
            }
        }
    }

    #[test]
    fn precise_content_damage_composes_only_damaged_pixels_and_matches_oracle() {
        let (mut worker, peer) = make_worker();
        let color_a = [0x20, 0x40, 0x60, 0xFF];
        let color_b = [0x90, 0x30, 0x50, 0xFF];
        let base = layer_meta(1, 100, 1, 10, 10, 40, 30, 0);
        let px_a = solid_pixels(&base, color_a);
        worker
            .handle_scene(1, vec![base], &[], vec![memfd_fd(&px_a)])
            .expect("initial scene");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);

        let mut px_b = px_a.clone();
        paint_rect(&mut px_b, 40, 5, 4, 10, 10, color_b);
        let meta_b = layer_meta(1, 101, 2, 10, 10, 40, 30, 0);
        let hint = [IpcRect {
            x: 15,
            y: 14,
            width: 10,
            height: 10,
        }];
        worker
            .handle_scene(2, vec![meta_b], &hint, vec![memfd_fd(&px_b)])
            .expect("partial scene update");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        assert_eq!(stats.composed_pixels, 10 * 10);
        let (_, pixels) = output_frame(&worker);
        let oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: meta_b,
                pixels: px_b.clone(),
            }],
        );
        assert_eq!(pixels, oracle);

        // Empty precise damage on changed content falls back to the full layer
        // rectangle and still matches the fresh full-composition oracle.
        let mut px_c = px_b.clone();
        paint_rect(&mut px_c, 40, 1, 1, 3, 3, color_a);
        let meta_c = layer_meta(1, 102, 3, 10, 10, 40, 30, 0);
        worker
            .handle_scene(3, vec![meta_c], &[], vec![memfd_fd(&px_c)])
            .expect("empty hint fallback");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        assert_eq!(stats.composed_pixels, 40 * 30);
        let (_, pixels) = output_frame(&worker);
        let oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: meta_c,
                pixels: px_c.clone(),
            }],
        );
        assert_eq!(pixels, oracle);
    }

    #[test]
    fn present_partial_damage_and_geometry_change_fallback_are_byte_identical() {
        let (mut worker, peer) = make_worker();
        let color_a = [0x11, 0x22, 0x33, 0xFF];
        let color_b = [0x44, 0x55, 0x66, 0xFF];
        let meta_a = layer_meta(1, 200, 1, 20, 20, 40, 30, 0);
        let px_a = solid_pixels(&meta_a, color_a);
        worker
            .handle_present(1, meta_a, &[], &[], vec![memfd_fd(&px_a)])
            .expect("present initial");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);

        let mut px_b = px_a.clone();
        paint_rect(&mut px_b, 40, 2, 3, 8, 6, color_b);
        let meta_b = layer_meta(1, 201, 2, 20, 20, 40, 30, 0);
        let hint = [IpcRect {
            x: 22,
            y: 23,
            width: 8,
            height: 6,
        }];
        worker
            .handle_present(2, meta_b, &hint, &[], vec![memfd_fd(&px_b)])
            .expect("present partial");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        assert_eq!(stats.composed_pixels, 8 * 6);
        let (_, pixels) = output_frame(&worker);
        let oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: meta_b,
                pixels: px_b.clone(),
            }],
        );
        assert_eq!(pixels, oracle);

        // Geometry move ignores the precise hint and covers old + new rects.
        let mut px_c = px_b.clone();
        paint_rect(&mut px_c, 40, 0, 0, 4, 4, color_a);
        let meta_c = layer_meta(1, 202, 3, 30, 25, 40, 30, 0);
        let tiny = [IpcRect {
            x: 30,
            y: 25,
            width: 4,
            height: 4,
        }];
        worker
            .handle_present(3, meta_c, &tiny, &[], vec![memfd_fd(&px_c)])
            .expect("present move");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        // Old rect (20..60, 20..50) union new rect (30..70, 25..55).
        assert_eq!(stats.composed_pixels, 50 * 35);
        let (_, pixels) = output_frame(&worker);
        let oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: meta_c,
                pixels: px_c,
            }],
        );
        assert_eq!(pixels, oracle);
    }

    #[test]
    fn full_output_sized_layer_partial_damage_matches_oracle() {
        let (mut worker, peer) = make_worker();
        let color_a = [0x08, 0x10, 0x18, 0xFF];
        let color_b = [0xA0, 0xB0, 0xC0, 0xFF];
        let base = layer_meta(1, 300, 1, 0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT, 0);
        let px_a = solid_pixels(&base, color_a);
        worker
            .handle_scene(1, vec![base], &[], vec![memfd_fd(&px_a)])
            .expect("full initial");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);
        let mut px_b = px_a.clone();
        paint_rect(&mut px_b, OUTPUT_WIDTH, 10, 20, 100, 80, color_b);
        let meta_b = layer_meta(1, 301, 2, 0, 0, OUTPUT_WIDTH, OUTPUT_HEIGHT, 0);
        worker
            .handle_scene(
                2,
                vec![meta_b],
                &[IpcRect {
                    x: 10,
                    y: 20,
                    width: 100,
                    height: 80,
                }],
                vec![memfd_fd(&px_b)],
            )
            .expect("full layer partial damage");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        assert_eq!(stats.composed_pixels, 100 * 80);
        let (_, pixels) = output_frame(&worker);
        let oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: meta_b,
                pixels: px_b,
            }],
        );
        assert_eq!(pixels, oracle);
    }

    #[test]
    fn scene_sequence_partial_occlusion_removal_move_and_recovery_oracle() {
        let (mut worker, peer) = make_worker();
        let bottom_a = [0x10, 0x20, 0x30, 0xFF];
        let bottom_b = [0x40, 0x50, 0x60, 0xFF];
        let top_color = [0xF0, 0xE0, 0xD0, 0xFF];
        let bottom = layer_meta(1, 400, 1, 10, 10, 40, 30, 0);
        let bottom_a_px = solid_pixels(&bottom, bottom_a);
        worker
            .handle_scene(1, vec![bottom], &[], vec![memfd_fd(&bottom_a_px)])
            .expect("scene bottom");
        assert!(recv_presented(&peer).full_recompose);

        // Add an opaque top layer fully covering bottom.
        let top = layer_meta(2, 401, 1, 0, 0, 80, 60, 1);
        let top_px = solid_pixels(&top, top_color);
        worker
            .handle_scene(
                2,
                vec![bottom, top],
                &[],
                vec![memfd_fd(&bottom_a_px), memfd_fd(&top_px)],
            )
            .expect("scene add top");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        assert_eq!(stats.composed_pixels, 80 * 60);
        let (hdr_covered, covered_pixels) = output_frame(&worker);

        // Content-only update entirely under the opaque top layer is skipped.
        let mut bottom_b_px = bottom_a_px.clone();
        paint_rect(&mut bottom_b_px, 40, 5, 5, 10, 10, bottom_b);
        let bottom_b = layer_meta(1, 402, 2, 10, 10, 40, 30, 0);
        worker
            .handle_scene(
                3,
                vec![bottom_b, top],
                &[IpcRect {
                    x: 15,
                    y: 15,
                    width: 10,
                    height: 10,
                }],
                vec![memfd_fd(&bottom_b_px), memfd_fd(&top_px)],
            )
            .expect("scene occluded partial");
        let stats = recv_presented(&peer);
        assert!(stats.skipped_compose);
        assert_eq!(stats.composed_pixels, 0);
        let (hdr_after_hidden, pixels_after_hidden) = output_frame(&worker);
        assert_eq!(hdr_after_hidden.seq, hdr_covered.seq);
        assert_eq!(pixels_after_hidden, covered_pixels);

        // Removal reveals the updated bottom; damage covers the old top rect.
        worker
            .handle_scene(
                4,
                vec![bottom_b],
                &[IpcRect {
                    x: 0,
                    y: 0,
                    width: 80,
                    height: 60,
                }],
                vec![memfd_fd(&bottom_b_px)],
            )
            .expect("scene remove top");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        assert_eq!(stats.composed_pixels, 80 * 60);
        let oracle_layers = [LayerPixels {
            meta: bottom_b,
            pixels: bottom_b_px.clone(),
        }];
        let mut oracle = scalar_render(OUTPUT_WIDTH, OUTPUT_HEIGHT, &oracle_layers);
        let (_, pixels) = output_frame(&worker);
        assert_eq!(pixels, oracle);

        // Move the layer: old/new rect union, byte-identical to fresh compose.
        let mut moved_px = bottom_b_px.clone();
        paint_rect(&mut moved_px, 40, 0, 0, 6, 6, bottom_a);
        let moved = layer_meta(1, 403, 3, 120, 70, 40, 30, 0);
        worker
            .handle_scene(
                5,
                vec![moved],
                &[IpcRect {
                    x: 120,
                    y: 70,
                    width: 6,
                    height: 6,
                }],
                vec![memfd_fd(&moved_px)],
            )
            .expect("scene move");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        // Old (10..50,10..40) union new (120..160,70..100) as a bounded rect.
        assert_eq!(stats.composed_pixels, 150 * 90);
        oracle = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[LayerPixels {
                meta: moved,
                pixels: moved_px.clone(),
            }],
        );
        let (_, pixels) = output_frame(&worker);
        assert_eq!(pixels, oracle);

        // Worker recovery (Hello) restores the full scene with the same pixels.
        worker
            .handle_hello(6, vec![moved], vec![memfd_fd(&moved_px)])
            .expect("hello recovery");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);
        let (_, pixels) = output_frame(&worker);
        assert_eq!(pixels, oracle);
    }

    #[test]
    fn present_places_layers_at_authority_stack_index_and_skips_identical() {
        let (mut worker, peer) = make_worker();
        // Insert the lower-id surface on top first, then insert the higher-id
        // surface below it using the authority stack index.
        let top = layer_meta(1, 202, 1, 20, 20, 40, 40, 0);
        let top_px = solid_pixels(&top, [0xD0, 0xE0, 0xF0, 0xFF]);
        worker
            .handle_present(1, top, &[], &[], vec![memfd_fd(&top_px)])
            .expect("present top");
        let stats = recv_presented(&peer);
        assert!(stats.full_recompose);
        let bottom = layer_meta(9, 201, 1, 0, 0, 40, 40, 0);
        let bottom_px = solid_pixels(&bottom, [0x20, 0x30, 0x40, 0xFF]);
        // The top layer's authority stack index is now 1; Present updates are
        // placed explicitly rather than sorted by surface id.
        let top_at = LayerMeta { stack: 1, ..top };
        worker
            .handle_present(2, bottom, &[], &[], vec![memfd_fd(&bottom_px)])
            .expect("present bottom");
        let stats = recv_presented(&peer);
        assert!(stats.damage_recompose);
        let (_, pixels) = output_frame(&worker);
        let expected = scalar_render(
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[
                LayerPixels {
                    meta: bottom,
                    pixels: bottom_px.clone(),
                },
                LayerPixels {
                    meta: top_at,
                    pixels: top_px.clone(),
                },
            ],
        );
        assert_eq!(pixels, expected);

        // Identical Present with the matching current stack index and snapshot
        // skips composition/publication and reuses the existing import even if
        // the supplied descriptor has different bytes.
        let (hdr_before, pixels_before) = output_frame(&worker);
        let junk = solid_pixels(&top_at, [0x01, 0x02, 0x03, 0xFF]);
        worker
            .handle_present(3, top_at, &[], &[], vec![memfd_fd(&junk)])
            .expect("identical present");
        let stats = recv_presented(&peer);
        assert!(stats.skipped_compose);
        assert_eq!(stats.reused_layers, 2, "both layers retain their imports");
        let (hdr_after, pixels_after) = output_frame(&worker);
        assert_eq!(hdr_after.seq, hdr_before.seq);
        assert_eq!(pixels_after, pixels_before);
    }

    #[test]
    fn present_compact_patch_reads_sequential_rows_and_snapshot_reads_offsets() {
        let color_a = [0x10, 0x20, 0x30, 0xFF];
        let color_b = [0x40, 0x50, 0x60, 0xFF];
        let old = layer_meta(1, 500, 1, 0, 0, 8, 6, 0);
        let new = layer_meta(1, 501, 2, 0, 0, 8, 6, 0);
        let damage = [IpcRect {
            x: 2,
            y: 1,
            width: 3,
            height: 2,
        }];
        let mut expected = solid_pixels(&old, color_a);
        paint_rect(&mut expected, 8, 2, 1, 3, 2, color_b);
        let mut patch = Vec::new();
        for _ in 0..6 {
            patch.extend_from_slice(&color_b);
        }
        let compact = load_present_pixels(
            &new,
            memfd_fd(&patch),
            false,
            Some(&old),
            Some(solid_pixels(&old, color_a)),
            &damage,
        )
        .expect("compact patch");
        let ImportedPixels::Owned(compact_buf) = compact else {
            panic!("compact patch must own pixels");
        };
        assert_eq!(compact_buf, expected);
        let full = expected.clone();
        let snapshot = load_present_pixels(
            &new,
            memfd_fd(&full),
            false,
            Some(&old),
            Some(solid_pixels(&old, color_a)),
            &damage,
        )
        .expect("snapshot partial");
        let ImportedPixels::Owned(snapshot_buf) = snapshot else {
            panic!("snapshot partial must own pixels");
        };
        assert_eq!(snapshot_buf, expected);
        let short = load_present_pixels(
            &new,
            memfd_fd(&patch[..patch.len() - 4]),
            false,
            Some(&old),
            Some(solid_pixels(&old, color_a)),
            &damage,
        );
        assert!(matches!(short, Err(e) if e.contains("snapshot short")));
    }
}
