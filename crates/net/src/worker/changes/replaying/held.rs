// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change to mail the server never answers clearly about: one damaged message it breaks on (an HTTP 500 each
//! time), or leaves out of what it says. It waits, as it must while nothing says whether it was made, and every
//! change made after it waits behind it. When the server has answered everything else for a day, it's given up
//! as refused: said, its folders read again, and those after it go. That day is what it has waited while Quatrelle
//! was open and the server answered, over several starts: a week-end closed, a night asleep, a connection lost or
//! a clock put forward isn't time it was asked.

use quatrelle_model::job::Op;
use serde::{Deserialize, Serialize};

use super::*;

/// What the change's failure says.
pub(super) const HELD: &str = "the server gave no clear answer about it for a day";
/// How long it waits.
const HELD_MAX: Duration = Duration::from_secs(24 * 3600);
/// The most of its wait counted from one time it's asked to the next, and how old the last whole sync can be for the
/// server to be answering: it's asked at each one, every quarter of an hour.
const BETWEEN: Duration = Duration::from_secs(FULL_SYNC_EVERY.as_secs() * 2);
/// How long it waits at least before that is noted again: asked again sooner, it's counted with the next time.
const NOTED_EVERY: Duration = Duration::from_secs(5 * 60);
const HELD_DOC: &str = "held-change.json";

/// The change at the head of the queue, and how long it has waited (milliseconds).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Held {
    op: Option<Op>,
    waited: u64,
}

/// What a wait of `since` the last time it was asked adds, the last whole sync being `whole` old: none when
/// Quatrelle just started (no last time), nor when the server hasn't answered in a while.
fn counted(since: Option<Duration>, whole: Option<Duration>) -> Duration {
    if whole.is_some_and(|w| w < BETWEEN) { since.unwrap_or_default().min(BETWEEN) } else { Duration::ZERO }
}

impl Worker {
    /// The server says "later" once more to `op`, at the head of the queue: whether it has for a day, everything
    /// else being answered (a whole sync made not long ago). A copy, taken up again where it was, is apart.
    pub(super) fn held_a_day(&mut self, op: &Op) -> bool {
        if op.keys().is_empty() || matches!(op, Op::Copy { .. }) {
            return false;
        }
        let whole = self.whole_at.map(|t| t.elapsed());
        let since = self.held_seen.map(|t| t.elapsed());
        let mut held = self.held();
        if held.op.as_ref() != Some(op) {
            self.held_seen = Some(Instant::now());
            self.note_held(&Held { op: Some(op.clone()), waited: 0 });
            return false;
        }
        let more = counted(since, whole);
        held.waited = held.waited.saturating_add(u64::try_from(more.as_millis()).unwrap_or(u64::MAX));
        if whole.is_some_and(|w| w < BETWEEN) && Duration::from_millis(held.waited) >= HELD_MAX {
            return true;
        }
        if since.is_none_or(|s| s >= NOTED_EVERY) {
            self.held_seen = Some(Instant::now());
            if !more.is_zero() {
                self.note_held(&held);
            }
        }
        false
    }

    /// The change at the head of the queue is done with, one way or the other: the same one asked again waits
    /// its own day.
    pub(super) fn no_longer_held(&mut self) {
        // One noted before Quatrelle was started again counts too.
        let noted = self.held_noted.unwrap_or_else(|| self.held().op.is_some());
        if noted {
            self.note_held(&Held::default());
        }
        self.held_noted = Some(false);
        self.held_seen = None;
    }

    fn held(&self) -> Held {
        self.store.load_account_doc(&self.acc.id, HELD_DOC).unwrap_or_default()
    }

    fn note_held(&mut self, held: &Held) {
        self.held_noted = Some(true);
        let (store, id) = (&self.store, &self.acc.id);
        if let Some(Err(e)) = store.while_kept(id, self.removals, || store.save_account_doc(id, HELD_DOC, held)) {
            log::warn!("{id}: how long a change has waited isn't kept: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_time_the_server_answered_counts() {
        let min = |n: u64| Some(Duration::from_secs(n * 60));
        assert_eq!(counted(min(15), min(1)), Duration::from_secs(15 * 60));
        assert_eq!(counted(None, min(1)), Duration::ZERO, "just started");
        assert_eq!(counted(min(15), None), Duration::ZERO, "no whole sync yet");
        assert_eq!(counted(min(300), min(290)), Duration::ZERO, "back after five hours without a connection");
        assert_eq!(counted(min(600), min(1)), BETWEEN, "a night asleep");
    }
}
