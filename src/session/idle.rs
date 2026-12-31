//! Bounded authority support for `ext-idle-notify-v1` (v2) and
//! `zwp_idle_inhibit_manager_v1` (v1).
//!
//! Quickshell's `IdleMonitor` (used by the pinned Omarchy shell idle service)
//! binds `ext_idle_notifier_v1` and creates `ext_idle_notification_v1`
//! objects to learn when the seat is idle. The global is advertised at
//! version 2 with both `get_idle_notification` and the v2
//! `get_input_idle_notification` implemented. Standard idle inhibition is
//! advertised as `zwp_idle_inhibit_manager_v1` version 1: clients create
//! `zwp_idle_inhibitor_v1` objects bound to a live same-connection
//! `wl_surface`. An inhibitor is honored while its surface is alive and
//! visible in the authority scene (`core.visible`); the record survives
//! unmap/hidden-workspace transitions and takes effect again on remap per the
//! protocol XML. Surface destruction removes its inhibitors; controller
//! manager destruction leaves inhibitor objects valid.
//!
//! Bounds: at most 16 `ext_idle_notifier_v1` managers globally and 4 per
//! connection; at most 64 live notifications globally and 16 per connection
//! (pure `core::idle`). At most 16 `zwp_idle_inhibit_manager_v1` managers
//! globally and 4 per connection; at most 64 live inhibitors globally and 16
//! per connection (pure `core::idle`). Over-limit bind/create fails closed
//! with a protocol error and adds no state. Invalid/dead/foreign surfaces for
//! inhibitor creation fail closed with a protocol error. A manager `destroy`
//! removes only that manager record: notification and inhibitor objects remain
//! valid. Disconnect drops the connection's managers, notifications and
//! inhibitors; surface destroy drops inhibitors bound to that surface.
//!
//! Seat validation: the request's `wl_seat` must be alive and bound to the
//! requesting connection (`seat_bindings`). Invalid/foreign seats fail closed
//! with a manager protocol error and add no notification state.
//!
//! Activity and timing: the pure state machine owns the monotonic millisecond
//! deadlines. `note_idle_activity()` is called only by genuine seat input
//! injection (lab synthetic hooks and the trusted physical input source); the
//! agent target-bound `input` primitive and layout/control/lock transitions do
//! not call it. While any honored inhibitor exists, inhibit-aware
//! notifications (`get_idle_notification`) never emit `idled`, an already-idle
//! notification emits one `resumed` and becomes non-idle, and pending
//! deadlines are suspended; the v2 `get_input_idle_notification` objects ignore
//! inhibitors. Releasing the last honored inhibitor restarts a fresh full
//! timeout for each inhibit-aware notification (Smithay 0.7.1 reference
//! semantics). `sync_idle()` runs once per event-loop iteration before flush,
//! reconciles inhibitor visibility, flushes at most the record bound of events
//! and returns immediately when no notifications or inhibitors exist. The
//! earliest active (unsuspended) deadline is integrated into the existing poll
//! timeout budget, so no thread, timer or busy poll is added. Lock state does
//! not clear or pause notifications: the Omarchy idle service observes
//! lock-screen input as user activity. Worker SIGKILL/replacement leaves this
//! authority-owned state untouched.

use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::ext::idle_notify::v1::server::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::server::ext_idle_notifier_v1::{
    self, ExtIdleNotifierV1,
};
use wayland_protocols::wp::idle_inhibit::zv1::server::zwp_idle_inhibit_manager_v1::{
    self, ZwpIdleInhibitManagerV1,
};
use wayland_protocols::wp::idle_inhibit::zv1::server::zwp_idle_inhibitor_v1::{
    self, ZwpIdleInhibitorV1,
};

use super::window_identity::client_connection;
use super::SessionState;
use crate::core::idle::{IdleEvent, IdleState};
use crate::core::wm::{FullscreenMode, IdleInhibitMode};
use crate::core::{ConnectionId, SurfaceKey};

pub(super) const EXT_IDLE_NOTIFIER_VERSION: u32 = 2;
/// Bounded global/per-connection idle notifier manager capacity.
pub(super) const MAX_EXT_IDLE_MANAGERS: usize = 16;
pub(super) const MAX_EXT_IDLE_MANAGERS_PER_CONNECTION: usize = 4;
pub(super) const IDLE_INHIBIT_MANAGER_VERSION: u32 = 1;
/// Bounded global/per-connection idle inhibit manager capacity.
pub(super) const MAX_IDLE_INHIBIT_MANAGERS: usize = 16;
pub(super) const MAX_IDLE_INHIBIT_MANAGERS_PER_CONNECTION: usize = 4;

