//! Authority-owned snapshot acquisition (copy/mapped/arena/in-memory).
//! Extracted from the session authority orchestration module (no behavior
//! change).

use super::*;
use crate::core::MAX_AGGREGATE_OUTPUT_SNAPSHOT_BYTES;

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
        _ => SnapshotRejectReason::Other,
    }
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
                if width > class.max_dim() || height > class.max_dim() {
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
                if snap_len > class.max_bytes() {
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
            class,
            width,
            height,
            format,
            damage: Vec::new(),
            sent_epochs: BTreeSet::new(),
        })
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
        let row = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "internal row overflow".to_string())?;
        let storage = if self.config.in_process_presenter {
            let mut pixels = vec![0u8; len];
            for chunk in pixels.as_chunks_mut::<4>().0 {
                chunk.copy_from_slice(&color);
            }
            SnapshotStorage::Memory(pixels)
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
            SnapshotStorage::Arena {
                offset,
                alloc_len,
                len,
            }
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
                "pikes-lock-blank",
                MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
            )
            .map_err(|e| format!("internal snapshot memfd: {e}"))?;
            ftruncate(&fd, len as u64).map_err(|e| format!("internal snapshot truncate: {e}"))?;
            let file = File::from(fd);
            let mut y = 0usize;
            while y < height as usize {
                let rows = chunk_rows.min(height as usize - y);
                let bytes = rows * row;
                let offset = y * row;
                file.write_all_at(&chunk[..bytes], offset as u64)
                    .map_err(|e| format!("internal snapshot write: {e}"))?;
                y += rows;
            }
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
                class: SnapshotClass::Output,
                width,
                height,
                format: PixelFormat::Xrgb8888,
                damage: Vec::new(),
                sent_epochs: BTreeSet::new(),
            },
        );
        self.snapshot_bytes_copied = self.snapshot_bytes_copied.saturating_add(len as u64);
        self.snapshots_created = self.snapshots_created.saturating_add(1);
        Ok((snapshot_id, width, height))
    }
}
