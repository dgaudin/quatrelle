// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: an Outbox message handed to its server with its time (Delay Delivery), while the
//! user may delete it, take it back to change it, or ask for it now. The window and the account's
//! worker each write the Outbox: every look at a message and what's written after it is one step
//! ([`Store::outboxes`](crate::Store)), so exactly one of the two sees the other's word, and the
//! user's last one is what's done.

use std::sync::{MutexGuard, PoisonError};

use super::*;

/// The end of the mark a message its server took has, beside its [`GONE`] mark, until the window
/// knows it left: its files stay meanwhile, for the user's last word on it.
pub(super) const HANDED: &str = ".handed";
/// The end of the mark of a message the user deleted or took back to change: were its server to
/// have it, it's to be taken back from there.
const RECALL: &str = ".recall";

/// What an Outbox message its server just took was here ([`Store::outbox_hand`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handed {
    /// As it was handed: it left the Outbox.
    Taken,
    /// Asked for at another time since (Send now): it stays in the Outbox.
    Changed,
    /// Deleted, or taken back to be changed.
    Gone,
}

impl Store {
    pub(super) fn outbox_turn(&self) -> MutexGuard<'_, ()> {
        self.outboxes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The Outbox message `id` as it's kept now; `None` once it was taken out, or its mail merge
    /// was stopped ([`Mailing`]).
    pub fn outbox_item(&self, account: &str, id: u64) -> Option<OutboxItem> {
        self.only_listed(account, vec![self.kept_item(account, id)?]).pop()
    }

    /// The message `id`, not taken out, whatever its mail merge says of it.
    pub(super) fn kept_item(&self, account: &str, id: u64) -> Option<OutboxItem> {
        let dir = self.outbox_dir(account);
        let is = |end: &str| self.files.is_file(&dir.join(format!("{id}{end}")));
        if is(GONE) || !is(".eml") {
            return None;
        }
        let item = serde_json::from_slice::<OutboxItem>(&self.files.read(&dir.join(format!("{id}.json"))).ok()?).ok()?;
        (item.id == id).then_some(item)
    }

    /// The bookkeeping of the Outbox message `id` changed from what it is now, unless `change`
    /// says no (`false`): what was written, or `None` when nothing was (it said no, or the
    /// message was taken out meanwhile).
    pub fn outbox_change(&self, account: &str, id: u64, change: impl FnOnce(&mut OutboxItem) -> bool) -> Result<Option<OutboxItem>> {
        let _turn = self.outbox_turn();
        let Some(mut item) = self.outbox_item(account, id) else { return Ok(None) };
        if !change(&mut item) {
            return Ok(None);
        }
        self.write_json(&self.outbox_dir(account).join(format!("{id}.json")), &item)?;
        Ok(Some(item))
    }

    /// The server took `item`: out of the Outbox, unless the user had another word meanwhile. Its
    /// files stay beside its marks until the window knows ([`Store::outbox_remove`]), so a word
    /// said just before that is still heard ([`Store::outbox_ask_again`]).
    pub fn outbox_hand(&self, account: &str, item: &OutboxItem) -> Result<Handed> {
        let _turn = self.outbox_turn();
        match self.outbox_item(account, item.id) {
            None => return Ok(Handed::Gone),
            Some(now) if now.not_before != item.not_before => return Ok(Handed::Changed),
            Some(_) => {}
        }
        if let Some(batch) = &item.batch {
            self.note_left(account, batch.id, &[(item.id, Some(Left::Held))])?;
        }
        let dir = self.outbox_dir(account);
        let handed = dir.join(format!("{}{HANDED}", item.id));
        // No mark can be written: out as any other.
        if self.files.write(&handed, b"").is_err() || self.files.write(&dir.join(format!("{}{GONE}", item.id)), b"").is_err() {
            self.take_out(account, item.id)?;
        }
        Ok(Handed::Taken)
    }

    /// The user's word on a message whose server just took it, before the window knew it left:
    /// back in the Outbox, changed by `change`. `None` when it wasn't handed to a server (it was
    /// sent, or deleted): it doesn't come back.
    pub fn outbox_ask_again(&self, account: &str, id: u64, change: impl FnOnce(&mut OutboxItem)) -> Result<Option<OutboxItem>> {
        let _turn = self.outbox_turn();
        let dir = self.outbox_dir(account);
        let (handed, json) = (dir.join(format!("{id}{HANDED}")), dir.join(format!("{id}.json")));
        if !self.files.is_file(&handed) || !self.files.is_file(&dir.join(format!("{id}.eml"))) {
            return Ok(None);
        }
        let Some(mut item) = self.files.read(&json).ok().and_then(|b| serde_json::from_slice::<OutboxItem>(&b).ok()).filter(|i| i.id == id) else {
            return Ok(None);
        };
        change(&mut item);
        self.write_json(&json, &item)?;
        if let Some(batch) = &item.batch {
            self.note_left(account, batch.id, &[(id, None)])?;
        }
        let gone = dir.join(format!("{id}{GONE}"));
        if let Some(e) = self.left_after_removal(&gone) {
            return Err(io_err(&gone)(e));
        }
        let _ = self.files.remove_file(&handed);
        Ok(Some(item))
    }

    /// [`Store::outbox_remove`] at the user's word (deleted, or taken back to be changed), on an
    /// account whose server keeps what's sent for later: marked first to be taken back from the
    /// server too ([`Store::outbox_recalls`]), which may have it by now.
    pub fn outbox_recall(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        let dir = self.outbox_dir(account);
        let mark = dir.join(format!("{id}{RECALL}"));
        self.files.write(&mark, b"")?;
        self.take_out(account, id).inspect_err(|_| {
            let _ = self.files.remove_file(&mark);
        })
    }

    /// The messages to be taken back from the server ([`Store::outbox_recall`]).
    pub fn outbox_recalls(&self, account: &str) -> Vec<u64> {
        self.files.list(&self.outbox_dir(account)).iter().filter_map(|(name, _)| name.strip_suffix(RECALL)?.parse().ok()).collect()
    }

    /// The message `id` was seen to on the server, or it never had it.
    pub fn outbox_recalled(&self, account: &str, id: u64) {
        let _ = self.files.remove_file(&self.outbox_dir(account).join(format!("{id}{RECALL}")));
    }

    /// What messages handed to the server left here when Quatrelle stopped before the window knew:
    /// cleared away. To be called before anything is handed.
    pub fn outbox_forget_handed(&self, account: &str) {
        let _turn = self.outbox_turn();
        for (name, _) in self.files.list(&self.outbox_dir(account)) {
            if let Some(id) = name.strip_suffix(HANDED).and_then(|id| id.parse::<u64>().ok())
                && let Err(e) = self.take_out(account, id)
            {
                log::warn!("{account}: what a message handed to the server left here couldn't be cleared: {e}");
            }
        }
    }
}