#[derive(Default)]
pub(crate) struct IdleAuthority {
    state: IdleState,
    managers: Vec<IdleManagerRecord>,
    inhibit_managers: Vec<IdleInhibitManagerRecord>,
    notifications: Vec<IdleNotificationRecord>,
    inhibitors: Vec<IdleInhibitorRecord>,
}

struct IdleManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
}

struct IdleInhibitManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
}

struct IdleNotificationRecord {
    id: u64,
    resource: ExtIdleNotificationV1,
    connection: ConnectionId,
}

struct IdleInhibitorRecord {
    id: u64,
    connection: ConnectionId,
    surface: SurfaceKey,
}

pub struct IdleManagerData {
    connection: ConnectionId,
}

pub struct IdleNotificationData {
    connection: ConnectionId,
    id: u64,
}

pub struct IdleInhibitManagerData {
    connection: ConnectionId,
}

pub struct IdleInhibitorData {
    connection: ConnectionId,
    id: u64,
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ExtIdleNotifierV1, ()>(EXT_IDLE_NOTIFIER_VERSION, ());
    let _ = dh.create_global::<SessionState, ZwpIdleInhibitManagerV1, ()>(
        IDLE_INHIBIT_MANAGER_VERSION,
        (),
    );
}

impl SessionState {
    fn idle_manager_allowed(&self, connection: ConnectionId) -> bool {
        self.idle.managers.len() < MAX_EXT_IDLE_MANAGERS
            && self
                .idle
                .managers
                .iter()
                .filter(|record| record.connection == connection)
                .count()
                < MAX_EXT_IDLE_MANAGERS_PER_CONNECTION
    }

    fn idle_inhibit_manager_allowed(&self, connection: ConnectionId) -> bool {
        self.idle.inhibit_managers.len() < MAX_IDLE_INHIBIT_MANAGERS
            && self
                .idle
                .inhibit_managers
                .iter()
                .filter(|record| record.connection == connection)
                .count()
                < MAX_IDLE_INHIBIT_MANAGERS_PER_CONNECTION
    }

    fn idle_seat_valid(&self, seat: &WlSeat, connection: ConnectionId) -> bool {
        seat.is_alive()
            && self
                .seat_bindings
                .iter()
                .any(|(id, owner, _)| *id == seat.id() && *owner == connection)
    }

    fn idle_surface_valid(
        &self,
        surface: &WlSurface,
        connection: ConnectionId,
    ) -> Option<SurfaceKey> {
        if !surface.is_alive() {
            return None;
        }
        let key = self.surface_keys.get(&surface.id()).copied()?;
        if key.connection != connection {
            return None;
        }
        self.surfaces
            .get(&key)
            .filter(|record| record.is_alive() && record.id() == surface.id())
            .map(|_| key)
    }

    /// Protocol visibility assessment: the surface is alive and in the
    /// authority's presented visible set. Unmapped, hidden-workspace or
    /// lock-obscured surfaces keep their inhibitor record but are not honored.
    fn idle_surface_honored(&self, surface: SurfaceKey) -> bool {
        self.surfaces
            .get(&surface)
            .is_some_and(|record| record.is_alive())
            && self.core.visible.contains(&surface)
    }

    fn idle_manager_removed(&mut self, manager_id: &ObjectId, connection: ConnectionId) {
        self.idle
            .managers
            .retain(|record| !(record.id == *manager_id && record.connection == connection));
    }

    fn idle_inhibit_manager_removed(&mut self, manager_id: &ObjectId, connection: ConnectionId) {
        self.idle
            .inhibit_managers
            .retain(|record| !(record.id == *manager_id && record.connection == connection));
    }

    fn idle_notification_removed(&mut self, id: u64, connection: ConnectionId) {
        if let Some(index) = self
            .idle
            .notifications
            .iter()
            .position(|record| record.id == id && record.connection == connection)
        {
            self.idle.notifications.remove(index);
            self.idle.state.remove_notification(id);
        }
    }

    fn idle_inhibitor_removed(&mut self, id: u64, connection: ConnectionId, now_ms: u64) {
        if id == 0 {
            return;
        }
        if let Some(index) = self
            .idle
            .inhibitors
            .iter()
            .position(|record| record.id == id && record.connection == connection)
        {
            self.idle.inhibitors.remove(index);
            let (_, events) = self.idle.state.remove_inhibitor(now_ms, id);
            if !events.is_empty() {
                self.dispatch_idle_events(events);
            }
        }
    }

