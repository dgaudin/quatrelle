// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: transfers that wait for what may never come. A message handed over whose answer
//! was lost is looked for at each connection, a few times (the network layer counts them); its
//! account may also never be connected again: a day later its original is back in the list, said
//! to be perhaps in both places. And a step on this computer that couldn't be done has no
//! connection to wait for: it's asked for again after a minute.

use quatrelle_model::job::transfer::{TRANSFER_MAYBE_TWICE, TRANSFER_UNANSWERED_MAX};

use super::*;

/// How long after a step on this computer failed it's asked for again, in seconds.
const AGAIN: i64 = 60;

impl Session {
    /// Whether a step filing messages of this lot is being done.
    pub(super) fn is_filing(&self, id: &LotId) -> bool {
        self.work.transfers.filing.values().any(|i| i == id)
    }

    /// Keep in the lot's carnet since when one of its messages has had no answer (`was`: what the
    /// carnet says), so that a restart doesn't begin the wait again.
    pub(super) fn note_unanswered(&mut self, id: &LotId, was: Option<i64>) {
        let now = self.clock.now;
        let Some(m) = self.work.transfers.lots.get_mut(id) else { return };
        // A clock put back since: from now on.
        m.since = m.unanswered.then(|| was.map_or(now, |at| at.min(now)));
        let since = m.since;
        if since != was
            && let Some(store) = &self.store
            && let Err(e) = store.update_transfer_lot(&id.1, id.0, |l| l.unanswered_since = since)
        {
            log::warn!("{}: transfer {} wasn't noted as unanswered: {e}", id.1, id.0);
        }
    }

    /// A step waits for `account`: one on this computer is never connected again.
    pub(super) fn again_if_local(&mut self, account: &str) {
        if self.account(account).is_some_and(AccountState::is_local) {
            self.work.transfers.again_at = self.clock.now.saturating_add(AGAIN);
        }
    }

    /// What has waited long enough ([`Session::tick`]).
    pub(crate) fn transfers_due(&mut self) {
        let t = &mut self.work.transfers;
        if t.lots.is_empty() {
            return;
        }
        let now = self.clock.now;
        let late = |m: &Moving| m.since.is_some_and(|at| now.saturating_sub(at) >= TRANSFER_UNANSWERED_MAX);
        let ids: Vec<LotId> = t.lots.iter().filter(|(id, m)| late(m) && !t.filing.values().any(|i| i == *id)).map(|(id, _)| id.clone()).collect();
        let again = t.again_at != 0 && now >= t.again_at;
        if again {
            t.again_at = 0;
            for account in self.accounts.iter().filter(|a| a.is_local()).map(|a| a.config.id.clone()).collect::<Vec<_>>() {
                self.resume_transfers(Some(&account));
            }
        }
        for id in &ids {
            self.give_back(id, TRANSFER_MAYBE_TWICE, |s| matches!(s, TransferState::Sending { .. }));
        }
        if !ids.is_empty() {
            self.transfers_on();
        }
    }
}
