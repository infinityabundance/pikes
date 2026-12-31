//! Headless software output device format (M0 lab backend).
//!
//! The headless output is a fixed-size file in the private runtime directory
//! shared between the presentation worker (single writer) and independent
//! observers (tests). Publication is double-buffered: two fixed-size pixel
//! slots follow a 64-byte checksummed header. A writer never modifies the slot
//! currently referenced by the published header; it writes the new pixels into
//! the other slot and only then publishes a new header pointing at it. Readers
//! read the header, the indicated slot, and the header again, and accept the
//! frame only when both header reads are checksum-valid and identical (same
//! sequence, epoch, writer pid, geometry and slot). If a writer publishes a
//! new frame between the two header reads, the mismatch is retried; a reader
//! can never observe the next frame's pixels under the previous header.
//!
//! Layout (little endian, version 2):
//!   0..4    magic "PIKO"
//!   4..6    version (2)
//!   6..8    pixel format (1 = XRGB8888)
//!   8..12   width
//!   12..16  height
//!   16..24  worker epoch
//!   24..32  frame sequence (0 = no valid frame for this epoch)
//!   32..36  writer pid
//!   36      active pixel slot (0 or 1)
//!   37..40  reserved (0)
//!   40..48  FNV-1a 64 checksum over the 64-byte header with these 8 bytes zero
//!   48..64  reserved (0)
//!   64..    slot 0 pixels, then slot 1 pixels (each width * height * 4 bytes)

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;

pub const OUTPUT_MAGIC: [u8; 4] = *b"PIKO";
pub const OUTPUT_VERSION: u16 = 2;
pub const OUTPUT_FORMAT_XRGB8888: u16 = 1;
pub const OUTPUT_HEADER_LEN: usize = 64;
pub const OUTPUT_SLOT_COUNT: usize = 2;

const SLOT_OFFSET: usize = 36;
const CHECKSUM_OFFSET: usize = 40;
const CHECKSUM_LEN: usize = 8;
const READ_RETRIES: usize = 64;

fn invalid_input(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputHeader {
    pub version: u16,
    pub format: u16,
    pub width: u32,
    pub height: u32,
    pub epoch: u64,
    pub seq: u64,
    pub pid: u32,
}

impl OutputHeader {
    pub fn invalid(epoch: u64, width: u32, height: u32) -> Self {
        Self {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width,
            height,
            epoch,
            seq: 0,
            pid: 0,
        }
    }

    fn encode_record(&self, slot: u8) -> [u8; OUTPUT_HEADER_LEN] {
        let mut out = [0u8; OUTPUT_HEADER_LEN];
        out[0..4].copy_from_slice(&OUTPUT_MAGIC);
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6..8].copy_from_slice(&self.format.to_le_bytes());
        out[8..12].copy_from_slice(&self.width.to_le_bytes());
        out[12..16].copy_from_slice(&self.height.to_le_bytes());
        out[16..24].copy_from_slice(&self.epoch.to_le_bytes());
        out[24..32].copy_from_slice(&self.seq.to_le_bytes());
        out[32..36].copy_from_slice(&self.pid.to_le_bytes());
        out[SLOT_OFFSET] = slot;
        let sum = record_checksum(&out);
        out[CHECKSUM_OFFSET..CHECKSUM_OFFSET + CHECKSUM_LEN].copy_from_slice(&sum.to_le_bytes());
        out
    }

    fn decode_record(bytes: &[u8]) -> Option<(Self, u8)> {
        if bytes.len() < OUTPUT_HEADER_LEN || bytes[0..4] != OUTPUT_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != OUTPUT_VERSION {
            return None;
        }
        if bytes[37..40] != [0, 0, 0] || bytes[48..64] != [0u8; 16] {
            return None;
        }
        let stored = u64::from_le_bytes(
            bytes[CHECKSUM_OFFSET..CHECKSUM_OFFSET + CHECKSUM_LEN]
                .try_into()
                .ok()?,
        );
        let mut copy = [0u8; OUTPUT_HEADER_LEN];
        copy.copy_from_slice(&bytes[..OUTPUT_HEADER_LEN]);
        copy[CHECKSUM_OFFSET..CHECKSUM_OFFSET + CHECKSUM_LEN].fill(0);
        if record_checksum(&copy) != stored {
            return None;
        }
        let slot = bytes[SLOT_OFFSET];
        if usize::from(slot) >= OUTPUT_SLOT_COUNT {
            return None;
        }
        Some((
            Self {
                version,
                format: u16::from_le_bytes([bytes[6], bytes[7]]),
                width: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
                height: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
                epoch: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
                seq: u64::from_le_bytes(bytes[24..32].try_into().ok()?),
                pid: u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]),
            },
            slot,
        ))
    }

    pub fn pixel_bytes(&self) -> Option<usize> {
        if self.format != OUTPUT_FORMAT_XRGB8888 {
            return None;
        }
        if !crate::core::output_frame_fits(self.width, self.height) {
            return None;
        }
        crate::core::output_frame_bytes(self.width, self.height)
    }
}

fn record_checksum(bytes: &[u8; OUTPUT_HEADER_LEN]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn file_len_for_pixels(pixels: usize) -> Option<usize> {
    let total = pixels
        .checked_mul(OUTPUT_SLOT_COUNT)?
        .checked_add(OUTPUT_HEADER_LEN)?;
    (total <= crate::core::MAX_OUTPUT_FILE_BYTES).then_some(total)
}

fn slot_offset(slot: u8, slot_bytes: usize) -> Option<usize> {
    usize::from(slot)
        .checked_mul(slot_bytes)?
        .checked_add(OUTPUT_HEADER_LEN)
}

fn read_record(file: &File) -> io::Result<Option<(OutputHeader, u8)>> {
    let mut rec = [0u8; OUTPUT_HEADER_LEN];
    let n = file.read_at(&mut rec, 0)?;
    if n != OUTPUT_HEADER_LEN {
        return Ok(None);
    }
    Ok(OutputHeader::decode_record(&rec))
}

/// Create a fresh double-buffered output device file with an invalid header.
pub fn create_output_file(path: &Path, width: u32, height: u32) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    let header = OutputHeader::invalid(0, width, height);
    let pixels = header
        .pixel_bytes()
        .ok_or_else(|| invalid_input("invalid output geometry"))?;
    let total = file_len_for_pixels(pixels).ok_or_else(|| invalid_input("output size overflow"))?;
    file.set_len(total as u64)?;
    file.write_all_at(&header.encode_record(0), 0)?;
    Ok(file)
}

/// Invalidate the current frame for a new epoch. The authority calls this
/// after a worker failure so a stale frame cannot be mistaken for restoration.
pub fn invalidate_output(file: &File, epoch: u64, width: u32, height: u32) -> io::Result<()> {
    let header = OutputHeader::invalid(epoch, width, height);
    file.write_all_at(&header.encode_record(0), 0)
}

