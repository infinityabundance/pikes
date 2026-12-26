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
//!   lock state or freshness. The session-start latch reflects the verified
//!   deterministic admission boundary, not a status poll: once admission has
//!   been released/admitted an authority termination requires trusted
//!   reauthentication, with no automatic restart and no automatic fallback.
//! - One startup fallback is allowed ONLY when the authority conclusively died
//!   in the confirmed pre-admission state (no client-facing listener existed),
//!   or failed to spawn at all (`SpawnFailed`, no child exists), with the
//!   explicit freshly-authenticated startup proof, a configured fallback, and
//!   proven previous process-group retirement (trivial on spawn failure).
//!   `Unknown`, malformed, contradictory or post-release admission state fails
//!   closed to `auth_required`. Fallback failure fails closed; no rollback/retry.
//! - A separately configured termination path may terminate a genuinely hung
//!   authority (`with_unresponsive_termination`); by default it never fires.
#![deny(unsafe_code)]

pub const DEGRADED_AFTER_MISSES: u32 = 3;
pub const FALLBACK_MAX_ATTEMPTS: u32 = 1;
pub const RECEIPT_CAPACITY: usize = 64;

/// Deterministic startup admission state tracked from the private gate and
/// authoritative status observations. Only `PreAdmission` can ever permit a
/// startup fallback; `Unknown`, `Releasing`, `Admitted` and `Ambiguous` all
/// fail closed to `auth_required`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdmissionState {
    Unknown,
    PreAdmission,
    Releasing,
    Admitted,
    Ambiguous,
    /// The authority executable could not be spawned (no process created),
    /// distinct from `Unknown` uncertainty about an authority that did start.
    SpawnFailed,
}

impl AdmissionState {
    pub fn label(self) -> &'static str {
        [
            "unknown",
            "pre_admission",
            "releasing",
            "admitted",
            "ambiguous",
            "spawn_failed",
        ][self as usize]
    }
}

/// Positive proof basis recorded when a startup fallback is authorized. No
/// fallback may proceed without one; `None` fails closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupFallbackProof {
    None,
    SpawnFailed,
    PreAdmissionUnreleased,
}

impl StartupFallbackProof {
    pub fn label(self) -> &'static str {
        ["none", "spawn_failed", "pre_admission_unreleased"][self as usize]
    }
}

