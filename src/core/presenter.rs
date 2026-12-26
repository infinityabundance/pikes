//! Bounded presenter selection and accelerated-to-software fallback policy.
//!
//! Pure deterministic state: no clocks, IO, protocol handles, process handles
//! or renderer types. The session authority feeds worker failure outcomes here
//! and executes the returned `Fallback` transition through the existing
//! neutral presenter mode plumbing (`--presenter` on the worker command line
//! and `worker_presenter=` in status).
//!
//! Policy (one-way, stable, bounded):
//! - Only an accelerated preference has a fallback target (software).
//! - A failure before the preferred presenter has ever reached a verified
//!   `Running` restoration is an immediate startup failure.
//! - After it has been healthy, fallback occurs on
//!   `FALLBACK_MAX_CONSECUTIVE_FAILURES` consecutive failures without a
//!   verified `Running` restoration in between. A single crash followed by a
//!   successful replacement restoration resets the streak and stays on the
//!   preferred presenter.
//! - Once fallen back the policy never promotes back to the preferred
//!   presenter (no flapping); subsequent software failures are governed by the
//!   core's bounded restart/degraded path.
#![deny(unsafe_code)]

use super::FailureReason;

/// Consecutive accelerated failures (without a verified Running restoration
/// between them) after which the supervisor switches to the software worker.
pub const FALLBACK_MAX_CONSECUTIVE_FAILURES: u32 = 3;

/// Neutral presenter selector. The authority only passes the label to the
/// worker command line; it never interprets renderer types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenterMode {
    Software,
    Accelerated,
    /// Feature-gated guest presentation worker mode (synthetic court only).
    Guest,
}

impl PresenterMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Software => "software",
            Self::Accelerated => "accelerated",
            Self::Guest => "guest",
        }
    }

    /// Stable bounded code used in the fixed-layout diagnostic journal.
    pub fn code(self) -> u64 {
        match self {
            Self::Software => 1,
            Self::Accelerated => 2,
            Self::Guest => 3,
        }
    }

    /// Fallback target for this presenter preference, if any.
    pub fn fallback_target(self) -> Option<PresenterMode> {
        match self {
            Self::Accelerated => Some(Self::Software),
            Self::Software | Self::Guest => None,
        }
    }
}

/// Deterministic reason recorded for a presenter fallback transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    /// The preferred presenter failed before ever reaching a verified Running
    /// restoration (initial startup/readiness failure or spawn refusal).
    StartupFailure,
    /// The preferred presenter accumulated the configured consecutive failure
    /// threshold without an intervening verified Running restoration.
    ConsecutiveFailures,
}

impl FallbackReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::StartupFailure => "startup_failure",
            Self::ConsecutiveFailures => "consecutive_failures",
        }
    }

    /// Stable bounded code used in the fixed-layout diagnostic journal.
    pub fn code(self) -> u64 {
        match self {
            Self::StartupFailure => 1,
            Self::ConsecutiveFailures => 2,
        }
    }
}

/// Decision returned for one failure of the current epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenterOutcome {
    Stay,
    Fallback {
        from: PresenterMode,
        to: PresenterMode,
        reason: FallbackReason,
        failures: u32,
        /// Epoch that the supervisor will use for the first fallback worker.
        epoch: u64,
    },
}

/// Pure one-way presenter selection state.
#[derive(Clone, Debug)]
pub struct PresenterFallback {
    preferred: PresenterMode,
    current: PresenterMode,
    max_consecutive_failures: u32,
    startup_healthy: bool,
    consecutive_failures: u32,
    preferred_failures: u64,
    fallback_used: bool,
    fallback_reason: Option<FallbackReason>,
    fallback_epoch: Option<u64>,
    transitions: u32,
}

impl PresenterFallback {
    pub fn new(preferred: PresenterMode) -> Self {
        Self {
            preferred,
            current: preferred,
            max_consecutive_failures: FALLBACK_MAX_CONSECUTIVE_FAILURES,
            startup_healthy: false,
            consecutive_failures: 0,
            preferred_failures: 0,
            fallback_used: false,
            fallback_reason: None,
            fallback_epoch: None,
            transitions: 0,
        }
    }

