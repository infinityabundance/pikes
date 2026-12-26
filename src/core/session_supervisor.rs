//! Pure deterministic session-supervisor policy (P0 safe fallback/rollback).
//!
//! This module contains no clocks, IO, process handles, sockets, descriptors,
//! renderer handles or unsafe code. The separate `pikes session-supervisor`
//! process feeds bounded observations (process exit, readiness/status samples,
//! fallback health) with monotonic millisecond timestamps and executes the
//! returned closed `SupervisorDecision` values.
//!
//! Policy summary (documented in `docs/contracts.md` §30 and D56):
//! - The supervisor launches a fresh Pikes authority in a private runtime dir
//!   and monitors process exit, bounded startup readiness via the existing
//!   control socket and periodic lock-state samples.
//! - An authority failure is recoverable only while the failing authority
//!   instance itself was last observed `Unlocked` within
//!   `UNLOCKED_FRESHNESS_MS`. Startup failures before any valid status, failed
//!   probes, locked/engaging/lost states and stale unlocked observations are
//!   fail-closed: they never restart an unlocked session and never launch a
//!   fallback session; the decision is `AuthRequired` (trusted authentication
//!   path).
//! - Confirmed-unlocked authority failures are counted in a fixed-capacity
//!   failure ring. Fewer than `AUTHORITY_MAX_FAILURES` failures within
//!   `AUTHORITY_FAILURE_WINDOW_MS` restart the authority with fresh runtime
//!   state. Reaching the threshold is an unrecoverable authority: if a fallback
//!   is configured it is launched once (`FALLBACK_MAX_ATTEMPTS = 1`) with fresh
//!   session state; otherwise the decision is `AuthRequired`.
//! - A fallback that fails to start or pass its bounded health check rolls back
//!   once (`ROLLBACK_MAX_ATTEMPTS = 1`) to a fresh Pikes authority. If the
//!   rollback also fails, the terminal decision is `AuthRequired` with explicit
//!   evidence. There is no unbounded loop and no fallback re-entry.
//! - Every transition/decision is recorded in a fixed-capacity bounded
//!   receipt ring (`RECEIPT_CAPACITY`).
#![deny(unsafe_code)]

/// Consecutive/in-window confirmed-unlocked authority failures that mark the
/// authority unrecoverable.
pub const AUTHORITY_MAX_FAILURES: u32 = 3;
/// Sliding monotonic window for the authority failure budget (60 s).
pub const AUTHORITY_FAILURE_WINDOW_MS: u64 = 60_000;
/// Fixed capacity of the recent authority-failure timestamp ring.
pub const AUTHORITY_FAILURE_RING_CAPACITY: usize = 8;
/// Default bounded wait for the first successful `status` handshake.
pub const AUTHORITY_START_TIMEOUT_MS: u64 = 10_000;
/// Default interval between authority health/status samples.
pub const AUTHORITY_PROBE_INTERVAL_MS: u64 = 200;
/// Default bounded read/write timeout for a status probe.
pub const AUTHORITY_PROBE_TIMEOUT_MS: u64 = 1_000;
/// A last confirmed `Unlocked` observation older than this at failure time is
/// treated as uncertain (fail-closed trusted authentication).
pub const UNLOCKED_FRESHNESS_MS: u64 = 2_000;
/// Independent fallback session attempts (never loops/re-enters).
pub const FALLBACK_MAX_ATTEMPTS: u32 = 1;
/// Default bounded wait for a fallback session readiness/health contract.
pub const FALLBACK_START_TIMEOUT_MS: u64 = 10_000;
/// Default alive-through-grace health window when no readiness file is
/// configured for the fallback session.
pub const FALLBACK_HEALTH_GRACE_MS: u64 = 500;
/// Fresh Pikes rollback attempts after a failed fallback.
pub const ROLLBACK_MAX_ATTEMPTS: u32 = 1;
/// Fixed capacity of the bounded supervisor receipt/journal ring.
pub const RECEIPT_CAPACITY: usize = 64;

/// Last authoritative session lock state observed from the authority status
/// handshake. Anything other than `Unlocked` is ineligible for fallback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthoritativeLockState {
    Unknown,
    Unlocked,
    Engaging,
    Locked,
    Lost,
}

impl AuthoritativeLockState {
    /// Parse the authority's closed `lock_phase=` label. Missing or unknown
    /// values map to `Unknown` (fail-closed).
    pub fn from_label(label: &str) -> Self {
        match label {
            "unlocked" => Self::Unlocked,
            "engaging" => Self::Engaging,
            "locked" => Self::Locked,
            "lost" => Self::Lost,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Unlocked => "unlocked",
            Self::Engaging => "engaging",
            Self::Locked => "locked",
            Self::Lost => "lost",
        }
    }

    /// Only an explicitly confirmed `Unlocked` session may use the independent
    /// fallback path.
    pub fn fallback_eligible(self) -> bool {
        matches!(self, Self::Unlocked)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorPhase {
    Idle,
    AuthorityStarting,
    AuthorityRunning,
    FallbackStarting,
    FallbackRunning,
    AuthRequired,
    Completed,
}

impl SupervisorPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::AuthorityStarting => "authority_starting",
            Self::AuthorityRunning => "authority_running",
            Self::FallbackStarting => "fallback_starting",
            Self::FallbackRunning => "fallback_running",
            Self::AuthRequired => "auth_required",
            Self::Completed => "completed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorityRole {
    Primary,
    Rollback,
}

impl AuthorityRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Rollback => "rollback",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    StartupFailed,
    StartupTimeout,
    Exit,
    ProbeFailed,
}

