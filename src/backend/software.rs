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

/// Integer, half-open rectangle in output coordinates. Coordinates are kept
/// in `i64` so layer positions plus dimensions cannot overflow; empty rects
/// have `x0 >= x1` or `y0 >= y1` (normalized to [`Rect::EMPTY`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
}

impl Rect {
    pub const EMPTY: Rect = Rect {
        x0: 0,
        y0: 0,
        x1: 0,
        y1: 0,
    };

    pub fn from_xywh(x: i64, y: i64, w: i64, h: i64) -> Rect {
        if w <= 0 || h <= 0 {
            return Self::EMPTY;
        }
        Rect {
            x0: x,
            y0: y,
            x1: x.saturating_add(w),
            y1: y.saturating_add(h),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.x0 >= self.x1 || self.y0 >= self.y1
    }

    pub fn width(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.x1 - self.x0
        }
    }

    pub fn height(&self) -> i64 {
        if self.is_empty() {
            0
        } else {
            self.y1 - self.y0
        }
    }

    pub fn union(self, other: Rect) -> Rect {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Rect {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }

    pub fn intersect(self, other: Rect) -> Rect {
        if self.is_empty() || other.is_empty() {
            return Self::EMPTY;
        }
        let x0 = self.x0.max(other.x0);
        let y0 = self.y0.max(other.y0);
        let x1 = self.x1.min(other.x1);
        let y1 = self.y1.min(other.y1);
        if x0 >= x1 || y0 >= y1 {
            Self::EMPTY
        } else {
            Rect { x0, y0, x1, y1 }
        }
    }

    /// True when `other` lies completely inside `self` (clipped to `self`).
    pub fn contains(self, other: Rect) -> bool {
        if other.is_empty() {
            return true;
        }
        if self.is_empty() {
            return false;
        }
        self.x0 <= other.x0 && self.y0 <= other.y0 && self.x1 >= other.x1 && self.y1 >= other.y1
    }

    pub fn clip_to(self, width: u32, height: u32) -> Rect {
        self.intersect(Rect::from_xywh(0, 0, width as i64, height as i64))
    }
}

/// Layer rectangle `(x, y, width, height)` from layer metadata.
pub fn layer_rect(meta: &LayerMeta) -> Rect {
    Rect::from_xywh(
        meta.x as i64,
        meta.y as i64,
        meta.width as i64,
        meta.height as i64,
    )
}

/// Rectangle of a valid opaque XRGB layer, or `None` for ARGB and malformed
/// (wrong pixel length / empty) layers. ARGB layers are never assumed opaque.
pub fn opaque_layer_rect(layer: &LayerView<'_>) -> Option<Rect> {
    if layer.meta.format != PixelFormat::Xrgb8888 {
        return None;
    }
    let expected = layer.meta.pixel_len()?;
    if expected == 0 || layer.pixels.len() != expected {
        return None;
    }
    let rect = layer_rect(&layer.meta);
    if rect.is_empty() {
        None
    } else {
        Some(rect)
    }
}

/// Safe sufficient occlusion test: true only when some layer in `higher`
/// (ordered above the changed layer) is a valid opaque XRGB layer whose rect
/// fully contains the (already clipped) damage rect.
pub fn covered_by_opaque_layer(higher: &[LayerView<'_>], damage: Rect) -> bool {
    if damage.is_empty() {
        return false;
    }
    higher
        .iter()
        .any(|layer| opaque_layer_rect(layer).is_some_and(|rect| rect.contains(damage)))
}

/// Persistent incremental composition buffer. The full-frame reference path
/// delegates to [`compose_views_into`]; the incremental path clears and
/// recomposites only the clipped damage rect. Both must produce byte-identical
/// frames for a consistent damage history.
#[derive(Clone, Debug, Default)]
pub struct FrameComposer {
    pub buffer: Vec<u8>,
    pub initialized: bool,
}

impl FrameComposer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Invalidate composition history; the next update must be full-frame.
    pub fn invalidate(&mut self) {
        self.initialized = false;
    }

    /// Fill the whole output with background and composite all layers in order.
    pub fn full(&mut self, width: u32, height: u32, layers: &[LayerView<'_>]) -> bool {
        ensure_frame_buffer(&mut self.buffer, width, height);
        let ok = compose_views_into(&mut self.buffer, width, height, layers);
        if ok {
            self.initialized = true;
        }
        ok
    }

    /// Recompute only `damage` (clipped to the output). Falls back to a full
    /// recomposition when history has been invalidated.
    pub fn damage(
        &mut self,
        width: u32,
        height: u32,
        layers: &[LayerView<'_>],
        damage: Rect,
    ) -> bool {
        if !self.initialized {
            return self.full(width, height, layers);
        }
        ensure_frame_buffer(&mut self.buffer, width, height);
        compose_damage_into(&mut self.buffer, width, height, layers, damage)
    }
}

/// Fill the background inside a half-open output rectangle.
fn fill_background_rect(out: &mut [u8], width: u32, region: Rect) {
    let mut pattern = [0u8; 16];
    for chunk in pattern.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&BACKGROUND);
    }
    let row_len = (region.x1 - region.x0) as usize * 4;
    for oy in region.y0..region.y1 {
        let row_start = ((oy as usize) * (width as usize) + region.x0 as usize) * 4;
        let row = &mut out[row_start..row_start + row_len];
        let mut i = 0usize;
        while i + 16 <= row_len {
            row[i..i + 16].copy_from_slice(&pattern);
            i += 16;
        }
        while i + 4 <= row_len {
            row[i..i + 4].copy_from_slice(&BACKGROUND);
            i += 4;
        }
    }
}

/// Copy one XRGB8888 row, forcing every output alpha byte to `0xFF` in the
/// same pass. `row_len` is always a multiple of 4 bytes (one pixel).
fn copy_xrgb_row_masked(out: &mut [u8], src: &[u8]) {
    debug_assert_eq!(out.len(), src.len());
    debug_assert_eq!(out.len() % 4, 0);
    const ALPHA_16: u128 = 0xFF00_0000_FF00_0000_FF00_0000_FF00_0000;
    const ALPHA_4: u32 = 0xFF00_0000;
    let len = out.len();
    let mut i = 0usize;
    while i + 16 <= len {
        let bytes: [u8; 16] = src[i..i + 16].try_into().expect("16-byte chunk");
        let masked = u128::from_le_bytes(bytes) | ALPHA_16;
        out[i..i + 16].copy_from_slice(&masked.to_le_bytes());
        i += 16;
    }
    while i + 4 <= len {
        let bytes: [u8; 4] = src[i..i + 4].try_into().expect("4-byte chunk");
        let masked = u32::from_le_bytes(bytes) | ALPHA_4;
        out[i..i + 4].copy_from_slice(&masked.to_le_bytes());
        i += 4;
    }
}

/// Incremental composition into a caller-owned buffer: clear the background
/// only inside `damage` (clipped to the output) unless a valid opaque XRGB
/// layer covers the whole region, then composite all layers clipped to that
/// region. Uses a masked row-copy fast path for opaque XRGB layers (forcing
/// the output alpha byte to `0xFF`).
pub fn compose_damage_into(
    out: &mut [u8],
    width: u32,
    height: u32,
    layers: &[LayerView<'_>],
    damage: Rect,
) -> bool {
    let out_len = (width as usize)
        .saturating_mul(height as usize)
        .saturating_mul(4);
    if out.len() != out_len {
        return false;
    }
    let region = damage.clip_to(width, height);
    if region.is_empty() {
        return true;
    }
    // The background is unobservable when a valid opaque XRGB layer covers
    // the entire clipped damage region: that layer (or a higher one) writes
    // every pixel in the region regardless of what is underneath it.
    let opaque_covers_region = layers
        .iter()
        .any(|layer| opaque_layer_rect(layer).is_some_and(|rect| rect.contains(region)));
    if !opaque_covers_region {
        fill_background_rect(out, width, region);
    }
    for layer in layers {
        composite_layer_in_region(out, width, height, layer, region);
    }
    true
}

fn composite_layer_in_region(
    out: &mut [u8],
    width: u32,
    height: u32,
    layer: &LayerView<'_>,
    region: Rect,
) {
    let lw = layer.meta.width as i64;
    let lh = layer.meta.height as i64;
    let expected = (lw as usize)
        .checked_mul(lh as usize)
        .and_then(|p| p.checked_mul(4))
        .unwrap_or(0);
    if expected == 0 || layer.pixels.len() != expected {
        return;
    }
    let start_x = layer.meta.x as i64;
    let start_y = layer.meta.y as i64;
    let output = Rect::from_xywh(0, 0, width as i64, height as i64);
    let clip = layer_rect(&layer.meta).intersect(output).intersect(region);
    if clip.is_empty() {
        return;
    }
    match layer.meta.format {
        PixelFormat::Xrgb8888 => {
            let sx0 = (clip.x0 - start_x) as usize;
            let sy0 = (clip.y0 - start_y) as usize;
            let row_bytes = (clip.x1 - clip.x0) as usize * 4;
            for oy in clip.y0..clip.y1 {
                let sy = sy0 + (oy - clip.y0) as usize;
                let src = (sy * (lw as usize) + sx0) * 4;
                let dst = ((oy as usize) * (width as usize) + clip.x0 as usize) * 4;
                copy_xrgb_row_masked(
                    &mut out[dst..dst + row_bytes],
                    &layer.pixels[src..src + row_bytes],
                );
            }
        }
        PixelFormat::Argb8888 => {
            for oy in clip.y0..clip.y1 {
                let sy = (oy - start_y) as usize;
                for ox in clip.x0..clip.x1 {
                    let sx = (ox - start_x) as usize;
                    let src = (sy * (lw as usize) + sx) * 4;
                    let dst = ((oy as usize) * (width as usize) + ox as usize) * 4;
                    let s = &layer.pixels[src..src + 4];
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
                            let blended = (s[c] as u32) + ((out[dst + c] as u32 * inv + 127) / 255);
                            out[dst + c] = blended.min(255) as u8;
                        }
                        out[dst + 3] = 0xFF;
                    }
                }
            }
        }
    }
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
    let out_w = width as i64;
    let out_h = height as i64;
    fill_background_rect(
        out,
        width,
        Rect {
            x0: 0,
            y0: 0,
            x1: out_w,
            y1: out_h,
        },
    );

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
        match layer.meta.format {
            PixelFormat::Xrgb8888 => {
                let sx0 = (clip_x0 - start_x) as usize;
                let row_bytes = (clip_x1 - clip_x0) as usize * 4;
                for oy in clip_y0..clip_y1 {
                    let sy = (oy - start_y) as usize;
                    let src = (sy * (lw as usize) + sx0) * 4;
                    let dst = ((oy as usize) * (width as usize) + clip_x0 as usize) * 4;
                    copy_xrgb_row_masked(
                        &mut out[dst..dst + row_bytes],
                        &layer.pixels[src..src + row_bytes],
                    );
                }
            }
            PixelFormat::Argb8888 => {
                for oy in clip_y0..clip_y1 {
                    let sy = (oy - start_y) as usize;
                    for ox in clip_x0..clip_x1 {
                        let sx = (ox - start_x) as usize;
                        let src = (sy * (lw as usize) + sx) * 4;
                        let dst = ((oy as usize) * (width as usize) + ox as usize) * 4;
                        let s = &layer.pixels[src..src + 4];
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
    use std::collections::BTreeMap;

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

    fn meta_id(id: u64, x: i32, y: i32, w: u32, h: u32, format: PixelFormat) -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: id,
            },
            generation: 1,
            width: w,
            height: h,
            x,
            y,
            format,
        }
    }

    fn solid_pixels(meta: &LayerMeta, value: u8) -> Vec<u8> {
        let n = meta.width as usize * meta.height as usize * 4;
        let mut v = Vec::with_capacity(n);
        for i in 0..(n / 4) {
            let a = if meta.format == PixelFormat::Argb8888 {
                ((i * 37 + 17) % 256) as u8
            } else {
                0xFF
            };
            v.extend_from_slice(&[
                value.wrapping_add(i as u8),
                value.wrapping_add((i * 3) as u8),
                value.wrapping_add((i * 7) as u8),
                a,
            ]);
        }
        v
    }

    #[test]
    fn rect_helpers_cover_union_intersect_clip_contains_empty() {
        let a = Rect::from_xywh(2, 3, 4, 5);
        assert_eq!((a.x0, a.y0, a.x1, a.y1), (2, 3, 6, 8));
        assert!(!a.is_empty());
        assert_eq!((a.width(), a.height()), (4, 5));
        assert!(Rect::from_xywh(0, 0, 0, 5).is_empty());
        assert!(Rect::from_xywh(0, 0, 5, 0).is_empty());
        assert!(Rect::from_xywh(0, 0, -1, 5).is_empty());
        assert_eq!(Rect::EMPTY.width(), 0);
        assert_eq!(Rect::EMPTY.height(), 0);

        let b = Rect::from_xywh(5, 1, 3, 4);
        assert_eq!(a.union(b), Rect::from_xywh(2, 1, 6, 7));
        assert_eq!(a.union(Rect::EMPTY), a);
        assert_eq!(Rect::EMPTY.union(a), a);
        assert_eq!(a.intersect(b), Rect::from_xywh(5, 3, 1, 2));
        assert_eq!(a.intersect(Rect::from_xywh(10, 10, 2, 2)), Rect::EMPTY);
        assert_eq!(a.intersect(Rect::EMPTY), Rect::EMPTY);

        assert!(a.contains(Rect::from_xywh(2, 3, 4, 5)));
        assert!(a.contains(Rect::from_xywh(3, 4, 1, 1)));
        assert!(a.contains(Rect::EMPTY));
        assert!(!a.contains(Rect::from_xywh(1, 3, 4, 5)));
        assert!(!Rect::EMPTY.contains(Rect::from_xywh(0, 0, 1, 1)));
        assert!(Rect::EMPTY.contains(Rect::EMPTY));

        assert_eq!(
            Rect::from_xywh(-2, -2, 6, 6).clip_to(4, 4),
            Rect::from_xywh(0, 0, 4, 4)
        );
        assert_eq!(
            Rect::from_xywh(-2, -2, 4, 4).clip_to(4, 4),
            Rect::from_xywh(0, 0, 2, 2)
        );
        assert!(Rect::from_xywh(10, 10, 2, 2).clip_to(4, 4).is_empty());
        assert_eq!(
            Rect::from_xywh(-5, -5, 100, 100).clip_to(4, 3),
            Rect::from_xywh(0, 0, 4, 3)
        );
        let huge = Rect::from_xywh(i64::MAX - 1, 0, 10, 1);
        assert!(huge.x1 >= i64::MAX - 1);
    }

    #[test]
    fn occlusion_requires_higher_valid_opaque_xrgb_covering_damage() {
        let damage = Rect::from_xywh(2, 2, 3, 3);
        let xrgb_pixels = vec![0u8; 10 * 10 * 4];
        let argb_pixels = vec![0u8; 10 * 10 * 4];
        let covering_xrgb = LayerView {
            meta: meta(0, 0, 10, 10, PixelFormat::Xrgb8888),
            pixels: &xrgb_pixels,
        };
        let covering_argb = LayerView {
            meta: meta(0, 0, 10, 10, PixelFormat::Argb8888),
            pixels: &argb_pixels,
        };
        assert!(opaque_layer_rect(&covering_xrgb).is_some());
        assert!(opaque_layer_rect(&covering_argb).is_none());
        assert!(covered_by_opaque_layer(&[covering_xrgb], damage));
        assert!(!covered_by_opaque_layer(&[covering_argb], damage));
        assert!(!covered_by_opaque_layer(&[], damage));
        assert!(!covered_by_opaque_layer(
            &[covering_xrgb],
            Rect::from_xywh(9, 9, 3, 3)
        ));

        let small = vec![0u8; 2 * 2 * 4];
        let small_xrgb = LayerView {
            meta: meta(0, 0, 2, 2, PixelFormat::Xrgb8888),
            pixels: &small,
        };
        assert!(!covered_by_opaque_layer(&[small_xrgb], damage));
        let malformed = LayerView {
            meta: meta(0, 0, 10, 10, PixelFormat::Xrgb8888),
            pixels: &xrgb_pixels[..10],
        };
        assert!(opaque_layer_rect(&malformed).is_none());
        assert!(!covered_by_opaque_layer(&[malformed], damage));
    }

    #[test]
    fn incremental_damage_matches_full_oracle_across_scene_sequence() {
        const W: u32 = 10;
        const H: u32 = 8;
        let mut scene: BTreeMap<SurfaceKey, LayerPixels> = BTreeMap::new();
        let mut composer = FrameComposer::new();
        let damage_for = |old: Option<Rect>, new: Option<Rect>| -> Rect {
            old.unwrap_or(Rect::EMPTY).union(new.unwrap_or(Rect::EMPTY))
        };

        let apply = |scene: &mut BTreeMap<SurfaceKey, LayerPixels>,
                     composer: &mut FrameComposer,
                     surface: SurfaceKey,
                     new_layer: Option<LayerPixels>| {
            let old_rect = scene.get(&surface).map(|l| layer_rect(&l.meta));
            let new_rect = new_layer.as_ref().map(|l| layer_rect(&l.meta));
            match new_layer {
                Some(layer) => {
                    scene.insert(surface, layer);
                }
                None => {
                    scene.remove(&surface);
                }
            }
            let views: Vec<LayerView<'_>> = scene
                .values()
                .map(|l| LayerView {
                    meta: l.meta,
                    pixels: &l.pixels,
                })
                .collect();
            let damage = damage_for(old_rect, new_rect).clip_to(W, H);
            assert!(composer.damage(W, H, &views, damage));
            let oracle = compose_views(W, H, &views);
            assert_eq!(composer.buffer, oracle, "damage mismatch");
        };

        // Initial opaque XRGB layer.
        let m_a = meta_id(1, 0, 0, 4, 4, PixelFormat::Xrgb8888);
        let a = LayerPixels {
            meta: m_a,
            pixels: solid_pixels(&m_a, 11),
        };
        apply(&mut scene, &mut composer, m_a.surface, Some(a));

        // Semi-transparent ARGB layer overlapping A.
        let m_b = meta_id(2, 2, 2, 4, 4, PixelFormat::Argb8888);
        let b = LayerPixels {
            meta: m_b,
            pixels: solid_pixels(&m_b, 71),
        };
        apply(&mut scene, &mut composer, m_b.surface, Some(b));

        // Move/resize the ARGB layer to negative coordinates and back.
        let m_b2 = meta_id(2, -1, 1, 3, 5, PixelFormat::Argb8888);
        let b2 = LayerPixels {
            meta: m_b2,
            pixels: solid_pixels(&m_b2, 19),
        };
        apply(&mut scene, &mut composer, m_b2.surface, Some(b2));

        // Add an opaque XRGB layer extending beyond the output on all sides.
        let m_c = meta_id(3, -2, -2, 8, 8, PixelFormat::Xrgb8888);
        let c = LayerPixels {
            meta: m_c,
            pixels: solid_pixels(&m_c, 133),
        };
        apply(&mut scene, &mut composer, m_c.surface, Some(c));

        // Resize the bottom layer.
        let m_a2 = meta_id(1, 1, 1, 6, 3, PixelFormat::Xrgb8888);
        let a2 = LayerPixels {
            meta: m_a2,
            pixels: solid_pixels(&m_a2, 201),
        };
        apply(&mut scene, &mut composer, m_a2.surface, Some(a2));

        // Add a malformed layer (wrong pixel length): ignored by both paths.
        let m_d = meta_id(4, 0, 0, 3, 3, PixelFormat::Xrgb8888);
        let d = LayerPixels {
            meta: m_d,
            pixels: vec![1, 2, 3, 4],
        };
        apply(&mut scene, &mut composer, m_d.surface, Some(d));

        // Update the malformed layer to a valid ARGB layer.
        let m_d2 = meta_id(4, 0, 0, 3, 3, PixelFormat::Argb8888);
        let d2 = LayerPixels {
            meta: m_d2,
            pixels: solid_pixels(&m_d2, 37),
        };
        apply(&mut scene, &mut composer, m_d2.surface, Some(d2));

        // Move C completely out of the output; clipped damage is empty.
        let m_c2 = meta_id(3, 50, 50, 2, 2, PixelFormat::Xrgb8888);
        let c2 = LayerPixels {
            meta: m_c2,
            pixels: solid_pixels(&m_c2, 77),
        };
        apply(&mut scene, &mut composer, m_c2.surface, Some(c2));

        // Remove B, then D, then the off-screen C.
        apply(&mut scene, &mut composer, m_b2.surface, None);
        apply(&mut scene, &mut composer, m_d2.surface, None);
        apply(&mut scene, &mut composer, m_c2.surface, None);

        // Invalidation forces a full recomposition (Hello/recovery path).
        composer.invalidate();
        let views: Vec<LayerView<'_>> = scene
            .values()
            .map(|l| LayerView {
                meta: l.meta,
                pixels: &l.pixels,
            })
            .collect();
        assert!(composer.damage(W, H, &views, Rect::EMPTY));
        let oracle = compose_views(W, H, &views);
        assert_eq!(composer.buffer, oracle);
    }

    #[test]
    fn xrgb_row_copy_forces_output_alpha_ff() {
        let mut composer = FrameComposer::new();
        assert!(composer.full(4, 2, &[]));
        // Source XRGB pixels carry non-0xFF alpha bytes; output must force 0xFF.
        let pixels = vec![10, 20, 30, 0x12, 40, 50, 60, 0x00];
        let meta = meta(1, 0, 2, 1, PixelFormat::Xrgb8888);
        let layer = LayerView {
            meta,
            pixels: &pixels,
        };
        let damage = Rect::from_xywh(1, 0, 2, 1);
        assert!(composer.damage(4, 2, &[layer], damage));
        for x in 0..4 {
            let base = x * 4;
            assert_eq!(composer.buffer[base + 3], 0xFF, "alpha not forced at x={x}");
        }
        assert_eq!(&composer.buffer[4..8], &[10, 20, 30, 0xFF]);
        assert_eq!(&composer.buffer[8..12], &[40, 50, 60, 0xFF]);
        // Untouched row stays background.
        assert_eq!(&composer.buffer[0..4], &BACKGROUND);
        assert_eq!(&composer.buffer[12..16], &BACKGROUND);
        assert_eq!(composer.buffer, compose_views(4, 2, &[layer]));
    }

    #[test]
    fn removal_clears_background_only_inside_damage_rect() {
        const W: u32 = 8;
        const H: u32 = 8;
        let lower_meta = meta_id(1, 4, 4, 2, 2, PixelFormat::Xrgb8888);
        let lower = LayerPixels {
            meta: lower_meta,
            pixels: solid_pixels(&lower_meta, 50),
        };
        let upper_meta = meta_id(2, 2, 2, 4, 4, PixelFormat::Xrgb8888);
        let upper = LayerPixels {
            meta: upper_meta,
            pixels: solid_pixels(&upper_meta, 200),
        };
        let mut composer = FrameComposer::new();
        let layers = [lower.clone(), upper.clone()];
        let views: Vec<LayerView<'_>> = layers
            .iter()
            .map(|l| LayerView {
                meta: l.meta,
                pixels: &l.pixels,
            })
            .collect();
        assert!(composer.full(W, H, &views));
        assert_eq!(composer.buffer, compose(W, H, &layers));

        let remaining = [lower.clone()];
        let views: Vec<LayerView<'_>> = remaining
            .iter()
            .map(|l| LayerView {
                meta: l.meta,
                pixels: &l.pixels,
            })
            .collect();
        let damage = layer_rect(&upper_meta);
        assert!(composer.damage(W, H, &views, damage));
        assert_eq!(composer.buffer, compose(W, H, &remaining));
        // (2,2) was only covered by upper -> back to background.
        let bg_idx = (2 * W as usize + 2) * 4;
        assert_eq!(&composer.buffer[bg_idx..bg_idx + 4], &BACKGROUND);
        // (4,4) was covered by upper over lower -> lower is revealed again.
        let low_idx = (4 * W as usize + 4) * 4;
        assert_eq!(&composer.buffer[low_idx..low_idx + 4], &lower.pixels[0..4]);
        // A pixel outside the damage rect remains background.
        let out_idx = (W as usize + 1) * 4;
        assert_eq!(&composer.buffer[out_idx..out_idx + 4], &BACKGROUND);
    }
}
