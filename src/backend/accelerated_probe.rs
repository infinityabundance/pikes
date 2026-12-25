//! Compile-only M2 seam probe for a replaceable accelerated presentation worker.
//!
//! This module is gated behind the non-default `accelerated-seam` Cargo
//! feature. It type-checks the public Smithay 0.7.1 worker-side seam described
//! in `docs/smithay-seam.md` §3.2–3.6 and §5 using concrete DRM/GBM/EGL/GLES
//! types:
//!
//! - a custom `Element + RenderElement<GlesRenderer>` carrying external
//!   authority identities (`SurfaceKey`, `SnapshotId`, generation, epoch) and
//!   no `WlSurface`/`WlBuffer` requirement;
//! - a custom `ExportFramebuffer<GbmBuffer>` consistent with the observed
//!   bounds, alongside the worker allocator/exporter/compositor aliases;
//! - compile-time `Send`/`Sync` assertions for the concrete worker composition
//!   types, including the observed `GlesRenderer !Send`/`!Sync` fact.
//!
//! Nothing here is called at runtime: there is no GPU/EGL initialization, no
//! worker spawn change and no authority-visible API. The authority/pure-core
//! modules must never depend on this module (enforced by
//! `tests/authority_boundary.rs`).
#![deny(unsafe_code)]

use std::fmt;
use std::os::unix::io::AsFd;

use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBuffer};
use smithay::backend::allocator::{Allocator, Fourcc};
use smithay::backend::drm::compositor::{DrmCompositor, FrameFlags};
use smithay::backend::drm::exporter::gbm::GbmFramebufferExporter;
use smithay::backend::drm::exporter::{ExportBuffer, ExportFramebuffer};
use smithay::backend::drm::gbm::GbmFramebuffer;
use smithay::backend::drm::{DrmDevice, DrmDeviceFd, DrmEvent, DrmSurface, Framebuffer};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::gles::{GlesError, GlesFrame, GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::{CommitCounter, DamageSet, OpaqueRegions};
use smithay::backend::renderer::{Bind, Color32F, Frame, ImportDma, ImportMem, Renderer};
use smithay::backend::session::libseat::LibSeatSession;
use smithay::backend::session::Session;
use smithay::backend::udev::{UdevBackend, UdevEvent};
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Size, Transform};

use crate::core::{SnapshotId, SurfaceKey, WorkerEpoch};

/// Authority-provided identity carried by a worker-side probe element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeElementMetadata {
    pub surface: SurfaceKey,
    pub snapshot: SnapshotId,
    pub generation: u64,
    pub epoch: WorkerEpoch,
}

/// Custom worker render element carrying authority-owned identities and a
/// renderer texture. It deliberately does not wrap a `WlSurface` or `WlBuffer`.
#[derive(Debug)]
pub struct ProbeElement {
    id: Id,
    commit: CommitCounter,
    src: Rectangle<f64, BufferCoords>,
    geometry: Rectangle<i32, Physical>,
    texture: GlesTexture,
    metadata: ProbeElementMetadata,
}

impl ProbeElement {
    /// Compile-time construction/typing helper. Never called at runtime.
    pub fn new(
        surface: SurfaceKey,
        snapshot: SnapshotId,
        generation: u64,
        epoch: WorkerEpoch,
        size: Size<i32, BufferCoords>,
        texture: GlesTexture,
    ) -> Self {
        Self {
            id: Id::new(),
            commit: CommitCounter::default(),
            src: Rectangle::from_size(size).to_f64(),
            geometry: Rectangle::from_size(size.to_logical(1, Transform::Normal).to_physical(1)),
            texture,
            metadata: ProbeElementMetadata {
                surface,
                snapshot,
                generation,
                epoch,
            },
        }
    }

    pub fn metadata(&self) -> ProbeElementMetadata {
        self.metadata
    }
}

