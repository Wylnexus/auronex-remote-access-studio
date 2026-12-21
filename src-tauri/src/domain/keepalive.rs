//! Fixed keepalive interval for an established connection
//! (PRD §6 / RT-06-06: "keepalive 固定合理间隔").
//!
//! The requirement asks for a *fixed, reasonable* interval rather than a
//! user-tunable value, so the interval is a constant here and is not part
//! of `ConnectionProfile`. Only the connect timeout is user-configurable
//! (see `domain::host_config`).
//!
//! Values are **candidates pending confirmation** (OPEN_QUESTIONS Q-11).

use std::time::{Duration, Instant};

/// Candidate keepalive interval. **候选值待确认** (OPEN_QUESTIONS Q-11).
pub const CANDIDATE_KEEPALIVE_INTERVAL_SECS: u64 = 30;

/// Candidate number of consecutive unanswered keepalives that declares the
/// link dead. **候选值待确认** (OPEN_QUESTIONS Q-11).
pub const CANDIDATE_KEEPALIVE_MAX_MISSED: u32 = 3;

/// Fixed keepalive schedule for one connected session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeepaliveSchedule {
    interval: Duration,
    max_missed: u32,
}

impl KeepaliveSchedule {
    /// Values proposed in OPEN_QUESTIONS Q-11; **pending confirmation**.
    pub fn candidate_default() -> Self {
        KeepaliveSchedule {
            interval: Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS),
            max_missed: CANDIDATE_KEEPALIVE_MAX_MISSED,
        }
    }

    /// Builds a schedule, rejecting values that would either spam the
    /// peer or never declare the link dead.
    pub fn new(interval: Duration, max_missed: u32) -> Option<Self> {
        if interval.is_zero() || max_missed == 0 {
            return None;
        }
        Some(KeepaliveSchedule {
            interval,
            max_missed,
        })
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn max_missed(&self) -> u32 {
        self.max_missed
    }

    /// Time without a peer reply after which the link is declared lost.
    pub fn dead_after(&self) -> Duration {
        self.interval.saturating_mul(self.max_missed)
    }
}

impl Default for KeepaliveSchedule {
    fn default() -> Self {
        Self::candidate_default()
    }
}

/// Per-session keepalive bookkeeping.
#[derive(Clone, Debug)]
pub struct KeepaliveTracker {
    schedule: KeepaliveSchedule,
    last_peer_reply: Instant,
    outstanding_since: Option<Instant>,
    missed: u32,
}

impl KeepaliveTracker {
    pub fn new(schedule: KeepaliveSchedule, now: Instant) -> Self {
        KeepaliveTracker {
            schedule,
            last_peer_reply: now,
            outstanding_since: None,
            missed: 0,
        }
    }

    pub fn with_candidate_default(now: Instant) -> Self {
        Self::new(KeepaliveSchedule::candidate_default(), now)
    }

    pub fn schedule(&self) -> KeepaliveSchedule {
        self.schedule
    }

    pub fn missed(&self) -> u32 {
        self.missed
    }

    /// Whether a keepalive should be sent now.
    pub fn should_send(&self, now: Instant) -> bool {
        if self.outstanding_since.is_some() {
            return false;
        }
        now.saturating_duration_since(self.last_peer_reply) >= self.schedule.interval
    }

    /// Records that a keepalive was written to the transport.
    pub fn mark_sent(&mut self, now: Instant) {
        if self.outstanding_since.is_none() {
            self.outstanding_since = Some(now);
        }
    }

    /// Records any inbound traffic from the peer, which also clears a
    /// pending keepalive.
    pub fn mark_peer_reply(&mut self, now: Instant) {
        self.last_peer_reply = now;
        self.outstanding_since = None;
        self.missed = 0;
    }

    /// Records that the outstanding keepalive went unanswered.
    ///
    /// The fixed interval is enforced here: a keepalive can only be
    /// counted as missed once a full interval has elapsed since it was
    /// sent. Returns `true` when a miss was recorded, `false` when there
    /// was no outstanding keepalive or not enough time has passed yet.
    pub fn mark_missed(&mut self, now: Instant) -> bool {
        let Some(sent_at) = self.outstanding_since else {
            return false;
        };
        if now.saturating_duration_since(sent_at) < self.schedule.interval {
            return false;
        }
        self.outstanding_since = None;
        self.missed = self.missed.saturating_add(1);
        true
    }

    /// Whether an outstanding keepalive has now timed out and should be
    /// recorded with [`Self::mark_missed`].
    pub fn outstanding_timed_out(&self, now: Instant) -> bool {
        match self.outstanding_since {
            Some(sent_at) => now.saturating_duration_since(sent_at) >= self.schedule.interval,
            None => false,
        }
    }

    /// Whether the link should be treated as lost (RT-06-07: the caller
    /// then transitions the session to `Disconnected { ConnectionLost }`).
    pub fn is_dead(&self) -> bool {
        self.missed >= self.schedule.max_missed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_interval_is_fixed_and_reasonable() {
        let schedule = KeepaliveSchedule::candidate_default();
        assert_eq!(schedule, KeepaliveSchedule::default());
        assert_eq!(
            schedule.interval(),
            Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS)
        );
        assert!(
            schedule.interval() >= Duration::from_secs(10),
            "too-frequent keepalives waste bandwidth"
        );
        assert!(
            schedule.interval() <= Duration::from_secs(120),
            "too-slow keepalives hide a dead link for too long"
        );
        assert!(schedule.max_missed() >= 1);
        assert_eq!(
            schedule.dead_after(),
            schedule.interval() * schedule.max_missed()
        );
        assert!(
            schedule.dead_after() <= Duration::from_secs(300),
            "a dead link must be noticed within a few minutes"
        );
    }

