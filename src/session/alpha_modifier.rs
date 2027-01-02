//! Bounded authority support for `wp_alpha_modifier_v1` (v1, staging
//! alpha-modifier protocol).
//!
//! The manager global is advertised at version 1. `get_surface` validates that
//! the `wl_surface` is live, owned by the requesting connection and tracked by
//! the authority (`client_surface_key`). A live surface may hold at most one
//! live `wp_alpha_modifier_surface_v1`: a second creation posts the
//! protocol-defined `already_constructed` (0) error on the *manager* resource,
//! leaves the existing object attached and makes the new object inert. The
//! protocol defines no error for a dead, foreign or untracked surface, so such
//! a creation leaves the new object inert without a protocol error.
//!
//! Semantics:
//! - The default multiplier is `UINT32_MAX` (opaque). `set_multiplier` stores
//!   the pending factor (`factor / UINT32_MAX`); it becomes the committed
//!   factor at the associated surface's next `wl_surface.commit` (applied at
//!   the authority's single client surface commit point next to the sibling
//!   surface-hint commit hook, independent of surface role).
//! - `destroy` removes the association and is equivalent to
//!   `set_multiplier(UINT32_MAX)` with the same double-buffered semantics:
//!   pending becomes opaque and applies at the next commit, so a still-visible
//!   surface keeps its committed multiplier until that commit. A new object
//!   may then be created for the surface.
//! - Manager `destroy` is a valid no-op: existing per-surface objects remain
//!   valid and rebinding works.
//! - Destroying the associated `wl_surface` releases the live association and
//!   committed value; any later non-destroy request on the still-live object
//!   posts the protocol-defined `no_surface` (0) error on that object resource
//!   while its tombstone stays until the object is destroyed. `destroy` is
//!   silent cleanup. Client disconnect and resource teardown silently drop
//!   records; other connections are unaffected.
//! - Bounds: at most `MAX_SURFACE_OBJECT_RECORDS` (32) records session-wide and
//!   `MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION` (8) per connection (including pending
//!   destroy-revert and destroyed-surface tombstone records, which stay bounded
//!   by the live client objects that own them). An over-limit creation leaves
//!   the new object inert.
//!
//! Visible effect and honest limitations:
//! - The committed multiplier multiplies the existing `Layer.opacity`
//!   thousandths value (window-rule opacity, layer-shell opacity or the default
//!   `1000`) through `scale_opacity`: `(base * factor + UINT32_MAX/2) /
//!   UINT32_MAX` clamped to `0..=1000` (deterministic round-half-up). This
//!   quantises the multiplier to 1/1000, finer than 8-bit per-pixel alpha but
//!   coarser than the protocol's 32-bit factor. `0` is fully transparent and
//!   `UINT32_MAX` reproduces the unchanged base opacity exactly.
//! - No renderer or IPC schema change is made: the software/GL renderers
//!   already blend `Layer.opacity` for both XRGB (`copy_xrgb_row_masked`,
//!   alpha treated as one) and premultiplied ARGB layers, so an XRGB surface
//!   honours the multiplier as an alpha-of-one factor.
//! - State-only commits (`set_multiplier` plus `wl_surface.commit` without a
//!   new buffer) update the presented scene for an already-mapped visible
//!   surface by rebuilding the visible layers from the retained snapshot
//!   through the existing atomic scene/WM transaction path (no new snapshot or
//!   full-frame copy). Frame callbacks on such commits complete immediately,
//!   matching the existing bufferless state-only commit rule. Hidden/unmapped
//!   surfaces store the committed factor for their next visible presentation.
//! - Lock surfaces receive the multiplier on their next buffer commit (their
//!   existing protocol rejects bufferless commits), and hidden-workspace WM
//!   windows receive it when next presented. State is authority-owned and
//!   survives presentation-worker replacement.

use smithay::reexports::wayland_server::{DataInit, Dispatch, GlobalDispatch, New, Resource};
use wayland_protocols::wp::alpha_modifier::v1::server::wp_alpha_modifier_surface_v1::{
    self, WpAlphaModifierSurfaceV1,
};
use wayland_protocols::wp::alpha_modifier::v1::server::wp_alpha_modifier_v1::{
    self, WpAlphaModifierV1,
};

use super::*;

pub(super) const ALPHA_MODIFIER_VERSION: u32 = 1;
pub(super) const DEFAULT_ALPHA_FACTOR: u32 = u32::MAX;

pub(crate) struct AlphaModifierState {
    pub(super) records: SurfaceObjectTable<u32>,
}

impl Default for AlphaModifierState {
    fn default() -> Self {
        Self {
            records: SurfaceObjectTable::new(DEFAULT_ALPHA_FACTOR),
        }
    }
}

