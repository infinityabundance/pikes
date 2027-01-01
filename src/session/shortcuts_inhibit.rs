//! Bounded authority support for `zwp_keyboard_shortcuts_inhibit_manager_v1`
//! (v1, unstable keyboard-shortcuts-inhibit protocol).
//!
//! The manager global is advertised at version 1 alongside the other authority
//! globals for the session's single synthetic `wl_seat`. `inhibit_shortcuts`
//! binds a live same-connection `wl_surface` to that seat: while the inhibitor
//! is active, the authority skips its own WM shortcut handling (configured
//! adapter bindings and the built-in Alt defaults) for key presses so the
//! focused client receives the keys normally reserved by the compositor.
//!
//! Matching rule: an inhibitor targets a surface and matches keyboard focus
//! when the focused surface is the inhibitor surface itself or its hierarchy
//! root matches the inhibitor surface's hierarchy root (`hierarchy.root_of`),
//! so a popup or subsurface of the inhibited toplevel/layer stays inhibited.
//! While the session is locked, or any lock phase is not `Unlocked`, no
//! inhibitor matches: lock state takes precedence and locked-session shortcut
//! handling is never weakened.
//!
//! Events: `active` is sent when the inhibitor first matches focus (including
//! immediately at `inhibit_shortcuts` time if the surface already has keyboard
//! focus) and again whenever focus returns. When focus moves away the
//! inhibitor becomes inactive silently; per the protocol XML no `inactive`
//! event is emitted for focus loss, surface unmap or surface destruction.
//! Pikes implements no force-release shortcut or user reactivation mechanism,
//! so `inactive` is never emitted and an active inhibitor stays active for its
//! matching focus. Destroying the inhibitor, unmapping/destroying its surface
//! or disconnecting the client removes the record with no event and restores
//! normal shortcut handling.
//!
//! Bounds: at most `MAX_SHORTCUTS_INHIBITORS` (32) live inhibitors per session
//! and 8 per connection. A request beyond capacity leaves the newly created
//! inhibitor object inert (its `destroy` still works) instead of accumulating
//! state. The session exposes a single synthetic seat, so a duplicate
//! inhibitor for the same surface raises the protocol-defined
//! `already_inhibited` error (0) on the manager and leaves the existing
//! inhibitor registered. A dead, foreign or untracked surface, or a `wl_seat`
//! that is not this session's seat bound on the requesting connection, leaves
//! the inhibitor inert: the protocol defines no seat-mismatch error code, so no
//! misleading protocol error is posted.
//! Manager destroy is a valid no-op: manager objects hold no authority state
//! and existing inhibitors remain valid until their own destroy/disconnect.
//! Inhibitor state is authority-owned and survives presentation-worker
//! replacement.

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibit_manager_v1::{
    self, ZwpKeyboardShortcutsInhibitManagerV1,
};
use wayland_protocols::wp::keyboard_shortcuts_inhibit::zv1::server::zwp_keyboard_shortcuts_inhibitor_v1::{
    self, ZwpKeyboardShortcutsInhibitorV1,
};

use super::window_identity::client_connection;
use super::{SessionLockPhase, SessionState};
use crate::core::{ConnectionId, SurfaceKey};

pub(super) const KEYBOARD_SHORTCUTS_INHIBIT_MANAGER_VERSION: u32 = 1;
const MAX_SHORTCUTS_INHIBITORS: usize = 32;
const MAX_SHORTCUTS_INHIBITORS_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct ShortcutsInhibitState {
    inhibitors: Vec<InhibitorRecord>,
}

struct InhibitorRecord {
    resource: ZwpKeyboardShortcutsInhibitorV1,
    connection: ConnectionId,
    surface: SurfaceKey,
    active: bool,
}

impl ShortcutsInhibitState {
    pub(super) fn inhibitor_count(&self) -> usize {
        self.inhibitors.len()
    }

    pub(super) fn active_count(&self) -> usize {
        self.inhibitors
            .iter()
            .filter(|record| record.active)
            .count()
    }
}

