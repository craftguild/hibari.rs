use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub(super) struct Policy {
    pub count: usize,
    pub seconds: usize,
    pub slot: Arc<Semaphore>,
    recent: VecDeque<bool>,
    fast: usize,
    stalled: Option<Instant>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            count: 3,
            seconds: 5,
            slot: Arc::new(Semaphore::new(1)),
            recent: VecDeque::new(),
            fast: 0,
            stalled: None,
        }
    }
}

impl Policy {
    fn changed(&self, before: (usize, usize), root: &str, reason: &str) {
        if before != (self.count, self.seconds) {
            crate::logging::record!(
                INFO,
                Prefetch,
                "policy_changed",
                root,
                reason,
                previous_count = before.0,
                previous_seconds = before.1,
                count = self.count,
                seconds = self.seconds,
                "Prefetch policy changed"
            );
        }
    }

    fn reset(&mut self) {
        self.recent.clear();
        self.fast = 0;
    }

    fn stall(&mut self, now: Instant) {
        self.stalled = Some(now);
        self.count = (self.count / 2).max(1);
        self.seconds = (self.seconds / 2).max(2);
        self.reset();
    }

    fn skip(&mut self, ms: u64, now: Instant) {
        self.fast = if ms <= 250 { self.fast + 1 } else { 0 };
        if self.fast == 5 {
            self.count = (self.count - 1).max(1);
            self.seconds = (self.seconds - 1).max(2);
            self.reset();
            return;
        }
        if self
            .stalled
            .is_some_and(|time| now.duration_since(time) < Duration::from_secs(30))
        {
            return;
        }
        self.recent.push_back(ms > 500);
        if self.recent.len() > 3 {
            self.recent.pop_front();
        }
        if self.recent.len() == 3 && self.recent.iter().filter(|slow| **slow).count() >= 2 {
            self.count = (self.count + 1).min(5);
            self.seconds = (self.seconds + 1).min(10);
            self.reset();
        }
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Reason {
    Initial,
    Skip,
    Automatic,
    Reconfigure,
}

#[derive(Clone, Copy, Deserialize)]
pub(crate) struct Attempt {
    pub id: u64,
    pub reason: Reason,
    pub start_ms: Option<u64>,
    pub stalls: u64,
    pub stall_ms: u64,
}

#[derive(Clone, Default, Serialize)]
pub(crate) struct Measurements {
    pub first_ms: Option<u64>,
    pub skip_ms: Option<u64>,
    pub stalls: u64,
    pub stall_ms: u64,
    #[serde(skip)]
    last: Option<Attempt>,
}

impl Measurements {
    pub(super) fn observe(
        &mut self,
        sample: Attempt,
        policy: &mut Policy,
        now: Instant,
        root: &str,
    ) {
        let previous = self.last.filter(|last| last.id == sample.id);
        if self.last.is_some_and(|last| last.id > sample.id) {
            return;
        }
        if let Some(ms) = sample.start_ms
            && previous.and_then(|last| last.start_ms).is_none()
        {
            match sample.reason {
                Reason::Initial => self.first_ms = Some(ms),
                Reason::Skip => {
                    self.skip_ms = Some(ms);
                    let before = (policy.count, policy.seconds);
                    policy.skip(ms, now);
                    let reason = if policy.count < before.0 || policy.seconds < before.1 {
                        "fast_skips"
                    } else {
                        "slow_skips"
                    };
                    policy.changed(before, root, reason);
                }
                Reason::Automatic | Reason::Reconfigure => {}
            }
            crate::logging::record!(INFO, Playback, "started", root, attempt = sample.id, reason = ?sample.reason, start_ms = ms, "playback started");
        }
        let stalls = sample
            .stalls
            .saturating_sub(previous.map_or(0, |last| last.stalls));
        let elapsed = sample
            .stall_ms
            .saturating_sub(previous.map_or(0, |last| last.stall_ms));
        if stalls > 0 {
            let before = (policy.count, policy.seconds);
            policy.stall(now);
            policy.changed(before, root, "stall");
        }
        if stalls > 0 || elapsed > 0 {
            self.stalls = self.stalls.saturating_add(stalls);
            self.stall_ms = self.stall_ms.saturating_add(elapsed);
            crate::logging::record!(
                INFO,
                Playback,
                "stall",
                root,
                attempt = sample.id,
                stalls,
                stall_ms = elapsed,
                "playback stall"
            );
        }
        self.last = Some(sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_and_stalls_adjust_only_their_own_root() {
        let mut root = Policy::default();
        let other = Policy::default();
        let start = Instant::now();
        for ms in [501, 500, 501] {
            root.skip(ms, start);
        }
        assert_eq!((root.count, root.seconds), (4, 6));
        for _ in 0..5 {
            root.skip(250, start);
        }
        assert_eq!((root.count, root.seconds), (3, 5));
        root.stall(start);
        for _ in 0..3 {
            root.skip(900, start + Duration::from_secs(29));
        }
        assert_eq!((root.count, root.seconds), (1, 2));
        for _ in 0..30 {
            root.skip(900, start + Duration::from_secs(30));
        }
        assert_eq!((root.count, root.seconds), (5, 10));
        assert_eq!((other.count, other.seconds), (3, 5));
        assert_eq!((Policy::default().count, Policy::default().seconds), (3, 5));
    }

    #[test]
    fn policy_logs_the_adjustment_even_when_the_latest_skip_is_fast() {
        let (_guard, rows) = crate::logging::capture();
        let mut policy = Policy::default();
        let mut measurements = Measurements::default();
        // The first adjustment clears the streak before the next five fast skips.
        let skips = [650, 650, 200].into_iter().chain([200; 5]);
        for (index, ms) in skips.enumerate() {
            let sample = Attempt {
                id: index as u64 + 1,
                reason: Reason::Skip,
                start_ms: Some(ms),
                stalls: 0,
                stall_ms: 0,
            };
            measurements.observe(sample, &mut policy, Instant::now(), "A");
        }
        let changes: Vec<serde_json::Value> = rows
            .try_iter()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .filter(|row: &serde_json::Value| row["event"] == "policy_changed")
            .collect();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0]["reason"], "slow_skips");
        assert_eq!(changes[0]["previous_count"], 3);
        assert_eq!(changes[0]["count"], 4);
        assert_eq!(changes[1]["reason"], "fast_skips");
        assert_eq!(changes[1]["previous_seconds"], 6);
        assert_eq!(changes[1]["seconds"], 5);
    }

    #[test]
    fn repeated_progress_reports_count_each_sample_once() {
        let (_guard, rows) = crate::logging::capture();
        let mut policy = Policy::default();
        let mut measurements = Measurements::default();
        let start = Instant::now();
        let mut sample = Attempt {
            id: 1,
            reason: Reason::Initial,
            start_ms: Some(100),
            stalls: 0,
            stall_ms: 0,
        };
        measurements.observe(sample, &mut policy, start, "A");
        sample.stalls = 1;
        measurements.observe(sample, &mut policy, start, "A");
        sample.stall_ms = 321;
        measurements.observe(sample, &mut policy, start, "A");
        measurements.observe(sample, &mut policy, start, "A");
        let events: Vec<serde_json::Value> = rows
            .try_iter()
            .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
            .collect();
        assert_eq!(
            events
                .iter()
                .filter(|row| row["event"] == "policy_changed")
                .count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|row| row["event"] == "started")
                .count(),
            1
        );
        assert_eq!(measurements.first_ms, Some(100));
        assert_eq!((measurements.stalls, measurements.stall_ms), (1, 321));
    }
}