    /// Testable constructor with an explicit bounded consecutive threshold.
    pub fn with_max_consecutive_failures(preferred: PresenterMode, max: u32) -> Self {
        let mut policy = Self::new(preferred);
        policy.max_consecutive_failures = max.max(1);
        policy
    }

    pub fn preferred(&self) -> PresenterMode {
        self.preferred
    }

    pub fn current(&self) -> PresenterMode {
        self.current
    }

    pub fn max_consecutive_failures(&self) -> u32 {
        self.max_consecutive_failures
    }

    pub fn startup_healthy(&self) -> bool {
        self.startup_healthy
    }

    pub fn consecutive_failures(&self) -> u32 {
        self.consecutive_failures
    }

    pub fn preferred_failures(&self) -> u64 {
        self.preferred_failures
    }

    pub fn fallback_used(&self) -> bool {
        self.fallback_used
    }

    pub fn fallback_reason(&self) -> Option<FallbackReason> {
        self.fallback_reason
    }

    pub fn fallback_epoch(&self) -> Option<u64> {
        self.fallback_epoch
    }

    pub fn transitions(&self) -> u32 {
        self.transitions
    }

    /// Record a verified worker restoration reaching the Running phase under
    /// the current presenter. Marks startup healthy and resets the failure
    /// streak so isolated recoveries never trigger fallback.
    pub fn on_worker_running(&mut self) {
        self.startup_healthy = true;
        self.consecutive_failures = 0;
    }

    /// Record one failed epoch for the current presenter. `next_epoch` is the
    /// epoch the supervisor will assign to the replacement worker.
    pub fn on_worker_failed(
        &mut self,
        _reason: FailureReason,
        next_epoch: u64,
    ) -> PresenterOutcome {
        // Only failures of the preferred presenter before fallback count
        // toward a presenter transition. Software failures after fallback are
        // bounded by the core's normal restart/degraded policy.
        if self.fallback_used || self.current != self.preferred {
            return PresenterOutcome::Stay;
        }
        self.preferred_failures = self.preferred_failures.saturating_add(1);
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        let Some(target) = self.preferred.fallback_target() else {
            return PresenterOutcome::Stay;
        };
        let trigger = if !self.startup_healthy {
            Some(FallbackReason::StartupFailure)
        } else if self.consecutive_failures >= self.max_consecutive_failures {
            Some(FallbackReason::ConsecutiveFailures)
        } else {
            None
        };
        let Some(reason) = trigger else {
            return PresenterOutcome::Stay;
        };
        self.current = target;
        self.fallback_used = true;
        self.fallback_reason = Some(reason);
        self.fallback_epoch = Some(next_epoch);
        self.transitions = self.transitions.saturating_add(1);
        PresenterOutcome::Fallback {
            from: self.preferred,
            to: target,
            reason,
            failures: self.consecutive_failures,
            epoch: next_epoch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(policy: &mut PresenterFallback, epoch: u64) -> PresenterOutcome {
        policy.on_worker_failed(FailureReason::Exit, epoch)
    }

    #[test]
    fn startup_failure_before_first_running_falls_back_immediately() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        assert_eq!(policy.current(), PresenterMode::Accelerated);
        assert!(!policy.startup_healthy());
        let outcome = policy.on_worker_failed(FailureReason::SpawnFailed, 2);
        assert_eq!(
            outcome,
            PresenterOutcome::Fallback {
                from: PresenterMode::Accelerated,
                to: PresenterMode::Software,
                reason: FallbackReason::StartupFailure,
                failures: 1,
                epoch: 2,
            }
        );
        assert_eq!(policy.current(), PresenterMode::Software);
        assert!(policy.fallback_used());
        assert_eq!(
            policy.fallback_reason(),
            Some(FallbackReason::StartupFailure)
        );
        assert_eq!(policy.fallback_epoch(), Some(2));
        assert_eq!(policy.transitions(), 1);
        assert_eq!(policy.preferred_failures(), 1);
    }

    #[test]
    fn single_runtime_crash_and_recovery_does_not_fall_back() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        policy.on_worker_running();
        // One crash, then the replacement restores and resets the streak.
        assert_eq!(fail(&mut policy, 2), PresenterOutcome::Stay);
        assert_eq!(policy.consecutive_failures(), 1);
        assert_eq!(policy.current(), PresenterMode::Accelerated);
        assert!(!policy.fallback_used());
        policy.on_worker_running();
        assert_eq!(policy.consecutive_failures(), 0);
        // Another isolated crash still stays on the preferred presenter.
        assert_eq!(fail(&mut policy, 3), PresenterOutcome::Stay);
        assert_eq!(policy.preferred_failures(), 2);
        assert_eq!(policy.transitions(), 0);
        assert!(!policy.fallback_used());
    }

