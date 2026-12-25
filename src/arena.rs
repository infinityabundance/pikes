//! Authority-owned snapshot arena (persistent snapshot storage + mapping).
//!
//! The arena is a single anonymous memfd created once at session startup and
//! sized from the aggregate snapshot budget (bounded by `MAX_ARENA_BYTES`). The
//! authority maps it writable once; each worker inherits a descriptor and maps
//! it read-only once. Frames occupy page-aligned slots allocated from the
//! arena's free list and are published to a worker by `(offset, length)` in the
//! IPC message (no per-frame memfd creation, sealing, descriptor transfer or
//! mapping lifecycle).
//!
//! Ownership invariants:
//! - The authority is the only writer.
//! - A slot is immutable from publication until the authority retires it.
//! - Retirement requires every worker epoch that was sent a reference to the
//!   slot either to acknowledge a superseding operation that no longer
//!   references it (current epoch) or to have no live process (superseded
//!   epochs; retired workers of that epoch are quarantined until reaped).
//!   Acknowledging the original publication alone is not sufficient. The
//!   session layer implements this state machine; this module only allocates
//!   and copies.
//! - The arena never grows; allocations are bounded by its capacity and the
//!   free list is deterministic and coalescing.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;

use rustix::fs::{
    fcntl_add_seals, fcntl_get_seals, ftruncate, memfd_create, MemfdFlags, SealFlags,
};
use rustix::mm::{mmap, munmap, MapFlags, ProtFlags};

pub const ARENA_PAGE: usize = 4096;
pub const MAX_ARENA_BYTES: usize = crate::core::MAX_ARENA_BYTES;

/// Deterministic first-fit free-list allocator over a fixed byte range.
#[derive(Debug)]
pub struct SlotAllocator {
    capacity: usize,
    free: BTreeMap<usize, usize>,
    /// Bounded page bitmap recording whether a page was ever allocated. Used
    /// only for the `reuses` diagnostic counter; allocation order and lifetime
    /// are unchanged.
    ever_used: Vec<bool>,
    reuses: u64,
}

