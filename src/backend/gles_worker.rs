//! Feature-gated software-GL presentation worker experiment.
//!
//! This module is compiled only with the non-default `accelerated-gl` Cargo
//! feature (which implies `accelerated-seam`). It validates the M2 step (a)
//! contract: the authority stays free of renderer/EGL/DRM types, while the
//! presentation worker process owns a `GlesRenderer`/EGL context backed by
//! Mesa surfaceless llvmpipe, imports the authority's sealed-SHM snapshot bytes
//! as GL textures, composes into a worker-owned offscreen target, reads the
//! pixels back and publishes them through the existing double-buffered output
//! file contract.
//!
//! Scope and non-claims: this is a nested/software-GL contract experiment.
//! It is not hardware acceleration, performs no DRM/KMS scanout and does not
//! advertise recovery classes R2 or R3.

use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::Instant;

use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::context::{EGLContext, GlAttributes, PixelFormatRequirements};
use smithay::backend::egl::display::EGLDisplay;
use smithay::backend::egl::native::EGLSurfacelessDisplay;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::{
    Bind, ExportMem, Frame, ImportMem, Offscreen, Renderer, TextureFilter,
};
use smithay::utils::{Buffer as BufferCoord, Physical, Rectangle, Size, Transform};

use crate::arena::WorkerArenaMap;
use crate::backend::software::{layer_rect, Rect, BACKGROUND};
use crate::backend::worker::{
    load_pixels, report_presentation_with_fault, worker_send, FaultPoint, FaultState,
    ImportedPixels, WorkerOptions,
};
use crate::core::{PixelFormat, SurfaceKey, MAX_LAYERS};
use crate::ipc::{recv_message_into, ArenaLayer, IpcError, LayerMeta, Message, PresentedStats};
use crate::output::{write_frame, OutputHeader, OUTPUT_FORMAT_XRGB8888, OUTPUT_VERSION};

type WorkerResult<T> = Result<T, String>;

/// Configure Mesa to use the surfaceless platform and the llvmpipe software
/// driver in the worker process *before* EGL is loaded/initialized.
fn configure_software_gl_env() {
    std::env::set_var("EGL_PLATFORM", "surfaceless");
    std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    std::env::set_var("GALLIUM_DRIVER", "llvmpipe");
    std::env::set_var("LP_NUM_THREADS", "2");
    std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
}

/// True when two layer metas describe identical imported content and
/// placement (stack order is tracked by the ordered layer vector).
fn meta_content_eq(a: &LayerMeta, b: &LayerMeta) -> bool {
    a.surface == b.surface
        && a.snapshot == b.snapshot
        && a.generation == b.generation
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
        && a.clip == b.clip
        && a.dim == b.dim
        && a.opacity == b.opacity
}

/// A GL texture imported from an authority snapshot plus its placement
/// metadata. Holds no authority resources beyond the immutable pixel copy
/// already uploaded to GL.
#[derive(Debug)]
pub struct GlesLayer {
    texture: GlesTexture,
    meta: LayerMeta,
}

impl GlesLayer {
    pub fn meta(&self) -> &LayerMeta {
        &self.meta
    }

    fn meta_eq_content(&self, meta: &LayerMeta) -> bool {
        meta_content_eq(&self.meta, meta)
    }

    /// True when this layer is a valid opaque XRGB8888 layer for occlusion
    /// checks, matching the software composition contract.
    fn is_opaque_xrgb(&self) -> bool {
        self.meta.format == PixelFormat::Xrgb8888
            && self.meta.opacity == 1000
            && self
                .meta
                .pixel_len()
                .is_some_and(|len| len > 0 && !layer_rect(&self.meta).is_empty())
            && (self.meta.border.width == 0
                || (self.meta.width >= self.meta.tile_width
                    && self.meta.height >= self.meta.tile_height))
    }
}

/// Worker-owned offscreen GL compositor.
///
/// Owns the EGL display/context (via `GlesRenderer`), the offscreen render
/// target, a 1x1 XRGB background texture and the software composition
/// contract. It never touches Wayland protocol objects, client descriptors or
/// authority state.
pub struct GlesCompositor {
    renderer: GlesRenderer,
    target: GlesTexture,
    background: GlesTexture,
    solid: std::collections::BTreeMap<u32, GlesTexture>,
    width: u32,
    height: u32,
}

