// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nothing going out holds the rest for ever. The outbox has the first turn, and its first message the first
//! of its turns: one that has them without end, for a state this file doesn't know of (a record read back from
//! the disk, a clock of Webex's that goes back), would keep every other message here, and everything unread.
//!
//! So its turns are counted while Webex answers and nothing of it changes: not those a wait took (offline,
//! refused for now), which say nothing of it. Past [`TURNS`], its writer decides, as for any that may have gone.

use super::*;

/// The most turns one has without anything of it changing: twice what the longest look takes
/// ([`direct`]: the list, then a page and the people of ten conversations).
const TURNS: u32 = 42;

/// [`super::step`] of the one at `seq`, unless it had [`TURNS`] of them for nothing.
pub(super) fn step(w: &mut Worker, seq: u64) -> Turn {
    let (before, answers) = (at(w, seq).cloned(), w.answers);
    // Counted before, so that one that fails in a way of its own is counted too.
    let turns = w.outbox.turns.entry(seq).or_default();
    *turns = turns.saturating_add(1);
    if *turns > TURNS {
        log::error!("webex: something to send had {TURNS} turns, and nothing came of it: it is told as not sent");
        w.outbox.turns.remove(&seq);
        let send = before.is_some_and(|r| r.what == OutKind::Send);
        not_sent(w, seq, if send { Unsent::Unconfirmed } else { Unsent::Refused }, None);
        direct::failed(w, seq, quatrelle_model::pim::teams::NotCreated::Unconfirmed);
        return Turn::Worked;
    }
    let turn = super::step(w, seq);
    if at(w, seq) != before.as_ref() || matches!(turn, Turn::Idle(_)) {
        w.outbox.turns.remove(&seq);
    } else if w.answers == answers && w.blocked().is_some() {
        w.outbox.turns.entry(seq).and_modify(|n| *n = n.saturating_sub(1));
    }
    turn
}
