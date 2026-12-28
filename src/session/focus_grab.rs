//! Bounded authority support for Hyprland's `hyprland_focus_grab_v1` (v1).
//!
//! Quickshell's `HyprlandFocusGrab` (used by `Ui/PopupCard.qml` and the dock
//! menu) registers its popup/anchor window surfaces in a focus grab, commits
//! the whitelist, and closes the popup when the compositor emits `cleared`.
//! The manager global is advertised at version 1 alongside the other authority
//! globals.
//!
//! Bounds: at most 16 managers globally and 4 per connection; at most 32 grabs
//! globally, 8 per connection and 4 per manager; at most 32 whitelisted
//! surfaces per grab (`MAX_LAYERS`). Manager `destroy` drops only the manager
//! object: existing grabs stay valid until their own destroy/clear/disconnect
//! (protocol). Disconnect drops all managers and grabs for the connection.
//! Over-capacity manager bind/grab creation and surface addition fail closed
//! with a protocol error and do not accumulate state.
//!
//! Semantics: only live `wl_surface` objects owned by the grab's connection and
//! tracked in `SessionState::surface_keys` enter the whitelist; wrong-client,
//! dead or untracked surfaces are ignored. `pending` starts as a copy of
//! `committed`, `add_surface` ignores duplicates, `remove_surface` edits only
//! `pending`, and `commit` applies `pending` to `committed`. An unlocked commit
//! from empty to non-empty activates the grab; another active grab is cleared
//! first (`cleared` emitted, whitelist cleared). A commit from non-empty to
//! empty while active deactivates and emits `cleared`; duplicate/stable commits
//! do not churn. Surface destruction/unmap removes the surface from pending and
//! committed (active empty -> deactivate + `cleared`, otherwise keyboard focus
//! moves to the remaining mapped whitelisted surface). Active grabs are cleared
//! when the session locks and cannot activate while locked.
//!
//! Input: while active, `InputState` routes keyboard focus to a mapped
//! whitelisted surface (existing keyboard focus if still whitelisted, else the
//! highest-stacking mapped whitelisted surface with committed-order ties) and
//! WM shortcuts are not consumed. A pointer button press whose current pointer
//! target is not whitelisted clears the grab, applies the focus delta, bumps
//! state and consumes the press before popup-grab dismissal/click-to-focus, so
//! the click dismisses the popup without activating underlying content. Pointer
//! motion never clears the grab.

mod generated {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]

    pub mod server {
        use wayland_server;
        use wayland_server::protocol::*;

        pub mod __interfaces {
            use wayland_server::backend as wayland_backend;
            use wayland_server::protocol::__interfaces::*;

            wayland_scanner::generate_interfaces!("protocols/hyprland/hyprland-focus-grab-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!("protocols/hyprland/hyprland-focus-grab-v1.xml");
    }
}

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use self::generated::server::hyprland_focus_grab_manager_v1::{self, HyprlandFocusGrabManagerV1};
use self::generated::server::hyprland_focus_grab_v1::{self, HyprlandFocusGrabV1};
use super::{PikesClientData, SessionLockPhase, SessionState};
use crate::core::{ConnectionId, SurfaceKey, MAX_LAYERS};

pub(super) const HYPRLAND_FOCUS_GRAB_MANAGER_VERSION: u32 = 1;
/// Bounded global/per-connection manager capacity.
pub(super) const MAX_HYPRLAND_FOCUS_GRAB_MANAGERS: usize = 16;
pub(super) const MAX_HYPRLAND_FOCUS_GRAB_MANAGERS_PER_CONNECTION: usize = 4;
/// Bounded grab capacity and per-grab surface whitelist.
const MAX_HYPRLAND_FOCUS_GRABS: usize = 32;
const MAX_HYPRLAND_FOCUS_GRABS_PER_CONNECTION: usize = 8;
const MAX_HYPRLAND_FOCUS_GRABS_PER_MANAGER: usize = 4;
const MAX_HYPRLAND_FOCUS_GRAB_SURFACES: usize = MAX_LAYERS;

#[derive(Default)]
pub(crate) struct FocusGrabState {
    managers: Vec<FocusGrabManagerRecord>,
    grabs: Vec<FocusGrabRecord>,
    active: Option<ObjectId>,
}

struct FocusGrabManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
}