    #[test]
    fn repeated_runtime_failures_fall_back_at_threshold_and_never_flap() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        policy.on_worker_running();
        assert_eq!(fail(&mut policy, 2), PresenterOutcome::Stay);
        assert_eq!(fail(&mut policy, 3), PresenterOutcome::Stay);
        assert_eq!(policy.consecutive_failures(), 2);
        let outcome = fail(&mut policy, 4);
        assert_eq!(
            outcome,
            PresenterOutcome::Fallback {
                from: PresenterMode::Accelerated,
                to: PresenterMode::Software,
                reason: FallbackReason::ConsecutiveFailures,
                failures: FALLBACK_MAX_CONSECUTIVE_FAILURES,
                epoch: 4,
            }
        );
        assert_eq!(policy.current(), PresenterMode::Software);
        assert_eq!(policy.transitions(), 1);
        assert_eq!(
            policy.fallback_reason(),
            Some(FallbackReason::ConsecutiveFailures)
        );
        assert_eq!(policy.fallback_epoch(), Some(4));
        assert_eq!(policy.preferred_failures(), 3);

        // No flapping: once on software, further failures never switch modes
        // or count as preferred-presenter failures.
        policy.on_worker_running();
        for epoch in 5..12 {
            assert_eq!(fail(&mut policy, epoch), PresenterOutcome::Stay);
        }
        assert_eq!(policy.current(), PresenterMode::Software);
        assert_eq!(policy.transitions(), 1);
        assert_eq!(policy.preferred_failures(), 3);
        assert_eq!(policy.fallback_epoch(), Some(4));
    }

    #[test]
    fn threshold_is_inclusive_and_never_zero() {
        let mut policy =
            PresenterFallback::with_max_consecutive_failures(PresenterMode::Accelerated, 0);
        assert_eq!(policy.max_consecutive_failures(), 1);
        policy.on_worker_running();
        let outcome = fail(&mut policy, 2);
        assert!(matches!(
            outcome,
            PresenterOutcome::Fallback {
                reason: FallbackReason::ConsecutiveFailures,
                failures: 1,
                epoch: 2,
                ..
            }
        ));
    }

    #[test]
    fn software_and_guest_preferences_never_fall_back() {
        for preferred in [PresenterMode::Software, PresenterMode::Guest] {
            let mut policy = PresenterFallback::new(preferred);
            assert_eq!(preferred.fallback_target(), None);
            for epoch in 2..8 {
                assert_eq!(fail(&mut policy, epoch), PresenterOutcome::Stay);
            }
            assert_eq!(policy.current(), preferred);
            assert_eq!(policy.preferred(), preferred);
            assert!(!policy.fallback_used());
            assert_eq!(policy.transitions(), 0);
            assert_eq!(policy.fallback_reason(), None);
            assert_eq!(policy.fallback_epoch(), None);
        }
    }

    #[test]
    fn all_failure_reasons_count_toward_the_same_bounded_policy() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        policy.on_worker_running();
        let reasons = [
            FailureReason::Exit,
            FailureReason::Stall,
            FailureReason::Protocol,
            FailureReason::SpawnFailed,
            FailureReason::WorkerError,
        ];
        let mut outcome = PresenterOutcome::Stay;
        let mut counted = 0usize;
        for (index, reason) in reasons.into_iter().enumerate() {
            outcome = policy.on_worker_failed(reason, 2 + index as u64);
            counted += 1;
            if counted < FALLBACK_MAX_CONSECUTIVE_FAILURES as usize {
                assert_eq!(outcome, PresenterOutcome::Stay);
            } else {
                break;
            }
        }
        assert!(matches!(
            outcome,
            PresenterOutcome::Fallback {
                reason: FallbackReason::ConsecutiveFailures,
                failures: 3,
                ..
            }
        ));
        assert_eq!(policy.current(), PresenterMode::Software);
    }
}