/// Truthful admission observation reported by authority status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservedAdmission {
    PreAdmission,
    Admitted,
}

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
    AdmissionAmbiguous,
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
            "admission_ambiguous",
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
    AdmissionPreAdmission,
    AdmissionReleased,
    AdmissionAdmitted,
    AdmissionAmbiguous,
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
            "admission_pre_admission",
            "admission_released",
            "admission_admitted",
            "admission_ambiguous",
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
    pub(crate) admission: AdmissionState,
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
    pub(crate) fallback_proof: StartupFallbackProof,
    status_seen: bool,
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
            admission: AdmissionState::Unknown,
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
            fallback_proof: StartupFallbackProof::None,
            status_seen: false,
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

    /// Shared startup-fallback gate for the only two states where no client can
    /// have seen a session: confirmed pre-admission death and spawn failure.
    fn enter_startup_fallback(
        &mut self,
        basis: StartupFallbackProof,
        now_ms: u64,
    ) -> SupervisorDecision {
        if !self.freshly_authenticated_startup {
            return self.enter_auth(AuthReason::StartupUnproven, now_ms);
        }
        if !self.fallback_configured {
            return self.enter_auth(AuthReason::FallbackNotConfigured, now_ms);
        }
        if self.fallback_attempts >= FALLBACK_MAX_ATTEMPTS {
            return self.enter_auth(AuthReason::FallbackFailed, now_ms);
        }
        self.fallback_proof = basis;
        self.phase = SupervisorPhase::PendingRetirement;
        self.health = HealthState::PendingRetirement;
        SupervisorDecision::VerifyRetirement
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

    fn authority_active(&self) -> bool {
        self.phase == SupervisorPhase::AuthorityStarting
            || self.phase == SupervisorPhase::AuthorityRunning
    }

    /// Explicit pre-admission confirmation (gate marker or truthful status).
    /// Only `Unknown` can become `PreAdmission`; ambiguity never clears.
    pub fn on_admission_pre_admission(&mut self, now_ms: u64) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        if self.admission == AdmissionState::Unknown {
            self.admission = AdmissionState::PreAdmission;
            self.record(TransitionKind::AdmissionPreAdmission, None, None, now_ms);
        }
        SupervisorDecision::Continue
    }

    /// Supervisor released admission (wrote the private gate admit token).
    /// From this point client-facing listeners may exist; latch the session.
    pub fn on_admission_release_sent(&mut self, now_ms: u64) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        if self.admission == AdmissionState::PreAdmission {
            self.admission = AdmissionState::Releasing;
            self.session_begun = true;
            self.record(TransitionKind::AdmissionReleased, None, None, now_ms);
        }
        SupervisorDecision::Continue
    }

    /// Authority confirmed it bound client-facing listeners (`admitted`).
    /// An admitted observation without a confirmed release, or after
    /// ambiguity, is contradictory: latch the session and fail closed.
    pub fn on_admission_admitted(&mut self, now_ms: u64) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        match self.admission {
            AdmissionState::Releasing | AdmissionState::Admitted => {
                if self.admission != AdmissionState::Admitted {
                    self.admission = AdmissionState::Admitted;
                    self.session_begun = true;
                    self.record(TransitionKind::AdmissionAdmitted, None, None, now_ms);
                }
            }
            AdmissionState::PreAdmission
            | AdmissionState::Unknown
            | AdmissionState::Ambiguous
            | AdmissionState::SpawnFailed => {
                self.session_begun = true;
                self.on_admission_ambiguous(now_ms);
            }
        }
        SupervisorDecision::Continue
    }

    /// Malformed/unreadable/contradictory admission evidence. Never clears.
    pub fn on_admission_ambiguous(&mut self, now_ms: u64) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        if self.admission != AdmissionState::Ambiguous {
            self.admission = AdmissionState::Ambiguous;
            self.record(TransitionKind::AdmissionAmbiguous, None, None, now_ms);
        }
        SupervisorDecision::Continue
    }

    /// Valid status observation. Health/readiness only: the session-start latch
    /// reflects the deterministic admission boundary, never a status poll.
    /// `Unknown` lock state is treated as a probe error (session preserved).
    pub fn on_authority_status(
        &mut self,
        lock_state: AuthoritativeLockState,
        admission: ObservedAdmission,
        now_ms: u64,
    ) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        if lock_state == AuthoritativeLockState::Unknown {
            return self.on_probe_miss(now_ms);
        }
        match admission {
            ObservedAdmission::PreAdmission => {
                if self.admission == AdmissionState::Admitted {
                    // Contradiction: status claims pre-admission after the
                    // authority already confirmed admitted listeners.
                    self.on_admission_ambiguous(now_ms);
                } else {
                    self.on_admission_pre_admission(now_ms);
                }
            }
            ObservedAdmission::Admitted => {
                self.on_admission_admitted(now_ms);
            }
        }
        let first_status = !self.status_seen;
        let was_healthy = self.health == HealthState::Healthy;
        self.status_seen = true;
        self.health = HealthState::Healthy;
        self.misses = 0;
        self.unresponsive_since_ms = None;
        self.phase = SupervisorPhase::AuthorityRunning;
        self.last_lock_state = lock_state;
        if first_status {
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

    /// The authority executable could not be spawned (no child exists).
    /// Distinct from `Unknown`: no listener/session could have existed, so a
    /// configured startup fallback stays eligible under the normal fresh-auth
    /// rules, while any pre-existing admission evidence still fails closed.
    pub fn on_authority_spawn_failed(&mut self, now_ms: u64) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        self.health = HealthState::ConfirmedTerminated;
        if self.admission != AdmissionState::Unknown || self.session_begun {
            self.record(TransitionKind::AuthorityTerminated, None, None, now_ms);
            return self.enter_auth(AuthReason::AdmissionAmbiguous, now_ms);
        }
        self.admission = AdmissionState::SpawnFailed;
        self.record(TransitionKind::AuthorityTerminated, None, None, now_ms);
        self.enter_startup_fallback(StartupFallbackProof::SpawnFailed, now_ms)
    }

    /// Process exit/wait status proven. Only a clean exit after a confirmed
    /// admitted session completes cleanly; all other deaths require trusted
    /// reauthentication, except an eligible startup fallback after retirement
    /// proof limited to confirmed pre-admission death or spawn failure.
    pub fn on_authority_terminated(&mut self, clean: bool, now_ms: u64) -> SupervisorDecision {
        if !self.authority_active() {
            return SupervisorDecision::Continue;
        }
        self.health = HealthState::ConfirmedTerminated;
        if clean && self.session_begun && self.admission == AdmissionState::Admitted {
            self.record(TransitionKind::AuthorityCleanExit, None, None, now_ms);
            return self.enter_complete(CompletionReason::AuthorityExited, now_ms);
        }
        self.record(TransitionKind::AuthorityTerminated, None, None, now_ms);
        match self.admission {
            AdmissionState::Admitted => {
                self.enter_auth(AuthReason::ReauthenticationRequired, now_ms)
            }
            AdmissionState::PreAdmission => {
                if self.session_begun {
                    // Defensive: never fall back if any release evidence exists.
                    return self.enter_auth(AuthReason::AdmissionAmbiguous, now_ms);
                }
                self.enter_startup_fallback(StartupFallbackProof::PreAdmissionUnreleased, now_ms)
            }
            AdmissionState::Unknown | AdmissionState::Ambiguous | AdmissionState::SpawnFailed => {
                self.admission = AdmissionState::Ambiguous;
                self.enter_auth(AuthReason::AdmissionAmbiguous, now_ms)
            }
            AdmissionState::Releasing => self.enter_auth(AuthReason::AdmissionAmbiguous, now_ms),
        }
    }

    pub fn on_retirement_proven(&mut self, now_ms: u64) -> SupervisorDecision {
        if self.phase != SupervisorPhase::PendingRetirement {
            return SupervisorDecision::Continue;
        }
        let proof_valid = match self.fallback_proof {
            StartupFallbackProof::SpawnFailed => self.admission == AdmissionState::SpawnFailed,
            StartupFallbackProof::PreAdmissionUnreleased => {
                self.admission == AdmissionState::PreAdmission
            }
            StartupFallbackProof::None => false,
        } && !self.session_begun;
        if !proof_valid {
            self.record(TransitionKind::RetirementUnproven, None, None, now_ms);
            return self.enter_auth(AuthReason::AdmissionAmbiguous, now_ms);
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

    fn pre_admission(fresh: bool, fallback: bool) -> (SessionSupervisor, u64) {
        let (mut sup, t) = started(fresh, fallback);
        assert_eq!(
            sup.on_admission_pre_admission(t),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.admission, AdmissionState::PreAdmission);
        (sup, t + 1)
    }

    fn admitted(fresh: bool, fallback: bool) -> (SessionSupervisor, u64) {
        let (mut sup, t) = pre_admission(fresh, fallback);
        assert_eq!(
            sup.on_admission_release_sent(t),
            SupervisorDecision::Continue
        );
        assert_eq!(
            sup.on_admission_admitted(t + 1),
            SupervisorDecision::Continue
        );
        (sup, t + 2)
    }

    fn ready(fresh: bool, fallback: bool) -> (SessionSupervisor, u64) {
        let (mut sup, t) = admitted(fresh, fallback);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, ObservedAdmission::Admitted, t),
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
            sup.on_authority_status(LOCKED, ObservedAdmission::Admitted, t + 10),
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
        // Observed locked state is diagnostic only: identical fail-closed result.
        let (mut sup, t) = ready(true, true);
        assert_eq!(
            sup.on_authority_status(LOCKED, ObservedAdmission::Admitted, t),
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
        let (mut sup, t) = pre_admission(false, true);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::StartupUnproven
            }
        );
        let (mut sup, t) = pre_admission(true, true);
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

        let (mut sup, t) = pre_admission(true, false);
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
        let (mut sup, t) = pre_admission(true, true);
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
        let (mut sup, t) = pre_admission(true, true);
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
            let (mut sup, t) = pre_admission(true, true);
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
        let _ = sup.on_authority_status(UNLOCKED, ObservedAdmission::PreAdmission, 1);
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
                sup.on_authority_status(UNLOCKED, ObservedAdmission::Admitted, t),
                SupervisorDecision::Continue
            );
            t += 1;
        }
        assert_eq!(sup.transitions, base_transitions);
        assert_eq!(sup.receipt_len, base_len);
        let entries = &sup.receipt[..sup.receipt_len];
        assert_eq!(entries[0].kind, TransitionKind::SupervisorStart);
        assert_eq!(entries[1].kind, TransitionKind::AuthorityStart);
        assert_eq!(entries[2].kind, TransitionKind::AdmissionPreAdmission);
        assert_eq!(entries[3].kind, TransitionKind::AdmissionReleased);
        assert_eq!(entries[4].kind, TransitionKind::AdmissionAdmitted);
        assert_eq!(entries[5].kind, TransitionKind::AuthorityReady);

        let (mut sup, mut t) = ready(true, true);
        for _ in 0..(RECEIPT_CAPACITY + 10) {
            t += 1;
            let _ = sup.on_probe_miss(t);
            t += 1;
            if sup.health == HealthState::TemporarilyUnresponsive {
                let _ = sup.on_authority_status(UNLOCKED, ObservedAdmission::Admitted, t);
            }
        }
        assert!(sup.receipt_len <= RECEIPT_CAPACITY);
        assert!(sup.transitions >= RECEIPT_CAPACITY as u64);
    }

    #[test]
    fn unconfirmed_or_ambiguous_admission_death_never_falls_back() {
        // Died before any pre-admission confirmation: never startup fallback.
        for clean in [false, true] {
            let (mut sup, t) = started(true, true);
            assert_eq!(
                sup.on_authority_terminated(clean, t),
                SupervisorDecision::AuthRequired {
                    reason: AuthReason::AdmissionAmbiguous
                }
            );
            assert_eq!(sup.fallback_attempts, 0);
            assert!(!sup.session_begun);
        }
        // Malformed/contradictory admission evidence is sticky.
        let (mut sup, t) = pre_admission(true, true);
        assert_eq!(sup.on_admission_ambiguous(t), SupervisorDecision::Continue);
        assert_eq!(
            sup.on_admission_pre_admission(t + 1),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.admission, AdmissionState::Ambiguous);
        assert_eq!(
            sup.on_authority_terminated(false, t + 2),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::AdmissionAmbiguous
            }
        );
        // Status claiming admitted without a confirmed release is ambiguous.
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, ObservedAdmission::Admitted, t),
            SupervisorDecision::Continue
        );
        assert_eq!(sup.admission, AdmissionState::Ambiguous);
        assert!(sup.session_begun);
        assert_eq!(
            sup.on_authority_terminated(false, t + 1),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::AdmissionAmbiguous
            }
        );
    }

    #[test]
    fn startup_fallback_requires_and_records_positive_proof_basis() {
        let (mut sup, t) = pre_admission(true, true);
        assert_eq!(sup.fallback_proof, StartupFallbackProof::None);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::VerifyRetirement
        );
        assert_eq!(
            sup.fallback_proof,
            StartupFallbackProof::PreAdmissionUnreleased
        );
        assert_eq!(sup.fallback_proof.label(), "pre_admission_unreleased");
        assert_eq!(
            sup.on_retirement_proven(t + 1),
            SupervisorDecision::StartFallback { attempt: 1 }
        );

        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_spawn_failed(t),
            SupervisorDecision::VerifyRetirement
        );
        assert_eq!(sup.fallback_proof, StartupFallbackProof::SpawnFailed);
        assert_eq!(sup.fallback_proof.label(), "spawn_failed");

        // Unconfirmed/ambiguous death never acquires a fallback proof basis.
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::AdmissionAmbiguous
            }
        );
        assert_eq!(sup.fallback_proof, StartupFallbackProof::None);
    }

    #[test]
    fn spawn_failed_is_distinct_from_unknown_and_permits_startup_fallback() {
        let (mut sup, t) = started(true, true);
        assert_eq!(
            sup.on_authority_spawn_failed(t),
            SupervisorDecision::VerifyRetirement
        );
        assert_eq!(sup.admission, AdmissionState::SpawnFailed);
        assert_eq!(sup.admission.label(), "spawn_failed");
        assert!(!sup.session_begun);
        assert_eq!(
            sup.on_retirement_proven(t + 1),
            SupervisorDecision::StartFallback { attempt: 1 }
        );
        for (fresh, fallback, reason) in [
            (false, true, AuthReason::StartupUnproven),
            (true, false, AuthReason::FallbackNotConfigured),
        ] {
            let (mut sup, t) = started(fresh, fallback);
            assert_eq!(
                sup.on_authority_spawn_failed(t),
                SupervisorDecision::AuthRequired { reason }
            );
        }
        // Spawn failure never overrides pre-existing admission evidence.
        let (mut sup, t) = pre_admission(true, true);
        assert_eq!(
            sup.on_authority_spawn_failed(t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::AdmissionAmbiguous
            }
        );
        assert_eq!(sup.admission, AdmissionState::PreAdmission);
    }

    #[test]
    fn release_before_admitted_ack_is_ambiguous_and_never_falls_back() {
        for clean in [false, true] {
            let (mut sup, t) = pre_admission(true, true);
            assert_eq!(
                sup.on_admission_release_sent(t),
                SupervisorDecision::Continue
            );
            assert_eq!(sup.admission, AdmissionState::Releasing);
            assert!(sup.session_begun);
            assert_eq!(
                sup.on_authority_terminated(clean, t + 1),
                SupervisorDecision::AuthRequired {
                    reason: AuthReason::AdmissionAmbiguous
                }
            );
        }
    }

    #[test]
    fn admitted_death_without_any_status_poll_requires_reauth() {
        let (mut sup, t) = admitted(true, true);
        assert!(sup.session_begun);
        assert_eq!(
            sup.on_authority_terminated(false, t),
            SupervisorDecision::AuthRequired {
                reason: AuthReason::ReauthenticationRequired
            }
        );
        assert_eq!(sup.fallback_attempts, 0);
        let (mut sup, t) = admitted(true, true);
        assert_eq!(
            sup.on_authority_terminated(true, t),
            SupervisorDecision::Complete {
                reason: CompletionReason::AuthorityExited
            }
        );
    }

    #[test]
    fn auth_required_is_terminal_and_further_observations_are_inert() {
        let (mut sup, t) = started(true, true);
        let _ = sup.on_authority_terminated(false, t);
        let _ = sup.on_retirement_unproven(t + 1);
        assert_eq!(sup.phase, SupervisorPhase::AuthRequired);
        assert_eq!(
            sup.on_authority_status(UNLOCKED, ObservedAdmission::Admitted, t + 2),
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
