//! Pure deterministic idle state machine for `ext-idle-notify-v1` (v2) and
//! `zwp_idle_inhibit_manager_v1` (v1).
//!
//! This module contains no protocol objects, clocks, threads, descriptors or
//! unsafe code. The authority supplies monotonic millisecond timestamps; every
//! transition is a bounded scan over at most `MAX_IDLE_NOTIFICATIONS` and
//! `MAX_IDLE_INHIBITORS` records.
//!
//! Semantics (see `docs/contracts.md` §63 and §129):
//! - A notification starts not idle with deadline `creation_ms + timeout_ms`.
//!   A zero timeout is valid and becomes idle on the next sync at the same
//!   timestamp.
//! - Genuine user activity emits exactly one `resumed` for each idle
//!   notification and restarts every active notification's timeout from the
//!   activity timestamp.
//! - `sync(now_ms)` emits exactly one `idled` for each active notification
//!   whose deadline has elapsed, ordered by `(deadline_ms, id)`. An idle
//!   notification never emits `idled` again until it has been resumed.
//! - Removing a notification or a connection drops its records without events.
//! - Idle inhibitors are attached to a surface. The authority passes the
//!   surface's current visibility as `honored`; an inhibitor record survives
//!   unmap/occlusion and takes effect again when the surface regains
//!   visibility. While any honored inhibitor exists, notifications created by
//!   `get_idle_notification` are suspended: they never emit `idled`, an
//!   already-idle notification emits one `resumed` and becomes non-idle, and
//!   its pending deadline is held inactive. Notifications created by the v2
//!   `get_input_idle_notification` request ignore inhibitors. When the last
//!   honored inhibitor stops being honored, every inhibit-aware notification
//!   is re-armed with a fresh full `timeout_ms` from that instant (matching
//!   the pinned Smithay 0.7.1 `IdleNotifierState::set_is_inhibited` behavior).

#![deny(unsafe_code)]

use crate::core::{ConnectionId, SurfaceKey};
use crate::RetainCompact;

/// Global bound on live idle notification records across every connection.
pub const MAX_IDLE_NOTIFICATIONS: usize = 64;
/// Per-connection bound on live idle notification records.
pub const MAX_IDLE_NOTIFICATIONS_PER_CONNECTION: usize = 16;
/// Global bound on live idle inhibitor records across every connection.
pub const MAX_IDLE_INHIBITORS: usize = 64;
/// Per-connection bound on live idle inhibitor records.
pub const MAX_IDLE_INHIBITORS_PER_CONNECTION: usize = 16;

/// One `ext_idle_notification_v1` state transition for the authority to emit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleEvent {
    Idled(u64),
    Resumed(u64),
}

/// Bounded notification record. `id` is the authority-assigned object identity
/// used to map a pure record back to its Wayland resource.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleNotification {
    id: u64,
    connection: ConnectionId,
    timeout_ms: u32,
    ignore_inhibitor: bool,
    idle: bool,
    suspended: bool,
    deadline_ms: u64,
}

impl IdleNotification {
    /// Authority-assigned notification identity.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Owning accepted connection.
    pub fn connection(&self) -> ConnectionId {
        self.connection
    }

    /// Configured minimum idle timeout in milliseconds.
    pub fn timeout_ms(&self) -> u32 {
        self.timeout_ms
    }

    /// Whether this notification ignores idle inhibitors (`get_input_idle`).
    pub fn ignores_inhibitor(&self) -> bool {
        self.ignore_inhibitor
    }

    /// Whether the notification has emitted `idled` and not yet `resumed`.
    pub fn is_idle(&self) -> bool {
        self.idle
    }

    /// Whether an honored idle inhibitor currently suspends this notification.
    pub fn is_suspended(&self) -> bool {
        self.suspended
    }

    /// Current absolute monotonic deadline in milliseconds.
    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }
}

/// Bounded inhibitor record bound to an authority surface key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleInhibitor {
    id: u64,
    connection: ConnectionId,
    surface: SurfaceKey,
    honored: bool,
}

impl IdleInhibitor {
    /// Authority-assigned inhibitor identity.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Owning accepted connection.
    pub fn connection(&self) -> ConnectionId {
        self.connection
    }

    /// Surface the inhibitor is attached to.
    pub fn surface(&self) -> SurfaceKey {
        self.surface
    }

    /// Whether the authority currently considers the surface visible.
    pub fn is_honored(&self) -> bool {
        self.honored
    }
}

