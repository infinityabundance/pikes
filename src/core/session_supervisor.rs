//! Pure deterministic session-supervisor policy (simplified P0 policy, D60).
//!
//! No clocks, IO, process handles, sockets, descriptors, allocation or unsafe
//! code live here. The separate `pikes session-supervisor` process feeds
//! bounded observations and executes the closed decisions.
//!
//! Policy (`docs/contracts.md` §30):
//! - Health is observational: a missed/error probe or readiness timeout only
//!   updates `Starting`/`TemporarilyUnresponsive`/`Degraded` and preserves the
//!   session. It never kills, signals, restarts or launches a fallback.
//! - Observed lock state is diagnostic only; decisions never trust cached
//!   lock state or freshness. Once a Pikes session has begun (first valid
//!   status) an authority termination requires trusted reauthentication: no
//!   automatic restart and no automatic fallback.
//! - One startup fallback is allowed only with the explicit
//!   freshly-authenticated startup proof, before any Pikes session has begun,
//!   and after retirement of the previous process group is proven. Fallback
//!   failure fails closed; there is no rollback or unbounded retry.
//! - A separately configured termination path may terminate a genuinely hung
//!   authority (`with_unresponsive_termination`); by default it never fires.
#![deny(unsafe_code)]

pub const DEGRADED_AFTER_MISSES: u32 = 3;
pub const FALLBACK_MAX_ATTEMPTS: u32 = 1;
pub const RECEIPT_CAPACITY: usize = 64;

/// Diagnostic lock state observed from status. Never used for decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthoritativeLockState {
    Unknown,
    Unlocked,
    Engaging,
    Locked,
    Lost,
}

