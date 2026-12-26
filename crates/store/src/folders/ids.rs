// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: which messages of a folder name which Message-IDs (their own, and those they reply
//! to), to find a conversation's messages in the other folders without reading their lists.
//!
//! What's kept is a number per id and the message naming it, a page of the list at a time, each
//! under the page's hash: mail come into a folder of 50,000 messages reads its last page again,
//! not the thirteen of them; a mark, kept beside the pages, none. An id's number is only where
//! to look: whoever looks compares the messages found themselves.

use quatrelle_model::thread::{base_subject, norm_id};

use super::*;

/// The most ids of a message's `References` kept: the first (the conversation's own, which all
/// of it names) and the last ones (what it answers). A stranger's message can name thousands,
/// and a long chain's messages dozens each: so a message takes 80 bytes at most, and 550,000 of
/// them less than 50 MB whatever they name.
const REFERENCES_MAX: usize = 8;

/// A folder's list by the Message-IDs its messages name ([`Store::thread_ids`]).
#[derive(Clone, Debug, Default)]
pub struct ThreadIds {
    /// The list's stamp when it was read ([`Store::list_stamp`]); 0 while pages are left to read.
    stamp: u64,
    parts: Vec<Part>,
}

/// One page's ids, in order, each with the message naming it.
#[derive(Clone, Debug, Default)]
struct Part {
    hash: u64,
    ids: Box<[u32]>,
    uids: Box<[u32]>,
}

impl Part {
    fn of(hash: u64, rows: &[IdRow]) -> Part {
        let mut all: Vec<(u32, u32)> = Vec::with_capacity(rows.len().saturating_mul(2));
        for r in rows {
            let ids = message_ids(&r.message_id, &r.in_reply_to, &r.references);
            // One that names nothing but reads as a reply (Microsoft 365 lists mail without its
            // references until it's downloaded): found by its subject, as `threads` groups it.
            if r.in_reply_to.is_empty() && r.references.is_empty() {
                let base = base_subject(&r.subject);
                if base.len() != r.subject.trim().len() {
                    all.extend(subject_id(&base).map(|id| (id, r.key.uid)));
                }
            }
            all.extend(ids.into_iter().map(|id| (id, r.key.uid)));
        }
        all.sort_unstable();
        all.dedup();
        Part { hash, ids: all.iter().map(|(id, _)| *id).collect(), uids: all.iter().map(|(_, uid)| *uid).collect() }
    }
}

impl ThreadIds {
    /// What it takes in memory, about.
    pub fn bytes(&self) -> usize {
        self.parts.iter().map(|p| size_of::<Part>() + size_of_val(&*p.ids) + size_of_val(&*p.uids)).sum()
    }

    /// Add to `out` the messages (by number) naming `id`.
    pub fn find(&self, id: u32, out: &mut Vec<u32>) {
        for p in &self.parts {
            let from = p.ids.partition_point(|x| *x < id);
            let named = p.ids.iter().zip(p.uids.iter()).skip(from).take_while(|(x, _)| **x == id);
            out.extend(named.map(|(_, uid)| *uid));
        }
    }
}

/// The number a bare Message-ID is found by: 32 bits, half the memory of 64. Two ids of a big
/// mailbox may share one: that costs a look at a page, whoever looks comparing the ids.
pub(super) fn id_number(id: &str) -> u32 {
    let h = page_hash(id.as_bytes());
    ((h >> 32) ^ (h & 0xffff_ffff)) as u32
}