/// Why a notification creation was refused (fail closed, no state added).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleAddError {
    GlobalCapacity,
    ConnectionCapacity,
}

/// Why an inhibitor creation was refused (fail closed, no state added).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleInhibitError {
    GlobalCapacity,
    ConnectionCapacity,
}

/// Pure authority-owned idle notification and inhibitor state.
#[derive(Debug, Default)]
pub struct IdleState {
    notifications: Vec<IdleNotification>,
    inhibitors: Vec<IdleInhibitor>,
    /// Authority window-rule inhibitors (`idle_inhibit`), honored only while
    /// the window is visible and its closed mode condition holds.
    window_inhibitors: Vec<SurfaceKey>,
    next_id: u64,
    next_inhibitor_id: u64,
    last_activity_ms: u64,
    inhibited: bool,
}

impl IdleState {
    /// Number of live notification records.
    pub fn notification_count(&self) -> usize {
        self.notifications.len()
    }

    /// Number of live notification records owned by `connection`.
    pub fn connection_notification_count(&self, connection: ConnectionId) -> usize {
        self.notifications
            .iter()
            .filter(|record| record.connection == connection)
            .count()
    }

    /// Number of live inhibitor records (protocol objects plus honored
    /// window-rule inhibitors).
    pub fn inhibitor_count(&self) -> usize {
        self.inhibitors
            .len()
            .saturating_add(self.window_inhibitors.len())
    }

    /// Number of currently honored window-rule inhibitors.
    pub fn window_inhibitor_count(&self) -> usize {
        self.window_inhibitors.len()
    }

    /// Number of live inhibitor records owned by `connection`.
    pub fn connection_inhibitor_count(&self, connection: ConnectionId) -> usize {
        self.inhibitors
            .iter()
            .filter(|record| record.connection == connection)
            .count()
    }

    /// Whether any honored inhibitor currently suppresses inhibit-aware idle.
    pub fn is_inhibited(&self) -> bool {
        self.inhibited
    }

    /// Monotonic millisecond timestamp of the most recently noted user activity.
    pub fn last_activity_ms(&self) -> u64 {
        self.last_activity_ms
    }

    /// Look up a bounded notification record by id.
    pub fn notification(&self, id: u64) -> Option<IdleNotification> {
        self.notifications
            .iter()
            .find(|record| record.id == id)
            .copied()
    }

    /// Look up a bounded inhibitor record by id.
    pub fn inhibitor(&self, id: u64) -> Option<IdleInhibitor> {
        self.inhibitors
            .iter()
            .find(|record| record.id == id)
            .copied()
    }

    /// Create an inhibit-aware notification (`get_idle_notification`) starting
    /// from `now_ms`. Over-bound requests fail closed without adding state.
    pub fn add_notification(
        &mut self,
        now_ms: u64,
        connection: ConnectionId,
        timeout_ms: u32,
    ) -> Result<u64, IdleAddError> {
        self.add_notification_inner(now_ms, connection, timeout_ms, false)
    }

    /// Create an input-only notification (`get_input_idle_notification`) that
    /// ignores idle inhibitors. Over-bound requests fail closed.
    pub fn add_input_notification(
        &mut self,
        now_ms: u64,
        connection: ConnectionId,
        timeout_ms: u32,
    ) -> Result<u64, IdleAddError> {
        self.add_notification_inner(now_ms, connection, timeout_ms, true)
    }

    fn add_notification_inner(
        &mut self,
        now_ms: u64,
        connection: ConnectionId,
        timeout_ms: u32,
        ignore_inhibitor: bool,
    ) -> Result<u64, IdleAddError> {
        if self.notifications.len() >= MAX_IDLE_NOTIFICATIONS {
            return Err(IdleAddError::GlobalCapacity);
        }
        if self.connection_notification_count(connection) >= MAX_IDLE_NOTIFICATIONS_PER_CONNECTION {
            return Err(IdleAddError::ConnectionCapacity);
        }
        let id = self.next_id.wrapping_add(1).max(1);
        self.next_id = id;
        let suspended = !ignore_inhibitor && self.inhibited;
        self.notifications.push(IdleNotification {
            id,
            connection,
            timeout_ms,
            ignore_inhibitor,
            idle: false,
            suspended,
            deadline_ms: now_ms.saturating_add(u64::from(timeout_ms)),
        });
        Ok(id)
    }