impl AuthoritativeLockState {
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
        ["unknown", "unlocked", "engaging", "locked", "lost"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthState {
    Starting,
    Healthy,
    TemporarilyUnresponsive,
    Degraded,
    ConfirmedTerminated,
    PendingRetirement,
}

impl HealthState {
    pub fn label(self) -> &'static str {
        [
            "starting",
            "healthy",
            "temporarily_unresponsive",
            "degraded",
            "confirmed_terminated",
            "pending_retirement",
        ][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorPhase {
    Idle,
    AuthorityStarting,
    AuthorityRunning,
    PendingRetirement,
    FallbackStarting,
    FallbackRunning,
    AuthRequired,
    Completed,
}

impl SupervisorPhase {
    pub fn label(self) -> &'static str {
        [
            "idle",
            "authority_starting",
            "authority_running",
            "pending_retirement",
            "fallback_starting",
            "fallback_running",
            "auth_required",
            "completed",
        ][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthReason {
    StartupUnproven,
    ReauthenticationRequired,
    FallbackNotConfigured,
    FallbackFailed,
    RetirementUnproven,
    AuthorizedTermination,
}

impl AuthReason {
    pub fn label(self) -> &'static str {
        [
            "startup_unproven",
            "reauthentication_required",
            "fallback_not_configured",
            "fallback_failed",
            "retirement_unproven",
            "authorized_termination",
        ][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompletionReason {
    AuthorityExited,
    FallbackExited,
}

impl CompletionReason {
    pub fn label(self) -> &'static str {
        ["authority_exited_clean", "fallback_exited_clean"][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupervisorDecision {
    Continue,
    StartAuthority { attempt: u32 },
    VerifyRetirement,
    StartFallback { attempt: u32 },
    TerminateUnresponsiveAuthorized,
    AuthRequired { reason: AuthReason },
    Complete { reason: CompletionReason },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    SupervisorStart,
    AuthorityStart,
    AuthorityReady,
    HealthUnresponsive,
    HealthDegraded,
    HealthRecovered,
    AuthorityTerminated,
    AuthorityCleanExit,
    RetirementProven,
    RetirementUnproven,
    FallbackStart,
    FallbackHealthy,
    FallbackFailed,
    FallbackCleanExit,
    AuthRequired,
    Completed,
}

impl TransitionKind {
    pub fn label(self) -> &'static str {
        [
            "supervisor_start",
            "authority_start",
            "authority_ready",
            "health_unresponsive",
            "health_degraded",
            "health_recovered",
            "authority_terminated",
            "authority_clean_exit",
            "retirement_proven",
            "retirement_unproven",
            "fallback_start",
            "fallback_healthy",
            "fallback_failed",
            "fallback_clean_exit",
            "auth_required",
            "completed",
        ][self as usize]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransitionRecord {
    pub kind: TransitionKind,
    pub attempt: u32,
    pub health: HealthState,
    pub lock_state: AuthoritativeLockState,
    pub auth_reason: Option<AuthReason>,
    pub completion: Option<CompletionReason>,
    pub now_ms: u64,
}

const EMPTY_TRANSITION: TransitionRecord = TransitionRecord {
    kind: TransitionKind::SupervisorStart,
    attempt: 0,
    health: HealthState::Starting,
    lock_state: AuthoritativeLockState::Unknown,
    auth_reason: None,
    completion: None,
    now_ms: 0,
};

/// Pure deterministic supervisor decision state.
#[derive(Clone, Debug)]
pub struct SessionSupervisor {
    pub(crate) phase: SupervisorPhase,
    pub(crate) freshly_authenticated_startup: bool,
    pub(crate) fallback_configured: bool,
    pub(crate) session_begun: bool,
    pub(crate) health: HealthState,
    pub(crate) fallback_attempts: u32,
    pub(crate) fallback_healthy: bool,
    pub(crate) last_lock_state: AuthoritativeLockState,
    pub(crate) last_auth_reason: Option<AuthReason>,
    pub(crate) last_completion: Option<CompletionReason>,
    pub(crate) receipt: [TransitionRecord; RECEIPT_CAPACITY],
    pub(crate) receipt_len: usize,
    pub(crate) transitions: u64,
    misses: u32,
    unresponsive_since_ms: Option<u64>,
    unresponsive_terminate_after_ms: Option<u64>,
    terminate_requested: bool,
    authority_started: bool,
}

impl SessionSupervisor {
    /// `freshly_authenticated_startup` is the explicit trusted-context proof;
    /// required for a startup fallback and never overrides reauthentication
    /// after a Pikes session has begun.
    pub fn new(freshly_authenticated_startup: bool, fallback_configured: bool) -> Self {
        Self {
            phase: SupervisorPhase::Idle,
            freshly_authenticated_startup,
            fallback_configured,
            session_begun: false,
            health: HealthState::Starting,
            fallback_attempts: 0,
            fallback_healthy: false,
            last_lock_state: AuthoritativeLockState::Unknown,
            last_auth_reason: None,
            last_completion: None,
            receipt: [EMPTY_TRANSITION; RECEIPT_CAPACITY],
            receipt_len: 0,
            transitions: 0,
            misses: 0,
            unresponsive_since_ms: None,
            unresponsive_terminate_after_ms: None,
            terminate_requested: false,
            authority_started: false,
        }
    }

    /// `None` (default) never terminates on a missed probe/timeout.
    pub fn with_unresponsive_termination(mut self, after_ms: Option<u64>) -> Self {
        self.unresponsive_terminate_after_ms = after_ms.map(|value| value.max(1));
        self
    }

    fn record(
        &mut self,
        kind: TransitionKind,
        auth_reason: Option<AuthReason>,
        completion: Option<CompletionReason>,
        now_ms: u64,
    ) {
        let attempt = if self.fallback_attempts > 0 {
            self.fallback_attempts
        } else {
            u32::from(self.authority_started)
        };
        let rec = TransitionRecord {
            kind,
            attempt,
            health: self.health,
            lock_state: self.last_lock_state,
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
        self.record(TransitionKind::AuthRequired, Some(reason), None, now_ms);
        SupervisorDecision::AuthRequired { reason }
    }

    fn enter_complete(&mut self, reason: CompletionReason, now_ms: u64) -> SupervisorDecision {
        self.phase = SupervisorPhase::Completed;
        self.last_completion = Some(reason);
        self.record(TransitionKind::Completed, None, Some(reason), now_ms);
        SupervisorDecision::Complete { reason }
    }

    pub fn start(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::Idle {
            return SupervisorDecision::Continue;
        }
        self.authority_started = true;
        self.phase = SupervisorPhase::AuthorityStarting;
        self.record(TransitionKind::SupervisorStart, None, None, now_ms);
        self.record(TransitionKind::AuthorityStart, None, None, now_ms);
        SupervisorDecision::StartAuthority { attempt: 1 }
    }

    /// Valid status observation. The first valid status latches the session as
    /// begun. `Unknown` is treated as a probe error (session preserved).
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
            return self.on_probe_miss(now_ms);
        }
        let was_running = self.session_begun;
        let was_healthy = self.health == HealthState::Healthy;
        self.session_begun = true;
        self.health = HealthState::Healthy;
        self.misses = 0;
        self.unresponsive_since_ms = None;
        self.phase = SupervisorPhase::AuthorityRunning;
        self.last_lock_state = lock_state;
        if !was_running {
            self.record(TransitionKind::AuthorityReady, None, None, now_ms);
        } else if !was_healthy {
            self.record(TransitionKind::HealthRecovered, None, None, now_ms);
        }
        SupervisorDecision::Continue
    }

    /// Missed/error probe or readiness timeout: reporting only, session kept.
    pub fn on_probe_miss(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::AuthorityStarting
            && self.phase != SupervisorPhase::AuthorityRunning
        {
            return SupervisorDecision::Continue;
        }
        self.misses = self.misses.saturating_add(1);
        if self.unresponsive_since_ms.is_none() {
            self.unresponsive_since_ms = Some(now_ms);
        }
        let next = if self.misses >= DEGRADED_AFTER_MISSES {
            HealthState::Degraded
        } else {
            HealthState::TemporarilyUnresponsive
        };
        if next != self.health {
            self.health = next;
            let kind = if next == HealthState::Degraded {
                TransitionKind::HealthDegraded
            } else {
                TransitionKind::HealthUnresponsive
            };
            self.record(kind, None, None, now_ms);
        }
        if let (Some(after), Some(since)) = (
            self.unresponsive_terminate_after_ms,
            self.unresponsive_since_ms,
        ) {
            if !self.terminate_requested && now_ms.saturating_sub(since) >= after {
                self.terminate_requested = true;
                return SupervisorDecision::TerminateUnresponsiveAuthorized;
            }
        }
        SupervisorDecision::Continue
    }

    /// Result of the separately authorized fail-closed termination path.
    pub fn on_authorized_termination(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::AuthorityStarting
            && self.phase != SupervisorPhase::AuthorityRunning
        {
            return SupervisorDecision::Continue;
        }
        self.health = HealthState::ConfirmedTerminated;
        self.record(TransitionKind::AuthorityTerminated, None, None, now_ms);
        self.enter_auth(AuthReason::AuthorizedTermination, now_ms)
    }

    /// Process exit/wait status proven. Only a clean exit after a begun
    /// session completes cleanly; all other deaths require reauthentication,
    /// except an eligible startup fallback after retirement proof.
    pub fn on_authority_terminated(&mut self, clean: bool, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::AuthorityStarting
            && self.phase != SupervisorPhase::AuthorityRunning
        {
            return SupervisorDecision::Continue;
        }
        self.health = HealthState::ConfirmedTerminated;
        if clean && self.session_begun {
            self.record(TransitionKind::AuthorityCleanExit, None, None, now_ms);
            return self.enter_complete(CompletionReason::AuthorityExited, now_ms);
        }
        self.record(TransitionKind::AuthorityTerminated, None, None, now_ms);
        if self.session_begun {
            return self.enter_auth(AuthReason::ReauthenticationRequired, now_ms);
        }
        if !self.freshly_authenticated_startup {
            return self.enter_auth(AuthReason::StartupUnproven, now_ms);
        }
        if !self.fallback_configured {
            return self.enter_auth(AuthReason::FallbackNotConfigured, now_ms);
        }
        if self.fallback_attempts >= FALLBACK_MAX_ATTEMPTS {
            return self.enter_auth(AuthReason::FallbackFailed, now_ms);
        }
        self.phase = SupervisorPhase::PendingRetirement;
        self.health = HealthState::PendingRetirement;
        SupervisorDecision::VerifyRetirement
    }

    pub fn on_retirement_proven(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::PendingRetirement {
            return SupervisorDecision::Continue;
        }
        self.record(TransitionKind::RetirementProven, None, None, now_ms);
        self.fallback_attempts = self.fallback_attempts.saturating_add(1);
        self.fallback_healthy = false;
        self.phase = SupervisorPhase::FallbackStarting;
        self.record(TransitionKind::FallbackStart, None, None, now_ms);
        SupervisorDecision::StartFallback {
            attempt: self.fallback_attempts,
        }
    }

    pub fn on_retirement_unproven(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::PendingRetirement {
            return SupervisorDecision::Continue;
        }
        self.health = HealthState::PendingRetirement;
        self.record(TransitionKind::RetirementUnproven, None, None, now_ms);
        self.enter_auth(AuthReason::RetirementUnproven, now_ms)
    }

    pub fn on_fallback_healthy(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::FallbackStarting {
            return SupervisorDecision::Continue;
        }
        self.phase = SupervisorPhase::FallbackRunning;
        self.fallback_healthy = true;
        self.record(TransitionKind::FallbackHealthy, None, None, now_ms);
        SupervisorDecision::Continue
    }

    pub fn on_fallback_clean_exit(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::FallbackRunning || !self.fallback_healthy {
            return self.on_fallback_failure(now_ms);
        }
        self.record(TransitionKind::FallbackCleanExit, None, None, now_ms);
        self.enter_complete(CompletionReason::FallbackExited, now_ms)
    }

    pub fn on_fallback_failure(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::FallbackStarting
            && self.phase != SupervisorPhase::FallbackRunning
        {
            return SupervisorDecision::Continue;
        }
        self.fallback_healthy = false;
        self.record(TransitionKind::FallbackFailed, None, None, now_ms);
        self.enter_auth(AuthReason::FallbackFailed, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNLOCKED: AuthoritativeLockState = AuthoritativeLockState::Unlocked;
    const LOCKED: AuthoritativeLockState = AuthoritativeLockState::Locked;

    fn started(fresh: bool, fallback: bool) -> (SessionSupervisor, u64) {
        let mut sup = SessionSupervisor::new(fresh, fallback);
        assert_eq!(
            sup.start(0),
            SupervisorDecision::StartAuthority { attempt: 1 }
        );
        (sup, 1)
    }

    fn ready(fresh: bool, fallback: bool) -> (SessionSupervisor, u64) {
        let (mut sup, t) = started(fresh, fallback);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t),
            SupervisorDecision::Continue
        );
        (sup, t + 10)
    }

    #[test]
    fn healthy_authority_monitors_and_exits_cleanly_without_fallback() {
        let (mut sup, t) = ready(true, true);
        assert_eq!(sup.phase, SupervisorPhase::AuthorityRunning);
        assert_eq!(sup.health, HealthState::Healthy);
        assert_eq!(
            sup.on_authority_terminated(true, t + 100),
            SupervisorDecision::Complete {
                reason: CompletionReason::AuthorityExited
            }
        );
        assert_eq!(sup.phase, SupervisorPhase::Completed);
        assert_eq!(sup.fallback_attempts, 0);
    }

    #[test]
    fn missed_probe_never_kills_restarts_or_falls_back() {
        let (mut sup, mut t) = ready(true, true);
        let base = sup.transitions;
        for _ in 0..2 {
            assert_eq!(sup.on_probe_miss(t), SupervisorDecision::Continue);
            t += 10;
        }
        assert_eq!(sup.health, HealthState::TemporarilyUnresponsive);
        assert_eq!(sup.phase, SupervisorPhase::AuthorityRunning);
        assert_eq!(sup.on_probe_miss(t), SupervisorDecision::Continue);
        assert_eq!(sup.health, HealthState::Degraded);
        assert_eq!(sup.phase, SupervisorPhase::AuthorityRunning);
        assert_eq!(sup.fallback_attempts, 0);
        assert!(sup.transitions >= base + 2);
        // Session remains alive and recovers to Healthy on a later probe.
        assert_eq!(
            sup.on_authority_status(LOCKED, t + 10),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.health, HealthState::Healthy);
    }

    #[test]
    fn lock_between_polls_then_authority_death_requires_reauth() {
        let (mut sup, t) = ready(true, true);
        assert_eq!(sup.last_lock_state, UNLOCKED);
        assert_eq!(
            sup.on_authority_terminated(false, t + 5),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::ReauthenticationRequired
            }
        );
        assert_eq!(sup.phase, SupervisorPhase::AuthRequired);
        assert_eq!(sup.health, HealthState::ConfirmedTerminated);
        assert_eq!(sup.fallback_attempts, 0);
    }

    #[test]
    fn locked_session_death_requires_reauth_without_restart_or_fallback() {
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_status(LOCKED, t),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_terminated(false, t + 5),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::ReauthenticationRequired
            }
        );
        assert_eq!(sup.fallback_attempts, 0);
    }

    #[test]
    fn startup_fallback_requires_fresh_auth_proof_and_no_session_begun() {
        let (mut sup, t) = started(false, true);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::StartupUnproven
            }
        );
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::VerifyRetirement
        );
        assert_eq!(sup.phase, SupervisorPhase::PendingRetirement);
        assert_eq!(sup.health, HealthState::PendingRetirement);
        assert_eq!(
            sup.on_retirement_proven(t + 1),
            SupervisorDecision::StartFallback { attempt: 1 }
        );
        assert_eq!(sup.fallback_attempts, 1);

        let (mut sup, t) = started(true, false);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::FallbackNotConfigured
            }
        );
        // Fresh auth never authorizes fallback/restart once a session began.
        let (mut sup, t) = ready(true, true);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::ReauthenticationRequired
            }
        );
        assert_eq!(sup.fallback_attempts, 0);
    }