impl FailureKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::StartupFailed => "startup_failed",
            Self::StartupTimeout => "startup_timeout",
            Self::Exit => "exit",
            Self::ProbeFailed => "probe_failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthReason {
    StartupUncertain,
    SessionEngaging,
    SessionLocked,
    SessionLost,
    SessionStateUnknown,
    ProbeUncertain,
    UnlockedObservationStale,
    UnknownStatus,
    FallbackNotConfigured,
    FallbackFailed,
    RollbackFailed,
}

impl AuthReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::StartupUncertain => "startup_uncertain",
            Self::SessionEngaging => "session_engaging",
            Self::SessionLocked => "session_locked",
            Self::SessionLost => "session_lost",
            Self::SessionStateUnknown => "session_state_unknown",
            Self::ProbeUncertain => "probe_uncertain",
            Self::UnlockedObservationStale => "unlocked_observation_stale",
            Self::UnknownStatus => "unknown_status",
            Self::FallbackNotConfigured => "fallback_not_configured",
            Self::FallbackFailed => "fallback_failed",
            Self::RollbackFailed => "rollback_failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionReason {
    AuthorityExited,
    FallbackExited,
    RollbackExited,
}

impl CompletionReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::AuthorityExited => "authority_exited_clean",
            Self::FallbackExited => "fallback_exited_clean",
            Self::RollbackExited => "rollback_exited_clean",
        }
    }
}

/// Closed decision returned to the supervisor IO glue. `StartAuthority` always
/// requires a fresh private runtime directory (never reused state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorDecision {
    Continue,
    StartAuthority { attempt: u32, role: AuthorityRole },
    StartFallback { attempt: u32 },
    AuthRequired { reason: AuthReason },
    Complete { reason: CompletionReason },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    SupervisorStart,
    AuthorityStart,
    StatusUnlocked,
    StatusEngaging,
    StatusLocked,
    StatusLost,
    StatusUnknown,
    AuthorityFailure,
    AuthorityCleanExit,
    AuthorityRestart,
    FallbackStart,
    FallbackHealthy,
    FallbackFailed,
    FallbackCleanExit,
    RollbackStart,
    AuthRequired,
    Completed,
}

impl TransitionKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::SupervisorStart => "supervisor_start",
            Self::AuthorityStart => "authority_start",
            Self::StatusUnlocked => "status_unlocked",
            Self::StatusEngaging => "status_engaging",
            Self::StatusLocked => "status_locked",
            Self::StatusLost => "status_lost",
            Self::StatusUnknown => "status_unknown",
            Self::AuthorityFailure => "authority_failure",
            Self::AuthorityCleanExit => "authority_clean_exit",
            Self::AuthorityRestart => "authority_restart",
            Self::FallbackStart => "fallback_start",
            Self::FallbackHealthy => "fallback_healthy",
            Self::FallbackFailed => "fallback_failed",
            Self::FallbackCleanExit => "fallback_clean_exit",
            Self::RollbackStart => "rollback_start",
            Self::AuthRequired => "auth_required",
            Self::Completed => "completed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionRecord {
    pub kind: TransitionKind,
    pub attempt: u32,
    pub failures_in_window: u32,
    pub lock_state: AuthoritativeLockState,
    pub failure: Option<FailureKind>,
    pub auth_reason: Option<AuthReason>,
    pub completion: Option<CompletionReason>,
    pub now_ms: u64,
}

const EMPTY_TRANSITION: TransitionRecord = TransitionRecord {
    kind: TransitionKind::SupervisorStart,
    attempt: 0,
    failures_in_window: 0,
    lock_state: AuthoritativeLockState::Unknown,
    failure: None,
    auth_reason: None,
    completion: None,
    now_ms: 0,
};

/// Pure deterministic supervisor decision state.
#[derive(Clone, Debug)]
pub struct SessionSupervisor {
    phase: SupervisorPhase,
    fallback_configured: bool,
    max_authority_failures: u32,
    failure_window_ms: u64,
    unlocked_freshness_ms: u64,
    authority_role: AuthorityRole,
    /// Primary authority starts performed (initial + restarts).
    authority_attempts: u32,
    rollback_attempts: u32,
    fallback_attempts: u32,
    rollback_used: bool,
    fallback_used: bool,
    fallback_healthy: bool,
    /// Fixed ring of recent confirmed-unlocked authority failure timestamps.
    failure_ring: [u64; AUTHORITY_FAILURE_RING_CAPACITY],
    failure_ring_len: usize,
    failure_ring_next: usize,
    /// Lock state observed for the *current* authority instance. Reset to
    /// `Unknown` at every fresh authority start.
    attempt_state: AuthoritativeLockState,
    attempt_unlocked_at: Option<u64>,
    last_lock_state: AuthoritativeLockState,
    last_auth_reason: Option<AuthReason>,
    last_completion: Option<CompletionReason>,
    receipt: [TransitionRecord; RECEIPT_CAPACITY],
    receipt_len: usize,
    transitions: u64,
}