fn write_frame_with_hook<F: FnOnce()>(
    file: &File,
    header: &OutputHeader,
    pixels: &[u8],
    between: F,
) -> io::Result<()> {
    if header.seq == 0 {
        return Err(invalid_input(
            "frame sequence 0 is reserved for invalid output",
        ));
    }
    let slot_bytes = header
        .pixel_bytes()
        .ok_or_else(|| invalid_input("invalid output geometry"))?;
    if pixels.len() != slot_bytes {
        return Err(invalid_input("pixel buffer length mismatch"));
    }
    let expected_len =
        file_len_for_pixels(slot_bytes).ok_or_else(|| invalid_input("output size overflow"))?;
    let actual_len = file.metadata()?.len();
    if actual_len < expected_len as u64 {
        return Err(invalid_input("output file shorter than declared geometry"));
    }

    // Select the slot not referenced by the currently published header so the
    // published slot is never modified while a reader may be copying it.
    let new_slot = match read_record(file)? {
        Some((current, slot)) => {
            if current.width != header.width
                || current.height != header.height
                || current.format != header.format
            {
                return Err(invalid_input("frame geometry does not match output file"));
            }
            if slot == 0 {
                1
            } else {
                0
            }
        }
        None => (header.seq & 1) as u8,
    };
    let offset =
        slot_offset(new_slot, slot_bytes).ok_or_else(|| invalid_input("slot offset overflow"))?;
    file.write_all_at(pixels, offset as u64)?;
    between();
    file.write_all_at(&header.encode_record(new_slot), 0)
}

/// Present a complete frame: write pixels into the inactive slot, then publish
/// the checksummed header that makes it visible.
pub fn write_frame(file: &File, header: &OutputHeader, pixels: &[u8]) -> io::Result<()> {
    write_frame_with_hook(file, header, pixels, || {})
}

/// Maximum damage rectangles retained in one bounded damage set. Larger or
/// non-mergeable sets collapse to their conservative bounding rectangle.
pub const MAX_OUTPUT_DAMAGE_RECTS: usize = 8;

/// Half-open rectangle in output coordinates (already within the frame).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl OutputRect {
    fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    fn x1(&self) -> u64 {
        u64::from(self.x) + u64::from(self.width)
    }

    fn y1(&self) -> u64 {
        u64::from(self.y) + u64::from(self.height)
    }

    fn contains(&self, other: &Self) -> bool {
        if other.is_empty() {
            return true;
        }
        !self.is_empty()
            && u64::from(self.x) <= u64::from(other.x)
            && u64::from(self.y) <= u64::from(other.y)
            && self.x1() >= other.x1()
            && self.y1() >= other.y1()
    }

    fn intersects(&self, other: &Self) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        u64::from(self.x) < other.x1()
            && u64::from(other.x) < self.x1()
            && u64::from(self.y) < other.y1()
            && u64::from(other.y) < self.y1()
    }

    fn union_bounding(&self, other: &Self) -> Self {
        let x0 = u64::from(self.x).min(u64::from(other.x));
        let y0 = u64::from(self.y).min(u64::from(other.y));
        let x1 = self.x1().max(other.x1());
        let y1 = self.y1().max(other.y1());
        Self {
            x: u32::try_from(x0).unwrap_or(u32::MAX),
            y: u32::try_from(y0).unwrap_or(u32::MAX),
            width: u32::try_from(x1.saturating_sub(x0)).unwrap_or(u32::MAX),
            height: u32::try_from(y1.saturating_sub(y0)).unwrap_or(u32::MAX),
        }
    }
}

fn clipped_rect(x0: i64, y0: i64, x1: i64, y1: i64, width: u32, height: u32) -> Option<OutputRect> {
    if x1 <= x0 || y1 <= y0 || width == 0 || height == 0 {
        return None;
    }
    let w = i64::from(width);
    let h = i64::from(height);
    let cx0 = x0.max(0).min(w);
    let cy0 = y0.max(0).min(h);
    let cx1 = x1.min(w);
    let cy1 = y1.min(h);
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }
    Some(OutputRect {
        x: u32::try_from(cx0).ok()?,
        y: u32::try_from(cy0).ok()?,
        width: u32::try_from(cx1 - cx0).ok()?,
        height: u32::try_from(cy1 - cy0).ok()?,
    })
}

/// Bounded damage set in output coordinates. Rectangles are clipped to the
/// frame before storage; overlapping rectangles merge and overflow collapses
/// to one conservative bounding rectangle. The writer treats this as an
/// upper-bound hint validated against the declared frame geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputDamage {
    rects: [OutputRect; MAX_OUTPUT_DAMAGE_RECTS],
    len: usize,
}

