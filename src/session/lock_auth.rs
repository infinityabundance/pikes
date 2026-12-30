//! Trusted-locker identity and authenticated takeover helpers (D49).
//! Extracted from the session authority orchestration module; pure state plus
//! bounded `/proc/<pid>/exe` checks, no renderer/DRM types or blocking waits.

use super::trust::peer_matches_trusted_executable;
use super::*;

/// Lock-request peer admission policy: the explicit trusted-locker executable
/// allowlist (and same-uid `/proc/<pid>/exe` check) is always required. The
/// private lock channel satisfies channel admission alone; the ordinary
/// Wayland socket additionally requires the peer to belong to the live marked
/// session-exec locker-launcher process group.
fn lock_peer_admitted(
    channel_trusted: bool,
    executable_trusted: bool,
    in_marked_session_group: bool,
) -> bool {
    executable_trusted && (channel_trusted || in_marked_session_group)
}

impl SessionState {
    pub(super) fn peer_is_trusted_locker(&self, pid_raw: i32, uid: u32) -> bool {
        peer_matches_trusted_executable(&self.config.trusted_lockers, pid_raw, uid)
    }

    /// True only when the peer PID's process group (`/proc/<pid>/stat` field 5)
    /// equals the live session-exec child explicitly marked as the
    /// locker-launcher role. Any `/proc`/parse error, dead/stale role group or
    /// absent mark fails closed.
    fn peer_in_locker_launcher_group(&self, pid_raw: i32) -> bool {
        let Some(pgrp) = super::trust::peer_process_group(pid_raw) else {
            return false;
        };
        self.session_exec.has_live_locker_group(pgrp)
    }

    pub(super) fn quarantine_blocks_lock_acceptance(&self) -> bool {
        if self.config.in_process_presenter {
            return false;
        }
        if self.worker.retired.len() >= MAX_RETIRED_WORKERS {
            return true;
        }
        if self.needs_lock_fence() && self.worker.retired.len() + 1 >= MAX_RETIRED_WORKERS {
            return true;
        }
        false
    }

    pub(super) fn prune_takeover_state(&mut self, now: Instant) {
        self.lock_takeover_challenges
            .retain(|challenge| now <= challenge.deadline);
        if self.lock_takeover_challenges.len() > MAX_TAKEOVER_CHALLENGES {
            let excess = self.lock_takeover_challenges.len() - MAX_TAKEOVER_CHALLENGES;
            self.lock_takeover_challenges.drain(..excess);
        }
        self.lock_takeover_authorizations
            .retain(|authorization| now <= authorization.deadline);
        if self.lock_takeover_authorizations.len() > MAX_TAKEOVER_AUTHORIZATIONS {
            let excess = self.lock_takeover_authorizations.len() - MAX_TAKEOVER_AUTHORIZATIONS;
            self.lock_takeover_authorizations.drain(..excess);
        }
    }

    fn has_takeover_authorization(&self, pid: u32, uid: u32, now: Instant) -> bool {
        self.lock_takeover_authorizations
            .iter()
            .any(|authorization| {
                authorization.pid == pid
                    && authorization.uid == uid
                    && now <= authorization.deadline
            })
    }

    fn consume_takeover_authorization(&mut self, pid: u32, uid: u32, now: Instant) -> bool {
        let Some(index) = self
            .lock_takeover_authorizations
            .iter()
            .position(|authorization| {
                authorization.pid == pid
                    && authorization.uid == uid
                    && now <= authorization.deadline
            })
        else {
            return false;
        };
        self.lock_takeover_authorizations.remove(index);
        true
    }

