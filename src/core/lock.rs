//! Pure, deterministic authority-owned session-lock state helpers (M1.4).
//!
//! This module contains the normative `ext_session_lock_surface_v1`
//! configure/ack/commit state machine and the bounded lock constants. It has
//! no protocol objects, descriptors, clocks, renderer handles or unsafe code.
//!
//! Policy summary (documented in `docs/contracts.md` §25):
//! - A single fixed `HEADLESS-1` output is advertised; output tracking is keyed
//!   by a bounded output slot so future multi-output support can reuse the same
//!   per-output handshake checks.
//! - The lock client must create a lock surface for every relevant output,
//!   accept the immediate configure via `ack_configure`, and commit a buffer
//!   matching the configured output dimensions exactly.
//! - The compositor never sends `locked` until a lock surface is committed for
//!   every relevant output and the secure lock frame (only lock surfaces plus an
//!   authority-owned solid secure blank) has been presented by the current
//!   worker epoch.
//! - Once a lock request is granted the session is committed to fail-closed
//!   locking: losing the lock client/object never unlocks or restores ordinary
//!   client presentation. Only the owning client's valid `unlock_and_destroy`
//!   after `locked` unlocks.
#![deny(unsafe_code)]

use super::{SurfaceKey, MAX_LAYERS};

/// Number of outputs currently advertised by this milestone (one headless
/// output). Lock output state is keyed by a small slot index so multiple
/// outputs can be added without changing the handshake model.
pub const LOCK_OUTPUT_COUNT: u32 = 1;
/// Maximum simultaneously tracked lock surfaces for one lock object.
pub const MAX_LOCK_SURFACES: usize = 4;
/// Maximum lock-scene entries accepted by the core: one per lock surface plus
/// the authority-owned secure blank layer.
pub const MAX_LOCK_SCENE_LAYERS: usize = MAX_LOCK_SURFACES + 1;
/// Ordinary scene entry cap (unchanged `MAX_LAYERS`).
pub const MAX_REGULAR_SCENE_LAYERS: usize = MAX_LAYERS;
/// Distinctive solid color of the authority-owned secure blank layer
/// (`B, G, R, X` little-endian XRGB8888). It is always below any lock surface
/// content so an ARGB lock surface can never reveal ordinary scene pixels.
pub const SECURE_BLANK_COLOR: [u8; 4] = [0x00, 0x00, 0x00, 0xFF];

/// Protocol error for the lock-surface configure/ack/commit machine, mapped by
/// the authority to `ext_session_lock_surface_v1.error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockSurfaceError {
    CommitBeforeFirstAck,
    NullBuffer,
    DimensionsMismatch,
    InvalidSerial,
}

/// Pure configure/ack/commit state for one `ext_session_lock_surface_v1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockSurfaceHandshake {
    /// Latest configure serial sent to this lock surface. Nonzero and
    /// monotonically increasing per surface.
    pub serial: u32,
    /// Last acknowledged configure serial; an ack consumes this and all older
    /// configure serials.
    pub acked_serial: Option<u32>,
    /// Configured width in surface-local coordinates (initial output width).
    pub width: u32,
    /// Configured height in surface-local coordinates (initial output height).
    pub height: u32,
    /// True once a configure serial has been acknowledged.
    pub configured: bool,
    /// True once a matching buffer has been committed and accepted.
    pub mapped: bool,
}

impl LockSurfaceHandshake {
    /// Create the state for a new lock surface and return the initial configure
    /// serial to send immediately on creation (`serial` starts at 1).
    pub fn new(width: u32, height: u32) -> (Self, u32) {
        let state = Self {
            serial: 1,
            acked_serial: None,
            width,
            height,
            configured: false,
            mapped: false,
        };
        (state, state.serial)
    }

