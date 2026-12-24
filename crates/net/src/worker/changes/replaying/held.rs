// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change to mail the server never answers clearly about: one damaged message it breaks on (an HTTP 500 each
//! time), or leaves out of what it says. It waits, as it must while nothing says whether it was made, and every
//! change made after it waits behind it. When the server has answered everything else for a day, it's given up
//! as refused: said, its folders read again, and those after it go. Since when it waits is kept on disk, for a
//! day counted over several starts.

use quatrelle_model::job::Op;
use serde::{Deserialize, Serialize};

use super::*;

/// What the change's failure says.
pub(super) const HELD: &str = "the server gave no clear answer about it for a day";
/// How long it waits, in seconds.
const HELD_MAX: i64 = 24 * 3600;
const HELD_DOC: &str = "held-change.json";

/// The change at the head of the queue, and since when it waits (Unix seconds).
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Held {
    op: Option<Op>,
    since: i64,
}

impl Worker {
    /// The server says "later" once more to `op`, at the head of the queue: whether it has for a day, everything
    /// else being answered (a whole sync made not long ago). A copy, taken up again where it was, is apart.
    pub(super) fn held_a_day(&mut self, op: &Op) -> bool {
        if op.keys().is_empty() || matches!(op, Op::Copy { .. }) {
            return false;
        }
        let now = now();
        let held = self.held();
        if held.op.as_ref() != Some(op) || held.since > now {
            self.note_held(&Held { op: Some(op.clone()), since: now });
            return false;
        }
        now.saturating_sub(held.since) >= HELD_MAX && self.whole_at.is_some_and(|t| t.elapsed() < FULL_SYNC_EVERY * 2)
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
    }

    fn held(&self) -> Held {
        self.store.load_account_doc(&self.acc.id, HELD_DOC).unwrap_or_default()
    }

    fn note_held(&mut self, held: &Held) {
        self.held_noted = Some(true);
        let (store, id) = (&self.store, &self.acc.id);
        if let Some(Err(e)) = store.while_kept(id, self.removals, || store.save_account_doc(id, HELD_DOC, held)) {
            log::warn!("{id}: since when a change waits isn't kept: {e}");
        }
    }
}
