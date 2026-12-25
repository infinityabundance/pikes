//! Headless software output device format (M0 lab backend).
//!
//! The headless output is a fixed-size file in the private runtime directory
//! shared between the presentation worker (single writer) and independent
//! observers (tests). A 48-byte header carries a sequence number written after
//! the pixels; readers re-read the header and retry if it changed, so a torn
//! frame is never accepted.
//!
//! Layout (little endian):
//!   0..4   magic "PIKO"
//!   4..6   version (1)
//!   6..8   pixel format (1 = XRGB8888)
//!   8..12  width
//!   12..16 height
//!   16..24 worker epoch
//!   24..32 frame sequence (0 = no valid frame for this epoch)
//!   32..36 writer pid
//!   36..40 reserved (0)
//!   40..48 reserved (0)
//!   48..   width * height * 4 pixel bytes (B, G, R, X)

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::Path;

pub const OUTPUT_MAGIC: [u8; 4] = *b"PIKO";
pub const OUTPUT_VERSION: u16 = 1;
pub const OUTPUT_FORMAT_XRGB8888: u16 = 1;
pub const OUTPUT_HEADER_LEN: usize = 48;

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

    pub fn encode(&self) -> [u8; OUTPUT_HEADER_LEN] {
        let mut out = [0u8; OUTPUT_HEADER_LEN];
        out[0..4].copy_from_slice(&OUTPUT_MAGIC);
        out[4..6].copy_from_slice(&self.version.to_le_bytes());
        out[6..8].copy_from_slice(&self.format.to_le_bytes());
        out[8..12].copy_from_slice(&self.width.to_le_bytes());
        out[12..16].copy_from_slice(&self.height.to_le_bytes());
        out[16..24].copy_from_slice(&self.epoch.to_le_bytes());
        out[24..32].copy_from_slice(&self.seq.to_le_bytes());
        out[32..36].copy_from_slice(&self.pid.to_le_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < OUTPUT_HEADER_LEN || bytes[0..4] != OUTPUT_MAGIC {
            return None;
        }
        let version = u16::from_le_bytes([bytes[4], bytes[5]]);
        if version != OUTPUT_VERSION {
            return None;
        }
        Some(Self {
            version,
            format: u16::from_le_bytes([bytes[6], bytes[7]]),
            width: u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            height: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            epoch: u64::from_le_bytes(bytes[16..24].try_into().ok()?),
            seq: u64::from_le_bytes(bytes[24..32].try_into().ok()?),
            pid: u32::from_le_bytes([bytes[32], bytes[33], bytes[34], bytes[35]]),
        })
    }

    pub fn pixel_bytes(&self) -> Option<usize> {
        let pixels = (self.width as usize)
            .checked_mul(self.height as usize)?
            .checked_mul(4)?;
        if pixels > crate::core::MAX_SNAPSHOT_BYTES {
            return None;
        }
        Some(pixels)
    }
}

/// Create a fresh, zero-length output device file with an invalid header.
pub fn create_output_file(path: &Path, width: u32, height: u32) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    let header = OutputHeader::invalid(0, width, height);
    let size = OUTPUT_HEADER_LEN + header.pixel_bytes().unwrap_or(0);
    file.set_len(size as u64)?;
    file.write_all_at(&header.encode(), 0)?;
    Ok(file)
}

/// Invalidate the current frame for a new epoch. The authority calls this
/// after a worker failure so a stale frame cannot be mistaken for restoration.
pub fn invalidate_output(file: &File, epoch: u64, width: u32, height: u32) -> io::Result<()> {
    let header = OutputHeader::invalid(epoch, width, height);
    file.write_all_at(&header.encode(), 0)
}

/// Present a complete frame: pixels first, then the header that publishes it.
pub fn write_frame(file: &File, header: &OutputHeader, pixels: &[u8]) -> io::Result<()> {
    let expected = header
        .pixel_bytes()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid output geometry"))?;
    if pixels.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pixel buffer length mismatch",
        ));
    }
    file.write_all_at(pixels, OUTPUT_HEADER_LEN as u64)?;
    file.write_all_at(&header.encode(), 0)
}

/// Read a consistent frame, retrying if the writer published concurrently.
/// Returns `Ok(None)` when no valid frame is published for the current header.
pub fn read_frame(file: &File, max_pixels: usize) -> io::Result<Option<(OutputHeader, Vec<u8>)>> {
    for _ in 0..32 {
        let mut h1 = [0u8; OUTPUT_HEADER_LEN];
        let n = file.read_at(&mut h1, 0)?;
        if n != OUTPUT_HEADER_LEN {
            return Ok(None);
        }
        let Some(header) = OutputHeader::decode(&h1) else {
            return Ok(None);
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
        let mut pixels = vec![0u8; pixels_len];
        let n = file.read_at(&mut pixels, OUTPUT_HEADER_LEN as u64)?;
        if n != pixels_len {
            continue;
        }
        let mut h2 = [0u8; OUTPUT_HEADER_LEN];
        let n = file.read_at(&mut h2, 0)?;
        if n != OUTPUT_HEADER_LEN {
            return Ok(None);
        }
        if h1 == h2 {
            return Ok(Some((header, pixels)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_frame_and_invalidate() {
        let dir = std::env::temp_dir().join(format!("pikes-output-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("output.bin");
        let file = create_output_file(&path, 4, 2).unwrap();
        let rfile = File::open(&path).unwrap();
        assert!(read_frame(&rfile, 1024).unwrap().is_none());

        let pixels = vec![7u8; 4 * 2 * 4];
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: 4,
            height: 2,
            epoch: 3,
            seq: 9,
            pid: 42,
        };
        write_frame(&file, &header, &pixels).unwrap();
        let (got, got_pixels) = read_frame(&rfile, 1024).unwrap().unwrap();
        assert_eq!(got, header);
        assert_eq!(got_pixels, pixels);

        invalidate_output(&file, 4, 4, 2).unwrap();
        assert!(read_frame(&rfile, 1024).unwrap().is_none());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