impl SessionSupervisor {
    pub fn new(fallback_configured: bool) -> Self {
        Self {
            phase: SupervisorPhase::Idle,
            fallback_configured,
            max_authority_failures: AUTHORITY_MAX_FAILURES,
            failure_window_ms: AUTHORITY_FAILURE_WINDOW_MS,
            unlocked_freshness_ms: UNLOCKED_FRESHNESS_MS,
            authority_role: AuthorityRole::Primary,
            authority_attempts: 0,
            rollback_attempts: 0,
            fallback_attempts: 0,
            rollback_used: false,
            fallback_used: false,
            fallback_healthy: false,
            failure_ring: [0; AUTHORITY_FAILURE_RING_CAPACITY],
            failure_ring_len: 0,
            failure_ring_next: 0,
            attempt_state: AuthoritativeLockState::Unknown,
            attempt_unlocked_at: None,
            last_lock_state: AuthoritativeLockState::Unknown,
            last_auth_reason: None,
            last_completion: None,
            receipt: [EMPTY_TRANSITION; RECEIPT_CAPACITY],
            receipt_len: 0,
            transitions: 0,
        }
    }

    /// Testable constructor with explicit bounded thresholds.
    pub fn with_policy(
        fallback_configured: bool,
        max_authority_failures: u32,
        failure_window_ms: u64,
        unlocked_freshness_ms: u64,
    ) -> Self {
        let mut policy = Self::new(fallback_configured);
        policy.max_authority_failures = max_authority_failures.max(1);
        policy.failure_window_ms = failure_window_ms.max(1);
        policy.unlocked_freshness_ms = unlocked_freshness_ms.max(1);
        policy
    }

    pub fn phase(&self) -> SupervisorPhase {
        self.phase
    }

    pub fn fallback_configured(&self) -> bool {
        self.fallback_configured
    }

    pub fn max_authority_failures(&self) -> u32 {
        self.max_authority_failures
    }

    pub fn failure_window_ms(&self) -> u64 {
        self.failure_window_ms
    }

    pub fn unlocked_freshness_ms(&self) -> u64 {
        self.unlocked_freshness_ms
    }

    pub fn failure_ring_capacity(&self) -> usize {
        AUTHORITY_FAILURE_RING_CAPACITY
    }

    pub fn receipt_capacity(&self) -> usize {
        RECEIPT_CAPACITY
    }

    pub fn authority_role(&self) -> AuthorityRole {
        self.authority_role
    }

    /// Primary authority starts performed (initial + restarts).
    pub fn authority_attempts(&self) -> u32 {
        self.authority_attempts
    }

    pub fn rollback_attempts(&self) -> u32 {
        self.rollback_attempts
    }

    pub fn total_authority_attempts(&self) -> u32 {
        self.authority_attempts
            .saturating_add(self.rollback_attempts)
    }

    pub fn fallback_attempts(&self) -> u32 {
        self.fallback_attempts
    }

    pub fn fallback_used(&self) -> bool {
        self.fallback_used
    }

    pub fn fallback_healthy(&self) -> bool {
        self.fallback_healthy
    }

    pub fn rollback_used(&self) -> bool {
        self.rollback_used
    }

    pub fn last_lock_state(&self) -> AuthoritativeLockState {
        self.last_lock_state
    }

    pub fn last_auth_reason(&self) -> Option<AuthReason> {
        self.last_auth_reason
    }

    pub fn last_completion(&self) -> Option<CompletionReason> {
        self.last_completion
    }

    pub fn transitions(&self) -> u64 {
        self.transitions
    }

    pub fn receipt_len(&self) -> usize {
        self.receipt_len
    }

    pub fn receipt_entries(&self) -> &[TransitionRecord] {
        &self.receipt[..self.receipt_len]
    }

    /// Count recent eligible authority failure timestamps still inside the
    /// sliding window ending at `now_ms`. Pure and bounded by the fixed ring.
    pub fn failures_in_window(&self, now_ms: u64) -> u32 {
        let mut count = 0u32;
        for index in 0..self.failure_ring_len {
            let timestamp = self.failure_ring[index];
            if now_ms.saturating_sub(timestamp) <= self.failure_window_ms {
                count = count.saturating_add(1);
            }
        }
        count
    }

    fn record_failure_timestamp(&mut self, now_ms: u64) {
        self.failure_ring[self.failure_ring_next] = now_ms;
        self.failure_ring_next = (self.failure_ring_next + 1) % AUTHORITY_FAILURE_RING_CAPACITY;
        if self.failure_ring_len < AUTHORITY_FAILURE_RING_CAPACITY {
            self.failure_ring_len += 1;
        }
    }

    fn record(
        &mut self,
        kind: TransitionKind,
        failure: Option<FailureKind>,
        auth_reason: Option<AuthReason>,
        completion: Option<CompletionReason>,
        now_ms: u64,
    ) {
        let rec = TransitionRecord {
            kind,
            attempt: self
                .authority_attempts
                .saturating_add(self.rollback_attempts),
            failures_in_window: self.failures_in_window(now_ms),
            lock_state: self.last_lock_state,
            failure,
            auth_reason,
            completion,
            now_ms,
        };
        if self.receipt_len < RECEIPT_CAPACITY {
            self.receipt[self.receipt_len] = rec;
            self.receipt_len += 1;
        } else {
            self.receipt.copy_within(1..RECEIPT_CAPACITY, 0);
            self.receipt[RECEIPT_CAPACITY - 1] = rec;
        }
        self.transitions = self.transitions.saturating_add(1);
    }

    fn enter_auth(&mut self, reason: AuthReason, now_ms: u64) -> SupervisorDecision {
        self.phase = SupervisorPhase::AuthRequired;
        self.last_auth_reason = Some(reason);
        self.record(
            TransitionKind::AuthRequired,
            None,
            Some(reason),
            None,
            now_ms,
        );
        SupervisorDecision::AuthRequired { reason }
    }