    /// Drop one notification; returns whether it existed. Used by notification
    /// destroy and manager/connection cleanup.
    pub fn remove_notification(&mut self, id: u64) -> bool {
        let before = self.notifications.len();
        self.notifications.retain_compact(|record| record.id != id);
        self.notifications.len() != before
    }

    /// Drop every notification owned by `connection`.
    pub fn remove_connection(&mut self, connection: ConnectionId) -> usize {
        let before = self.notifications.len();
        self.notifications
            .retain_compact(|record| record.connection != connection);
        before - self.notifications.len()
    }

    /// Add an inhibitor attached to `surface`. `honored` is the authority's
    /// current visibility assessment for that surface. Returns the new id and
    /// any state-transition events caused by the effective inhibition change.
    pub fn add_inhibitor(
        &mut self,
        now_ms: u64,
        connection: ConnectionId,
        surface: SurfaceKey,
        honored: bool,
    ) -> Result<(u64, Vec<IdleEvent>), IdleInhibitError> {
        if self.inhibitors.len() >= MAX_IDLE_INHIBITORS {
            return Err(IdleInhibitError::GlobalCapacity);
        }
        if self.connection_inhibitor_count(connection) >= MAX_IDLE_INHIBITORS_PER_CONNECTION {
            return Err(IdleInhibitError::ConnectionCapacity);
        }
        let id = self.next_inhibitor_id.wrapping_add(1).max(1);
        self.next_inhibitor_id = id;
        self.inhibitors.push(IdleInhibitor {
            id,
            connection,
            surface,
            honored,
        });
        let (_, events) = self.apply_inhibited(now_ms);
        Ok((id, events))
    }

    /// Remove one inhibitor; returns whether it existed and any transition
    /// events caused by the effective inhibition change.
    pub fn remove_inhibitor(&mut self, now_ms: u64, id: u64) -> (bool, Vec<IdleEvent>) {
        let before = self.inhibitors.len();
        self.inhibitors.retain_compact(|record| record.id != id);
        if self.inhibitors.len() == before {
            return (false, Vec::new());
        }
        let (_, events) = self.apply_inhibited(now_ms);
        (true, events)
    }

    /// Remove every inhibitor attached to `surface` (surface destroy). Returns
    /// the number removed and any transition events.
    pub fn remove_inhibitors_for_surface(
        &mut self,
        now_ms: u64,
        surface: SurfaceKey,
    ) -> (usize, Vec<IdleEvent>) {
        let before = self.inhibitors.len();
        self.inhibitors
            .retain_compact(|record| record.surface != surface);
        let window_before = self.window_inhibitors.len();
        self.window_inhibitors.retain_compact(|key| *key != surface);
        let removed =
            (before - self.inhibitors.len()) + (window_before - self.window_inhibitors.len());
        if removed == 0 {
            return (0, Vec::new());
        }
        let (_, events) = self.apply_inhibited(now_ms);
        (removed, events)
    }

    /// Replace the bounded set of honored window-rule inhibitor surfaces.
    /// Empty clears them. Transitions use the same pure inhibit machinery as
    /// protocol inhibitors (suspend/resume, fresh re-arm on release).
    pub fn set_window_inhibitors(
        &mut self,
        now_ms: u64,
        surfaces: &[SurfaceKey],
    ) -> (bool, Vec<IdleEvent>) {
        let mut next: Vec<SurfaceKey> = Vec::new();
        for surface in surfaces {
            if next.len() >= MAX_IDLE_INHIBITORS {
                break;
            }
            if !next.contains(surface) {
                next.push(*surface);
            }
        }
        if next == self.window_inhibitors {
            return (false, Vec::new());
        }
        self.window_inhibitors = next;
        let (_, events) = self.apply_inhibited(now_ms);
        (true, events)
    }

    /// Remove every inhibitor owned by `connection`. Returns the number removed
    /// and any transition events.
    pub fn remove_connection_inhibitors(
        &mut self,
        now_ms: u64,
        connection: ConnectionId,
    ) -> (usize, Vec<IdleEvent>) {
        let before = self.inhibitors.len();
        self.inhibitors
            .retain_compact(|record| record.connection != connection);
        let removed = before - self.inhibitors.len();
        if removed == 0 {
            return (0, Vec::new());
        }
        let (_, events) = self.apply_inhibited(now_ms);
        (removed, events)
    }

