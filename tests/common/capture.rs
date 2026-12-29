//! Shared capture test helpers: out-of-band descriptor control client,
//! PPM P6 parser/hash and an independent window-local hierarchy oracle.
#![allow(dead_code)]

use std::fs::File;
use std::io::Read;
use std::path::Path;

use pikes::core::control::{validate_response_envelope, JsonValue};
use pikes::core::MAX_CAPTURE_FILE_BYTES;

pub fn u64_field(value: &JsonValue, name: &str) -> u64 {
    value
        .field(name)
        .and_then(JsonValue::as_u64)
        .unwrap_or_else(|| panic!("missing/non-u64 field {name}: {value:?}"))
}

pub fn i64_field(value: &JsonValue, name: &str) -> i64 {
    value
        .field(name)
        .and_then(JsonValue::as_i64)
        .unwrap_or_else(|| panic!("missing/non-i64 field {name}: {value:?}"))
}

pub fn opt_u64_field(value: &JsonValue, name: &str) -> Option<u64> {
    value.field(name).and_then(JsonValue::as_u64)
}

pub fn bool_field(value: &JsonValue, name: &str) -> bool {
    value
        .field(name)
        .and_then(JsonValue::as_bool)
        .unwrap_or_else(|| panic!("missing/non-bool field {name}: {value:?}"))
}

pub fn str_field<'a>(value: &'a JsonValue, name: &str) -> &'a str {
    value
        .field(name)
        .and_then(JsonValue::as_str)
        .unwrap_or_else(|| panic!("missing/non-string field {name}: {value:?}"))
}

pub fn array_field<'a>(value: &'a JsonValue, name: &str) -> &'a [JsonValue] {
    value
        .field(name)
        .and_then(JsonValue::as_array)
        .unwrap_or_else(|| panic!("missing/non-array field {name}: {value:?}"))
}

pub struct CaptureReply {
    pub raw: String,
    pub value: JsonValue,
    pub image: Option<Vec<u8>>,
}

pub fn capture_raw(runtime_dir: &Path, request_json: &str) -> CaptureReply {
    let (raw, fd) = pikes::ctl::control_request_with_fd(runtime_dir, request_json)
        .unwrap_or_else(|e| panic!("capture control request {request_json}: {e}"));
    let value = validate_response_envelope(&raw)
        .unwrap_or_else(|e| panic!("invalid capture response {raw:?}: {e}"));
    let image = fd.map(|fd| {
        let mut file = File::from(fd);
        let mut buf = Vec::new();
        let limit = (MAX_CAPTURE_FILE_BYTES as u64) + 1;
        file.by_ref()
            .take(limit)
            .read_to_end(&mut buf)
            .expect("read capture image fd");
        assert!(
            buf.len() <= MAX_CAPTURE_FILE_BYTES,
            "capture image fd exceeded byte bound: {}",
            buf.len()
        );
        buf
    });
    CaptureReply { raw, value, image }
}

pub fn capture_request_json(
    window_id: u64,
    expected_layout_generation: Option<u64>,
    expected_session_id: Option<&str>,
) -> String {
    capture_request_json_with_hierarchy(
        window_id,
        expected_layout_generation,
        None,
        expected_session_id,
    )
}

pub fn capture_request_json_with_hierarchy(
    window_id: u64,
    expected_layout_generation: Option<u64>,
    expected_hierarchy_generation: Option<u64>,
    expected_session_id: Option<&str>,
) -> String {
    pikes::core::control::ControlCommand::Capture {
        window_id,
        expected_layout_generation,
        expected_hierarchy_generation,
        expected_session_id: expected_session_id.map(str::to_string),
    }
    .render_request_json()
}

#[derive(Clone)]
pub struct CaptureLayer {
    pub x: i32,
    pub y: i32,
    pub tile_w: u32,
    pub tile_h: u32,
    pub src_x: i32,
    pub src_y: i32,
    pub src_w: u32,
    pub src_h: u32,
    pub clip: Option<(i32, i32, u32, u32)>,
    pub pixels: Vec<u8>,
}

