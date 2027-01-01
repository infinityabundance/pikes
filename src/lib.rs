//! Pikes: recoverable, adaptive display system (M0 development slice).
//!
//! Modules:
//! - [`arena`]: authority-owned snapshot arena (persistent slots and mappings).
//! - [`core`]: pure deterministic session state and transitions (no unsafe),
//!   including the bounded redacted diagnostic journal.
//! - [`ipc`]: bounded authority/worker IPC with descriptor passing.
//! - [`output`]: headless software output frame format.
//! - [`backend`]: replaceable software presentation worker.
//! - [`session`]: persistent session authority and Wayland compatibility.
//! - [`ctl`]: private control socket client helper.

pub mod arena;
pub mod backend;
pub mod core;
pub mod ctl;
pub(crate) mod hex;
pub mod ipc;
pub mod omarchy;
pub mod output;
pub mod session;
pub mod supervisor;