/// Combine a base layer opacity in thousandths with an alpha multiplier
/// (`factor / u32::MAX`) using deterministic round-half-up integer arithmetic,
/// clamped to `0..=MAX_WINDOW_OPACITY_MILLI`.
pub(super) fn scale_opacity(base: u16, factor: u32) -> u16 {
    let max = u64::from(u32::MAX);
    let base = u64::from(base.min(MAX_WINDOW_OPACITY_MILLI));
    let value = (base * u64::from(factor) + max / 2) / max;
    (value as u16).min(MAX_WINDOW_OPACITY_MILLI)
}

impl AlphaModifierState {
    pub(super) fn apply_commit(&mut self, surface: SurfaceKey) -> bool {
        let Some(index) = self.records.live_index(surface) else {
            return false;
        };
        let entry = &mut self.records.entries[index];
        let changed = entry.committed != entry.pending;
        entry.committed = entry.pending;
        self.records.trim(index);
        changed
    }
}

authority_global!(WpAlphaModifierV1, ALPHA_MODIFIER_VERSION);
connection_global_dispatch!(WpAlphaModifierV1);

dispatch_request!(
    WpAlphaModifierV1,
    wp_alpha_modifier_v1::Request,
    super::ConnectionData,
    |state, client, manager, request, data, _dh, data_init| {
        let wp_alpha_modifier_v1::Request::GetSurface { id, surface } = request else {
            return;
        };
        let object = init_connection_data!(data_init, id, data.connection);
        if !object.is_alive() {
            return;
        }
        let Some(key) = state.client_surface_key(&surface, client, data.connection) else {
            return;
        };
        if state
            .alpha_modifier
            .records
            .attach(data.connection, key, object.id())
            == SurfaceAttach::Duplicate
            && manager.is_alive()
        {
            manager.post_error(
                wp_alpha_modifier_v1::Error::AlreadyConstructed,
                "wl_surface already has an alpha modifier object",
            );
        }
    }
);

dispatch_request_destroyed!(
    WpAlphaModifierSurfaceV1,
    wp_alpha_modifier_surface_v1::Request,
    super::ConnectionData,
    |state, _client, object, request, data, _dh, _data_init| {
        let action = match request {
            wp_alpha_modifier_surface_v1::Request::SetMultiplier { factor } => Some(Some(factor)),
            wp_alpha_modifier_surface_v1::Request::Destroy => Some(None),
            _ => None,
        };
        let Some(action) = action else {
            return;
        };
        let dead = match state
            .alpha_modifier
            .records
            .locate(data.connection, &object.id())
        {
            SurfaceLookup::Live(index) => {
                match action {
                    Some(factor) => state.alpha_modifier.records.entries[index].pending = factor,
                    None => state.alpha_modifier.records.detach(index),
                }
                false
            }
            SurfaceLookup::DeadSurface => action.is_some(),
            SurfaceLookup::Missing => false,
        };
        if dead && object.is_alive() {
            object.post_error(
                wp_alpha_modifier_surface_v1::Error::NoSurface,
                "wl_surface was destroyed",
            );
        }
    },
    |state, _client_id, object, data| {
        state
            .alpha_modifier
            .records
            .forget_object(data.connection, &object.id());
    }
);

impl SessionState {
    pub(super) fn alpha_layer_opacity(&self, key: SurfaceKey, base: u16) -> u16 {
        scale_opacity(base, self.alpha_modifier.records.committed(key))
    }