impl CaptureLayer {
    pub fn solid(x: i32, y: i32, width: u32, height: u32, color: [u8; 4]) -> Self {
        Self {
            x,
            y,
            tile_w: width,
            tile_h: height,
            src_x: 0,
            src_y: 0,
            src_w: width,
            src_h: height,
            clip: None,
            pixels: crate::common::solid_pixels(color, width, height),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn pattern(
        x: i32,
        y: i32,
        tile_w: u32,
        tile_h: u32,
        src_x: i32,
        src_y: i32,
        src_w: u32,
        src_h: u32,
        pixels: Vec<u8>,
    ) -> Self {
        Self {
            x,
            y,
            tile_w,
            tile_h,
            src_x,
            src_y,
            src_w,
            src_h,
            clip: None,
            pixels,
        }
    }

    pub fn clipped(mut self, x: i32, y: i32, width: u32, height: u32) -> Self {
        self.clip = Some((x, y, width, height));
        self
    }
}

/// Independent window-local capture oracle: black background, layers
/// bottom-to-top, window geometry source crop, parent/local clip and buffer
/// bounds; emits RGB bytes (PPM P6 payload).
pub fn capture_oracle_rgb(width: u32, height: u32, layers: &[CaptureLayer]) -> Vec<u8> {
    let mut out = vec![0u8; (width as usize) * (height as usize) * 3];
    for layer in layers {
        let start_x = i64::from(layer.x) - i64::from(layer.src_x);
        let start_y = i64::from(layer.y) - i64::from(layer.src_y);
        let mut x0 = i64::from(layer.x).max(start_x).max(0);
        let mut y0 = i64::from(layer.y).max(start_y).max(0);
        let mut x1 = (i64::from(layer.x) + i64::from(layer.tile_w))
            .min(start_x + i64::from(layer.src_w))
            .min(i64::from(width));
        let mut y1 = (i64::from(layer.y) + i64::from(layer.tile_h))
            .min(start_y + i64::from(layer.src_h))
            .min(i64::from(height));
        if let Some((cx, cy, cw, ch)) = layer.clip {
            x0 = x0.max(i64::from(cx));
            y0 = y0.max(i64::from(cy));
            x1 = x1.min(i64::from(cx) + i64::from(cw));
            y1 = y1.min(i64::from(cy) + i64::from(ch));
        }
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        for oy in y0..y1 {
            for ox in x0..x1 {
                let sx = (ox - start_x) as usize;
                let sy = (oy - start_y) as usize;
                let si = (sy * layer.src_w as usize + sx) * 4;
                let di = ((oy as usize) * width as usize + ox as usize) * 3;
                if si + 4 <= layer.pixels.len() {
                    out[di] = layer.pixels[si + 2];
                    out[di + 1] = layer.pixels[si + 1];
                    out[di + 2] = layer.pixels[si];
                }
            }
        }
    }
    out
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub fn ppm_p6(width: u32, height: u32, rgb: &[u8]) -> Vec<u8> {
    assert_eq!(rgb.len(), (width as usize) * (height as usize) * 3);
    let mut out = format!("P6\n{width} {height}\n255\n").into_bytes();
    out.extend_from_slice(rgb);
    out
}

pub fn parse_ppm_p6(image: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if !image.starts_with(b"P6\n") {
        return Err("missing P6 magic".to_string());
    }
    let rest = &image[3..];
    let dims_end = rest
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| "missing PPM dimension newline".to_string())?;
    let dims =
        std::str::from_utf8(&rest[..dims_end]).map_err(|_| "non-utf8 PPM dimension".to_string())?;
    let (w, h) = dims
        .split_once(' ')
        .ok_or_else(|| "malformed PPM dimension".to_string())?;
    let width = w
        .parse::<u32>()
        .map_err(|_| "invalid PPM width".to_string())?;
    let height = h
        .parse::<u32>()
        .map_err(|_| "invalid PPM height".to_string())?;
    let after_dims = &rest[dims_end + 1..];
    let max_end = after_dims
        .iter()
        .position(|b| *b == b'\n')
        .ok_or_else(|| "missing PPM maxval newline".to_string())?;
    if &after_dims[..max_end] != b"255" {
        return Err("unsupported PPM maxval".to_string());
    }
    let header_end = 3 + dims_end + 1 + max_end + 1;
    let header = format!("P6\n{width} {height}\n255\n");
    if image[..header_end] != *header.as_bytes() {
        return Err("non-canonical PPM P6 header".to_string());
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|p| p.checked_mul(3))
        .ok_or_else(|| "PPM size overflow".to_string())?;
    if image.len() != header_end + expected {
        return Err(format!(
            "PPM payload length {} != {}",
            image.len() - header_end,
            expected
        ));
    }
    Ok((
        width,
        height,
        image[header_end..header_end + expected].to_vec(),
    ))
}

pub fn verify_capture_image(reply: &CaptureReply, width: u32, height: u32, expected_rgb: &[u8]) {
    let image = reply
        .image
        .as_ref()
        .expect("successful capture must deliver an image descriptor");
    let (w, h, rgb) = parse_ppm_p6(image).unwrap_or_else(|e| panic!("parse PPM: {e}"));
    assert_eq!((w, h), (width, height), "captured dimensions");
    assert_eq!(rgb, expected_rgb, "captured pixels must match oracle");
    assert_eq!(u64_field(&reply.value, "width"), u64::from(width));
    assert_eq!(u64_field(&reply.value, "height"), u64::from(height));
    assert_eq!(
        u64_field(&reply.value, "image_bytes"),
        image.len() as u64,
        "image_bytes matches descriptor content"
    );
    let hash = format!("{:016x}", fnv1a64(image));
    assert_eq!(
        str_field(&reply.value, "image_hash"),
        hash,
        "image_hash matches descriptor content"
    );
    assert_eq!(str_field(&reply.value, "format"), "ppm_p6");
    assert_eq!(str_field(&reply.value, "hash_algorithm"), "fnv1a64");
    assert_eq!(str_field(&reply.value, "fd_mode"), "scm_rights");
    assert!(bool_field(&reply.value, "ok"));
    assert!(
        !reply.raw.contains("P6\n"),
        "encoded pixels must not be embedded in the JSON response: {}",
        reply.raw
    );
}

pub fn assert_capture_error(reply: &CaptureReply, expected_code: &str) {
    assert!(!bool_field(&reply.value, "ok"));
    assert_eq!(str_field(&reply.value, "op"), "capture");
    assert_eq!(str_field(&reply.value, "error"), expected_code);
    assert!(
        reply.image.is_none(),
        "failed capture must not deliver an image descriptor"
    );
    assert!(
        reply.value.field("image_hash").is_none(),
        "failed capture must not expose image metadata"
    );
    assert!(!reply.raw.contains("P6\n"));
}
