//! Bounded authority support for `ext-idle-notify-v1` (v2).
//!
//! Quickshell's `IdleMonitor` (used by the pinned Omarchy shell idle service)
//! binds `ext_idle_notifier_v1` and creates `ext_idle_notification_v1`
//! objects to learn when the seat is idle. The global is advertised at
//! version 2 with both `get_idle_notification` and
//! `get_input_idle_notification` implemented; Pikes does not advertise
//! `zwp_idle_inhibit_manager_v1`, so no idle inhibitors can exist and both
//! requests have identical semantics honestly.
//!
//! Bounds: at most 16 managers globally and 4 per connection; at most 64 live
//! notifications globally and 16 per connection (pure `core::idle`). Over-limit
//! bind/creation fails closed with a protocol error on the manager and adds no
//! state. A manager `destroy` removes only the manager record: notification
//! objects remain valid and continue emitting `idled`/`resumed`. A notification
//! `destroy` removes its record; disconnect drops the connection's managers and
//! notifications.
//!
//! Seat validation: the request's `wl_seat` must be alive and bound to the
//! requesting connection (`seat_bindings`). Invalid/foreign seats fail closed
//! with a manager protocol error and add no notification state.
//!
//! Activity and timing: the pure state machine owns the monotonic millisecond
//! deadlines. `note_idle_activity()` is called only by genuine seat input
//! injection (lab synthetic hooks and the trusted physical input source); the
//! agent target-bound `input` primitive and layout/control/lock transitions do
//! not call it. `sync_idle()` runs once per event-loop iteration before flush,
//! flushes at most `MAX_IDLE_NOTIFICATIONS` events (the record bound) and
//! returns immediately when no notification objects exist. The earliest active
//! deadline is integrated into the existing poll timeout budget, so no thread,
//! timer or busy poll is added. Lock state does not clear or pause idle
//! notifications: the Omarchy idle service observes lock-screen input as user
//! activity. Worker SIGKILL/replacement leaves this authority-owned state
//! untouched.

use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::backend::{ClientId, ObjectId};
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};
use wayland_protocols::ext::idle_notify::v1::server::ext_idle_notification_v1::{
    self, ExtIdleNotificationV1,
};
use wayland_protocols::ext::idle_notify::v1::server::ext_idle_notifier_v1::{
    self, ExtIdleNotifierV1,
};

use super::{PikesClientData, SessionState};
use crate::core::idle::{IdleEvent, IdleState};
use crate::core::ConnectionId;

pub(super) const EXT_IDLE_NOTIFIER_VERSION: u32 = 2;
/// Bounded global/per-connection idle notifier manager capacity.
pub(super) const MAX_EXT_IDLE_MANAGERS: usize = 16;
pub(super) const MAX_EXT_IDLE_MANAGERS_PER_CONNECTION: usize = 4;

#[derive(Default)]
pub(crate) struct IdleAuthority {
    state: IdleState,
    managers: Vec<IdleManagerRecord>,
    notifications: Vec<IdleNotificationRecord>,
}

struct IdleManagerRecord {
    id: ObjectId,
    connection: ConnectionId,
}

struct IdleNotificationRecord {
    id: u64,
    resource: ExtIdleNotificationV1,
    connection: ConnectionId,
}

pub struct IdleManagerData {
    connection: ConnectionId,
}

pub struct IdleNotificationData {
    connection: ConnectionId,
    id: u64,
}

pub(super) fn create_global(dh: &DisplayHandle) {
    let _ = dh.create_global::<SessionState, ExtIdleNotifierV1, ()>(EXT_IDLE_NOTIFIER_VERSION, ());
}

fn client_connection(client: &Client) -> ConnectionId {
    client
        .get_data::<PikesClientData>()
        .map(|data| data.connection)
        .unwrap_or(ConnectionId(0))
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

    fn idle_seat_valid(&self, seat: &WlSeat, connection: ConnectionId) -> bool {
        seat.is_alive()
            && self
                .seat_bindings
                .iter()
                .any(|(id, owner, _)| *id == seat.id() && *owner == connection)
    }

    fn idle_manager_removed(&mut self, manager_id: &ObjectId, connection: ConnectionId) {
        self.idle
            .managers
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
        data_init: &mut DataInit<'_, SessionState>,
    ) {
        if !self.idle_seat_valid(seat, connection) {
            let _ = data_init.init(notification, IdleNotificationData { connection, id: 0 });
            manager.post_error(0u32, "invalid wl_seat for ext idle notification");
            return;
        }
        let now_ms = self.monotonic_ms();
        match self
            .idle
            .state
            .add_notification(now_ms, connection, timeout)
        {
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

    /// Record genuine seat user input and flush any bounded `resumed` events.
    pub(super) fn note_idle_activity(&mut self) {
        let now_ms = self.monotonic_ms();
        let events = self.idle.state.note_activity(now_ms);
        if !events.is_empty() {
            self.dispatch_idle_events(events);
        }
    }

    /// Emit due `idled` events once per event-loop iteration. Zero work when no
    /// notification objects exist.
    pub(super) fn sync_idle(&mut self, now: Instant) {
        if self.idle.notifications.is_empty() {
            return;
        }
        let now_ms = self.idle_now_ms(now);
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

    pub(super) fn forget_idle_connection(&mut self, connection: ConnectionId) {
        if self.idle.managers.is_empty() && self.idle.notifications.is_empty() {
            return;
        }
        self.idle
            .managers
            .retain(|record| record.connection != connection);
        self.idle
            .notifications
            .retain(|record| record.connection != connection);
        self.idle.state.remove_connection(connection);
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
