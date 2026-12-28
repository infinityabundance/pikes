//! Presentation backends. M0 ships the software headless worker.

pub mod software;
pub mod worker;

#[cfg(feature = "accelerated-seam")]
pub mod accelerated_probe;

#[cfg(feature = "accelerated-gl")]
pub mod egl_probe;
#[cfg(feature = "accelerated-gl")]
pub mod gles_worker;

// Guest-local DRM/VKMS capability probe; compiled only for the synthetic
// QEMU TCG court and never used by the session authority or worker.
#[cfg(feature = "drm-court")]
pub mod drm_probe;

// Guest-local DRM recovery court coordinator and replaceable worker fixtures.
// Compiled only for the synthetic QEMU TCG court; never linked into default builds.
#[cfg(feature = "drm-court")]
pub mod drm_court;
#[cfg(feature = "drm-court")]
pub mod drm_court_worker;

// Guest-only M2(c) Smithay DRM stack seam probe (DrmDevice/Gbm/EGL/
// DrmCompositor on virtual guest drivers). Never linked into default builds.
#[cfg(feature = "drm-smithay-seam")]
pub mod drm_smithay_seam;

// Guest-only integrated session court (real Wayland client -> persistent
// authority -> replaceable guest presentation worker -> VKMS -> independent
// writeback oracle). Never linked into default builds.
#[cfg(feature = "drm-session-court")]
pub mod drm_session_client;
#[cfg(feature = "drm-session-court")]
pub mod drm_session_court;
#[cfg(feature = "drm-session-court")]
pub mod drm_session_keeper;
#[cfg(feature = "drm-session-court")]
pub mod drm_session_oracle;
#[cfg(feature = "drm-session-court")]
pub mod drm_session_worker;
// Guest-only deterministic VKMS writeback pending-job failure-boundary fixture.
#[cfg(feature = "drm-session-court")]
pub mod drm_wb_crash;

// Guest-only seat broker + virtual-device input court: guest-local uinput
// devices, real kernel evdev normalization and neutral authority input-source
// delivery. Never linked into production authority/worker builds.
#[cfg(feature = "seat-court")]
pub mod seat_broker;
#[cfg(feature = "seat-court")]
pub mod seat_client;
#[cfg(feature = "seat-court")]
pub mod seat_court;

// Replaceable nested presentation backend: a worker process that presents
// committed scene frames into a fixed 1280x720 parent Wayland xdg_toplevel and
// forwards parent keyboard/pointer events to the trusted input-source IPC.
// Non-default; never linked into the production authority by default.
#[cfg(feature = "nested-presenter")]
pub mod nested_worker;

// Guest-only bounded nested court coordinator and uinput parent-input fixture.
// Non-default; never linked into production authority/worker builds.
#[cfg(feature = "nested-court")]
pub mod nested_bench;
#[cfg(feature = "nested-court")]
pub mod nested_court;
#[cfg(feature = "nested-court")]
pub mod nested_input;