struct FocusGrabRecord {
    id: ObjectId,
    resource: HyprlandFocusGrabV1,
    connection: ConnectionId,
    manager_id: Option<ObjectId>,
    pending: Vec<SurfaceKey>,
    committed: Vec<SurfaceKey>,
}

pub struct FocusGrabManagerData {
    connection: ConnectionId,
}

pub struct FocusGrabData {
    connection: ConnectionId,
}

impl FocusGrabState {
    pub(super) fn grab_count(&self) -> usize {
        self.grabs.len()
    }

    pub(super) fn is_active(&self) -> bool {
        self.active.is_some()
    }
}

impl SessionState {
    pub(super) fn focus_grab_locked(&self) -> bool {
        self.input.lock_active() || self.lock_phase != SessionLockPhase::Unlocked
    }

    fn focus_grab_manager_allowed(&self, connection: ConnectionId) -> bool {
        self.focus_grab.managers.len() < MAX_HYPRLAND_FOCUS_GRAB_MANAGERS
            && self
                .focus_grab
                .managers
                .iter()
                .filter(|manager| manager.connection == connection)
                .count()
                < MAX_HYPRLAND_FOCUS_GRAB_MANAGERS_PER_CONNECTION
    }

    fn focus_grab_capacity_allowed(&self, manager_id: &ObjectId, connection: ConnectionId) -> bool {
        self.focus_grab.grabs.len() < MAX_HYPRLAND_FOCUS_GRABS
            && self
                .focus_grab
                .grabs
                .iter()
                .filter(|grab| grab.connection == connection)
                .count()
                < MAX_HYPRLAND_FOCUS_GRABS_PER_CONNECTION
            && self
                .focus_grab
                .grabs
                .iter()
                .filter(|grab| {
                    grab.connection == connection && grab.manager_id.as_ref() == Some(manager_id)
                })
                .count()
                < MAX_HYPRLAND_FOCUS_GRABS_PER_MANAGER
    }

    fn focus_grab_manager_removed(&mut self, manager_id: &ObjectId, connection: ConnectionId) {
        self.focus_grab
            .managers
            .retain(|manager| manager.id != *manager_id || manager.connection != connection);
        for grab in &mut self.focus_grab.grabs {
            if grab.connection == connection && grab.manager_id.as_ref() == Some(manager_id) {
                grab.manager_id = None;
            }
        }
    }

    fn focus_grab_surface_key(
        &self,
        surface: &WlSurface,
        client: &Client,
        connection: ConnectionId,
    ) -> Option<SurfaceKey> {
        if !surface.is_alive()
            || !surface
                .client()
                .is_some_and(|owner| owner.id() == client.id())
        {
            return None;
        }
        let key = self.surface_keys.get(&surface.id()).copied()?;
        if key.connection != connection || !self.surfaces.contains_key(&key) {
            return None;
        }
        Some(key)
    }

    fn focus_grab_whitelist_for_active(&self) -> Option<Vec<SurfaceKey>> {
        let active_id = self.focus_grab.active.as_ref()?;
        self.focus_grab
            .grabs
            .iter()
            .find(|grab| grab.id == *active_id)
            .map(|grab| grab.committed.clone())
    }

    fn focus_grab_sync_input(&mut self) -> crate::core::input::InputDelta {
        let whitelist = self.focus_grab_whitelist_for_active();
        self.input.sync_focus_grab_whitelist(whitelist)
    }

    fn focus_grab_apply_sync(&mut self) {
        let delta = self.focus_grab_sync_input();
        self.apply_input_delta(delta);
    }

    fn focus_grab_emit_cleared_index(&mut self, index: usize) -> bool {
        let Some(grab) = self.focus_grab.grabs.get(index) else {
            return false;
        };
        if !grab.resource.is_alive() {
            return false;
        }
        let resource = grab.resource.clone();
        resource.cleared();
        true
    }

