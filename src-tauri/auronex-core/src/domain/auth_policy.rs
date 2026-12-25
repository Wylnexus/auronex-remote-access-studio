//! Bounded authentication attempts (PRD §6 / RT-06-08).
//!
//! Requirement: a failed authentication shows a short reason and the user
//! retries *manually*; the number of attempts and the wait between them
//! must be bounded. This module only encodes those bounds — it performs no
//! I/O and stores no credentials.
//!
//! Numeric bounds are **candidate values pending confirmation**
//! (OPEN_QUESTIONS Q-12). They are constants so a confirmed value is a
//! one-line change, and every test below reads them instead of hard-coding
//! numbers.

use std::time::{Duration, Instant};

/// Candidate maximum consecutive failed attempts per session.
/// **候选值待确认** (OPEN_QUESTIONS Q-12).
pub const CANDIDATE_MAX_AUTH_ATTEMPTS: u32 = 5;

/// Candidate delay before the first manual retry.
/// **候选值待确认** (OPEN_QUESTIONS Q-12).
pub const CANDIDATE_AUTH_BASE_DELAY_MS: u64 = 1_000;

/// Candidate ceiling for the accumulated wait between retries.
/// **候选值待确认** (OPEN_QUESTIONS Q-12).
pub const CANDIDATE_AUTH_MAX_DELAY_MS: u64 = 30_000;

/// Why a policy value was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthPolicyError {
    /// At least one attempt must be allowed, otherwise the user can never
    /// authenticate.
    ZeroAttempts,
    /// A zero base delay would allow unbounded retry speed.
    ZeroBaseDelay,
    /// A ceiling below the base delay is contradictory.
    MaxBelowBase,
}

impl std::fmt::Display for AuthPolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthPolicyError::ZeroAttempts => {
                write!(f, "the attempt limit must allow at least one attempt")
            }
            AuthPolicyError::ZeroBaseDelay => {
                write!(f, "the base retry delay must be greater than zero")
            }
            AuthPolicyError::MaxBelowBase => {
                write!(
                    f,
                    "the maximum retry delay must not be below the base delay"
                )
            }
        }
    }
}

impl std::error::Error for AuthPolicyError {}

/// Why a manual retry was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthAttemptError {
    /// The attempt budget for this session is used up; the user must open a
    /// new session (RT-06-07 / RT-06-08).
    AttemptsExhausted,
    /// The caller retried before the required wait elapsed.
    WaitNotElapsed { remaining_ms: u64 },
}

impl std::fmt::Display for AuthAttemptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AuthAttemptError::AttemptsExhausted => {
                write!(
                    f,
                    "too many failed attempts; open a new session to try again"
                )
            }
            AuthAttemptError::WaitNotElapsed { remaining_ms } => {
                write!(f, "please wait {remaining_ms} ms before trying again")
            }
        }
    }
}

impl std::error::Error for AuthAttemptError {}

/// Bounds on failed authentication attempts for one session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthAttemptPolicy {
    max_attempts: u32,
    base_delay: Duration,
    max_delay: Duration,
}

impl AuthAttemptPolicy {
    /// Values proposed in OPEN_QUESTIONS Q-12; **pending confirmation**.
    pub fn candidate_default() -> Self {
        AuthAttemptPolicy {
            max_attempts: CANDIDATE_MAX_AUTH_ATTEMPTS,
            base_delay: Duration::from_millis(CANDIDATE_AUTH_BASE_DELAY_MS),
            max_delay: Duration::from_millis(CANDIDATE_AUTH_MAX_DELAY_MS),
        }
    }

    /// Builds a policy from explicit values, rejecting unusable ones.
    pub fn new(
        max_attempts: u32,
        base_delay: Duration,
        max_delay: Duration,
    ) -> Result<Self, AuthPolicyError> {
        if max_attempts == 0 {
            return Err(AuthPolicyError::ZeroAttempts);
        }
        if base_delay.is_zero() {
            return Err(AuthPolicyError::ZeroBaseDelay);
        }
        if max_delay < base_delay {
            return Err(AuthPolicyError::MaxBelowBase);
        }
        Ok(AuthAttemptPolicy {
            max_attempts,
            base_delay,
            max_delay,
        })
    }

    pub fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    pub fn base_delay(&self) -> Duration {
        self.base_delay
    }

    pub fn max_delay(&self) -> Duration {
        self.max_delay
    }