    /// Decide a session-lock request from verified peer identity/channel and
    /// current fail-closed lock state. Consumes a one-shot takeover
    /// authorization only when a takeover is actually accepted.
    pub(super) fn lock_request_decision(
        &mut self,
        channel_trusted: bool,
        pid_raw: i32,
        uid: u32,
        connection: ConnectionId,
    ) -> LockRequestDecision {
        let now = Instant::now();
        self.prune_takeover_state(now);
        let phase = self.lock_phase;
        self.session_exec.reap();
        let executable_trusted = self.peer_is_trusted_locker(pid_raw, uid);
        let in_marked_session_group =
            !channel_trusted && self.peer_in_locker_launcher_group(pid_raw);
        let trusted =
            lock_peer_admitted(channel_trusted, executable_trusted, in_marked_session_group);
        if !trusted {
            // Untrusted/bad-policy requests never change state or counters that
            // imply authorization; rejection accounting is recorded by caller.
            return LockRequestDecision::RejectUnauthorized;
        }
        if pid_raw <= 0 {
            return LockRequestDecision::RejectUnauthorized;
        }
        match phase {
            SessionLockPhase::Unlocked => {
                if self.quarantine_blocks_lock_acceptance() {
                    LockRequestDecision::RejectQuarantine
                } else {
                    LockRequestDecision::AcceptNew
                }
            }
            SessionLockPhase::Engaging | SessionLockPhase::Locked => {
                LockRequestDecision::RejectBusy
            }
            SessionLockPhase::Lost => {
                if self.lock_lost_owner_connection == Some(connection) {
                    return LockRequestDecision::RejectUnauthorized;
                }
                let pid = pid_raw as u32;
                if !self.has_takeover_authorization(pid, uid, now) {
                    return LockRequestDecision::RejectTakeoverUnauthorized;
                }
                if self.quarantine_blocks_lock_acceptance() {
                    return LockRequestDecision::RejectQuarantine;
                }
                if self.consume_takeover_authorization(pid, uid, now) {
                    LockRequestDecision::AcceptTakeover
                } else {
                    LockRequestDecision::RejectTakeoverUnauthorized
                }
            }
        }
    }

    pub(super) fn reject_lock_request(
        &mut self,
        connection: ConnectionId,
        decision: LockRequestDecision,
    ) {
        self.lock_rejected_requests = self.lock_rejected_requests.saturating_add(1);
        let event = match decision {
            LockRequestDecision::RejectUnauthorized => {
                self.lock_rejected_unauthorized = self.lock_rejected_unauthorized.saturating_add(1);
                self.set_last_error("session lock request rejected: untrusted locker");
                crate::core::journal::LockEventKind::RejectedUnauthorized
            }
            LockRequestDecision::RejectTakeoverUnauthorized => {
                self.lock_takeover_rejected_auth =
                    self.lock_takeover_rejected_auth.saturating_add(1);
                self.set_last_error(
                    "session lock request rejected: authenticated trusted takeover required",
                );
                crate::core::journal::LockEventKind::TakeoverRejected
            }
            LockRequestDecision::RejectQuarantine => {
                self.lock_rejected_quarantine = self.lock_rejected_quarantine.saturating_add(1);
                self.set_last_error(
                    "session lock request rejected: retired worker quarantine full",
                );
                crate::core::journal::LockEventKind::RejectedQuarantine
            }
            _ => {
                self.set_last_error("session lock request rejected: session already locked");
                crate::core::journal::LockEventKind::RejectedSecond
            }
        };
        self.bump_state_generation();
        self.record_journal(JournalEvent::SessionLock {
            event,
            connection: connection.0,
            count: self.lock_rejected_requests.min(u32::MAX as u64) as u32,
        });
    }

    pub(super) fn control_peer_is_trusted(&self, peer: Option<ControlPeer>) -> Option<ControlPeer> {
        let peer = peer?;
        if peer.trusted_locker && self.peer_is_trusted_locker(peer.pid, peer.uid) {
            Some(peer)
        } else {
            None
        }
    }

