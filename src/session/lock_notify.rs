//! Bounded authority support for `hyprland_lock_notify_v1` (v1).
//!
//! The pinned Hyprland 0.57.2 oracle advertises the `hyprland_lock_notifier_v1`
//! manager global at version 1; the exact upstream BSD XML is copied verbatim
//! into `protocols/hyprland/hyprland-lock-notify-v1.xml`. `get_lock_notification`
//! creates a `hyprland_lock_notification_v1` object; manager `destroy` is a
//! valid no-op leaving every notification object valid, and creation or binding
//! requires no surface.
//!
//! Bounds: at most 32 live notification objects session-wide and 8 per
//! connection (`connection_capacity_allowed`). An over-limit creation leaves
//! the new object inert (accepted, receives no events, `destroy` still works)
//! without accumulating state.
//!
//! Truthful state: the authority's existing `ext_session_lock` state machine
//! (`SessionLockPhase`) is the only source of truth. A notification created
//! while the phase is `Locked` or `Lost` receives `locked` immediately and
//! records `locked_sent = true`; creation while `Unlocked` or `Engaging` sends
//! nothing and records `locked_sent = false`. The `Locked` event is broadcast
//! from `maybe_confirm_lock` after the lock client's frame is presented and
//! verified on every output (and the lock client's own `locked` is sent); a
//! transition into `Lost` broadcasts only to objects not already notified
//! locked, while `Unlocked` broadcasts `unlocked` to objects with
//! `locked_sent = true`. Each object's `locked_sent` flag enforces strict
//! `locked`/`unlocked` alternation: duplicate `locked` or `unlocked` (or an
//! initial `unlocked`) is never emitted. Dead resources are skipped; `destroy`
//! and client disconnect remove records. State has no worker involvement and
//! survives presentation-worker replacement.

scanned_protocol_module!("protocols/hyprland/hyprland-lock-notify-v1.xml", [], []);

use crate::RetainCompact;
use smithay::reexports::wayland_server::backend::ObjectId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

use self::generated::server::hyprland_lock_notification_v1::{self, HyprlandLockNotificationV1};
use self::generated::server::hyprland_lock_notifier_v1::{self, HyprlandLockNotifierV1};
use super::{connection_capacity_allowed, SessionLockPhase, SessionState};
use crate::core::ConnectionId;

pub(super) const HYPRLAND_LOCK_NOTIFY_VERSION: u32 = 1;
const MAX_LOCK_NOTIFICATIONS: usize = 32;
const MAX_LOCK_NOTIFICATIONS_PER_CONNECTION: usize = 8;

#[derive(Default)]
pub(crate) struct LockNotifyState {
    pub(super) records: Vec<LockNotificationRecord>,
}

pub(super) struct LockNotificationRecord {
    resource: HyprlandLockNotificationV1,
    connection: ConnectionId,
    locked_sent: bool,
}

connection_owned!(LockNotificationRecord);

/// True when the session lock phase is fully presented (`Locked`) or securely
/// retained fail-closed (`Lost`); `Engaging` and `Unlocked` are not locked for
/// notification purposes.
fn lock_notification_locked(phase: SessionLockPhase) -> bool {
    matches!(phase, SessionLockPhase::Locked | SessionLockPhase::Lost)
}

/// Strict alternation: an event is needed only when the desired state differs
/// from the last state sent to this object.
fn notification_event_needed(locked_sent: bool, locked: bool) -> bool {
    locked_sent != locked
}

impl SessionState {
    /// Broadcast `locked` or `unlocked` to every live notification object whose
    /// recorded state differs, updating `locked_sent` for strict alternation.
    pub(super) fn broadcast_lock_notify(&mut self, locked: bool) {
        for record in &mut self.lock_notify.records {
            if !notification_event_needed(record.locked_sent, locked) {
                continue;
            }
            if !record.resource.is_alive() {
                continue;
            }
            if locked {
                record.resource.locked();
            } else {
                record.resource.unlocked();
            }
            record.locked_sent = locked;
        }
    }

    fn lock_notify_removed(&mut self, id: &ObjectId, connection: ConnectionId) {
        self.lock_notify.records.retain_compact(|record| {
            !(record.connection == connection && record.resource.id() == *id)
        });
    }
}

authority_global!(HyprlandLockNotifierV1, HYPRLAND_LOCK_NOTIFY_VERSION);
connection_global_dispatch!(HyprlandLockNotifierV1);

dispatch_request!(
    HyprlandLockNotifierV1,
    hyprland_lock_notifier_v1::Request,
    super::ConnectionData,
    |state, _client, _manager, request, data, _dh, data_init| {
        let hyprland_lock_notifier_v1::Request::GetLockNotification { id } = request else {
            return;
        };
        let notification = init_connection_data!(data_init, id, data.connection);
        if !notification.is_alive() {
            return;
        }
        if !connection_capacity_allowed(
            state.lock_notify.records.iter(),
            data.connection,
            MAX_LOCK_NOTIFICATIONS,
            MAX_LOCK_NOTIFICATIONS_PER_CONNECTION,
        ) {
            return;
        }
        let locked = lock_notification_locked(state.lock_phase);
        if locked {
            notification.locked();
        }
        state.lock_notify.records.push(LockNotificationRecord {
            resource: notification,
            connection: data.connection,
            locked_sent: locked,
        });
    }
);

destroy_dispatch!(
    HyprlandLockNotificationV1,
    hyprland_lock_notification_v1,
    super::ConnectionData,
    lock_notify_removed
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_notification_state_helpers_follow_phase_and_alternation() {
        assert!(!lock_notification_locked(SessionLockPhase::Unlocked));
        assert!(!lock_notification_locked(SessionLockPhase::Engaging));
        assert!(lock_notification_locked(SessionLockPhase::Locked));
        assert!(lock_notification_locked(SessionLockPhase::Lost));
        assert!(!notification_event_needed(false, false));
        assert!(notification_event_needed(false, true));
        assert!(!notification_event_needed(true, true));
        assert!(notification_event_needed(true, false));
    }
}
