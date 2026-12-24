// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: mail copied to a folder of the account ([`Op::Copy`]), a step at a time.
//! Before each step, how the folder stands is written with the change in the journal
//! ([`CopyAhead`]): the UID it gives next (IMAP), or the copies of the step's messages it holds
//! already. The answer lost on the way, the step's messages are looked for there when the change
//! is replayed: those that arrived are done, the others are copied again, and one that can't be
//! looked for (no Message-ID) is said, never copied twice.

use std::collections::BTreeMap;

use quatrelle_model::CopyAhead;
use quatrelle_model::job::transfer::{TRANSFER_BEFORE_MAX, TRANSFER_STEP_MESSAGES, TRANSFER_UNCONFIRMED};

use super::transfer::searched;
use super::*;

/// The most messages of one folder an IMAP server is asked to copy by one command.
const IMAP_STEP: usize = 500;

/// What a message of a step whose answer was lost became.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Landed {
    Yes,
    No,
    Unknown,
}

/// The Message-IDs of messages as their folders' lists have them, each folder read once.
#[derive(Default)]
pub(super) struct Ids(BTreeMap<String, BTreeMap<u32, String>>);

impl Ids {
    /// One a server can be asked for, else empty.
    pub(super) fn of(&mut self, store: &Store, key: &MessageKey, wanted: &[MessageKey]) -> String {
        let known = self.0.entry(key.folder.clone()).or_insert_with(|| {
            let uids: BTreeSet<u32> = wanted.iter().filter(|k| k.folder == key.folder).map(|k| k.uid).collect();
            let list = store.load_folder(&key.account, &key.folder).map(|f| f.messages).unwrap_or_default();
            let mine = list.into_iter().filter(|m| uids.contains(&m.key.uid));
            mine.filter_map(|m| Some((m.key.uid, searched(&m.message_id)?.to_string()))).collect()
        });
        known.get(&key.uid).cloned().unwrap_or_default()
    }
}

impl Worker {
    /// Make the change `stored` (an [`Op::Copy`] as the journal has it): what's left of it is
    /// written back as it goes, and `stored` follows.
    pub(super) fn copy_mail(&mut self, stored: &mut Op) -> Result<()> {
        let mut ids = Ids::default();
        let mut unsure = false;
        loop {
            let Op::Copy { keys, to, ahead } = &*stored else { return Ok(()) };
            let (keys, to, ahead) = (self.now_named(keys), to.clone(), ahead.clone());
            if keys.is_empty() {
                return if unsure { Err(NetError::No(TRANSFER_UNCONFIRMED.into())) } else { Ok(()) };
            }
            if let Some(a) = ahead {
                let landed = self.landed(&to, &a, keys.len())?;
                unsure |= landed.contains(&Landed::Unknown);
                let left = keys.into_iter().enumerate().filter(|(i, _)| landed.get(*i).is_none_or(|l| *l == Landed::No)).map(|(_, k)| k);
                self.left_to_copy(stored, Op::Copy { keys: left.collect(), to, ahead: None })?;
                continue;
            }
            let step = self.copy_step(&keys);
            let going = keys.get(..step).unwrap_or(&keys).to_vec();
            let named: Vec<String> = going.iter().map(|k| ids.of(&self.store, k, &keys)).collect();
            let ahead = self.before_copy(&to, named)?;
            self.left_to_copy(stored, Op::Copy { keys: keys.clone(), to: to.clone(), ahead: Some(ahead) })?;
            let (done, r) = self.copy_now(&going, &to);
            let lost = |e: &NetError| e.is_fatal() || matches!(e, NetError::Unconfirmed(_));
            if let Err(e) = &r
                && lost(e)
                && !done.contains(&true)
            {
                // Looked for once the account is back.
                return Err(NetError::Closed(e.to_string()));
            }
            // The last step: the change is done, and goes from the journal.
            if r.is_ok() && going.len() == keys.len() && !unsure {
                return Ok(());
            }
            let left = keys.into_iter().enumerate().filter(|(i, _)| !done.get(*i).copied().unwrap_or(false)).map(|(_, k)| k);
            self.left_to_copy(stored, Op::Copy { keys: left.collect(), to, ahead: None })?;
            r?;
        }
    }

    /// Messages as they're named now: one the server replaced by a copy (issue #392) is the copy.
    fn now_named(&self, keys: &[MessageKey]) -> Vec<MessageKey> {
        let named = |k: &MessageKey| self.replaced.iter().fold(k.clone(), |k, (from, to)| if k == *from { to.clone() } else { k });
        keys.iter().map(named).collect()
    }

    /// What's left of the change, written in its place before anything else is done.
    fn left_to_copy(&mut self, stored: &mut Op, left: Op) -> Result<()> {
        // For later: not the server's refusal, the disk's.
        let written = self.store.replace_op(&self.acc.id, stored, &left);
        if !written.map_err(|e| NetError::Later(e.to_string()))? {
            return Err(NetError::Later("the copy to make is no longer noted on this computer".into()));
        }
        *stored = left;
        Ok(())
    }