    pub(super) fn issue_takeover_challenge(&mut self, peer: Option<ControlPeer>) -> String {
        let now = Instant::now();
        let Some(peer) = self.control_peer_is_trusted(peer) else {
            self.lock_takeover_rejected_auth = self.lock_takeover_rejected_auth.saturating_add(1);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::TakeoverRejected,
                connection: 0,
                count: self.lock_takeover_rejected_auth.min(u32::MAX as u64) as u32,
            });
            return "err unauthorized trusted locker\n".to_string();
        };
        if self.lock_phase != SessionLockPhase::Lost {
            return "err no lost locked session\n".to_string();
        }
        self.prune_takeover_state(now);
        let nonce = self.lock_takeover_nonce_next.max(1);
        self.lock_takeover_nonce_next = nonce.saturating_add(1);
        let pid = peer.pid.max(0) as u32;
        self.lock_takeover_challenges.retain(|c| c.pid != pid);
        if self.lock_takeover_challenges.len() >= MAX_TAKEOVER_CHALLENGES {
            self.lock_takeover_challenges.remove(0);
        }
        self.lock_takeover_challenges.push(TakeoverChallenge {
            nonce,
            pid,
            uid: peer.uid,
            deadline: now + TAKEOVER_TTL,
        });
        self.lock_takeover_challenge_count = self.lock_takeover_challenge_count.saturating_add(1);
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::TakeoverChallenge,
            connection: 0,
            count: self.lock_takeover_challenges.len() as u32,
        });
        self.bump_state_generation();
        format!("ok nonce={nonce}\n")
    }

    pub(super) fn authorize_takeover(&mut self, peer: Option<ControlPeer>, nonce: u64) -> String {
        let now = Instant::now();
        let Some(peer) = self.control_peer_is_trusted(peer) else {
            self.lock_takeover_rejected_auth = self.lock_takeover_rejected_auth.saturating_add(1);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::TakeoverRejected,
                connection: 0,
                count: self.lock_takeover_rejected_auth.min(u32::MAX as u64) as u32,
            });
            return "err unauthorized trusted locker\n".to_string();
        };
        if self.lock_phase != SessionLockPhase::Lost {
            return "err no lost locked session\n".to_string();
        }
        self.prune_takeover_state(now);
        let pid = peer.pid.max(0) as u32;
        // One-shot: any authorize attempt consumes this peer's outstanding
        // challenge, so wrong/duplicate/replayed nonces cannot be retried.
        let matched = self.lock_takeover_challenges.iter().any(|challenge| {
            challenge.pid == pid
                && challenge.uid == peer.uid
                && challenge.nonce == nonce
                && now <= challenge.deadline
        });
        self.lock_takeover_challenges.retain(|c| c.pid != pid);
        if !matched {
            self.lock_takeover_rejected_auth = self.lock_takeover_rejected_auth.saturating_add(1);
            self.record_journal(JournalEvent::SessionLock {
                event: crate::core::journal::LockEventKind::TakeoverRejected,
                connection: 0,
                count: self.lock_takeover_rejected_auth.min(u32::MAX as u64) as u32,
            });
            self.bump_state_generation();
            return "err invalid or expired takeover nonce\n".to_string();
        }
        self.lock_takeover_authorizations.retain(|a| a.pid != pid);
        if self.lock_takeover_authorizations.len() >= MAX_TAKEOVER_AUTHORIZATIONS {
            self.lock_takeover_authorizations.remove(0);
        }
        self.lock_takeover_authorizations
            .push(TakeoverAuthorization {
                pid,
                uid: peer.uid,
                deadline: now + TAKEOVER_TTL,
            });
        self.lock_takeover_authorized_count = self.lock_takeover_authorized_count.saturating_add(1);
        self.record_journal(JournalEvent::SessionLock {
            event: crate::core::journal::LockEventKind::TakeoverAuthorized,
            connection: 0,
            count: self.lock_takeover_authorizations.len() as u32,
        });
        self.bump_state_generation();
        "ok authorized\n".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::lock_peer_admitted;

    #[test]
    fn lock_peer_admission_policy_matrix() {
        // Ordinary socket: allowlisted executable outside the marked group is
        // rejected; a marked group with a non-allowlisted executable is
        // rejected; empty/default-deny allowlists arrive here as
        // executable_trusted=false; wrong-uid and stale/dead marked groups
        // arrive as false factors from the /proc and session-role helpers.
        assert!(!lock_peer_admitted(false, false, false));
        assert!(!lock_peer_admitted(false, true, false));
        assert!(!lock_peer_admitted(false, false, true));
        assert!(lock_peer_admitted(false, true, true));
        // Private trusted-locker channel keeps existing channel+allowlist
        // behavior (no session-group requirement).
        assert!(lock_peer_admitted(true, true, false));
        assert!(!lock_peer_admitted(true, false, false));
        assert!(!lock_peer_admitted(true, false, true));
    }
}
