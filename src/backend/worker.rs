//! Presentation worker process: imports authorized snapshots and composes the
//! headless output. It owns no protocol objects and holds no client
//! connections; it can be killed and replaced at any point.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::fs::{fcntl_get_seals, SealFlags};
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};

use crate::arena::WorkerArenaMap;
use crate::backend::software::{
    covered_by_opaque_layer, layer_rect, FrameComposer, LayerView, Rect,
};
use crate::core::{SurfaceKey, MAX_LAYERS};
use crate::ipc::{recv_message_into, send_message_into, ArenaLayer, IpcError, LayerMeta, Message};
use crate::output::{FrameWriterState, OutputHeader, OUTPUT_FORMAT_XRGB8888, OUTPUT_VERSION};

pub const FAULT_EXIT_START: &str = "exit_start";
pub const FAULT_BEFORE_READY_PAUSE: &str = "before_ready_pause";
pub const FAULT_RECV_PAUSE: &str = "recv_pause";
pub const FAULT_AFTER_IMPORT_PAUSE: &str = "after_import_pause";
pub const FAULT_BEFORE_COMPLETION_PAUSE: &str = "before_completion_pause";
pub const FAULT_RESTORE_PAUSE: &str = "restore_pause";
pub const FAULT_AFTER_COMPLETION_PAUSE: &str = "after_completion_pause";
pub const FAULT_DUPLICATE_COMPLETION: &str = "before_completion_duplicate";
pub const FAULT_STALE_EPOCH: &str = "before_completion_stale_epoch";
pub const FAULT_STALE_SEQ: &str = "before_completion_stale_seq";
pub const FAULT_STALE_EXIT: &str = "before_completion_stale_exit";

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

pub(crate) struct FaultState {
    name: Option<String>,
    marker: Option<PathBuf>,
    fired: bool,
}

impl FaultState {
    pub(crate) fn new(name: Option<String>, marker: Option<PathBuf>) -> Result<Self, String> {
        if let Some(name) = &name {
            if !FAULT_NAMES.contains(&name.as_str()) {
                return Err(format!("unknown fault name: {name}"));
            }
            if name != FAULT_EXIT_START && marker.is_none() {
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

type WorkerResult<T> = Result<T, String>;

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
) -> WorkerResult<()> {
    let msg = Message::Presented {
        epoch,
        seq,
        frame_seq,
        timestamp_ns: started.elapsed().as_nanos() as u64,
    };
    worker_send(ipc, &msg, &[], send_buf)
}

/// Report completion of a presentation already rendered to the output.
/// Shared by the software and accelerated workers (both descriptor and arena
/// transports) so fault injection semantics, including one-shot duplicate and
/// stale-completion injection, stay identical.
pub(crate) fn report_presentation_with_fault(
    ipc: BorrowedFd<'_>,
    send_buf: &mut Vec<u8>,
    fault: &mut FaultState,
    epoch: u64,
    seq: u64,
    frame_seq: u64,
    started: Instant,
) -> WorkerResult<Option<String>> {
    fault.hit(FaultPoint::BeforeCompletion, epoch)?;
    let name = fault.take_triggered_name();
    match name.as_deref() {
        Some(FAULT_STALE_EXIT) => {
            // Represents a superseded worker reporting completion after
            // the authority moved on to a newer epoch.
            send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started)?;
            return Ok(Some("stale_exit".to_string()));
        }
        Some(FAULT_DUPLICATE_COMPLETION) => {
            send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started)?;
            send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started)?;
        }
        Some(FAULT_STALE_EPOCH) => {
            let stale = Message::Presented {
                epoch: epoch.wrapping_add(100),
                seq,
                frame_seq,
                timestamp_ns: started.elapsed().as_nanos() as u64,
            };
            worker_send(ipc, &stale, &[], send_buf)?;
            send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started)?;
        }
        Some(FAULT_STALE_SEQ) => {
            let stale = Message::Presented {
                epoch,
                seq: seq.wrapping_add(1000),
                frame_seq,
                timestamp_ns: started.elapsed().as_nanos() as u64,
            };
            worker_send(ipc, &stale, &[], send_buf)?;
            send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started)?;
        }
        _ => {
            send_completion_message(ipc, send_buf, epoch, seq, frame_seq, started)?;
        }
    }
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

struct Worker {
    epoch: u64,
    ipc: OwnedFd,
    output: File,
    output_state: FrameWriterState,
    layers: BTreeMap<SurfaceKey, ImportedLayer>,
    import_mapped: bool,
    arena: Option<WorkerArenaMap>,
    composer: FrameComposer,
    recv_buf: Vec<u8>,
    send_buf: Vec<u8>,
    frame_seq: u64,
    started: Instant,
    fault: FaultState,
}