    /// Re-present an already-mapped surface after a state-only alpha multiplier
    /// or viewport commit, reusing its retained snapshot and the existing
    /// atomic scene/WM transaction path. Returns false when the surface is not
    /// mapped into the retained scene (the state applies at its next
    /// presentation).
    pub(super) fn alpha_state_present(&mut self, key: SurfaceKey) -> bool {
        if (self.core.lock_active && self.lock_phase != SessionLockPhase::Unlocked)
            || !self.core.scene.contains_key(&key)
            || (self.config.wm_enabled && !self.wm.contains(key))
        {
            return false;
        }
        if self.config.wm_enabled && self.pending_target.is_some() {
            let _ = self.wm_retry_pending();
            if self.pending_target.is_some() {
                return true;
            }
        }
        let visible = self.visible_layers_for(&self.wm, &self.layer_stack, &[], &BTreeSet::new());
        let before_generation = self.core.scene_generation;
        let before_coalesced = self.core.scene_coalesced;
        match self.core.reduce(Event::WmTransaction {
            commits: Vec::new(),
            remove: Vec::new(),
            visible,
            callback_pending: false,
        }) {
            Ok(effects) => {
                if self.config.wm_enabled {
                    self.wm_tx_accepted = self.wm_tx_accepted.saturating_add(1);
                }
                self.wm_note_scene_accepted(before_generation, before_coalesced, true);
                self.apply_effects(effects, 0);
            }
            Err(err) => self.set_last_error(format!("alpha state commit rejected: {err:?}")),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::protocol::{
        MAX_SURFACE_OBJECT_RECORDS, MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION,
    };
    use super::*;
    use smithay::reexports::wayland_server::backend::ObjectId;

    #[test]
    fn opacity_formula_default_zero_mid_and_rounding() {
        assert_eq!(scale_opacity(1000, u32::MAX), 1000);
        assert_eq!(scale_opacity(985, u32::MAX), 985);
        assert_eq!(scale_opacity(1000, 0), 0);
        assert_eq!(scale_opacity(0, u32::MAX), 0);
        assert_eq!(scale_opacity(1000, 0x8000_0000), 500);
        assert_eq!(scale_opacity(960, 0x8000_0000), 480);
        assert_eq!(scale_opacity(1000, u32::MAX - 1), 1000);
        assert_eq!(scale_opacity(1000, 1), 0);
        assert_eq!(scale_opacity(1500, u32::MAX), 1000);
    }

    #[test]
    fn state_double_buffers_destroy_reverts_and_cleans_up() {
        let surface = SurfaceKey {
            connection: ConnectionId(1),
            surface: 1,
        };
        let object = ObjectId::null();
        let mut state = AlphaModifierState::default();
        assert_eq!(state.records.committed(surface), u32::MAX);
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, object.clone()),
            SurfaceAttach::Attached
        );
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, ObjectId::null()),
            SurfaceAttach::Duplicate
        );
        assert_eq!(state.records.entries.len(), 1);
        assert_eq!(state.records.entries[0].object.as_ref(), Some(&object));
        // set_multiplier is pending until the surface commit.
        state.records.entries[0].pending = 0x8000_0000;
        assert_eq!(state.records.committed(surface), u32::MAX);
        assert!(state.apply_commit(surface));
        assert_eq!(state.records.committed(surface), 0x8000_0000);
        // destroy is a double-buffered revert to opaque applied on next commit.
        state.records.detach(0);
        assert_eq!(state.records.committed(surface), 0x8000_0000);
        assert!(state.apply_commit(surface));
        assert_eq!(state.records.committed(surface), u32::MAX);
        assert!(state.records.entries.is_empty());
        // Recreation after destroy works and the fresh record starts opaque.
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, object.clone()),
            SurfaceAttach::Attached
        );
        state.records.entries[0].pending = 0;
        assert!(state.apply_commit(surface));
        assert_eq!(state.records.committed(surface), 0);
        // Surface destruction makes later requests error and drops the value.
        state.records.forget_surface(surface);
        assert_eq!(state.records.committed(surface), u32::MAX);
        assert_eq!(
            state.records.locate(ConnectionId(1), &object),
            SurfaceLookup::DeadSurface
        );
        assert_eq!(state.records.entries.len(), 1);
        state.records.forget_object(ConnectionId(1), &object);
        assert!(state.records.entries.is_empty());
        // Disconnect cleanup drops only that connection's records.
        let other = SurfaceKey {
            connection: ConnectionId(2),
            surface: 2,
        };
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), surface, object.clone()),
            SurfaceAttach::Attached
        );
        assert_eq!(
            state
                .records
                .attach(ConnectionId(2), other, ObjectId::null()),
            SurfaceAttach::Attached
        );
        state.records.forget_connection(ConnectionId(1));
        assert_eq!(state.records.entries.len(), 1);
        assert_eq!(state.records.committed(other), u32::MAX);
    }

    #[test]
    fn state_bounds_are_per_connection_and_session_wide() {
        let mut state = AlphaModifierState::default();
        for surface in 0..MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION {
            let key = SurfaceKey {
                connection: ConnectionId(1),
                surface: surface as u64,
            };
            assert_eq!(
                state.records.attach(ConnectionId(1), key, ObjectId::null()),
                SurfaceAttach::Attached
            );
        }
        let over = SurfaceKey {
            connection: ConnectionId(1),
            surface: 99,
        };
        assert_eq!(
            state
                .records
                .attach(ConnectionId(1), over, ObjectId::null()),
            SurfaceAttach::Inert
        );
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION
        );
        for connection in 2..=4u64 {
            for surface in 0..MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION {
                let key = SurfaceKey {
                    connection: ConnectionId(connection),
                    surface: surface as u64,
                };
                assert_eq!(
                    state
                        .records
                        .attach(ConnectionId(connection), key, ObjectId::null()),
                    SurfaceAttach::Attached
                );
            }
        }
        assert_eq!(state.records.entries.len(), MAX_SURFACE_OBJECT_RECORDS);
        let fifth = SurfaceKey {
            connection: ConnectionId(5),
            surface: 1,
        };
        assert_eq!(
            state
                .records
                .attach(ConnectionId(5), fifth, ObjectId::null()),
            SurfaceAttach::Inert
        );
        assert_eq!(state.records.entries.len(), MAX_SURFACE_OBJECT_RECORDS);
        state.records.forget_connection(ConnectionId(1));
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS - MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION
        );
        assert_eq!(
            state
                .records
                .attach(ConnectionId(5), fifth, ObjectId::null()),
            SurfaceAttach::Attached
        );
        assert_eq!(
            state.records.entries.len(),
            MAX_SURFACE_OBJECT_RECORDS - MAX_SURFACE_OBJECT_RECORDS_PER_CONNECTION + 1
        );
    }
}