    /// Delay required after `failures` consecutive failures, capped by
    /// `max_delay` so a long session cannot wait forever.
    fn delay_for(&self, failures: u32) -> Duration {
        if failures == 0 {
            return Duration::ZERO;
        }
        let shift = failures.saturating_sub(1).min(16);
        let factor = 1u64 << shift;
        let millis = self
            .base_delay
            .as_millis()
            .saturating_mul(factor as u128)
            .min(u128::from(u64::MAX)) as u64;
        Duration::from_millis(millis).min(self.max_delay)
    }
}

impl Default for AuthAttemptPolicy {
    fn default() -> Self {
        Self::candidate_default()
    }
}

/// Tracks the attempt budget for exactly one session.
///
/// Time is supplied by the caller as `Instant` so tests are deterministic
/// and no wall-clock or sleep is needed; the adapter layer passes
/// `Instant::now()`.
///
/// Note on the candidate values: with the default limit of 5 attempts the
/// waits actually observed are 1s, 2s, 4s and 8s (max 8s). The 30s ceiling
/// only binds when a policy allows 6 or more attempts (`delay_for(6)`), so
/// it is a formula cap rather than a wait the default policy reaches.
#[derive(Clone, Debug)]
pub struct AuthAttemptTracker {
    policy: AuthAttemptPolicy,
    failures: u32,
    last_failure_at: Option<Instant>,
}

impl AuthAttemptTracker {
    pub fn new(policy: AuthAttemptPolicy) -> Self {
        AuthAttemptTracker {
            policy,
            failures: 0,
            last_failure_at: None,
        }
    }

    pub fn with_candidate_default() -> Self {
        Self::new(AuthAttemptPolicy::candidate_default())
    }

    pub fn policy(&self) -> AuthAttemptPolicy {
        self.policy
    }

    /// Consecutive failures recorded so far.
    pub fn recorded_failures(&self) -> u32 {
        self.failures
    }

    /// Manual retries still available.
    pub fn remaining_attempts(&self) -> u32 {
        self.policy.max_attempts.saturating_sub(self.failures)
    }

    /// Whether the user must open a new session to try again.
    pub fn is_exhausted(&self) -> bool {
        self.failures >= self.policy.max_attempts
    }

    /// Records one more failed attempt at `now`.
    ///
    /// The wait between attempts is enforced here, not left to the caller:
    /// a failure that arrives before the required delay elapsed is refused
    /// with `WaitNotElapsed`. Once the budget is used up further failures
    /// are refused so the count cannot grow without bound.
    pub fn register_failure(&mut self, now: Instant) -> Result<(), AuthAttemptError> {
        if self.is_exhausted() {
            return Err(AuthAttemptError::AttemptsExhausted);
        }
        let required = self.policy.delay_for(self.failures);
        if let Some(last) = self.last_failure_at {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < required {
                return Err(AuthAttemptError::WaitNotElapsed {
                    remaining_ms: remaining_ms(required - elapsed),
                });
            }
        }
        self.failures = self.failures.saturating_add(1);
        self.last_failure_at = Some(now);
        Ok(())
    }

    /// Wait still required before the next manual retry, or `None` when
    /// the budget is used up.
    pub fn delay_before_next_attempt(&self, now: Instant) -> Option<Duration> {
        if self.is_exhausted() {
            return None;
        }
        let required = self.policy.delay_for(self.failures);
        let elapsed = self
            .last_failure_at
            .map(|last| now.saturating_duration_since(last))
            .unwrap_or(Duration::ZERO);
        Some(required.saturating_sub(elapsed))
    }

    /// Refuses a manual retry that has not yet waited the required time.
    pub fn check_retry_allowed(&self, now: Instant) -> Result<(), AuthAttemptError> {
        match self.delay_before_next_attempt(now) {
            None => Err(AuthAttemptError::AttemptsExhausted),
            Some(remaining) if !remaining.is_zero() => Err(AuthAttemptError::WaitNotElapsed {
                remaining_ms: remaining_ms(remaining),
            }),
            Some(_) => Ok(()),
        }
    }

    /// Clears the budget after a success or for a brand new session.
    /// Success never carries over to another session (RT-06-10).
    pub fn reset(&mut self) {
        self.failures = 0;
        self.last_failure_at = None;
    }
}

