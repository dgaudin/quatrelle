// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What time it is on the server, by the `Date` of its answers: this computer's clock may be
//! ahead or behind, and what the server dates (the end of a message) is by its own.
//!
//! What is hostile here: the date, a server's or a proxy's. One that puts the server more than a
//! day away from this computer is not believed, and an answer moves what is known only as far as
//! it must: the server dated it between the request and the answer, however long it was waited for.
//! Both write whole seconds, so what is known stays for less than [`MOVED`].
//!
//! What was known before Quatrelle was closed may no longer be so (this computer's clock was put
//! right since). A lead would then end messages early, for good: it counts once an answer says it
//! again. A lag only keeps them a while longer, and counts at once.

use std::sync::atomic::{AtomicI64, Ordering};

/// The farthest a server's clock is believed to be from this computer's, in seconds: a day.
pub(crate) const FARTHEST: i64 = 86_400;

/// How far from what is known an answer must put the server for it to change, in seconds.
const MOVED: u64 = 2;

/// A server's clock beside this computer's.
pub(crate) struct ServerClock {
    /// This computer's time, in seconds since 1970.
    local: Box<dyn Fn() -> i64 + Send + Sync>,
    /// How far ahead the server's is, in seconds (behind: negative).
    ahead: AtomicI64,
}

impl ServerClock {
    /// `ahead`: what was known of it before; 0 for nothing, in place of what isn't believed, and
    /// of a lead until an answer says it.
    pub(crate) fn new(local: impl Fn() -> i64 + Send + Sync + 'static, ahead: i64) -> ServerClock {
        ServerClock { local: Box::new(local), ahead: AtomicI64::new(if believed(ahead) { ahead.min(0) } else { 0 }) }
    }

    pub(crate) fn local(&self) -> i64 {
        (self.local)()
    }

    pub(crate) fn ahead(&self) -> i64 {
        self.ahead.load(Ordering::SeqCst)
    }

    /// What time it is on the server, as far as it is known.
    pub(crate) fn now(&self) -> i64 {
        self.local().saturating_add(self.ahead())
    }

    /// An answer dated `date` came to a request made at `sent`, by [`local`](Self::local).
    pub(super) fn heard(&self, sent: i64, date: i64) {
        let got = self.local();
        if got < sent {
            // This computer's clock was put back meanwhile: the next answer will say.
            return;
        }
        let known = self.ahead();
        let ahead = known.clamp(date.saturating_sub(got), date.saturating_sub(sent));
        if believed(ahead) && ahead.abs_diff(known) >= MOVED {
            self.ahead.store(ahead, Ordering::SeqCst);
        }
    }
}

fn believed(ahead: i64) -> bool {
    (-FARTHEST..=FARTHEST).contains(&ahead)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const NOW: i64 = 1_793_000_000;

    /// A clock known to be `ahead`, and this computer's time to move.
    fn clock(ahead: i64) -> (ServerClock, Arc<AtomicI64>) {
        let local = Arc::new(AtomicI64::new(NOW));
        let read = local.clone();
        (ServerClock::new(move || read.load(Ordering::SeqCst), ahead), local)
    }

    #[test]
    fn an_answer_says_how_far_the_server_is() {
        for ahead in [-3_600, -2, 0, 2, 3_600, FARTHEST, -FARTHEST] {
            let (c, _) = clock(0);
            c.heard(NOW, NOW + ahead);
            assert_eq!((c.ahead(), c.now()), (ahead, NOW + ahead));
        }
    }

    /// Both write whole seconds: for a server a fraction of one ahead, answers a moment apart say 0,
    /// then 1. What is known moves for two seconds and more.
    #[test]
    fn a_second_more_or_less_is_no_change() {
        let (c, _) = clock(0);
        for n in 0..10 {
            c.heard(NOW, NOW + n % 2);
            assert_eq!(c.ahead(), 0, "{n}");
        }
        c.heard(NOW, NOW - 2);
        assert_eq!(c.ahead(), -2);
        for n in 0..10 {
            c.heard(NOW, NOW - 3 + n % 3);
            assert_eq!(c.ahead(), -2, "{n}");
        }
    }

    /// A lead kept from before counts for nothing until an answer says it again; a lag does.
    #[test]
    fn a_lead_kept_waits_for_an_answer() {
        assert_eq!(clock(3_600).0.ahead(), 0);
        assert_eq!(clock(-3_600).0.ahead(), -3_600);
        let (c, _) = clock(3_600);
        c.heard(NOW, NOW + 3_600);
        assert_eq!(c.ahead(), 3_600);
    }

    /// A date a day away or more, or one no calendar has, isn't believed: what was known stays.
    #[test]
    fn an_absurd_date_changes_nothing() {
        let (c, _) = clock(-60);
        for date in [0, i64::MIN, i64::MAX, NOW + FARTHEST + 1, NOW - FARTHEST - 1] {
            c.heard(NOW, date);
            assert_eq!(c.ahead(), -60, "{date}");
        }
        for ahead in [i64::MIN, i64::MAX, FARTHEST + 1] {
            assert_eq!(clock(ahead).0.ahead(), 0, "{ahead}");
        }
    }

    /// An answer waited for says a time within the wait: two clocks that agree aren't told apart by
    /// it, whether the server dates its beginning or its end.
    #[test]
    fn a_long_wait_isnt_a_clock_behind() {
        for dated in [0, 12, 30] {
            let (c, local) = clock(0);
            local.store(NOW + 30, Ordering::SeqCst);
            c.heard(NOW, NOW + dated);
            assert_eq!(c.ahead(), 0, "{dated}");
        }
        let (c, local) = clock(-3_600);
        local.store(NOW + 30, Ordering::SeqCst);
        c.heard(NOW, NOW - 3_590);
        assert_eq!(c.ahead(), -3_600, "what is known still holds");
        local.store(NOW - 10, Ordering::SeqCst);
        c.heard(NOW, NOW);
        assert_eq!(c.ahead(), -3_600, "a clock put back during the wait");
    }
}
