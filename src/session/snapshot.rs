//! Authority-owned snapshot acquisition (copy/mapped/arena/in-memory).
//! Extracted from the session authority orchestration module (no behavior
//! change).

use super::*;
use crate::core::MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES;
use crate::RetainCompact;
use smithay::wayland::shm::with_buffer_contents;
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;

pub enum SnapshotStorage {
    Sealed(File),
    /// Authority-owned mutable client snapshot master used with the copy
    /// transport. Never sealed; rewritten in place only under the strict
    /// no-reader gate and otherwise replaced by a fresh snapshot.
    Mutable(File),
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
    pub class: SnapshotClass,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    /// Bounded surface-local client damage validated against this snapshot's
    /// dimensions. Empty means no precise content damage is available (the
    /// worker conservatively falls back to the full layer rectangle).
    pub damage: Vec<IpcRect>,
    /// Immutable compact descriptor of the latest incremental damage rows
    /// (concatenated in `damage` rect order). Delivered instead of the mutable
    /// master so an incremental Present never reads the master file.
    pub present_patch: Option<File>,
    /// Every worker epoch to which a message reading this snapshot's backing
    /// storage was delivered (the mutable master on copy transport, the sealed
    /// file on mapped transport, or the arena slot). Pinned at enqueue time
    /// for queued messages so backpressure cannot release the slot underneath a
    /// queued message. Arena retirement requires each such epoch either to have
    /// acknowledged a superseding operation that no longer references the slot
    /// (current epoch) or to have been conclusively reaped (superseded epoch).
    /// Conclusively reaped epochs are pruned so persistent snapshots stay
    /// bounded across worker recovery. Acknowledging the original publication
    /// alone is not sufficient: the worker may still retain the slot in a
    /// composed layer map. Copy/mapped transports use the same epochs to scope
    /// in-place rewrite blocking to snapshots delivered to a quarantined
    /// retired worker.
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
            SnapshotStorage::Sealed(file) | SnapshotStorage::Mutable(file) => Some(file),
            SnapshotStorage::Memory(_) | SnapshotStorage::Arena { .. } => None,
        }
    }

    pub fn memory(&self) -> Option<&[u8]> {
        match &self.storage {
            SnapshotStorage::Memory(pixels) => Some(pixels.as_slice()),
            SnapshotStorage::Sealed(_)
            | SnapshotStorage::Mutable(_)
            | SnapshotStorage::Arena { .. } => None,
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
            SnapshotStorage::Sealed(_)
            | SnapshotStorage::Mutable(_)
            | SnapshotStorage::Memory(_) => None,
        }
    }
}

/// Staged damage-only pixel patch for an in-place mutable snapshot update.
/// Applied only when the owning commit is accepted; discarded on rejection.
pub(super) struct SnapshotPatch {
    pub(super) width: u32,
    pub(super) rects: Vec<IpcRect>,
    pub(super) pixels: Vec<u8>,
}

/// Create an unsealed memfd containing `bytes`. Used for mutable master
/// snapshots and the immutable compact present patch descriptor.
fn memfd_file(name: &str, bytes: &[u8]) -> Result<File, String> {
    let fd = memfd_create(name, MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)
        .map_err(|e| format!("{name} memfd: {e}"))?;
    ftruncate(&fd, bytes.len() as u64).map_err(|e| format!("{name} truncate: {e}"))?;
    let file = File::from(fd);
    file.write_all_at(bytes, 0)
        .map_err(|e| format!("{name} write: {e}"))?;
    Ok(file)
}

type DamageCopy = Option<(Vec<IpcRect>, Vec<u8>)>;

/// True when a queued descriptor-transport authority-to-worker message names
/// `snapshot` and may still read its mutable backing file once transmitted.
fn message_references_snapshot(message: &Message, snapshot: SnapshotId) -> bool {
    match message {
        Message::Present { layer, .. } => layer.snapshot == snapshot,
        Message::Hello { layers, .. }
        | Message::Scene { layers, .. }
        | Message::Capture { layers, .. } => layers.iter().any(|l| l.snapshot == snapshot),
        _ => false,
    }
}

struct ShmLayout {
    width: u32,
    height: u32,
    row: usize,
    stride: usize,
    offset: usize,
    format: PixelFormat,
}

