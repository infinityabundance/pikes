//! Pikes: recoverable, adaptive display system (M0 development slice).
//!
//! Modules:
//! - [`core`]: pure deterministic session state and transitions (no unsafe).
//! - [`ipc`]: bounded authority/worker IPC with descriptor passing.
//! - [`output`]: headless software output frame format.
//! - [`backend`]: replaceable software presentation worker.
//! - [`session`]: persistent session authority and Wayland compatibility.
//! - [`ctl`]: private control socket client helper.

pub mod backend;
pub mod core;
pub mod ctl;
pub mod ipc;
pub mod output;
pub mod session;
