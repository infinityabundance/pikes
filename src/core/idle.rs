//! Pure deterministic `ext-idle-notify-v1` state machine.
//!
//! This module contains no protocol objects, clocks, threads, descriptors or
//! unsafe code. The authority supplies monotonic millisecond timestamps; every
//! transition is a bounded scan over at most `MAX_IDLE_NOTIFICATIONS` records.
//!
//! Semantics (see `docs/contracts.md` §63):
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

#![deny(unsafe_code)]

use crate::core::ConnectionId;

/// Global bound on live idle notification records across every connection.
pub const MAX_IDLE_NOTIFICATIONS: usize = 64;
/// Per-connection bound on live idle notification records.
pub const MAX_IDLE_NOTIFICATIONS_PER_CONNECTION: usize = 16;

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
    idle: bool,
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

    /// Whether the notification has emitted `idled` and not yet `resumed`.
    pub fn is_idle(&self) -> bool {
        self.idle
    }

    /// Current absolute monotonic deadline in milliseconds.
    pub fn deadline_ms(&self) -> u64 {
        self.deadline_ms
    }
}

/// Why a notification creation was refused (fail closed, no state added).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleAddError {
    GlobalCapacity,
    ConnectionCapacity,
}

/// Pure authority-owned idle notification state.
#[derive(Debug, Default)]
pub struct IdleState {
    notifications: Vec<IdleNotification>,
    next_id: u64,
    last_activity_ms: u64,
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

    /// Create a notification starting from `now_ms`. Over-bound requests fail
    /// closed without adding state.
    pub fn add_notification(
        &mut self,
        now_ms: u64,
        connection: ConnectionId,
        timeout_ms: u32,
    ) -> Result<u64, IdleAddError> {
        if self.notifications.len() >= MAX_IDLE_NOTIFICATIONS {
            return Err(IdleAddError::GlobalCapacity);
        }
        if self.connection_notification_count(connection) >= MAX_IDLE_NOTIFICATIONS_PER_CONNECTION {
            return Err(IdleAddError::ConnectionCapacity);
        }
        let id = self.next_id.wrapping_add(1).max(1);
        self.next_id = id;
        self.notifications.push(IdleNotification {
            id,
            connection,
            timeout_ms,
            idle: false,
            deadline_ms: now_ms.saturating_add(u64::from(timeout_ms)),
        });
        Ok(id)
    }

    /// Drop one notification; returns whether it existed. Used by notification
    /// destroy and manager/connection cleanup.
    pub fn remove_notification(&mut self, id: u64) -> bool {
        let before = self.notifications.len();
        self.notifications.retain(|record| record.id != id);
        self.notifications.len() != before
    }

    /// Drop every notification owned by `connection`.
    pub fn remove_connection(&mut self, connection: ConnectionId) -> usize {
        let before = self.notifications.len();
        self.notifications
            .retain(|record| record.connection != connection);
        before - self.notifications.len()
    }

    /// Record genuine user activity at `now_ms`. Every idle notification emits
    /// one `resumed`; every notification's timeout restarts from the activity
    /// timestamp.
    pub fn note_activity(&mut self, now_ms: u64) -> Vec<IdleEvent> {
        let now_ms = now_ms.max(self.last_activity_ms);
        self.last_activity_ms = now_ms;
        let mut events = Vec::new();
        for record in &mut self.notifications {
            record.deadline_ms = now_ms.saturating_add(u64::from(record.timeout_ms));
            if record.idle {
                record.idle = false;
                events.push(IdleEvent::Resumed(record.id));
            }
        }
        events
    }

    /// Emit `idled` for every active notification whose deadline elapsed at
    /// `now_ms`. Never emits a duplicate `idled`.
    pub fn sync(&mut self, now_ms: u64) -> Vec<IdleEvent> {
        let mut due: Vec<usize> = self
            .notifications
            .iter()
            .enumerate()
            .filter(|(_, record)| !record.idle && record.deadline_ms <= now_ms)
            .map(|(index, _)| index)
            .collect();
        due.sort_unstable_by_key(|&index| {
            let record = &self.notifications[index];
            (record.deadline_ms, record.id)
        });
        let mut events = Vec::with_capacity(due.len());
        for index in due {
            let record = &mut self.notifications[index];
            if !record.idle && record.deadline_ms <= now_ms {
                record.idle = true;
                events.push(IdleEvent::Idled(record.id));
            }
        }
        events
    }

    /// Earliest deadline among active (not yet idle) notifications.
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.notifications
            .iter()
            .filter(|record| !record.idle)
            .map(|record| record.deadline_ms)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C1: ConnectionId = ConnectionId(1);
    const C2: ConnectionId = ConnectionId(2);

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
}
