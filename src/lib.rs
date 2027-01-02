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

/// Order-preserving bounded in-place filter for small record vectors.
pub(crate) trait RetainCompact<T> {
    fn retain_compact(&mut self, keep: impl FnMut(&T) -> bool);
}

macro_rules! retain_compact_impl {
    ($ty:ty) => {
        impl<T> RetainCompact<T> for $ty {
            fn retain_compact(&mut self, mut keep: impl FnMut(&T) -> bool) {
                let mut index = 0usize;
                while index < self.len() {
                    if keep(&self[index]) {
                        index += 1;
                    } else {
                        drop(self.remove(index));
                    }
                }
            }
        }
    };
}

retain_compact_impl!(Vec<T>);
retain_compact_impl!(std::collections::VecDeque<T>);