    /// Produce a new configure serial after an output-size change (not used by
    /// the fixed single-output milestone but keeps per-output state complete).
    pub fn reconfigure(&mut self, width: u32, height: u32) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        if self.serial == 0 {
            self.serial = 1;
        }
        self.width = width;
        self.height = height;
        // The consumed-ack watermark survives reconfiguration so old serials
        // remain invalid; the latest configure must be acknowledged again.
        self.configured = false;
        self.serial
    }

    /// Apply `ack_configure`: valid iff nonzero, not newer than the latest sent
    /// configure, and strictly greater than any previously acknowledged serial.
    pub fn ack_configure(&mut self, serial: u32) -> Result<(), LockSurfaceError> {
        let valid = serial != 0
            && serial <= self.serial
            && self.acked_serial.is_none_or(|acked| serial > acked);
        if !valid {
            return Err(LockSurfaceError::InvalidSerial);
        }
        self.acked_serial = Some(serial);
        self.configured = serial == self.serial;
        Ok(())
    }

    /// Validate a `wl_surface.commit` on the lock surface. Any commit before
    /// the first configure ack is `commit_before_first_ack`; any commit with a
    /// null/absent buffer is `null_buffer`; a buffer not matching the acked
    /// configure dimensions is `dimensions_mismatch`.
    pub fn validate_commit(&self, buffer_size: Option<(u32, u32)>) -> Result<(), LockSurfaceError> {
        if !self.configured || self.acked_serial.is_none() {
            return Err(LockSurfaceError::CommitBeforeFirstAck);
        }
        let Some((width, height)) = buffer_size else {
            return Err(LockSurfaceError::NullBuffer);
        };
        if width != self.width || height != self.height {
            return Err(LockSurfaceError::DimensionsMismatch);
        }
        Ok(())
    }

    /// Mark the surface mapped after an accepted matching buffer commit.
    pub fn mark_mapped(&mut self) {
        self.mapped = true;
    }
}

/// Relevant output slot helper: the single advertised output is slot 0.
pub fn output_slot_for_index(index: u32) -> Option<u32> {
    (index < LOCK_OUTPUT_COUNT).then_some(index)
}

/// True when `key` is the authority-owned secure blank surface key
/// (connection 0 is reserved for internal secure scene entries).
pub fn is_secure_blank_key(key: SurfaceKey) -> bool {
    key.connection.0 == 0 && key.surface == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ConnectionId;

    #[test]
    fn lock_surface_handshake_enforces_ack_commit_order_and_dimensions() {
        let (mut hs, serial) = LockSurfaceHandshake::new(320, 240);
        assert_eq!(serial, 1);
        assert_eq!(
            hs.validate_commit(Some((320, 240))),
            Err(LockSurfaceError::CommitBeforeFirstAck)
        );
        assert_eq!(
            hs.validate_commit(None),
            Err(LockSurfaceError::CommitBeforeFirstAck)
        );
        // Never-sent, zero and unknown serials are invalid before any ack.
        assert_eq!(hs.ack_configure(0), Err(LockSurfaceError::InvalidSerial));
        assert_eq!(hs.ack_configure(2), Err(LockSurfaceError::InvalidSerial));
        assert_eq!(hs.ack_configure(1), Ok(()));
        assert_eq!(hs.ack_configure(1), Err(LockSurfaceError::InvalidSerial));
        // Null/absent buffer is always a protocol error after ack.
        assert_eq!(hs.validate_commit(None), Err(LockSurfaceError::NullBuffer));
        // Dimensions must match the acked configure exactly.
        assert_eq!(
            hs.validate_commit(Some((319, 240))),
            Err(LockSurfaceError::DimensionsMismatch)
        );
        assert_eq!(
            hs.validate_commit(Some((320, 239))),
            Err(LockSurfaceError::DimensionsMismatch)
        );
        assert_eq!(hs.validate_commit(Some((320, 240))), Ok(()));
        hs.mark_mapped();
        assert!(hs.mapped);

        // Reconfigure bumps serial, consumes old watermark and requires a new ack.
        let new_serial = hs.reconfigure(160, 120);
        assert_eq!(new_serial, 2);
        assert_eq!(
            hs.validate_commit(Some((160, 120))),
            Err(LockSurfaceError::CommitBeforeFirstAck)
        );
        assert_eq!(
            hs.ack_configure(1),
            Err(LockSurfaceError::InvalidSerial),
            "consumed ack watermark survives reconfigure"
        );
        assert_eq!(hs.ack_configure(2), Ok(()));
        assert_eq!(hs.validate_commit(Some((160, 120))), Ok(()));
        assert_eq!(hs.ack_configure(2), Err(LockSurfaceError::InvalidSerial));
    }

    #[test]
    fn lock_constants_and_internal_blank_key_are_bounded() {
        assert_eq!(LOCK_OUTPUT_COUNT, 1);
        assert_eq!(MAX_LOCK_SCENE_LAYERS, MAX_LOCK_SURFACES + 1);
        assert_eq!(output_slot_for_index(0), Some(0));
        assert_eq!(output_slot_for_index(1), None);
        let blank = SurfaceKey {
            connection: ConnectionId(0),
            surface: 0,
        };
        assert!(is_secure_blank_key(blank));
        assert!(!is_secure_blank_key(SurfaceKey {
            connection: ConnectionId(1),
            surface: 0,
        }));
        assert_eq!(SECURE_BLANK_COLOR[3], 0xFF);
    }
}
