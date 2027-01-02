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
use std::time::{Duration, Instant};

use smithay::backend::allocator::Fourcc;
use smithay::backend::egl::context::{EGLContext, GlAttributes, PixelFormatRequirements};
use smithay::backend::egl::display::EGLDisplay;
use smithay::backend::egl::fence::EGLFence;
use smithay::backend::egl::native::EGLSurfacelessDisplay;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{
    Bind, ExportMem, Frame, ImportMem, Offscreen, Renderer, TextureFilter,
};
use smithay::utils::{Buffer as BufferCoord, Physical, Rectangle, Size, Transform};

use crate::arena::WorkerArenaMap;
use crate::backend::software::{
    layer_rect, placement_eq, sanitize_damage_hint, scene_changes, Rect, BACKGROUND,
};
use crate::backend::worker::{
    load_pixels, report_presentation_with_fault, worker_send, FaultPoint, FaultState,
    ImportedPixels, WorkerOptions,
};
use crate::core::{IpcRect, PixelFormat, SurfaceKey, MAX_LAYERS};
use crate::ipc::{recv_message_into, ArenaLayer, IpcError, LayerMeta, Message, PresentedStats};
use crate::output::{
    FrameWriterState, OutputDamage, OutputHeader, OutputPublication, OUTPUT_FORMAT_XRGB8888,
    OUTPUT_VERSION,
};

type WorkerResult<T> = Result<T, String>;

/// Bound on waiting for explicit GPU/EGL completion before readback and
/// publication. llvmpipe completes synchronously in practice; a wedged fence
/// fails the worker instead of publishing stale or in-flight pixels.
const GL_FENCE_TIMEOUT: Duration = Duration::from_secs(2);

/// Truthful evidence that the draw for one frame completed before readback and
/// publication. This is not a hardware/async fence claim: `Signaled` means the
/// renderer's synchronous `glFinish` fallback produced an already-signaled
/// sync point, while `EglFence` records a non-native or native EGL fence that
/// was explicitly waited to satisfaction (`EGL_ANDROID_native_fence_sync` is
/// absent on the llvmpipe lab driver).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceEvidence {
    Signaled,
    EglFence { native: bool },
}

impl FenceEvidence {
    pub fn label(self) -> &'static str {
        match self {
            Self::Signaled => "gl_finish_signaled",
            Self::EglFence { native: true } => "egl_native_fence_sync",
            Self::EglFence { native: false } => "egl_fence_sync",
        }
    }

    pub fn native_label(self) -> &'static str {
        match self {
            Self::Signaled => "not_applicable",
            Self::EglFence { native: true } => "yes",
            Self::EglFence { native: false } => "no",
        }
    }
}

/// Bounded worker-local completion counters for the explicit fence wait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncCounters {
    pub signaled: u64,
    pub egl_fence_completed: u64,
    pub egl_native_fence_completed: u64,
    pub timeouts: u64,
    pub failures: u64,
}