    #[test]
    fn unusable_schedules_are_rejected() {
        assert_eq!(KeepaliveSchedule::new(Duration::ZERO, 3), None);
        assert_eq!(KeepaliveSchedule::new(Duration::from_secs(30), 0), None);
        assert!(KeepaliveSchedule::new(Duration::from_secs(30), 3).is_some());
    }

    #[test]
    fn nothing_is_sent_before_the_interval_elapses() {
        let start = Instant::now();
        let t = KeepaliveTracker::with_candidate_default(start);
        assert!(!t.should_send(start));
        assert!(!t.should_send(start + Duration::from_secs(1)));
        assert!(!t.should_send(start + Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS - 1)));
        assert!(t.should_send(start + Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS)));
    }

    #[test]
    fn only_one_keepalive_is_outstanding() {
        let start = Instant::now();
        let mut t = KeepaliveTracker::with_candidate_default(start);
        let due = start + Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS);
        assert!(t.should_send(due));
        t.mark_sent(due);
        assert!(!t.should_send(due), "must not stack keepalives");
        assert!(!t.should_send(due + Duration::from_secs(600)));
        assert!(
            !t.outstanding_timed_out(due + Duration::from_secs(10)),
            "a keepalive gets a full interval to be answered"
        );
        t.mark_peer_reply(due + Duration::from_secs(1));
        assert!(!t.should_send(due + Duration::from_secs(2)));
        assert!(t.should_send(due + Duration::from_secs(1 + CANDIDATE_KEEPALIVE_INTERVAL_SECS)));
    }

    #[test]
    fn missed_cannot_be_recorded_before_a_full_interval_elapses() {
        let start = Instant::now();
        let mut t = KeepaliveTracker::with_candidate_default(start);
        let interval = Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS);
        let sent = start + interval;
        t.mark_sent(sent);
        // Immediately after sending, a miss is not possible.
        assert!(!t.mark_missed(sent));
        assert!(!t.outstanding_timed_out(sent + interval - Duration::from_millis(1)));
        assert!(!t.mark_missed(sent + interval - Duration::from_millis(1)));
        assert_eq!(t.missed(), 0, "no miss before a full interval");
        // Exactly one interval after sending, the keepalive is timed out.
        assert!(t.outstanding_timed_out(sent + interval));
        assert!(t.mark_missed(sent + interval));
        assert_eq!(t.missed(), 1);
        // With nothing outstanding, repeated calls do nothing.
        assert!(!t.mark_missed(sent + interval * 10));
        assert_eq!(t.missed(), 1);
    }

    #[test]
    fn peer_reply_clears_the_missed_count() {
        let start = Instant::now();
        let interval = Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS);
        let mut t = KeepaliveTracker::with_candidate_default(start);
        t.mark_sent(start);
        assert!(t.mark_missed(start + interval));
        assert_eq!(t.missed(), 1);
        t.mark_peer_reply(start + interval + Duration::from_secs(5));
        assert_eq!(
            t.missed(),
            0,
            "any inbound traffic proves the link is alive"
        );
        assert!(!t.is_dead());
        assert!(!t.outstanding_timed_out(start + interval * 5));
    }

    #[test]
    fn link_is_dead_after_the_candidate_missed_limit() {
        let start = Instant::now();
        let interval = Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS);
        let mut t = KeepaliveTracker::with_candidate_default(start);
        let mut now = start + interval;
        for attempt in 1..=CANDIDATE_KEEPALIVE_MAX_MISSED {
            assert!(
                t.should_send(now),
                "keepalive {attempt} should be due after a full interval without traffic"
            );
            t.mark_sent(now);
            assert!(
                !t.mark_missed(now),
                "a keepalive sent now cannot be missed yet"
            );
            now += interval;
            assert!(
                !t.is_dead(),
                "link is not declared dead before miss {attempt} is recorded"
            );
            assert!(t.mark_missed(now), "keepalive {attempt} timed out");
            assert_eq!(t.missed(), attempt);
        }
        assert!(t.is_dead());
        // Total time from the first keepalive to declaring the link dead
        // is exactly the schedule's dead_after budget.
        assert_eq!(
            now - (start + interval),
            t.schedule().dead_after(),
            "dead detection matches the fixed interval budget"
        );
    }

    #[test]
    fn trackers_are_isolated_per_session() {
        let start = Instant::now();
        let interval = Duration::from_secs(CANDIDATE_KEEPALIVE_INTERVAL_SECS);
        let mut a = KeepaliveTracker::with_candidate_default(start);
        let b = KeepaliveTracker::with_candidate_default(start);
        a.mark_sent(start);
        assert!(a.mark_missed(start + interval));
        assert_eq!(a.missed(), 1);
        assert_eq!(b.missed(), 0, "keepalive state is per session (RT-06-10)");
    }
}