impl std::fmt::Debug for GlesCompositor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GlesCompositor")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl GlesCompositor {
    /// Create a surfaceless software-GL context and an offscreen XRGB8888
    /// render target of `width x height` with the default background color.
    pub fn new(width: u32, height: u32) -> WorkerResult<Self> {
        Self::new_with_background(width, height, BACKGROUND)
    }

    /// Create a surfaceless software-GL context with an explicit XRGB8888
    /// output background (theme-derived in the production authority path).
    pub fn new_with_background(width: u32, height: u32, background: [u8; 4]) -> WorkerResult<Self> {
        if width == 0 || height == 0 {
            return Err("zero offscreen target dimension".to_string());
        }
        if !crate::core::output_frame_fits(width, height) {
            return Err(format!(
                "offscreen target {width}x{height} exceeds output frame bounds"
            ));
        }
        configure_software_gl_env();

        // SAFETY: `EGLDisplay::new` documents the same lifetime caveat as
        // calling `eglGetPlatformDisplay` directly; Smithay tracks the display
        // instance and we keep it alive through the context/renderer for the
        // worker's lifetime. This worker process is the only EGL user.
        let display = unsafe { EGLDisplay::new(EGLSurfacelessDisplay) }
            .map_err(|e| format!("surfaceless EGL display: {e}"))?;
        let context = match EGLContext::new(&display) {
            Ok(context) => context,
            Err(configless_err) => {
                let attributes = GlAttributes {
                    version: (3, 0),
                    profile: None,
                    debug: false,
                    vsync: false,
                };
                let requirements = PixelFormatRequirements {
                    hardware_accelerated: Some(false),
                    color_bits: Some(24),
                    float_color_buffer: false,
                    alpha_bits: Some(8),
                    depth_bits: None,
                    stencil_bits: None,
                    multisampling: Some(0),
                };
                EGLContext::new_with_config(&display, attributes, requirements).map_err(|e| {
                    format!("EGL context (configless failed: {configless_err}; config failed: {e})")
                })?
            }
        };
        // SAFETY: `GlesRenderer::new` requires the context not be current on
        // another thread. This context and thread belong exclusively to this
        // function/worker and `GlesRenderer` makes it current as needed.
        let mut renderer =
            unsafe { GlesRenderer::new(context) }.map_err(|e| format!("GlesRenderer init: {e}"))?;
        renderer
            .downscale_filter(TextureFilter::Nearest)
            .map_err(|e| format!("GL downscale filter: {e}"))?;
        renderer
            .upscale_filter(TextureFilter::Nearest)
            .map_err(|e| format!("GL upscale filter: {e}"))?;

        let background_pixels = [background[0], background[1], background[2], background[3]];
        let background = renderer
            .import_memory(
                &background_pixels,
                Fourcc::Xrgb8888,
                Size::from((1, 1)),
                false,
            )
            .map_err(|e| format!("GL background import: {e}"))?;
        let target = Offscreen::<GlesTexture>::create_buffer(
            &mut renderer,
            Fourcc::Xrgb8888,
            Size::from((width as i32, height as i32)),
        )
        .map_err(|e| format!("GL offscreen target: {e}"))?;

        Ok(Self {
            renderer,
            target,
            background,
            solid: std::collections::BTreeMap::new(),
            width,
            height,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// Import one authority snapshot as a GL texture. XRGB8888 and ARGB8888
    /// authority bytes are already in little-endian B,G,R,A order, matching
    /// Smithay's BGRA texture path; no sRGB conversion or row copy occurs here.
    pub fn import_layer(&mut self, meta: &LayerMeta, pixels: &[u8]) -> WorkerResult<GlesLayer> {
        let need = meta
            .pixel_len()
            .ok_or_else(|| "invalid layer geometry".to_string())?;
        if pixels.len() != need {
            return Err(format!(
                "layer pixel length mismatch: have {} need {need}",
                pixels.len()
            ));
        }
        if meta.width == 0 || meta.height == 0 {
            return Err("zero layer dimension".to_string());
        }
        let fourcc = match meta.format {
            PixelFormat::Xrgb8888 => Fourcc::Xrgb8888,
            PixelFormat::Argb8888 => Fourcc::Argb8888,
        };
        let dimmed: Vec<u8>;
        let pixels = if meta.dim == 0 {
            pixels
        } else {
            let keep = 255 - u32::from(meta.dim);
            let mut copy = pixels.to_vec();
            for pixel in copy.chunks_exact_mut(4) {
                for channel in &mut pixel[..3] {
                    *channel = ((u32::from(*channel) * keep + 127) / 255) as u8;
                }
            }
            dimmed = copy;
            &dimmed
        };
        let texture = self
            .renderer
            .import_memory(
                pixels,
                fourcc,
                Size::from((meta.width as i32, meta.height as i32)),
                false,
            )
            .map_err(|e| format!("GL layer import: {e}"))?;
        Ok(GlesLayer {
            texture,
            meta: *meta,
        })
    }

    /// Compose the background and `layers` (bottom to top) into the offscreen
    /// target, read the pixels back and write the XRGB8888 frame into `out`.
    pub fn render_layers(&mut self, layers: &[&GlesLayer], out: &mut Vec<u8>) -> WorkerResult<()> {
        let width = self.width;
        let height = self.height;
        let w = width as i32;
        let h = height as i32;
        let full = Rectangle::from_size(Size::from((w, h)));
        for layer in layers {
            let rgb = layer.meta.border.rgb;
            if layer.meta.border.width > 0 && !self.solid.contains_key(&rgb) {
                let px = [
                    (rgb & 0xFF) as u8,
                    ((rgb >> 8) & 0xFF) as u8,
                    ((rgb >> 16) & 0xFF) as u8,
                    0xFF,
                ];
                let tex = self
                    .renderer
                    .import_memory(&px, Fourcc::Xrgb8888, Size::from((1, 1)), false)
                    .map_err(|e| format!("GL border import: {e}"))?;
                self.solid.insert(rgb, tex);
            }
        }
        let Self {
            renderer,
            target,
            background,
            solid,
            ..
        } = self;

        let mut bound = renderer
            .bind(target)
            .map_err(|e| format!("GL bind target: {e}"))?;
        {
            let mut frame = renderer
                .render(&mut bound, Size::from((w, h)), Transform::Normal)
                .map_err(|e| format!("GL begin frame: {e}"))?;
            let bg_src = Rectangle::from_size(Size::from((1, 1))).to_f64();
            frame
                .render_texture_from_to(
                    background,
                    bg_src,
                    full,
                    &[full],
                    &[full],
                    Transform::Normal,
                    1.0,
                    None,
                    &[],
                )
                .map_err(|e| format!("GL background draw: {e}"))?;
            let clip_band = |meta: &LayerMeta,
                             x0: i32,
                             y0: i32,
                             x1: i32,
                             y1: i32|
             -> Option<Rectangle<i32, Physical>> {
                let (cx0, cy0, cx1, cy1) = if meta.clip.is_none() {
                    (0, 0, w, h)
                } else {
                    (
                        meta.clip.x,
                        meta.clip.y,
                        meta.clip
                            .x
                            .saturating_add(meta.clip.width.min(i32::MAX as u32) as i32),
                        meta.clip
                            .y
                            .saturating_add(meta.clip.height.min(i32::MAX as u32) as i32),
                    )
                };
                let x0 = x0.max(cx0).max(0);
                let y0 = y0.max(cy0).max(0);
                let x1 = x1.min(cx1).min(w);
                let y1 = y1.min(cy1).min(h);
                (x1 > x0 && y1 > y0)
                    .then(|| Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
            };
            for layer in layers {
                let bw = layer.meta.border.width.min(i32::MAX as u32) as i32;
                if bw > 0 {
                    let ix0 = layer.meta.x;
                    let iy0 = layer.meta.y;
                    let ix1 = ix0.saturating_add(layer.meta.tile_width.min(i32::MAX as u32) as i32);
                    let iy1 =
                        iy0.saturating_add(layer.meta.tile_height.min(i32::MAX as u32) as i32);
                    let Some(tex) = solid.get(&layer.meta.border.rgb) else {
                        continue;
                    };
                    let bands = [
                        (ix0 - bw, iy0 - bw, ix1 + bw, iy0),
                        (ix0 - bw, iy1, ix1 + bw, iy1 + bw),
                        (ix0 - bw, iy0, ix0, iy1),
                        (ix1, iy0, ix1 + bw, iy1),
                    ];
                    for (x0, y0, x1, y1) in bands {
                        let Some(dest) = clip_band(&layer.meta, x0, y0, x1, y1) else {
                            continue;
                        };
                        let src = Rectangle::from_size(Size::from((1, 1))).to_f64();
                        let local = Rectangle::from_size(dest.size);
                        frame
                            .render_texture_from_to(
                                tex,
                                src,
                                dest,
                                std::slice::from_ref(&local),
                                if layer.meta.opacity == 1000 {
                                    std::slice::from_ref(&local)
                                } else {
                                    &[]
                                },
                                Transform::Normal,
                                f32::from(layer.meta.opacity) / 1000.0,
                                None,
                                &[],
                            )
                            .map_err(|e| format!("GL border draw: {e}"))?;
                    }
                }
                let ix0 = layer.meta.x;
                let iy0 = layer.meta.y;
                let ix1 = ix0.saturating_add(layer.meta.tile_width.min(i32::MAX as u32) as i32);
                let iy1 = iy0.saturating_add(layer.meta.tile_height.min(i32::MAX as u32) as i32);
                let vx0 = ix0.saturating_sub(layer.meta.src_x);
                let vy0 = iy0.saturating_sub(layer.meta.src_y);
                let vx1 = vx0.saturating_add(layer.meta.width.min(i32::MAX as u32) as i32);
                let vy1 = vy0.saturating_add(layer.meta.height.min(i32::MAX as u32) as i32);
                let Some(dest) = clip_band(
                    &layer.meta,
                    ix0.max(vx0),
                    iy0.max(vy0),
                    ix1.min(vx1),
                    iy1.min(vy1),
                ) else {
                    continue;
                };
                let sx0 = dest.loc.x - ix0 + layer.meta.src_x;
                let sy0 = dest.loc.y - iy0 + layer.meta.src_y;
                let src = Rectangle::<i32, BufferCoord>::new(
                    (sx0, sy0).into(),
                    (dest.size.w, dest.size.h).into(),
                )
                .to_f64();
                let local = Rectangle::from_size(dest.size);
                let opaque: &[Rectangle<i32, Physical>] =
                    if layer.meta.format == PixelFormat::Xrgb8888 && layer.meta.opacity == 1000 {
                        std::slice::from_ref(&local)
                    } else {
                        &[]
                    };
                frame
                    .render_texture_from_to(
                        &layer.texture,
                        src,
                        dest,
                        std::slice::from_ref(&local),
                        opaque,
                        Transform::Normal,
                        f32::from(layer.meta.opacity) / 1000.0,
                        None,
                        &[],
                    )
                    .map_err(|e| format!("GL layer draw: {e}"))?;
            }
            let sync = frame.finish().map_err(|e| format!("GL finish: {e}"))?;
            sync.wait()
                .map_err(|e| format!("GL sync interrupted: {e}"))?;
        }

        let read_region: Rectangle<i32, BufferCoord> = Rectangle::from_size(Size::from((w, h)));
        let mapping = renderer
            .copy_framebuffer(&bound, read_region, Fourcc::Xrgb8888)
            .map_err(|e| format!("GL readback: {e}"))?;
        let bytes = renderer
            .map_texture(&mapping)
            .map_err(|e| format!("GL readback map: {e}"))?;
        let row_bytes = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "output row overflow".to_string())?;
        let expected = crate::core::output_frame_bytes(width, height)
            .filter(|_| crate::core::output_frame_fits(width, height))
            .ok_or_else(|| "output frame over limit".to_string())?;
        if bytes.len() < expected {
            return Err(format!(
                "GL readback short: have {} need {expected}",
                bytes.len()
            ));
        }
        out.resize(expected, 0);
        // The renderer's projection maps Wayland/output y=0 to framebuffer
        // row 0, so `glReadPixels` rows (read from y=0 upward) already match
        // the output's top-to-bottom row order; copy directly with no flip.
        for y in 0..height as usize {
            let row_off = y * row_bytes;
            out[row_off..row_off + row_bytes].copy_from_slice(&bytes[row_off..row_off + row_bytes]);
            // XRGB8888 output always carries an opaque alpha byte, matching
            // the software composition contract and audit oracle.
            for pixel in out[row_off..row_off + row_bytes].as_chunks_mut::<4>().0 {
                pixel[3] = 0xFF;
            }
        }
        Ok(())
    }
}

struct GlesWorker {
    epoch: u64,
    width: u32,
    height: u32,
    ipc: OwnedFd,
    output: File,
    layers: Vec<GlesLayer>,
    import_mapped: bool,
    import_buf: Option<Vec<u8>>,
    arena: Option<WorkerArenaMap>,
    compositor: GlesCompositor,
    frame_buf: Vec<u8>,
    initialized: bool,
    recv_buf: Vec<u8>,
    send_buf: Vec<u8>,
    frame_seq: u64,
    started: Instant,
    fault: FaultState,
}

impl GlesWorker {
    fn send(&mut self, msg: &Message, fds: &[BorrowedFd<'_>]) -> WorkerResult<()> {
        worker_send(self.ipc.as_fd(), msg, fds, &mut self.send_buf)
    }

    fn send_completion(&mut self, seq: u64, stats: PresentedStats) -> WorkerResult<()> {
        crate::backend::worker::send_completion_message(
            self.ipc.as_fd(),
            &mut self.send_buf,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
            stats,
        )
    }

    fn write_output_frame(&mut self) -> WorkerResult<()> {
        let next = self
            .frame_seq
            .checked_add(1)
            .ok_or_else(|| "frame sequence exhausted".to_string())?;
        let header = OutputHeader {
            version: OUTPUT_VERSION,
            format: OUTPUT_FORMAT_XRGB8888,
            width: self.width,
            height: self.height,
            epoch: self.epoch,
            seq: next,
            pid: std::process::id(),
        };
        write_frame(&self.output, &header, &self.frame_buf)
            .map_err(|e| format!("output write failed: {e}"))?;
        self.frame_seq = next;
        Ok(())
    }

    fn render_full(&mut self) -> WorkerResult<()> {
        let refs: Vec<&GlesLayer> = self.layers.iter().collect();
        self.compositor.render_layers(&refs, &mut self.frame_buf)?;
        self.initialized = true;
        self.write_output_frame()
    }

    /// True when an opaque XRGB layer ordered above index `start` fully
    /// covers `damage`, matching the software occlusion contract.
    fn covered_above(&self, start: usize, damage: Rect) -> bool {
        if damage.is_empty() || start >= self.layers.len() {
            return false;
        }
        self.layers[start..].iter().any(|layer| {
            layer
                .is_opaque_xrgb()
                .then(|| layer_rect(layer.meta()))
                .is_some_and(|rect| rect.contains(damage))
        })
    }

    fn load_layer(&mut self, meta: &LayerMeta, fd: OwnedFd) -> WorkerResult<GlesLayer> {
        let reuse = self.import_buf.take();
        let pixels = load_pixels(meta, fd, self.import_mapped, reuse)?;
        let layer = {
            let slice = pixels
                .as_slice(self.arena.as_ref())
                .ok_or_else(|| "arena slice unavailable".to_string())?;
            self.compositor.import_layer(meta, slice)?
        };
        if let ImportedPixels::Owned(buf) = pixels {
            self.import_buf = Some(buf);
        }
        Ok(layer)
    }

    fn load_layer_arena(
        &mut self,
        meta: &LayerMeta,
        offset: u64,
        len: u64,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<GlesLayer> {
        if !fds.is_empty() {
            return Err("arena present fd count mismatch".to_string());
        }
        let need = meta
            .pixel_len()
            .ok_or_else(|| "invalid snapshot length".to_string())?;
        let off = usize::try_from(offset).map_err(|_| "arena offset out of range".to_string())?;
        let ln = usize::try_from(len).map_err(|_| "arena length out of range".to_string())?;
        if ln != need {
            return Err("arena slice out of bounds".to_string());
        }
        let Some(arena) = self.arena.as_ref() else {
            return Err("arena message without arena mapping".to_string());
        };
        let slice = arena
            .slice(off, ln)
            .ok_or_else(|| "arena slice out of bounds".to_string())?;
        self.compositor.import_layer(meta, slice)
    }

    fn finish_single_update(
        &mut self,
        seq: u64,
        old_meta: Option<LayerMeta>,
        meta: LayerMeta,
        content_unchanged: bool,
        order_changed: bool,
        reused: bool,
    ) -> WorkerResult<Option<String>> {
        let reused_layers = u32::from(reused);
        if self.initialized
            && !order_changed
            && old_meta.is_some_and(|old| {
                old.surface == meta.surface
                    && old.snapshot == meta.snapshot
                    && old.generation == meta.generation
                    && old.width == meta.width
                    && old.height == meta.height
                    && old.x == meta.x
                    && old.y == meta.y
                    && old.tile_width == meta.tile_width
                    && old.tile_height == meta.tile_height
                    && old.format == meta.format
                    && old.src_x == meta.src_x
                    && old.src_y == meta.src_y
                    && old.clip == meta.clip
                    && old.border == meta.border
                    && old.dim == meta.dim
                    && old.opacity == meta.opacity
            })
        {
            return self.report_presentation(seq, PresentedStats::skipped(reused_layers));
        }
        let old_rect = old_meta.map(|old| layer_rect(&old)).unwrap_or(Rect::EMPTY);
        let new_rect = layer_rect(&meta);
        let damage = old_rect.union(new_rect).clip_to(self.width, self.height);
        if self.initialized && !order_changed {
            if damage.is_empty() {
                return self.report_presentation(seq, PresentedStats::skipped(reused_layers));
            }
            let position = self
                .layers
                .iter()
                .position(|layer| layer.meta.surface == meta.surface);
            if let Some(index) = position {
                if self.covered_above(index + 1, damage) {
                    return self.report_presentation(seq, PresentedStats::skipped(reused_layers));
                }
            }
        }
        let _ = content_unchanged;
        self.render_full()?;
        let mut stats = PresentedStats::full_for(self.width, self.height);
        stats.reused_layers = reused_layers;
        self.report_presentation(seq, stats)
    }

    fn handle_hello(
        &mut self,
        seq: u64,
        metas: Vec<LayerMeta>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<()> {
        if fds.len() != metas.len() {
            return Err("hello fd count mismatch".to_string());
        }
        let mut next = Vec::with_capacity(metas.len());
        for (meta, fd) in metas.into_iter().zip(fds) {
            let layer = self.load_layer(&meta, fd)?;
            next.push(layer);
        }
        self.layers = next;
        self.render_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        self.send_completion(seq, PresentedStats::full_for(self.width, self.height))?;
        Ok(())
    }

    fn handle_hello_arena(
        &mut self,
        seq: u64,
        layers: Vec<ArenaLayer>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<()> {
        if !fds.is_empty() {
            return Err("hello arena fd count mismatch".to_string());
        }
        let mut next = Vec::with_capacity(layers.len());
        for layer in layers {
            let imported =
                self.load_layer_arena(&layer.meta, layer.offset, layer.len, Vec::new())?;
            next.push(imported);
        }
        self.layers = next;
        self.render_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        self.send_completion(seq, PresentedStats::full_for(self.width, self.height))?;
        Ok(())
    }

    fn handle_present(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != 1 {
            return Err("present fd count mismatch".to_string());
        }
        let Some(fd) = fds.into_iter().next() else {
            return Err("present missing fd".to_string());
        };
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == meta.surface);
        if old_index.is_none() && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let old_meta = old_index.map(|index| *self.layers[index].meta());
        let content_unchanged =
            old_index.is_some_and(|index| self.layers[index].meta_eq_content(&meta));
        let order_changed = old_index.is_some_and(|index| index != meta.stack as usize);
        let old_layer = old_index.map(|index| self.layers.remove(index));
        let imported = if content_unchanged {
            let mut layer = old_layer.expect("content unchanged requires old layer");
            layer.meta = meta;
            drop(fd);
            layer
        } else {
            self.load_layer(&meta, fd)?
        };
        let stack = meta.stack as usize;
        if stack > self.layers.len() {
            return Err("present stack index out of range".to_string());
        }
        self.layers.insert(stack, imported);
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_single_update(
            seq,
            old_meta,
            meta,
            content_unchanged,
            order_changed,
            content_unchanged,
        )
    }

    fn handle_present_arena(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        offset: u64,
        len: u64,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("present arena fd count mismatch".to_string());
        }
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == meta.surface);
        if old_index.is_none() && self.layers.len() >= MAX_LAYERS {
            return Err("layer limit exceeded in worker".to_string());
        }
        let old_meta = old_index.map(|index| *self.layers[index].meta());
        let content_unchanged =
            old_index.is_some_and(|index| self.layers[index].meta_eq_content(&meta));
        let order_changed = old_index.is_some_and(|index| index != meta.stack as usize);
        let old_layer = old_index.map(|index| self.layers.remove(index));
        let imported = if content_unchanged {
            let mut layer = old_layer.expect("content unchanged requires old layer");
            layer.meta = meta;
            layer
        } else {
            self.load_layer_arena(&meta, offset, len, Vec::new())?
        };
        let stack = meta.stack as usize;
        if stack > self.layers.len() {
            return Err("present stack index out of range".to_string());
        }
        self.layers.insert(stack, imported);
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_single_update(
            seq,
            old_meta,
            meta,
            content_unchanged,
            order_changed,
            content_unchanged,
        )
    }

    fn handle_scene(
        &mut self,
        seq: u64,
        metas: Vec<LayerMeta>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != metas.len() {
            return Err("scene fd count mismatch".to_string());
        }
        if metas.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let mut old = std::mem::take(&mut self.layers);
        let mut next = Vec::with_capacity(metas.len());
        let mut seen: Vec<SurfaceKey> = Vec::with_capacity(metas.len());
        let mut reused = 0u32;
        for (meta, fd) in metas.into_iter().zip(fds) {
            if seen.contains(&meta.surface) {
                return Err("duplicate scene surface".to_string());
            }
            seen.push(meta.surface);
            if let Some(index) = old.iter().position(|layer| layer.meta_eq_content(&meta)) {
                let layer = old.remove(index);
                next.push(GlesLayer {
                    texture: layer.texture,
                    meta,
                });
                reused = reused.saturating_add(1);
                drop(fd);
            } else {
                next.push(self.load_layer(&meta, fd)?);
            }
        }
        self.layers = next;
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.render_full()?;
        let mut stats = PresentedStats::full_for(self.width, self.height);
        stats.reused_layers = reused;
        self.report_presentation(seq, stats)
    }

    fn handle_scene_arena(
        &mut self,
        seq: u64,
        layers: Vec<ArenaLayer>,
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("scene arena fd count mismatch".to_string());
        }
        if layers.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let mut old = std::mem::take(&mut self.layers);
        let mut next = Vec::with_capacity(layers.len());
        let mut seen: Vec<SurfaceKey> = Vec::with_capacity(layers.len());
        let mut reused = 0u32;
        for layer in layers {
            if seen.contains(&layer.meta.surface) {
                return Err("duplicate scene surface".to_string());
            }
            seen.push(layer.meta.surface);
            let need = layer
                .meta
                .pixel_len()
                .ok_or_else(|| "invalid snapshot length".to_string())?;
            let offset = usize::try_from(layer.offset)
                .map_err(|_| "arena offset out of range".to_string())?;
            let len =
                usize::try_from(layer.len).map_err(|_| "arena length out of range".to_string())?;
            if len != need {
                return Err("arena slice out of bounds".to_string());
            }
            if self
                .arena
                .as_ref()
                .and_then(|arena| arena.slice(offset, len))
                .is_none()
            {
                return Err("arena slice out of bounds".to_string());
            }
            if let Some(index) = old
                .iter()
                .position(|candidate| candidate.meta_eq_content(&layer.meta))
            {
                let prior = old.remove(index);
                next.push(GlesLayer {
                    texture: prior.texture,
                    meta: layer.meta,
                });
                reused = reused.saturating_add(1);
            } else {
                next.push(self.load_layer_arena(
                    &layer.meta,
                    layer.offset,
                    layer.len,
                    Vec::new(),
                )?);
            }
        }
        self.layers = next;
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.render_full()?;
        let mut stats = PresentedStats::full_for(self.width, self.height);
        stats.reused_layers = reused;
        self.report_presentation(seq, stats)
    }

    fn handle_remove(&mut self, seq: u64, surface: SurfaceKey) -> WorkerResult<()> {
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == surface);
        let old = old_index.map(|index| self.layers.remove(index));
        if !self.initialized {
            self.render_full()?;
            self.send_completion(seq, PresentedStats::full_for(self.width, self.height))?;
            return Ok(());
        }
        let mut wrote = false;
        if let Some(old) = old {
            let damage = layer_rect(old.meta()).clip_to(self.width, self.height);
            if !damage.is_empty() {
                let higher_start = old_index.unwrap_or(0).min(self.layers.len());
                if !self.covered_above(higher_start, damage) {
                    self.render_full()?;
                    wrote = true;
                }
            }
        }
        let stats = if wrote {
            PresentedStats::full_for(self.width, self.height)
        } else {
            PresentedStats::skipped(0)
        };
        self.send_completion(seq, stats)?;
        Ok(())
    }

    fn report_presentation(
        &mut self,
        seq: u64,
        stats: PresentedStats,
    ) -> WorkerResult<Option<String>> {
        report_presentation_with_fault(
            self.ipc.as_fd(),
            &mut self.send_buf,
            &mut self.fault,
            self.epoch,
            seq,
            self.frame_seq,
            self.started,
            stats,
        )
    }

    fn run_loop(&mut self) -> WorkerResult<()> {
        loop {
            let received = match recv_message_into(self.ipc.as_fd(), false, &mut self.recv_buf) {
                Ok(Some(r)) => r,
                Ok(None) => continue,
                Err(IpcError::Closed) => return Ok(()),
                Err(e) => return Err(format!("ipc receive failed: {e}")),
            };
            let (msg, fds) = received;
            match msg {
                Message::Hello { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("hello epoch mismatch".to_string());
                    }
                    self.handle_hello(seq, layers, fds)?;
                }
                Message::Present {
                    epoch, seq, layer, ..
                } => {
                    if epoch != self.epoch {
                        return Err("present epoch mismatch".to_string());
                    }
                    if self.handle_present(seq, layer, fds)?.is_some() {
                        return Ok(());
                    }
                }
                Message::HelloArena { epoch, seq, layers } => {
                    if epoch != self.epoch {
                        return Err("hello arena epoch mismatch".to_string());
                    }
                    self.handle_hello_arena(seq, layers, fds)?;
                }
                Message::PresentArena {
                    epoch,
                    seq,
                    layer,
                    offset,
                    len,
                    ..
                } => {
                    if epoch != self.epoch {
                        return Err("present arena epoch mismatch".to_string());
                    }
                    if self
                        .handle_present_arena(seq, layer, offset, len, fds)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                Message::Scene {
                    epoch, seq, layers, ..
                } => {
                    if epoch != self.epoch {
                        return Err("scene epoch mismatch".to_string());
                    }
                    if self.handle_scene(seq, layers, fds)?.is_some() {
                        return Ok(());
                    }
                }
                Message::SceneArena {
                    epoch, seq, layers, ..
                } => {
                    if epoch != self.epoch {
                        return Err("scene arena epoch mismatch".to_string());
                    }
                    if self.handle_scene_arena(seq, layers, fds)?.is_some() {
                        return Ok(());
                    }
                }
                Message::Remove {
                    epoch,
                    seq,
                    surface,
                    generation: _,
                } => {
                    if epoch != self.epoch {
                        return Err("remove epoch mismatch".to_string());
                    }
                    self.handle_remove(seq, surface)?;
                }
                Message::Capture {
                    epoch, capture_id, ..
                }
                | Message::CaptureArena {
                    epoch, capture_id, ..
                } => {
                    drop(fds);
                    if epoch == self.epoch {
                        let _ = self.send(
                            &Message::CaptureFailed {
                                epoch: self.epoch,
                                capture_id,
                                code: 3,
                            },
                            &[],
                        );
                    }
                }
                Message::Shutdown { epoch } => {
                    if epoch == self.epoch {
                        return Ok(());
                    }
                }
                Message::Ready { .. }
                | Message::Presented { .. }
                | Message::Error { .. }
                | Message::Captured { .. }
                | Message::CaptureFailed { .. } => {
                    return Err("authority sent worker-only message".to_string());
                }
            }
        }
    }
}

/// Run the feature-gated software-GL presentation worker until shutdown,
/// authority disconnect or error.
pub fn run_gles_worker(opts: WorkerOptions) -> Result<(), String> {
    let fault = FaultState::new(opts.fault.clone(), opts.fault_marker.clone())?;
    #[cfg(feature = "lab-hooks")]
    if opts.fault.as_deref() == Some(crate::backend::worker::FAULT_EXIT_START) {
        // Crash-loop fixture: exit before EGL initialization or becoming ready.
        return Ok(());
    }
    // SAFETY: both descriptors are open, inherited from the authority for this
    // epoch and this process only; ownership is transferred here once.
    let ipc = unsafe { OwnedFd::from_raw_fd(opts.ipc_fd) };
    let output = File::from(unsafe { OwnedFd::from_raw_fd(opts.output_fd) });
    let arena = match opts.arena_fd {
        Some(raw) => {
            // SAFETY: inherited arena descriptor owned by this worker process.
            let fd = unsafe { OwnedFd::from_raw_fd(raw) };
            Some(WorkerArenaMap::map(File::from(fd))?)
        }
        None => None,
    };
    crate::core::OutputGeometry::new(opts.width, opts.height)?;
    let compositor = GlesCompositor::new_with_background(opts.width, opts.height, opts.background)?;
    let mut worker = GlesWorker {
        epoch: opts.epoch,
        width: opts.width,
        height: opts.height,
        ipc,
        output,
        layers: Vec::new(),
        import_mapped: opts.import_mapped,
        import_buf: None,
        arena,
        compositor,
        frame_buf: Vec::new(),
        initialized: false,
        recv_buf: Vec::new(),
        send_buf: Vec::new(),
        frame_seq: 0,
        started: Instant::now(),
        fault,
    };
    worker.fault.hit(FaultPoint::BeforeReady, opts.epoch)?;
    worker.send(&Message::Ready { epoch: opts.epoch }, &[])?;
    worker.run_loop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::software::{compose_views_into, LayerView};
    use crate::core::{ConnectionId, OUTPUT_HEIGHT, OUTPUT_WIDTH};

    fn xrgb_pattern(width: u32, height: u32, seed: u8) -> Vec<u8> {
        let mut v = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let b = x.wrapping_add(u32::from(seed).wrapping_mul(7)) as u8;
                let g = y.wrapping_add(u32::from(seed).wrapping_mul(13)) as u8;
                let r = seed.wrapping_mul(29).wrapping_add(17);
                // Deliberately non-opaque X byte: XRGB semantics must force
                // the output alpha byte to 0xFF.
                v.extend_from_slice(&[b, g, r, 0x00]);
            }
        }
        v
    }

    #[test]
    fn gl_compositor_matches_software_reference_pixels() {
        let mut comp = GlesCompositor::new(OUTPUT_WIDTH, OUTPUT_HEIGHT).expect("GL compositor");
        let frame_len = (OUTPUT_WIDTH * OUTPUT_HEIGHT * 4) as usize;

        // Empty scene: exact background bytes.
        let mut out = Vec::new();
        comp.render_layers(&[], &mut out).expect("empty render");
        let mut expected = vec![0u8; frame_len];
        assert!(compose_views_into(
            &mut expected,
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[]
        ));
        assert_eq!(out, expected, "empty GL scene must equal background oracle");

        // Two XRGB layers, including a clipped/overlapping one, compared with
        // the exact software compose_views_into reference.
        let meta1 = LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 1,
            },
            snapshot: crate::core::SnapshotId(1),
            generation: 1,
            width: 160,
            height: 120,
            x: 0,
            y: 0,
            tile_width: 160,
            tile_height: 120,
            format: PixelFormat::Xrgb8888,
            stack: 0,
            border: crate::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            clip: crate::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        };
        let meta2 = LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 2,
            },
            snapshot: crate::core::SnapshotId(2),
            generation: 1,
            width: 40,
            height: 30,
            x: 27,
            y: 19,
            tile_width: 40,
            tile_height: 30,
            format: PixelFormat::Xrgb8888,
            stack: 1,
            border: crate::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            clip: crate::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        };
        let px1 = xrgb_pattern(160, 120, 1);
        let px2 = xrgb_pattern(40, 30, 9);
        let layer1 = comp.import_layer(&meta1, &px1).expect("import layer 1");
        let layer2 = comp.import_layer(&meta2, &px2).expect("import layer 2");
        comp.render_layers(&[&layer1, &layer2], &mut out)
            .expect("layer render");
        expected.resize(frame_len, 0);
        assert!(compose_views_into(
            &mut expected,
            OUTPUT_WIDTH,
            OUTPUT_HEIGHT,
            &[
                LayerView {
                    meta: meta1,
                    pixels: &px1,
                },
                LayerView {
                    meta: meta2,
                    pixels: &px2,
                },
            ]
        ));
        if out != expected {
            let byte = out
                .iter()
                .zip(expected.iter())
                .position(|(a, b)| a != b)
                .unwrap();
            let pixel = byte / 4;
            let x = pixel % OUTPUT_WIDTH as usize;
            let y = pixel / OUTPUT_WIDTH as usize;
            panic!(
                "GL composition must match software reference: first diff at x={x} y={y} channel={} got={:?} expected={:?}",
                byte % 4,
                &out[pixel * 4..pixel * 4 + 4],
                &expected[pixel * 4..pixel * 4 + 4]
            );
        }
        assert!(
            out.as_chunks::<4>().0.iter().all(|px| px[3] == 0xFF),
            "XRGB output alpha must be forced to 0xFF"
        );
    }
}
