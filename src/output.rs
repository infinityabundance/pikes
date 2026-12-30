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

/// Cached publication state for the sole writer of a fixed-geometry output
/// file. The published slot alternates on every write; the file length and
/// initial slot are validated once at construction so steady-state publication
/// needs only the pixel and header writes (no per-frame `fstat`/`pread`).
/// A writer must not mix `FrameWriterState` with stateless `write_frame` calls
/// on the same file, and the file must not be resized while the state is live.
#[derive(Clone, Copy, Debug)]
pub struct FrameWriterState {
    width: u32,
    height: u32,
    format: u16,
    slot_bytes: usize,
    last_slot: u8,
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
            last_slot,
        })
    }

    /// Present a complete frame using cached slot/geometry state.
    pub fn write_frame(
        &mut self,
        file: &File,
        header: &OutputHeader,
        pixels: &[u8],
    ) -> io::Result<()> {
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
        let new_slot = if self.last_slot == 0 { 1 } else { 0 };
        let offset = slot_offset(new_slot, self.slot_bytes)
            .ok_or_else(|| invalid_input("slot offset overflow"))?;
        file.write_all_at(pixels, offset as u64)?;
        file.write_all_at(&header.encode_record(new_slot), 0)?;
        self.last_slot = new_slot;
        Ok(())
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
}