impl Element for ProbeElement {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        self.src
    }

    fn transform(&self) -> Transform {
        Transform::Normal
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }

    fn damage_since(
        &self,
        _scale: Scale<f64>,
        commit: Option<CommitCounter>,
    ) -> DamageSet<i32, Physical> {
        if commit == Some(self.commit) {
            DamageSet::default()
        } else {
            DamageSet::from_slice(&[self.geometry])
        }
    }

    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        OpaqueRegions::from_slice(&[self.geometry])
    }

    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for ProbeElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        <GlesFrame<'_, '_> as Frame>::render_texture_from_to(
            frame,
            &self.texture,
            src,
            dst,
            damage,
            opaque_regions,
            Transform::Normal,
            1.0,
        )
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        // No Wayland buffer is exposed, so DrmCompositor composites this
        // element on the worker swapchain instead of direct scan-out
        // (`docs/smithay-seam.md` §3.4/§3.8).
        None
    }
}

/// Error returned by [`ProbeExporter`]. Never constructed at runtime.
#[derive(Debug, Clone, Copy)]
pub struct ProbeExportError;

impl fmt::Display for ProbeExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("compile-only probe exporter does not add framebuffers")
    }
}

impl std::error::Error for ProbeExportError {}

/// Custom exporter shape with concrete GBM/DRM associated types, mirroring
/// `docs/smithay-seam.md` §3.6.
#[derive(Debug, Clone, Copy)]
pub struct ProbeExporter;

impl ExportFramebuffer<GbmBuffer> for ProbeExporter {
    type Framebuffer = GbmFramebuffer;
    type Error = ProbeExportError;

    fn add_framebuffer(
        &self,
        _drm: &DrmDeviceFd,
        _buffer: ExportBuffer<'_, GbmBuffer>,
        _use_opaque: bool,
    ) -> Result<Option<Self::Framebuffer>, Self::Error> {
        Ok(None)
    }

    fn can_add_framebuffer(&self, _buffer: &ExportBuffer<'_, GbmBuffer>) -> bool {
        false
    }
}

/// Worker-owned allocator/exporter/compositor aliases for one concrete output.
pub type WorkerAllocator = GbmAllocator<DrmDeviceFd>;
pub type WorkerExporter = GbmFramebufferExporter<DrmDeviceFd>;
pub type WorkerCompositor =
    DrmCompositor<WorkerAllocator, WorkerExporter, ProbeFrameToken, DrmDeviceFd>;

/// Per-frame completion token returned by `DrmCompositor::frame_submitted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProbeFrameToken {
    pub epoch: WorkerEpoch,
    pub seq: u64,
    pub surface: SurfaceKey,
    pub snapshot: SnapshotId,
    pub generation: u64,
}

pub fn seam_allocator_trait<A: Allocator>(_allocator: &A) {}

pub fn seam_framebuffer_trait<F: Framebuffer>(_framebuffer: &F) {}

pub fn seam_exporter_trait<F: ExportFramebuffer<GbmBuffer>>(_exporter: &F) {}

pub fn seam_element_trait<E: Element + RenderElement<GlesRenderer>>(_element: &E) {}

pub fn seam_renderer_trait<R: Renderer + Bind<Dmabuf>>(_renderer: &R) {}

/// Compile-only proof that the concrete worker aliases satisfy the observed
/// trait bounds.
pub fn seam_trait_bounds_typecheck(
    allocator: &WorkerAllocator,
    framebuffer: &GbmFramebuffer,
    probe_exporter: &ProbeExporter,
    worker_exporter: &WorkerExporter,
    element: &ProbeElement,
    renderer: &GlesRenderer,
) {
    seam_allocator_trait(allocator);
    seam_framebuffer_trait(framebuffer);
    seam_exporter_trait(probe_exporter);
    seam_exporter_trait(worker_exporter);
    seam_element_trait(element);
    seam_renderer_trait(renderer);
}

/// Compile-only check of the worker frame submission and completion API.
pub fn seam_composition_typecheck(
    compositor: &mut WorkerCompositor,
    renderer: &mut GlesRenderer,
    elements: &[ProbeElement],
    token: ProbeFrameToken,
) {
    if let Ok(frame) = compositor.render_frame::<GlesRenderer, ProbeElement>(
        renderer,
        elements,
        Color32F::TRANSPARENT,
        FrameFlags::DEFAULT,
    ) {
        let _frame_info = (frame.is_empty, frame.needs_sync());
        drop(frame);
        drop(compositor.queue_frame(token));
        drop(compositor.frame_submitted());
    }
    drop(compositor.commit_frame());
}

