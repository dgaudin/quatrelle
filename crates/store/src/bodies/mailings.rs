// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: a mail merge's messages in the Outbox, all of them or none. Each is an ordinary one
//! of its account's Outbox that says which merge it's of ([`Batch`]); a file beside them
//! (`<id>.mailing`, [`Mailing`]) says whether they're all there. Until it does, none of them is listed, so
//! none is sent: a merge cut short as it went in (Quatrelle stopped, a full disk) wrote to nobody,
//! and is cleared away whole ([`Store::outbox_drop_unready`]).

use super::*;

/// The end of a merge's file.
const MAILING: &str = ".mailing";

/// What a merge's message says went wrong with it while it's being handed to its server, for
/// whatever stops before the answer is written down: it may have gone, and isn't sent again by
/// itself ([`Store::outbox_mailing_go`]).
pub const GOING: &str = "unconfirmed: it was being sent";

/// The merge a message is of, and how many messages that one has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub id: u64,
    pub of: usize,
}

/// The merge a message's bookkeeping names, or none for one that can't be read: the message is
/// sent all the same.
pub(crate) fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Batch>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// A mail merge in the Outbox.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mailing {
    pub id: u64,
    pub of: usize,
    /// Its messages' numbers, written before any of them: whatever was left of them is found.
    pub messages: Vec<u64>,
    /// Every one of its messages is in the Outbox: they may go.
    pub ready: bool,
    /// Its subject as it was written, its fields by their names.
    pub subject: String,
    /// The user stopped it: none of its messages left goes, nor is listed, but those [`kept`]
    /// (the user's word, one write, and the worker clears the rest away after).
    ///
    /// [`kept`]: Mailing::kept
    pub stopped: bool,
    /// Those that may have gone as it was stopped, or were going just then.
    pub kept: Vec<u64>,
    /// How many of its messages the user took out of the Outbox.
    pub taken_out: usize,
    /// How it ended was said (some of its messages may still be there, refused).
    pub told: bool,
}

impl Mailing {
    /// Whether its message `id` is listed.
    fn lists(&self, id: u64) -> bool {
        self.ready && (!self.stopped || self.kept.contains(&id))
    }
}

/// What hides a merge's messages in the Outbox ([`Store::outbox`]): a file that can't be read for
/// now, or what it says.
pub(super) enum Hides {
    Unread,
    Said(Mailing),
}

impl Hides {
    pub(super) fn hides(&self, id: u64) -> bool {
        match self {
            Hides::Unread => true,
            Hides::Said(mailing) => !mailing.lists(id),
        }
    }
}

impl Store {
    fn mailing_path(&self, account: &str, id: u64) -> PathBuf {
        self.outbox_dir(account).join(format!("{id}{MAILING}"))
    }

    /// The merges some of whose messages aren't listed, of those `there` (the Outbox's files'
    /// names). A damaged file hides none: they'd never go, and nothing would say so.
    pub(super) fn hiding(&self, account: &str, there: &HashSet<&str>) -> HashMap<u64, Hides> {
        let ids = there.iter().filter_map(|name| name.strip_suffix(MAILING)?.parse::<u64>().ok());
        ids.filter_map(|id| match self.files.read(&self.mailing_path(account, id)) {
            Ok(raw) => serde_json::from_slice::<Mailing>(&raw).ok().map(|mailing| (id, Hides::Said(mailing))),
            Err(e) => (e.kind() != io::ErrorKind::NotFound).then_some((id, Hides::Unread)),
        })
        .collect()
    }

    /// A merge begins to go into `account`'s Outbox: written down before any of its messages, none
    /// of which is listed until [`Store::outbox_mailing_release`].
    pub fn outbox_mailing_begin(&self, account: &str, mailing: &Mailing) -> Result<()> {
        let _turn = self.outbox_turn();
        self.write_json(&self.mailing_path(account, mailing.id), &Mailing { ready: false, ..mailing.clone() })
    }