fn inspect_shm(
    data: smithay::wayland::shm::BufferData,
    len: usize,
    class: crate::core::SnapshotClass,
) -> Result<ShmLayout, &'static str> {
    let format = match data.format {
        wl_shm::Format::Argb8888 => PixelFormat::Argb8888,
        wl_shm::Format::Xrgb8888 => PixelFormat::Xrgb8888,
        _ => return Err("unsupported format"),
    };
    reject_if(data.width <= 0 || data.height <= 0, "nonpositive dimension")?;
    let width = data.width as u32;
    let height = data.height as u32;
    if width > class.max_dim() || height > class.max_dim() {
        return Err("dimension over limit");
    }
    let row = width.checked_mul(4).ok_or("row overflow")?;
    let stride = u32::try_from(data.stride).map_err(|_| "negative stride")?;
    reject_if(stride < row, "stride smaller than row")?;
    let offset = usize::try_from(data.offset).map_err(|_| "negative offset")?;
    let total = (stride as usize)
        .checked_mul(height as usize)
        .ok_or("size overflow")?;
    let end = offset.checked_add(total).ok_or("offset overflow")?;
    reject_if(end > len, "buffer exceeds pool")?;
    let snap_len = (row as usize)
        .checked_mul(height as usize)
        .ok_or("snapshot overflow")?;
    reject_if(snap_len > class.max_bytes(), "snapshot over limit")?;
    Ok(ShmLayout {
        width,
        height,
        row: row as usize,
        stride: stride as usize,
        offset,
        format,
    })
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

pub(super) fn snapshot_reject_reason(reason: &str) -> SnapshotRejectReason {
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
        "solid snapshot over limit" => SnapshotRejectReason::OverLimit,
        other if other.starts_with("solid snapshot ") => SnapshotRejectReason::OutputIo,
        _ => SnapshotRejectReason::Other,
    }
}