/// Compile-only check of the renderer import paths for SHM snapshots and
/// DMA-BUFs (`docs/smithay-seam.md` §5.2).
pub fn seam_import_typecheck(
    renderer: &mut GlesRenderer,
    dmabuf: &Dmabuf,
    memory: &[u8],
    size: Size<i32, BufferCoords>,
) {
    drop(renderer.import_dmabuf(dmabuf, None));
    drop(renderer.import_memory(memory, Fourcc::Argb8888, size, false));
}

/// Compile-only check of the DRM device/surface/event seam.
pub fn seam_device_typecheck(fd: DrmDeviceFd, surface: &DrmSurface, event: DrmEvent) {
    if let Ok((device, _notifier)) = DrmDevice::new(fd, true) {
        let _ = device.as_fd();
    }
    let _ = surface.crtc();
    let _ = surface.is_active();
    match event {
        DrmEvent::VBlank(_crtc) => {}
        DrmEvent::Error(_error) => {}
    }
}

/// Compile-only check of the libseat session seam.
pub fn seam_session_typecheck(session: LibSeatSession) -> bool {
    fn assert_session<S: Session>() {}
    assert_session::<LibSeatSession>();
    if let Ok((_session, _notifier)) = LibSeatSession::new() {
        return false;
    }
    session.is_active()
}

/// Compile-only check of the udev hotplug seam.
pub fn seam_udev_typecheck() {
    if let Ok(backend) = UdevBackend::new("seat0") {
        let _ = backend.device_list().count();
    }
    let _event = UdevEvent::Removed { device_id: 0 };
}

macro_rules! assert_impl {
    ($ty:ty: $($tr:path),+ $(,)?) => {
        const _: fn() = || {
            fn assert_bound<T: ?Sized $(+ $tr)+>() {}
            assert_bound::<$ty>();
        };
    };
}

macro_rules! assert_not_impl {
    ($ty:ty: $tr:path $(,)?) => {
        const _: fn() = || {
            trait AmbiguousIfImpl<A> {
                fn some_item() {}
            }
            impl<T: ?Sized> AmbiguousIfImpl<()> for T {}
            struct Marker;
            impl<T: ?Sized + $tr> AmbiguousIfImpl<Marker> for T {}
            let _ = Marker;
            let _ = <$ty as AmbiguousIfImpl<_>>::some_item;
        };
    };
}

// Positive assertions for concrete worker composition/output types.
assert_impl!(DrmDeviceFd: Send, Sync);
assert_impl!(DrmDevice: Send, Sync);
assert_impl!(ProbeFrameToken: Send, Sync);
assert_impl!(ProbeElement: Send, Sync);
assert_impl!(WorkerAllocator: Send);
assert_impl!(WorkerExporter: Send);
assert_impl!(WorkerCompositor: Send);

// Observed negative assertions from the pinned Smithay 0.7.1 source.
// GlesRenderer owns thread-local EGL/GL state (`PhantomData<*mut ()>`).
assert_not_impl!(GlesRenderer: Send);
assert_not_impl!(GlesRenderer: Sync);
// LibSeatSession holds Weak<LibSeatSessionImpl> (~ Rc/RefCell).
assert_not_impl!(LibSeatSession: Send);
assert_not_impl!(LibSeatSession: Sync);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ConnectionId;

    #[test]
    fn probe_compiles_and_external_ids_are_distinct() {
        let first = Id::new();
        let second = Id::new();
        assert_ne!(first, second);

        let metadata = ProbeElementMetadata {
            surface: SurfaceKey {
                connection: ConnectionId(1),
                surface: 2,
            },
            snapshot: SnapshotId(3),
            generation: 4,
            epoch: WorkerEpoch(5),
        };
        assert_eq!(metadata.generation, 4);
        let _ = metadata.snapshot;
        let _ = metadata.surface;
        let _ = metadata.epoch;

        let _composition: fn(
            &mut WorkerCompositor,
            &mut GlesRenderer,
            &[ProbeElement],
            ProbeFrameToken,
        ) = seam_composition_typecheck;
        let _imports: fn(&mut GlesRenderer, &Dmabuf, &[u8], Size<i32, BufferCoords>) =
            seam_import_typecheck;
        let _device: fn(DrmDeviceFd, &DrmSurface, DrmEvent) = seam_device_typecheck;
        let _session: fn(LibSeatSession) -> bool = seam_session_typecheck;
        let _udev: fn() = seam_udev_typecheck;
    }
}
