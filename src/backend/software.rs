//! Deterministic software composition for the M0 headless worker.
#![deny(unsafe_code)]

use crate::core::PixelFormat;
use crate::ipc::LayerMeta;

/// Background fill (B, G, R, X) in XRGB8888 little-endian byte layout.
pub const BACKGROUND: [u8; 4] = [0x20, 0x18, 0x10, 0xFF];

#[derive(Clone, Debug)]
pub struct LayerPixels {
    pub meta: LayerMeta,
    pub pixels: Vec<u8>,
}

/// Borrowed layer view for composition without cloning pixel storage.
#[derive(Clone, Copy, Debug)]
pub struct LayerView<'a> {
    pub meta: LayerMeta,
    pub pixels: &'a [u8],
}

/// Compose owned layers (test/bench convenience wrapper).
pub fn compose(width: u32, height: u32, layers: &[LayerPixels]) -> Vec<u8> {
    let views: Vec<LayerView<'_>> = layers
        .iter()
        .map(|layer| LayerView {
            meta: layer.meta,
            pixels: &layer.pixels,
        })
        .collect();
    compose_views(width, height, &views)
}

/// Ensure a reusable frame buffer has exactly `width*height*4` bytes.
pub fn ensure_frame_buffer(buf: &mut Vec<u8>, width: u32, height: u32) {
    let out_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    buf.resize(out_len, 0);
}

/// Compose layers in the given order (bottom to top) into an XRGB8888 frame.
/// Layers are clipped to the output; malformed layer buffers are ignored.
pub fn compose_views(width: u32, height: u32, layers: &[LayerView<'_>]) -> Vec<u8> {
    let out_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    let mut out = vec![0u8; out_len];
    let ok = compose_views_into(&mut out, width, height, layers);
    debug_assert!(ok);
    out
}

/// Compose into a caller-owned reusable frame buffer. Returns false if `out`
/// does not have exactly `width*height*4` bytes.
pub fn compose_views_into(
    out: &mut [u8],
    width: u32,
    height: u32,
    layers: &[LayerView<'_>],
) -> bool {
    let out_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if out.len() != out_len {
        return false;
    }
    for chunk in out.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&BACKGROUND);
    }
    let out_w = width as i64;
    let out_h = height as i64;

    for layer in layers {
        let lw = layer.meta.width as i64;
        let lh = layer.meta.height as i64;
        let expected = (lw as usize)
            .checked_mul(lh as usize)
            .and_then(|p| p.checked_mul(4))
            .unwrap_or(0);
        if expected == 0 || layer.pixels.len() != expected {
            continue;
        }
        let start_x = layer.meta.x as i64;
        let start_y = layer.meta.y as i64;
        let clip_x0 = start_x.max(0);
        let clip_y0 = start_y.max(0);
        let clip_x1 = (start_x + lw).min(out_w);
        let clip_y1 = (start_y + lh).min(out_h);
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            continue;
        }
        for oy in clip_y0..clip_y1 {
            let sy = (oy - start_y) as usize;
            for ox in clip_x0..clip_x1 {
                let sx = (ox - start_x) as usize;
                let src = (sy * (lw as usize) + sx) * 4;
                let dst = ((oy as usize) * (width as usize) + ox as usize) * 4;
                let s = &layer.pixels[src..src + 4];
                match layer.meta.format {
                    PixelFormat::Xrgb8888 => {
                        out[dst] = s[0];
                        out[dst + 1] = s[1];
                        out[dst + 2] = s[2];
                        out[dst + 3] = 0xFF;
                    }
                    PixelFormat::Argb8888 => {
                        let a = s[3] as u32;
                        if a == 0 {
                            continue;
                        }
                        if a == 255 {
                            out[dst] = s[0];
                            out[dst + 1] = s[1];
                            out[dst + 2] = s[2];
                            out[dst + 3] = 0xFF;
                        } else {
                            let inv = 255 - a;
                            for c in 0..3 {
                                let blended =
                                    (s[c] as u32) + ((out[dst + c] as u32 * inv + 127) / 255);
                                out[dst + c] = blended.min(255) as u8;
                            }
                            out[dst + 3] = 0xFF;
                        }
                    }
                }
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{ConnectionId, SurfaceKey};
    use crate::ipc::LayerMeta;

    fn meta(x: i32, y: i32, w: u32, h: u32, format: PixelFormat) -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 1,
            },
            generation: 1,
            width: w,
            height: h,
            x,
            y,
            format,
        }
    }

    #[test]
    fn opaque_layer_clips_and_overwrites_background() {
        let layer = LayerPixels {
            meta: meta(-1, -1, 4, 4, PixelFormat::Xrgb8888),
            pixels: vec![9u8; 4 * 4 * 4],
        };
        let out = compose(2, 2, &[layer]);
        assert_eq!(out, [9u8, 9, 9, 255].repeat(4));
    }

    #[test]
    fn alpha_layer_blends_over_background() {
        // Half-transparent white (premultiplied: 128 each) over background.
        let layer = LayerPixels {
            meta: meta(0, 0, 1, 1, PixelFormat::Argb8888),
            pixels: vec![128, 128, 128, 128],
        };
        let out = compose(1, 1, &[layer]);
        // background B=0x20, G=0x18, R=0x10; out = 128 + bg/2 (rounded)
        assert_eq!(out[0], (128u32 + (0x20u32 * 127 + 127) / 255) as u8);
        assert_eq!(out[3], 0xFF);
    }

    #[test]
    fn malformed_layer_is_ignored() {
        let layer = LayerPixels {
            meta: meta(0, 0, 4, 4, PixelFormat::Xrgb8888),
            pixels: vec![1, 2, 3],
        };
        let out = compose(1, 1, &[layer]);
        assert_eq!(&out[0..4], &BACKGROUND);
    }
}