    fn idle_now_ms(&self, now: Instant) -> u64 {
        let ms = now.saturating_duration_since(self.started).as_millis();
        u64::try_from(ms).unwrap_or(u64::MAX)
    }

    fn dispatch_idle_events(&self, events: Vec<IdleEvent>) {
        for event in events {
            let id = match event {
                IdleEvent::Idled(id) | IdleEvent::Resumed(id) => id,
            };
            let Some(record) = self
                .idle
                .notifications
                .iter()
                .find(|record| record.id == id)
            else {
                continue;
            };
            if !record.resource.is_alive() {
                continue;
            }
            match event {
                IdleEvent::Idled(_) => record.resource.idled(),
                IdleEvent::Resumed(_) => record.resource.resumed(),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn idle_add_notification(
        &mut self,
        manager: &ExtIdleNotifierV1,
        notification: New<ExtIdleNotificationV1>,
        timeout: u32,
        seat: &WlSeat,
        connection: ConnectionId,
        ignore_inhibitor: bool,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        if !self.idle_seat_valid(seat, connection) {
            let _ = data_init.init(notification, IdleNotificationData { connection, id: 0 });
            manager.post_error(0u32, "invalid wl_seat for ext idle notification");
            return;
        }
        let now_ms = self.monotonic_ms();
        let added = if ignore_inhibitor {
            self.idle
                .state
                .add_input_notification(now_ms, connection, timeout)
        } else {
            self.idle
                .state
                .add_notification(now_ms, connection, timeout)
        };
        match added {
            Ok(id) => {
                let resource =
                    data_init.init(notification, IdleNotificationData { connection, id });
                if !resource.is_alive() {
                    self.idle.state.remove_notification(id);
                    return;
                }
                self.idle.notifications.push(IdleNotificationRecord {
                    id,
                    resource,
                    connection,
                });
            }
            Err(_) => {
                let _ = data_init.init(notification, IdleNotificationData { connection, id: 0 });
                manager.post_error(0u32, "ext idle notification capacity exceeded");
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn idle_add_inhibitor(
        &mut self,
        manager: &ZwpIdleInhibitManagerV1,
        inhibitor: New<ZwpIdleInhibitorV1>,
        surface: &WlSurface,
        connection: ConnectionId,
        now_ms: u64,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let Some(surface_key) = self.idle_surface_valid(surface, connection) else {
            let _ = data_init.init(inhibitor, IdleInhibitorData { connection, id: 0 });
            manager.post_error(0u32, "invalid wl_surface for idle inhibitor");
            return;
        };
        let honored = self.idle_surface_honored(surface_key);
        match self
            .idle
            .state
            .add_inhibitor(now_ms, connection, surface_key, honored)
        {
            Ok((id, events)) => {
                let resource = data_init.init(inhibitor, IdleInhibitorData { connection, id });
                if !resource.is_alive() {
                    let (_, cleanup) = self.idle.state.remove_inhibitor(now_ms, id);
                    let mut all = events;
                    all.extend(cleanup);
                    if !all.is_empty() {
                        self.dispatch_idle_events(all);
                    }
                    return;
                }
                self.idle.inhibitors.push(IdleInhibitorRecord {
                    id,
                    connection,
                    surface: surface_key,
                });
                if !events.is_empty() {
                    self.dispatch_idle_events(events);
                }
            }
            Err(_) => {
                let _ = data_init.init(inhibitor, IdleInhibitorData { connection, id: 0 });
                manager.post_error(0u32, "idle inhibitor capacity exceeded");
            }
        }
    }

    /// Record genuine seat user input and flush any bounded `resumed` events.
    pub(super) fn note_idle_activity(&mut self) {
        let now_ms = self.monotonic_ms();
        let events = self.idle.state.note_activity(now_ms);
        if !events.is_empty() {
            self.dispatch_idle_events(events);
        }
    }

    /// Emit due `idled` events and reconcile inhibitor visibility once per
    /// event-loop iteration. Zero work when no notification or inhibitor
    /// objects exist. Window-rule `idle_inhibit` surfaces are reconciled in
    /// the same bounded pass (always/focus/fullscreen modes; lock obscuring
    /// removes them from `core.visible` and release re-arms a fresh timeout).
    pub(super) fn sync_idle(&mut self, now: Instant) {
        let check_windows = self.config.wm_enabled
            && (self.adapter.rules_active()
                || self.idle.state.window_inhibitor_count() > 0
                || !self.idle.notifications.is_empty()
                || !self.idle.inhibitors.is_empty());
        if self.idle.notifications.is_empty() && self.idle.inhibitors.is_empty() && !check_windows {
            return;
        }
        let now_ms = self.idle_now_ms(now);
        if check_windows {
            let mut honored: Vec<SurfaceKey> = Vec::new();
            for key in self.wm.visible_windows() {
                if !self.core.visible.contains(&key)
                    || !self
                        .surfaces
                        .get(&key)
                        .is_some_and(|record| record.is_alive())
                {
                    continue;
                }
                let active = match self.wm.window_idle_inhibit(key) {
                    IdleInhibitMode::None => false,
                    IdleInhibitMode::Always => true,
                    IdleInhibitMode::Focus => self.wm.focused() == Some(key),
                    IdleInhibitMode::Fullscreen => {
                        self.wm.fullscreen_mode(key) != FullscreenMode::None
                    }
                };
                if active {
                    honored.push(key);
                }
            }
            let (_, events) = self.idle.state.set_window_inhibitors(now_ms, &honored);
            if !events.is_empty() {
                self.dispatch_idle_events(events);
            }
        }
        if !self.idle.inhibitors.is_empty() {
            let mut surfaces: Vec<SurfaceKey> = Vec::new();
            for record in &self.idle.inhibitors {
                if !surfaces.contains(&record.surface) {
                    surfaces.push(record.surface);
                }
            }
            let updates: Vec<(SurfaceKey, bool)> = surfaces
                .into_iter()
                .map(|surface| (surface, self.idle_surface_honored(surface)))
                .collect();
            let mut events = Vec::new();
            for (surface, honored) in updates {
                let (_, mut transition) = self
                    .idle
                    .state
                    .set_surface_honored(now_ms, surface, honored);
                events.append(&mut transition);
            }
            if !events.is_empty() {
                self.dispatch_idle_events(events);
            }
        }
        if self.idle.notifications.is_empty() {
            return;
        }
        let events = self.idle.state.sync(now_ms);
        if !events.is_empty() {
            self.dispatch_idle_events(events);
        }
    }

    /// Earliest active idle deadline for the existing poll timeout budget.
    pub(super) fn idle_next_deadline(&self) -> Option<Instant> {
        let deadline_ms = self.idle.state.next_deadline_ms()?;
        self.started.checked_add(Duration::from_millis(deadline_ms))
    }

    pub(super) fn idle_notification_count(&self) -> usize {
        self.idle.state.notification_count()
    }

    pub(super) fn idle_inhibitor_count(&self) -> usize {
        self.idle.state.inhibitor_count()
    }

    pub(super) fn idle_window_inhibitor_count(&self) -> usize {
        self.idle.state.window_inhibitor_count()
    }

    pub(super) fn idle_inhibited(&self) -> bool {
        self.idle.state.is_inhibited()
    }

    pub(super) fn forget_idle_surface(&mut self, surface: SurfaceKey) {
        if self.idle.inhibitors.is_empty() {
            return;
        }
        let now_ms = self.monotonic_ms();
        self.idle
            .inhibitors
            .retain(|record| record.surface != surface);
        let (_, events) = self
            .idle
            .state
            .remove_inhibitors_for_surface(now_ms, surface);
        if !events.is_empty() {
            self.dispatch_idle_events(events);
        }
    }

    pub(super) fn forget_idle_connection(&mut self, connection: ConnectionId) {
        if self.idle.managers.is_empty()
            && self.idle.inhibit_managers.is_empty()
            && self.idle.notifications.is_empty()
            && self.idle.inhibitors.is_empty()
        {
            return;
        }
        let now_ms = self.monotonic_ms();
        self.idle
            .managers
            .retain(|record| record.connection != connection);
        self.idle
            .inhibit_managers
            .retain(|record| record.connection != connection);
        self.idle
            .notifications
            .retain(|record| record.connection != connection);
        self.idle.state.remove_connection(connection);
        self.idle
            .inhibitors
            .retain(|record| record.connection != connection);
        let (_, events) = self
            .idle
            .state
            .remove_connection_inhibitors(now_ms, connection);
        if !events.is_empty() {
            self.dispatch_idle_events(events);
        }
    }
}

impl GlobalDispatch<ExtIdleNotifierV1, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<ExtIdleNotifierV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client_connection(client);
        let manager = data_init.init(resource, IdleManagerData { connection });
        if !manager.is_alive() {
            return;
        }
        if !state.idle_manager_allowed(connection) {
            manager.post_error(0u32, "ext idle notifier manager capacity exceeded");
            return;
        }
        state.idle.managers.push(IdleManagerRecord {
            id: manager.id(),
            connection,
        });
    }
}

impl Dispatch<ExtIdleNotifierV1, IdleManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        manager: &ExtIdleNotifierV1,
        request: ext_idle_notifier_v1::Request,
        data: &IdleManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            ext_idle_notifier_v1::Request::Destroy => {
                state.idle_manager_removed(&manager.id(), data.connection);
            }
            ext_idle_notifier_v1::Request::GetIdleNotification { id, timeout, seat } => {
                state.idle_add_notification(
                    manager,
                    id,
                    timeout,
                    &seat,
                    data.connection,
                    false,
                    data_init,
                );
            }
            ext_idle_notifier_v1::Request::GetInputIdleNotification { id, timeout, seat } => {
                state.idle_add_notification(
                    manager,
                    id,
                    timeout,
                    &seat,
                    data.connection,
                    true,
                    data_init,
                );
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ExtIdleNotifierV1,
        data: &IdleManagerData,
    ) {
        state.idle_manager_removed(&resource.id(), data.connection);
    }
}

impl Dispatch<ExtIdleNotificationV1, IdleNotificationData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _notification: &ExtIdleNotificationV1,
        request: ext_idle_notification_v1::Request,
        data: &IdleNotificationData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if let ext_idle_notification_v1::Request::Destroy = request {
            state.idle_notification_removed(data.id, data.connection);
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        _resource: &ExtIdleNotificationV1,
        data: &IdleNotificationData,
    ) {
        state.idle_notification_removed(data.id, data.connection);
    }
}

impl GlobalDispatch<ZwpIdleInhibitManagerV1, (), SessionState> for SessionState {
    fn bind(
        state: &mut SessionState,
        _dh: &DisplayHandle,
        client: &Client,
        resource: New<ZwpIdleInhibitManagerV1>,
        _global_data: &(),
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        let connection = client_connection(client);
        let manager = data_init.init(resource, IdleInhibitManagerData { connection });
        if !manager.is_alive() {
            return;
        }
        if !state.idle_inhibit_manager_allowed(connection) {
            manager.post_error(0u32, "idle inhibit manager capacity exceeded");
            return;
        }
        state.idle.inhibit_managers.push(IdleInhibitManagerRecord {
            id: manager.id(),
            connection,
        });
    }
}

impl Dispatch<ZwpIdleInhibitManagerV1, IdleInhibitManagerData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        manager: &ZwpIdleInhibitManagerV1,
        request: zwp_idle_inhibit_manager_v1::Request,
        data: &IdleInhibitManagerData,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        match request {
            zwp_idle_inhibit_manager_v1::Request::Destroy => {
                state.idle_inhibit_manager_removed(&manager.id(), data.connection);
            }
            zwp_idle_inhibit_manager_v1::Request::CreateInhibitor { id, surface } => {
                let now_ms = state.monotonic_ms();
                state.idle_add_inhibitor(manager, id, &surface, data.connection, now_ms, data_init);
            }
            _ => {}
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        resource: &ZwpIdleInhibitManagerV1,
        data: &IdleInhibitManagerData,
    ) {
        state.idle_inhibit_manager_removed(&resource.id(), data.connection);
    }
}

impl Dispatch<ZwpIdleInhibitorV1, IdleInhibitorData, SessionState> for SessionState {
    fn request(
        state: &mut SessionState,
        _client: &Client,
        _inhibitor: &ZwpIdleInhibitorV1,
        request: zwp_idle_inhibitor_v1::Request,
        data: &IdleInhibitorData,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, SessionState>,
    ) {
        if let zwp_idle_inhibitor_v1::Request::Destroy = request {
            let now_ms = state.monotonic_ms();
            state.idle_inhibitor_removed(data.id, data.connection, now_ms);
        }
    }

    fn destroyed(
        state: &mut SessionState,
        _client_id: ClientId,
        _resource: &ZwpIdleInhibitorV1,
        data: &IdleInhibitorData,
    ) {
        let now_ms = state.monotonic_ms();
        state.idle_inhibitor_removed(data.id, data.connection, now_ms);
    }
}
