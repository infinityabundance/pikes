//! Presentation backends. M0 ships the software headless worker.

pub mod software;
pub mod worker;

#[cfg(feature = "accelerated-seam")]
pub mod accelerated_probe;

#[cfg(feature = "accelerated-gl")]
pub mod egl_probe;
#[cfg(feature = "accelerated-gl")]
pub mod gles_worker;