/// Committed buffer dimensions for SHM and `wp_single_pixel_buffer_manager_v1`
/// (always 1x1) buffers. Other buffer types return `None`.
pub(super) fn buffer_size(buffer: &wl_buffer::WlBuffer) -> Option<(u32, u32)> {
    if get_single_pixel_buffer(buffer).is_ok() {
        return Some((1, 1));
    }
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

impl SessionState {
    pub(super) fn create_snapshot(
        &mut self,
        buffer: &wl_buffer::WlBuffer,
        class: crate::core::SnapshotClass,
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
        if let Some([r, g, b, a]) = get_single_pixel_buffer(buffer)
            .ok()
            .map(|pixel| pixel.rgba8888())
        {
            let Some(len) = class.limit_for(1, 1) else {
                return Err("solid snapshot over limit".to_string());
            };
            if live_bytes.saturating_add(len as u64) > budget_bytes {
                return Err("aggregate snapshot budget exceeded".to_string());
            }
            let format = if a == u8::MAX {
                PixelFormat::Xrgb8888
            } else {
                PixelFormat::Argb8888
            };
            let storage = self.solid_storage(1, 1, len, [b, g, r, a])?;
            self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(len as u64);
            self.snapshots_created = self.snapshots_created.saturating_add(1);
            self.snapshot_full_copies = self.snapshot_full_copies.saturating_add(1);
            return Ok(SnapshotEntry {
                storage,
                class,
                width: 1,
                height: 1,
                format,
                damage: Vec::new(),
                present_patch: None,
                sent_epochs: BTreeSet::new(),
            });
        }
        let snapshots_in_memory = self.config.in_process_presenter;
        let transport = self.config.snapshot_transport;
        let copied = with_buffer_contents(
            buffer,
            |ptr, len, data| -> Result<(CopiedSnapshot, u32, u32, PixelFormat), &'static str> {
                let layout = inspect_shm(data, len, class)?;
                let (width, height) = (layout.width, layout.height);
                let (row, stride, offset, format) =
                    (layout.row, layout.stride, layout.offset, layout.format);
                let snap_len = row * height as usize;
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
                            stride,
                            row,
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
                            stride,
                            row,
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
                        stride,
                        row,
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
                            stride,
                            row,
                            height as usize,
                        );
                    }
                    CopiedSnapshot::Copy(snap)
                };
                Ok((copied, width, height, format))
            },
        );
        let (copied, width, height, format) = copied
            .map_err(|e| format!("shm access: {e}"))?
            .map_err(|reason| reason.to_string())?;
        let storage = match copied {
            CopiedSnapshot::Memory(pixels) => SnapshotStorage::Memory(pixels),
            CopiedSnapshot::Mapped(file) => SnapshotStorage::Sealed(file),
            CopiedSnapshot::Copy(pixels) => {
                let file = memfd_file("snapshot", &pixels)?;
                if class == crate::core::SnapshotClass::Client {
                    // Ordinary client snapshots remain authority-owned and
                    // mutable for damage-proportional in-place update under the
                    // strict reader gate (never sealed).
                    SnapshotStorage::Mutable(file)
                } else {
                    fcntl_add_seals(
                        &file,
                        SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
                    )
                    .map_err(|e| format!("snapshot seal: {e}"))?;
                    SnapshotStorage::Sealed(file)
                }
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
        let byte_len = u64::from(width) * u64::from(height) * 4;
        self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(byte_len);
        self.snapshots_created = self.snapshots_created.saturating_add(1);
        self.snapshot_full_copies = self.snapshot_full_copies.saturating_add(1);
        Ok(SnapshotEntry {
            storage,
            class,
            width,
            height,
            format,
            damage: Vec::new(),
            present_patch: None,
            sent_epochs: BTreeSet::new(),
        })
    }

    /// True when a currently quarantined/retired worker epoch was delivered a
    /// message that read `id`'s backing storage, so rewriting `id` in place
    /// could race a surviving reader. A missing snapshot has no backing
    /// storage to rewrite; the caller verifies entry presence right after this
    /// gate.
    fn snapshot_sent_to_retired_worker(&self, id: SnapshotId) -> bool {
        let Some(entry) = self.snapshots.get(&id) else {
            return false;
        };
        self.worker
            .retired
            .iter()
            .any(|record| entry.sent_epochs.contains(&record.epoch))
    }

    /// True only when `id` may be rewritten in place: default copy transport,
    /// no live retired/quarantined worker that was delivered `id`'s backing
    /// storage, no queued message referencing `id`, no pending
    /// capture/screencopy referencing `id` (captures pin only the ids they
    /// sent), no pending target, lock Unlocked, no non-present reader of `id`,
    /// and every in-flight Present of `id` carried the compact patch descriptor
    /// (so it does not read the mutable master).
    fn snapshot_rewrite_allowed(&self, key: SurfaceKey, id: SnapshotId) -> bool {
        let blocks = |p: &PendingMap| p.key == key || p.layer.snapshot == id;
        (self.config.snapshot_transport == SnapshotTransport::Copy
            && !self.config.in_process_presenter)
            && (!self.snapshot_sent_to_retired_worker(id)
                && self
                    .worker_outbound
                    .iter()
                    .all(|q| !message_references_snapshot(&q.message, id)))
            && (self
                .capture_pending
                .values()
                .all(|p| !p.snapshots.contains(&id))
                && self
                    .screencopy
                    .pending
                    .values()
                    .all(|p| !p.snapshots.contains(&id))
                && self.pending_target.is_none())
            && (self.lock_phase == SessionLockPhase::Unlocked
                && !self.pending_maps.iter().any(blocks))
            && self.core.phase == WorkerPhase::Running
            && self
                .core
                .snapshot_rewrite_readers_clear_with(id, &|seq, snap| {
                    snap != id || self.present_reads.contains(&(seq, id, true))
                })
    }

    /// Record an incremental client snapshot update or allocate a fresh full
    /// snapshot. Incremental patches are staged and only written to the
    /// retained mutable snapshot when the owning commit is accepted.
    pub(super) fn commit_client_snapshot(
        &mut self,
        key: SurfaceKey,
        buffer: &wl_buffer::WlBuffer,
        damage: &CommittedDamage,
        live_bytes: u64,
        budget_bytes: u64,
    ) -> Result<(SnapshotId, u32, u32, PixelFormat), String> {
        let target = if get_single_pixel_buffer(buffer).is_err() {
            // A single-pixel buffer is immutable per protocol and carries no
            // SHM mapping; skip the incremental master path and create a fresh
            // 4-byte snapshot (dropping any retained SHM mutable master).
            self.mutable_snapshots
                .iter()
                .find(|(surface, _)| *surface == key)
                .and_then(|&(_, id)| {
                    if !self.snapshot_rewrite_allowed(key, id) {
                        return None;
                    }
                    let entry = self.snapshots.get(&id)?;
                    if self
                        .snapshot_patches
                        .iter()
                        .any(|(patched, _)| *patched == id)
                        || self.core.scene.get(&key).map(|layer| layer.snapshot) != Some(id)
                        || (self.config.wm_enabled && !self.wm.contains(key))
                        || entry.class != crate::core::SnapshotClass::Client
                        || !matches!(&entry.storage, SnapshotStorage::Mutable(_))
                    {
                        return None;
                    }
                    Some((id, entry.width, entry.height, entry.format))
                })
        } else {
            None
        };
        if let Some((id, width, height, format)) = target {
            let copied = with_buffer_contents(
                buffer,
                |ptr, len, data| -> Result<DamageCopy, &'static str> {
                    let layout = inspect_shm(data, len, crate::core::SnapshotClass::Client)?;
                    if (layout.width, layout.height, layout.format) != (width, height, format) {
                        return Ok(None);
                    }
                    let rects = damage.normalize(width, height);
                    if !crate::core::partial_surface_damage(&rects, width, height) {
                        return Ok(None);
                    }
                    let mut pixels = Vec::new();
                    for rect in &rects {
                        let seg = rect.width as usize * 4;
                        for dy in 0..rect.height as usize {
                            let y = rect.y as usize + dy;
                            let src_offset =
                                layout.offset + y * layout.stride + rect.x as usize * 4;
                            let start = pixels.len();
                            pixels.resize(start + seg, 0);
                            // SAFETY: inspect_shm validated buffer bounds and the
                            // normalized damage rect is inside the surface; the
                            // destination is a distinct Vec slice; volatile copy
                            // tolerates concurrent client mutation.
                            unsafe {
                                copy_rows_volatile(
                                    ptr,
                                    pixels[start..].as_mut_ptr(),
                                    src_offset,
                                    0,
                                    seg,
                                    1,
                                );
                            }
                        }
                    }
                    Ok(Some((rects, pixels)))
                },
            )
            .map_err(|e| format!("shm access: {e}"))?
            .map_err(|reason| reason.to_string())?;
            if let Some((rects, pixels)) = copied {
                let bytes = pixels.len() as u64;
                self.snapshot_patches.push((
                    id,
                    SnapshotPatch {
                        width,
                        rects,
                        pixels,
                    },
                ));
                self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(bytes);
                return Ok((id, width, height, format));
            }
        }
        let mut entry = self.create_snapshot(
            buffer,
            crate::core::SnapshotClass::Client,
            live_bytes,
            budget_bytes,
        )?;
        let snapshot_id = SnapshotId(self.next_snapshot_id);
        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
        let (width, height, format) = (entry.width, entry.height, entry.format);
        entry.damage = damage.normalize(width, height);
        let mutable = matches!(&entry.storage, SnapshotStorage::Mutable(_));
        self.snapshots.insert(snapshot_id, entry);
        self.mutable_snapshots
            .retain_compact(|(surface, _)| *surface != key);
        if mutable {
            self.mutable_snapshots.push((key, snapshot_id));
        }
        Ok((snapshot_id, width, height, format))
    }

    /// Write accepted incremental patches into their retained snapshot files and
    /// publish the new per-snapshot damage. Called before effects dispatch so a
    /// rejected commit never mutates retained pixels or damage metadata.
    pub(super) fn flush_snapshot_patches(&mut self) {
        if self.snapshot_patches.is_empty() {
            return;
        }
        let patches = std::mem::take(&mut self.snapshot_patches);
        for (id, patch) in patches {
            let write = (|| -> Result<(), String> {
                let entry = self.snapshots.get(&id).ok_or("missing snapshot")?;
                let SnapshotStorage::Mutable(file) = &entry.storage else {
                    return Err("snapshot patch target is not mutable".to_string());
                };
                let row = patch.width as usize * 4;
                let mut pos = 0usize;
                for rect in &patch.rects {
                    let len = rect.width as usize * 4;
                    for dy in 0..rect.height as usize {
                        let off = (rect.y as usize + dy) * row + rect.x as usize * 4;
                        file.write_all_at(&patch.pixels[pos..pos + len], off as u64)
                            .map_err(|e| format!("snapshot patch write: {e}"))?;
                        pos += len;
                    }
                }
                Ok(())
            })();
            match write {
                Ok(()) => {
                    if let Some(entry) = self.snapshots.get_mut(&id) {
                        entry.damage = patch.rects;
                        entry.present_patch = memfd_file("pikes-present-patch", &patch.pixels).ok();
                    }
                    self.snapshot_incremental_updates =
                        self.snapshot_incremental_updates.saturating_add(1);
                }
                Err(error) => self.set_last_error(error),
            }
        }
    }

    pub(super) fn create_internal_solid_snapshot(
        &mut self,
        width: u32,
        height: u32,
        color: [u8; 4],
    ) -> Result<(SnapshotId, u32, u32), String> {
        let Some(len) = SnapshotClass::Output.limit_for(width, height) else {
            return Err("internal snapshot over limit".to_string());
        };
        let live_output_bytes = self.live_snapshot_bytes_for(SnapshotClass::Output);
        if live_output_bytes.saturating_add(len as u64) > MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES {
            return Err("internal snapshot budget exceeded".to_string());
        }
        let storage = self.solid_storage(width, height, len, color)?;
        let snapshot_id = SnapshotId(self.next_snapshot_id);
        self.next_snapshot_id = self.next_snapshot_id.saturating_add(1);
        self.snapshots.insert(
            snapshot_id,
            SnapshotEntry {
                storage,
                class: SnapshotClass::Output,
                width,
                height,
                format: PixelFormat::Xrgb8888,
                damage: Vec::new(),
                present_patch: None,
                sent_epochs: BTreeSet::new(),
            },
        );
        self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(len as u64);
        self.snapshots_created = self.snapshots_created.saturating_add(1);
        self.snapshot_full_copies = self.snapshot_full_copies.saturating_add(1);
        Ok((snapshot_id, width, height))
    }

    /// Build authority storage for a solid-color snapshot (`width * height`
    /// pixels, `len = width * height * 4`). Streaming transports write bounded
    /// chunks instead of materializing a full-size temporary.
    fn solid_storage(
        &mut self,
        width: u32,
        height: u32,
        len: usize,
        color: [u8; 4],
    ) -> Result<SnapshotStorage, String> {
        let row = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "internal row overflow".to_string())?;
        if self.config.in_process_presenter {
            let mut pixels = vec![0u8; len];
            for chunk in pixels.as_chunks_mut::<4>().0 {
                chunk.copy_from_slice(&color);
            }
            Ok(SnapshotStorage::Memory(pixels))
        } else if self.config.snapshot_transport == SnapshotTransport::Arena {
            let mut row_pixels = vec![0u8; row];
            for chunk in row_pixels.as_chunks_mut::<4>().0 {
                chunk.copy_from_slice(&color);
            }
            let Some(arena) = self.arena.as_mut() else {
                return Err("snapshot arena missing".to_string());
            };
            let Some((offset, alloc_len)) = arena.alloc_slot(len) else {
                return Err("snapshot arena exhausted".to_string());
            };
            // SAFETY: `row_pixels` is a distinct allocation valid for one row;
            // stride 0 repeats that row for every destination row; the
            // destination arena slot was just allocated and is not published
            // while being written.
            if let Err(reason) = unsafe {
                arena.copy_rows_volatile(offset, row_pixels.as_ptr(), 0, 0, row, height as usize)
            } {
                arena.free_slot(offset, alloc_len);
                return Err(reason.to_string());
            }
            Ok(SnapshotStorage::Arena {
                offset,
                alloc_len,
                len,
            })
        } else {
            // Stream a bounded chunk (<= ~1 MiB) instead of materializing the
            // full output frame in an authority temporary Vec.
            const MAX_CHUNK_BYTES: usize = 1024 * 1024;
            let chunk_rows = (MAX_CHUNK_BYTES / row.max(1)).max(1).min(height as usize);
            let chunk_len = row
                .checked_mul(chunk_rows)
                .ok_or_else(|| "internal chunk overflow".to_string())?;
            let mut chunk = vec![0u8; chunk_len];
            for pixel in chunk.as_chunks_mut::<4>().0 {
                pixel.copy_from_slice(&color);
            }
            let fd = memfd_create(
                "pikes-solid-snapshot",
                MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
            )
            .map_err(|e| format!("solid snapshot memfd: {e}"))?;
            ftruncate(&fd, len as u64).map_err(|e| format!("solid snapshot truncate: {e}"))?;
            let file = File::from(fd);
            let mut y = 0usize;
            while y < height as usize {
                let rows = chunk_rows.min(height as usize - y);
                let bytes = rows * row;
                let offset = y * row;
                file.write_all_at(&chunk[..bytes], offset as u64)
                    .map_err(|e| format!("solid snapshot write: {e}"))?;
                y += rows;
            }
            fcntl_add_seals(
                &file,
                SealFlags::SHRINK | SealFlags::GROW | SealFlags::WRITE | SealFlags::SEAL,
            )
            .map_err(|e| format!("solid snapshot seal: {e}"))?;
            Ok(SnapshotStorage::Sealed(file))
        }
    }
}