/// Rounds a positive sub-millisecond remainder up to 1 ms so the message
/// never claims "wait 0 ms" while a wait is still required.
fn remaining_ms(remaining: Duration) -> u64 {
    if remaining.is_zero() {
        return 0;
    }
    let millis = remaining.as_millis();
    if millis == 0 {
        1
    } else {
        millis.min(u128::from(u64::MAX)) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(max: u32, base_ms: u64, max_ms: u64) -> AuthAttemptPolicy {
        AuthAttemptPolicy::new(
            max,
            Duration::from_millis(base_ms),
            Duration::from_millis(max_ms),
        )
        .expect("valid policy")
    }

    #[test]
    fn candidate_defaults_are_usable_and_bounded() {
        let p = AuthAttemptPolicy::candidate_default();
        assert_eq!(p, AuthAttemptPolicy::default());
        assert_eq!(p.max_attempts(), CANDIDATE_MAX_AUTH_ATTEMPTS);
        assert!(p.max_attempts() >= 1, "the user must get at least one try");
        assert!(
            p.max_attempts() <= 10,
            "an unbounded attempt budget is not allowed (RT-06-08)"
        );
        assert!(p.base_delay() > Duration::ZERO);
        assert!(p.max_delay() >= p.base_delay());
        // The candidate values are the documented ones, so confirming a
        // different number is a one-line change.
        assert_eq!(
            p.base_delay(),
            Duration::from_millis(CANDIDATE_AUTH_BASE_DELAY_MS)
        );
        assert_eq!(
            p.max_delay(),
            Duration::from_millis(CANDIDATE_AUTH_MAX_DELAY_MS)
        );
    }

    #[test]
    fn zero_attempts_is_rejected() {
        assert_eq!(
            AuthAttemptPolicy::new(0, Duration::from_millis(1), Duration::from_millis(1)),
            Err(AuthPolicyError::ZeroAttempts)
        );
    }

    #[test]
    fn zero_base_delay_is_rejected() {
        assert_eq!(
            AuthAttemptPolicy::new(3, Duration::ZERO, Duration::from_millis(10)),
            Err(AuthPolicyError::ZeroBaseDelay),
            "a zero delay would allow unbounded retry speed"
        );
    }

    #[test]
    fn max_delay_below_base_is_rejected() {
        assert_eq!(
            AuthAttemptPolicy::new(3, Duration::from_millis(100), Duration::from_millis(50)),
            Err(AuthPolicyError::MaxBelowBase)
        );
    }

    #[test]
    fn budget_is_consumed_by_failures() {
        let t0 = Instant::now();
        let mut t = AuthAttemptTracker::new(policy(3, 10, 100));
        assert_eq!(t.remaining_attempts(), 3);
        assert!(!t.is_exhausted());
        t.register_failure(t0).expect("first");
        assert_eq!(t.recorded_failures(), 1);
        assert_eq!(t.remaining_attempts(), 2);
        t.register_failure(t0 + Duration::from_millis(10))
            .expect("second");
        t.register_failure(t0 + Duration::from_millis(30))
            .expect("third");
        assert!(t.is_exhausted());
        assert_eq!(t.remaining_attempts(), 0);
        assert_eq!(
            t.register_failure(t0 + Duration::from_secs(60)),
            Err(AuthAttemptError::AttemptsExhausted),
            "the count must not grow past the limit"
        );
        assert_eq!(t.recorded_failures(), 3);
    }

    #[test]
    fn delay_grows_and_is_capped() {
        let p = policy(6, 100, 250);
        assert_eq!(
            p.delay_for(0),
            Duration::ZERO,
            "no wait before the first try"
        );
        assert_eq!(p.delay_for(1), Duration::from_millis(100));
        assert_eq!(p.delay_for(2), Duration::from_millis(200));
        assert_eq!(p.delay_for(3), Duration::from_millis(250), "capped");
        assert_eq!(p.delay_for(4), Duration::from_millis(250));
        assert_eq!(p.delay_for(1_000), Duration::from_millis(250));
        assert_eq!(p.delay_for(u32::MAX), Duration::from_millis(250));
    }

    #[test]
    fn default_policy_waits_are_the_documented_sequence() {
        // 5 attempts -> waits 1s, 2s, 4s, 8s before attempts 2..5.
        let t0 = Instant::now();
        let mut t = AuthAttemptTracker::with_candidate_default();
        let waits = [
            Duration::from_secs(1),
            Duration::from_secs(2),
            Duration::from_secs(4),
            Duration::from_secs(8),
        ];
        let mut now = t0;
        t.register_failure(now).expect("attempt 1 fails");
        for wait in waits {
            assert_eq!(
                t.delay_before_next_attempt(now),
                Some(wait),
                "wait before the next attempt"
            );
            assert_eq!(
                t.check_retry_allowed(now + wait - Duration::from_millis(1)),
                Err(AuthAttemptError::WaitNotElapsed { remaining_ms: 1 })
            );
            assert_eq!(t.check_retry_allowed(now + wait), Ok(()));
            now += wait;
            t.register_failure(now).expect("next attempt fails in time");
        }
        assert!(
            t.is_exhausted(),
            "after 5 failures the user must open a new session"
        );
        assert_eq!(t.delay_before_next_attempt(now), None);
        assert!(waits.iter().max().copied().unwrap() < t.policy().max_delay());
    }

    #[test]
    fn failure_before_the_required_wait_is_refused_and_not_counted() {
        let t0 = Instant::now();
        let mut t = AuthAttemptTracker::new(policy(3, 100, 1_000));
        t.register_failure(t0).expect("first");
        // Trying to record the next failure too early is refused and does
        // not consume budget.
        assert_eq!(
            t.register_failure(t0 + Duration::from_millis(40)),
            Err(AuthAttemptError::WaitNotElapsed { remaining_ms: 60 })
        );
        assert_eq!(t.recorded_failures(), 1);
        assert_eq!(t.remaining_attempts(), 2);
        // At exactly the required delay it is accepted.
        t.register_failure(t0 + Duration::from_millis(100))
            .expect("second");
        assert_eq!(t.recorded_failures(), 2);
        // After the 2nd failure the next wait doubles to 200ms.
        assert_eq!(
            t.delay_before_next_attempt(t0 + Duration::from_millis(150)),
            Some(Duration::from_millis(150))
        );
    }

    #[test]
    fn exhausted_tracker_requires_a_new_session() {
        let t0 = Instant::now();
        let mut t = AuthAttemptTracker::new(policy(2, 10, 20));
        t.register_failure(t0).expect("first");
        t.register_failure(t0 + Duration::from_millis(10))
            .expect("second");
        assert!(t.is_exhausted());
        assert_eq!(
            t.delay_before_next_attempt(t0 + Duration::from_secs(60)),
            None
        );
        assert_eq!(
            t.check_retry_allowed(t0 + Duration::from_secs(3_600)),
            Err(AuthAttemptError::AttemptsExhausted),
            "waiting longer must not buy more attempts"
        );
    }

    #[test]
    fn retry_before_the_required_wait_is_refused() {
        let t0 = Instant::now();
        let mut t = AuthAttemptTracker::new(policy(3, 100, 1_000));
        assert_eq!(t.check_retry_allowed(t0), Ok(()));
        t.register_failure(t0).expect("first");
        assert_eq!(
            t.check_retry_allowed(t0 + Duration::from_millis(40)),
            Err(AuthAttemptError::WaitNotElapsed { remaining_ms: 60 })
        );
        assert_eq!(
            t.check_retry_allowed(t0 + Duration::from_millis(100)),
            Ok(())
        );
        assert_eq!(t.check_retry_allowed(t0 + Duration::from_secs(5)), Ok(()));
    }

    #[test]
    fn reset_clears_the_budget() {
        let t0 = Instant::now();
        let mut t = AuthAttemptTracker::new(policy(2, 10, 20));
        t.register_failure(t0).expect("first");
        t.register_failure(t0 + Duration::from_millis(10))
            .expect("second");
        assert!(t.is_exhausted());
        t.reset();
        assert!(!t.is_exhausted());
        assert_eq!(t.recorded_failures(), 0);
        assert_eq!(t.remaining_attempts(), 2);
        assert_eq!(
            t.delay_before_next_attempt(t0 + Duration::from_millis(10)),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn trackers_are_isolated_per_session() {
        let t0 = Instant::now();
        let mut a = AuthAttemptTracker::with_candidate_default();
        let b = AuthAttemptTracker::with_candidate_default();
        let mut now = t0;
        while !a.is_exhausted() {
            a.register_failure(now).expect("within budget");
            now += a.delay_before_next_attempt(now).unwrap_or(Duration::ZERO);
        }
        assert!(a.is_exhausted());
        assert_eq!(
            b.recorded_failures(),
            0,
            "one session's failures must not affect another (RT-06-10)"
        );
        assert_eq!(b.remaining_attempts(), CANDIDATE_MAX_AUTH_ATTEMPTS);
        assert_eq!(b.check_retry_allowed(t0), Ok(()));
    }

    #[test]
    fn messages_are_short_and_free_of_credentials() {
        let errors = [
            AuthAttemptError::AttemptsExhausted,
            AuthAttemptError::WaitNotElapsed { remaining_ms: 250 },
        ];
        for error in errors {
            let text = error.to_string();
            assert!(!text.is_empty());
            assert!(text.len() <= 80, "{error:?} is too long: {text}");
            assert!(!text.contains("password"));
            assert!(!text.contains("secret"));
            assert!(!text.contains("key"));
        }
        let policy_errors = [
            AuthPolicyError::ZeroAttempts,
            AuthPolicyError::ZeroBaseDelay,
            AuthPolicyError::MaxBelowBase,
        ];
        for error in policy_errors {
            assert!(!error.to_string().is_empty(), "{error:?} needs text");
        }
    }
}
