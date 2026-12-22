// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: the transfers a stop cut short, taken up again from their carnets. Called by the
//! app once its session is open, never by a session that only looks (the CLI beside the app would
//! file the same mail a second time).

use quatrelle_model::job::transfer::TRANSFER_MAYBE_TWICE;

use super::*;

impl Session {
    /// Read every account's carnets and go on with them: what was filed has its original deleted
    /// if it moves, what stays is back in the list with the reason, the rest is asked for again.
    pub fn follow_transfers(&mut self) {
        let Some(store) = self.store.clone() else { return };
        let (mut lots, mut aside) = (Vec::new(), 0usize);
        for id in self.accounts.iter().map(|a| a.config.id.clone()).collect::<Vec<_>>() {
            match store.transfer_lots(&id) {
                Ok((found, damaged)) => {
                    lots.extend(found);
                    aside = aside.saturating_add(damaged);
                }
                Err(e) => log::warn!("{id}: its transfers weren't read: {e}"),
            }
            if let Err(e) = store.drop_unused_sources(&id) {
                log::warn!("{id}: what no transfer needs wasn't removed: {e}");
            }
        }
        if aside > 0 {
            self.notice("A damaged transfer file was set aside: its messages stay where they were", true);
        }
        lots.sort_by(|a, b| (a.lot, &a.source).cmp(&(b.lot, &b.source)));
        lots.retain(|l| !self.work.transfers.lots.contains_key(&(l.lot, l.source.clone())));
        self.work.transfers.last = lots.iter().map(|l| l.lot).fold(self.work.transfers.last, u64::max);
        for lot in &lots {
            self.follow_lot(lot);
        }
        for lot in &lots {
            self.resume_lot(lot);
        }
        self.refresh_list();
        self.transfers_on();
    }

    fn resume_lot(&mut self, lot: &TransferLot) {
        let id = (lot.lot, lot.source.clone());
        let (mut filed, mut kept) = (Vec::new(), Vec::new());
        for e in &lot.entries {
            match &e.state {
                TransferState::Filed { .. } => filed.push(e.key.clone()),
                TransferState::Kept { why } => kept.push((e.key.clone(), why.clone())),
                _ => {}
            }
        }
        self.settle_lot(&id, filed, kept);
        let same = self.account(&lot.to_account).is_some_and(|a| target_server(&a.config) == lot.target_server);
        if !same {
            self.lose_target(&id);
        }
    }

    /// The target account is gone, or on another server: nothing more goes there. A message that
    /// was on its way may be in it, and nobody can look.
    pub(super) fn lose_target(&mut self, id: &LotId) {
        let Some(store) = self.store.clone() else { return };
        let rest = store.update_transfer_lot(&id.1, id.0, |l| {
            let mut rest = Vec::new();
            for e in l.entries.iter_mut().filter(|e| !e.settled()) {
                let why = if matches!(e.state, TransferState::Sending { .. }) { TRANSFER_MAYBE_TWICE } else { TRANSFER_TARGET_CHANGED };
                e.keep(why);
                rest.push((e.key.clone(), why.to_string()));
            }
            rest
        });
        match rest {
            Ok(rest) => self.settle_lot(id, Vec::new(), rest.unwrap_or_default()),
            Err(e) => log::warn!("{}: transfer {} couldn't be stopped: {e}", id.1, id.0),
        }
        self.recount_lot(id);
    }

    /// Go on with the transfers that waited for `account` (any, when none is named): it's
    /// connected again, or the user sends and receives.
    pub(crate) fn resume_transfers(&mut self, account: Option<&str>) {
        let mut waited = false;
        for ((_, source), m) in &mut self.work.transfers.lots {
            if account.is_none_or(|a| a == source) {
                waited |= std::mem::take(&mut m.read_waits);
            }
            if account.is_none_or(|a| a == m.gesture.to) {
                waited |= std::mem::take(&mut m.file_waits);
            }
        }
        if waited {
            self.transfers_on();
        }
    }
}