impl SyncCounters {
    fn record(&mut self, evidence: FenceEvidence) {
        match evidence {
            FenceEvidence::Signaled => self.signaled = self.signaled.saturating_add(1),
            FenceEvidence::EglFence { native: false } => {
                self.egl_fence_completed = self.egl_fence_completed.saturating_add(1)
            }
            FenceEvidence::EglFence { native: true } => {
                self.egl_native_fence_completed = self.egl_native_fence_completed.saturating_add(1)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SyncGateState {
    Pending,
    Completed(FenceEvidence),
    Failed,
}

/// Pure publication gate: a frame generation may be published only after the
/// explicit fence wait for that exact generation completed. Completions from a
/// superseded generation are ignored, and a failed/timed-out or still-pending
/// fence never authorizes publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncGate {
    generation: u64,
    state: SyncGateState,
}

impl SyncGate {
    pub fn begin(generation: u64) -> Self {
        Self {
            generation,
            state: SyncGateState::Pending,
        }
    }

    pub fn complete(&mut self, generation: u64, evidence: FenceEvidence) -> bool {
        if self.generation == generation && self.state == SyncGateState::Pending {
            self.state = SyncGateState::Completed(evidence);
            true
        } else {
            false
        }
    }

    pub fn fail(&mut self, generation: u64) -> bool {
        if self.generation == generation && self.state == SyncGateState::Pending {
            self.state = SyncGateState::Failed;
            true
        } else {
            false
        }
    }

    pub fn authorize_publication(&self, generation: u64) -> Result<FenceEvidence, &'static str> {
        if self.generation != generation {
            return Err("stale_fence_generation");
        }
        match self.state {
            SyncGateState::Completed(evidence) => Ok(evidence),
            SyncGateState::Pending => Err("fence_pending"),
            SyncGateState::Failed => Err("fence_failed"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FenceWaitError {
    Timeout,
    Failed,
}

/// Wait explicitly and boundedly for the frame's completion evidence before
/// any readback or publication. No publication is authorized on timeout or
/// error; unknown fence types fail closed rather than blocking unboundedly.
fn wait_for_fence(sync: &SyncPoint) -> Result<FenceEvidence, FenceWaitError> {
    if let Some(fence) = sync.get::<EGLFence>() {
        let native = fence.is_native();
        return match fence.client_wait(Some(GL_FENCE_TIMEOUT), true) {
            Ok(true) => Ok(FenceEvidence::EglFence { native }),
            Ok(false) => Err(FenceWaitError::Timeout),
            Err(_) => Err(FenceWaitError::Failed),
        };
    }
    if sync.contains_fence() {
        return Err(FenceWaitError::Failed);
    }
    Ok(FenceEvidence::Signaled)
}

/// One composited region report: the destination-space region that was drawn
/// and read back, its pixel count, whether a conservative full recomposition
/// was forced, and the completion evidence awaited before the readback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderReport {
    pub fence: FenceEvidence,
    pub region: Rect,
    pub readback_pixels: u32,
    pub full_recompose: bool,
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

/// Configure Mesa to use the surfaceless platform and the llvmpipe software
/// driver in the worker process *before* EGL is loaded/initialized.
fn configure_software_gl_env() {
    std::env::set_var("EGL_PLATFORM", "surfaceless");
    std::env::set_var("LIBGL_ALWAYS_SOFTWARE", "1");
    std::env::set_var("GALLIUM_DRIVER", "llvmpipe");
    std::env::set_var("LP_NUM_THREADS", "2");
    std::env::set_var("MESA_SHADER_CACHE_DISABLE", "true");
}

/// True when an opaque XRGB layer ordered above index `start` fully covers
/// `damage`, matching the software occlusion contract.
fn covered_above_layers(layers: &[GlesLayer], start: usize, damage: Rect) -> bool {
    if damage.is_empty() || start >= layers.len() {
        return false;
    }
    layers[start..].iter().any(|layer| {
        layer
            .is_opaque_xrgb()
            .then(|| layer_rect(layer.meta()))
            .is_some_and(|rect| rect.contains(damage))
    })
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
        && a.src_width == b.src_width
        && a.src_height == b.src_height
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
    background_color: [u8; 4],
    backgrounds: std::collections::BTreeMap<u8, GlesTexture>,
    solid: std::collections::BTreeMap<(u32, u8), GlesTexture>,
    width: u32,
    height: u32,
    target_valid: bool,
    sync: SyncCounters,
    render_generation: u64,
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
        let mut backgrounds = std::collections::BTreeMap::new();
        let background_tex = renderer
            .import_memory(
                &background_pixels,
                Fourcc::Xrgb8888,
                Size::from((1, 1)),
                false,
            )
            .map_err(|e| format!("GL background import: {e}"))?;
        backgrounds.insert(0, background_tex);
        let target = Offscreen::<GlesTexture>::create_buffer(
            &mut renderer,
            Fourcc::Xrgb8888,
            Size::from((width as i32, height as i32)),
        )
        .map_err(|e| format!("GL offscreen target: {e}"))?;

        Ok(Self {
            renderer,
            target,
            background_color: background_pixels,
            backgrounds,
            solid: std::collections::BTreeMap::new(),
            width,
            height,
            target_valid: false,
            sync: SyncCounters::default(),
            render_generation: 0,
        })
    }

    pub fn sync_counters(&self) -> SyncCounters {
        self.sync
    }

    /// Forget reconstructed target contents; the next render performs a full
    /// redraw and full readback before partial updates may resume.
    pub fn invalidate(&mut self) {
        self.target_valid = false;
    }

    fn ensure_background(&mut self, dim: u8) -> WorkerResult<()> {
        if self.backgrounds.contains_key(&dim) {
            return Ok(());
        }
        let px = dim_color(self.background_color, dim);
        let tex = self
            .renderer
            .import_memory(&px, Fourcc::Xrgb8888, Size::from((1, 1)), false)
            .map_err(|e| format!("GL background import: {e}"))?;
        self.backgrounds.insert(dim, tex);
        Ok(())
    }

    fn ensure_solid(&mut self, rgb: u32, dim: u8) -> WorkerResult<()> {
        let key = (rgb, dim);
        if self.solid.contains_key(&key) {
            return Ok(());
        }
        let base = [
            (rgb & 0xFF) as u8,
            ((rgb >> 8) & 0xFF) as u8,
            ((rgb >> 16) & 0xFF) as u8,
            0xFF,
        ];
        let px = dim_color(base, dim);
        let tex = self
            .renderer
            .import_memory(&px, Fourcc::Xrgb8888, Size::from((1, 1)), false)
            .map_err(|e| format!("GL border import: {e}"))?;
        self.solid.insert(key, tex);
        Ok(())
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
            for pixel in copy.as_chunks_mut::<4>().0 {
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
    /// target, read the pixels back and write the full XRGB8888 frame into
    /// `out`. Retained for full-compose callers and oracle tests; the worker's
    /// damage path uses [`Self::render_damage`].
    pub fn render_layers(&mut self, layers: &[&GlesLayer], out: &mut Vec<u8>) -> WorkerResult<()> {
        let full = Rect::from_xywh(0, 0, i64::from(self.width), i64::from(self.height));
        self.render_damage(layers, full, out).map(|_| ())
    }

    /// Compose only `requested` (clipped to the output) into the persistent
    /// offscreen target, wait explicitly for completion, read back only that
    /// region and update the corresponding rows of `out`. Falls back to a full
    /// redraw/readback when the target has no valid history or `out` is not a
    /// full frame. The full-target GL draw geometry is clipped to the region;
    /// no pixel outside the reported region is read back or written.
    pub fn render_damage(
        &mut self,
        layers: &[&GlesLayer],
        requested: Rect,
        out: &mut Vec<u8>,
    ) -> WorkerResult<RenderReport> {
        let width = self.width;
        let height = self.height;
        let w = width as i32;
        let h = height as i32;
        let expected = crate::core::output_frame_bytes(width, height)
            .filter(|_| crate::core::output_frame_fits(width, height))
            .ok_or_else(|| "output frame over limit".to_string())?;
        let full_rect = Rect::from_xywh(0, 0, i64::from(width), i64::from(height));
        let force_full = !self.target_valid || out.len() != expected;
        let region = if force_full {
            full_rect
        } else {
            requested.clip_to(width, height)
        };
        if region.is_empty() {
            return Err("empty GL composition region".to_string());
        }
        let rx0 = i32::try_from(region.x0).map_err(|_| "GL region x overflow".to_string())?;
        let ry0 = i32::try_from(region.y0).map_err(|_| "GL region y overflow".to_string())?;
        let rw =
            u32::try_from(region.width()).map_err(|_| "GL region width overflow".to_string())?;
        let rh =
            u32::try_from(region.height()).map_err(|_| "GL region height overflow".to_string())?;
        let rw_i = i32::try_from(rw).map_err(|_| "GL region width overflow".to_string())?;
        let rh_i = i32::try_from(rh).map_err(|_| "GL region height overflow".to_string())?;
        if rw == 0 || rh == 0 {
            return Err("empty GL composition region".to_string());
        }

        let mut max_dim = 0u8;
        for layer in layers {
            if layer.meta.border.width > 0 {
                self.ensure_solid(layer.meta.border.rgb, layer.meta.dim)?;
            }
            max_dim = max_dim.max(layer.meta.dim);
        }
        self.ensure_background(max_dim)?;

        let Self {
            renderer,
            target,
            backgrounds,
            solid,
            target_valid,
            sync,
            render_generation,
            ..
        } = self;
        let Some(background) = backgrounds.get(&max_dim) else {
            return Err("GL background texture unavailable".to_string());
        };
        *render_generation = render_generation.wrapping_add(1).max(1);
        let generation = *render_generation;
        let mut gate = SyncGate::begin(generation);

        let mut bound = renderer
            .bind(target)
            .map_err(|e| format!("GL bind target: {e}"))?;
        let sync_point = {
            let mut frame = renderer
                .render(&mut bound, Size::from((w, h)), Transform::Normal)
                .map_err(|e| format!("GL begin frame: {e}"))?;
            let dest = Rectangle::new((rx0, ry0).into(), (rw_i, rh_i).into());
            let local = Rectangle::from_size(dest.size);
            let bg_src = Rectangle::from_size(Size::from((1, 1))).to_f64();
            frame
                .render_texture_from_to(
                    background,
                    bg_src,
                    dest,
                    std::slice::from_ref(&local),
                    std::slice::from_ref(&local),
                    Transform::Normal,
                    1.0,
                    None,
                    &[],
                )
                .map_err(|e| format!("GL background draw: {e}"))?;
            let dx1 = rx0.saturating_add(rw_i);
            let dy1 = ry0.saturating_add(rh_i);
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
                let x0 = x0.max(cx0).max(rx0).max(0);
                let y0 = y0.max(cy0).max(ry0).max(0);
                let x1 = x1.min(cx1).min(dx1).min(w);
                let y1 = y1.min(cy1).min(dy1).min(h);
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
                    let Some(tex) = solid.get(&(layer.meta.border.rgb, layer.meta.dim)) else {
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
            frame.finish().map_err(|e| format!("GL finish: {e}"))?
        };
        let wait = wait_for_fence(&sync_point);
        let evidence = match wait {
            Ok(evidence) => {
                if !gate.complete(generation, evidence) {
                    sync.failures = sync.failures.saturating_add(1);
                    return Err("GL fence completion generation mismatch".to_string());
                }
                sync.record(evidence);
                evidence
            }
            Err(FenceWaitError::Timeout) => {
                sync.timeouts = sync.timeouts.saturating_add(1);
                gate.fail(generation);
                return Err(format!(
                    "GL fence wait timed out after {} ms",
                    GL_FENCE_TIMEOUT.as_millis()
                ));
            }
            Err(FenceWaitError::Failed) => {
                sync.failures = sync.failures.saturating_add(1);
                gate.fail(generation);
                return Err("GL fence wait failed".to_string());
            }
        };
        if let Err(reason) = gate.authorize_publication(generation) {
            sync.failures = sync.failures.saturating_add(1);
            return Err(format!("GL publication not authorized: {reason}"));
        }

        let read_region: Rectangle<i32, BufferCoord> =
            Rectangle::new((rx0, ry0).into(), (rw_i, rh_i).into());
        let mapping = renderer
            .copy_framebuffer(&bound, read_region, Fourcc::Xrgb8888)
            .map_err(|e| format!("GL readback: {e}"))?;
        let bytes = renderer
            .map_texture(&mapping)
            .map_err(|e| format!("GL readback map: {e}"))?;
        let region_row_bytes = (rw as usize)
            .checked_mul(4)
            .ok_or_else(|| "output row overflow".to_string())?;
        let region_len = (rh as usize)
            .checked_mul(region_row_bytes)
            .ok_or_else(|| "output region overflow".to_string())?;
        if bytes.len() < region_len {
            return Err(format!(
                "GL readback short: have {} need {region_len}",
                bytes.len()
            ));
        }
        if out.len() != expected {
            out.resize(expected, 0);
        }
        let row_bytes = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "output row overflow".to_string())?;
        let rx_usize = rx0 as usize;
        let ry_usize = ry0 as usize;
        // The renderer's projection maps Wayland/output y=0 to framebuffer
        // row 0, so `glReadPixels` rows (read from y=0 upward) already match
        // the output's top-to-bottom row order; copy directly with no flip.
        for y in 0..rh as usize {
            let src_off = y * region_row_bytes;
            let dst_off = (ry_usize + y) * row_bytes + rx_usize * 4;
            let row = &mut out[dst_off..dst_off + region_row_bytes];
            row.copy_from_slice(&bytes[src_off..src_off + region_row_bytes]);
            // XRGB8888 output always carries an opaque alpha byte, matching
            // the software composition contract and audit oracle.
            for pixel in row.as_chunks_mut::<4>().0 {
                pixel[3] = 0xFF;
            }
        }
        *target_valid = true;
        let readback_pixels = u32::try_from(u64::from(rw) * u64::from(rh)).unwrap_or(u32::MAX);
        Ok(RenderReport {
            fence: evidence,
            region,
            readback_pixels,
            full_recompose: force_full,
        })
    }
}

struct GlesWorker {
    epoch: u64,
    width: u32,
    height: u32,
    ipc: OwnedFd,
    output: File,
    output_state: FrameWriterState,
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
    sync_logged: bool,
}

struct RenderOutcome {
    publication: OutputPublication,
    composed_pixels: u32,
    full_recompose: bool,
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

    fn write_output_frame(
        &mut self,
        damage: Option<OutputDamage>,
    ) -> WorkerResult<OutputPublication> {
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
        let publication = self
            .output_state
            .write_frame_damage(&self.output, &header, &self.frame_buf, damage)
            .map_err(|e| format!("output write failed: {e}"))?;
        self.frame_seq = next;
        Ok(publication)
    }

    fn log_sync_evidence(&mut self, fence: FenceEvidence) {
        if self.sync_logged {
            return;
        }
        self.sync_logged = true;
        let counters = self.compositor.sync_counters();
        eprintln!(
            "gl-worker: sync evidence={} native={} wait=explicit_client_wait timeout_ms={} counters={:?} backend=software-GL(llvmpipe/surfaceless EGL) hardware=false async_claim=false",
            fence.label(),
            fence.native_label(),
            GL_FENCE_TIMEOUT.as_millis(),
            counters
        );
    }

    fn render_report(&mut self, damage: Rect) -> WorkerResult<RenderReport> {
        let refs: Vec<&GlesLayer> = self.layers.iter().collect();
        match self
            .compositor
            .render_damage(&refs, damage, &mut self.frame_buf)
        {
            Ok(report) => {
                self.log_sync_evidence(report.fence);
                Ok(report)
            }
            Err(error) => {
                eprintln!(
                    "gl-worker: sync/publication failed error={} counters={:?} backend=software-GL(llvmpipe/surfaceless EGL)",
                    error,
                    self.compositor.sync_counters()
                );
                Err(error)
            }
        }
    }

    fn render_full(&mut self) -> WorkerResult<RenderOutcome> {
        let full = Rect::from_xywh(0, 0, i64::from(self.width), i64::from(self.height));
        let report = self.render_report(full)?;
        self.initialized = true;
        let publication = self.write_output_frame(None)?;
        Ok(RenderOutcome {
            publication,
            composed_pixels: report.readback_pixels,
            full_recompose: true,
        })
    }

    fn render_region(&mut self, damage: Rect) -> WorkerResult<RenderOutcome> {
        let report = self.render_report(damage)?;
        let output_damage = if report.full_recompose {
            None
        } else {
            OutputDamage::from_xyxy(
                report.region.x0,
                report.region.y0,
                report.region.x1,
                report.region.y1,
                self.width,
                self.height,
            )
        };
        let publication = self.write_output_frame(output_damage)?;
        Ok(RenderOutcome {
            publication,
            composed_pixels: report.readback_pixels,
            full_recompose: report.full_recompose,
        })
    }

    fn completion_stats(&self, reused_layers: u32, outcome: &RenderOutcome) -> PresentedStats {
        let mut stats = if outcome.full_recompose {
            PresentedStats::full_for(self.width, self.height)
        } else {
            PresentedStats::damage(reused_layers, outcome.composed_pixels)
        };
        stats.reused_layers = reused_layers;
        stats.set_output(&outcome.publication);
        stats
    }

    /// True when an opaque XRGB layer ordered above index `start` fully
    /// covers `damage`, matching the software occlusion contract.
    fn covered_above(&self, start: usize, damage: Rect) -> bool {
        covered_above_layers(&self.layers, start, damage)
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

    /// Finish a single-layer `Present`/`PresentArena` update after insertion
    /// at the authority stack position, mirroring the software worker's safe
    /// damage contract: content-only updates compose only the validated hint
    /// intersected with the stable placement; new/moved/style-changed layers
    /// use the old/new rectangle union; ordering changes or an uninitialized
    /// target fall back to a full recomposition. Identical and fully occluded
    /// updates publish nothing.
    fn finish_single_update(
        &mut self,
        seq: u64,
        old_meta: Option<LayerMeta>,
        meta: LayerMeta,
        order_changed: bool,
        reused: bool,
        damage_hint: &[IpcRect],
    ) -> WorkerResult<Option<String>> {
        // Retained unchanged layers reuse their textures; `reused` covers this layer.
        let reused_layers = (self.layers.len().saturating_sub(1) + usize::from(reused)) as u32;
        if !self.initialized || order_changed {
            let outcome = self.render_full()?;
            let stats = self.completion_stats(reused_layers, &outcome);
            return self.report_presentation(seq, stats);
        }
        let identical = old_meta.is_some_and(|old| meta_content_eq(&old, &meta));
        if identical {
            return self.report_presentation(seq, PresentedStats::skipped(reused_layers));
        }
        let old_rect = old_meta.map(|old| layer_rect(&old)).unwrap_or(Rect::EMPTY);
        let new_rect = layer_rect(&meta);
        let fallback = old_rect.union(new_rect).clip_to(self.width, self.height);
        let content_only = old_meta.is_some_and(|old| placement_eq(&old, &meta));
        let damage = if content_only {
            let allowed = new_rect.clip_to(self.width, self.height);
            match sanitize_damage_hint(damage_hint, self.width, self.height) {
                Some(hint) => {
                    let clipped = hint.intersect(allowed);
                    if clipped.is_empty() {
                        fallback
                    } else {
                        clipped
                    }
                }
                None => fallback,
            }
        } else {
            fallback
        };
        if damage.is_empty() {
            return self.report_presentation(seq, PresentedStats::skipped(reused_layers));
        }
        let visible = match self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == meta.surface)
        {
            Some(index) => !self.covered_above(index + 1, damage),
            None => true,
        };
        if !visible {
            return self.report_presentation(seq, PresentedStats::skipped(reused_layers));
        }
        let outcome = self.render_region(damage)?;
        let stats = self.completion_stats(reused_layers, &outcome);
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
        let outcome = self.render_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        self.send_completion(seq, self.completion_stats(0, &outcome))?;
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
        let outcome = self.render_full()?;
        self.fault.hit(FaultPoint::RestoreCompletion, self.epoch)?;
        self.send_completion(seq, self.completion_stats(0, &outcome))?;
        Ok(())
    }

    fn finish_scene(
        &mut self,
        seq: u64,
        next: Vec<GlesLayer>,
        old_metas: &[LayerMeta],
        reused: u32,
        damage_hint: &[IpcRect],
    ) -> WorkerResult<Option<String>> {
        let next_metas: Vec<LayerMeta> = next.iter().map(|layer| *layer.meta()).collect();
        let changes = scene_changes(old_metas, &next_metas);
        if !self.initialized || changes.order_changed {
            self.layers = next;
            let outcome = self.render_full()?;
            let stats = self.completion_stats(reused, &outcome);
            return self.report_presentation(seq, stats);
        }
        let mut damage = Rect::EMPTY;
        if changes.full_output {
            damage = Rect::from_xywh(0, 0, i64::from(self.width), i64::from(self.height));
        } else {
            for rect in &changes.fixed {
                damage = damage.union(*rect);
            }
            if !changes.content_only.is_empty() {
                let fallback = changes
                    .content_only
                    .iter()
                    .fold(Rect::EMPTY, |acc, meta| acc.union(layer_rect(meta)));
                match sanitize_damage_hint(damage_hint, self.width, self.height) {
                    Some(hint) => {
                        let clipped = hint.intersect(fallback);
                        damage = damage.union(if clipped.is_empty() {
                            fallback
                        } else {
                            clipped
                        });
                    }
                    None => damage = damage.union(fallback),
                }
            }
        }
        let damage = damage.clip_to(self.width, self.height);
        if damage.is_empty() || !changes.changed {
            self.layers = next;
            return self.report_presentation(seq, PresentedStats::skipped(reused));
        }
        let mut max_changed_new: Option<usize> = None;
        for (index, layer) in next.iter().enumerate() {
            let same = old_metas
                .iter()
                .find(|old| old.surface == layer.meta.surface)
                .is_some_and(|old| meta_content_eq(old, layer.meta()));
            if !same {
                max_changed_new = Some(max_changed_new.map_or(index, |m| m.max(index)));
            }
        }
        let mut max_removed_old: Option<usize> = None;
        for (index, old) in old_metas.iter().enumerate() {
            if !next.iter().any(|layer| layer.meta.surface == old.surface) {
                max_removed_old = Some(max_removed_old.map_or(index, |m| m.max(index)));
            }
        }
        let higher_start = match (max_changed_new, max_removed_old) {
            (Some(changed), Some(removed)) => (changed + 1).max(removed),
            (Some(changed), None) => changed + 1,
            (None, Some(removed)) => removed,
            (None, None) => next.len(),
        }
        .min(next.len());
        self.layers = next;
        if self.covered_above(higher_start, damage) {
            return self.report_presentation(seq, PresentedStats::skipped(reused));
        }
        let outcome = self.render_region(damage)?;
        let stats = self.completion_stats(reused, &outcome);
        self.report_presentation(seq, stats)
    }

    fn handle_present(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        damage: &[IpcRect],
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
            order_changed,
            content_unchanged,
            damage,
        )
    }

    fn handle_present_arena(
        &mut self,
        seq: u64,
        meta: LayerMeta,
        offset: u64,
        len: u64,
        damage: &[IpcRect],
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
            order_changed,
            content_unchanged,
            damage,
        )
    }

    fn handle_scene(
        &mut self,
        seq: u64,
        metas: Vec<LayerMeta>,
        damage: &[IpcRect],
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if fds.len() != metas.len() {
            return Err("scene fd count mismatch".to_string());
        }
        if metas.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let old_metas: Vec<LayerMeta> = self.layers.iter().map(|layer| *layer.meta()).collect();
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
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_scene(seq, next, &old_metas, reused, damage)
    }

    fn handle_scene_arena(
        &mut self,
        seq: u64,
        layers: Vec<ArenaLayer>,
        damage: &[IpcRect],
        fds: Vec<OwnedFd>,
    ) -> WorkerResult<Option<String>> {
        self.fault.hit(FaultPoint::Recv, self.epoch)?;
        if !fds.is_empty() {
            return Err("scene arena fd count mismatch".to_string());
        }
        if layers.len() > MAX_LAYERS {
            return Err("scene layer limit exceeded".to_string());
        }
        let old_metas: Vec<LayerMeta> = self.layers.iter().map(|layer| *layer.meta()).collect();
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
        self.fault.hit(FaultPoint::AfterImport, self.epoch)?;
        self.finish_scene(seq, next, &old_metas, reused, damage)
    }

    fn handle_remove(&mut self, seq: u64, surface: SurfaceKey) -> WorkerResult<()> {
        let old_index = self
            .layers
            .iter()
            .position(|layer| layer.meta.surface == surface);
        let old = old_index.map(|index| self.layers.remove(index));
        if !self.initialized {
            let outcome = self.render_full()?;
            let stats = self.completion_stats(0, &outcome);
            self.send_completion(seq, stats)?;
            return Ok(());
        }
        if let Some(old) = old {
            let damage = layer_rect(old.meta()).clip_to(self.width, self.height);
            if !damage.is_empty() {
                let higher_start = old_index.unwrap_or(0).min(self.layers.len());
                if !self.covered_above(higher_start, damage) {
                    let outcome = self.render_region(damage)?;
                    let stats = self.completion_stats(0, &outcome);
                    self.send_completion(seq, stats)?;
                    return Ok(());
                }
            }
        }
        self.send_completion(seq, PresentedStats::skipped(0))?;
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
                    epoch,
                    seq,
                    layer,
                    damage,
                    ..
                } => {
                    if epoch != self.epoch {
                        return Err("present epoch mismatch".to_string());
                    }
                    if self.handle_present(seq, layer, &damage, fds)?.is_some() {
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
                    damage,
                } => {
                    if epoch != self.epoch {
                        return Err("present arena epoch mismatch".to_string());
                    }
                    if self
                        .handle_present_arena(seq, layer, offset, len, &damage, fds)?
                        .is_some()
                    {
                        return Ok(());
                    }
                }
                Message::Scene {
                    epoch,
                    seq,
                    layers,
                    damage,
                } => {
                    if epoch != self.epoch {
                        return Err("scene epoch mismatch".to_string());
                    }
                    if self.handle_scene(seq, layers, &damage, fds)?.is_some() {
                        return Ok(());
                    }
                }
                Message::SceneArena {
                    epoch,
                    seq,
                    layers,
                    damage,
                } => {
                    if epoch != self.epoch {
                        return Err("scene arena epoch mismatch".to_string());
                    }
                    if self
                        .handle_scene_arena(seq, layers, &damage, fds)?
                        .is_some()
                    {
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
    let output_state = FrameWriterState::new(&output, opts.width, opts.height)
        .map_err(|e| format!("output writer state: {e}"))?;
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
        output_state,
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
        sync_logged: false,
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
            src_width: 0,
            src_height: 0,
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
            src_width: 0,
            src_height: 0,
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

    #[derive(Clone)]
    struct SceneLayer {
        meta: LayerMeta,
        pixels: Vec<u8>,
    }

    fn argb_pattern(width: u32, height: u32, seed: u8) -> Vec<u8> {
        let mut v = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                let b = (x + u32::from(seed) * 3) % 101;
                let g = (y + u32::from(seed) * 5) % 101;
                let r = (u32::from(seed) * 7 + 20) % 101;
                // Valid premultiplied ARGB8888 bytes (channels <= alpha).
                v.extend_from_slice(&[b as u8, g as u8, r as u8, 128]);
            }
        }
        v
    }

    fn base_meta(id: u32, width: u32, height: u32, x: i32, y: i32) -> LayerMeta {
        LayerMeta {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: u64::from(id),
            },
            snapshot: crate::core::SnapshotId(u64::from(id)),
            generation: 1,
            width,
            height,
            x,
            y,
            tile_width: width,
            tile_height: height,
            format: PixelFormat::Xrgb8888,
            stack: id.saturating_sub(1),
            border: crate::core::BorderStyle::default(),
            src_x: 0,
            src_y: 0,
            src_width: 0,
            src_height: 0,
            clip: crate::core::ClipRect::NONE,
            dim: 0,
            opacity: 1000,
        }
    }

    fn software_oracle(scene: &[SceneLayer], width: u32, height: u32) -> Vec<u8> {
        let views: Vec<LayerView<'_>> = scene
            .iter()
            .map(|layer| LayerView {
                meta: layer.meta,
                pixels: &layer.pixels,
            })
            .collect();
        let mut out = vec![0u8; (width * height * 4) as usize];
        assert!(compose_views_into(&mut out, width, height, &views));
        out
    }

    fn copy_pattern_region(
        dst: &mut [u8],
        dst_width: u32,
        src: &[u8],
        region: (u32, u32, u32, u32),
    ) {
        let (x, y, w, h) = region;
        for oy in y..y + h {
            let start = ((oy * dst_width + x) * 4) as usize;
            let end = start + (w * 4) as usize;
            dst[start..end].copy_from_slice(&src[start..end]);
        }
    }

    fn import_scene(comp: &mut GlesCompositor, scene: &[SceneLayer]) -> Vec<GlesLayer> {
        scene
            .iter()
            .map(|layer| {
                comp.import_layer(&layer.meta, &layer.pixels)
                    .expect("import")
            })
            .collect()
    }

    fn assert_matches_oracle(
        buf: &[u8],
        scene: &[SceneLayer],
        width: u32,
        height: u32,
        what: &str,
    ) {
        let expected = software_oracle(scene, width, height);
        if buf != expected.as_slice() {
            let byte = buf
                .iter()
                .zip(expected.iter())
                .position(|(a, b)| a != b)
                .unwrap();
            let pixel = byte / 4;
            let x = pixel % width as usize;
            let y = pixel / width as usize;
            panic!(
                "{what}: GL partial composition differs from software oracle at x={x} y={y} channel={} got={:?} expected={:?}",
                byte % 4,
                &buf[pixel * 4..pixel * 4 + 4],
                &expected[pixel * 4..pixel * 4 + 4]
            );
        }
    }

    #[test]
    fn sync_gate_requires_current_completion_and_rejects_stale_or_failed() {
        let mut gate = SyncGate::begin(7);
        assert_eq!(gate.authorize_publication(7), Err("fence_pending"));
        assert!(!gate.complete(6, FenceEvidence::Signaled));
        assert_eq!(gate.authorize_publication(7), Err("fence_pending"));
        let evidence = FenceEvidence::EglFence { native: false };
        assert!(gate.complete(7, evidence));
        assert_eq!(gate.authorize_publication(7), Ok(evidence));
        assert!(!gate.complete(7, FenceEvidence::Signaled));
        assert_eq!(gate.authorize_publication(7), Ok(evidence));
        assert_eq!(gate.authorize_publication(8), Err("stale_fence_generation"));

        let mut failed = SyncGate::begin(8);
        assert!(failed.fail(8));
        assert_eq!(failed.authorize_publication(8), Err("fence_failed"));
        assert!(!failed.complete(8, FenceEvidence::Signaled));
        assert_eq!(failed.authorize_publication(8), Err("fence_failed"));
        assert!(!failed.fail(7));
    }

    #[test]
    fn gl_damage_composition_matches_full_oracle_across_scene_sequence() {
        const W: u32 = 96;
        const H: u32 = 64;
        let mut comp = GlesCompositor::new(W, H).expect("GL compositor");
        let meta_a = base_meta(1, 60, 40, 8, 6);
        let mut meta_b = base_meta(2, 36, 28, 28, 18);
        meta_b.format = PixelFormat::Argb8888;
        let mut scene = vec![
            SceneLayer {
                meta: meta_a,
                pixels: xrgb_pattern(60, 40, 3),
            },
            SceneLayer {
                meta: meta_b,
                pixels: argb_pattern(36, 28, 9),
            },
        ];
        let full = Rect::from_xywh(0, 0, i64::from(W), i64::from(H));
        let mut renders = 0u32;
        let mut buf = Vec::new();

        // Initial full composition establishes the persistent target history.
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, full, &mut buf)
            .expect("initial full");
        renders += 1;
        assert_eq!(report.region, full);
        assert_eq!(report.readback_pixels, W * H);
        assert_matches_oracle(&buf, &scene, W, H, "initial full");
        assert!(matches!(
            report.fence,
            FenceEvidence::EglFence { native: false } | FenceEvidence::Signaled
        ));

        // Content-only partial update overlapping the transparent ARGB layer.
        scene[0].meta.generation = 2;
        scene[0].meta.snapshot = crate::core::SnapshotId(11);
        let new_pixels = xrgb_pattern(60, 40, 21);
        copy_pattern_region(&mut scene[0].pixels, 60, &new_pixels, (10, 8, 30, 20));
        let damage = Rect::from_xywh(18, 14, 30, 20);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("partial content");
        renders += 1;
        assert!(!report.full_recompose);
        assert_eq!(report.region, damage);
        assert_eq!(report.readback_pixels, 30 * 20);
        assert_matches_oracle(&buf, &scene, W, H, "partial content");

        // Move: old/new layer rectangles (fallback damage).
        let old_rect = layer_rect(&scene[0].meta);
        scene[0].meta.x = 20;
        scene[0].meta.y = 10;
        scene[0].meta.generation = 3;
        scene[0].meta.snapshot = crate::core::SnapshotId(12);
        scene[0].pixels = xrgb_pattern(60, 40, 31);
        let new_rect = layer_rect(&scene[0].meta);
        let damage = old_rect.union(new_rect).clip_to(W, H);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp.render_damage(&refs, damage, &mut buf).expect("move");
        renders += 1;
        assert!(!report.full_recompose);
        assert_eq!(report.region, damage);
        assert_matches_oracle(&buf, &scene, W, H, "move");

        // Border, opacity and content change together.
        let old_rect = layer_rect(&scene[0].meta);
        scene[0].meta.border = crate::core::BorderStyle {
            width: 2,
            rgb: 0x336699,
        };
        scene[0].meta.opacity = 500;
        scene[0].meta.generation = 4;
        scene[0].meta.snapshot = crate::core::SnapshotId(13);
        scene[0].pixels = xrgb_pattern(60, 40, 41);
        let new_rect = layer_rect(&scene[0].meta);
        let damage = old_rect.union(new_rect).clip_to(W, H);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("border/opacity");
        renders += 1;
        assert!(!report.full_recompose);
        // Fractional opacity blending rounds one channel differently between
        // the software integer oracle and GL's blend unit; compare this step
        // byte-exactly against the full GL composition instead.
        let mut full_gl = Vec::new();
        comp.render_layers(&refs, &mut full_gl)
            .expect("border/opacity full GL");
        renders += 1;
        assert_eq!(
            buf, full_gl,
            "border/opacity: GL partial composition must match full GL composition"
        );

        // Restore full opacity while keeping the border: software and GL are
        // byte-identical again for the remaining sequence.
        scene[0].meta.opacity = 1000;
        let damage = layer_rect(&scene[0].meta).clip_to(W, H);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("opacity reset");
        renders += 1;
        assert!(!report.full_recompose);
        assert_matches_oracle(&buf, &scene, W, H, "opacity reset");

        // Partial region crossing the border ring and background.
        let damage = Rect::from_xywh(16, 6, 14, 18);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("border crossing");
        renders += 1;
        assert!(!report.full_recompose);
        assert_eq!(report.region, damage);
        assert_matches_oracle(&buf, &scene, W, H, "border crossing");

        // Dim change affects the full background: full-output damage.
        scene[0].meta.dim = 51;
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp.render_damage(&refs, full, &mut buf).expect("dim full");
        renders += 1;
        assert!(!report.full_recompose);
        assert_eq!(report.region, full);
        assert_matches_oracle(&buf, &scene, W, H, "dim full");

        // Partial content update in a dimmed scene (dimmed background cache).
        scene[0].meta.generation = 5;
        scene[0].meta.snapshot = crate::core::SnapshotId(14);
        let new_pixels = xrgb_pattern(60, 40, 51);
        copy_pattern_region(&mut scene[0].pixels, 60, &new_pixels, (10, 10, 20, 15));
        let damage = Rect::from_xywh(30, 20, 20, 15);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("dim partial");
        renders += 1;
        assert!(!report.full_recompose);
        assert_matches_oracle(&buf, &scene, W, H, "dim partial");

        // Add an opaque top layer; occlusion decision matches software.
        let meta_c = base_meta(3, 45, 35, 25, 15);
        scene.push(SceneLayer {
            meta: meta_c,
            pixels: xrgb_pattern(45, 35, 61),
        });
        let damage = layer_rect(&meta_c).clip_to(W, H);
        let gl_layers = import_scene(&mut comp, &scene);
        let covered_inside = Rect::from_xywh(30, 20, 25, 20);
        let covered_outside = Rect::from_xywh(30, 20, 60, 20);
        assert!(covered_above_layers(&gl_layers, 1, covered_inside));
        assert!(!covered_above_layers(&gl_layers, 1, covered_outside));
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("add opaque");
        renders += 1;
        assert!(!report.full_recompose);
        assert_matches_oracle(&buf, &scene, W, H, "add opaque");

        // ARGB layer is never treated as an occluder.
        let mut two = import_scene(&mut comp, &scene[..2]);
        assert!(!covered_above_layers(
            &two,
            1,
            Rect::from_xywh(30, 20, 10, 10)
        ));
        two.clear();

        // Remove the opaque top layer, then the transparent layer.
        let removed = scene.pop().expect("top layer");
        let damage = layer_rect(&removed.meta).clip_to(W, H);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("remove top");
        renders += 1;
        assert!(!report.full_recompose);
        assert_matches_oracle(&buf, &scene, W, H, "remove top");

        let removed = scene.remove(1);
        let damage = layer_rect(&removed.meta).clip_to(W, H);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("remove transparent");
        renders += 1;
        assert!(!report.full_recompose);
        assert_matches_oracle(&buf, &scene, W, H, "remove transparent");

        // Recovery: invalidated target forces full recomposition and readback
        // even when a small damage region was requested.
        comp.invalidate();
        let tiny = Rect::from_xywh(1, 1, 5, 5);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, tiny, &mut buf)
            .expect("recovery full");
        renders += 1;
        assert!(report.full_recompose);
        assert_eq!(report.region, full);
        assert_eq!(report.readback_pixels, W * H);
        assert_matches_oracle(&buf, &scene, W, H, "recovery full");

        // Partial updates resume after the recovered full target.
        scene[0].meta.generation = 6;
        scene[0].meta.snapshot = crate::core::SnapshotId(15);
        let new_pixels = xrgb_pattern(60, 40, 71);
        copy_pattern_region(&mut scene[0].pixels, 60, &new_pixels, (20, 5, 15, 12));
        let damage = Rect::from_xywh(40, 15, 15, 12);
        let gl_layers = import_scene(&mut comp, &scene);
        let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
        let report = comp
            .render_damage(&refs, damage, &mut buf)
            .expect("post recovery partial");
        renders += 1;
        assert!(!report.full_recompose);
        assert_matches_oracle(&buf, &scene, W, H, "post recovery partial");

        let counters = comp.sync_counters();
        assert_eq!(counters.timeouts, 0);
        assert_eq!(counters.failures, 0);
        assert_eq!(
            counters.signaled + counters.egl_fence_completed + counters.egl_native_fence_completed,
            u64::from(renders)
        );
        assert_eq!(counters.egl_native_fence_completed, 0);
    }

    #[test]
    fn gl_partial_publication_alternates_slots_and_matches_read_frame() {
        const W: u32 = 32;
        const H: u32 = 24;
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = base.join(format!("pikes-gles-unit-{}.frame", std::process::id()));
        let file = crate::output::create_output_file(&path, W, H).expect("output file");
        let reader = File::open(&path).expect("reader");
        let mut comp = GlesCompositor::new(W, H).expect("GL compositor");
        let meta = base_meta(1, 16, 12, 4, 3);
        let mut scene = vec![SceneLayer {
            meta,
            pixels: xrgb_pattern(16, 12, 1),
        }];
        let mut state = FrameWriterState::new(&file, W, H).expect("writer state");
        let mut seq = 0u64;
        let full_damage = Rect::from_xywh(0, 0, i64::from(W), i64::from(H));
        let mut buf = Vec::new();

        let publish = |comp: &mut GlesCompositor,
                       scene: &mut Vec<SceneLayer>,
                       buf: &mut Vec<u8>,
                       state: &mut FrameWriterState,
                       seq: &mut u64,
                       damage: Rect,
                       output_damage: Option<OutputDamage>|
         -> OutputPublication {
            let gl_layers = import_scene(comp, scene);
            let refs: Vec<&GlesLayer> = gl_layers.iter().collect();
            let report = comp
                .render_damage(&refs, damage, buf)
                .expect("render damage");
            *seq += 1;
            let header = OutputHeader {
                version: OUTPUT_VERSION,
                format: OUTPUT_FORMAT_XRGB8888,
                width: W,
                height: H,
                epoch: 1,
                seq: *seq,
                pid: std::process::id(),
            };
            let publication = state
                .write_frame_damage(&file, &header, buf, output_damage)
                .expect("publish");
            let (got, pixels) = crate::output::read_frame(&reader, (W * H * 4) as usize)
                .expect("read frame")
                .expect("valid frame");
            assert_eq!(got.seq, *seq);
            assert_eq!(got.epoch, 1);
            assert_matches_oracle(&pixels, scene, W, H, "published frame");
            assert_eq!(pixels, buf.as_slice());
            let _ = report;
            publication
        };

        // First two publications write full slots (both initially invalid).
        let p1 = publish(
            &mut comp,
            &mut scene,
            &mut buf,
            &mut state,
            &mut seq,
            full_damage,
            None,
        );
        assert!(p1.full && !p1.partial);
        assert_eq!(p1.slots_valid, 1);
        assert_eq!(p1.pixel_bytes, W * H * 4);
        let region = Rect::from_xywh(6, 5, 8, 6);
        let region_ipc = OutputDamage::from_xyxy(6, 5, 14, 11, W, H);
        scene[0].meta.generation = 2;
        scene[0].meta.snapshot = crate::core::SnapshotId(21);
        let new_pixels = xrgb_pattern(16, 12, 2);
        copy_pattern_region(&mut scene[0].pixels, 16, &new_pixels, (2, 2, 8, 6));
        let p2 = publish(
            &mut comp, &mut scene, &mut buf, &mut state, &mut seq, region, region_ipc,
        );
        assert!(p2.full && !p2.partial);
        assert_eq!(p2.slots_valid, 2);
        assert_eq!(p2.pixel_bytes, W * H * 4);

        // Steady same-region update writes only the damaged rows.
        scene[0].meta.generation = 3;
        scene[0].meta.snapshot = crate::core::SnapshotId(22);
        let new_pixels = xrgb_pattern(16, 12, 3);
        copy_pattern_region(&mut scene[0].pixels, 16, &new_pixels, (2, 2, 8, 6));
        let p3 = publish(
            &mut comp, &mut scene, &mut buf, &mut state, &mut seq, region, region_ipc,
        );
        assert!(p3.partial && !p3.full);
        assert_eq!(p3.slots_valid, 2);
        assert_eq!(p3.pixel_bytes, 8 * 6 * 4);
        assert_eq!(p3.write_bytes, 8 * 6 * 4 + 64);

        // Overlapping smaller region stays partial with the accumulated union.
        let region2 = Rect::from_xywh(10, 7, 4, 4);
        let region2_ipc = OutputDamage::from_xyxy(10, 7, 14, 11, W, H);
        scene[0].meta.generation = 4;
        scene[0].meta.snapshot = crate::core::SnapshotId(23);
        let new_pixels = xrgb_pattern(16, 12, 4);
        copy_pattern_region(&mut scene[0].pixels, 16, &new_pixels, (6, 4, 4, 4));
        let p4 = publish(
            &mut comp,
            &mut scene,
            &mut buf,
            &mut state,
            &mut seq,
            region2,
            region2_ipc,
        );
        assert!(p4.partial && !p4.full);
        assert_eq!(p4.slots_valid, 2);
        assert_eq!(p4.pixel_bytes, 8 * 6 * 4);

        // Restarted writer marks both slots invalid: two full writes again.
        let mut restarted = FrameWriterState::new(&file, W, H).expect("restarted state");
        scene[0].meta.generation = 5;
        scene[0].meta.snapshot = crate::core::SnapshotId(24);
        let new_pixels = xrgb_pattern(16, 12, 5);
        copy_pattern_region(&mut scene[0].pixels, 16, &new_pixels, (2, 2, 8, 6));
        let p5 = publish(
            &mut comp,
            &mut scene,
            &mut buf,
            &mut restarted,
            &mut seq,
            region,
            region_ipc,
        );
        assert!(p5.full && !p5.partial);
        assert_eq!(p5.slots_valid, 1);
        scene[0].meta.generation = 6;
        scene[0].meta.snapshot = crate::core::SnapshotId(25);
        let new_pixels = xrgb_pattern(16, 12, 6);
        copy_pattern_region(&mut scene[0].pixels, 16, &new_pixels, (2, 2, 8, 6));
        let p6 = publish(
            &mut comp,
            &mut scene,
            &mut buf,
            &mut restarted,
            &mut seq,
            region,
            region_ipc,
        );
        assert!(p6.full && !p6.partial);
        assert_eq!(p6.slots_valid, 2);
        scene[0].meta.generation = 7;
        scene[0].meta.snapshot = crate::core::SnapshotId(26);
        let new_pixels = xrgb_pattern(16, 12, 7);
        copy_pattern_region(&mut scene[0].pixels, 16, &new_pixels, (2, 2, 8, 6));
        let p7 = publish(
            &mut comp,
            &mut scene,
            &mut buf,
            &mut restarted,
            &mut seq,
            region,
            region_ipc,
        );
        assert!(p7.partial && !p7.full);
        assert_eq!(p7.pixel_bytes, 8 * 6 * 4);
        assert_eq!(p7.write_bytes, 8 * 6 * 4 + 64);

        let _ = std::fs::remove_file(&path);
    }
}