impl SlotAllocator {
    pub fn new(capacity: usize) -> Self {
        let mut free = BTreeMap::new();
        if capacity > 0 {
            free.insert(0, capacity);
        }
        Self {
            capacity,
            free,
            ever_used: vec![false; capacity.div_ceil(ARENA_PAGE)],
            reuses: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn free_bytes(&self) -> usize {
        self.free.values().sum()
    }

    pub fn free_blocks(&self) -> usize {
        self.free.len()
    }

    /// Allocations that recycled at least one previously used page.
    pub fn reuses(&self) -> u64 {
        self.reuses
    }

    /// Allocate a page-aligned slot of at least `len` bytes. Returns
    /// `(offset, allocated_len)` or `None` when no free extent fits.
    pub fn alloc(&mut self, len: usize) -> Option<(usize, usize)> {
        if len == 0 {
            return None;
        }
        let need = len.div_ceil(ARENA_PAGE).checked_mul(ARENA_PAGE)?;
        if need == 0 || need > self.capacity {
            return None;
        }
        let (offset, avail) = self
            .free
            .iter()
            .find(|(_, avail)| **avail >= need)
            .map(|(&offset, &avail)| (offset, avail))?;
        self.free.remove(&offset);
        if avail > need {
            self.free.insert(offset + need, avail - need);
        }
        let start_page = offset / ARENA_PAGE;
        let pages = need / ARENA_PAGE;
        if let Some(slice) = self
            .ever_used
            .get_mut(start_page..start_page.saturating_add(pages))
        {
            if slice.iter().any(|used| *used) {
                self.reuses = self.reuses.saturating_add(1);
            }
            slice.fill(true);
        }
        Some((offset, need))
    }

    /// Return a slot obtained from [`SlotAllocator::alloc`], coalescing with
    /// adjacent free extents. Out-of-range requests are clamped/ignored.
    pub fn free(&mut self, offset: usize, len: usize) {
        if len == 0 || self.capacity == 0 || offset >= self.capacity {
            return;
        }
        let mut start = offset;
        let mut end = offset.saturating_add(len).min(self.capacity);
        if let Some((&poff, &plen)) = self.free.range(..offset).next_back() {
            if poff.checked_add(plen) == Some(start) {
                start = poff;
                self.free.remove(&poff);
            }
        }
        if let Some((&noff, &nlen)) = self.free.range(end..).next() {
            if noff == end {
                end = noff.saturating_add(nlen).min(self.capacity);
                self.free.remove(&noff);
            }
        }
        self.free.insert(start, end.saturating_sub(start));
    }
}

/// Arena capacity for a configured aggregate snapshot budget: page-rounded and
/// capped at `MAX_ARENA_BYTES` (never smaller than one page).
pub fn arena_capacity(budget: u64) -> usize {
    let capped = usize::try_from(budget.min(MAX_ARENA_BYTES as u64)).unwrap_or(MAX_ARENA_BYTES);
    let rounded = capped.div_ceil(ARENA_PAGE).saturating_mul(ARENA_PAGE);
    rounded.clamp(ARENA_PAGE, MAX_ARENA_BYTES)
}

/// Copy `height` rows of `row` bytes from an untrusted shared-memory source to
/// a private destination using volatile accesses only. Volatile reads keep the
/// copy valid when a client mutates its SHM mapping concurrently; aligned
/// 8/4-byte volatile word chunks are used when both row pointers are aligned,
/// falling back to byte copies for unaligned rows. No Rust references into
/// client memory are created.
///
/// # Safety
/// `src` must be valid for reads up to `stride * height` bytes for the
/// duration of the call; `dst` must be valid for writes of `row * height`
/// bytes; the two regions must not overlap.
pub(crate) unsafe fn copy_rows_volatile(
    src: *const u8,
    dst: *mut u8,
    stride: usize,
    row: usize,
    height: usize,
) {
    if row == 0 || height == 0 {
        return;
    }
    for y in 0..height {
        let s = src.add(y * stride);
        let d = dst.add(y * row);
        let mut x = 0usize;
        if (s as usize).is_multiple_of(8) && (d as usize).is_multiple_of(8) {
            while x + 8 <= row {
                let v = (s.add(x) as *const u64).read_volatile();
                (d.add(x) as *mut u64).write_volatile(v);
                x += 8;
            }
        } else if (s as usize).is_multiple_of(4) && (d as usize).is_multiple_of(4) {
            while x + 4 <= row {
                let v = (s.add(x) as *const u32).read_volatile();
                (d.add(x) as *mut u32).write_volatile(v);
                x += 4;
            }
        }
        while x < row {
            d.add(x).write_volatile(s.add(x).read_volatile());
            x += 1;
        }
    }
}

/// Authority-side writable mapping and slot allocator for the snapshot arena.
pub struct AuthorityArena {
    file: File,
    ptr: *mut u8,
    len: usize,
    allocator: SlotAllocator,
    allocations: u64,
}

impl AuthorityArena {
    pub fn create(len: usize) -> io::Result<Self> {
        if len == 0 || len > MAX_ARENA_BYTES || !len.is_multiple_of(ARENA_PAGE) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid arena length",
            ));
        }
        let fd = memfd_create(
            "pikes-snapshot-arena",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )
        .map_err(io::Error::from)?;
        ftruncate(&fd, len as u64).map_err(io::Error::from)?;
        // Size is fixed. F_SEAL_WRITE is intentionally not applied: slot memory
        // is reused, and immutability of published slots is enforced by the
        // session layer's explicit slot retirement state machine.
        fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW).map_err(io::Error::from)?;
        // SAFETY: fresh memfd of exactly `len` bytes; the mapping is owned by
        // `Self` and unmapped once in Drop; the raw pointer never escapes
        // except through checked copy methods on `&self`.
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::SHARED,
                &fd,
                0,
            )
        }
        .map_err(io::Error::from)?
        .cast::<u8>();
        Ok(Self {
            file: File::from(fd),
            ptr,
            len,
            allocator: SlotAllocator::new(len),
            allocations: 0,
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn file(&self) -> &File {
        &self.file
    }

    pub fn alloc_slot(&mut self, logical_len: usize) -> Option<(usize, usize)> {
        let slot = self.allocator.alloc(logical_len)?;
        self.allocations = self.allocations.saturating_add(1);
        Some(slot)
    }

    pub fn free_slot(&mut self, offset: usize, alloc_len: usize) {
        self.allocator.free(offset, alloc_len);
    }

    pub fn free_bytes(&self) -> usize {
        self.allocator.free_bytes()
    }

    pub fn allocations(&self) -> u64 {
        self.allocations
    }

    pub fn reuses(&self) -> u64 {
        self.allocator.reuses()
    }

    /// Copy `height` rows of `row` bytes from an untrusted client SHM source
    /// directly into the slot at `slot_offset` using volatile accesses.
    ///
    /// # Safety
    /// `src` must be valid for reads up to
    /// `src_offset + stride * height` bytes for the duration of the call (the
    /// caller upholds the Smithay SHM buffer access contract). Destination
    /// bounds are validated here; the caller guarantees the slot is allocated
    /// and not published while being written.
    pub unsafe fn copy_rows_volatile(
        &self,
        slot_offset: usize,
        src: *const u8,
        src_offset: usize,
        stride: usize,
        row: usize,
        height: usize,
    ) -> Result<(), &'static str> {
        let need = row.checked_mul(height).ok_or("arena copy overflow")?;
        let end = slot_offset.checked_add(need).ok_or("arena slot overflow")?;
        if end > self.len {
            return Err("arena slot exceeds arena");
        }
        if row == 0 || height == 0 {
            return Ok(());
        }
        // SAFETY: `src` validity for `src_offset + stride * height` bytes is
        // the caller contract; source is read with volatile accesses because a
        // client may mutate its mapping concurrently; `self.ptr` is the
        // authority's exclusive writable mapping, destination rows start at an
        // allocated slot and fit within `self.len` (checked above), and the
        // slot is not published while being written (session ownership state).
        unsafe {
            copy_rows_volatile(
                src.add(src_offset),
                self.ptr.add(slot_offset),
                stride,
                row,
                height,
            );
        }
        Ok(())
    }
}