impl Worker {
    fn send(&mut self, msg: &Message, fds: &[BorrowedFd<'_>]) -> WorkerResult<()> {
        worker_send(self.ipc.as_fd(), msg, fds, &mut self.send_buf)
    }

    fn send_completion(&mut self, seq: u64) -> WorkerResult<()> {
        send_completion_message(
            self.ipc.as_fd(),
            &mut self.send_buf,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
        )
    }

    fn build_views<'a>(
        layers: &'a BTreeMap<SurfaceKey, ImportedLayer>,
        arena: Option<&'a WorkerArenaMap>,
    ) -> WorkerResult<Vec<LayerView<'a>>> {
        let mut views = Vec::with_capacity(layers.len());
        for layer in layers.values() {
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

    fn write_output_frame(&mut self) -> WorkerResult<()> {
        let next = self
            .frame_seq
            .checked_add(1)
            .ok_or_else(|| "frame sequence exhausted".to_string())?;
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: crate::core::OUTPUT_WIDTH,
            height: crate::core::OUTPUT_HEIGHT,
            epoch: self.epoch,
            seq: next,
            pid: std::process::id(),
        };
        self.output_state
            .write_frame(&self.output, &header, &self.composer.buffer)
            .map_err(|e| format!("output write failed: {e}"))?;
        self.frame_seq = next;
        Ok(())
    }

    fn render_full(&mut self) -> WorkerResult<()> {
        let ok = {
            let views = Self::build_views(&self.layers, self.arena.as_ref())?;
            self.composer.full(
                crate::core::OUTPUT_WIDTH,
                crate::core::OUTPUT_HEIGHT,
                &views,
            )
        };
        if !ok {
            return Err("composition buffer size mismatch".to_string());
        }
        self.write_output_frame()
    }

    /// Compose and publish an incremental update for `surface` when it is
    /// visible, skipping both composition and output write when the damage is
    /// empty or fully covered by a higher valid opaque XRGB layer. Falls back
    /// to a full recomposition if composition history was invalidated.
    fn render_present(&mut self, surface: SurfaceKey, damage: Rect) -> WorkerResult<()> {
        let initialized = self.composer.initialized;
        let visible = if !initialized {
            true
        } else if damage.is_empty() {
            false
        } else {
            let views = Self::build_views(&self.layers, self.arena.as_ref())?;
            let occluded = self
                .layers
                .keys()
                .position(|key| *key == surface)
                .is_some_and(|index| covered_by_opaque_layer(&views[index + 1..], damage));
            !occluded
        };
        if !visible {
            return Ok(());
        }
        let ok = {
            let views = Self::build_views(&self.layers, self.arena.as_ref())?;
            if initialized {
                self.composer.damage(
                    crate::core::OUTPUT_WIDTH,
                    crate::core::OUTPUT_HEIGHT,
                    &views,
                    damage,
                )
            } else {
                self.composer.full(
                    crate::core::OUTPUT_WIDTH,
                    crate::core::OUTPUT_HEIGHT,
                    &views,
                )
            }
        };
        if !ok {
            return Err("composition buffer size mismatch".to_string());
        }
        self.write_output_frame()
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
        let mut next = BTreeMap::new();
        for (meta, fd) in metas.into_iter().zip(fds) {
            let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
            next.insert(meta.surface, ImportedLayer { meta, pixels });
        }
        self.layers = next;
        self.composer.invalidate();
        self.render_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        self.send_completion(seq)?;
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
        let mut next = BTreeMap::new();
        {
            let Some(arena) = self.arena.as_ref() else {
                return Err("arena message without arena mapping".to_string());
            };
            for layer in layers {
                let need = layer
                    .meta
                    .pixel_len()
                    .ok_or_else(|| "invalid snapshot length".to_string())?;
                let offset = usize::try_from(layer.offset)
                    .map_err(|_| "arena offset out of range".to_string())?;
                let len = usize::try_from(layer.len)
                    .map_err(|_| "arena length out of range".to_string())?;
                if len != need || arena.slice(offset, len).is_none() {
                    return Err("arena slice out of bounds".to_string());
                }
                next.insert(
                    layer.meta.surface,
                    ImportedLayer {
                        meta: layer.meta,
                        pixels: ImportedPixels::Arena { offset, len },
                    },
                );
            }
        }
        self.layers = next;
        self.composer.invalidate();
        self.render_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        self.send_completion(seq)?;
        Ok(())
    }

    /// Report completion of a presentation already rendered to the output.
    /// Shared by descriptor and arena transports so fault behaviour is equal.
    fn report_presentation(&mut self, seq: u64) -> WorkerResult<Option<String>> {
        report_presentation_with_fault(
            self.ipc.as_fd(),
            &mut self.send_buf,
            &mut self.fault,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
        )
    }