impl OutputDamage {
    pub const EMPTY: Self = Self {
        rects: [OutputRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        }; MAX_OUTPUT_DAMAGE_RECTS],
        len: 0,
    };

    /// Build a single positive-area rectangle. Coordinates are not yet clipped.
    pub fn single(x: u32, y: u32, width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let mut out = Self::EMPTY;
        out.rects[0] = OutputRect {
            x,
            y,
            width,
            height,
        };
        out.len = 1;
        Some(out)
    }

    /// Build one rectangle from half-open output coordinates clipped to the frame.
    pub fn from_xyxy(x0: i64, y0: i64, x1: i64, y1: i64, width: u32, height: u32) -> Option<Self> {
        let rect = clipped_rect(x0, y0, x1, y1, width, height)?;
        Self::single(rect.x, rect.y, rect.width, rect.height)
    }

    pub fn full(width: u32, height: u32) -> Option<Self> {
        Self::single(0, 0, width, height)
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn rects(&self) -> &[OutputRect] {
        &self.rects[..self.len]
    }

    fn merge_rect(&mut self, rect: OutputRect) {
        if rect.is_empty() {
            return;
        }
        let mut merged = rect;
        loop {
            let mut changed = false;
            let mut i = 0usize;
            while i < self.len {
                if self.rects[i].contains(&merged) {
                    return;
                }
                if self.rects[i].intersects(&merged) {
                    merged = self.rects[i].union_bounding(&merged);
                    self.len -= 1;
                    self.rects[i] = self.rects[self.len];
                    changed = true;
                } else {
                    i += 1;
                }
            }
            if !changed {
                break;
            }
        }
        if self.len < MAX_OUTPUT_DAMAGE_RECTS {
            self.rects[self.len] = merged;
            self.len += 1;
        } else {
            let mut all = merged;
            for rect in &self.rects[..self.len] {
                all = all.union_bounding(rect);
            }
            self.rects[0] = all;
            self.len = 1;
        }
    }

    fn merge(&mut self, other: &OutputDamage) {
        for rect in other.rects() {
            self.merge_rect(*rect);
        }
    }

    fn clipped_to(self, width: u32, height: u32) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let mut out = Self::EMPTY;
        for rect in self.rects() {
            if rect.is_empty() {
                continue;
            }
            let x0 = u64::from(rect.x).min(u64::from(width));
            let y0 = u64::from(rect.y).min(u64::from(height));
            let x1 = (u64::from(rect.x) + u64::from(rect.width)).min(u64::from(width));
            let y1 = (u64::from(rect.y) + u64::from(rect.height)).min(u64::from(height));
            if x1 > x0 && y1 > y0 {
                let clipped = OutputRect {
                    x: u32::try_from(x0).ok()?,
                    y: u32::try_from(y0).ok()?,
                    width: u32::try_from(x1 - x0).ok()?,
                    height: u32::try_from(y1 - y0).ok()?,
                };
                out.merge_rect(clipped);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn is_full(&self, width: u32, height: u32) -> bool {
        if width == 0 || height == 0 || self.len == 0 {
            return false;
        }
        let mut area = 0u64;
        for rect in self.rects() {
            if rect.is_empty() || rect.x1() > u64::from(width) || rect.y1() > u64::from(height) {
                return false;
            }
            area = area.saturating_add(u64::from(rect.width) * u64::from(rect.height));
        }
        area == u64::from(width) * u64::from(height)
    }
}

/// Write only damaged row segments from `pixels` through `write(frame_offset,
/// row_bytes)`, validating that every rectangle lies inside the frame. Returns
/// the total pixel bytes written. No full-frame temporary copy is made.
pub fn for_each_damage_row<F>(
    damage: &OutputDamage,
    pixels: &[u8],
    width: u32,
    height: u32,
    mut write: F,
) -> io::Result<u32>
where
    F: FnMut(usize, &[u8]) -> io::Result<()>,
{
    let w = usize::try_from(width).map_err(|_| invalid_input("output width overflow"))?;
    let h = usize::try_from(height).map_err(|_| invalid_input("output height overflow"))?;
    let stride = w
        .checked_mul(4)
        .ok_or_else(|| invalid_input("output stride overflow"))?;
    let frame_len = h
        .checked_mul(stride)
        .ok_or_else(|| invalid_input("output frame overflow"))?;
    if pixels.len() != frame_len {
        return Err(invalid_input("pixel buffer length mismatch"));
    }
    let mut total = 0u32;
    for rect in damage.rects() {
        if rect.is_empty() {
            continue;
        }
        let x = usize::try_from(rect.x).map_err(|_| invalid_input("damage x overflow"))?;
        let y = usize::try_from(rect.y).map_err(|_| invalid_input("damage y overflow"))?;
        let rw = usize::try_from(rect.width).map_err(|_| invalid_input("damage width overflow"))?;
        let rh =
            usize::try_from(rect.height).map_err(|_| invalid_input("damage height overflow"))?;
        let x_end = x
            .checked_add(rw)
            .ok_or_else(|| invalid_input("damage span overflow"))?;
        let y_end = y
            .checked_add(rh)
            .ok_or_else(|| invalid_input("damage span overflow"))?;
        if x_end > w || y_end > h {
            return Err(invalid_input("damage rectangle outside output frame"));
        }
        let row_bytes = rw
            .checked_mul(4)
            .ok_or_else(|| invalid_input("damage row overflow"))?;
        let row_bytes_u32 =
            u32::try_from(row_bytes).map_err(|_| invalid_input("damage row overflow"))?;
        let x_bytes = x
            .checked_mul(4)
            .ok_or_else(|| invalid_input("damage offset overflow"))?;
        for row in y..y_end {
            let offset = row
                .checked_mul(stride)
                .and_then(|base| base.checked_add(x_bytes))
                .ok_or_else(|| invalid_input("damage offset overflow"))?;
            let end = offset
                .checked_add(row_bytes)
                .ok_or_else(|| invalid_input("damage offset overflow"))?;
            let span = pixels
                .get(offset..end)
                .ok_or_else(|| invalid_input("damage span out of bounds"))?;
            write(offset, span)?;
            total = total
                .checked_add(row_bytes_u32)
                .ok_or_else(|| invalid_input("damage byte overflow"))?;
        }
    }
    Ok(total)
}

/// What a publication will write into one slot. `full` means the whole frame
/// is written; otherwise `damage` is the accumulated per-slot catch-up set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotPlan {
    pub slot: u8,
    pub full: bool,
    pub damage: OutputDamage,
}

/// Independent per-slot content validity and pending damage history for a
/// double-buffered presentation target. Each slot accumulates every frame's
/// damage until that slot is written; the active slot is never modified and
/// the chosen slot is made byte-identical to the current full frame before the
/// header/commit publishes it. Both slots start invalid so a restart or
/// recreated target always performs conservative full writes first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotTracker {
    valid: [bool; OUTPUT_SLOT_COUNT],
    pending: [OutputDamage; OUTPUT_SLOT_COUNT],
    last_slot: u8,
}

impl SlotTracker {
    pub fn new(last_slot: u8) -> Self {
        Self {
            valid: [false; OUTPUT_SLOT_COUNT],
            pending: [OutputDamage::EMPTY; OUTPUT_SLOT_COUNT],
            last_slot: if usize::from(last_slot) < OUTPUT_SLOT_COUNT {
                last_slot
            } else {
                0
            },
        }
    }

    pub fn invalidate(&mut self) {
        self.valid = [false; OUTPUT_SLOT_COUNT];
        self.pending = [OutputDamage::EMPTY; OUTPUT_SLOT_COUNT];
    }

    pub fn last_slot(&self) -> u8 {
        self.last_slot
    }

    pub fn valid_count(&self) -> u32 {
        u32::try_from(self.valid.iter().filter(|valid| **valid).count()).unwrap_or(0)
    }

    pub fn is_valid(&self, slot: u8) -> bool {
        usize::from(slot) < OUTPUT_SLOT_COUNT && self.valid[usize::from(slot)]
    }

    /// Record this frame's damage into both slots' histories. Missing, empty
    /// or out-of-frame damage conservatively becomes full-frame damage.
    pub fn record_damage(
        &mut self,
        width: u32,
        height: u32,
        damage: Option<OutputDamage>,
    ) -> OutputDamage {
        let damage = damage
            .and_then(|damage| damage.clipped_to(width, height))
            .or_else(|| OutputDamage::full(width, height))
            .unwrap_or(OutputDamage::EMPTY);
        for pending in &mut self.pending {
            pending.merge(&damage);
        }
        damage
    }

    /// Plan publication into the slot not referenced by `last_slot` after
    /// recording this frame's damage.
    pub fn plan_next(&mut self, width: u32, height: u32, damage: Option<OutputDamage>) -> SlotPlan {
        self.record_damage(width, height, damage);
        let slot = if self.last_slot == 0 { 1 } else { 0 };
        self.plan_slot(slot, width, height)
    }