impl Drop for AuthorityArena {
    fn drop(&mut self) {
        // SAFETY: ptr/len came from mmap in create and are unmapped exactly once.
        let _ = unsafe { munmap(self.ptr.cast(), self.len) };
    }
}

/// Worker-side read-only mapping of the authority's snapshot arena.
pub struct WorkerArenaMap {
    ptr: *const u8,
    len: usize,
}

impl WorkerArenaMap {
    pub fn map(file: File) -> Result<Self, String> {
        let required = SealFlags::SHRINK | SealFlags::GROW;
        let seals = fcntl_get_seals(&file).map_err(|e| format!("arena seals: {e}"))?;
        if !seals.contains(required) {
            return Err("arena is not size-sealed".to_string());
        }
        let len = usize::try_from(
            file.metadata()
                .map_err(|e| format!("arena metadata: {e}"))?
                .len(),
        )
        .map_err(|_| "arena too large".to_string())?;
        if len == 0 || len > MAX_ARENA_BYTES || !len.is_multiple_of(ARENA_PAGE) {
            return Err("invalid arena length".to_string());
        }
        // SAFETY: the mapping is read-only, shared, exactly `len` bytes of the
        // size-sealed arena file, owned by Self and unmapped once in Drop.
        let ptr = unsafe {
            mmap(
                std::ptr::null_mut(),
                len,
                ProtFlags::READ,
                MapFlags::SHARED,
                &file,
                0,
            )
        }
        .map_err(|e| format!("arena mmap: {e}"))?
        .cast::<u8>() as *const u8;
        Ok(Self { ptr, len })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Borrow a published slot slice; returns `None` for out-of-bounds or
    /// empty requests.
    ///
    /// The returned reference is valid while the mapping exists (worker
    /// lifetime). The authority slot-ownership contract guarantees that a
    /// published slot is not written until every worker epoch that could read
    /// it has acknowledged a superseding operation that no longer references
    /// the slot, or that epoch's worker process has been retired and reaped,
    /// so no concurrent mutation of the returned bytes can occur.
    pub fn slice(&self, offset: usize, len: usize) -> Option<&[u8]> {
        let end = offset.checked_add(len)?;
        if len == 0 || end > self.len {
            return None;
        }
        // SAFETY: bounds checked; mapping is valid for Self's lifetime and the
        // authority ownership contract above rules out concurrent writes to a
        // published slot.
        Some(unsafe { std::slice::from_raw_parts(self.ptr.add(offset), len) })
    }
}

impl Drop for WorkerArenaMap {
    fn drop(&mut self) {
        // SAFETY: ptr/len came from mmap in map and are unmapped exactly once.
        let _ = unsafe { munmap(self.ptr.cast_mut().cast(), self.len) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocator_rounds_aligns_coalesces_and_exhausts() {
        let mut alloc = SlotAllocator::new(ARENA_PAGE * 4);
        assert_eq!(alloc.free_bytes(), ARENA_PAGE * 4);
        // Small requests occupy a full page; first-fit splits the remainder.
        assert_eq!(alloc.alloc(1), Some((0, ARENA_PAGE)));
        assert_eq!(
            alloc.alloc(ARENA_PAGE + 1),
            Some((ARENA_PAGE, ARENA_PAGE * 2))
        );
        assert_eq!(alloc.free_bytes(), ARENA_PAGE);
        assert_eq!(alloc.alloc(ARENA_PAGE * 2), None);
        // Zero and oversize requests are rejected.
        assert_eq!(alloc.alloc(0), None);
        assert_eq!(alloc.alloc(ARENA_PAGE * 10), None);
        // Release middle and end: coalescing recombines the tail.
        alloc.free(ARENA_PAGE, ARENA_PAGE * 2);
        assert_eq!(alloc.free_bytes(), ARENA_PAGE * 3);
        let (off, len) = alloc.alloc(ARENA_PAGE * 2).expect("refit");
        assert_eq!((off, len), (ARENA_PAGE, ARENA_PAGE * 2));
        // Free everything in arbitrary order and coalesce to one block.
        alloc.free(0, ARENA_PAGE);
        alloc.free(ARENA_PAGE, ARENA_PAGE * 2);
        assert_eq!(alloc.free_bytes(), ARENA_PAGE * 4);
        let (off, len) = alloc.alloc(ARENA_PAGE * 3).expect("coalesced");
        assert_eq!((off, len), (0, ARENA_PAGE * 3));
        // Double-free style out-of-range requests are ignored.
        alloc.free(ARENA_PAGE * 10, ARENA_PAGE);
        assert_eq!(alloc.free_blocks(), 1);
    }

    #[test]
    fn capacity_is_page_rounded_and_capped() {
        assert_eq!(arena_capacity(0), ARENA_PAGE);
        assert_eq!(arena_capacity(1), ARENA_PAGE);
        assert_eq!(arena_capacity(160_000), 163_840);
        assert_eq!(arena_capacity(MAX_ARENA_BYTES as u64), MAX_ARENA_BYTES);
        assert_eq!(arena_capacity(u64::MAX), MAX_ARENA_BYTES);
    }

    #[test]
    fn authority_copy_and_worker_read_only_slice_roundtrip() {
        let len = ARENA_PAGE * 2;
        let mut arena = AuthorityArena::create(len).expect("create arena");
        let (offset, alloc_len) = arena.alloc_slot(32).expect("slot");
        assert_eq!(offset, 0);
        assert_eq!(alloc_len, ARENA_PAGE);
        assert_eq!(arena.allocations(), 1);

        // Two rows of 8 bytes with stride 16 in a packed source layout.
        let mut src = [0u8; 16 * 2];
        for y in 0..2usize {
            for x in 0..8usize {
                src[y * 16 + x] = (y * 100 + x) as u8;
            }
        }
        // SAFETY: src lives for the call and is large enough for
        // src_offset(0) + stride(16) * height(2) bytes.
        unsafe {
            arena
                .copy_rows_volatile(offset, src.as_ptr(), 0, 16, 8, 2)
                .expect("copy rows");
        }

        let file = arena.file().try_clone().expect("clone arena fd");
        let map = WorkerArenaMap::map(file).expect("worker map");
        assert_eq!(map.len(), len);
        let slice = map.slice(offset, 16).expect("slice");
        assert_eq!(&slice[0..8], &src[0..8]);
        assert_eq!(&slice[8..16], &src[16..24]);
        // Out-of-bounds and zero-length slices are rejected.
        assert!(map.slice(len - 1, 2).is_none());
        assert!(map.slice(0, 0).is_none());
        assert!(map.slice(usize::MAX, 1).is_none());

        drop(map);
        arena.free_slot(offset, alloc_len);
        assert_eq!(arena.free_bytes(), len);
    }

    #[test]
    fn word_volatile_row_copy_matches_byte_copy_for_aligned_and_unaligned_rows() {
        // Aligned, 4-byte-only and odd byte offsets/strides must all copy
        // exactly the packed rows of `row` bytes.
        let src: Vec<u8> = (0..4096u32)
            .map(|i| (i.wrapping_mul(37) ^ 0x5A) as u8)
            .collect();
        for (offset, stride, row, height) in [
            (0usize, 640usize, 640usize, 3usize),
            (0, 644, 644, 2),
            (4, 644, 640, 2),
            (1, 641, 640, 2),
            (3, 647, 13, 2),
            (0, 12, 12, 1),
            (2, 15, 9, 3),
        ] {
            let mut dst = vec![0u8; row * height];
            unsafe {
                copy_rows_volatile(
                    src.as_ptr().add(offset),
                    dst.as_mut_ptr(),
                    stride,
                    row,
                    height,
                );
            }
            let mut expected = vec![0u8; row * height];
            for y in 0..height {
                expected[y * row..(y + 1) * row]
                    .copy_from_slice(&src[offset + y * stride..offset + y * stride + row]);
            }
            assert_eq!(
                dst, expected,
                "case offset={offset} stride={stride} row={row} height={height}"
            );
        }
    }

    #[test]
    fn worker_map_rejects_arena_without_size_seals() {
        let fd = memfd_create(
            "pikes-arena-unsealed",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )
        .expect("memfd");
        ftruncate(&fd, ARENA_PAGE as u64).expect("truncate");
        let err = WorkerArenaMap::map(File::from(fd))
            .err()
            .expect("must reject");
        assert!(err.contains("size-sealed"), "unexpected error: {err}");
    }
}
