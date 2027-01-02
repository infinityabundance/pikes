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
//! - A bounded failure-rate budget runs alongside the consecutive rule: the
//!   policy keeps a fixed-capacity ring of recent preferred-presenter failure
//!   timestamps (monotonic milliseconds supplied by the authority only on
//!   failure events). More than `FALLBACK_MAX_FAILURES_IN_WINDOW - 1` failures
//!   within `FALLBACK_FAILURE_WINDOW_MS` trigger fallback even when every
//!   crash is followed by a verified `Running` restoration. This catches a
//!   renderer that repeatedly restores and then crashes on subsequent client
//!   activity without doing any work on the frame hot path.
//! - Once fallen back the policy never promotes back to the preferred
//!   presenter (no flapping); subsequent software failures are governed by the
//!   core's bounded restart/degraded path.
#![deny(unsafe_code)]

use super::FailureReason;

/// Consecutive accelerated failures (without a verified Running restoration
/// between them) after which the supervisor switches to the software worker.
pub const FALLBACK_MAX_CONSECUTIVE_FAILURES: u32 = 3;
/// Sliding monotonic window for the bounded failure-rate budget (60 s).
pub const FALLBACK_FAILURE_WINDOW_MS: u64 = 60_000;
/// Number of preferred-presenter failures within the window that triggers
/// fallback even when a verified restoration succeeds after each failure.
pub const FALLBACK_MAX_FAILURES_IN_WINDOW: u32 = 5;
/// Fixed capacity of the recent-failure timestamp ring (bounded memory, no
/// allocation; at least `FALLBACK_MAX_FAILURES_IN_WINDOW` entries).
pub const FALLBACK_FAILURE_RING_CAPACITY: usize = 8;

label_enum! {
    /// Neutral presenter selector. The authority only passes the label to the
    /// worker command line; it never interprets renderer types.
    pub enum PresenterMode {
        Software => "software",
        Accelerated => "accelerated",
        /// Feature-gated guest presentation worker mode (synthetic court only).
        Guest => "guest",
        /// Feature-gated nested parent-Wayland presentation worker mode.
        Nested => "nested",
    }
}

impl PresenterMode {
    /// Stable bounded code used in the fixed-layout diagnostic journal. Codes
    /// follow the closed `ALL` order starting at one.
    pub fn code(self) -> u64 {
        Self::ALL
            .iter()
            .position(|mode| *mode == self)
            .map_or(0, |index| index as u64 + 1)
    }

    /// Fallback target for this presenter preference, if any.
    pub fn fallback_target(self) -> Option<PresenterMode> {
        match self {
            Self::Accelerated => Some(Self::Software),
            Self::Software | Self::Guest | Self::Nested => None,
        }
    }
}

label_enum! {
    /// Deterministic reason recorded for a presenter fallback transition.
    pub enum FallbackReason {
        /// The preferred presenter failed before ever reaching a verified Running
        /// restoration (initial startup/readiness failure or spawn refusal).
        StartupFailure => "startup_failure",
        /// The preferred presenter accumulated the configured consecutive failure
        /// threshold without an intervening verified Running restoration.
        ConsecutiveFailures => "consecutive_failures",
        /// The preferred presenter exceeded the bounded failure-rate budget
        /// within the sliding window, even across successful restorations.
        FailureRate => "failure_rate",
    }
}