    /// Plan writing `slot` from the current full frame. An unknown slot or a
    /// full pending set writes the complete frame; otherwise only pending
    /// accumulated damage is written.
    pub fn plan_slot(&self, slot: u8, width: u32, height: u32) -> SlotPlan {
        let full_damage = OutputDamage::full(width, height).unwrap_or(OutputDamage::EMPTY);
        let full_plan = SlotPlan {
            slot,
            full: true,
            damage: full_damage,
        };
        let index = usize::from(slot);
        if index >= OUTPUT_SLOT_COUNT || !self.valid[index] {
            return full_plan;
        }
        let pending = self.pending[index];
        if pending.is_empty() || pending.is_full(width, height) {
            return full_plan;
        }
        SlotPlan {
            slot,
            full: false,
            damage: pending,
        }
    }

    /// Mark `plan.slot` as containing the current full frame and clear its
    /// pending damage. The other slot retains its catch-up history.
    pub fn commit(&mut self, plan: &SlotPlan) {
        let index = usize::from(plan.slot);
        if index < OUTPUT_SLOT_COUNT {
            self.pending[index] = OutputDamage::EMPTY;
            self.valid[index] = true;
            self.last_slot = plan.slot;
        }
    }
}

/// Truthful output-publication bytes/counters for one presented frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputPublication {
    pub pixel_bytes: u32,
    pub write_bytes: u32,
    pub partial: bool,
    pub full: bool,
    pub slots_valid: u32,
}

/// Cached publication state for the sole writer of a fixed-geometry output
/// file. The published slot alternates on every write; the file length and
/// initial slot are validated once at construction so steady-state publication
/// needs only the pixel and header writes (no per-frame `fstat`/`pread`).
/// Damage history is tracked independently for both slots, and a new state
/// marks both slots invalid so restart/recovery can never assume slot contents.
/// A writer must not mix `FrameWriterState` with stateless `write_frame` calls
/// on the same file, and the file must not be resized while the state is live.
#[derive(Clone, Copy, Debug)]
pub struct FrameWriterState {
    width: u32,
    height: u32,
    format: u16,
    slot_bytes: usize,
    slots: SlotTracker,
}

impl FrameWriterState {
    /// Validate `file` for `width`x`height` XRGB8888 publication and capture
    /// the currently published slot. Returns an error if the file is shorter
    /// than the declared geometry or has mismatched geometry.
    pub fn new(file: &File, width: u32, height: u32) -> io::Result<Self> {
        let header = OutputHeader::invalid(0, width, height);
        let slot_bytes = header
            .pixel_bytes()
            .ok_or_else(|| invalid_input("invalid output geometry"))?;
        let expected_len =
            file_len_for_pixels(slot_bytes).ok_or_else(|| invalid_input("output size overflow"))?;
        let actual_len = file.metadata()?.len();
        if actual_len < expected_len as u64 {
            return Err(invalid_input("output file shorter than declared geometry"));
        }
        let last_slot = match read_record(file)? {
            Some((current, slot)) => {
                if current.width != width || current.height != height {
                    return Err(invalid_input("frame geometry does not match output file"));
                }
                slot
            }
            None => 0,
        };
        Ok(Self {
            width,
            height,
            format: OUTPUT_FORMAT_XRGB8888,
            slot_bytes,
            slots: SlotTracker::new(last_slot),
        })
    }

    /// Forget both slots' content validity and pending history while keeping
    /// the currently published slot safe from modification.
    pub fn invalidate(&mut self) {
        self.slots.invalidate();
    }

    fn write_frame_damage_with_hook<F: FnOnce()>(
        &mut self,
        file: &File,
        header: &OutputHeader,
        pixels: &[u8],
        damage: Option<OutputDamage>,
        between: F,
    ) -> io::Result<OutputPublication> {
        if header.seq == 0 {
            return Err(invalid_input(
                "frame sequence 0 is reserved for invalid output",
            ));
        }
        if header.width != self.width
            || header.height != self.height
            || header.format != self.format
        {
            return Err(invalid_input("frame geometry does not match output file"));
        }
        if pixels.len() != self.slot_bytes {
            return Err(invalid_input("pixel buffer length mismatch"));
        }
        let width = self.width;
        let height = self.height;
        let plan = self.slots.plan_next(width, height, damage);
        let offset = slot_offset(plan.slot, self.slot_bytes)
            .ok_or_else(|| invalid_input("slot offset overflow"))?;
        let pixel_bytes = if plan.full {
            let bytes = u32::try_from(self.slot_bytes)
                .map_err(|_| invalid_input("output size overflow"))?;
            file.write_all_at(pixels, offset as u64)?;
            bytes
        } else {
            for_each_damage_row(&plan.damage, pixels, width, height, |row_offset, row| {
                let target = offset
                    .checked_add(row_offset)
                    .ok_or_else(|| invalid_input("slot offset overflow"))?;
                file.write_all_at(row, target as u64)
            })?
        };
        between();
        file.write_all_at(&header.encode_record(plan.slot), 0)?;
        self.slots.commit(&plan);
        let write_bytes = pixel_bytes
            .checked_add(u32::try_from(OUTPUT_HEADER_LEN).unwrap_or(u32::MAX))
            .ok_or_else(|| invalid_input("output write byte overflow"))?;
        Ok(OutputPublication {
            pixel_bytes,
            write_bytes,
            partial: !plan.full,
            full: plan.full,
            slots_valid: self.slots.valid_count(),
        })
    }

    /// Present a full frame into the inactive slot and publish the header.
    pub fn write_frame_damage(
        &mut self,
        file: &File,
        header: &OutputHeader,
        pixels: &[u8],
        damage: Option<OutputDamage>,
    ) -> io::Result<OutputPublication> {
        self.write_frame_damage_with_hook(file, header, pixels, damage, || {})
    }

    /// Present a complete frame using cached slot/geometry state.
    pub fn write_frame(
        &mut self,
        file: &File,
        header: &OutputHeader,
        pixels: &[u8],
    ) -> io::Result<()> {
        self.write_frame_damage(file, header, pixels, None)
            .map(|_| ())
    }
}

/// Read a consistent frame, retrying if a writer publishes concurrently.
/// Returns `Ok(None)` when no valid frame is published for the current header.
pub fn read_frame(file: &File, max_pixels: usize) -> io::Result<Option<(OutputHeader, Vec<u8>)>> {
    read_frame_with_hook(file, max_pixels, || {})
}

