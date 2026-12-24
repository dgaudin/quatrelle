// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is going out never holds the rest for ever. The network away, a server that asks to wait or refuses
//! the sign-in: everything waits, and the connection says so. But a server that answers, and breaks on one
//! message each time (an emoji its database can't write), or on the look for it, has trouble with that one
//! alone: it waits by itself, longer each time, the rooms are read meanwhile, and past [`TRIES`] its user is
//! told and decides. A failure counts as a try only when the server answered something else since the last: one
//! that breaks on everything is down, and what waits goes once it is up.

use std::time::Duration;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::teams::Unsent;

use super::super::worker::Worker;

/// The failures that count before it is given up.
const TRIES: u32 = 4;

/// The one that waits by itself.
#[derive(Default)]
pub(in super::super) struct Stall {
    seq: u64,
    counted: u32,
    until: Duration,
    /// The server answered something since it last failed.
    answered: bool,
}

impl Stall {
    /// The server answered a request.
    pub(in super::super) fn answered(&mut self) {
        self.answered = true;
    }
}

impl Worker {
    /// Whether the one at `seq` waits by itself.
    pub(super) fn held_back(&self, seq: u64) -> bool {
        self.stall.seq == seq && self.now() < self.stall.until
    }

    /// When the one that waits by itself goes again.
    pub(in super::super) fn stall_due(&self) -> Option<Duration> {
        let waits = self.held_back(self.stall.seq) && self.outbox.iter().any(|r| r.seq == self.stall.seq && r.going());
        waits.then_some(self.stall.until)
    }

    /// A request for the one at `seq` failed by `e`, which says nothing of whether it went; `true` when it was
    /// given up, and the next one's turn has come.
    pub(super) fn stalled(&mut self, seq: u64, e: &NextcloudError) -> bool {
        if matches!(e, NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn) {
            self.trouble(e);
            return false;
        }
        let counted = if self.stall.seq == seq { self.stall.counted.saturating_add(u32::from(self.stall.answered)) } else { 0 };
        let status = if let NextcloudError::Refused { status, .. } = e { Some(*status) } else { None };
        log::warn!("{}: talk: the server fails on something going out ({status:?}), {counted} times while it answers the rest", self.account);
        if counted >= TRIES {
            self.stall = Stall::default();
            self.not_sent(seq, Unsent::Unconfirmed, status.map(|s| format!("HTTP {s}")));
            return true;
        }
        let t = self.d.timing;
        let wait = t.back_off.saturating_mul(1 << counted.min(TRIES)).min(t.back_off_max);
        self.stall = Stall { seq, counted, until: self.now().saturating_add(wait), answered: false };
        false
    }
}
