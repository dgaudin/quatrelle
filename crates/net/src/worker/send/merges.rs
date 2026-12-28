// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the messages of a mail merge in the Outbox. A round sends a few of them,
//! after the ordinary mail there, then what's asked, new mail and the syncs have their turn before
//! the next few ([`Worker::merge_step`]). Each is marked as going before it's handed to the server
//! ([`GOING`]): whatever stops then, it may have gone, and isn't sent again by itself. Its server
//! asking to wait, the rest wait, and the window's session asks again in a while
//! ([`Event::MailingWaits`]).

use quatrelle_model::job::{MERGE_NOT_WRITTEN, MERGE_REFUSED_ALIKE, SEND_CUT_SHORT};
use quatrelle_store::GOING;

use super::*;

/// The most messages of mail merges a round sends.
pub(super) const STEP: usize = 5;

/// How many messages in a row the server may refuse in the same words before it's taken for its
/// refusing them all (a day's quota spent): the rest wait, rather than be refused one by one.
const ALIKE: usize = 3;

/// What the Outbox keeps with a message that was being handed to the server when Quatrelle stopped.
fn stopped() -> String {
    format!("unconfirmed: {SEND_CUT_SHORT}")
}

/// What an account's worker knows of the mail merges it sends.
#[derive(Default)]
pub(in crate::worker) struct Merges {
    /// Some of their messages may go now, past the round's few.
    pub(in crate::worker) left: bool,
    /// This round is for them.
    pub(super) stepping: bool,
    /// The message being sent is one of theirs.
    pub(super) sending: bool,
    /// The folder their copies went in, to be read again: once for a few, not for each.
    copies_in: Option<String>,
    /// The one whose server offers no delivery receipts, which was said.
    pub(super) no_receipts: Option<u64>,
    /// The merge whose messages the server refused last, in what words, and how many in a row.
    alike: Option<(u64, String, usize)>,
}

/// The Outbox's messages in the order a round takes them: ordinary mail first; then the merges',
/// those tried the least first (one the server puts off doesn't hold back the others), and last
/// those that wait for the user's word.
pub(super) fn in_order(mut items: Vec<OutboxItem>) -> Vec<OutboxItem> {
    items.sort_by_key(|i| i.batch.map(|_| (outbox::marked(i) != (false, false), i.attempts)));
    items
}

impl Worker {
    /// The next few messages of the mail merges, when some are left: with what's asked meanwhile,
    /// the Inbox looked at when its time comes, and other mail, in between.
    pub(in crate::worker) fn merge_step(&mut self) {
        if self.listening() {
            self.hear(Duration::ZERO);
        }
        if Instant::now() >= self.ahead_poll {
            self.look_between_downloads();
            self.read_merges_copies();
        }
        if self.conn.is_some() {
            self.merge_round();
        }
    }

    /// A round of the Outbox for the mail merges alone.
    pub(in crate::worker) fn merge_round(&mut self) {
        self.merges.stepping = true;
        self.flush_outbox();
        self.merges.stepping = false;
    }

    /// The folder the merges' messages were filed in, read again.
    pub(super) fn read_merges_copies(&mut self) {
        let Some(folder) = self.merges.copies_in.take() else { return };
        if self.conn.is_some() {
            self.sync_one(&folder);
        }
    }

    /// A message sent was filed in `folder`: read now, or with those of the merge it's of.
    pub(super) fn read_copy(&mut self, folder: String) {
        if self.merges.sending {
            self.merges.copies_in = Some(folder);
        } else {
            self.sync_one(&folder);
        }
    }

    /// `item` was being handed to the server when Quatrelle stopped: said, and kept for the user's
    /// word.
    pub(super) fn was_going(&mut self, item: &mut OutboxItem) {
        if item.error.as_deref() != Some(GOING) {
            return;
        }
        item.error = Some(stopped());
        if self.mark(item).is_ok_and(|there| there) {
            log::warn!("{}: message {} was being sent when Quatrelle stopped: it may have gone", self.acc.id, item.id);
            self.sink.emit(Event::SendFailed { account: self.id(), id: item.id, error: SEND_CUT_SHORT.into(), unconfirmed: true });
        }
    }

    /// `item`, a merge's, is about to be handed to the server: written down first. `Some(false)`:
    /// the user took it out, or stopped its merge; `None`: it couldn't be written down, and
    /// nothing goes until it can.
    pub(super) fn merge_goes(&mut self, item: &OutboxItem) -> Option<bool> {
        match self.store.outbox_mailing_go(&self.acc.id, item.id) {
            Ok(goes) => Some(goes),
            Err(e) => {
                log::warn!("{}: a mail merge waits: what's being sent couldn't be written down: {e}", self.acc.id);
                self.merge_waits(item, format!("{MERGE_NOT_WRITTEN}: {e}"), true);
                None
            }
        }
    }

    pub(super) fn merge_waits(&mut self, item: &OutboxItem, error: String, again: bool) {
        // Stopped by the user as it was being handed over: it didn't go, and won't.
        if let Err(e) = self.store.outbox_mailing_not_gone(&self.acc.id, item.id) {
            log::warn!("{}: {e}", self.acc.id);
        }
        let mailing = item.batch.map(|b| b.id).unwrap_or_default();
        self.sink.emit(Event::MailingWaits { account: self.id(), mailing, error, again });
    }

    /// The server refused `item`, a merge's, for good (`e`): so it is, unless it refused those
    /// before it in the same words. Then it's refusing them all, and the rest wait, this one with
    /// them. What it says of an address (5.1.x) is that address's.
    pub(super) fn refused_alike(&mut self, item: &OutboxItem, e: NetError) -> NetError {
        let mailing = item.batch.map(|b| b.id).unwrap_or_default();
        let why = e.to_string();
        if e.is_retryable() || matches!(e, NetError::Unconfirmed(_) | NetError::NoReceipts) || why.contains("5.1.") {
            return e;
        }
        let count = match &self.merges.alike {
            Some((m, w, n)) if *m == mailing && *w == why => n.saturating_add(1),
            _ => 1,
        };
        self.merges.alike = Some((mailing, why.clone(), count));
        if count < ALIKE { e } else { NetError::Later(format!("{MERGE_REFUSED_ALIKE}: {why}")) }
    }

    pub(super) fn merge_message_went(&mut self) {
        self.merges.alike = None;
    }
}
