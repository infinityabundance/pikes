//! Authority-owned layout generation and stable window identity helpers.
//!
//! `layout_generation` advances only at the explicit layout-intent transitions:
//! window identity map/unmap/destroy/remap (helpers here), accepted WM/layer
//! intent changes in `apply_scene_target` and locked-path layer/WM transitions,
//! and lock/security phase or lock-surface registration/destroy transitions in
//! `mod.rs`. Content snapshots, presentation, worker epochs/restart/recovery/
//! fallback, pointer/key state, journal writes and control reads never call
//! [`SessionState::bump_layout_generation`].
//!
//! Window ids are opaque monotonic `u64` values assigned on first map, kept
//! stable across unmap/remap while the protocol window lives, and retired on
//! toplevel/wl_surface destroy or disconnect. The monotonic counter is never
//! rewound or reused inside an authority session, which protects rollback and
//! explicit targets against Wayland object-id reuse.

use smithay::reexports::wayland_server::Client;

use super::*;

/// Resolve the accepted connection identity attached to a Wayland client.
pub(super) fn client_connection(client: &Client) -> ConnectionId {
    client
        .get_data::<PikesClientData>()
        .map(|data| data.connection)
        .unwrap_or(ConnectionId(0))
}

impl SessionState {
    pub(crate) fn bump_layout_generation(&mut self) {
        self.layout_generation = self.layout_generation.saturating_add(1);
        // Layout/security transitions invalidate pending presentation
        // confirmation boundedly and record an explicit superseded outcome.
        self.control_supersede_stale_presentations();
    }

    fn ensure_window_id(&mut self, key: SurfaceKey) -> u64 {
        if let Some((_, id)) = self.window_ids.iter().find(|(entry, _)| *entry == key) {
            return *id;
        }
        let id = self.next_window_id.max(1);
        self.next_window_id = id.saturating_add(1);
        self.window_ids.push((key, id));
        self.window_keys.push((id, key));
        self.bump_layout_generation();
        id
    }

    pub(crate) fn retire_window_id(&mut self, key: SurfaceKey) {
        let Some(index) = self.window_ids.iter().position(|(entry, _)| *entry == key) else {
            return;
        };
        let (_, id) = self.window_ids.swap_remove(index);
        if let Some(index) = self
            .window_keys
            .iter()
            .position(|(entry, stored)| *entry == id && *stored == key)
        {
            self.window_keys.swap_remove(index);
        }
        self.bump_layout_generation();
    }

    pub(crate) fn window_id_for(&self, key: SurfaceKey) -> Option<u64> {
        self.window_ids
            .iter()
            .find_map(|(entry, id)| (*entry == key).then_some(*id))
    }

    pub(crate) fn resolve_window_id(&self, id: u64) -> Option<SurfaceKey> {
        self.window_keys
            .iter()
            .find_map(|(entry, key)| (*entry == id).then_some(*key))
    }

    pub(crate) fn record_window_map(&mut self, key: SurfaceKey) {
        let existing = self.window_ids.iter().any(|(entry, _)| *entry == key);
        self.ensure_window_id(key);
        if existing {
            // Remap of an existing protocol window keeps its stable id but is
            // still a layout-intent change.
            self.bump_layout_generation();
        }
    }

    pub(crate) fn record_window_unmap(&mut self, _key: SurfaceKey, wm_handled: bool) {
        if !wm_handled {
            self.bump_layout_generation();
        }
    }
}