    /// Update every inhibitor attached to `surface` to the current visibility
    /// assessment. Returns whether any record changed and any transition events.
    pub fn set_surface_honored(
        &mut self,
        now_ms: u64,
        surface: SurfaceKey,
        honored: bool,
    ) -> (bool, Vec<IdleEvent>) {
        let mut changed = false;
        for record in &mut self.inhibitors {
            if record.surface == surface && record.honored != honored {
                record.honored = honored;
                changed = true;
            }
        }
        if !changed {
            return (false, Vec::new());
        }
        let (_, events) = self.apply_inhibited(now_ms);
        (true, events)
    }

    fn apply_inhibited(&mut self, now_ms: u64) -> (bool, Vec<IdleEvent>) {
        let inhibited = self.inhibitors.iter().any(|record| record.honored)
            || !self.window_inhibitors.is_empty();
        if inhibited == self.inhibited {
            return (false, Vec::new());
        }
        self.inhibited = inhibited;
        let mut events = Vec::new();
        if inhibited {
            for record in &mut self.notifications {
                if record.ignore_inhibitor {
                    continue;
                }
                record.suspended = true;
                if record.idle {
                    record.idle = false;
                    events.push(IdleEvent::Resumed(record.id));
                }
            }
        } else {
            for record in &mut self.notifications {
                if record.ignore_inhibitor {
                    continue;
                }
                record.suspended = false;
                record.deadline_ms = now_ms.saturating_add(u64::from(record.timeout_ms));
            }
        }
        (true, events)
    }

    /// Record genuine user activity at `now_ms`. Every idle notification emits
    /// one `resumed`; every active notification's timeout restarts from the
    /// activity timestamp. Suspended (inhibited) notifications stay suspended
    /// and are re-armed only when the inhibitor clears.
    pub fn note_activity(&mut self, now_ms: u64) -> Vec<IdleEvent> {
        let now_ms = now_ms.max(self.last_activity_ms);
        self.last_activity_ms = now_ms;
        let mut events = Vec::new();
        for record in &mut self.notifications {
            if record.suspended {
                continue;
            }
            record.deadline_ms = now_ms.saturating_add(u64::from(record.timeout_ms));
            if record.idle {
                record.idle = false;
                events.push(IdleEvent::Resumed(record.id));
            }
        }
        events
    }

    /// Emit `idled` for every active notification whose deadline elapsed at
    /// `now_ms`. Never emits a duplicate `idled` or an `idled` while suspended.
    pub fn sync(&mut self, now_ms: u64) -> Vec<IdleEvent> {
        let mut due: Vec<usize> = self
            .notifications
            .iter()
            .enumerate()
            .filter(|(_, record)| !record.idle && !record.suspended && record.deadline_ms <= now_ms)
            .map(|(index, _)| index)
            .collect();
        crate::core::sort::sort_by_key(&mut due, |&index| {
            let record = &self.notifications[index];
            (record.deadline_ms, record.id)
        });
        let mut events = Vec::with_capacity(due.len());
        for index in due {
            let record = &mut self.notifications[index];
            if !record.idle && !record.suspended && record.deadline_ms <= now_ms {
                record.idle = true;
                events.push(IdleEvent::Idled(record.id));
            }
        }
        events
    }

    /// Earliest deadline among active, unsuspended notifications.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.notifications
            .iter()
            .filter(|record| !record.idle && !record.suspended)
            .map(|record| record.deadline_ms)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C1: ConnectionId = ConnectionId(1);
    const C2: ConnectionId = ConnectionId(2);

    fn skey(connection: ConnectionId, surface: u64) -> SurfaceKey {
        SurfaceKey {
            connection,
            surface,
        }
    }