/// The numbers of the Message-IDs a message names: its own, the one it answers, and its
/// references (of a long chain, the first and the last ones).
pub fn message_ids(message_id: &str, in_reply_to: &str, references: &[String]) -> Vec<u32> {
    let last = references.len().saturating_sub(REFERENCES_MAX - 1).max(1);
    let references = references.first().into_iter().chain(references.iter().skip(last)).map(String::as_str);
    let mut out: Vec<u32> =
        [message_id, in_reply_to].into_iter().chain(references).map(norm_id).filter(|id| !id.is_empty()).map(|id| id_number(&id)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The number the replies that lost their references are found by, from their subject without
/// its prefixes; `None` for none. (A space is in no bare id: never an id's number by design.)
pub fn subject_id(base: &str) -> Option<u32> {
    let base = base.trim();
    (!base.is_empty()).then(|| id_number(&format!("subject {}", base.to_lowercase())))
}

/// What's read of each message: nothing else of the list is made.
#[derive(Default, Deserialize)]
#[serde(default)]
struct IdRow {
    key: IdKey,
    message_id: String,
    in_reply_to: String,
    references: Vec<String>,
    subject: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct IdKey {
    uid: u32,
}

/// A list's head, read for its ids.
#[derive(Default, Deserialize)]
#[serde(default)]
struct IdHead {
    messages: Vec<IdRow>,
    pages: Vec<u64>,
}

/// The lists written since the store opened: a number each, never one given before.
#[derive(Debug, Default)]
pub(crate) struct Stamps {
    last: u64,
    lists: HashMap<(String, String), u64>,
    /// Accounts removed: every list of theirs counts as written then.
    accounts: HashMap<String, u64>,
}

impl Store {
    /// A number that changes whenever a folder's list is written here, from the moment the store
    /// opened, without reading anything (a mark kept beside a big folder's pages isn't one:
    /// [`Store::folder_version`]). Never 0.
    pub fn list_stamp(&self, account: &str, folder: &str) -> u64 {
        let s = self.stamps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let list = s.lists.get(&(account.to_string(), folder.to_string())).copied().unwrap_or(0);
        list.max(s.accounts.get(account).copied().unwrap_or(0)).saturating_add(1)
    }

    /// A folder's list was written (once it was, never before).
    pub(crate) fn list_written(&self, account: &str, folder: &str) {
        let mut s = self.stamps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        s.last = s.last.saturating_add(1);
        let now = s.last;
        s.lists.insert((account.to_string(), folder.to_string()), now);
    }

    /// An account's lists went with it.
    pub(crate) fn lists_removed(&self, account: &str) {
        let mut s = self.stamps.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        s.last = s.last.saturating_add(1);
        let now = s.last;
        s.lists.retain(|(a, _), _| a != account);
        s.accounts.insert(account.to_string(), now);
    }

    /// A folder's list by the Message-IDs its messages name, from what was made of it before
    /// (`had`): nothing is read when it wasn't written since, else only its pages that changed.
    /// `pages`: how many may be read (a small list is one), those read taken from it; at 0 the
    /// rest waits for another call, given what this one made. Whether it's whole.
    pub fn thread_ids(&self, account: &str, folder: &str, had: ThreadIds, pages: &mut usize) -> Result<(ThreadIds, bool)> {
        // Taken before reading: a list written meanwhile is looked at again.
        let stamp = self.list_stamp(account, folder);
        if had.stamp == stamp {
            return Ok((had, true));
        }
        if *pages == 0 {
            return Ok((ThreadIds { stamp: 0, ..had }, false));
        }
        let dir = self.folder_dir(account, folder);
        let head: IdHead = self.read_json(&dir.join("state.json"))?;
        if head.pages.is_empty() {
            *pages = pages.saturating_sub(1);
            return Ok((ThreadIds { stamp, parts: vec![Part::of(0, &head.messages)] }, true));
        }
        let mut before: HashMap<u64, Part> = had.parts.into_iter().map(|p| (p.hash, p)).collect();
        let (mut parts, mut whole) = (Vec::with_capacity(head.pages.len()), true);
        // The last pages first: the newest mail.
        for (i, &hash) in head.pages.iter().enumerate().rev() {
            if let Some(p) = before.remove(&hash) {
                parts.push(p);
            } else if *pages == 0 {
                whole = false;
            } else {
                *pages -= 1;
                let rows: Vec<IdRow> = self.read_json(&dir.join(format!("state-{i}.json")))?;
                parts.push(Part::of(hash, &rows));
            }
        }
        Ok((ThreadIds { stamp: if whole { stamp } else { 0 }, parts }, whole))
    }
}