impl FallbackReason {
    /// Stable bounded code used in the fixed-layout diagnostic journal. Codes
    /// follow the closed `ALL` order starting at one.
    pub fn code(self) -> u64 {
        Self::ALL
            .iter()
            .position(|reason| *reason == self)
            .map_or(0, |index| index as u64 + 1)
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
    max_failures_in_window: u32,
    failure_window_ms: u64,
    /// Fixed ring of recent preferred-presenter failure event timestamps
    /// (monotonic ms). Oldest entry is at `failure_ring_next` when full.
    failure_ring: [u64; FALLBACK_FAILURE_RING_CAPACITY],
    failure_ring_len: usize,
    failure_ring_next: usize,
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
            max_failures_in_window: FALLBACK_MAX_FAILURES_IN_WINDOW,
            failure_window_ms: FALLBACK_FAILURE_WINDOW_MS,
            failure_ring: [0; FALLBACK_FAILURE_RING_CAPACITY],
            failure_ring_len: 0,
            failure_ring_next: 0,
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

    /// Testable constructor with an explicit bounded failure-rate budget.
    pub fn with_failure_budget(
        preferred: PresenterMode,
        max_failures_in_window: u32,
        failure_window_ms: u64,
    ) -> Self {
        let mut policy = Self::new(preferred);
        policy.max_failures_in_window = max_failures_in_window.max(1);
        policy.failure_window_ms = failure_window_ms.max(1);
        policy
    }

    pub fn max_failures_in_window(&self) -> u32 {
        self.max_failures_in_window
    }

    pub fn failure_window_ms(&self) -> u64 {
        self.failure_window_ms
    }

    pub fn failure_ring_capacity(&self) -> usize {
        FALLBACK_FAILURE_RING_CAPACITY
    }

    /// Count recent failure timestamps still inside the sliding window ending
    /// at `now_ms`. Pure and bounded by the fixed ring capacity.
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
        self.failure_ring_next = (self.failure_ring_next + 1) % FALLBACK_FAILURE_RING_CAPACITY;
        if self.failure_ring_len < FALLBACK_FAILURE_RING_CAPACITY {
            self.failure_ring_len += 1;
        }
    }

    pub fn preferred(&self) -> PresenterMode {
        self.preferred
    }

    pub fn current(&self) -> PresenterMode {
        self.current
    }

