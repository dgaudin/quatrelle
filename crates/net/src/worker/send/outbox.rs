// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the Outbox's round, each message sent when it may go, or handed to the
//! server with its time where the server keeps it until then (`delayed.rs`).

use quatrelle_store::Left;

use super::*;

/// Said, before what went wrong, when a message sent from the Outbox couldn't be taken out of it.
pub(super) const SENT_NOT_TAKEN_OUT: &str = "a message was sent but couldn't be taken out of the Outbox; while Quatrelle is open it isn't sent again, and it's taken out as soon as it can be";

/// The Outbox's mark on a message held back that the server wouldn't keep with its time (it
/// didn't keep the time it was given): it waits for its time here, as on any other account.
pub(super) const KEPT_HERE: &str = "kept here: ";

/// What the Outbox's mark says of a message: refused for good, or maybe gone already (the server
/// never said whether it took it). Neither goes again by itself.
pub(super) fn marked(item: &OutboxItem) -> (bool, bool) {
    let e = item.error.as_deref().unwrap_or_default();
    (e.starts_with("refused:"), e.starts_with("unconfirmed:"))
}

/// `now`, an Outbox message as it's kept, given what became of it as it was tried (`item`);
/// `false`: it was asked for at another time since.
fn marked_as(now: &mut OutboxItem, item: &OutboxItem) -> bool {
    if now.not_before != item.not_before {
        return false;
    }
    now.attempts = item.attempts;
    now.error.clone_from(&item.error);
    true
}

impl Worker {
    /// Send what waits in the Outbox, oldest first. Stops at the first failure that may clear
    /// up later (still offline); a message refused for good stays, marked `refused:` with the
    /// error, and one that may have gone (`Unconfirmed`) stays marked `unconfirmed:`: neither is
    /// sent again by itself.
    ///
    /// A message held back (Delay Delivery) waits for its time here, except on an account whose
    /// server keeps it until then ([`quatrelle_model::AccountConfig::server_holds_delayed`]): there it's handed
    /// to the server with its time at once ([`Worker::hand_over`]), and one that may be the
    /// server's already is looked for there ([`Worker::look_for_held`]). Its time come, it goes
    /// as any other, dated when it goes.
    ///
    /// What was taken out of it before and left files is cleared away first
    /// ([`Store::outbox_sweep`]); a message the Outbox couldn't be told of
    /// ([`Worker::outbox_done`]) is told again, and doesn't go in this round either way.
    ///
    /// Of a mail merge's messages, a few go, after the ordinary mail ([`super::merges`]).
    pub(crate) fn flush_outbox(&mut self) {
        self.merges.left = false;
        self.outbox_round();
        self.merges.sending = false;
        if !self.merges.left {
            self.read_merges_copies();
        }
    }