    #[test]
    fn retirement_unproven_fails_closed_pending_retirement() {
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::VerifyRetirement
        );
        assert_eq!(
            sup.on_retirement_unproven(t + 1),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::RetirementUnproven
            }
        );
        assert_eq!(sup.health, HealthState::PendingRetirement);
        assert_eq!(sup.fallback_attempts, 0);
    }

    #[test]
    fn fallback_clean_exit_completes_and_failure_is_bounded_auth() {
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_terminated(true, t),
            SupervisorDecision::VerifyRetirement
        );
        assert_eq!(
            sup.on_retirement_proven(t + 1),
            SupervisorDecision::StartFallback { attempt: 1 }
        );
        assert_eq!(sup.on_fallback_healthy(t + 2), SupervisorDecision::Continue);
        assert!(sup.fallback_healthy);
        assert_eq!(
            sup.on_fallback_clean_exit(t + 3),
            SupervisorDecision::Complete {
                reason: CompletionReason::FallbackExited
            }
        );
        for fail_at_health in [false, true] {
            let (mut sup, t) = started(true, true);
            assert_eq!(
                sup.on_authority_terminated(false, t),
                SupervisorDecision::VerifyRetirement
            );
            assert_eq!(
                sup.on_retirement_proven(t + 1),
                SupervisorDecision::StartFallback { attempt: 1 }
            );
            if fail_at_health {
                assert_eq!(sup.on_fallback_healthy(t + 2), SupervisorDecision::Continue);
            }
            assert_eq!(
                sup.on_fallback_failure(t + 3),
                SupervisorDecision::AuthRequired {
                    reason: AuthReason::FallbackFailed
                }
            );
            assert_eq!(sup.fallback_attempts, 1);
            assert_eq!(sup.phase, SupervisorPhase::AuthRequired);
        }
    }

    #[test]
    fn authorized_termination_path_is_off_by_default_and_bounded_when_enabled() {
        let (mut sup, mut t) = ready(true, true);
        for _ in 0..20 {
            assert_eq!(sup.on_probe_miss(t), SupervisorDecision::Continue);
            t += 100;
        }
        assert_eq!(sup.phase, SupervisorPhase::AuthorityRunning);
        assert_eq!(sup.health, HealthState::Degraded);

        let mut sup = SessionSupervisor::new(true, true).with_unresponsive_termination(Some(500));
        let _ = sup.start(0);
        let _ = sup.on_authority_status(UNLOCKED, 1);
        assert_eq!(sup.on_probe_miss(10), SupervisorDecision::Continue);
        assert_eq!(sup.on_probe_miss(300), SupervisorDecision::Continue);
        assert_eq!(
            sup.on_probe_miss(510),
            SupervisorDecision::TerminateUnresponsiveAuthorized
        );
        assert_eq!(sup.on_probe_miss(600), SupervisorDecision::Continue);
        assert_eq!(
            sup.on_authorized_termination(601),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::AuthorizedTermination
            }
        );
        assert_eq!(sup.health, HealthState::ConfirmedTerminated);
    }

    #[test]
    fn receipt_ring_is_bounded_and_repeated_status_does_not_grow() {
        let (mut sup, mut t) = ready(true, true);
        let (base_transitions, base_len) = (sup.transitions, sup.receipt_len);
        for _ in 0..200 {
            assert_eq!(
                sup.on_authority_status(UNLOCKED, t),
                SupervisorDecision::Continue
            );
            t += 1;
        }
        assert_eq!(sup.transitions, base_transitions);
        assert_eq!(sup.receipt_len, base_len);
        let entries = &sup.receipt[..sup.receipt_len];
        assert_eq!(entries[0].kind, TransitionKind::SupervisorStart);
        assert_eq!(entries[1].kind, TransitionKind::AuthorityStart);
        assert_eq!(entries[2].kind, TransitionKind::AuthorityReady);

        let (mut sup, mut t) = ready(true, true);
        for _ in 0..(RECEIPT_CAPACITY + 10) {
            t += 1;
            let _ = sup.on_probe_miss(t);
            t += 1;
            if sup.health == HealthState::TemporarilyUnresponsive {
                let _ = sup.on_authority_status(UNLOCKED, t);
            }
        }
        assert!(sup.receipt_len <= RECEIPT_CAPACITY);
        assert!(sup.transitions >= RECEIPT_CAPACITY as u64);
    }

    #[test]
    fn auth_required_is_terminal_and_further_observations_are_inert() {
        let (mut sup, t) = started(true, true);
        let _ = sup.on_authority_terminated(false, t);
        let _ = sup.on_retirement_unproven(t + 1);
        assert_eq!(sup.phase, SupervisorPhase::AuthRequired);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, t + 2),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_authority_terminated(true, t + 3),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.on_fallback_failure(t + 4), SupervisorDecision::Continue);
        assert_eq!(sup.phase, SupervisorPhase::AuthRequired);
        assert_eq!(sup.fallback_attempts, 0);
    }
}