    fn enter_complete(&mut self, reason: CompletionReason, now_ms: u64) -> SupervisorDecision {
        self.phase = SupervisorPhase::Completed;
        self.last_completion = Some(reason);
        self.record(TransitionKind::Completed, None, None, Some(reason), now_ms);
        SupervisorDecision::Complete { reason }
    }

    fn reset_attempt_state(&mut self) {
        self.attempt_state = AuthoritativeLockState::Unknown;
        self.attempt_unlocked_at = None;
        self.last_lock_state = AuthoritativeLockState::Unknown;
    }

    /// Start supervision with a fresh primary authority attempt.
    pub fn start(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::Idle {
            return SupervisorDecision::Continue;
        }
        self.authority_role = AuthorityRole::Primary;
        self.authority_attempts = 1;
        self.reset_attempt_state();
        self.phase = SupervisorPhase::AuthorityStarting;
        self.record(TransitionKind::SupervisorStart, None, None, None, now_ms);
        self.record(TransitionKind::AuthorityStart, None, None, None, now_ms);
        SupervisorDecision::StartAuthority {
            attempt: 1,
            role: AuthorityRole::Primary,
        }
    }

    /// Record one successful authority status observation for the current
    /// authority instance. Any malformed/unknown lock state fails closed.
    pub fn on_authority_status(
        &mut self,
        lock_state: AuthoritativeLockState,
        now_ms: u64,
    ) -> SupervisorDecision {
        if self.phase != SupervisorPhase::AuthorityStarting
            && self.phase != SupervisorPhase::AuthorityRunning
        {
            return SupervisorDecision::Continue;
        }
        if lock_state == AuthoritativeLockState::Unknown {
            self.attempt_state = AuthoritativeLockState::Unknown;
            self.attempt_unlocked_at = None;
            self.last_lock_state = AuthoritativeLockState::Unknown;
            self.record(TransitionKind::StatusUnknown, None, None, None, now_ms);
            return self.enter_auth(AuthReason::UnknownStatus, now_ms);
        }
        let changed =
            self.attempt_state != lock_state || self.phase == SupervisorPhase::AuthorityStarting;
        self.attempt_state = lock_state;
        self.last_lock_state = lock_state;
        if lock_state == AuthoritativeLockState::Unlocked {
            self.attempt_unlocked_at = Some(now_ms);
        } else {
            self.attempt_unlocked_at = None;
        }
        self.phase = SupervisorPhase::AuthorityRunning;
        if changed {
            let kind = match lock_state {
                AuthoritativeLockState::Unlocked => TransitionKind::StatusUnlocked,
                AuthoritativeLockState::Engaging => TransitionKind::StatusEngaging,
                AuthoritativeLockState::Locked => TransitionKind::StatusLocked,
                AuthoritativeLockState::Lost => TransitionKind::StatusLost,
                AuthoritativeLockState::Unknown => TransitionKind::StatusUnknown,
            };
            self.record(kind, None, None, None, now_ms);
        }
        SupervisorDecision::Continue
    }

    fn non_unlocked_auth_reason(
        &self,
        state: AuthoritativeLockState,
        kind: FailureKind,
    ) -> AuthReason {
        if self.authority_role == AuthorityRole::Rollback {
            return AuthReason::RollbackFailed;
        }
        match state {
            AuthoritativeLockState::Engaging => AuthReason::SessionEngaging,
            AuthoritativeLockState::Locked => AuthReason::SessionLocked,
            AuthoritativeLockState::Lost => AuthReason::SessionLost,
            AuthoritativeLockState::Unknown => {
                if self.authority_attempts <= 1
                    && matches!(
                        kind,
                        FailureKind::StartupFailed
                            | FailureKind::StartupTimeout
                            | FailureKind::Exit
                    )
                    && self.phase == SupervisorPhase::AuthorityStarting
                {
                    AuthReason::StartupUncertain
                } else {
                    AuthReason::SessionStateUnknown
                }
            }
            AuthoritativeLockState::Unlocked => AuthReason::SessionStateUnknown,
        }
    }

