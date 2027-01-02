//! Deterministic software composition for the M0 headless worker.
#![deny(unsafe_code)]

use crate::core::damage::bound_damage_rects;
use crate::core::{IpcRect, PixelFormat, MAX_DAMAGE_RECTS, MAX_OUTPUT_DIM};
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

fn checked_frame_len(width: u32, height: u32) -> Option<usize> {
    if !crate::core::output_frame_fits(width, height) {
        return None;
    }
    crate::core::output_frame_bytes(width, height)
}

/// Ensure a reusable frame buffer has exactly `width*height*4` bytes within
/// the output frame resource bound. Returns false without allocating when the
/// geometry exceeds `MAX_OUTPUT_DIM`/`MAX_OUTPUT_FRAME_BYTES` or overflows.
pub fn ensure_frame_buffer(buf: &mut Vec<u8>, width: u32, height: u32) -> bool {
    let Some(out_len) = checked_frame_len(width, height) else {
        return false;
    };
    buf.resize(out_len, 0);
    true
}

/// Compose layers in the given order (bottom to top) into an XRGB8888 frame.
/// Layers are clipped to the output; malformed layer buffers are ignored.
pub fn compose_views(width: u32, height: u32, layers: &[LayerView<'_>]) -> Vec<u8> {
    compose_views_with_background(width, height, layers, BACKGROUND)
}

/// Compose layers over an explicit XRGB background color.
pub fn compose_views_with_background(
    width: u32,
    height: u32,
    layers: &[LayerView<'_>],
    background: [u8; 4],
) -> Vec<u8> {
    let Some(out_len) = checked_frame_len(width, height) else {
        return Vec::new();
    };
    let mut out = vec![0u8; out_len];
    let ok = compose_views_into_with_background(&mut out, width, height, layers, background);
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

fn meta_clip(meta: &LayerMeta) -> Option<Rect> {
    (!meta.clip.is_none()).then(|| {
        Rect::from_xywh(
            i64::from(meta.clip.x),
            i64::from(meta.clip.y),
            i64::from(meta.clip.width),
            i64::from(meta.clip.height),
        )
    })
}

/// Destination pixels covered by valid source pixels, clipped to the tile and
/// optional clip rectangle. `src_x/src_y` is the buffer source at the tile
/// origin (window geometry coordinates relative to the buffer). A non-zero
/// `src_width/src_height` is a declared viewport source span scaled onto the
/// whole destination tile.
fn content_rect(meta: &LayerMeta) -> Rect {
    let tile = Rect::from_xywh(
        i64::from(meta.x),
        i64::from(meta.y),
        i64::from(meta.tile_width),
        i64::from(meta.tile_height),
    );
    let rect = if meta.src_width != 0 {
        tile
    } else {
        tile.intersect(Rect::from_xywh(
            i64::from(meta.x) - i64::from(meta.src_x),
            i64::from(meta.y) - i64::from(meta.src_y),
            i64::from(meta.width),
            i64::from(meta.height),
        ))
    };
    match meta_clip(meta) {
        Some(clip) => rect.intersect(clip),
        None => rect,
    }
}

/// Effective drawn layer rectangle: content plus solid border ring, bounded
/// to the output by callers. In unmanaged mode the tile equals the source.
pub fn layer_rect(meta: &LayerMeta) -> Rect {
    let bw = i64::from(meta.border.width);
    if bw == 0 {
        return content_rect(meta);
    }
    let rect = Rect::from_xywh(
        i64::from(meta.x) - bw,
        i64::from(meta.y) - bw,
        i64::from(meta.tile_width) + 2 * bw,
        i64::from(meta.tile_height) + 2 * bw,
    );
    match meta_clip(meta) {
        Some(clip) => rect.intersect(clip),
        None => rect,
    }
}

/// Rectangle of a valid opaque XRGB layer, or `None` for ARGB, non-opaque
/// opacity and malformed (wrong pixel length / empty) layers. ARGB layers are
/// never assumed opaque.
pub fn opaque_layer_rect(layer: &LayerView<'_>) -> Option<Rect> {
    if layer.meta.format != PixelFormat::Xrgb8888 || layer.meta.opacity != 1000 {
        return None;
    }
    let expected = layer.meta.pixel_len()?;
    if expected == 0 || layer.pixels.len() != expected {
        return None;
    }
    let drawn_ok = layer.meta.src_width != 0
        || (i64::from(layer.meta.width) - i64::from(layer.meta.src_x)
            >= i64::from(layer.meta.tile_width)
            && i64::from(layer.meta.height) - i64::from(layer.meta.src_y)
                >= i64::from(layer.meta.tile_height)
            && layer.meta.src_x >= 0
            && layer.meta.src_y >= 0);
    if (layer.meta.border.width > 0 || !layer.meta.clip.is_none()) && !drawn_ok {
        return None;
    }
    let rect = layer_rect(&layer.meta);
    if rect.is_empty() {
        None
    } else {
        Some(rect)
    }
}

fn dim_channel(value: u8, keep: u32) -> u8 {
    ((u32::from(value) * keep + 127) / 255) as u8
}

fn dim_color(color: [u8; 4], dim: u8) -> [u8; 4] {
    let keep = 255 - u32::from(dim);
    [
        dim_channel(color[0], keep),
        dim_channel(color[1], keep),
        dim_channel(color[2], keep),
        color[3],
    ]
}

/// Blend a solid source color over one output rect with bounded opacity
/// (`out = round((src * milli + dst * (1000 - milli)) / 1000)` per BGR channel).
fn blend_solid_in_region(
    out: &mut [u8],
    width: u32,
    region: Rect,
    color: [u8; 4],
    opacity_milli: u16,
) {
    if opacity_milli >= 1000 {
        fill_background_rect(out, width, region, color);
        return;
    }
    let m = u32::from(opacity_milli);
    let inv = 1000 - m;
    for oy in region.y0..region.y1 {
        let row = ((oy as usize) * (width as usize) + region.x0 as usize) * 4;
        for p in out[row..row + (region.x1 - region.x0) as usize * 4]
            .as_chunks_mut::<4>()
            .0
        {
            for c in 0..3 {
                p[c] = ((u32::from(color[c]) * m + u32::from(p[c]) * inv + 500) / 1000) as u8;
            }
            p[3] = 0xFF;
        }
    }
}

fn composite_border_in_region(
    out: &mut [u8],
    width: u32,
    height: u32,
    meta: &LayerMeta,
    region: Rect,
) {
    let bw = i64::from(meta.border.width);
    if bw == 0 || meta.tile_width == 0 || meta.tile_height == 0 {
        return;
    }
    let clip = meta_clip(meta);
    let rgb = meta.border.rgb;
    let color = dim_color(
        [
            (rgb & 0xFF) as u8,
            ((rgb >> 8) & 0xFF) as u8,
            ((rgb >> 16) & 0xFF) as u8,
            0xFF,
        ],
        meta.dim,
    );
    let x0 = i64::from(meta.x);
    let y0 = i64::from(meta.y);
    let x1 = x0 + i64::from(meta.tile_width);
    let y1 = y0 + i64::from(meta.tile_height);
    for (bx0, by0, bx1, by1) in [
        (x0 - bw, y0 - bw, x1 + bw, y0),
        (x0 - bw, y1, x1 + bw, y1 + bw),
        (x0 - bw, y0, x0, y1),
        (x1, y0, x1 + bw, y1),
    ] {
        let mut band = Rect {
            x0: bx0,
            y0: by0,
            x1: bx1,
            y1: by1,
        }
        .clip_to(width, height)
        .intersect(region);
        if let Some(clip) = clip {
            band = band.intersect(clip);
        }
        if !band.is_empty() {
            blend_solid_in_region(out, width, band, color, meta.opacity);
        }
    }
}

fn rect_to_ipc(rect: Rect) -> Option<IpcRect> {
    IpcRect::from_xyxy(rect.x0, rect.y0, rect.x1, rect.y1)
}

fn rects_to_bounded_ipc(rects: &[Rect], width: u32, height: u32) -> Vec<IpcRect> {
    let mut out = Vec::with_capacity(rects.len().min(MAX_DAMAGE_RECTS));
    for rect in rects {
        if let Some(rect) = rect_to_ipc(rect.clip_to(width, height)) {
            out.push(rect);
        }
    }
    bound_damage_rects(out)
}

/// Validate and union an output-space damage hint, clipped to the output.
/// Returns `None` when the hint is empty, malformed or entirely off-output.
pub fn sanitize_damage_hint(damage: &[IpcRect], width: u32, height: u32) -> Option<Rect> {
    if damage.is_empty() {
        return None;
    }
    let mut out = Rect::EMPTY;
    for rect in damage {
        if !rect.validate(MAX_OUTPUT_DIM) {
            return None;
        }
        let rect = Rect::from_xywh(
            i64::from(rect.x),
            i64::from(rect.y),
            i64::from(rect.width),
            i64::from(rect.height),
        )
        .clip_to(width, height);
        if !rect.is_empty() {
            out = out.union(rect);
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Map validated surface-local client damage into output coordinates through
/// the exact layer placement the compositor renders with: source origin
/// `(x - src_x, y - src_y)`, 1:1 source pixels, clipped by the layer content
/// rectangle (tile, source extent and optional destination clip) and output.
/// Solid border pixels are compositor decoration, not client content.
pub fn map_surface_damage(
    meta: &LayerMeta,
    damage: &[IpcRect],
    width: u32,
    height: u32,
) -> Vec<IpcRect> {
    if meta.width == 0 || meta.height == 0 || meta.src_width != 0 || damage.is_empty() {
        // Viewport-scaled layers report the full layer rectangle as damage
        // (conservative: surface damage is not inverse-mapped through the
        // source scaling); callers fall back to the layer rect on empty.
        return Vec::new();
    }
    let content = content_rect(meta);
    let output = Rect::from_xywh(0, 0, i64::from(width), i64::from(height));
    let origin_x = i64::from(meta.x) - i64::from(meta.src_x);
    let origin_y = i64::from(meta.y) - i64::from(meta.src_y);
    let mut out = Vec::with_capacity(damage.len().min(MAX_DAMAGE_RECTS));
    for rect in damage {
        let Some(surface) = rect.clipped_to(meta.width, meta.height) else {
            continue;
        };
        let mapped = Rect::from_xywh(
            origin_x.saturating_add(i64::from(surface.x)),
            origin_y.saturating_add(i64::from(surface.y)),
            i64::from(surface.width),
            i64::from(surface.height),
        )
        .intersect(content)
        .intersect(output);
        if let Some(rect) = rect_to_ipc(mapped) {
            out.push(rect);
        }
    }
    bound_damage_rects(out)
}

/// True when two layer metas have identical placement and presentation style.
/// Snapshot identity, generation and stack index are compared separately.
pub fn placement_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
    a.surface == b.surface
        && a.width == b.width
        && a.height == b.height
        && a.x == b.x
        && a.y == b.y
        && a.tile_width == b.tile_width
        && a.tile_height == b.tile_height
        && a.format == b.format
        && a.border == b.border
        && a.src_x == b.src_x
        && a.src_y == b.src_y
        && a.src_width == b.src_width
        && a.src_height == b.src_height
        && a.clip == b.clip
        && a.dim == b.dim
        && a.opacity == b.opacity
}

/// True when two layer metas describe identical content and placement (stack
/// index excluded; scene order is tracked separately).
pub fn layer_meta_content_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
    a.surface == b.surface
        && a.snapshot == b.snapshot
        && a.generation == b.generation
        && placement_eq(a, b)
}

/// Result of comparing two ordered visible scenes for damage derivation.
#[derive(Clone, Debug, Default)]
pub struct SceneChanges {
    /// Relative order of surfaces present in both scenes changed.
    pub order_changed: bool,
    /// Layer dim maximum changed (affects the whole background).
    pub full_output: bool,
    /// Old/new layer rectangles for removals, additions and placement/style
    /// changes (including border, opacity, clip and geometry).
    pub fixed: Vec<Rect>,
    /// Layers whose placement is stable and only snapshot content changed.
    pub content_only: Vec<LayerMeta>,
    pub changed: bool,
}

/// Compare old/new ordered scenes and classify each change. Relative order
/// ignores additions/removals (those are fixed damage rectangles), matching the
/// worker's scene damage contract.
pub fn scene_changes(old: &[LayerMeta], new: &[LayerMeta]) -> SceneChanges {
    let mut changes = SceneChanges::default();
    let old_common: Vec<_> = old
        .iter()
        .filter(|o| new.iter().any(|n| n.surface == o.surface))
        .map(|o| o.surface)
        .collect();
    let new_common: Vec<_> = new
        .iter()
        .filter(|n| old.iter().any(|o| o.surface == n.surface))
        .map(|n| n.surface)
        .collect();
    changes.order_changed = old_common != new_common;
    let old_dim = old.iter().map(|layer| layer.dim).max();
    let new_dim = new.iter().map(|layer| layer.dim).max();
    changes.full_output = old_dim != new_dim;
    for old_layer in old {
        if !new.iter().any(|n| n.surface == old_layer.surface) {
            changes.fixed.push(layer_rect(old_layer));
        }
    }
    for new_layer in new {
        match old.iter().find(|o| o.surface == new_layer.surface) {
            None => changes.fixed.push(layer_rect(new_layer)),
            Some(old_layer) if layer_meta_content_eq(old_layer, new_layer) => {}
            Some(old_layer) if placement_eq(old_layer, new_layer) => {
                changes.content_only.push(*new_layer);
            }
            Some(old_layer) => {
                changes.fixed.push(layer_rect(old_layer));
                changes.fixed.push(layer_rect(new_layer));
            }
        }
    }
    changes.changed = changes.order_changed
        || changes.full_output
        || !changes.fixed.is_empty()
        || !changes.content_only.is_empty();
    changes
}

/// Output-space damage for one present/scene layer. Content-only updates use
/// the mapped client damage; anything else (new layer, geometry, border,
/// opacity, clip or source change, or an empty mapped damage set) falls back
/// to the full old/new layer rectangle union.
pub fn single_layer_damage(
    old: Option<&LayerMeta>,
    new: &LayerMeta,
    surface_damage: &[IpcRect],
    width: u32,
    height: u32,
) -> Vec<IpcRect> {
    if let Some(old) = old {
        if layer_meta_content_eq(old, new) {
            return Vec::new();
        }
        if placement_eq(old, new) {
            let mapped = map_surface_damage(new, surface_damage, width, height);
            if !mapped.is_empty() {
                return mapped;
            }
        }
        return rects_to_bounded_ipc(&[layer_rect(old), layer_rect(new)], width, height);
    }
    rects_to_bounded_ipc(&[layer_rect(new)], width, height)
}

/// Output-space damage for a complete scene update given per-snapshot surface
/// damage. Removals and placement changes always keep full old/new rectangles;
/// order changes and dim-max changes fall back to a complete conservative set.
pub fn scene_damage_from<F>(
    old: &[LayerMeta],
    new: &[LayerMeta],
    damage_for: F,
    width: u32,
    height: u32,
) -> Vec<IpcRect>
where
    F: Fn(&LayerMeta) -> Vec<IpcRect>,
{
    let changes = scene_changes(old, new);
    if !changes.changed {
        return Vec::new();
    }
    if changes.order_changed {
        let mut rects = Vec::with_capacity(old.len() + new.len());
        rects.extend(old.iter().map(layer_rect));
        rects.extend(new.iter().map(layer_rect));
        return rects_to_bounded_ipc(&rects, width, height);
    }
    if changes.full_output {
        return rects_to_bounded_ipc(
            &[Rect::from_xywh(0, 0, i64::from(width), i64::from(height))],
            width,
            height,
        );
    }
    let mut out = rects_to_bounded_ipc(&changes.fixed, width, height);
    for layer in &changes.content_only {
        let mapped = map_surface_damage(layer, &damage_for(layer), width, height);
        if mapped.is_empty() {
            out.extend(rects_to_bounded_ipc(&[layer_rect(layer)], width, height));
        } else {
            out.extend(mapped);
        }
    }
    bound_damage_rects(out)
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
#[derive(Clone, Debug)]
pub struct FrameComposer {
    pub buffer: Vec<u8>,
    pub initialized: bool,
    pub background: [u8; 4],
}

impl Default for FrameComposer {
    fn default() -> Self {
        Self {
            buffer: Vec::new(),
            initialized: false,
            background: BACKGROUND,
        }
    }
}

impl FrameComposer {
    pub fn new() -> Self {
        Self::default()
    }

    /// New composer with an explicit XRGB background color (theme root).
    pub fn with_background(background: [u8; 4]) -> Self {
        Self {
            buffer: Vec::new(),
            initialized: false,
            background,
        }
    }

    /// Invalidate composition history; the next update must be full-frame.
    pub fn invalidate(&mut self) {
        self.initialized = false;
    }

    /// Fill the whole output with background and composite all layers in order.
    pub fn full(&mut self, width: u32, height: u32, layers: &[LayerView<'_>]) -> bool {
        if !ensure_frame_buffer(&mut self.buffer, width, height) {
            return false;
        }
        let ok = compose_views_into_with_background(
            &mut self.buffer,
            width,
            height,
            layers,
            self.background,
        );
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
        if !ensure_frame_buffer(&mut self.buffer, width, height) {
            return false;
        }
        compose_damage_into_with_background(
            &mut self.buffer,
            width,
            height,
            layers,
            damage,
            self.background,
        )
    }
}

/// Fill the background inside a half-open output rectangle.
fn fill_background_rect(out: &mut [u8], width: u32, region: Rect, background: [u8; 4]) {
    let mut pattern = [0u8; 16];
    for chunk in pattern.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&background);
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
            row[i..i + 4].copy_from_slice(&background);
            i += 4;
        }
    }
}

/// Copy one XRGB8888 row, forcing every output alpha byte to `0xFF` and
/// applying the layer's optional black-overlay dim and bounded opacity in the
/// same pass (`out = round((dim(src) * milli + dst * (1000 - milli))/1000)`).
fn copy_xrgb_row_masked(out: &mut [u8], src: &[u8], dim: u8, opacity_milli: u16) {
    debug_assert_eq!(out.len(), src.len());
    debug_assert_eq!(out.len() % 4, 0);
    if opacity_milli < 1000 {
        let keep = 255 - u32::from(dim);
        let m = u32::from(opacity_milli);
        let inv = 1000 - m;
        for (d, s) in out
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(src.as_chunks::<4>().0)
        {
            for c in 0..3 {
                let sv = if dim != 0 {
                    dim_channel(s[c], keep)
                } else {
                    s[c]
                };
                d[c] = ((u32::from(sv) * m + u32::from(d[c]) * inv + 500) / 1000) as u8;
            }
            d[3] = 0xFF;
        }
        return;
    }
    if dim != 0 {
        let keep = 255 - u32::from(dim);
        let chunks = out.as_chunks_mut::<4>().0.iter_mut();
        for (d, s) in chunks.zip(src.as_chunks::<4>().0) {
            (0..3).for_each(|i| d[i] = dim_channel(s[i], keep));
            d[3] = 0xFF;
        }
        return;
    }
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
    compose_damage_into_with_background(out, width, height, layers, damage, BACKGROUND)
}

/// Render damage over an explicit XRGB background color.
pub fn compose_damage_into_with_background(
    out: &mut [u8],
    width: u32,
    height: u32,
    layers: &[LayerView<'_>],
    damage: Rect,
    background: [u8; 4],
) -> bool {
    let Some(out_len) = checked_frame_len(width, height) else {
        return false;
    };
    if out.len() != out_len {
        return false;
    }
    let region = damage.clip_to(width, height);
    if region.is_empty() {
        return true;
    }
    let dim = layers.iter().map(|l| l.meta.dim).max().unwrap_or(0);
    let background = dim_color(background, dim);
    // The background is unobservable when a valid opaque XRGB layer covers
    // the entire clipped damage region: that layer (or a higher one) writes
    // every pixel in the region regardless of what is underneath it.
    let opaque_covers_region = layers
        .iter()
        .any(|layer| opaque_layer_rect(layer).is_some_and(|rect| rect.contains(region)));
    if !opaque_covers_region {
        fill_background_rect(out, width, region, background);
    }
    for layer in layers {
        composite_layer_in_region(out, width, height, layer, region);
    }
    true
}

/// Blend one sampled source pixel into `out[dst..dst + 4]` with the layer's
/// dim and opacity (shared by premultiplied ARGB and opaque XRGB sources).
fn blend_pixel(out: &mut [u8], dst: usize, mut s: [u8; 4], dim: u8, opacity: u16) {
    if dim != 0 {
        let keep = 255 - u32::from(dim);
        for channel in &mut s[..3] {
            *channel = dim_channel(*channel, keep);
        }
    }
    let (a, opacity32) = (s[3] as u32, u32::from(opacity));
    let a_scaled = u64::from(a) * u64::from(opacity32);
    if a_scaled == 0 {
        return;
    }
    if a == 255 && opacity32 == 1000 {
        out[dst..dst + 4].copy_from_slice(&[s[0], s[1], s[2], 0xFF]);
        return;
    }
    // Premultiplied ARGB with opacity: source contribution is
    // `s * opacity / 1000`, destination is attenuated by
    // `(1 - a*m/255000)`; combined denominator 255000.
    let dest_keep = 255_000 - a_scaled;
    for c in 0..3 {
        let src_num = u64::from(s[c]) * u64::from(opacity32) * 255;
        let dst_num = u64::from(out[dst + c]) * dest_keep;
        out[dst + c] = ((src_num + dst_num + 127_500) / 255_000).min(255) as u8;
    }
    out[dst + 3] = 0xFF;
}

fn composite_layer_in_region(
    out: &mut [u8],
    width: u32,
    height: u32,
    layer: &LayerView<'_>,
    region: Rect,
) {
    let meta = &layer.meta;
    let (lw, lh) = (meta.width as i64, meta.height as i64);
    let expected = (lw as usize)
        .checked_mul(lh as usize)
        .and_then(|p| p.checked_mul(4))
        .unwrap_or(0);
    if expected == 0 || layer.pixels.len() != expected {
        return;
    }
    composite_border_in_region(out, width, height, meta, region);
    let output = Rect::from_xywh(0, 0, width as i64, height as i64);
    let clip = content_rect(meta).intersect(output).intersect(region);
    if clip.is_empty() {
        return;
    }
    // Nearest-neighbour source sampling `src_x + floor(rel * span / tile)`:
    // legacy layers use span == tile (exactly the 1:1 crop mapping), viewport
    // layers use the declared source span mapped onto the destination tile.
    let (span_w, span_h) = if meta.src_width != 0 {
        (i64::from(meta.src_width), i64::from(meta.src_height))
    } else {
        (i64::from(meta.tile_width), i64::from(meta.tile_height))
    };
    let sample_x = |ox: i64| {
        (i64::from(meta.src_x) + ((ox - i64::from(meta.x)) * span_w) / i64::from(meta.tile_width))
            as usize
    };
    let sample_y = |oy: i64| {
        (i64::from(meta.src_y) + ((oy - i64::from(meta.y)) * span_h) / i64::from(meta.tile_height))
            as usize
    };
    let direct = span_w == i64::from(meta.tile_width) && span_h == i64::from(meta.tile_height);
    let row_bytes = (clip.x1 - clip.x0) as usize * 4;
    match meta.format {
        PixelFormat::Xrgb8888 if direct => {
            let sx0 = sample_x(clip.x0);
            for oy in clip.y0..clip.y1 {
                let src = (sample_y(oy) * lw as usize + sx0) * 4;
                let dst = ((oy as usize) * (width as usize) + clip.x0 as usize) * 4;
                copy_xrgb_row_masked(
                    &mut out[dst..dst + row_bytes],
                    &layer.pixels[src..src + row_bytes],
                    meta.dim,
                    meta.opacity,
                );
            }
        }
        PixelFormat::Xrgb8888 => {
            let mut row = vec![0u8; row_bytes];
            for oy in clip.y0..clip.y1 {
                let sy = sample_y(oy);
                for (index, ox) in (clip.x0..clip.x1).enumerate() {
                    let src = (sy * lw as usize + sample_x(ox)) * 4;
                    row[index * 4..index * 4 + 4].copy_from_slice(&layer.pixels[src..src + 4]);
                }
                let dst = ((oy as usize) * (width as usize) + clip.x0 as usize) * 4;
                copy_xrgb_row_masked(&mut out[dst..dst + row_bytes], &row, meta.dim, meta.opacity);
            }
        }
        PixelFormat::Argb8888 => {
            for oy in clip.y0..clip.y1 {
                let sy = sample_y(oy);
                for ox in clip.x0..clip.x1 {
                    let src = (sy * lw as usize + sample_x(ox)) * 4;
                    let pixel: [u8; 4] =
                        layer.pixels[src..src + 4].try_into().expect("4-byte pixel");
                    let dst = ((oy as usize) * (width as usize) + ox as usize) * 4;
                    blend_pixel(out, dst, pixel, meta.dim, meta.opacity);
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
    compose_views_into_with_background(out, width, height, layers, BACKGROUND)
}

/// Compose into a caller-owned reusable frame buffer over an explicit XRGB
/// background color. Returns false if `out` does not have exactly
/// `width*height*4` bytes.
pub fn compose_views_into_with_background(
    out: &mut [u8],
    width: u32,
    height: u32,
    layers: &[LayerView<'_>],
    background: [u8; 4],
) -> bool {
    compose_damage_into_with_background(
        out,
        width,
        height,
        layers,
        Rect::from_xywh(0, 0, i64::from(width), i64::from(height)),
        background,
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::core::{ClipRect, ConnectionId, SurfaceKey};
    use crate::ipc::LayerMeta;

    fn meta(x: i32, y: i32, w: u32, h: u32, format: PixelFormat) -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 1,
            },
            snapshot: crate::core::SnapshotId(1),
            generation: 1,
            width: w,
            height: h,
            x,
            y,
            tile_width: w,
            tile_height: h,
            format,
            stack: 0,
            border: crate::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: ClipRect::NONE,
            dim: 0,
            opacity: 1000,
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

    fn blend_oracle(src: [u8; 4], dst: [u8; 4], milli: u16) -> [u8; 4] {
        let m = u32::from(milli);
        let inv = 1000 - m;
        [
            ((u32::from(src[0]) * m + u32::from(dst[0]) * inv + 500) / 1000) as u8,
            ((u32::from(src[1]) * m + u32::from(dst[1]) * inv + 500) / 1000) as u8,
            ((u32::from(src[2]) * m + u32::from(dst[2]) * inv + 500) / 1000) as u8,
            0xFF,
        ]
    }

    #[test]
    fn xrgb_opacity_blends_exactly_with_dim_border_and_damage() {
        let color = [0x80, 0x40, 0x20, 0xFF];
        let mut m = meta(0, 0, 2, 2, PixelFormat::Xrgb8888);
        m.opacity = 985;
        m.dim = 51;
        m.border.width = 1;
        m.border.rgb = 0x33ccff;
        let layer = LayerPixels {
            meta: m,
            pixels: color.repeat(4),
        };
        let out = compose(4, 4, std::slice::from_ref(&layer));
        let background = dim_color(BACKGROUND, 51);
        let dimmed = dim_color(color, 51);
        let content = blend_oracle(dimmed, background, 985);
        let border_rgb = dim_color([0xff, 0xcc, 0x33, 0xFF], 51);
        let border = blend_oracle(border_rgb, background, 985);
        // Content occupies (0,0)-(2,2); border ring is visible on the right
        // (x=2) and bottom (y=2); outside remains dimmed background.
        let pixel = |x: usize, y: usize| -> &[u8] {
            let offset = (y * 4 + x) * 4;
            &out[offset..offset + 4]
        };
        assert_eq!(pixel(1, 1), &content);
        assert_eq!(pixel(0, 0), &content);
        assert_eq!(pixel(0, 2), &border);
        assert_eq!(pixel(2, 0), &border);
        assert_eq!(pixel(3, 3), &background);
        // Incremental damage matches the full-frame oracle.
        let mut damage = vec![0u8; out.len()];
        let views = [LayerView {
            meta: layer.meta,
            pixels: &layer.pixels,
        }];
        assert!(compose_damage_into(
            &mut damage,
            4,
            4,
            &views,
            Rect::from_xywh(0, 0, 4, 4)
        ));
        assert_eq!(damage, out);
        // Opacity zero leaves the background unchanged; zero-alpha ARGB is
        // skipped; premultiplied ARGB scales with opacity.
        let mut zero = layer.meta;
        zero.opacity = 0;
        zero.border.width = 0;
        zero.dim = 0;
        let out = compose(
            4,
            4,
            &[LayerPixels {
                meta: zero,
                pixels: color.repeat(4),
            }],
        );
        assert_eq!(&out[0..4], &BACKGROUND);
        let mut argb = meta(0, 0, 1, 1, PixelFormat::Argb8888);
        argb.opacity = 500;
        let out = compose(
            1,
            1,
            &[LayerPixels {
                meta: argb,
                pixels: vec![64, 32, 16, 128],
            }],
        );
        let expected = [
            ((64u64 * 500 * 255 + u64::from(BACKGROUND[0]) * (255_000 - 128 * 500) + 127_500)
                / 255_000) as u8,
            ((32u64 * 500 * 255 + u64::from(BACKGROUND[1]) * (255_000 - 128 * 500) + 127_500)
                / 255_000) as u8,
            ((16u64 * 500 * 255 + u64::from(BACKGROUND[2]) * (255_000 - 128 * 500) + 127_500)
                / 255_000) as u8,
            0xFF,
        ];
        assert_eq!(&out[0..4], &expected);
        let mut translucent = meta(0, 0, 4, 4, PixelFormat::Xrgb8888);
        translucent.opacity = 985;
        let layer = LayerPixels {
            meta: translucent,
            pixels: vec![0; 4 * 4 * 4],
        };
        assert!(
            opaque_layer_rect(&LayerView {
                meta: layer.meta,
                pixels: &layer.pixels
            })
            .is_none(),
            "transparent-opacity XRGB must not occlude"
        );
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

    fn unique_pixels(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..height {
            for x in 0..width {
                out.extend_from_slice(&[x as u8, y as u8, 0x5A, 0xFF]);
            }
        }
        out
    }

    #[test]
    fn tile_rect_clips_large_source_and_positions_small_source() {
        // Source 6x4 into a 4x3 tile at (2,1): only the source top-left 4x3 is
        // drawn inside the tile; the rest of the output stays background.
        let mut large = meta(2, 1, 6, 4, PixelFormat::Xrgb8888);
        large.tile_width = 4;
        large.tile_height = 3;
        let layer = LayerPixels {
            meta: large,
            pixels: unique_pixels(6, 4),
        };
        let out = compose(8, 6, std::slice::from_ref(&layer));
        assert_eq!(layer_rect(&layer.meta), Rect::from_xywh(2, 1, 4, 3));
        for oy in 0..6i64 {
            for ox in 0..8i64 {
                let i = ((oy * 8 + ox) * 4) as usize;
                let expected = if (2..6).contains(&ox) && (1..4).contains(&oy) {
                    let sx = (ox - 2) as u8;
                    let sy = (oy - 1) as u8;
                    [sx, sy, 0x5A, 0xFF]
                } else {
                    BACKGROUND
                };
                assert_eq!(&out[i..i + 4], &expected, "pixel ({ox},{oy})");
            }
        }
        // Damage composition must match the full-frame oracle for the same tile.
        let mut damage_buf = vec![0u8; out.len()];
        let views = [LayerView {
            meta: layer.meta,
            pixels: &layer.pixels,
        }];
        assert!(compose_damage_into(
            &mut damage_buf,
            8,
            6,
            &views,
            Rect::from_xywh(0, 0, 8, 6)
        ));
        assert_eq!(damage_buf, out);

        // Source 2x2 smaller than the 4x4 tile: positioned at tile origin,
        // remaining tile/output pixels stay background (opaque XRGB only
        // covers its effective min(source, tile) rect).
        let mut small = meta(1, 1, 2, 2, PixelFormat::Xrgb8888);
        small.tile_width = 4;
        small.tile_height = 4;
        let small_layer = LayerPixels {
            meta: small,
            pixels: unique_pixels(2, 2),
        };
        let out = compose(6, 6, std::slice::from_ref(&small_layer));
        assert_eq!(layer_rect(&small_layer.meta), Rect::from_xywh(1, 1, 2, 2));
        for oy in 0..6i64 {
            for ox in 0..6i64 {
                let i = ((oy * 6 + ox) * 4) as usize;
                let expected = if (1..3).contains(&ox) && (1..3).contains(&oy) {
                    let sx = (ox - 1) as u8;
                    let sy = (oy - 1) as u8;
                    [sx, sy, 0x5A, 0xFF]
                } else {
                    BACKGROUND
                };
                assert_eq!(&out[i..i + 4], &expected, "small pixel ({ox},{oy})");
            }
        }
    }

    fn meta_id(id: u64, x: i32, y: i32, w: u32, h: u32, format: PixelFormat) -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: id,
            },
            snapshot: crate::core::SnapshotId(id),
            generation: 1,
            width: w,
            height: h,
            x,
            y,
            tile_width: w,
            tile_height: h,
            format,
            stack: 0,
            border: crate::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: ClipRect::NONE,
            dim: 0,
            opacity: 1000,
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

    // -----------------------------------------------------------------------
    // Independent scalar pixel oracle (tests only). Deliberately simple
    // per-pixel loops with explicit channel/alpha handling and clipping. It
    // shares no helpers with the optimized compositor above so a bug in
    // `copy_xrgb_row_masked`, background chunk fill, occlusion skip or region
    // clipping cannot be mirrored into the expected frame.
    // -----------------------------------------------------------------------

    const SCALAR_BG: [u8; 4] = [0x20, 0x18, 0x10, 0xFF];

    pub(crate) fn scalar_pixel(layers: &[LayerPixels], x: i64, y: i64) -> [u8; 4] {
        let mut dst = SCALAR_BG;
        for layer in layers {
            let lw = layer.meta.width as usize;
            let lh = layer.meta.height as usize;
            let Some(expected) = lw.checked_mul(lh).and_then(|p| p.checked_mul(4)) else {
                continue;
            };
            if expected == 0 || layer.pixels.len() != expected {
                continue;
            }
            let clip = meta_clip(&layer.meta);
            if clip.is_some_and(|clip| !clip.contains(Rect::from_xywh(x, y, 1, 1))) {
                continue;
            }
            let bw = i64::from(layer.meta.border.width);
            if bw > 0 {
                let tx0 = i64::from(layer.meta.x);
                let ty0 = i64::from(layer.meta.y);
                let tx1 = tx0 + i64::from(layer.meta.tile_width);
                let ty1 = ty0 + i64::from(layer.meta.tile_height);
                let outer = x >= tx0 - bw && x < tx1 + bw && y >= ty0 - bw && y < ty1 + bw;
                let inner = x >= tx0 && x < tx1 && y >= ty0 && y < ty1;
                if outer && !inner {
                    let rgb = layer.meta.border.rgb;
                    dst = [
                        (rgb & 0xFF) as u8,
                        ((rgb >> 8) & 0xFF) as u8,
                        ((rgb >> 16) & 0xFF) as u8,
                        0xFF,
                    ];
                    continue;
                }
            }
            let start_x = i64::from(layer.meta.x) - i64::from(layer.meta.src_x);
            let start_y = i64::from(layer.meta.y) - i64::from(layer.meta.src_y);
            let content = Rect::from_xywh(
                i64::from(layer.meta.x),
                i64::from(layer.meta.y),
                i64::from(layer.meta.tile_width),
                i64::from(layer.meta.tile_height),
            )
            .intersect(Rect::from_xywh(start_x, start_y, lw as i64, lh as i64));
            if !content.contains(Rect::from_xywh(x, y, 1, 1)) {
                continue;
            }
            let sx = (x - start_x) as usize;
            let sy = (y - start_y) as usize;
            let idx = (sy * lw + sx) * 4;
            let s = [
                layer.pixels[idx],
                layer.pixels[idx + 1],
                layer.pixels[idx + 2],
                layer.pixels[idx + 3],
            ];
            match layer.meta.format {
                PixelFormat::Xrgb8888 => {
                    dst = [s[0], s[1], s[2], 0xFF];
                }
                PixelFormat::Argb8888 => {
                    let a = s[3] as u32;
                    if a == 0 {
                        continue;
                    }
                    if a == 255 {
                        dst = [s[0], s[1], s[2], 0xFF];
                    } else {
                        let inv = 255 - a;
                        for c in 0..3 {
                            let blended = s[c] as u32 + ((dst[c] as u32 * inv + 127) / 255);
                            dst[c] = if blended > 255 { 255 } else { blended as u8 };
                        }
                        dst[3] = 0xFF;
                    }
                }
            }
        }
        dst
    }

    pub(crate) fn scalar_render(width: u32, height: u32, layers: &[LayerPixels]) -> Vec<u8> {
        let mut out = vec![0u8; width as usize * height as usize * 4];
        for y in 0..height {
            for x in 0..width {
                let p = scalar_pixel(layers, x as i64, y as i64);
                let i = ((y as usize) * (width as usize) + x as usize) * 4;
                out[i..i + 4].copy_from_slice(&p);
            }
        }
        out
    }

    pub(crate) fn scalar_damage(
        prev: &mut [u8],
        width: u32,
        height: u32,
        layers: &[LayerPixels],
        damage: Rect,
    ) {
        let x0 = damage.x0.max(0);
        let y0 = damage.y0.max(0);
        let x1 = damage.x1.min(width as i64);
        let y1 = damage.y1.min(height as i64);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let p = scalar_pixel(layers, x, y);
                let i = ((y as usize) * (width as usize) + x as usize) * 4;
                prev[i..i + 4].copy_from_slice(&p);
            }
        }
    }

    struct ScalarRng(u64);

    impl ScalarRng {
        fn next_u32(&mut self) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 32) as u32
        }

        fn range(&mut self, lo: i32, hi: i32) -> i32 {
            let span = (hi - lo) as u32;
            lo + (self.next_u32() % span) as i32
        }
    }

    fn random_layer(rng: &mut ScalarRng, id: u64, w: i32, h: i32) -> LayerPixels {
        let lw = rng.next_u32() % 9 + 1;
        let lh = rng.next_u32() % 7 + 1;
        let format = if rng.next_u32() & 1 == 0 {
            PixelFormat::Xrgb8888
        } else {
            PixelFormat::Argb8888
        };
        let m = meta_id(
            id,
            rng.range(-6, w + 4),
            rng.range(-6, h + 4),
            lw,
            lh,
            format,
        );
        let count = lw as usize * lh as usize;
        let mut pixels = Vec::with_capacity(count * 4);
        for i in 0..count {
            let alpha = match rng.next_u32() % 5 {
                0 => 0,
                1 => 255,
                2 => 128,
                3 => 1 + (rng.next_u32() % 253) as u8,
                _ => (rng.next_u32() & 0xFF) as u8,
            };
            let x_byte = if format == PixelFormat::Xrgb8888 {
                // Arbitrary non-0xFF source X bytes; output must force 0xFF.
                ((i as u8).wrapping_mul(37)) ^ (rng.next_u32() as u8)
            } else {
                alpha
            };
            pixels.extend_from_slice(&[
                (rng.next_u32() & 0xFF) as u8,
                (rng.next_u32() & 0xFF) as u8,
                (rng.next_u32() & 0xFF) as u8,
                x_byte,
            ]);
        }
        if rng.next_u32().is_multiple_of(11) {
            pixels.truncate(pixels.len().saturating_sub(1));
        }
        LayerPixels { meta: m, pixels }
    }

    #[test]
    fn scalar_oracle_cross_checks_full_and_damage_across_geometries() {
        let geometries = [
            (1u32, 1u32),
            (2, 3),
            (3, 2),
            (5, 4),
            (7, 5),
            (9, 4),
            (10, 8),
            (13, 3),
            (17, 6),
            (4, 4),
        ];
        let mut rng = ScalarRng(0x9e37_79b9_7f4a_7c15);
        for &(w, h) in &geometries {
            for case in 0..6u64 {
                let count = (rng.next_u32() % 5) as usize;
                let mut layers = Vec::with_capacity(count);
                for i in 0..count {
                    layers.push(random_layer(
                        &mut rng,
                        i as u64 + 1 + case * 16,
                        w as i32,
                        h as i32,
                    ));
                }
                let views: Vec<LayerView<'_>> = layers
                    .iter()
                    .map(|l| LayerView {
                        meta: l.meta,
                        pixels: &l.pixels,
                    })
                    .collect();
                let expected = scalar_render(w, h, &layers);
                assert_eq!(compose_views(w, h, &views), expected, "full {w}x{h}");
                let mut into = vec![0xAAu8; expected.len()];
                assert!(compose_views_into(&mut into, w, h, &views));
                assert_eq!(into, expected, "into {w}x{h}");

                let mut composer = FrameComposer::new();
                assert!(composer.full(w, h, &views));
                assert_eq!(composer.buffer, expected, "composer full {w}x{h}");
                let damage = match case {
                    0 => Rect::EMPTY,
                    1 => Rect::from_xywh(-3, -2, w as i64 + 5, h as i64 + 4),
                    _ => Rect::from_xywh(
                        rng.range(-4, w as i32 + 2) as i64,
                        rng.range(-4, h as i32 + 2) as i64,
                        rng.range(0, w as i32 + 3) as i64,
                        rng.range(0, h as i32 + 3) as i64,
                    ),
                };
                let before = composer.buffer.clone();
                assert!(composer.damage(w, h, &views, damage));
                if damage.clip_to(w, h).is_empty() {
                    assert_eq!(composer.buffer, before, "empty damage must skip publish");
                }
                let mut scalar = before.clone();
                scalar_damage(&mut scalar, w, h, &layers, damage);
                assert_eq!(composer.buffer, scalar, "damage {w}x{h} case {case}");
                assert_eq!(composer.buffer, expected, "damage full parity {w}x{h}");
                let mut fresh = FrameComposer::new();
                assert!(fresh.damage(w, h, &views, damage));
                assert_eq!(fresh.buffer, expected, "uninitialized damage falls back");
            }
        }
    }

    #[test]
    fn scalar_oracle_cross_checks_incremental_updates_and_covered_skip() {
        const W: u32 = 13;
        const H: u32 = 9;
        let mut rng = ScalarRng(0x1234_5678_9abc_def0);
        let mut scene: Vec<LayerPixels> = Vec::new();
        let mut composer = FrameComposer::new();
        let mut scalar = Vec::new();
        for step in 0..24 {
            let id = 1 + (rng.next_u32() % 5) as u64;
            let old_rect = scene
                .iter()
                .find(|l| l.meta.surface.surface == id)
                .map(|l| layer_rect(&l.meta));
            let new_rect = if rng.next_u32().is_multiple_of(3) {
                scene.retain(|l| l.meta.surface.surface != id);
                None
            } else {
                let layer = random_layer(&mut rng, id, W as i32, H as i32);
                let rect = layer_rect(&layer.meta);
                match scene.iter().position(|l| l.meta.surface.surface == id) {
                    Some(pos) => scene[pos] = layer,
                    None => scene.push(layer),
                }
                Some(rect)
            };
            scene.sort_by_key(|l| l.meta.surface.surface);
            let views: Vec<LayerView<'_>> = scene
                .iter()
                .map(|l| LayerView {
                    meta: l.meta,
                    pixels: &l.pixels,
                })
                .collect();
            let damage = old_rect
                .unwrap_or(Rect::EMPTY)
                .union(new_rect.unwrap_or(Rect::EMPTY))
                .clip_to(W, H);
            let expected = scalar_render(W, H, &scene);
            if step == 0 {
                assert!(composer.full(W, H, &views));
                assert_eq!(composer.buffer, expected, "initial full");
                scalar = expected.clone();
            } else {
                assert!(composer.damage(W, H, &views, damage));
                scalar_damage(&mut scalar, W, H, &scene, damage);
                assert_eq!(composer.buffer, scalar, "incremental damage step {step}");
                assert_eq!(
                    composer.buffer, expected,
                    "incremental full parity step {step}"
                );
            }
        }

        // Covered-skip: an opaque XRGB layer with arbitrary alpha bytes covers
        // the changed lower layer; the optimized path skips background fill and
        // produces the same pixels as the scalar oracle.
        const CW: u32 = 11;
        const CH: u32 = 7;
        let lower_m = meta_id(1, 2, 2, 6, 3, PixelFormat::Argb8888);
        let mut lower_pixels = Vec::new();
        for i in 0..(6 * 3) {
            lower_pixels.extend_from_slice(&[
                (i * 3) as u8,
                (i * 5) as u8,
                (i * 7) as u8,
                (i * 13) as u8,
            ]);
        }
        let cover_m = meta_id(2, 1, 1, 9, 5, PixelFormat::Xrgb8888);
        let mut cover_pixels = Vec::new();
        for i in 0..(9 * 5) {
            cover_pixels.extend_from_slice(&[
                (i * 11) as u8,
                (i * 17) as u8,
                (i * 23) as u8,
                (i * 29) as u8,
            ]);
        }
        let lower = LayerPixels {
            meta: lower_m,
            pixels: lower_pixels,
        };
        let cover = LayerPixels {
            meta: cover_m,
            pixels: cover_pixels,
        };
        let layers = [lower.clone(), cover.clone()];
        let views: Vec<LayerView<'_>> = layers
            .iter()
            .map(|l| LayerView {
                meta: l.meta,
                pixels: &l.pixels,
            })
            .collect();
        let expected = scalar_render(CW, CH, &layers);
        let mut composer = FrameComposer::new();
        assert!(composer.full(CW, CH, &views));
        assert_eq!(composer.buffer, expected);
        let mut lower2 = lower.clone();
        for b in lower2.pixels.iter_mut() {
            *b = b.wrapping_add(37);
        }
        let layers2 = [lower2.clone(), cover.clone()];
        let views2: Vec<LayerView<'_>> = layers2
            .iter()
            .map(|l| LayerView {
                meta: l.meta,
                pixels: &l.pixels,
            })
            .collect();
        let damage = layer_rect(&lower2.meta).clip_to(CW, CH);
        assert!(covered_by_opaque_layer(&views2[1..], damage));
        let before = composer.buffer.clone();
        assert!(composer.damage(CW, CH, &views2, damage));
        assert_eq!(composer.buffer, before, "covered update is pixel-identical");
        let expected2 = scalar_render(CW, CH, &layers2);
        assert_eq!(composer.buffer, expected2);
        let rect = Rect::from_xywh(2, 2, 4, 2);
        let mut direct = before.clone();
        assert!(compose_damage_into(&mut direct, CW, CH, &views2, rect));
        let mut scalar_direct = before.clone();
        scalar_damage(&mut scalar_direct, CW, CH, &layers2, rect);
        assert_eq!(direct, scalar_direct);
    }

    #[test]
    fn scalar_oracle_catches_row_copy_chunks_offsets_and_xrgb_alpha() {
        // Visible row bytes of 20 (16+4), source row start misaligned mod 16,
        // output stride not a multiple of 16 and non-0xFF X source bytes.
        for &(w, h) in &[(13u32, 3u32), (7, 5), (5, 4), (3, 2)] {
            for &(lx, ly, lw, lh) in &[
                (-1i32, 0i32, 6u32, 3u32),
                (0, 0, 5, 2),
                (1, -1, 7, 4),
                (-2, -1, 4, 5),
            ] {
                let m = meta_id(1, lx, ly, lw, lh, PixelFormat::Xrgb8888);
                let mut pixels = Vec::new();
                for i in 0..(lw * lh) {
                    pixels.extend_from_slice(&[
                        (i * 7) as u8,
                        (i * 11) as u8,
                        (i * 13) as u8,
                        (i as u8 % 4) * 0x40,
                    ]);
                }
                let layer = LayerPixels { meta: m, pixels };
                let layers = [layer];
                let views: Vec<LayerView<'_>> = layers
                    .iter()
                    .map(|l| LayerView {
                        meta: l.meta,
                        pixels: &l.pixels,
                    })
                    .collect();
                let expected = scalar_render(w, h, &layers);
                assert_eq!(compose_views(w, h, &views), expected, "full {w}x{h}");
                let mut out = vec![0u8; expected.len()];
                assert!(compose_views_into(&mut out, w, h, &views));
                assert_eq!(out, expected, "into {w}x{h}");
                let mut composer = FrameComposer::new();
                assert!(composer.full(w, h, &views));
                assert_eq!(composer.buffer, expected, "composer {w}x{h}");
                let damage = layer_rect(&layers[0].meta).clip_to(w, h);
                let mut prev = vec![0x7Fu8; expected.len()];
                assert!(compose_damage_into(&mut prev, w, h, &views, damage));
                for y in 0..h {
                    for x in 0..w {
                        let i = ((y * w + x) * 4) as usize;
                        let inside = (x as i64) >= damage.x0
                            && (x as i64) < damage.x1
                            && (y as i64) >= damage.y0
                            && (y as i64) < damage.y1;
                        if inside {
                            assert_eq!(&prev[i..i + 4], &expected[i..i + 4]);
                        } else {
                            assert_eq!(prev[i], 0x7F, "outside damage untouched");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn explicit_layer_order_overrides_surface_identifier_order() {
        // Two overlapping semi-transparent/opaque layers whose surface ids are
        // deliberately opposite to the desired bottom-to-top order. The
        // independent scalar oracle iterates the slice order, not ids.
        let bottom_high_id = LayerPixels {
            meta: meta_id(9, 4, 4, 12, 10, PixelFormat::Argb8888),
            pixels: solid_pixels(&meta_id(9, 4, 4, 12, 10, PixelFormat::Argb8888), 0x40),
        };
        let top_low_id = LayerPixels {
            meta: meta_id(2, 8, 6, 10, 8, PixelFormat::Argb8888),
            pixels: solid_pixels(&meta_id(2, 8, 6, 10, 8, PixelFormat::Argb8888), 0xC0),
        };
        for (w, h) in [(32u32, 24u32), (24, 32)] {
            let ordered = vec![bottom_high_id.clone(), top_low_id.clone()];
            let expected = scalar_render(w, h, &ordered);
            let mut full = Vec::new();
            let mut composer = FrameComposer::new();
            let views: Vec<LayerView<'_>> = ordered
                .iter()
                .map(|layer| LayerView {
                    meta: layer.meta,
                    pixels: &layer.pixels,
                })
                .collect();
            assert!(composer.full(w, h, &views));
            full.extend_from_slice(&composer.buffer);
            assert_eq!(full, expected, "full compose must follow explicit order");
            let mut damage = Vec::new();
            let mut composer = FrameComposer::new();
            assert!(composer.full(w, h, &views));
            let rect = Rect::from_xywh(0, 0, w as i64, h as i64);
            assert!(composer.damage(w, h, &views, rect));
            damage.extend_from_slice(&composer.buffer);
            assert_eq!(
                damage, expected,
                "damage compose must follow explicit order"
            );
            let reversed = vec![top_low_id.clone(), bottom_high_id.clone()];
            let reversed_expected = scalar_render(w, h, &reversed);
            let reversed_views: Vec<LayerView<'_>> = reversed
                .iter()
                .map(|layer| LayerView {
                    meta: layer.meta,
                    pixels: &layer.pixels,
                })
                .collect();
            assert_eq!(compose_views(w, h, &reversed_views), reversed_expected);
            assert_ne!(
                expected, reversed_expected,
                "overlap order must be observable"
            );
        }
    }

    #[test]
    fn scalar_oracle_verifies_empty_damage_skip_and_geometry_checks() {
        const W: u32 = 6;
        const H: u32 = 5;
        let m = meta_id(1, -2, -1, 5, 4, PixelFormat::Argb8888);
        let mut pixels = Vec::new();
        for i in 0..(5 * 4) {
            pixels.extend_from_slice(&[(i * 9) as u8, (i * 13) as u8, (i * 17) as u8, 96]);
        }
        let layer = LayerPixels { meta: m, pixels };
        let layers = [layer];
        let views: Vec<LayerView<'_>> = layers
            .iter()
            .map(|l| LayerView {
                meta: l.meta,
                pixels: &l.pixels,
            })
            .collect();
        let expected = scalar_render(W, H, &layers);
        let mut composer = FrameComposer::new();
        assert!(composer.full(W, H, &views));
        assert_eq!(composer.buffer, expected);
        let before = composer.buffer.clone();
        for damage in [
            Rect::EMPTY,
            Rect::from_xywh(-10, -10, 4, 4),
            Rect::from_xywh(W as i64 + 2, 0, 3, 3),
            Rect::from_xywh(0, 0, 0, 0),
        ] {
            assert!(composer.damage(W, H, &views, damage));
            assert_eq!(
                composer.buffer, before,
                "skip-publish must not change pixels"
            );
        }
        let mut direct = before.clone();
        assert!(compose_damage_into(
            &mut direct,
            W,
            H,
            &views,
            Rect::from_xywh(-10, 0, 3, 4)
        ));
        assert_eq!(direct, before);
        let mut wrong = vec![0u8; expected.len() + 4];
        assert!(!compose_views_into(&mut wrong, W, H, &views));
        assert!(!compose_damage_into(
            &mut wrong,
            W,
            H,
            &views,
            Rect::from_xywh(0, 0, 1, 1)
        ));
    }

    #[test]
    fn scalar_oracle_matches_clipped_and_scrolled_layers() {
        const W: u32 = 32;
        const H: u32 = 24;
        let mut upper = meta_id(1, 10, 8, 40, 30, PixelFormat::Xrgb8888);
        upper.tile_width = 20;
        upper.tile_height = 16;
        upper.src_x = 6;
        upper.src_y = 4;
        upper.border = crate::core::BorderStyle {
            width: 2,
            rgb: 0x00cc_8844,
        };
        upper.clip = ClipRect {
            x: 12,
            y: 10,
            width: 14,
            height: 10,
        };
        let mut lower = meta_id(2, 2, 1, 17, 9, PixelFormat::Argb8888);
        lower.src_x = -2;
        lower.src_y = 3;
        let layers = vec![
            LayerPixels {
                meta: lower,
                pixels: solid_pixels(&lower, 9),
            },
            LayerPixels {
                meta: upper,
                pixels: solid_pixels(&upper, 33),
            },
        ];
        let views: Vec<LayerView<'_>> = layers
            .iter()
            .map(|layer| LayerView {
                meta: layer.meta,
                pixels: &layer.pixels,
            })
            .collect();
        let expected = scalar_render(W, H, &layers);
        assert_eq!(compose_views(W, H, &views), expected);
        let mut composer = FrameComposer::new();
        assert!(composer.full(W, H, &views));
        assert_eq!(composer.buffer, expected);
        let mut scalar = expected.clone();
        let damage = Rect::from_xywh(0, 0, W as i64, H as i64);
        assert!(composer.damage(W, H, &views, damage));
        scalar_damage(&mut scalar, W, H, &layers, damage);
        assert_eq!(composer.buffer, scalar);
    }

    #[test]
    fn renderer_buffers_use_checked_output_frame_bounds_without_allocating_on_rejection() {
        let mut buf = Vec::new();
        for (w, h) in [
            (0, 240),
            (320, 0),
            (8193, 1),
            (1, 8193),
            (7680, 4320),
            (4096, 4097),
        ] {
            assert!(!ensure_frame_buffer(&mut buf, w, h), "{w}x{h} accepted");
            assert!(buf.is_empty(), "{w}x{h} allocated");
        }
        assert!(ensure_frame_buffer(&mut buf, 320, 240));
        assert_eq!(buf.len(), 320 * 240 * 4);
        let mut composer = FrameComposer::new();
        assert!(!composer.full(7680, 4320, &[]));
        assert!(composer.buffer.is_empty());
        assert!(!composer.damage(8193, 1, &[], Rect::from_xywh(0, 0, 1, 1)));
        assert!(composer.buffer.is_empty());
        let mut huge = vec![0u8; 16];
        assert!(!compose_damage_into(
            &mut huge,
            7680,
            4320,
            &[],
            Rect::from_xywh(0, 0, 1, 1)
        ));
        assert_eq!(
            compose_views_with_background(7680, 4320, &[], BACKGROUND).len(),
            0
        );
        // Output-sized valid geometry arithmetic is checked and accepted.
        assert_eq!(
            crate::core::output_frame_bytes(5120, 2880),
            Some(58_982_400)
        );
        assert!(crate::core::output_frame_fits(5120, 2880));
    }

    fn ipc(x: i32, y: i32, width: u32, height: u32) -> IpcRect {
        IpcRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn surface_damage_mapping_respects_origin_clip_tile_and_border() {
        let mut m = meta(50, 40, 40, 30, PixelFormat::Xrgb8888);
        m.src_x = 5;
        m.src_y = 3;
        m.border.width = 2;
        // Surface (10,5,4,6) maps to output (45+10, 37+5, 4, 6).
        assert_eq!(
            map_surface_damage(&m, &[ipc(10, 5, 4, 6)], 320, 240),
            vec![ipc(55, 42, 4, 6)]
        );
        // Source extent/tile clip trims damage reaching past the exposed tile.
        assert_eq!(
            map_surface_damage(&m, &[ipc(38, 0, 5, 30)], 320, 240),
            vec![ipc(83, 40, 2, 27)]
        );
        // Negative surface coordinates clip to the buffer origin first.
        let mut unshifted = m;
        unshifted.src_x = 0;
        unshifted.src_y = 0;
        assert_eq!(
            map_surface_damage(&unshifted, &[ipc(-10, -10, 14, 14)], 320, 240),
            vec![ipc(50, 40, 4, 4)]
        );
        // Destination clip and output bounds both clip the mapped rectangle.
        m.clip = ClipRect {
            x: 60,
            y: 45,
            width: 10,
            height: 10,
        };
        assert_eq!(
            map_surface_damage(&m, &[ipc(10, 5, 20, 20)], 320, 240),
            vec![ipc(60, 45, 10, 10)]
        );
        assert_eq!(
            map_surface_damage(&m, &[ipc(10, 5, 20, 20)], 65, 50),
            vec![ipc(60, 45, 5, 5)]
        );
        // A tile smaller than the source clips the 1:1 mapped damage and never
        // expands the border ring.
        m.clip = ClipRect::NONE;
        m.tile_width = 20;
        assert_eq!(
            map_surface_damage(&m, &[ipc(10, 5, 20, 20)], 320, 240),
            vec![ipc(55, 42, 15, 20)]
        );
        // Empty and fully off-output damage map to nothing.
        assert!(map_surface_damage(&m, &[], 320, 240).is_empty());
        assert!(map_surface_damage(&m, &[ipc(38, 0, 5, 30)], 320, 240).is_empty());
    }

    #[test]
    fn damage_helpers_fall_back_for_placement_style_removal_and_order_changes() {
        let a = meta(0, 0, 40, 30, PixelFormat::Xrgb8888);
        let mut b = a;
        b.snapshot = crate::core::SnapshotId(2);
        b.generation = 2;
        // Content-only update uses the mapped client damage.
        assert_eq!(
            single_layer_damage(Some(&a), &b, &[ipc(5, 5, 10, 10)], 320, 240),
            vec![ipc(5, 5, 10, 10)]
        );
        // Missing/empty precise damage falls back to the full old/new rect.
        assert_eq!(
            single_layer_damage(Some(&a), &b, &[], 320, 240),
            vec![ipc(0, 0, 40, 30)]
        );
        // Geometry move ignores the precise hint and covers old + new rects.
        let mut moved = b;
        moved.x = 10;
        assert_eq!(
            single_layer_damage(Some(&a), &moved, &[ipc(5, 5, 4, 4)], 320, 240),
            vec![ipc(0, 0, 40, 30), ipc(10, 0, 40, 30)]
        );
        // Border/opacity/clip changes also use full old/new rectangles.
        let mut bordered = b;
        bordered.border.width = 2;
        assert_eq!(
            single_layer_damage(Some(&a), &bordered, &[ipc(5, 5, 4, 4)], 320, 240),
            vec![ipc(0, 0, 40, 30), ipc(0, 0, 42, 32)]
        );
        // Identical content produces no damage.
        assert!(single_layer_damage(Some(&a), &a, &[ipc(5, 5, 4, 4)], 320, 240).is_empty());

        // Scene removal keeps the old layer rectangle.
        let c = LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 3,
            },
            snapshot: crate::core::SnapshotId(3),
            generation: 1,
            stack: 1,
            ..a
        };
        assert_eq!(
            scene_damage_from(&[a, c], &[a], |_| vec![], 320, 240),
            vec![ipc(0, 0, 40, 30)]
        );
        // Relative order change falls back to the union of all old/new rects.
        let c_at = LayerMeta { stack: 0, ..c };
        let a_at = LayerMeta { stack: 1, ..a };
        let order_damage = scene_damage_from(&[a, c], &[c_at, a_at], |_| vec![], 320, 240);
        assert_eq!(order_damage, vec![ipc(0, 0, 40, 30)]);
        let mut moved_c = c;
        moved_c.x = 100;
        moved_c.stack = 1;
        let moved_damage = scene_damage_from(&[a, c], &[a, moved_c], |_| vec![], 320, 240);
        assert!(moved_damage.contains(&ipc(0, 0, 40, 30)));
        assert!(moved_damage.contains(&ipc(100, 0, 40, 30)));
        // Global dim change damages the full output.
        let mut dimmed = b;
        dimmed.dim = 153;
        assert_eq!(
            scene_damage_from(&[a], &[dimmed], |_| vec![ipc(1, 1, 2, 2)], 320, 240),
            vec![ipc(0, 0, 320, 240)]
        );
        // Content-only scene update with snapshot damage maps precisely;
        // opaque/geometry changes keep fixed old/new rectangles alongside it.
        let mut scene_new_b = a;
        scene_new_b.snapshot = crate::core::SnapshotId(4);
        scene_new_b.generation = 2;
        let damage = scene_damage_from(&[a], &[scene_new_b], |_| vec![ipc(7, 8, 3, 4)], 320, 240);
        assert_eq!(damage, vec![ipc(7, 8, 3, 4)]);
        let damage = scene_damage_from(&[a], &[scene_new_b], |_| vec![], 320, 240);
        assert_eq!(damage, vec![ipc(0, 0, 40, 30)]);
    }
}