    /// How many of `keys`, from the first, go in one step: on IMAP those of one folder (one
    /// command copies them all or none), on Graph one at a time.
    fn copy_step(&self, keys: &[MessageKey]) -> usize {
        match self.conn {
            Some(Conn::Imap(_)) => {
                let first = keys.first().map(|k| k.folder.as_str());
                keys.iter().take(IMAP_STEP).take_while(|k| Some(k.folder.as_str()) == first).count().max(1)
            }
            Some(Conn::Graph(_)) => 1,
            _ => TRANSFER_STEP_MESSAGES.min(keys.len()),
        }
    }

    /// How the folder `to` stands before messages with these Message-IDs (empty: none) are copied
    /// into it.
    fn before_copy(&mut self, to: &str, mut ids: Vec<String>) -> Result<CopyAhead> {
        if let Some(Conn::Imap(c)) = self.conn.as_mut()
            && let Some((_, next, _)) = c.status_next(to)?.filter(|(_, next, _)| *next > 0)
        {
            return Ok(CopyAhead { uid_next: Some(next), ids, before: Vec::new() });
        }
        let mut before: Vec<String> = Vec::new();
        let mut looked: BTreeSet<String> = BTreeSet::new();
        for i in 0..ids.len() {
            let Some(mid) = ids.get(i).filter(|m| !m.is_empty()).cloned() else { continue };
            if !looked.insert(mid.clone()) {
                continue;
            }
            let there = self.copies_now(to, &mid)?;
            if before.len().saturating_add(there.len()) < TRANSFER_BEFORE_MAX {
                before.extend(there.into_iter().map(|(id, _)| id));
            } else {
                // More than can be noted: a new one couldn't be told from them.
                ids.iter_mut().filter(|m| **m == mid).for_each(String::clear);
            }
        }
        Ok(CopyAhead { uid_next: None, ids, before })
    }

    /// Of the step noted `ahead`, what became of each message, `count` at most.
    fn landed(&mut self, to: &str, ahead: &CopyAhead, count: usize) -> Result<Vec<Landed>> {
        let ids: Vec<&String> = ahead.ids.iter().take(count).collect();
        if let (Some(next), Some(Conn::Imap(c))) = (ahead.uid_next, self.conn.as_mut())
            && c.status_next(to)?.is_some_and(|(_, now, _)| now == next)
        {
            return Ok(vec![Landed::No; ids.len()]);
        }
        // How many of each arrived: two messages may have one Message-ID.
        let mut arrived: BTreeMap<&str, usize> = BTreeMap::new();
        let mut out = Vec::with_capacity(ids.len());
        for mid in ids {
            if mid.is_empty() {
                out.push(Landed::Unknown);
                continue;
            }
            if !arrived.contains_key(mid.as_str()) {
                let after = |id: &str| ahead.uid_next.is_none_or(|next| id.parse::<u32>().is_ok_and(|u| u >= next));
                let now = self.copies_now(to, mid)?;
                arrived.insert(mid, now.iter().filter(|(id, _)| after(id) && !ahead.before.contains(id)).count());
            }
            let here = arrived.entry(mid).or_default();
            out.push(if *here > 0 { Landed::Yes } else { Landed::No });
            *here = here.saturating_sub(1);
        }
        Ok(out)
    }

    /// One step asked of the server, once: which messages were seen to, and why the others weren't.
    fn copy_now(&mut self, keys: &[MessageKey], to: &str) -> (Vec<bool>, Result<()>) {
        let whole = |r: Result<()>| (vec![r.is_ok(); keys.len()], r);
        match self.conn.as_mut() {
            Some(Conn::Imap(c)) => {
                let (Some(folder), uids) = (keys.first().map(|k| &k.folder), keys.iter().map(|k| k.uid).collect::<Vec<_>>()) else {
                    return whole(Ok(()));
                };
                whole(c.select(folder, true).and_then(|info| {
                    // Numbered anew, the numbers name other messages.
                    if keys.iter().any(|k| k.validity != info.validity) {
                        return Err(NetError::No("a message is no longer on the server".into()));
                    }
                    c.uid_copy(&crate::imap::uid_set(&uids), to).map(drop)
                }))
            }
            Some(Conn::Jmap(c)) => jmap::copy_messages(c, &self.jstate, keys, to),
            Some(Conn::Graph(c)) => whole(keys.iter().try_for_each(|k| crate::graph::copy_message(c, &self.jstate, k, to))),
            Some(Conn::Ews(c)) => match crate::ews::find_lost(c, &mut self.jstate, &self.store, keys) {
                Ok(()) => crate::ews::copy_messages(c, &self.jstate, keys, to),
                Err(e) => whole(Err(e)),
            },
            Some(Conn::Pop) | None => whole(Err(NetError::Closed("not connected".into()))),
        }
    }
}