    /// Record a failed authority start/exit/probe for the current instance.
    pub fn on_authority_failure(&mut self, kind: FailureKind, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::AuthorityStarting
            && self.phase != SupervisorPhase::AuthorityRunning
        {
            return SupervisorDecision::Continue;
        }
        if kind == FailureKind::ProbeFailed {
            if self.attempt_state == AuthoritativeLockState::Unlocked {
                self.attempt_state = AuthoritativeLockState::Unknown;
                self.attempt_unlocked_at = None;
                self.last_lock_state = AuthoritativeLockState::Unknown;
                self.record(
                    TransitionKind::AuthorityFailure,
                    Some(kind),
                    None,
                    None,
                    now_ms,
                );
                return self.enter_auth(AuthReason::ProbeUncertain, now_ms);
            }
            if self.attempt_state == AuthoritativeLockState::Unknown {
                self.record(
                    TransitionKind::AuthorityFailure,
                    Some(kind),
                    None,
                    None,
                    now_ms,
                );
                return self.enter_auth(AuthReason::ProbeUncertain, now_ms);
            }
            let reason = self.non_unlocked_auth_reason(self.attempt_state, kind);
            self.record(
                TransitionKind::AuthorityFailure,
                Some(kind),
                None,
                None,
                now_ms,
            );
            return self.enter_auth(reason, now_ms);
        }
        // Probe-unrelated failures: the current instance's last observed lock
        // state (and for Unlocked, observation freshness) decides eligibility.
        let state = self.attempt_state;
        if state != AuthoritativeLockState::Unlocked {
            let reason = self.non_unlocked_auth_reason(state, kind);
            self.record(
                TransitionKind::AuthorityFailure,
                Some(kind),
                None,
                None,
                now_ms,
            );
            return self.enter_auth(reason, now_ms);
        }
        let fresh = self
            .attempt_unlocked_at
            .is_some_and(|observed| now_ms.saturating_sub(observed) <= self.unlocked_freshness_ms);
        if !fresh {
            self.attempt_state = AuthoritativeLockState::Unknown;
            self.attempt_unlocked_at = None;
            self.last_lock_state = AuthoritativeLockState::Unknown;
            self.record(
                TransitionKind::AuthorityFailure,
                Some(kind),
                None,
                None,
                now_ms,
            );
            return self.enter_auth(AuthReason::UnlockedObservationStale, now_ms);
        }
        // Rollback authority failures never restart or re-enter fallback.
        if self.authority_role == AuthorityRole::Rollback {
            self.record(
                TransitionKind::AuthorityFailure,
                Some(kind),
                None,
                None,
                now_ms,
            );
            return self.enter_auth(AuthReason::RollbackFailed, now_ms);
        }

        self.record_failure_timestamp(now_ms);
        let failures = self.failures_in_window(now_ms);
        self.record(
            TransitionKind::AuthorityFailure,
            Some(kind),
            None,
            None,
            now_ms,
        );
        if failures < self.max_authority_failures {
            self.authority_attempts = self.authority_attempts.saturating_add(1);
            self.reset_attempt_state();
            self.phase = SupervisorPhase::AuthorityStarting;
            self.record(TransitionKind::AuthorityRestart, None, None, None, now_ms);
            return SupervisorDecision::StartAuthority {
                attempt: self.authority_attempts,
                role: AuthorityRole::Primary,
            };
        }
        if self.fallback_configured
            && !self.fallback_used
            && self.fallback_attempts < FALLBACK_MAX_ATTEMPTS
        {
            self.fallback_used = true;
            self.fallback_attempts = self.fallback_attempts.saturating_add(1);
            self.fallback_healthy = false;
            self.phase = SupervisorPhase::FallbackStarting;
            self.record(TransitionKind::FallbackStart, None, None, None, now_ms);
            return SupervisorDecision::StartFallback {
                attempt: self.fallback_attempts,
            };
        }
        self.enter_auth(AuthReason::FallbackNotConfigured, now_ms)
    }

    /// Authority exited with success status. A session that had completed at
    /// least one valid status handshake ended cleanly; an exit before any
    /// status is a startup failure (fail-closed).
    pub fn on_authority_clean_exit(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::AuthorityStarting
            && self.phase != SupervisorPhase::AuthorityRunning
        {
            return SupervisorDecision::Continue;
        }
        if self.phase != SupervisorPhase::AuthorityRunning {
            return self.on_authority_failure(FailureKind::Exit, now_ms);
        }
        self.record(TransitionKind::AuthorityCleanExit, None, None, None, now_ms);
        let reason = match self.authority_role {
            AuthorityRole::Primary => CompletionReason::AuthorityExited,
            AuthorityRole::Rollback => CompletionReason::RollbackExited,
        };
        self.enter_complete(reason, now_ms)
    }

    /// Fallback start succeeded and its bounded health contract passed.
    pub fn on_fallback_healthy(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::FallbackStarting {
            return SupervisorDecision::Continue;
        }
        self.phase = SupervisorPhase::FallbackRunning;
        self.fallback_healthy = true;
        self.record(TransitionKind::FallbackHealthy, None, None, None, now_ms);
        SupervisorDecision::Continue
    }

    /// Fallback process exited successfully after its health check passed.
    pub fn on_fallback_clean_exit(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::FallbackRunning || !self.fallback_healthy {
            return self.on_fallback_failure(now_ms);
        }
        self.record(TransitionKind::FallbackCleanExit, None, None, None, now_ms);
        self.enter_complete(CompletionReason::FallbackExited, now_ms)
    }

    /// Fallback failed to start, failed its health contract within bounds, or
    /// exited unexpectedly. Bounded rollback to a fresh Pikes authority once.
    pub fn on_fallback_failure(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::FallbackStarting
            && self.phase != SupervisorPhase::FallbackRunning
        {
            return SupervisorDecision::Continue;
        }
        self.fallback_healthy = false;
        self.record(TransitionKind::FallbackFailed, None, None, None, now_ms);
        if self.rollback_used || self.rollback_attempts >= ROLLBACK_MAX_ATTEMPTS {
            return self.enter_auth(AuthReason::RollbackFailed, now_ms);
        }
        self.rollback_used = true;
        self.rollback_attempts = 1;
        self.authority_role = AuthorityRole::Rollback;
        self.reset_attempt_state();
        self.phase = SupervisorPhase::AuthorityStarting;
        self.record(TransitionKind::RollbackStart, None, None, None, now_ms);
        SupervisorDecision::StartAuthority {
            attempt: 1,
            role: AuthorityRole::Rollback,
        }
    }