    fn outbox_round(&mut self) {
        self.store.outbox_sweep(&self.acc.id);
        let untold: HashSet<u64> = self.outbox_done.keys().copied().collect();
        self.tell_outbox_again();
        let server_holds = self.acc.server_holds_delayed();
        if server_holds {
            self.withdraw_all();
            self.late_on_server();
        }
        let mut merged = 0usize;
        for mut item in merges::in_order(self.store.outbox(&self.acc.id)) {
            self.merges.sending = item.batch.is_some();
            // Sent, refused or maybe gone already: the Outbox couldn't be told.
            if untold.contains(&item.id) {
                continue;
            }
            self.was_going(&mut item);
            // Held back (Delay Delivery) until its time, here; then dated when it goes. On a
            // server that keeps it, here too when it wouldn't keep its time.
            let held = item.not_before > now();
            // A copy to keep elsewhere, or not at all, is Quatrelle's to see to once it's gone: the
            // server, sending it by itself, would only know of Sent Items.
            let kept_here = !item.options.copy.is_usual() || item.error.as_deref().is_some_and(|e| e.starts_with(KEPT_HERE));
            if held && (!server_holds || kept_here) {
                continue;
            }
            let Some(raw) = self.store.outbox_raw(&self.acc.id, item.id) else { continue };
            let (refused, unconfirmed) = marked(&item);
            // Maybe the server's already (its answer lost): looked for there, never handed again.
            // Known not to be (never submitted, and taken back from there), it goes from here.
            let mut settled = false;
            if refused || (self.merges.sending && (self.merges.given_up || (unconfirmed && self.merges.stepping))) {
                continue;
            }
            if self.merges.sending && !unconfirmed {
                if merged >= merges::STEP {
                    self.merges.left = true;
                    return;
                }
                merged = merged.saturating_add(1);
            }
            if server_holds && unconfirmed && item.not_before != 0 {
                settled = self.look_for_held(&mut item, &raw);
                if !settled || held {
                    continue;
                }
            }
            if unconfirmed && !settled {
                // Maybe sent already: waits for the user's word, as one refused for good does.
                continue;
            }
            // Another with its Message-ID is still to be taken back from the server.
            if server_holds && self.behind_another(item.id, &raw) {
                continue;
            }
            if held {
                // (In its server's hands, nothing here would stop it any more.)
                if self.merge_lost(&mut item) {
                    continue;
                }
                if !self.hand_over(&mut item, &raw) {
                    return;
                }
                continue;
            }
            // Its time passed: one the server may have been handed before (its leaving here not
            // written, Quatrelle stopped) is looked for there first, never sent twice. On
            // Exchange (EWS) one kept here too: what was made of it there may be there still.
            if server_holds && item.not_before != 0 && !settled && (!kept_here || self.acc.ews.is_some()) {
                match self.may_send_here(&mut item, &raw) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => return,
                }
            }
            // Asked for now: the server may have been handed it meanwhile, or before.
            if server_holds && item.not_before == 0 {
                match self.may_send_now(&mut item, &raw) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => return,
                }
            }
            let raw = if item.not_before > 0 { quatrelle_mime::with_date(&raw, now()) } else { raw };
            if self.merges.sending {
                match self.merge_goes(&mut item) {
                    Some(true) => {}
                    Some(false) => continue,
                    None => return,
                }
                item.options.delivery_receipt &= self.merges.no_receipts != merges::merge_of(&item);
            }
            let mut sent = self.deliver(&raw, &item.from, &item.recipients, item.sent_folder.as_deref(), &item.options);
            // Its server offers no delivery receipts, and nothing of it went: no one is there to be
            // asked, and mail left behind would be worse than a receipt missing, which is said.
            if matches!(sent, Err(NetError::NoReceipts)) {
                item.options.delivery_receipt = false;
                sent = self.deliver(&raw, &item.from, &item.recipients, item.sent_folder.as_deref(), &item.options);
                if sent.is_ok() {
                    self.notice(quatrelle_model::job::SENT_WITHOUT_RECEIPT.to_string());
                    // Said once for the rest of its merge.
                    self.merges.no_receipts = merges::merge_of(&item);
                }
            }
            match sent {
                Ok(elsewhere) => {
                    // Left in the Outbox, it would go again.
                    let kept = self.store.outbox_left(&self.acc.id, item.id, Left::Sent).err();
                    if kept.is_some() {
                        self.outbox_done.insert(item.id, Untold::Sent);
                    }
                    let folder = item.sent_folder.take();
                    self.after_sent(item.id, &raw, &item.recipients, folder, &item.options, elsewhere);
                    if let Some(e) = kept {
                        log::error!("{}: message {} sent, but the Outbox couldn't be told", self.acc.id, item.id);
                        self.notice(format!("{SENT_NOT_TAKEN_OUT}: {e}"));
                    }
                }
                Err(e) => {
                    if !self.not_sent(&mut item, e) {
                        return;
                    }
                }
            }
        }
    }

    /// An Outbox message that didn't go (sent, or handed to the server with its time): why,
    /// kept with it and said. `false` when it may go later (offline, busy, the sign-in), which
    /// ends the round; refused (`refused:`) or maybe gone (`unconfirmed:`), it waits for the
    /// user's word and the round goes on.
    pub(super) fn not_sent(&mut self, item: &mut OutboxItem, e: NetError) -> bool {
        // A sender refused is refused for the whole of a merge, which waits for that to be seen to.
        let retry = e.is_retryable() || (item.batch.is_some() && matches!(e, NetError::Sender(_)));
        item.attempts = item.attempts.saturating_add(1);
        item.error = Some(match &e {
            _ if retry => e.to_string(),
            NetError::Unconfirmed(_) => format!("unconfirmed: {e}"),
            _ => format!("refused: {e}"),
        });
        match self.mark(item) {
            Ok(true) => {}
            // Deleted, taken back to be changed or asked for now meanwhile: the user's word goes.
            Ok(false) if item.batch.is_none() => return !retry,
            Ok(false) => {}
            Err(_) => {
                log::warn!("{}: message {}: why it wasn't sent couldn't be kept in the Outbox", self.acc.id, item.id);
                // Refused for good or maybe gone: never tried again for want of a mark.
                if !retry {
                    self.outbox_done.insert(item.id, Untold::Marked(Box::new(item.clone())));
                }
            }
        }
        // Told it may have gone: what's written down of it says so.
        if matches!(e, NetError::Unconfirmed(_)) {
            self.told_maybe_gone(item.id);
        }
        if retry && item.batch.is_some() {
            self.merge_waits(item, e.to_string(), e.is_fatal() || matches!(e, NetError::Later(_)));
            return false;
        }
        if retry {
            self.sink.emit(Event::Queued { account: self.id(), id: item.id, error: e.to_string() });
            return false;
        }
        self.tidy_stopped(item);
        let unconfirmed = matches!(e, NetError::Unconfirmed(_));
        self.sink.emit(Event::SendFailed { account: self.id(), id: item.id, error: e.to_string(), unconfirmed });
        true
    }

    /// What became of `item` (its attempts, its error) kept with it in the Outbox, as it is there
    /// now. `false`: it isn't there any more, or was asked for at another time since: nothing is
    /// written over the user's word.
    pub(super) fn mark(&self, item: &OutboxItem) -> quatrelle_store::Result<bool> {
        self.store.outbox_change(&self.acc.id, item.id, |now| marked_as(now, item)).map(|m| m.is_some())
    }

    /// Tells the Outbox again what it couldn't be told ([`Worker::outbox_done`]): a message that
    /// went is taken out, a refused one marked so, each forgotten once that's done. A refused one
    /// no longer there (deleted, or taken back to be changed) is forgotten, nothing written.
    fn tell_outbox_again(&mut self) {
        if self.outbox_done.is_empty() {
            return;
        }
        let (store, account, held) = (&self.store, &self.acc.id, &self.held_there);
        let there: HashSet<u64> = store.outbox(account).iter().map(|i| i.id).collect();
        let mut any = false;
        self.outbox_done.retain(|id, untold| {
            let told = match untold {
                Untold::Sent if held.iter().any(|h| h.id == *id && h.taken) => store.outbox_left(account, *id, Left::Held).is_ok(),
                Untold::Sent => store.outbox_left(account, *id, Left::Sent).is_ok(),
                Untold::Marked(item) => !there.contains(id) || store.outbox_change(account, *id, |now| marked_as(now, item)).is_ok(),
            };
            if told {
                log::info!("{account}: message {id}: the Outbox is told of it now");
                any = true;
            }
            !told
        });
        if any {
            self.sink.emit(Event::MailingsChanged { account: self.id() });
        }
    }
}
