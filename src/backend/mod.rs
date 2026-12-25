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