    /// Replace the whole visible layer map atomically and compose/publish one
    /// frame for the final scene. Any validation or import failure aborts the
    /// epoch without publishing a partial or mixed scene.
    fn handle_scene(
        &mut self,
        seq: u64,
        metas: Vec<LayerMeta>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != metas.len() {
            return Err("scene fd count mismatch".to_string());
        }
        if metas.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let mut next = BTreeMap::new();
        for (meta, fd) in metas.into_iter().zip(fds) {
            if next.contains_key(&meta.surface) {
                return Err("duplicate scene surface".to_string());
            }
            let pixels = load_pixels(&meta, fd, self.import_mapped, None)?;
            next.insert(meta.surface, ImportedLayer { meta, pixels });
        }
        self.layers = next;
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.composer.invalidate();
        self.render_full()?;
        self.report_presentation(seq)
    }

    fn handle_scene_arena(
        &mut self,
        seq: u64,
        layers: Vec<ArenaLayer>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("scene arena fd count mismatch".to_string());
        }
        if layers.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let mut next = BTreeMap::new();
        {
            let Some(arena) = self.arena.as_ref() else {
                return Err("arena message without arena mapping".to_string());
            };
            for layer in layers {
                if next.contains_key(&layer.meta.surface) {
                    return Err("duplicate scene surface".to_string());
                }
                let need = layer
                    .meta
                    .pixel_len()
                    .ok_or_else(|| "invalid snapshot length".to_string())?;
                let offset = usize::try_from(layer.offset)
                    .map_err(|_| "arena offset out of range".to_string())?;
                let len = usize::try_from(layer.len)
                    .map_err(|_| "arena length out of range".to_string())?;
                if len != need || arena.slice(offset, len).is_none() {
                    return Err("arena slice out of bounds".to_string());
                }
                next.insert(
                    layer.meta.surface,
                    ImportedLayer {
                        meta: layer.meta,
                        pixels: ImportedPixels::Arena { offset, len },
                    },
                );
            }
        }
        self.layers = next;
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.composer.invalidate();
        self.render_full()?;
        self.report_presentation(seq)
    }

    fn handle_present(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != 1 {
            return Err("present fd count mismatch".to_string());
        }
        let Some(fd) = fds.into_iter().next() else {
            return Err("present missing fd".to_string());
        };
        if !self.layers.contains_key(&meta.surface) && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let old_rect = self.layers.get(&meta.surface).map(|l| layer_rect(&l.meta));
        // In copy-import mode reuse the surface's previous buffer to avoid a
        // per-frame allocation; mapped imports own their mapping instead.
        let reuse = match self.layers.remove(&meta.surface) {
            Some(ImportedLayer {
                pixels: ImportedPixels::Owned(buf),
                ..
            }) => Some(buf),
            Some(other) => {
                self.layers.insert(meta.surface, other);
                None
            }
            None => None,
        };
        let pixels = load_pixels(&meta, fd, self.import_mapped, reuse)?;
        let new_rect = layer_rect(&meta);
        self.layers
            .insert(meta.surface, ImportedLayer { meta, pixels });
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        let damage = old_rect
            .unwrap_or(Rect::EMPTY)
            .union(new_rect)
            .clip_to(crate::core::OUTPUT_WIDTH, crate::core::OUTPUT_HEIGHT);
        self.render_present(meta.surface, damage)?;
        self.report_presentation(seq)
    }

    fn handle_present_arena(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        offset: u64,
        len: u64,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("present arena fd count mismatch".to_string());
        }
        let old_rect = self.layers.get(&meta.surface).map(|l| layer_rect(&l.meta));
        {
            let Some(arena) = self.arena.as_ref() else {
                return Err("arena message without arena mapping".to_string());
            };
            let need = meta
                .pixel_len()
                .ok_or_else(|| "invalid snapshot length".to_string())?;
            let off =
                usize::try_from(offset).map_err(|_| "arena offset out of range".to_string())?;
            let ln = usize::try_from(len).map_err(|_| "arena length out of range".to_string())?;
            if ln != need || arena.slice(off, ln).is_none() {
                return Err("arena slice out of bounds".to_string());
            }
            if !self.layers.contains_key(&meta.surface) && self.layers.len() >= MAX_LAYERS {
                return Err("layer limit exceeded in worker".to_string());
            }
            self.layers.insert(
                meta.surface,
                ImportedLayer {
                    meta,
                    pixels: ImportedPixels::Arena {
                        offset: off,
                        len: ln,
                    },
                },
            );
        }
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        let new_rect = layer_rect(&meta);
        let damage = old_rect
            .unwrap_or(Rect::EMPTY)
            .union(new_rect)
            .clip_to(crate::core::OUTPUT_WIDTH, crate::core::OUTPUT_HEIGHT);
        self.render_present(meta.surface, damage)?;
        self.report_presentation(seq)
    }

    fn handle_remove(&mut self, seq: u64, surface: SurfaceKey) -> WorkerResult<()> {
        let old = self.layers.remove(&surface);
        if !self.composer.initialized {
            self.render_full()?;
            self.send_completion(seq)?;
            return Ok(());
        }
        if let Some(old) = old {
            let damage = layer_rect(&old.meta)
                .clip_to(crate::core::OUTPUT_WIDTH, crate::core::OUTPUT_HEIGHT);
            if !damage.is_empty() {
                let visible = {
                    let views = Self::build_views(&self.layers, self.arena.as_ref())?;
                    let higher_start = self
                        .layers
                        .keys()
                        .position(|key| *key > surface)
                        .unwrap_or(self.layers.len());
                    !covered_by_opaque_layer(&views[higher_start..], damage)
                };
                if visible {
                    let ok = {
                        let views = Self::build_views(&self.layers, self.arena.as_ref())?;
                        self.composer.damage(
                            crate::core::OUTPUT_WIDTH,
                            crate::core::OUTPUT_HEIGHT,
                            &views,
                            damage,
                        )
                    };
                    if !ok {
                        return Err("composition buffer size mismatch".to_string());
                    }
                    self.write_output_frame()?;
                }
            }
        }
        self.send_completion(seq)?;
        Ok(())
    }

    fn run_loop(&mut self) -> WorkerResult<()> {
        loop {
            let received = match recv_message_into(self.ipc.as_fd(), false, &mut self.recv_buf) {
                Ok(Some(r)) => r,
                Ok(None) => continue,
                Err(IpcError::Closed) => return Ok(()),
                Err(e) => return Err(format!("ipc receive failed: {e}")),
            };
            let (msg, fds) = received;
            match msg {
                Message::Hello { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("hello epoch mismatch".to_string());
                    }
                    self.handle_hello(seq, layers, fds)?;
                }
                Message::Present { epoch, seq, layer } => {
                    if epoch != self.epoch {
                        return Err("present epoch mismatch".to_string());
                    }
                    if self.handle_present(seq, layer, fds)?.is_some() {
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
                } => {
                    if epoch != self.epoch {
                        return Err("present arena epoch mismatch".to_string());
                    }
                    if self
                        .handle_present_arena(seq, layer, offset, len, fds)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                Message::Scene { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("scene epoch mismatch".to_string());
                    }
                    if self.handle_scene(seq, layers, fds)?.is_some() {
                        return Ok(());
                    }
                }
                Message::SceneArena { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("scene arena epoch mismatch".to_string());
                    }
                    if self.handle_scene_arena(seq, layers, fds)?.is_some() {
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
                Message::Shutdown { epoch } => {
                    if epoch == self.epoch {
                        return Ok(());
                    }
                }
                Message::Ready { .. } | Message::Presented { .. } | Message::Error { .. } => {
                    return Err("authority sent worker-only message".to_string());
                }
            }
        }
    }
}

