//! Authority-owned snapshot acquisition (copy/mapped/arena/in-memory).
//! Extracted from the session authority orchestration module (no behavior
//! change).

use super::*;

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
}
