// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is going out never holds the rest for ever. The network away, a server that asks to wait or refuses
//! the sign-in: everything waits, and the connection says so. But a server that answers, and breaks on one
//! message each time (an emoji its database can't write), or on the look for it, has trouble with that one
//! alone: it waits by itself, longer each time, with those written after it in its room, whose order is kept;
//! those of the other rooms go, the rooms are read meanwhile, and past [`TRIES`] its user is told and decides.
//! A failure counts as a try only when the server answered something else since the last: one
//! that breaks on everything is down, and what waits goes once it is up.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::teams::Unsent;

use super::super::worker::Worker;
use super::OutRecord;

/// The failures that count before it is given up.
const TRIES: u32 = 4;

/// Those that wait by themselves, by their number in the outbox.
#[derive(Default)]
pub(in super::super) struct Stalls(BTreeMap<u64, Stall>);

struct Stall {
    counted: u32,
    until: Duration,
    /// The server answered something since it last failed.
    answered: bool,
}

impl Stalls {
    /// The server answered a request.
    pub(in super::super) fn answered(&mut self) {
        self.0.values_mut().for_each(|s| s.answered = true);
    }
}

impl Worker {
    /// Whether the one at `seq` waits by itself.
    pub(super) fn held_back(&self, seq: u64) -> bool {
        self.stalls.0.get(&seq).is_some_and(|s| self.now() < s.until)
    }

    /// The next one to go: the first whose room has none before it that waits by itself.
    pub(super) fn next_out(&self) -> Option<OutRecord> {
        let mut held: BTreeSet<&str> = BTreeSet::new();
        for r in self.outbox.iter().filter(|r| r.going()) {
            if held.contains(r.token.as_str()) {
                continue;
            }
            if !self.held_back(r.seq) {
                return Some(r.clone());
            }
            held.insert(&r.token);
        }
        None
    }

    /// When one that waits by itself goes again.
    pub(in super::super) fn stall_due(&self) -> Option<Duration> {
        let waits = self.outbox.iter().filter(|r| r.going() && self.held_back(r.seq));
        waits.filter_map(|r| self.stalls.0.get(&r.seq)).map(|s| s.until).min()
    }

    /// A request for the one at `seq` failed by `e`, which says nothing of whether it went; `true` when it was
    /// given up, and the next one's turn has come.
    pub(super) fn stalled(&mut self, seq: u64, e: &NextcloudError) -> bool {
        if matches!(e, NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn) {
            self.trouble(e);
            return false;
        }
        // Those since sent, or taken back, are done with.
        let outbox = &self.outbox;
        self.stalls.0.retain(|seq, _| outbox.iter().any(|r| r.seq == *seq && r.going()));
        let counted = self.stalls.0.get(&seq).map_or(0, |s| s.counted.saturating_add(u32::from(s.answered)));
        let status = if let NextcloudError::Refused { status, .. } = e { Some(*status) } else { None };
        log::warn!("{}: talk: the server fails on something going out ({status:?}), {counted} times while it answers the rest", self.account);
        if counted >= TRIES {
            self.stalls.0.remove(&seq);
            self.not_sent(seq, Unsent::Unconfirmed, status.map(|s| format!("HTTP {s}")));
            return true;
        }
        let t = self.d.timing;
        let wait = t.back_off.saturating_mul(1 << counted.min(TRIES)).min(t.back_off_max);
        let until = self.now().saturating_add(wait);
        self.stalls.0.insert(seq, Stall { counted, until, answered: false });
        false
    }
}
