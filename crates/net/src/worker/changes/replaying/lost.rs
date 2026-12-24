// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages a change names that the server knows by an id of its own (JMAP, Microsoft Graph, Exchange),
//! lost here: Quatrelle closed between a folder's list and the numbers of its messages, or the numbering was
//! damaged. A change queued keeps its messages' numbers, so one without an id was lost, never let go of. It's
//! looked for again by its Message-ID; not found, the change isn't made for it, and that is said: with no id to
//! name, the request had nothing in it, went through, and the change was off the queue without a word.

use super::super::copy_mail::Ids;
use super::super::transfer::searched;
use super::*;

/// What the change's failure says.
pub(super) const LOST: &str = "this computer no longer had the message's id on the server; its folder is read again, and the change can be made anew";

/// How many messages of one change are looked for: each is a search of its folder.
const LOOKED_FOR: usize = 50;

/// The messages of a change that can't be named to the server.
pub(super) struct Lost {
    /// The change, for them alone.
    pub(super) op: Op,
    /// The change as it was, for all its messages.
    pub(super) whole: Op,
}

impl Lost {
    /// None of the change's messages can be named.
    pub(super) fn all(&self) -> bool {
        self.op.keys().len() == self.whole.keys().len()
    }
}

impl Worker {
    /// Takes out of `op` the messages whose id on the server isn't known here, those found again apart. A copy
    /// keeps them: it says itself which it can't make. An error: the server didn't say, and the change waits.
    pub(super) fn set_apart_lost(&mut self, op: &mut Op) -> Result<Option<Lost>> {
        if !matches!(self.conn, Some(Conn::Jmap(_) | Conn::Graph(_) | Conn::Ews(_))) {
            return Ok(None);
        }
        let unknown: Vec<MessageKey> = op.keys().iter().filter(|k| !self.named(k)).cloned().collect();
        if unknown.is_empty() {
            return Ok(None);
        }
        // The disk's trouble, not the messages'.
        if self.numbering_unread.is_some() {
            return Err(NetError::Later("the server's message numbers couldn't be read on this computer".into()));
        }
        let mut ids = Ids::default();
        let mut found = 0usize;
        for key in unknown.iter().filter(|k| k.validity == jmap::VALIDITY).take(LOOKED_FOR) {
            found = found.saturating_add(usize::from(self.found_again(key, &mut ids, &unknown)?));
        }
        log::warn!("{}: {} messages of a change had no id here, {found} found again: {}", self.acc.id, unknown.len(), op.summary());
        if found > 0 {
            self.save_jstate();
        }
        if found == unknown.len() || matches!(op, Op::Copy { .. }) {
            return Ok(None);
        }
        let whole = op.clone();
        op.retain_keys(|k| self.named(k));
        let mut lost = whole.clone();
        lost.retain_keys(|k| !self.named(k));
        Ok(Some(Lost { op: lost, whole }))
    }

    /// Whether the server's id of a message is known.
    fn named(&self, key: &MessageKey) -> bool {
        key.validity == jmap::VALIDITY && self.jstate.id(key.uid).is_some()
    }

    /// A message looked for in its folder on the server by its Message-ID, as its row here has it, or its source
    /// (a message moved here is no longer in its folder's list). Found, it has the number it had. Two with that
    /// Message-ID there, neither listed here: neither is taken for it.
    fn found_again(&mut self, key: &MessageKey, ids: &mut Ids, wanted: &[MessageKey]) -> Result<bool> {
        let mut mid = ids.of(&self.store, key, wanted);
        if mid.is_empty() {
            let kept = self.store.read_body(key).and_then(|raw| crate::exchange::delayed::message_id(&raw));
            mid = kept.as_deref().and_then(searched).unwrap_or_default().to_string();
        }
        if mid.is_empty() {
            return Ok(false);
        }
        let there = match self.copies_now(&key.folder, &mid) {
            Err(e) if crate::gone(&e) || matches!(e, NetError::No(_) | NetError::Refused(_)) => return Ok(false),
            r => r?,
        };
        let mut fresh = there.iter().filter(|(id, _)| self.jstate.known(id).is_none());
        let (Some((id, _)), None) = (fresh.next(), fresh.next()) else { return Ok(false) };
        self.jstate.set_number(id, key.uid);
        Ok(true)
    }

    /// The change wasn't made for these: said, and their folders, to be read again.
    pub(super) fn say_lost(&mut self, lost: Lost) -> Vec<String> {
        let mut folders: Vec<String> = lost.op.keys().iter().map(|k| k.folder.clone()).collect();
        folders.sort_unstable();
        folders.dedup();
        self.mark_to_read_in_full(&folders);
        // Quatrelle's own tidying is nobody's change.
        if !matches!(lost.op, Op::Expunge { tidy: true, .. }) {
            self.sink.emit(Event::OpFailed { account: self.id(), op: lost.op, error: LOST.into() });
        }
        folders
    }
}