    fn focus_grab_clear_grab_whitelist(&mut self, grab_id: &ObjectId) -> bool {
        let Some(index) = self
            .focus_grab
            .grabs
            .iter()
            .position(|grab| grab.id == *grab_id)
        else {
            return false;
        };
        {
            let grab = &mut self.focus_grab.grabs[index];
            grab.pending.clear();
            grab.committed.clear();
        }
        self.focus_grab_emit_cleared_index(index)
    }

    /// Clear the active focus grab (emit `cleared`, clear its whitelist and
    /// deactivate), returning whether an active grab was deactivated and the
    /// keyboard focus delta for the caller to apply. No state-generation bump.
    fn clear_active_focus_grab_delta(&mut self) -> (bool, crate::core::input::InputDelta) {
        let Some(active_id) = self.focus_grab.active.take() else {
            return (false, crate::core::input::InputDelta::default());
        };
        let _ = self.focus_grab_clear_grab_whitelist(&active_id);
        let delta = self.focus_grab_sync_input();
        (true, delta)
    }

    /// Clear the active focus grab (outside pointer press, lock, supersede).
    /// Emits `cleared` only to the active grab's surviving resource.
    pub(super) fn clear_active_focus_grab(&mut self) -> bool {
        let (was_active, delta) = self.clear_active_focus_grab_delta();
        if was_active {
            self.apply_input_delta(delta);
            self.bump_state_generation();
        }
        was_active
    }

    /// Clear the active focus grab for a target-bound input path, applying the
    /// focus delta with event counting limited to `target` when provided.
    pub(super) fn clear_active_focus_grab_for(
        &mut self,
        target: Option<ConnectionId>,
    ) -> (bool, u64) {
        let (was_active, delta) = self.clear_active_focus_grab_delta();
        if !was_active {
            return (false, 0);
        }
        let count = self.apply_input_delta_for(delta, target);
        self.bump_state_generation();
        (true, count)
    }

    fn focus_grab_commit_grab(&mut self, grab_id: &ObjectId, connection: ConnectionId) {
        let Some(index) = self
            .focus_grab
            .grabs
            .iter()
            .position(|grab| grab.id == *grab_id && grab.connection == connection)
        else {
            return;
        };
        let old_committed = self.focus_grab.grabs[index].committed.clone();
        let new_committed = self.focus_grab.grabs[index].pending.clone();
        self.focus_grab.grabs[index].committed = new_committed.clone();
        let old_empty = old_committed.is_empty();
        let new_empty = new_committed.is_empty();
        let is_active = self.focus_grab.active.as_ref() == Some(grab_id);
        if old_empty && !new_empty {
            if self.focus_grab_locked() {
                if old_committed != new_committed {
                    self.bump_state_generation();
                }
                return;
            }
            if let Some(active_id) = self.focus_grab.active.clone() {
                if active_id != *grab_id {
                    let _ = self.focus_grab_clear_grab_whitelist(&active_id);
                }
            }
            self.focus_grab.active = Some(grab_id.clone());
            self.focus_grab_apply_sync();
            self.bump_state_generation();
            return;
        }
        if !old_empty && new_empty {
            if is_active {
                self.focus_grab.active = None;
                self.focus_grab.grabs[index].pending.clear();
                self.focus_grab_emit_cleared_index(index);
                self.focus_grab_apply_sync();
                self.bump_state_generation();
            } else if old_committed != new_committed {
                self.bump_state_generation();
            }
            return;
        }
        if is_active {
            if old_committed != new_committed {
                self.focus_grab_apply_sync();
                self.bump_state_generation();
            }
        } else if old_committed != new_committed {
            self.bump_state_generation();
        }
    }