/// Run the presentation worker until shutdown, authority disconnect, or error.
pub fn run_worker(opts: WorkerOptions) -> Result<(), String> {
    let fault = FaultState::new(opts.fault.clone(), opts.fault_marker.clone())?;
    if opts.fault.as_deref() == Some(FAULT_EXIT_START) {
        // Crash-loop fixture: exit before becoming ready.
        return Ok(());
    }
    // SAFETY: both descriptors are open, inherited from the authority for
    // this epoch and this process only; ownership is transferred here once.
    let ipc = unsafe { OwnedFd::from_raw_fd(opts.ipc_fd) };
    let output = File::from(unsafe { OwnedFd::from_raw_fd(opts.output_fd) });
    let output_state = FrameWriterState::new(
        &output,
        crate::core::OUTPUT_WIDTH,
        crate::core::OUTPUT_HEIGHT,
    )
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
        ipc,
        output,
        output_state,
        layers: BTreeMap::new(),
        import_mapped: opts.import_mapped,
        arena,
        composer: FrameComposer::new(),
        recv_buf: Vec::new(),
        send_buf: Vec::new(),
        frame_seq: 0,
        started: Instant::now(),
        fault,
    };
    worker.fault.hit(FaultPoint::BeforeReady, opts.epoch)?;
    worker.send(&Message::Ready { epoch: opts.epoch }, &[])?;
    worker.run_loop()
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