pub struct ShortcutsInhibitManagerData {
    connection: ConnectionId,
}

pub struct ShortcutsInhibitorData {
    connection: ConnectionId,
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ZwpKeyboardShortcutsInhibitManagerV1, ()>(
        KEYBOARD_SHORTCUTS_INHIBIT_MANAGER_VERSION,
        (),
    );
}

impl SessionState {
    fn shortcuts_surface_valid(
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

    fn shortcuts_seat_valid(&self, seat: &WlSeat, connection: ConnectionId) -> bool {
        seat.is_alive()
            && self
                .seat_bindings
                .iter()
                .any(|(id, owner, _)| *id == seat.id() && *owner == connection)
    }

    fn shortcuts_inhibitor_matches_focus(
        &self,
        inhibitor_surface: SurfaceKey,
        focus: SurfaceKey,
    ) -> bool {
        if focus == inhibitor_surface {
            return true;
        }
        let root = self
            .hierarchy
            .root_of(inhibitor_surface)
            .unwrap_or(inhibitor_surface);
        self.hierarchy.root_of(focus) == Some(root)
    }

    /// True when an active inhibitor matches the current keyboard focus and
    /// shortcuts must not be consumed by the compositor. Lock state always
    /// takes precedence.
    pub(super) fn shortcuts_inhibited_for_focus(&self) -> bool {
        if self.shortcuts_inhibit.inhibitors.is_empty()
            || self.input.lock_active()
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked
        {
            return false;
        }
        let Some(focus) = self.input.keyboard_focus() else {
            return false;
        };
        self.shortcuts_inhibit.inhibitors.iter().any(|record| {
            record.active && self.shortcuts_inhibitor_matches_focus(record.surface, focus)
        })
    }

    pub(super) fn forget_shortcuts_inhibit_surface(&mut self, surface: SurfaceKey) {
        if self.shortcuts_inhibit.inhibitors.is_empty() {
            return;
        }
        self.shortcuts_inhibit
            .inhibitors
            .retain(|record| record.surface != surface);
    }

    pub(super) fn forget_shortcuts_inhibit_connection(&mut self, connection: ConnectionId) {
        if self.shortcuts_inhibit.inhibitors.is_empty() {
            return;
        }
        self.shortcuts_inhibit
            .inhibitors
            .retain(|record| record.connection != connection);
    }

    fn shortcuts_inhibitor_removed(&mut self, inhibitor_id: &ObjectId, connection: ConnectionId) {
        self.shortcuts_inhibit.inhibitors.retain(|record| {
            !(record.connection == connection && record.resource.id() == *inhibitor_id)
        });
    }

    /// Reconcile inhibitor activation with the current keyboard focus and prune
    /// dead/untracked surfaces. Cheap no-op when no inhibitor exists. Focus
    /// loss deactivates silently (the protocol emits no `inactive` event in
    /// this case); focus gain sends `active` exactly once.
    pub(super) fn sync_shortcuts_inhibitors(&mut self) {
        if self.shortcuts_inhibit.inhibitors.is_empty() {
            return;
        }
        let dead: Vec<SurfaceKey> = self
            .shortcuts_inhibit
            .inhibitors
            .iter()
            .filter(|record| {
                !self
                    .surfaces
                    .get(&record.surface)
                    .is_some_and(|surface| surface.is_alive())
            })
            .map(|record| record.surface)
            .collect();
        for surface in dead {
            self.forget_shortcuts_inhibit_surface(surface);
        }
        let locked = self.input.lock_active()
            || self.core.lock_active()
            || self.lock_phase != SessionLockPhase::Unlocked;
        let focus = if locked {
            None
        } else {
            self.input.keyboard_focus()
        };
        for index in 0..self.shortcuts_inhibit.inhibitors.len() {
            let matches = {
                let record = &self.shortcuts_inhibit.inhibitors[index];
                focus.is_some_and(|focus| {
                    self.shortcuts_inhibitor_matches_focus(record.surface, focus)
                })
            };
            let record = &mut self.shortcuts_inhibit.inhibitors[index];
            if matches && !record.active {
                record.active = true;
                let resource = record.resource.clone();
                if resource.is_alive() {
                    resource.active();
                }
            } else if !matches {
                record.active = false;
            }
        }
        if self.shortcuts_inhibited_for_focus() {
            // A repeat started for a binding before the inhibitor became
            // active must not keep replaying the compositor action.
            self.adapter.clear_repeat();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shortcuts_inhibit_request(
        &mut self,
        client: &Client,
        manager: &ZwpKeyboardShortcutsInhibitManagerV1,
        id: New<ZwpKeyboardShortcutsInhibitorV1>,
        surface: &WlSurface,
        seat: &WlSeat,
        connection: ConnectionId,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let inhibitor = data_init.init(id, ShortcutsInhibitorData { connection });
        if !inhibitor.is_alive() {
            return;
        }
        let Some(surface_key) = self.shortcuts_surface_valid(surface, client, connection) else {
            return;
        };
        if !self.shortcuts_seat_valid(seat, connection) {
            return;
        }
        if self
            .shortcuts_inhibit
            .inhibitors
            .iter()
            .any(|record| record.connection == connection && record.surface == surface_key)
        {
            manager.post_error(
                zwp_keyboard_shortcuts_inhibit_manager_v1::Error::AlreadyInhibited,
                "keyboard shortcuts already inhibited for this surface",
            );
            return;
        }
        let total = self.shortcuts_inhibit.inhibitors.len();
        let per_connection = self
            .shortcuts_inhibit
            .inhibitors
            .iter()
            .filter(|record| record.connection == connection)
            .count();
        if total >= MAX_SHORTCUTS_INHIBITORS
            || per_connection >= MAX_SHORTCUTS_INHIBITORS_PER_CONNECTION
        {
            return;
        }
        self.shortcuts_inhibit.inhibitors.push(InhibitorRecord {
            resource: inhibitor,
            connection,
            surface: surface_key,
            active: false,
        });
        self.sync_shortcuts_inhibitors();
    }
}

impl GlobalDispatch<ZwpKeyboardShortcutsInhibitManagerV1, (), SessionState> for SessionState {
    fn bind(
        _state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<ZwpKeyboardShortcutsInhibitManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        data_init.init(
            resource,
            ShortcutsInhibitManagerData {
                connection: client_connection(client),
            },
        );
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitManagerV1, ShortcutsInhibitManagerData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        client: &Client,
        manager: &ZwpKeyboardShortcutsInhibitManagerV1,
        request: zwp_keyboard_shortcuts_inhibit_manager_v1::Request,
        data: &ShortcutsInhibitManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_keyboard_shortcuts_inhibit_manager_v1::Request::Destroy => {}
            zwp_keyboard_shortcuts_inhibit_manager_v1::Request::InhibitShortcuts {
                id,
                surface,
                seat,
            } => {
                state.shortcuts_inhibit_request(
                    client,
                    manager,
                    id,
                    &surface,
                    &seat,
                    data.connection,
                    data_init,
                );
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpKeyboardShortcutsInhibitorV1, ShortcutsInhibitorData, SessionState>
    for SessionState
{
    fn request(
        state: &mut SessionState,
        _client: &Client,
        inhibitor: &ZwpKeyboardShortcutsInhibitorV1,
        request: zwp_keyboard_shortcuts_inhibitor_v1::Request,
        data: &ShortcutsInhibitorData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if let zwp_keyboard_shortcuts_inhibitor_v1::Request::Destroy = request {
            state.shortcuts_inhibitor_removed(&inhibitor.id(), data.connection);
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwpKeyboardShortcutsInhibitorV1,
        data: &ShortcutsInhibitorData,
    ) {
        state.shortcuts_inhibitor_removed(&resource.id(), data.connection);
    }
}