fn read_frame_with_hook<F: FnMut()>(
    file: &File,
    max_pixels: usize,
    mut after_pixels: F,
) -> io::Result<Option<(OutputHeader, Vec<u8>)>> {
    let file_len = file.metadata()?.len();
    for _ in 0..READ_RETRIES {
        let Some((header, slot)) = read_record(file)? else {
            continue;
        };
        if header.seq == 0 {
            return Ok(None);
        }
        let Some(pixels_len) = header.pixel_bytes() else {
            return Ok(None);
        };
        if pixels_len > max_pixels {
            return Ok(None);
        }
        let Some(required_len) = file_len_for_pixels(pixels_len) else {
            return Ok(None);
        };
        if file_len < required_len as u64 {
            return Ok(None);
        }
        let Some(offset) = slot_offset(slot, pixels_len) else {
            return Ok(None);
        };
        let mut pixels = vec![0u8; pixels_len];
        let n = file.read_at(&mut pixels, offset as u64)?;
        if n != pixels_len {
            continue;
        }
        after_pixels();
        let Some((header2, slot2)) = read_record(file)? else {
            continue;
        };
        if header2 == header && slot2 == slot {
            return Ok(Some((header, pixels)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pikes-output-test-{}-{}-{tag}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("output.bin")
    }

    fn header(seq: u64, epoch: u64) -> OutputHeader {
        OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: 4,
            height: 2,
            epoch,
            seq,
            pid: 42,
        }
    }

    fn image(value: u8) -> Vec<u8> {
        vec![value; 4 * 2 * 4]
    }

    #[test]
    fn roundtrip_frame_and_invalidate() {
        let path = temp_path("roundtrip");
        let file = create_output_file(&path, 4, 2).unwrap();
        let rfile = File::open(&path).unwrap();
        assert!(read_frame(&rfile, 1024).unwrap().is_none());

        let pixels = vec![7u8; 4 * 2 * 4];
        let hdr = header(9, 3);
        write_frame(&file, &hdr, &pixels).unwrap();
        let (got, got_pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
        assert_eq!(got, hdr);
        assert_eq!(got_pixels, pixels);

        invalidate_output(&file, 4, 4, 2).unwrap();
        assert!(read_frame(&rfile, 1024).unwrap().is_none());
        // A new epoch can publish again after invalidation.
        let header2 = OutputHeader {
            epoch: 4,
            ..header(1, 4)
        };
        write_frame(&file, &header2, &pixels).unwrap();
        let (got, got_pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
        assert_eq!(got, header2);
        assert_eq!(got_pixels, pixels);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Deterministic regression for the single-slot publication race: pause
    /// the writer after it wrote the next frame's pixels but before it
    /// published the new header. A reader must still observe the complete
    /// previous frame, never the new pixels under the old header.
    #[test]
    fn publication_does_not_expose_partial_frame() {
        let path = temp_path("publish-race");
        let file = create_output_file(&path, 4, 2).unwrap();
        let rfile = File::open(&path).unwrap();
        let frame_a = image(0x11);
        let frame_b = image(0x22);
        write_frame(&file, &header(1, 1), &frame_a).unwrap();

        let mut observed = false;
        write_frame_with_hook(&file, &header(2, 1), &frame_b, || {
            let (got, pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
            assert_eq!(got.seq, 1, "old frame still published during slot write");
            assert_eq!(pixels, frame_a, "reader observed partial next frame");
            observed = true;
        })
        .unwrap();
        assert!(
            observed,
            "hook must run between pixel write and publication"
        );

        let (got, pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
        assert_eq!(got.seq, 2);
        assert_eq!(pixels, frame_b);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Deterministic regression for the reader-side race: the writer publishes
    /// a new frame after the reader copied the old slot but before the reader
    /// re-checked the header. The reader must retry and return the new whole
    /// frame, not the old frame or a mix.
    #[test]
    fn read_retries_when_writer_publishes_mid_read() {
        let path = temp_path("read-race");
        let file = create_output_file(&path, 4, 2).unwrap();
        let rfile = File::open(&path).unwrap();
        let frame_a = image(0x33);
        let frame_b = image(0x44);
        write_frame(&file, &header(1, 1), &frame_a).unwrap();

        let mut wrote_on_first_read = false;
        let (got, pixels) = read_frame_with_hook(&rfile, 1024, || {
            if !wrote_on_first_read {
                write_frame(&file, &header(2, 1), &frame_b).unwrap();
                wrote_on_first_read = true;
            }
        })
        .unwrap()
        .unwrap();
        assert!(wrote_on_first_read);
        assert_eq!(got.seq, 2, "reader must retry and observe the new frame");
        assert_eq!(pixels, frame_b);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_header_checksum_and_bad_slot_are_rejected() {
        let path = temp_path("corrupt");
        let file = create_output_file(&path, 4, 2).unwrap();
        let rfile = File::open(&path).unwrap();
        write_frame(&file, &header(1, 1), &image(0x55)).unwrap();

        // Flip a geometry byte without updating the checksum.
        let mut record = [0u8; OUTPUT_HEADER_LEN];
        assert_eq!(file.read_at(&mut record, 0).unwrap(), OUTPUT_HEADER_LEN);
        record[12] ^= 0x01;
        file.write_all_at(&record, 0).unwrap();
        assert!(read_frame(&rfile, 1024).unwrap().is_none());

        // Recompute with an out-of-range slot: still rejected.
        let mut record = header(1, 1).encode_record(7);
        let sum = record_checksum(&record);
        record[CHECKSUM_OFFSET..CHECKSUM_OFFSET + CHECKSUM_LEN].copy_from_slice(&sum.to_le_bytes());
        file.write_all_at(&record, 0).unwrap();
        assert!(read_frame(&rfile, 1024).unwrap().is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn write_rejects_geometry_mismatch_and_short_pixels() {
        let path = temp_path("geometry");
        let file = create_output_file(&path, 4, 2).unwrap();
        let mut wrong = header(1, 1);
        wrong.width = 8;
        let err = write_frame(&file, &wrong, &[0u8; 8 * 2 * 4]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let err = write_frame(&file, &header(1, 1), &[0u8; 3]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let mut zero_seq = header(0, 1);
        zero_seq.seq = 0;
        let err = write_frame(&file, &zero_seq, &image(0)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn header_pixel_and_file_bounds_use_output_class_not_client_snapshot_limit() {
        for (w, h) in [(1920, 1080), (2560, 1440), (3840, 2160), (5120, 2880)] {
            let header = OutputHeader::invalid(0, w, h);
            let pixels = header
                .pixel_bytes()
                .expect("output header geometry accepted");
            assert_eq!(pixels, crate::core::output_frame_bytes(w, h).unwrap());
            assert_eq!(
                file_len_for_pixels(pixels),
                Some(OUTPUT_HEADER_LEN + OUTPUT_SLOT_COUNT * pixels)
            );
        }
        assert_eq!(
            OutputHeader::invalid(0, 5120, 2880).pixel_bytes(),
            Some(58_982_400)
        );
        assert_eq!(OutputHeader::invalid(0, 7680, 4320).pixel_bytes(), None);
        assert_eq!(OutputHeader::invalid(0, 8193, 1).pixel_bytes(), None);
        assert_eq!(OutputHeader::invalid(0, 4096, 4097).pixel_bytes(), None);
        assert_eq!(OutputHeader::invalid(0, 0, 1).pixel_bytes(), None);
        assert_eq!(file_len_for_pixels(58_982_400), Some(117_964_864));
        let mut wrong = OutputHeader::invalid(0, 4, 2);
        wrong.format = 7;
        assert_eq!(wrong.pixel_bytes(), None);
    }

    #[test]
    fn cached_writer_alternates_slots_and_matches_stateless_publication() {
        let path = temp_path("cached");
        let file = create_output_file(&path, 4, 2).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, 4, 2).unwrap();
        let frame_a = image(0xA1);
        let frame_b = image(0xB2);
        let frame_c = image(0xC3);
        let mut slots = Vec::new();
        for (seq, pixels) in [(1u64, &frame_a), (2, &frame_b), (3, &frame_c)] {
            state.write_frame(&file, &header(seq, 1), pixels).unwrap();
            let (got, got_pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
            assert_eq!(got.seq, seq);
            assert_eq!(&got_pixels, pixels);
            slots.push(read_record(&file).unwrap().unwrap().1);
        }
        assert_ne!(slots[0], slots[1]);
        assert_ne!(slots[1], slots[2]);

        // Errors mirror the stateless writer.
        let mut wrong = header(4, 1);
        wrong.width = 8;
        assert_eq!(
            state
                .write_frame(&file, &wrong, &[0u8; 8 * 2 * 4])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            state
                .write_frame(&file, &header(0, 1), &frame_a)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            state
                .write_frame(&file, &header(4, 1), &[0u8; 3])
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );

        // A fresh state captures the currently published slot and continues
        // alternating without touching the published frame.
        let mut restarted = FrameWriterState::new(&file, 4, 2).unwrap();
        restarted
            .write_frame(&file, &header(4, 1), &frame_a)
            .unwrap();
        let (got, got_pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
        assert_eq!(got.seq, 4);
        assert_eq!(got_pixels, frame_a);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn header_for(width: u32, height: u32, seq: u64, epoch: u64) -> OutputHeader {
        OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width,
            height,
            epoch,
            seq,
            pid: 77,
        }
    }

    fn fill_rect(frame: &mut [u8], width: u32, x: u32, y: u32, w: u32, h: u32, value: u8) {
        for row in y..y + h {
            for col in x..x + w {
                let index = ((row * width + col) * 4) as usize;
                frame[index..index + 4].copy_from_slice(&[value, value, value, 0xFF]);
            }
        }
    }

    fn publish_damage(
        state: &mut FrameWriterState,
        file: &File,
        width: u32,
        height: u32,
        seq: u64,
        pixels: &[u8],
        damage: Option<OutputDamage>,
    ) -> OutputPublication {
        state
            .write_frame_damage(file, &header_for(width, height, seq, 1), pixels, damage)
            .unwrap()
    }

    fn read_raw_slot(file: &File, width: u32, height: u32, slot: u8) -> Vec<u8> {
        let len = (width * height * 4) as usize;
        let mut out = vec![0u8; len];
        let offset = slot_offset(slot, len).unwrap();
        assert_eq!(file.read_at(&mut out, offset as u64).unwrap(), len);
        out
    }

    #[test]
    fn damage_publication_first_two_are_full_then_partial_matches_oracle() {
        const W: u32 = 8;
        const H: u32 = 6;
        let path = temp_path("damage-oracle");
        let file = create_output_file(&path, W, H).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, W, H).unwrap();
        let mut oracle = vec![0x10u8; (W * H * 4) as usize];

        let first = publish_damage(
            &mut state,
            &file,
            W,
            H,
            1,
            &oracle,
            OutputDamage::full(W, H),
        );
        assert!(first.full && !first.partial);
        assert_eq!(first.pixel_bytes, W * H * 4);
        assert_eq!(first.write_bytes, W * H * 4 + OUTPUT_HEADER_LEN as u32);
        assert_eq!(first.slots_valid, 1);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);

        fill_rect(&mut oracle, W, 1, 1, 3, 2, 0x20);
        let second = publish_damage(
            &mut state,
            &file,
            W,
            H,
            2,
            &oracle,
            OutputDamage::from_xyxy(1, 1, 4, 3, W, H),
        );
        assert!(
            second.full && !second.partial,
            "second slot is still invalid"
        );
        assert_eq!(second.slots_valid, 2);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);

        fill_rect(&mut oracle, W, 4, 3, 2, 2, 0x30);
        let third = publish_damage(
            &mut state,
            &file,
            W,
            H,
            3,
            &oracle,
            OutputDamage::from_xyxy(4, 3, 6, 5, W, H),
        );
        // The chosen slot last held frame 1, so it needs the union of frames
        // 2 and 3 damage (two disjoint rectangles, no full frame).
        assert!(third.partial && !third.full);
        let expected_pixels = (3 * 2 + 2 * 2) * 4;
        assert_eq!(third.pixel_bytes, expected_pixels);
        assert_eq!(
            third.write_bytes,
            expected_pixels + OUTPUT_HEADER_LEN as u32
        );
        assert_eq!(third.slots_valid, 2);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);

        for seq in 4..=12u64 {
            let x = ((seq * 3) % u64::from(W - 1)) as u32;
            let y = ((seq * 2) % u64::from(H - 1)) as u32;
            fill_rect(&mut oracle, W, x, y, 2, 1, seq as u8);
            let publication = publish_damage(
                &mut state,
                &file,
                W,
                H,
                seq,
                &oracle,
                OutputDamage::single(x, y, 2, 1),
            );
            assert!(publication.partial, "steady frame {seq} must be partial");
            assert!(publication.pixel_bytes < W * H * 4);
            let (got, pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
            assert_eq!(got.seq, seq);
            assert_eq!(pixels, oracle, "oracle mismatch after frame {seq}");
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn damage_publication_preserves_active_slot_and_catches_up_inactive_slot() {
        const W: u32 = 8;
        const H: u32 = 6;
        let path = temp_path("damage-slots");
        let file = create_output_file(&path, W, H).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, W, H).unwrap();
        let mut oracle = vec![0x11u8; (W * H * 4) as usize];
        publish_damage(&mut state, &file, W, H, 1, &oracle, None);
        let frame1 = oracle.clone();
        let slot1 = read_record(&file).unwrap().unwrap().1;

        fill_rect(&mut oracle, W, 1, 1, 3, 2, 0x22);
        publish_damage(
            &mut state,
            &file,
            W,
            H,
            2,
            &oracle,
            OutputDamage::from_xyxy(1, 1, 4, 3, W, H),
        );
        let frame2 = oracle.clone();
        let slot0 = read_record(&file).unwrap().unwrap().1;
        assert_ne!(slot0, slot1);
        assert_eq!(
            read_raw_slot(&file, W, H, slot1),
            frame1,
            "inactive slot mutated early"
        );
        assert_eq!(read_raw_slot(&file, W, H, slot0), frame2);

        fill_rect(&mut oracle, W, 4, 3, 2, 2, 0x33);
        let third = publish_damage(
            &mut state,
            &file,
            W,
            H,
            3,
            &oracle,
            OutputDamage::from_xyxy(4, 3, 6, 5, W, H),
        );
        assert!(third.partial);
        assert_eq!(
            read_raw_slot(&file, W, H, slot0),
            frame2,
            "active slot was modified"
        );
        assert_eq!(read_raw_slot(&file, W, H, slot1), oracle);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn slot_tracker_accumulates_pending_damage_across_queued_frames_and_slots() {
        const W: u32 = 8;
        const H: u32 = 4;
        let mut tracker = SlotTracker::new(0);
        let mut buffers = [
            vec![0u8; (W * H * 4) as usize],
            vec![0u8; (W * H * 4) as usize],
        ];
        let mut current = vec![0u8; (W * H * 4) as usize];
        let p0 = tracker.plan_next(W, H, None);
        assert_eq!(p0.slot, 1);
        assert!(p0.full);
        buffers[1] = current.clone();
        tracker.commit(&p0);

        fill_rect(&mut current, W, 0, 0, 2, 1, 0x41);
        let p1 = tracker.plan_next(W, H, OutputDamage::single(0, 0, 2, 1));
        assert_eq!(p1.slot, 0);
        assert!(p1.full, "second slot starts invalid");
        buffers[0] = current.clone();
        tracker.commit(&p1);

        // Frames 2..=4 are recorded but none is published yet (queued behind a
        // busy target). The latest pixels still catch up each chosen slot using
        // the complete accumulated history since that slot's last content.
        let mut latest = current.clone();
        for (i, value) in [(1u32, 0x51u8), (2, 0x61), (3, 0x71)] {
            fill_rect(&mut latest, W, i, 1, 2, 1, value);
            tracker.record_damage(W, H, OutputDamage::single(i, 1, 2, 1));
        }
        let slot1_plan = tracker.plan_slot(1, W, H);
        assert!(!slot1_plan.full);
        let bytes = for_each_damage_row(&slot1_plan.damage, &latest, W, H, |offset, row| {
            buffers[1][offset..offset + row.len()].copy_from_slice(row);
            Ok(())
        })
        .unwrap();
        assert_eq!(
            bytes,
            slot1_plan
                .damage
                .rects()
                .iter()
                .map(|r| r.width * r.height * 4)
                .sum::<u32>()
        );
        assert_eq!(buffers[1], latest);
        tracker.commit(&slot1_plan);

        let slot0_plan = tracker.plan_slot(0, W, H);
        assert!(!slot0_plan.full);
        for_each_damage_row(&slot0_plan.damage, &latest, W, H, |offset, row| {
            buffers[0][offset..offset + row.len()].copy_from_slice(row);
            Ok(())
        })
        .unwrap();
        assert_eq!(buffers[0], latest);
        tracker.commit(&slot0_plan);
        assert_eq!(tracker.valid_count(), 2);
    }

    #[test]
    fn damage_fallback_clip_empty_bounds_and_region_overflow() {
        const W: u32 = 8;
        const H: u32 = 6;
        let path = temp_path("damage-fallback");
        let file = create_output_file(&path, W, H).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, W, H).unwrap();
        let mut oracle = vec![0x12u8; (W * H * 4) as usize];
        publish_damage(&mut state, &file, W, H, 1, &oracle, None);
        fill_rect(&mut oracle, W, 0, 0, 2, 1, 0x23);
        publish_damage(
            &mut state,
            &file,
            W,
            H,
            2,
            &oracle,
            OutputDamage::single(0, 0, 2, 1),
        );

        // None, empty, fully out-of-frame and full damage are conservative.
        for (seq, damage, oracle_change) in [
            (3u64, None, Some((1, 1, 0x31u8))),
            (4, Some(OutputDamage::EMPTY), Some((2, 1, 0x32))),
            (5, OutputDamage::single(100, 100, 2, 2), Some((3, 1, 0x33))),
            (6, OutputDamage::full(W, H), Some((4, 1, 0x34))),
        ] {
            if let Some((x, y, value)) = oracle_change {
                fill_rect(&mut oracle, W, x, y, 1, 1, value);
            }
            let publication = publish_damage(&mut state, &file, W, H, seq, &oracle, damage);
            assert!(
                publication.full && !publication.partial,
                "seq {seq} must be conservative full"
            );
            assert_eq!(publication.pixel_bytes, W * H * 4);
            assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        }

        // Partially out-of-frame damage clamps to the visible 1x1 corner. The
        // first publication after full-frame fallbacks is still conservative
        // full (the other slot needs full catch-up); the next same-region
        // publication is a 4-byte partial write.
        fill_rect(&mut oracle, W, 7, 5, 1, 1, 0x45);
        let catching_up = publish_damage(
            &mut state,
            &file,
            W,
            H,
            7,
            &oracle,
            OutputDamage::from_xyxy(7, 5, 10, 9, W, H),
        );
        assert!(catching_up.full);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        fill_rect(&mut oracle, W, 7, 5, 1, 1, 0x46);
        let clipped = publish_damage(
            &mut state,
            &file,
            W,
            H,
            8,
            &oracle,
            OutputDamage::from_xyxy(7, 5, 10, 9, W, H),
        );
        assert!(clipped.partial);
        assert_eq!(clipped.pixel_bytes, 4);
        assert_eq!(clipped.write_bytes, 4 + OUTPUT_HEADER_LEN as u32);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);

        // A bounded region list cannot exceed MAX_OUTPUT_DAMAGE_RECTS;
        // overflow collapses to a conservative bounding rectangle.
        let mut over = OutputDamage::EMPTY;
        for i in 0..(MAX_OUTPUT_DAMAGE_RECTS as u32 + 1) {
            over.merge_rect(OutputRect {
                x: i % W,
                y: i / W,
                width: 1,
                height: 1,
            });
        }
        assert_eq!(over.rects().len(), 1);
        assert_eq!(
            over.rects()[0],
            OutputRect {
                x: 0,
                y: 0,
                width: 8,
                height: 2
            }
        );
        let mut raw_huge = OutputDamage::EMPTY;
        raw_huge.rects[0] = OutputRect {
            x: 0,
            y: 0,
            width: u32::MAX,
            height: u32::MAX,
        };
        raw_huge.len = 1;
        assert_eq!(
            raw_huge.clipped_to(W, H).unwrap().rects()[0],
            OutputRect {
                x: 0,
                y: 0,
                width: W,
                height: H
            }
        );
        let mut offscreen = OutputDamage::EMPTY;
        offscreen.rects[0] = OutputRect {
            x: u32::MAX - 1,
            y: 0,
            width: 10,
            height: 1,
        };
        offscreen.len = 1;
        assert!(offscreen.clipped_to(W, H).is_none());
        assert!(OutputDamage::from_xyxy(-5, -5, 2, 3, W, H).is_some());
        assert!(OutputDamage::from_xyxy(10, 10, 12, 12, W, H).is_none());
        assert!(OutputDamage::single(0, 0, 0, 1).is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn restarted_and_invalidated_writers_force_full_publication_first() {
        const W: u32 = 8;
        const H: u32 = 6;
        let path = temp_path("damage-restart");
        let file = create_output_file(&path, W, H).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, W, H).unwrap();
        let mut oracle = vec![0x50u8; (W * H * 4) as usize];
        for seq in 1..=5u64 {
            let damage = if seq <= 2 {
                OutputDamage::full(W, H)
            } else {
                let x = (seq - 3) as u32;
                fill_rect(&mut oracle, W, x, 0, 1, 1, seq as u8);
                OutputDamage::single(x, 0, 1, 1)
            };
            publish_damage(&mut state, &file, W, H, seq, &oracle, damage);
            assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        }
        assert_eq!(state.slots.valid_count(), 2);

        // A new worker/writer state cannot assume either slot matches; the
        // first two publications must be full and the third may be partial.
        let mut restarted = FrameWriterState::new(&file, W, H).unwrap();
        assert_eq!(restarted.slots.valid_count(), 0);
        fill_rect(&mut oracle, W, 2, 2, 2, 2, 0x61);
        let r1 = publish_damage(
            &mut restarted,
            &file,
            W,
            H,
            6,
            &oracle,
            OutputDamage::from_xyxy(2, 2, 4, 4, W, H),
        );
        assert!(r1.full && r1.slots_valid == 1);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        fill_rect(&mut oracle, W, 5, 4, 2, 1, 0x62);
        let r2 = publish_damage(
            &mut restarted,
            &file,
            W,
            H,
            7,
            &oracle,
            OutputDamage::from_xyxy(5, 4, 7, 5, W, H),
        );
        assert!(r2.full && r2.slots_valid == 2);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        fill_rect(&mut oracle, W, 5, 4, 2, 1, 0x63);
        let r3 = publish_damage(
            &mut restarted,
            &file,
            W,
            H,
            8,
            &oracle,
            OutputDamage::from_xyxy(5, 4, 7, 5, W, H),
        );
        assert!(r3.partial && !r3.full);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);

        restarted.invalidate();
        fill_rect(&mut oracle, W, 0, 0, 1, 1, 0x64);
        let i1 = publish_damage(
            &mut restarted,
            &file,
            W,
            H,
            9,
            &oracle,
            OutputDamage::single(0, 0, 1, 1),
        );
        assert!(i1.full);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn partial_publication_does_not_expose_partial_frame_before_header() {
        const W: u32 = 8;
        const H: u32 = 6;
        let path = temp_path("damage-publish-race");
        let file = create_output_file(&path, W, H).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, W, H).unwrap();
        let mut oracle = vec![0x70u8; (W * H * 4) as usize];
        publish_damage(&mut state, &file, W, H, 1, &oracle, None);
        let frame1 = oracle.clone();
        fill_rect(&mut oracle, W, 1, 1, 2, 2, 0x71);
        publish_damage(
            &mut state,
            &file,
            W,
            H,
            2,
            &oracle,
            OutputDamage::from_xyxy(1, 1, 3, 3, W, H),
        );
        let frame2 = oracle.clone();
        fill_rect(&mut oracle, W, 1, 1, 2, 2, 0x72);

        let mut observed = false;
        let publication = state
            .write_frame_damage_with_hook(
                &file,
                &header_for(W, H, 3, 1),
                &oracle,
                OutputDamage::from_xyxy(1, 1, 3, 3, W, H),
                || {
                    let (got, pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
                    assert_eq!(got.seq, 2, "old header must remain published");
                    assert_eq!(pixels, frame2, "reader observed partial next frame");
                    let active = read_record(&file).unwrap().unwrap().1;
                    assert_eq!(read_raw_slot(&file, W, H, active), frame2);
                    observed = true;
                },
            )
            .unwrap();
        assert!(observed);
        assert!(publication.partial);
        assert_eq!(read_frame(&rfile, 1024).unwrap().unwrap().1, oracle);
        assert_ne!(frame1, frame2);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn concurrent_reader_observes_consistent_partial_frames() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        const W: u32 = 32;
        const H: u32 = 24;
        const FRAMES: u64 = 120;
        let expected = |seq: u64| -> Vec<u8> {
            let mut frame = vec![0u8; (W * H * 4) as usize];
            for n in 2..=seq {
                let row = ((n - 2) % u64::from(H)) as u32;
                let value = n as u8;
                for col in 0..W {
                    let index = ((row * W + col) * 4) as usize;
                    frame[index..index + 4].copy_from_slice(&[value, value, value, 0xFF]);
                }
            }
            frame
        };
        let path = temp_path("damage-concurrent");
        let file = create_output_file(&path, W, H).unwrap();
        let rfile = File::open(&path).unwrap();
        let mut state = FrameWriterState::new(&file, W, H).unwrap();
        let mut current = expected(1);
        publish_damage(&mut state, &file, W, H, 1, &current, None);

        let done = Arc::new(AtomicBool::new(false));
        let ready = Arc::new(AtomicBool::new(false));
        let reader_done = Arc::clone(&done);
        let reader_ready = Arc::clone(&ready);
        let reader_path = path.clone();
        let reader = std::thread::spawn(move || {
            let file = File::open(&reader_path).unwrap();
            reader_ready.store(true, Ordering::Relaxed);
            let mut observed = 0u64;
            while !reader_done.load(Ordering::Relaxed) {
                if let Some((header, pixels)) = read_frame(&file, 1 << 20).unwrap() {
                    assert_eq!(
                        pixels,
                        expected(header.seq),
                        "mixed frame at seq {}",
                        header.seq
                    );
                    observed += 1;
                }
            }
            observed
        });

        while !ready.load(Ordering::Relaxed) {
            std::thread::yield_now();
        }
        for seq in 2..=FRAMES {
            let row = ((seq - 2) % u64::from(H)) as u32;
            fill_rect(&mut current, W, 0, row, W, 1, seq as u8);
            let publication = publish_damage(
                &mut state,
                &file,
                W,
                H,
                seq,
                &current,
                OutputDamage::single(0, row, W, 1),
            );
            if seq <= 2 {
                assert!(publication.full, "slot initialization write at seq {seq}");
            } else {
                assert!(publication.partial, "steady partial write at seq {seq}");
            }
            if seq % 8 == 0 {
                std::thread::yield_now();
            }
        }
        done.store(true, Ordering::Relaxed);
        let observed = reader.join().unwrap();
        assert!(observed > 0, "reader thread must observe published frames");
        assert_eq!(read_frame(&rfile, 1 << 20).unwrap().unwrap().1, current);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