    /// Some of its messages, with their sources: each says the merge it's of
    /// ([`OutboxItem::batch`]).
    pub fn outbox_mailing_add(&self, account: &str, messages: &[(OutboxItem, Vec<u8>)]) -> Result<()> {
        let _turn = self.outbox_turn();
        let dir = self.outbox_dir(account);
        let mut files = Vec::with_capacity(messages.len().saturating_mul(2));
        for (item, raw) in messages {
            let mark = dir.join(format!("{}{GONE}", item.id));
            if self.files.is_file(&mark)
                && let Some(e) = self.left_after_removal(&mark)
            {
                return Err(io_err(&mark)(e));
            }
            let path = dir.join(format!("{}.json", item.id));
            let json = serde_json::to_vec(item).map_err(|source| StoreError::Json { path: path.display().to_string(), source })?;
            files.push((dir.join(format!("{}.eml", item.id)), raw.clone()));
            files.push((path, json));
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.files.write_many(&files)?;
        #[cfg(target_arch = "wasm32")]
        for (path, bytes) in &files {
            self.files.write(path, bytes)?;
        }
        Ok(())
    }

    /// Every message of the merge `id` is in the Outbox: they're listed from now on, and may go.
    /// `false`, and nothing changed, when one of them isn't there.
    pub fn outbox_mailing_release(&self, account: &str, id: u64) -> Result<bool> {
        let _turn = self.outbox_turn();
        let Some(mut mailing) = self.outbox_mailing(account, id) else { return Ok(false) };
        let files = self.files.list(&self.outbox_dir(account));
        let there: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        let is = |id: &u64, end: &str| there.contains(format!("{id}{end}").as_str());
        let distinct: HashSet<&u64> = mailing.messages.iter().collect();
        if distinct.len() != mailing.of || !mailing.messages.iter().all(|m| is(m, ".json") && is(m, ".eml") && !is(m, GONE)) {
            return Ok(false);
        }
        mailing.ready = true;
        self.write_json(&self.mailing_path(account, id), &mailing)?;
        Ok(true)
    }

    /// The merge `id` as it's written down.
    pub fn outbox_mailing(&self, account: &str, id: u64) -> Option<Mailing> {
        let raw = self.files.read(&self.mailing_path(account, id)).ok()?;
        serde_json::from_slice::<Mailing>(&raw).ok().filter(|mailing| mailing.id == id)
    }

    /// Every merge written down in `account`'s Outbox.
    pub fn outbox_mailings(&self, account: &str) -> Vec<Mailing> {
        let ids = self.files.list(&self.outbox_dir(account));
        let mut mailings: Vec<Mailing> =
            ids.iter().filter_map(|(name, _)| self.outbox_mailing(account, name.strip_suffix(MAILING)?.parse().ok()?)).collect();
        mailings.sort_by_key(|mailing| mailing.id);
        mailings
    }

    /// What's written down of the merge `id` changed; nothing when it isn't there any more.
    pub fn outbox_mailing_change(&self, account: &str, id: u64, change: impl FnOnce(&mut Mailing)) -> Result<()> {
        let _turn = self.outbox_turn();
        let Some(mut mailing) = self.outbox_mailing(account, id) else { return Ok(()) };
        change(&mut mailing);
        self.write_json(&self.mailing_path(account, id), &mailing)
    }

    /// The merge `id` is over, none of its messages left: nothing more is written down of it.
    pub fn outbox_mailing_end(&self, account: &str, id: u64) {
        let _turn = self.outbox_turn();
        let _ = self.files.remove_file(&self.mailing_path(account, id));
    }

    /// The messages of the merge `id`, listed or not.
    fn of_mailing(&self, account: &str, id: u64) -> Vec<OutboxItem> {
        let files = self.files.list(&self.outbox_dir(account));
        let there: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        self.listed_in(&files, &there).filter(|item| item.batch.is_some_and(|b| b.id == id)).collect()
    }

    /// The merge `id`, never released, cleared away whole: its messages, then what's written down
    /// of it, last, so that whatever stops on the way leaves none of them listed.
    pub fn outbox_mailing_drop(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        let written = self.outbox_mailing(account, id).map(|m| m.messages).unwrap_or_default();
        let files = self.files.list(&self.outbox_dir(account));
        let there: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        for message in written.into_iter().filter(|m| [".eml", ".json", GONE].iter().any(|end| there.contains(format!("{m}{end}").as_str()))) {
            self.take_out(account, message)?;
        }
        match self.left_after_removal(&self.mailing_path(account, id)) {
            Some(e) => Err(io_err(&self.mailing_path(account, id))(e)),
            None => Ok(()),
        }
    }

    /// The merges cut short as they went into `account`'s Outbox, cleared away: none of their
    /// messages went, and none will. To be called as Quatrelle starts, before any merge begins.
    pub fn outbox_drop_unready(&self, account: &str) -> Vec<Mailing> {
        let mut dropped = Vec::new();
        for mailing in self.outbox_mailings(account).into_iter().filter(|mailing| !mailing.ready) {
            match self.outbox_mailing_drop(account, mailing.id) {
                Ok(()) => dropped.push(mailing),
                // Still not listed, so never sent: cleared at the next start.
                Err(e) => log::warn!("{account}: a mail merge cut short couldn't be cleared away: {e}"),
            }
        }
        dropped
    }

    /// The merge `id` stopped at the user's word: none of its messages left is listed any more,
    /// but those `maybe_gone` says may have gone, or are going now. How many won't go; what's left
    /// of them is cleared away by [`Store::outbox_clear_stopped`].
    pub fn outbox_mailing_stop(&self, account: &str, id: u64, maybe_gone: impl Fn(&OutboxItem) -> bool) -> Result<usize> {
        let _turn = self.outbox_turn();
        let Some(mut mailing) = self.outbox_mailing(account, id).filter(|m| m.ready && !m.stopped) else { return Ok(0) };
        let (kept, gone): (Vec<OutboxItem>, Vec<OutboxItem>) = self.of_mailing(account, id).into_iter().partition(maybe_gone);
        mailing.stopped = true;
        mailing.kept = kept.iter().map(|item| item.id).collect();
        mailing.taken_out = mailing.taken_out.saturating_add(gone.len());
        self.write_json(&self.mailing_path(account, id), &mailing)?;
        Ok(gone.len())
    }

    /// The merge's message `id` is about to be handed to the server: its bookkeeping
    /// says so ([`GOING`]), for whatever stops before the server's answer is written down. `false`: it was
    /// taken out meanwhile, or its merge stopped, and it isn't to go.
    pub fn outbox_mailing_go(&self, account: &str, id: u64) -> Result<bool> {
        let _turn = self.outbox_turn();
        let Some(mut item) = self.outbox_item(account, id) else { return Ok(false) };
        if item.batch.and_then(|b| self.outbox_mailing(account, b.id)).is_some_and(|mailing| !mailing.lists(id)) {
            return Ok(false);
        }
        item.error = Some(GOING.to_string());
        self.write_json(&self.outbox_dir(account).join(format!("{id}.json")), &item)?;
        Ok(true)
    }

    /// The merge's message `id`, handed to the server as the user stopped its merge, didn't go
    /// after all: it's not to go again, and is taken out with the others.
    pub fn outbox_mailing_not_gone(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        let mailing = self.outbox_item(account, id).and_then(|i| i.batch).and_then(|b| self.outbox_mailing(account, b.id));
        let Some(mut mailing) = mailing.filter(|m| m.stopped && m.kept.contains(&id)) else { return Ok(()) };
        mailing.kept.retain(|k| *k != id);
        mailing.taken_out = mailing.taken_out.saturating_add(1);
        self.write_json(&self.mailing_path(account, mailing.id), &mailing)
    }

    /// The messages of the merges the user stopped taken out of `account`'s Outbox, those that may
    /// have gone aside. `recall`: its server may have some of them, and is to give them back
    /// ([`Store::outbox_recall`]).
    pub fn outbox_clear_stopped(&self, account: &str, recall: bool) {
        for mailing in self.outbox_mailings(account).into_iter().filter(|m| m.stopped) {
            let _turn = self.outbox_turn();
            for item in self.of_mailing(account, mailing.id).into_iter().filter(|item| !mailing.lists(item.id)) {
                let cleared = if recall { self.recall(account, item.id) } else { self.take_out(account, item.id) };
                if let Err(e) = cleared {
                    // Still not listed, so never sent: at the next round.
                    log::warn!("{account}: a message of a mail merge stopped couldn't be cleared away: {e}");
                }
            }
        }
    }

    /// What's written down of the merges ready in `from`'s Outbox, copied to `to`'s: their
    /// messages move there ([`Store::outbox_hand_over`]).
    pub(super) fn copy_mailings(&self, from: &str, to: &str) -> Result<()> {
        self.outbox_mailings(from)
            .iter()
            .filter(|mailing| mailing.ready)
            .try_for_each(|mailing| self.write_json(&self.mailing_path(to, mailing.id), mailing))
    }
}

#[cfg(test)]
mod tests;