    /// Fallback health contract timed out (no readiness within bound).
    pub fn on_fallback_timeout(&mut self, now_ms: u64) -> SupervisorDecision {
        self.on_fallback_failure(now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNLOCKED: AuthoritativeLockState = AuthoritativeLockState::Unlocked;

    fn started(fallback: bool) -> (SessionSupervisor, u64) {
        let mut sup = SessionSupervisor::new(fallback);
        assert_eq!(
            sup.start(0),
            SupervisorDecision::StartAuthority {
                attempt: 1,
                role: AuthorityRole::Primary
            }
        );
        (sup, 1)
    }

    fn unlocked_running(fallback: bool) -> (SessionSupervisor, u64) {
        let (mut sup, t) = started(fallback);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t),
            SupervisorDecision::Continue
        );
        (sup, t + 10)
    }

    #[test]
    fn healthy_authority_monitors_and_exits_cleanly_without_fallback() {
        let (mut sup, t) = unlocked_running(true);
        assert_eq!(sup.phase(), SupervisorPhase::AuthorityRunning);
        assert_eq!(sup.last_lock_state(), UNLOCKED);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.authority_attempts(), 1);
        assert!(!sup.fallback_used());
        assert_eq!(
            sup.on_authority_clean_exit(t + 100),
            SupervisorDecision::Complete {
                reason: CompletionReason::AuthorityExited
            }
        );
        assert_eq!(sup.phase(), SupervisorPhase::Completed);
        assert_eq!(
            sup.last_completion(),
            Some(CompletionReason::AuthorityExited)
        );
        assert_eq!(sup.fallback_attempts(), 0);
        assert_eq!(sup.receipt_len(), 5);
    }

    #[test]
    fn startup_failure_before_status_is_unknown_and_never_falls_back() {
        for kind in [FailureKind::StartupFailed, FailureKind::StartupTimeout] {
            let (mut sup, _) = started(true);
            let d = sup.on_authority_failure(kind, 5);
            assert_eq!(
                d,
                SupervisorDecision::AuthRequired {
                    reason: AuthReason::StartupUncertain
                }
            );
            assert_eq!(sup.phase(), SupervisorPhase::AuthRequired);
            assert_eq!(sup.last_lock_state(), AuthoritativeLockState::Unknown);
            assert!(!sup.fallback_used());
            assert_eq!(sup.authority_attempts(), 1);
            assert_eq!(sup.fallback_attempts(), 0);
            assert_eq!(sup.rollback_attempts(), 0);
        }
    }

    #[test]
    fn authority_clean_exit_before_first_status_is_a_startup_failure() {
        let (mut sup, _) = started(true);
        let d = sup.on_authority_clean_exit(5);
        assert_eq!(
            d,
            SupervisorDecision::AuthRequired {
                reason: AuthReason::StartupUncertain
            }
        );
        assert!(!sup.fallback_used());
    }

    #[test]
    fn locked_engaging_lost_and_unknown_are_fail_closed_without_restart() {
        for (state, reason) in [
            (
                AuthoritativeLockState::Engaging,
                AuthReason::SessionEngaging,
            ),
            (AuthoritativeLockState::Locked, AuthReason::SessionLocked),
            (AuthoritativeLockState::Lost, AuthReason::SessionLost),
        ] {
            let (mut sup, t) = started(true);
            assert_eq!(
                sup.on_authority_status(state, t),
                SupervisorDecision::Continue
            );
            let d = sup.on_authority_failure(FailureKind::Exit, t + 5);
            assert_eq!(d, SupervisorDecision::AuthRequired { reason });
            assert_eq!(sup.phase(), SupervisorPhase::AuthRequired);
            assert_eq!(sup.authority_attempts(), 1);
            assert!(!sup.fallback_used());
            assert!(!sup.rollback_used());
            assert_eq!(sup.last_lock_state(), state);
        }
        // Unknown lock label from a status response fails closed immediately.
        let (mut sup, t) = started(true);
        let d = sup.on_authority_status(AuthoritativeLockState::Unknown, t);
        assert_eq!(
            d,
            SupervisorDecision::AuthRequired {
                reason: AuthReason::UnknownStatus
            }
        );
        assert_eq!(sup.authority_attempts(), 1);
    }

    #[test]
    fn probe_failure_makes_session_uncertain_and_fails_closed() {
        let (mut sup, t) = unlocked_running(true);
        let d = sup.on_authority_failure(FailureKind::ProbeFailed, t + 1);
        assert_eq!(
            d,
            SupervisorDecision::AuthRequired {
                reason: AuthReason::ProbeUncertain
            }
        );
        assert_eq!(sup.last_lock_state(), AuthoritativeLockState::Unknown);
        assert_eq!(sup.authority_attempts(), 1);

        // A probe failure while already known locked reports the lock reason.
        let (mut sup, t) = started(true);
        assert_eq!(
            sup.on_authority_status(AuthoritativeLockState::Locked, t),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_failure(FailureKind::ProbeFailed, t + 1),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::SessionLocked
            }
        );
    }

    #[test]
    fn unlocked_crash_restarts_bounded_then_falls_back_at_threshold() {
        // Attempt 1 starts and becomes unlocked; each subsequent attempt must
        // also confirm unlocked before its failure counts.
        let (mut sup, mut t) = unlocked_running(true);
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::StartAuthority {
                attempt: 2,
                role: AuthorityRole::Primary
            }
        );
        assert_eq!(sup.failures_in_window(t), 1);
        assert_eq!(sup.phase(), SupervisorPhase::AuthorityStarting);
        assert_eq!(sup.last_lock_state(), AuthoritativeLockState::Unknown);
        // Restarted authority must confirm unlocked again.
        t += 5;
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t),
            SupervisorDecision::Continue
        );
        t += 5;
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::StartAuthority {
                attempt: 3,
                role: AuthorityRole::Primary
            }
        );
        t += 5;
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t),
            SupervisorDecision::Continue
        );
        t += 5;
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::StartFallback { attempt: 1 }
        );
        assert_eq!(sup.failures_in_window(t), 3);
        assert_eq!(sup.phase(), SupervisorPhase::FallbackStarting);
        assert!(sup.fallback_used());
        assert_eq!(sup.fallback_attempts(), 1);
        assert_eq!(sup.authority_attempts(), 3);
        assert!(!sup.rollback_used());
    }

    #[test]
    fn threshold_requires_confirmed_unlocked_state_each_attempt() {
        let (mut sup, mut t) = unlocked_running(true);
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::StartAuthority {
                attempt: 2,
                role: AuthorityRole::Primary
            }
        );
        // Second instance dies before any status: unknown mid-run, fail
        // closed, no third restart and no fallback.
        t += 5;
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::SessionStateUnknown
            }
        );
        assert_eq!(sup.authority_attempts(), 2);
        assert!(!sup.fallback_used());
        assert_eq!(sup.last_lock_state(), AuthoritativeLockState::Unknown);
    }

    #[test]
    fn stale_unlocked_observation_fails_closed() {
        let mut sup = SessionSupervisor::with_policy(true, 3, 60_000, 100);
        assert_eq!(
            sup.start(0),
            SupervisorDecision::StartAuthority {
                attempt: 1,
                role: AuthorityRole::Primary
            }
        );
        assert_eq!(
            sup.on_authority_status(UNLOCKED, 10),
            SupervisorDecision::Continue
        );
        // Inclusive freshness boundary is accepted.
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, 110),
            SupervisorDecision::StartAuthority {
                attempt: 2,
                role: AuthorityRole::Primary
            }
        );
        // Attempt 2 observation becomes stale before failure.
        assert_eq!(
            sup.on_authority_status(UNLOCKED, 200),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, 301),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::UnlockedObservationStale
            }
        );
        assert_eq!(sup.last_lock_state(), AuthoritativeLockState::Unknown);
        assert!(!sup.fallback_used());
    }

    #[test]
    fn failure_window_excludes_old_failures_and_ring_is_bounded() {
        let (mut sup, _) = unlocked_running(true);
        let mut t = 10;
        // Failure at t=10, then wait beyond the 60s window before the next two.
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::StartAuthority {
                attempt: 2,
                role: AuthorityRole::Primary
            }
        );
        t = AUTHORITY_FAILURE_WINDOW_MS + 11;
        assert_eq!(sup.failures_in_window(t), 0);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t + 1),
            SupervisorDecision::StartAuthority {
                attempt: 3,
                role: AuthorityRole::Primary
            }
        );
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t + 2),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t + 3),
            SupervisorDecision::StartAuthority {
                attempt: 4,
                role: AuthorityRole::Primary
            }
        );
        assert_eq!(sup.failures_in_window(t + 3), 2);
        assert_eq!(sup.failure_ring_capacity(), AUTHORITY_FAILURE_RING_CAPACITY);
        assert!(sup.failure_ring_capacity() >= AUTHORITY_MAX_FAILURES as usize);
    }

    #[test]
    fn fallback_only_launches_when_configured() {
        let (mut sup, mut t) = unlocked_running(false);
        for attempt in 2..=3 {
            assert_eq!(
                sup.on_authority_failure(FailureKind::Exit, t),
                SupervisorDecision::StartAuthority {
                    attempt,
                    role: AuthorityRole::Primary
                }
            );
            t += 5;
            assert_eq!(
                sup.on_authority_status(UNLOCKED, t),
                SupervisorDecision::Continue
            );
            t += 5;
        }
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::FallbackNotConfigured
            }
        );
        assert!(!sup.fallback_used());
    }

    #[test]
    fn fallback_health_clean_exit_completes_and_crash_rolls_back_once() {
        let (mut sup, mut t) = unlocked_running(true);
        t += 100;
        let mut d = SupervisorDecision::Continue;
        while sup.phase() != SupervisorPhase::FallbackStarting {
            d = sup.on_authority_failure(FailureKind::Exit, t);
            if sup.phase() == SupervisorPhase::AuthorityStarting {
                assert_eq!(
                    sup.on_authority_status(UNLOCKED, t),
                    SupervisorDecision::Continue
                );
            }
            t += 5;
        }
        assert_eq!(d, SupervisorDecision::StartFallback { attempt: 1 });
        assert_eq!(sup.on_fallback_healthy(t), SupervisorDecision::Continue);
        assert!(sup.fallback_healthy());
        assert_eq!(sup.phase(), SupervisorPhase::FallbackRunning);
        assert_eq!(
            sup.on_fallback_clean_exit(t + 100),
            SupervisorDecision::Complete {
                reason: CompletionReason::FallbackExited
            }
        );
        assert_eq!(
            sup.last_completion(),
            Some(CompletionReason::FallbackExited)
        );

        // Fresh policy for fallback exit-after-health failure -> one rollback.
        let (mut sup, mut t) = unlocked_running(true);
        let mut d = SupervisorDecision::Continue;
        while sup.phase() != SupervisorPhase::FallbackStarting {
            d = sup.on_authority_failure(FailureKind::Exit, t);
            if sup.phase() == SupervisorPhase::AuthorityStarting {
                assert_eq!(
                    sup.on_authority_status(UNLOCKED, t),
                    SupervisorDecision::Continue
                );
            }
            t += 5;
        }
        assert_eq!(d, SupervisorDecision::StartFallback { attempt: 1 });
        assert_eq!(sup.on_fallback_healthy(t), SupervisorDecision::Continue);
        assert_eq!(
            sup.on_fallback_failure(t + 5),
            SupervisorDecision::StartAuthority {
                attempt: 1,
                role: AuthorityRole::Rollback
            }
        );
        assert!(sup.rollback_used());
        assert_eq!(sup.rollback_attempts(), 1);
        assert_eq!(sup.authority_role(), AuthorityRole::Rollback);
        // Rollback confirms unlocked and exits cleanly.
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t + 6),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_clean_exit(t + 10),
            SupervisorDecision::Complete {
                reason: CompletionReason::RollbackExited
            }
        );
    }

    #[test]
    fn fallback_failure_rolls_back_and_both_failing_requires_auth_bounded() {
        // Fallback start failure then rollback start failure -> auth required.
        let (mut sup, mut t) = unlocked_running(true);
        let mut d = SupervisorDecision::Continue;
        while sup.phase() != SupervisorPhase::FallbackStarting {
            d = sup.on_authority_failure(FailureKind::Exit, t);
            if sup.phase() == SupervisorPhase::AuthorityStarting {
                assert_eq!(
                    sup.on_authority_status(UNLOCKED, t),
                    SupervisorDecision::Continue
                );
            }
            t += 5;
        }
        assert_eq!(d, SupervisorDecision::StartFallback { attempt: 1 });
        assert_eq!(
            sup.on_fallback_failure(t + 1),
            SupervisorDecision::StartAuthority {
                attempt: 1,
                role: AuthorityRole::Rollback
            }
        );
        assert_eq!(
            sup.on_authority_failure(FailureKind::StartupFailed, t + 2),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::RollbackFailed
            }
        );
        assert_eq!(sup.rollback_attempts(), 1);
        assert_eq!(sup.fallback_attempts(), 1);
        assert_eq!(sup.total_authority_attempts(), 4);
        assert_eq!(sup.phase(), SupervisorPhase::AuthRequired);
    }

    #[test]
    fn rollback_running_failure_never_restarts_or_reenters_fallback() {
        let (mut sup, mut t) = unlocked_running(true);
        let mut d = SupervisorDecision::Continue;
        while sup.phase() != SupervisorPhase::FallbackStarting {
            d = sup.on_authority_failure(FailureKind::Exit, t);
            if sup.phase() == SupervisorPhase::AuthorityStarting {
                assert_eq!(
                    sup.on_authority_status(UNLOCKED, t),
                    SupervisorDecision::Continue
                );
            }
            t += 5;
        }
        assert_eq!(d, SupervisorDecision::StartFallback { attempt: 1 });
        assert_eq!(
            sup.on_fallback_timeout(t),
            SupervisorDecision::StartAuthority {
                attempt: 1,
                role: AuthorityRole::Rollback
            }
        );
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t + 1),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_failure(FailureKind::Exit, t + 2),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::RollbackFailed
            }
        );
        assert_eq!(sup.fallback_attempts(), 1);
        assert_eq!(sup.rollback_attempts(), 1);
        assert_eq!(sup.authority_attempts(), 3);
    }

    #[test]
    fn receipt_ring_is_bounded_and_repeated_status_does_not_grow() {
        let (mut sup, mut t) = unlocked_running(true);
        let base_transitions = sup.transitions();
        let base_len = sup.receipt_len();
        for _ in 0..200 {
            let d = sup.on_authority_status(UNLOCKED, t);
            assert_eq!(d, SupervisorDecision::Continue);
            t += 1;
        }
        // Transitions only record state changes, so repeated identical status
        // samples do not grow the receipt.
        assert_eq!(sup.transitions(), base_transitions);
        assert_eq!(sup.receipt_len(), base_len);
        let entries = sup.receipt_entries();
        assert_eq!(entries[0].kind, TransitionKind::SupervisorStart);
        assert_eq!(entries[1].kind, TransitionKind::AuthorityStart);
        assert_eq!(entries[2].kind, TransitionKind::StatusUnlocked);
    }

    #[test]
    fn transition_ring_overwrites_oldest_when_full() {
        let mut sup = SessionSupervisor::new(false);
        let mut t = 0;
        assert_eq!(
            sup.start(t),
            SupervisorDecision::StartAuthority {
                attempt: 1,
                role: AuthorityRole::Primary
            }
        );
        // Alternate unlocked/locked status transitions to fill the receipt ring.
        for _ in 0..(RECEIPT_CAPACITY + 10) {
            t += 1;
            let state = if sup.last_lock_state() == UNLOCKED {
                AuthoritativeLockState::Locked
            } else {
                UNLOCKED
            };
            let _ = sup.on_authority_status(state, t);
        }
        assert!(sup.receipt_len() <= RECEIPT_CAPACITY);
        assert!(sup.transitions() >= RECEIPT_CAPACITY as u64);
        assert_eq!(sup.receipt_capacity(), RECEIPT_CAPACITY);
    }

    #[test]
    fn auth_required_is_terminal_and_further_observations_are_inert() {
        // Once auth-required, further observations/decisions are inert.
        let (mut sup, t) = started(true);
        let _ = sup.on_authority_failure(FailureKind::StartupFailed, t);
        assert_eq!(sup.phase(), SupervisorPhase::AuthRequired);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t + 1),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_clean_exit(t + 2),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.on_fallback_failure(t + 3), SupervisorDecision::Continue);
        assert_eq!(sup.phase(), SupervisorPhase::AuthRequired);
        assert!(!sup.fallback_used());
    }
}
