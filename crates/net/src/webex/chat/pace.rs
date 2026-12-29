// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How often Webex may be asked: [`PER_MINUTE`] requests in any minute, far under what it documents;
//! nothing before the end of the wait it asks for; and, once it did, everything that comes round by
//! itself slower by [`Pace::slowdown`], until it asked for nothing during [`CALM`].
//!
//! Times are the worker's clock ([`super::worker::Clock`]'s `now`): only differences count.

use std::collections::VecDeque;
use std::time::Duration;

use quatrelle_model::pim::webex::MAX_RETRY_AFTER;

/// The most requests in any minute.
pub(super) const PER_MINUTE: usize = 60;
const MINUTE: Duration = Duration::from_secs(60);
/// How long Webex is left alone when it says to wait without saying how long.
const UNSAID: u64 = 30;
/// How much slower at most.
const SLOWEST: u32 = 8;
/// How long Webex must have asked for nothing before the pace is what it was.
const CALM: Duration = Duration::from_secs(3_600);

/// See the module's notes.
#[derive(Clone, Debug)]
pub(super) struct Pace {
    /// The requests of the last minute, the oldest first.
    asked: VecDeque<Duration>,
    /// Webex said to wait until then.
    until: Duration,
    slowdown: u32,
    /// When it last said to wait.
    last: Option<Duration>,
}

impl Default for Pace {
    fn default() -> Pace {
        Pace { asked: VecDeque::new(), until: Duration::ZERO, slowdown: 1, last: None }
    }
}

impl Pace {
    /// How long to wait at `now` before asking; none: ask.
    pub(super) fn may_ask(&self, now: Duration) -> Option<Duration> {
        self.may_ask_leaving(0, now)
    }

    /// [`Pace::may_ask`], for what can wait: `spare` requests of the minute are left to the others.
    pub(super) fn may_ask_leaving(&self, spare: usize, now: Duration) -> Option<Duration> {
        let told = self.until.saturating_sub(now);
        let most = PER_MINUTE.saturating_sub(spare);
        let over = self.asked.len().saturating_sub(most);
        // Once this one is a minute old, there is room for one more.
        let first = self.asked.get(over).filter(|_| self.asked.len() >= most);
        let full = first.map_or(Duration::ZERO, |at| at.saturating_add(MINUTE).saturating_sub(now));
        Some(told.max(full)).filter(|wait| !wait.is_zero())
    }

    /// A request is made at `now`.
    pub(super) fn asked(&mut self, now: Duration) {
        while self.asked.front().is_some_and(|at| at.saturating_add(MINUTE) <= now) {
            self.asked.pop_front();
        }
        self.asked.push_back(now);
    }

    /// Webex said at `now` to wait `retry_after` seconds, as far as it is believed. Twice as slow, but
    /// for what is said during a wait already asked for: requests under way together are refused
    /// together.
    pub(super) fn busy(&mut self, retry_after: Option<u64>, now: Duration) {
        if now >= self.until {
            self.slowdown = self.slowdown(now).saturating_mul(2).min(SLOWEST);
        }
        let wait = Duration::from_secs(retry_after.unwrap_or(UNSAID).clamp(1, MAX_RETRY_AFTER));
        self.until = self.until.max(now.saturating_add(wait));
        self.last = Some(now);
    }

    /// By how much what comes round by itself is slower at `now` (1: not slower).
    pub(super) fn slowdown(&self, now: Duration) -> u32 {
        let calm = self.last.is_none_or(|last| now.saturating_sub(last) >= CALM);
        if calm { 1 } else { self.slowdown.max(1) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> Duration {
        Duration::from_secs(1_000 + secs)
    }

    /// Sixty in any minute, not in each.
    #[test]
    fn sixty_requests_in_any_minute() {
        let mut p = Pace::default();
        for n in 0..60 {
            assert_eq!(p.may_ask(at(n / 2)), None, "{n}");
            p.asked(at(n / 2));
        }
        assert_eq!(p.may_ask(at(30)), Some(Duration::from_secs(30)), "the first two were asked at 0");
        assert_eq!(p.may_ask(at(59)), Some(Duration::from_secs(1)));
        assert_eq!(p.may_ask(at(60)), None);
        p.asked(at(60));
        p.asked(at(60));
        assert_eq!(p.may_ask(at(60)), Some(Duration::from_secs(1)), "those of the first second are gone, the next aren't");
        // Ten minutes asked as fast as it lets: six hundred, and no more.
        let (mut p, mut now, mut made) = (Pace::default(), at(0), 0);
        while now < at(600) {
            match p.may_ask(now) {
                Some(wait) => now += wait,
                None => {
                    p.asked(now);
                    made += 1;
                }
            }
        }
        assert_eq!(made, 600);
    }

    /// What can wait leaves the others their share, and goes once there is more than that.
    #[test]
    fn what_can_wait_leaves_room_for_the_rest() {
        let mut p = Pace::default();
        for n in 0..40 {
            assert_eq!(p.may_ask_leaving(20, at(n)), None, "{n}");
            p.asked(at(n));
        }
        assert_eq!((p.may_ask_leaving(20, at(40)), p.may_ask(at(40))), (Some(Duration::from_secs(20)), None));
        assert_eq!(p.may_ask_leaving(20, at(60)), None);
    }

    #[test]
    fn nothing_before_the_wait_webex_asks_for() {
        let mut p = Pace::default();
        p.busy(Some(120), at(0));
        assert_eq!((p.may_ask(at(0)), p.may_ask(at(119)), p.may_ask(at(120))), (Some(Duration::from_secs(120)), Some(Duration::from_secs(1)), None));
        // Hostile: a year, nothing, and no number at all.
        p.busy(Some(u64::MAX), at(200));
        assert_eq!(p.may_ask(at(200)), Some(Duration::from_secs(3_600)));
        let mut p = Pace::default();
        p.busy(Some(0), at(0));
        assert_eq!(p.may_ask(at(0)), Some(Duration::from_secs(1)));
        p.busy(None, at(10));
        assert_eq!(p.may_ask(at(10)), Some(Duration::from_secs(30)));
    }

    #[test]
    fn each_refusal_slows_it_down_and_an_hour_of_calm_brings_it_back() {
        let mut p = Pace::default();
        assert_eq!(p.slowdown(at(0)), 1);
        for (n, slower) in [2, 4, 8, 8].into_iter().enumerate() {
            let now = at(100 * n as u64);
            p.busy(Some(60), now);
            assert_eq!(p.slowdown(now), slower);
            // Another request refused with it is the same refusal.
            p.busy(Some(60), now + Duration::from_secs(5));
            assert_eq!(p.slowdown(now), slower);
        }
        assert_eq!((p.slowdown(at(3_904)), p.slowdown(at(3_905))), (8, 1));
        p.busy(Some(60), at(4_000));
        assert_eq!(p.slowdown(at(4_000)), 2, "it begins again");
    }
}