    /// True when the active presenter uses the software presentation worker,
    /// which accepts compact incremental Present patch descriptors.
    pub fn software_worker(&self) -> bool {
        self.current == PresenterMode::Software || self.current == PresenterMode::Nested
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
    /// epoch the supervisor will assign to the replacement worker. `now_ms` is
    /// a monotonic event timestamp supplied only on failure transitions (never
    /// on the frame path).
    pub fn on_worker_failed(
        &mut self,
        _reason: FailureReason,
        next_epoch: u64,
        now_ms: u64,
    ) -> PresenterOutcome {
        // Only failures of the preferred presenter before fallback count
        // toward a presenter transition. Software failures after fallback are
        // bounded by the core's normal restart/degraded policy.
        if self.fallback_used || self.current != self.preferred {
            return PresenterOutcome::Stay;
        }
        self.preferred_failures = self.preferred_failures.saturating_add(1);
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.record_failure_timestamp(now_ms);
        let failures_in_window = self.failures_in_window(now_ms);
        let Some(target) = self.preferred.fallback_target() else {
            return PresenterOutcome::Stay;
        };
        let trigger = if !self.startup_healthy {
            Some((FallbackReason::StartupFailure, self.consecutive_failures))
        } else if self.consecutive_failures >= self.max_consecutive_failures {
            Some((
                FallbackReason::ConsecutiveFailures,
                self.consecutive_failures,
            ))
        } else if failures_in_window >= self.max_failures_in_window {
            Some((FallbackReason::FailureRate, failures_in_window))
        } else {
            None
        };
        let Some((reason, failures)) = trigger else {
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
            failures,
            epoch: next_epoch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail(policy: &mut PresenterFallback, epoch: u64) -> PresenterOutcome {
        policy.on_worker_failed(FailureReason::Exit, epoch, 0)
    }

    fn fail_at(policy: &mut PresenterFallback, epoch: u64, now_ms: u64) -> PresenterOutcome {
        policy.on_worker_failed(FailureReason::Exit, epoch, now_ms)
    }

    #[test]
    fn startup_failure_before_first_running_falls_back_immediately() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        assert_eq!(policy.current(), PresenterMode::Accelerated);
        assert!(!policy.startup_healthy());
        let outcome = policy.on_worker_failed(FailureReason::SpawnFailed, 2, 0);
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
    fn nested_presenter_labels_and_codes_are_stable() {
        assert_eq!(PresenterMode::Nested.label(), "nested");
        assert_eq!(PresenterMode::Nested.code(), 4);
        assert_eq!(PresenterMode::Guest.label(), "guest");
        assert_eq!(PresenterMode::Guest.code(), 3);
    }

    #[test]
    fn software_and_guest_preferences_never_fall_back() {
        for preferred in [
            PresenterMode::Software,
            PresenterMode::Guest,
            PresenterMode::Nested,
        ] {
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
            outcome = policy.on_worker_failed(reason, 2 + index as u64, index as u64);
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

    #[test]
    fn repeated_restore_then_crash_cycles_trigger_failure_rate_budget() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        policy.on_worker_running();
        // Every crash is followed by a verified Running restoration, so the
        // consecutive streak stays at 1; the bounded failure-rate budget must
        // still trigger on the fifth failure inside the 60 s window.
        for index in 0..4u64 {
            let now = 1_000 + index * 5_000;
            assert_eq!(fail_at(&mut policy, 2 + index, now), PresenterOutcome::Stay);
            assert_eq!(policy.consecutive_failures(), 1);
            policy.on_worker_running();
            assert_eq!(policy.consecutive_failures(), 0);
            assert_eq!(policy.failures_in_window(now), (index + 1) as u32);
        }
        let outcome = fail_at(&mut policy, 6, 21_000);
        assert_eq!(
            outcome,
            PresenterOutcome::Fallback {
                from: PresenterMode::Accelerated,
                to: PresenterMode::Software,
                reason: FallbackReason::FailureRate,
                failures: FALLBACK_MAX_FAILURES_IN_WINDOW,
                epoch: 6,
            }
        );
        assert_eq!(policy.current(), PresenterMode::Software);
        assert_eq!(policy.fallback_reason(), Some(FallbackReason::FailureRate));
        assert_eq!(policy.fallback_epoch(), Some(6));
        assert_eq!(policy.transitions(), 1);
        assert_eq!(policy.preferred_failures(), 5);
        // One-way: further failures do not flap or grow the counter.
        policy.on_worker_running();
        assert_eq!(fail_at(&mut policy, 7, 22_000), PresenterOutcome::Stay);
        assert_eq!(policy.current(), PresenterMode::Software);
        assert_eq!(policy.preferred_failures(), 5);
        assert_eq!(policy.transitions(), 1);
    }

    #[test]
    fn slow_failures_separated_beyond_window_stay_accelerated() {
        let mut policy = PresenterFallback::new(PresenterMode::Accelerated);
        policy.on_worker_running();
        let window = FALLBACK_FAILURE_WINDOW_MS;
        for index in 0..12u64 {
            let now = index * (window + 1);
            assert_eq!(fail_at(&mut policy, 2 + index, now), PresenterOutcome::Stay);
            policy.on_worker_running();
            assert_eq!(policy.failures_in_window(now), 1);
            assert!(!policy.fallback_used());
        }
        assert_eq!(policy.current(), PresenterMode::Accelerated);
        assert_eq!(policy.preferred_failures(), 12);
        assert_eq!(policy.transitions(), 0);
    }

    #[test]
    fn failure_window_boundary_is_inclusive_and_ring_is_bounded() {
        let mut policy =
            PresenterFallback::with_failure_budget(PresenterMode::Accelerated, 3, 1000);
        policy.on_worker_running();
        // Boundary: an old failure exactly 1000 ms back still counts.
        assert_eq!(fail_at(&mut policy, 2, 0), PresenterOutcome::Stay);
        policy.on_worker_running();
        assert_eq!(fail_at(&mut policy, 3, 500), PresenterOutcome::Stay);
        policy.on_worker_running();
        let outcome = fail_at(&mut policy, 4, 1000);
        assert!(matches!(
            outcome,
            PresenterOutcome::Fallback {
                reason: FallbackReason::FailureRate,
                failures: 3,
                ..
            }
        ));
        assert!(
            FALLBACK_FAILURE_RING_CAPACITY >= FALLBACK_MAX_FAILURES_IN_WINDOW as usize,
            "failure ring capacity must cover the default budget"
        );

        // Ring stays fixed-size: many separated failures overwrite the oldest
        // without allocation or unbounded growth.
        let mut slow = PresenterFallback::with_failure_budget(PresenterMode::Accelerated, 100, 10);
        slow.on_worker_running();
        for index in 0..(FALLBACK_FAILURE_RING_CAPACITY as u64 * 4) {
            let now = index * 1000;
            assert_eq!(fail_at(&mut slow, 2 + index, now), PresenterOutcome::Stay);
            assert_eq!(slow.failures_in_window(now), 1);
            slow.on_worker_running();
        }
        assert_eq!(slow.failure_ring_capacity(), FALLBACK_FAILURE_RING_CAPACITY);
        assert_eq!(slow.current(), PresenterMode::Accelerated);
        assert!(!slow.fallback_used());
    }
}
