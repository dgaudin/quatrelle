// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: a mail merge's messages in the Outbox, all of them or none. Each is an ordinary one
//! of its account's Outbox that says which merge it's of ([`Batch`]); a file beside them
//! (`<id>.mailing`, [`Mailing`]) says whether they're all there, what became of those that left,
//! and whether the user stopped it. One rule tells what's still to go ([`Mailing::lists`]): what
//! it leaves out isn't listed, and isn't given out to be sent ([`Store::outbox_mailing_go`]).
//!
//! A merge cut short as it went in (Quatrelle stopped, a full disk) wrote to nobody, and is
//! cleared away whole. Stopped, what isn't being sent is taken out there and then, under the
//! Outbox's lock: nothing is left for a later step to undo.

use super::*;

/// The end of a merge's file.
const MAILING: &str = ".mailing";

/// What a merge's message says went wrong with it while it's being handed to its server, for
/// whatever stops before the answer is written down: it may have gone, and isn't sent again by
/// itself ([`Store::outbox_mailing_go`]).
pub const GOING: &str = "unconfirmed: it was being sent";

/// The merge a message is of, and its row in the Outbox: its source isn't read to be listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Batch {
    pub id: u64,
    pub row: Option<Box<Summary>>,
}

/// The merge a message's bookkeeping names, or none for one that can't be read: the message is
/// sent all the same.
pub(crate) fn lenient<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Option<Batch>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// What became of a merge's message that left the Outbox. One that did and says nothing of it was
/// taken out: it didn't go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Left {
    /// It went.
    Sent,
    /// Its server has it, to send at its time.
    Held,
    /// The same, the user having stopped the merge since: asked back from there.
    AskedBack,
    /// Asked back, its server wouldn't give it, or nothing says it did: it may still go.
    MayGo,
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
    /// When they go, when it's later (Unix seconds).
    pub at: i64,
    /// Those that left the Outbox, by their numbers.
    pub left: BTreeMap<u64, Left>,
    /// The user stopped it: none goes from then on. One that was being sent just then stays in
    /// the Outbox until its server says.
    pub stopped: bool,
    /// How it ended was said (some of its messages may still be there, refused).
    pub told: bool,
}

impl Mailing {
    /// Whether its message `item` is in the Outbox to be seen, and sent.
    fn lists(&self, item: &OutboxItem) -> bool {
        self.ready && !self.left.contains_key(&item.id) && (!self.stopped || may_have_gone(item))
    }

    /// How many of those that left it are `left`.
    pub fn count(&self, left: Left) -> usize {
        self.left.values().filter(|l| **l == left).count()
    }
}

/// The server never said whether it took `item`, or hasn't yet.
fn may_have_gone(item: &OutboxItem) -> bool {
    item.error.as_deref().is_some_and(|e| e.starts_with("unconfirmed:"))
}

impl Store {
    fn mailing_path(&self, account: &str, id: u64) -> PathBuf {
        self.outbox_dir(account).join(format!("{id}{MAILING}"))
    }

