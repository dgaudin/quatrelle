// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A cancellation that comes before its invitation is in the calendar: read first (the messages'
//! sources come in any order), or while the invitation waits for a sync of the calendars. It's
//! kept (`Pim::early_cancels`), and the invitation coming after it isn't put in the calendar, or
//! without the occurrences it called off, unless it's newer: the organizer invited again since.
//!
//! What's hostile: only a cancellation the organizer could have sent counts. It's kept only from a
//! sender the check has nothing to say about (`take_arrived` looked), and counts only for an
//! invitation from that same address; at most `MAX_EARLY_CANCELS` are kept, the oldest let go.

use quatrelle_model::pim::{EarlyCancel, MAX_EARLY_CANCELS};

use super::*;

/// What cancellations read before an invitation called off of it.
pub(super) enum CalledOff {
    /// Nothing.
    Not,
    /// The whole meeting.
    Whole,
    /// These occurrences.
    Some(BTreeSet<i64>),
}

impl Session {
    /// A cancellation from `sender` of a meeting not in `account`'s calendar: kept for its
    /// invitation, which may come after it. `Some(false)`: the calendar's account changed, to be
    /// saved.
    pub(super) fn cancel_early(&mut self, account: &str, uid: &str, events: &[CalEvent], sender: &str) -> Option<bool> {
        let first = events.iter().find(|e| e.recurrence_id.is_none()).or_else(|| events.first())?;
        let whole = events.iter().any(|e| e.recurrence_id.is_none());
        let mut occurrences: Vec<i64> = if whole { Vec::new() } else { events.iter().filter_map(|e| e.recurrence_id).take(MAX_PARTS).collect() };
        occurrences.sort_unstable();
        occurrences.dedup();
        let cancel = EarlyCancel {
            uid: uid.to_string(),
            occurrences,
            sequence: first.sequence,
            dtstamp: first.dtstamp,
            sender: without_mailto(sender).to_ascii_lowercase(),
        };
        let p = self.pim_mut(account);
        p.early_cancels.retain(|c| !(c.uid == cancel.uid && c.sender == cancel.sender && c.occurrences == cancel.occurrences));
        if p.early_cancels.len() >= MAX_EARLY_CANCELS {
            p.early_cancels.remove(0);
        }
        p.early_cancels.push(cancel);
        Some(false)
    }

    /// What the cancellations kept in `account` call off of an invitation (its parts, `events`):
    /// those from its organizer, for its version or a newer one. Those an invitation newer than
    /// them stands against are let go: the organizer invited again since.
    pub(super) fn called_off(&mut self, account: &str, events: &[CalEvent]) -> CalledOff {
        let Some(first) = events.iter().find(|e| e.recurrence_id.is_none()).or_else(|| events.first()) else { return CalledOff::Not };
        let Some(organizer) = first.organizer.as_ref().map(|o| without_mailto(&o.email).to_ascii_lowercase()) else { return CalledOff::Not };
        let Some(p) = self.pim.get_mut(account) else { return CalledOff::Not };
        let ours = |c: &EarlyCancel| c.uid == first.uid && c.sender == organizer;
        // The cancellation stands against this version: newer, or the same one written no earlier.
        let stands = |c: &EarlyCancel| {
            c.sequence > first.sequence || (c.sequence == first.sequence && (c.dtstamp == 0 || first.dtstamp == 0 || c.dtstamp >= first.dtstamp))
        };
        p.early_cancels.retain(|c| !ours(c) || stands(c));
        let mut off = BTreeSet::new();
        for c in p.early_cancels.iter().filter(|c| ours(c)) {
            if c.occurrences.is_empty() {
                return CalledOff::Whole;
            }
            off.extend(c.occurrences.iter().copied());
        }
        if off.is_empty() { CalledOff::Not } else { CalledOff::Some(off) }
    }
}