    /// Remove one surface from every grab's pending and committed whitelists
    /// (surface destroyed or unmapped). An active grab whose committed list
    /// becomes empty is deactivated and receives `cleared`; otherwise keyboard
    /// focus follows the remaining mapped whitelisted surfaces.
    pub(super) fn forget_focus_grab_surface(&mut self, key: SurfaceKey) {
        let mut any_changed = false;
        for grab in &mut self.focus_grab.grabs {
            let pending_before = grab.pending.len();
            let committed_before = grab.committed.len();
            grab.pending.retain(|surface| *surface != key);
            grab.committed.retain(|surface| *surface != key);
            if grab.pending.len() != pending_before || grab.committed.len() != committed_before {
                any_changed = true;
            }
        }
        if !any_changed {
            return;
        }
        if let Some(active_id) = self.focus_grab.active.clone() {
            let active_empty = self
                .focus_grab
                .grabs
                .iter()
                .find(|grab| grab.id == active_id)
                .is_none_or(|grab| grab.committed.is_empty());
            if active_empty {
                self.focus_grab.active = None;
                if let Some(index) = self
                    .focus_grab
                    .grabs
                    .iter()
                    .position(|grab| grab.id == active_id)
                {
                    self.focus_grab.grabs[index].pending.clear();
                    self.focus_grab_emit_cleared_index(index);
                }
                self.focus_grab_apply_sync();
            } else {
                self.focus_grab_apply_sync();
            }
        }
        self.bump_state_generation();
    }

    fn focus_grab_removed(&mut self, grab_id: &ObjectId, connection: ConnectionId) {
        let Some(index) = self
            .focus_grab
            .grabs
            .iter()
            .position(|grab| grab.id == *grab_id && grab.connection == connection)
        else {
            return;
        };
        let was_active = self.focus_grab.active.as_ref() == Some(grab_id);
        self.focus_grab.grabs.remove(index);
        if was_active {
            self.focus_grab.active = None;
            self.focus_grab_apply_sync();
            self.bump_state_generation();
        }
    }

    pub(super) fn forget_focus_grab_connection(&mut self, connection: ConnectionId) {
        let active_owned = self.focus_grab.active.as_ref().is_some_and(|active_id| {
            self.focus_grab
                .grabs
                .iter()
                .any(|grab| grab.id == *active_id && grab.connection == connection)
        });
        self.focus_grab
            .managers
            .retain(|manager| manager.connection != connection);
        self.focus_grab
            .grabs
            .retain(|grab| grab.connection != connection);
        let active_dangling = self.focus_grab.active.as_ref().is_some_and(|active_id| {
            !self
                .focus_grab
                .grabs
                .iter()
                .any(|grab| grab.id == *active_id)
        });
        if active_owned || active_dangling {
            self.focus_grab.active = None;
            self.focus_grab_apply_sync();
            self.bump_state_generation();
        }
    }

    /// Cheap per-iteration sync/prune before flush: early-returns when no grabs
    /// exist; otherwise drops dead/untracked surfaces that escaped direct
    /// destruction/unmap hooks and keeps the active whitelist and input state
    /// coherent. No extra thread or timer.
    pub(super) fn sync_focus_grab_state(&mut self) {
        if self.focus_grab.grabs.is_empty() && self.focus_grab.active.is_none() {
            return;
        }
        let mut dead: Vec<SurfaceKey> = Vec::new();
        for grab in &self.focus_grab.grabs {
            for surface in grab.pending.iter().chain(grab.committed.iter()) {
                if dead.contains(surface) {
                    continue;
                }
                if !self
                    .surfaces
                    .get(surface)
                    .is_some_and(|live| live.is_alive())
                {
                    dead.push(*surface);
                }
            }
        }
        for surface in dead {
            self.forget_focus_grab_surface(surface);
        }
        if let Some(active_id) = self.focus_grab.active.clone() {
            if !self
                .focus_grab
                .grabs
                .iter()
                .any(|grab| grab.id == active_id)
            {
                self.focus_grab.active = None;
                self.focus_grab_apply_sync();
                self.bump_state_generation();
            }
        }
    }
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, HyprlandFocusGrabManagerV1, ()>(
        HYPRLAND_FOCUS_GRAB_MANAGER_VERSION,
        (),
    );
}