    #[test]
    fn zero_timeout_idles_promptly_and_resumes_on_activity() {
        let mut state = IdleState::default();
        let id = state.add_notification(100, C1, 0).unwrap();
        assert_eq!(state.next_deadline_ms(), Some(100));
        assert!(state.sync(99).is_empty());
        assert_eq!(state.sync(100), vec![IdleEvent::Idled(id)]);
        assert!(state.notification(id).unwrap().is_idle());
        assert_eq!(state.sync(200), Vec::<IdleEvent>::new());
        assert_eq!(state.next_deadline_ms(), None);
        assert_eq!(state.note_activity(200), vec![IdleEvent::Resumed(id)]);
        assert_eq!(state.next_deadline_ms(), Some(200));
        assert_eq!(state.sync(200), vec![IdleEvent::Idled(id)]);
        assert_eq!(state.note_activity(200), vec![IdleEvent::Resumed(id)]);
        assert_eq!(state.sync(200), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn different_timeouts_idle_in_deadline_order() {
        let mut state = IdleState::default();
        let long = state.add_notification(0, C1, 300).unwrap();
        let short = state.add_notification(0, C1, 100).unwrap();
        let mid = state.add_notification(0, C2, 200).unwrap();
        assert_eq!(state.next_deadline_ms(), Some(100));
        assert!(state.sync(99).is_empty());
        assert_eq!(state.sync(100), vec![IdleEvent::Idled(short)]);
        assert_eq!(state.sync(200), vec![IdleEvent::Idled(mid)]);
        assert_eq!(state.sync(299), Vec::<IdleEvent>::new());
        assert_eq!(state.sync(300), vec![IdleEvent::Idled(long)]);
        assert_eq!(state.sync(500), Vec::<IdleEvent>::new());

        // A single late sync emits due records ordered by deadline then id.
        let mut late = IdleState::default();
        let late_long = late.add_notification(0, C1, 300).unwrap();
        let late_short = late.add_notification(100, C1, 50).unwrap();
        assert_eq!(
            late.sync(400),
            vec![IdleEvent::Idled(late_short), IdleEvent::Idled(late_long)]
        );
    }

    #[test]
    fn activity_before_deadline_restarts_timeout_without_events() {
        let mut state = IdleState::default();
        let id = state.add_notification(0, C1, 100).unwrap();
        assert_eq!(state.note_activity(50), Vec::<IdleEvent>::new());
        assert_eq!(state.last_activity_ms(), 50);
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 150);
        assert!(state.sync(100).is_empty());
        assert!(state.sync(149).is_empty());
        assert_eq!(state.sync(150), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn activity_after_idle_resumes_once_and_rearms() {
        let mut state = IdleState::default();
        let id = state.add_notification(0, C1, 100).unwrap();
        assert_eq!(state.sync(100), vec![IdleEvent::Idled(id)]);
        assert_eq!(state.note_activity(120), vec![IdleEvent::Resumed(id)]);
        assert_eq!(state.note_activity(121), Vec::<IdleEvent>::new());
        assert!(!state.notification(id).unwrap().is_idle());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 221);
        assert!(state.sync(150).is_empty());
        assert_eq!(state.sync(221), vec![IdleEvent::Idled(id)]);
        assert_eq!(state.sync(500), Vec::<IdleEvent>::new());
    }

    #[test]
    fn remove_notification_and_connection_drop_records() {
        let mut state = IdleState::default();
        let a = state.add_notification(0, C1, 100).unwrap();
        let b = state.add_notification(0, C1, 200).unwrap();
        assert!(state.notification(b).is_some());
        let c = state.add_notification(0, C2, 300).unwrap();
        assert!(state.remove_notification(a));
        assert!(!state.remove_notification(a));
        assert_eq!(state.notification_count(), 2);
        assert_eq!(state.remove_connection(C1), 1);
        assert_eq!(state.notification_count(), 1);
        assert_eq!(state.next_deadline_ms(), Some(300));
        assert_eq!(state.sync(300), vec![IdleEvent::Idled(c)]);
        assert_eq!(state.remove_connection(C2), 1);
        assert_eq!(state.notification_count(), 0);
        assert_eq!(state.next_deadline_ms(), None);
        assert!(state.sync(1000).is_empty());
        assert_eq!(state.remove_connection(C1), 0);
    }

    #[test]
    fn global_and_per_connection_bounds_reject_without_state() {
        let mut state = IdleState::default();
        for _ in 0..MAX_IDLE_NOTIFICATIONS_PER_CONNECTION {
            state.add_notification(0, C1, 1000).unwrap();
        }
        assert_eq!(
            state.add_notification(0, C1, 1000),
            Err(IdleAddError::ConnectionCapacity)
        );
        assert_eq!(
            state.connection_notification_count(C1),
            MAX_IDLE_NOTIFICATIONS_PER_CONNECTION
        );
        let connections = MAX_IDLE_NOTIFICATIONS / MAX_IDLE_NOTIFICATIONS_PER_CONNECTION;
        for connection in 2..=connections as u64 {
            for _ in 0..MAX_IDLE_NOTIFICATIONS_PER_CONNECTION {
                state
                    .add_notification(0, ConnectionId(connection), 1000)
                    .unwrap();
            }
        }
        assert_eq!(state.notification_count(), MAX_IDLE_NOTIFICATIONS);
        assert_eq!(
            state.add_notification(0, ConnectionId(99), 1000),
            Err(IdleAddError::GlobalCapacity)
        );
        assert_eq!(state.notification_count(), MAX_IDLE_NOTIFICATIONS);
    }

    #[test]
    fn deadline_arithmetic_saturates_without_panic() {
        let mut state = IdleState::default();
        let id = state.add_notification(u64::MAX - 5, C1, u32::MAX).unwrap();
        assert_eq!(state.notification(id).unwrap().deadline_ms(), u64::MAX);
        assert_eq!(state.note_activity(u64::MAX), Vec::<IdleEvent>::new());
        assert_eq!(state.sync(u64::MAX), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn inhibitor_suppresses_idle_and_release_restarts_full_timeout() {
        let mut state = IdleState::default();
        let id = state.add_notification(0, C1, 100).unwrap();
        let (inhibitor, events) = state.add_inhibitor(50, C1, skey(C1, 1), true).unwrap();
        assert!(events.is_empty());
        assert!(state.is_inhibited());
        assert_eq!(state.inhibitor_count(), 1);
        assert_eq!(state.inhibitor(inhibitor).unwrap().surface(), skey(C1, 1));
        assert!(state.inhibitor(inhibitor).unwrap().is_honored());
        assert!(state.notification(id).unwrap().is_suspended());
        assert_eq!(state.next_deadline_ms(), None);
        assert!(state.sync(100).is_empty());
        assert!(state.sync(1_000).is_empty());
        assert!(!state.notification(id).unwrap().is_idle());

        let (removed, events) = state.remove_inhibitor(1_000, inhibitor);
        assert!(removed);
        assert!(events.is_empty());
        assert!(!state.is_inhibited());
        assert!(!state.notification(id).unwrap().is_suspended());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 1_100);
        assert_eq!(state.next_deadline_ms(), Some(1_100));
        assert!(state.sync(1_099).is_empty());
        assert_eq!(state.sync(1_100), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn inhibitor_resumes_already_idle_notification_once() {
        let mut state = IdleState::default();
        let id = state.add_notification(0, C1, 100).unwrap();
        assert_eq!(state.sync(100), vec![IdleEvent::Idled(id)]);
        let (inhibitor, events) = state.add_inhibitor(150, C1, skey(C1, 1), true).unwrap();
        assert_eq!(events, vec![IdleEvent::Resumed(id)]);
        assert!(!state.notification(id).unwrap().is_idle());
        assert!(state.notification(id).unwrap().is_suspended());
        assert!(state.sync(500).is_empty());
        let (_, events) = state.remove_inhibitor(500, inhibitor);
        assert!(events.is_empty());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 600);
        assert!(state.sync(599).is_empty());
        assert_eq!(state.sync(600), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn input_idle_notification_ignores_inhibitor() {
        let mut state = IdleState::default();
        let normal = state.add_notification(0, C1, 100).unwrap();
        let input = state.add_input_notification(0, C1, 100).unwrap();
        assert!(state.notification(input).unwrap().ignores_inhibitor());
        let _ = state.add_inhibitor(10, C1, skey(C1, 1), true).unwrap();
        assert!(state.notification(normal).unwrap().is_suspended());
        assert!(!state.notification(input).unwrap().is_suspended());
        assert_eq!(state.next_deadline_ms(), Some(100));
        assert_eq!(state.sync(100), vec![IdleEvent::Idled(input)]);
        assert!(state.sync(500).is_empty());
        assert!(!state.notification(normal).unwrap().is_idle());
    }

    #[test]
    fn notification_created_while_inhibited_waits_for_release() {
        let mut state = IdleState::default();
        let (inhibitor, _) = state.add_inhibitor(0, C1, skey(C1, 1), true).unwrap();
        let id = state.add_notification(0, C1, 100).unwrap();
        assert!(state.notification(id).unwrap().is_suspended());
        assert_eq!(state.next_deadline_ms(), None);
        assert!(state.sync(1_000).is_empty());
        let (_, events) = state.remove_inhibitor(1_500, inhibitor);
        assert!(events.is_empty());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 1_600);
        assert!(state.sync(1_599).is_empty());
        assert_eq!(state.sync(1_600), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn activity_while_inhibited_resets_input_and_rearms_after_release() {
        let mut state = IdleState::default();
        let input = state.add_input_notification(0, C1, 100).unwrap();
        let normal = state.add_notification(0, C1, 100).unwrap();
        let (inhibitor, _) = state.add_inhibitor(10, C1, skey(C1, 1), true).unwrap();
        assert_eq!(state.note_activity(50), Vec::<IdleEvent>::new());
        assert_eq!(state.notification(input).unwrap().deadline_ms(), 150);
        assert_eq!(state.notification(normal).unwrap().deadline_ms(), 100);
        assert_eq!(state.sync(150), vec![IdleEvent::Idled(input)]);
        let (_, events) = state.remove_inhibitor(200, inhibitor);
        assert!(events.is_empty());
        assert_eq!(state.notification(normal).unwrap().deadline_ms(), 300);
        assert!(state.sync(299).is_empty());
        assert_eq!(state.sync(300), vec![IdleEvent::Idled(normal)]);
    }

    #[test]
    fn multiple_inhibitors_and_surfaces_release_only_when_last_honored() {
        let mut state = IdleState::default();
        let id = state.add_notification(0, C1, 100).unwrap();
        let first = state.add_inhibitor(0, C1, skey(C1, 1), true).unwrap().0;
        let second = state.add_inhibitor(0, C2, skey(C2, 1), true).unwrap().0;
        assert!(state.is_inhibited());
        let (removed, events) = state.remove_inhibitor(100, first);
        assert!(removed);
        assert!(events.is_empty());
        assert!(state.is_inhibited());
        assert_eq!(state.next_deadline_ms(), None);
        assert!(state.sync(1_000).is_empty());

        // Hiding the remaining surface's inhibitor releases the last honored
        // inhibitor; re-honoring re-suspends the notification.
        let (changed, events) = state.set_surface_honored(1_000, skey(C2, 1), false);
        assert!(changed);
        assert!(events.is_empty());
        assert!(!state.is_inhibited());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 1_100);
        let (changed, events) = state.set_surface_honored(1_050, skey(C2, 1), true);
        assert!(changed);
        assert!(events.is_empty());
        assert!(state.is_inhibited());
        assert!(state.notification(id).unwrap().is_suspended());
        let (removed, events) = state.remove_inhibitor(1_100, second);
        assert!(removed);
        assert!(events.is_empty());
        assert!(!state.is_inhibited());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 1_200);
        assert_eq!(state.sync(1_200), vec![IdleEvent::Idled(id)]);
    }

    #[test]
    fn honored_surface_toggle_resumes_and_reapplies_inhibitor() {
        let mut state = IdleState::default();
        let id = state.add_notification(0, C1, 100).unwrap();
        let (inhibitor, events) = state.add_inhibitor(0, C1, skey(C1, 1), false).unwrap();
        assert!(events.is_empty());
        assert!(!state.is_inhibited());
        assert_eq!(state.sync(100), vec![IdleEvent::Idled(id)]);

        let (changed, events) = state.set_surface_honored(150, skey(C1, 1), true);
        assert!(changed);
        assert_eq!(events, vec![IdleEvent::Resumed(id)]);
        assert!(state.is_inhibited());
        assert!(state.sync(500).is_empty());

        let (changed, events) = state.set_surface_honored(600, skey(C1, 1), false);
        assert!(changed);
        assert!(events.is_empty());
        assert_eq!(state.notification(id).unwrap().deadline_ms(), 700);
        assert!(state.sync(699).is_empty());
        assert_eq!(state.sync(700), vec![IdleEvent::Idled(id)]);
        assert!(state.inhibitor(inhibitor).is_some());
    }

    #[test]
    fn inhibitor_bounds_and_surface_connection_cleanup() {
        let mut state = IdleState::default();
        let mut first = 0;
        for n in 0..MAX_IDLE_INHIBITORS_PER_CONNECTION as u64 {
            let (id, _) = state.add_inhibitor(0, C1, skey(C1, n + 1), false).unwrap();
            if n == 0 {
                first = id;
            }
        }
        assert_eq!(
            state.connection_inhibitor_count(C1),
            MAX_IDLE_INHIBITORS_PER_CONNECTION
        );
        assert_eq!(
            state.add_inhibitor(0, C1, skey(C1, 99), false),
            Err(IdleInhibitError::ConnectionCapacity)
        );
        // Freed per-connection slot can be reused.
        let (removed, _) = state.remove_inhibitor(10, first);
        assert!(removed);
        assert!(state.add_inhibitor(0, C1, skey(C1, 100), false).is_ok());
        assert_eq!(
            state.connection_inhibitor_count(C1),
            MAX_IDLE_INHIBITORS_PER_CONNECTION
        );
        // Global bound across connections.
        let connections = MAX_IDLE_INHIBITORS / MAX_IDLE_INHIBITORS_PER_CONNECTION;
        for connection in 2..=connections as u64 {
            for n in 0..MAX_IDLE_INHIBITORS_PER_CONNECTION as u64 {
                state
                    .add_inhibitor(
                        0,
                        ConnectionId(connection),
                        skey(ConnectionId(connection), n + 1),
                        false,
                    )
                    .unwrap();
            }
        }
        assert_eq!(state.inhibitor_count(), MAX_IDLE_INHIBITORS);
        assert_eq!(
            state.add_inhibitor(0, ConnectionId(99), skey(ConnectionId(99), 1), false),
            Err(IdleInhibitError::GlobalCapacity)
        );
        // Surface destroy removes only matching records.
        let surface = skey(C1, 2);
        let (removed, _) = state.remove_inhibitors_for_surface(20, surface);
        assert_eq!(removed, 1);
        assert!(state.inhibitor_count() < MAX_IDLE_INHIBITORS);
        let before = state.inhibitor_count();
        let (removed, _) = state.remove_connection_inhibitors(30, C2);
        assert_eq!(removed, MAX_IDLE_INHIBITORS_PER_CONNECTION);
        assert_eq!(state.inhibitor_count(), before - removed);
        assert_eq!(state.remove_connection_inhibitors(40, C2).0, 0);
    }

    #[test]
    fn window_rule_inhibitor_suppresses_rearms_counts_and_surface_cleanup() {
        let mut state = IdleState::default();
        let normal = state.add_notification(0, C1, 100).unwrap();
        let input = state.add_input_notification(0, C2, 100).unwrap();
        assert_eq!(state.next_deadline_ms(), Some(100));
        let window = skey(C1, 40);
        let (changed, events) = state.set_window_inhibitors(0, &[window]);
        assert!(changed);
        assert!(events.is_empty());
        assert!(state.is_inhibited());
        assert_eq!(state.window_inhibitor_count(), 1);
        assert_eq!(state.inhibitor_count(), 1);
        assert!(state.notification(normal).unwrap().is_suspended());
        assert!(!state.notification(input).unwrap().is_suspended());
        assert!(state.sync(500).contains(&IdleEvent::Idled(input)));
        assert!(!state.sync(500).contains(&IdleEvent::Idled(normal)));
        assert_eq!(state.next_deadline_ms(), None);

        // Releasing the last window inhibitor re-arms a fresh full timeout.
        let (changed, events) = state.set_window_inhibitors(600, &[]);
        assert!(changed);
        assert!(events.is_empty());
        assert!(!state.is_inhibited());
        assert_eq!(state.window_inhibitor_count(), 0);
        assert_eq!(state.notification(normal).unwrap().deadline_ms(), 700);
        assert!(state.sync(699).is_empty());
        assert_eq!(state.sync(700), vec![IdleEvent::Idled(normal)]);
        // Re-inhibiting after expiry resumes once and holds the deadline.
        let (changed, events) = state.set_window_inhibitors(700, &[window, skey(C1, 41)]);
        assert!(changed);
        assert_eq!(events, vec![IdleEvent::Resumed(normal)]);
        assert_eq!(state.window_inhibitor_count(), 2);
        assert_eq!(state.inhibitor_count(), 2);
        assert!(state.sync(2_000).is_empty());
        let (removed, events) = state.remove_inhibitors_for_surface(2_000, window);
        assert_eq!(removed, 1);
        assert!(events.is_empty());
        assert!(state.is_inhibited(), "second window inhibitor remains");
        let (changed, events) = state.set_window_inhibitors(2_000, &[]);
        assert!(changed);
        assert!(events.is_empty());
        assert_eq!(state.notification(normal).unwrap().deadline_ms(), 2_100);
        assert_eq!(state.sync(2_100), vec![IdleEvent::Idled(normal)]);
        // Setting the same set is a no-op (no spurious events/state changes).
        assert_eq!(state.set_window_inhibitors(2_100, &[]), (false, Vec::new()));
    }
}