    /// The merge `id` as it's written down; none when nothing is, or nothing that can be read, and
    /// an error when it can't be told for now.
    fn read_mailing(&self, account: &str, id: u64) -> io::Result<Option<Mailing>> {
        match self.files.read(&self.mailing_path(account, id)) {
            Ok(raw) => Ok(serde_json::from_slice::<Mailing>(&raw).ok().filter(|mailing| mailing.id == id)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Those of `items` that are in the Outbox to be seen, and sent. A merge's whose file is lost
    /// or damaged are, to say why they don't go; not those of one that can't be read for now.
    pub(super) fn only_listed(&self, account: &str, items: Vec<OutboxItem>) -> Vec<OutboxItem> {
        let mut read: HashMap<u64, io::Result<Option<Mailing>>> = HashMap::new();
        let mut listed = |item: &OutboxItem| {
            let Some(batch) = &item.batch else { return true };
            match read.entry(batch.id).or_insert_with(|| self.read_mailing(account, batch.id)) {
                Ok(mailing) => mailing.as_ref().is_none_or(|mailing| mailing.lists(item)),
                Err(_) => false,
            }
        };
        items.into_iter().filter(|item| listed(item)).collect()
    }

    /// Many files written at once.
    fn write_all(&self, files: &[(PathBuf, Vec<u8>)]) -> Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        self.files.write_many(files)?;
        #[cfg(target_arch = "wasm32")]
        for (path, bytes) in files {
            self.files.write(path, bytes)?;
        }
        Ok(())
    }

    /// A merge begins to go into `account`'s Outbox: written down before any of its messages, none
    /// of which is listed until [`Store::outbox_mailing_release`].
    pub fn outbox_mailing_begin(&self, account: &str, mailing: &Mailing) -> Result<()> {
        let _turn = self.outbox_turn();
        self.write_json(&self.mailing_path(account, mailing.id), &Mailing { ready: false, ..mailing.clone() })
    }

    /// Some of the messages of the merge `id`, with their sources. Refused once it's no longer
    /// going in (another program cleared it away): they'd be there with nothing to hold them back.
    pub fn outbox_mailing_add(&self, account: &str, id: u64, messages: &[(OutboxItem, Vec<u8>)]) -> Result<()> {
        let _turn = self.outbox_turn();
        if self.outbox_mailing(account, id).is_none_or(|mailing| mailing.ready) {
            return Err(io_err(&self.mailing_path(account, id))(io::Error::other("the mail merge isn't going into the Outbox any more")));
        }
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
        self.write_all(&files)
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
        self.read_mailing(account, id).ok().flatten()
    }

    /// Every merge written down in `account`'s Outbox.
    pub fn outbox_mailings(&self, account: &str) -> Vec<Mailing> {
        let ids = self.files.list(&self.outbox_dir(account));
        let mut mailings: Vec<Mailing> =
            ids.iter().filter_map(|(name, _)| self.outbox_mailing(account, name.strip_suffix(MAILING)?.parse().ok()?)).collect();
        mailings.sort_by_key(|mailing| mailing.id);
        mailings
    }

    /// The merges' messages that left `account`'s Outbox and are `left`.
    pub fn outbox_mailings_left(&self, account: &str, left: Left) -> HashSet<u64> {
        let mailings = self.outbox_mailings(account);
        mailings.iter().flat_map(|mailing| mailing.left.iter()).filter(|(_, l)| **l == left).map(|(id, _)| *id).collect()
    }

    /// How the merge `id` ended was said.
    pub fn outbox_mailing_told(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        let Some(mut mailing) = self.outbox_mailing(account, id) else { return Ok(()) };
        mailing.told = true;
        self.write_json(&self.mailing_path(account, id), &mailing)
    }

    /// The merge `id` is over: nothing more is written down of it. `false`, and it's all still
    /// there, while any of its messages has files left.
    pub fn outbox_mailing_end(&self, account: &str, id: u64) -> bool {
        let _turn = self.outbox_turn();
        self.of_mailing(account, id).is_empty() && self.left_after_removal(&self.mailing_path(account, id)).is_none()
    }

    /// The messages of the merge `id` that have files, listed or not.
    fn of_mailing(&self, account: &str, id: u64) -> Vec<OutboxItem> {
        let files = self.files.list(&self.outbox_dir(account));
        let there: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        self.kept_in(&files, &there).filter(|item| item.batch.as_ref().is_some_and(|b| b.id == id)).collect()
    }

    /// The messages `ids` out of the Outbox, as [`Store::outbox_remove`] takes one: marked first,
    /// so that whatever stops on the way none is listed again.
    fn take_out_many(&self, account: &str, ids: &[u64]) -> Result<()> {
        let dir = self.outbox_dir(account);
        let named = |end: &str| ids.iter().map(|id| dir.join(format!("{id}{end}"))).collect::<Vec<_>>();
        let marked = self.write_all(&named(GONE).into_iter().map(|mark| (mark, Vec::new())).collect::<Vec<_>>());
        let files = [named(".json"), named(".eml")].concat();
        let removed = self.files.remove_many(&files);
        if files.iter().any(|f| self.files.is_file(f)) {
            // Their marks keep them out, and the sweep clears them away later.
            log::warn!("{account}: messages of a mail merge taken out of the Outbox left files: {removed:?}");
            return marked;
        }
        let _ = self.files.remove_many(&[named(HANDED), named(GONE)].concat());
        Ok(())
    }

    /// The merge `id`, not one of whose messages may go, cleared away whole: its messages, those
    /// it was to have and any that says it's of it, then what's written down of it, last.
    pub fn outbox_mailing_drop(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        let written = self.outbox_mailing(account, id).map(|m| m.messages).unwrap_or_default();
        let files = self.files.list(&self.outbox_dir(account));
        let there: HashSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        let any = |m: &u64| [".eml", ".json", GONE].iter().any(|end| there.contains(format!("{m}{end}").as_str()));
        let mut out: Vec<u64> = written.into_iter().filter(any).chain(self.of_mailing(account, id).iter().map(|item| item.id)).collect();
        out.sort_unstable();
        out.dedup();
        self.take_out_many(account, &out)?;
        match self.left_after_removal(&self.mailing_path(account, id)) {
            Some(e) => Err(io_err(&self.mailing_path(account, id))(e)),
            None => Ok(()),
        }
    }

    /// What stopping part way left of the merges in `account`'s Outbox cleared away: those that
    /// hadn't gone in whole (given back: none of their messages went, and none will), and the
    /// messages that had left the others. To be called as Quatrelle starts, before any merge begins.
    pub fn outbox_tidy_mailings(&self, account: &str) -> Vec<Mailing> {
        let mut dropped = Vec::new();
        for mailing in self.outbox_mailings(account) {
            let tidied = if mailing.ready { self.outbox_mailing_tidy(account, mailing.id) } else { self.outbox_mailing_drop(account, mailing.id) };
            match tidied {
                Ok(()) if mailing.ready => {}
                Ok(()) => dropped.push(mailing),
                // Still not listed, so never sent: cleared at the next start.
                Err(e) => log::warn!("{account}: what's left of a mail merge couldn't be cleared away: {e}"),
            }
        }
        dropped
    }

    /// The files of the merge `id`'s messages that aren't to be seen, nor sent, cleared away.
    pub fn outbox_mailing_tidy(&self, account: &str, id: u64) -> Result<()> {
        let _turn = self.outbox_turn();
        let Some(mailing) = self.outbox_mailing(account, id) else { return Ok(()) };
        self.tidied(account, &mailing).map(drop)
    }

    fn tidied(&self, account: &str, mailing: &Mailing) -> Result<usize> {
        let out: Vec<u64> = self.of_mailing(account, mailing.id).iter().filter(|item| !mailing.lists(item)).map(|item| item.id).collect();
        if !out.is_empty() {
            self.take_out_many(account, &out)?;
        }
        Ok(out.len())
    }

    /// The merge `id` stopped at the user's word: written down, so that none goes from then on,
    /// and what isn't being sent just now taken out. Those its server has are asked back from it
    /// ([`Left::AskedBack`]). How many were taken out, and how many are asked back.
    pub fn outbox_mailing_stop(&self, account: &str, id: u64) -> Result<(usize, usize)> {
        let _turn = self.outbox_turn();
        let Some(mut mailing) = self.outbox_mailing(account, id).filter(|m| m.ready && !m.stopped) else { return Ok((0, 0)) };
        mailing.stopped = true;
        mailing.left.values_mut().filter(|left| **left == Left::Held).for_each(|left| *left = Left::AskedBack);
        self.write_json(&self.mailing_path(account, id), &mailing)?;
        let out = self.tidied(account, &mailing).unwrap_or_else(|e| {
            // Out of the list all the same: cleared as Quatrelle starts again.
            log::warn!("{account}: the messages of a mail merge stopped left files: {e}");
            0
        });
        Ok((out, mailing.count(Left::AskedBack)))
    }

    /// The merge's message `id` is about to be handed to the server: its bookkeeping says so
    /// ([`GOING`]), for whatever stops before the server's answer is written down. `false`, and
    /// nothing written: it left the Outbox or its merge was stopped meanwhile, it's marked already
    /// (another program is sending it, it may have gone, or was refused), or nothing is written
    /// down of its merge any more.
    pub fn outbox_mailing_go(&self, account: &str, id: u64) -> Result<bool> {
        let _turn = self.outbox_turn();
        let Some(mut item) = self.outbox_item(account, id) else { return Ok(false) };
        let marked = may_have_gone(&item) || item.error.as_deref().is_some_and(|e| e.starts_with("refused:"));
        if marked || item.batch.as_ref().is_none_or(|b| self.outbox_mailing(account, b.id).is_none()) {
            return Ok(false);
        }
        item.error = Some(GOING.to_string());
        self.write_json(&self.outbox_dir(account).join(format!("{id}.json")), &item)?;
        Ok(true)
    }

    /// The message `id` left the Outbox, sent or in its server's hands: a merge's is written down
    /// as such first, and it's taken out. An error when it may still be listed.
    pub fn outbox_left(&self, account: &str, id: u64, left: Left) -> Result<()> {
        let _turn = self.outbox_turn();
        if let Some(batch) = self.kept_item(account, id).and_then(|item| item.batch) {
            self.note_left(account, batch.id, &[(id, Some(left))])?;
        }
        self.take_out(account, id)
    }

    /// Some messages of the merge `mailing` are `left` (none: taken out, or in the Outbox again).
    pub(super) fn note_left(&self, account: &str, mailing: u64, those: &[(u64, Option<Left>)]) -> Result<()> {
        let Some(mut m) = self.outbox_mailing(account, mailing) else { return Ok(()) };
        for (id, left) in those {
            match left {
                Some(left) => m.left.insert(*id, *left),
                None => m.left.remove(id),
            };
        }
        self.write_json(&self.mailing_path(account, mailing), &m)
    }

    /// What became of messages their server had, a merge's or not. Whether any was.
    pub fn outbox_mailing_note(&self, account: &str, those: &[(u64, Option<Left>)]) -> Result<bool> {
        let _turn = self.outbox_turn();
        let mut any = false;
        for mailing in self.outbox_mailings(account) {
            let its: Vec<(u64, Option<Left>)> = those.iter().filter(|(id, _)| mailing.messages.contains(id)).copied().collect();
            if !its.is_empty() {
                any = true;
                self.note_left(account, mailing.id, &its)?;
            }
        }
        Ok(any)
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