fn client_connection(client: &Client) -> ConnectionId {
    client
        .get_data::<PikesClientData>()
        .map(|data| data.connection)
        .unwrap_or(ConnectionId(0))
}

impl GlobalDispatch<HyprlandFocusGrabManagerV1, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<HyprlandFocusGrabManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client_connection(client);
        let manager = data_init.init(resource, FocusGrabManagerData { connection });
        if !manager.is_alive() {
            return;
        }
        if !state.focus_grab_manager_allowed(connection) {
            manager.post_error(0u32, "hyprland focus grab manager capacity exceeded");
            return;
        }
        state.focus_grab.managers.push(FocusGrabManagerRecord {
            id: manager.id(),
            connection,
        });
    }
}

impl Dispatch<HyprlandFocusGrabManagerV1, FocusGrabManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        manager: &HyprlandFocusGrabManagerV1,
        request: hyprland_focus_grab_manager_v1::Request,
        data: &FocusGrabManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            hyprland_focus_grab_manager_v1::Request::CreateGrab { grab } => {
                if !state.focus_grab_capacity_allowed(&manager.id(), data.connection) {
                    let _ = data_init.init(
                        grab,
                        FocusGrabData {
                            connection: data.connection,
                        },
                    );
                    manager.post_error(0u32, "hyprland focus grab capacity exceeded");
                    return;
                }
                let resource = data_init.init(
                    grab,
                    FocusGrabData {
                        connection: data.connection,
                    },
                );
                if !resource.is_alive() {
                    return;
                }
                state.focus_grab.grabs.push(FocusGrabRecord {
                    id: resource.id(),
                    resource,
                    connection: data.connection,
                    manager_id: Some(manager.id()),
                    pending: Vec::new(),
                    committed: Vec::new(),
                });
            }
            hyprland_focus_grab_manager_v1::Request::Destroy => {
                state.focus_grab_manager_removed(&manager.id(), data.connection);
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &HyprlandFocusGrabManagerV1,
        data: &FocusGrabManagerData,
    ) {
        state.focus_grab_manager_removed(&resource.id(), data.connection);
    }
}

impl Dispatch<HyprlandFocusGrabV1, FocusGrabData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        client: &Client,
        grab: &HyprlandFocusGrabV1,
        request: hyprland_focus_grab_v1::Request,
        data: &FocusGrabData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            hyprland_focus_grab_v1::Request::AddSurface { surface } => {
                let Some(key) = state.focus_grab_surface_key(&surface, client, data.connection)
                else {
                    return;
                };
                let Some(index) = state.focus_grab.grabs.iter().position(|record| {
                    record.id == grab.id() && record.connection == data.connection
                }) else {
                    return;
                };
                if state.focus_grab.grabs[index].pending.contains(&key) {
                    return;
                }
                if state.focus_grab.grabs[index].pending.len() >= MAX_HYPRLAND_FOCUS_GRAB_SURFACES {
                    let resource = state.focus_grab.grabs[index].resource.clone();
                    if resource.is_alive() {
                        resource.post_error(0u32, "hyprland focus grab surface capacity exceeded");
                    }
                    return;
                }
                state.focus_grab.grabs[index].pending.push(key);
            }
            hyprland_focus_grab_v1::Request::RemoveSurface { surface } => {
                let Some(key) = state.focus_grab_surface_key(&surface, client, data.connection)
                else {
                    return;
                };
                if let Some(record) =
                    state.focus_grab.grabs.iter_mut().find(|record| {
                        record.id == grab.id() && record.connection == data.connection
                    })
                {
                    record.pending.retain(|candidate| *candidate != key);
                }
            }
            hyprland_focus_grab_v1::Request::Commit => {
                state.focus_grab_commit_grab(&grab.id(), data.connection);
            }
            hyprland_focus_grab_v1::Request::Destroy => {
                state.focus_grab_removed(&grab.id(), data.connection);
            }
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &HyprlandFocusGrabV1,
        data: &FocusGrabData,
    ) {
        state.focus_grab_removed(&resource.id(), data.connection);
    }
}
