// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation's messages looked for in the other folders of its account, away from the
//! window's thread: by the Message-IDs they name, through an index of the folders' lists kept
//! in memory ([`ThreadIds`]), then in the pages of the lists those messages are in alone. What's
//! found that way is only a candidate: the conversations are worked out over them and the
//! list's own messages by the rules the list's are ([`threads`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use quatrelle_model::thread::{base_subject, norm_id};
use quatrelle_store::{ThreadIds, message_ids, subject_id};

use super::*;

/// The most messages of other folders a conversation takes (the newest of each folder): a
/// stranger can send thousands naming one id.
pub(crate) const ELSEWHERE_MAX: usize = 200;

/// The most pages of lists read for them.
const PAGES_MAX: usize = 64;

/// How many times what's found is looked further from (what a message found names, in turn).
const ROUNDS: usize = 8;

/// A conversation to look for.
#[derive(Clone)]
pub(super) struct Ask {
    /// Its number: an older one's answer is let go.
    pub(super) id: u64,
    pub(super) account: String,
    /// The folders to look in, those whose copy of a message counts first.
    pub(super) folders: Vec<String>,
    /// Its messages in the list.
    pub(super) seeds: Vec<Arc<Summary>>,
    /// The accounts there are: what's kept of others goes.
    pub(super) accounts: Vec<String>,
    /// What was told of it already.
    pub(super) told: Told,
}

/// How much of a conversation was told ahead of the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Told {
    #[default]
    Nothing,
    /// What the first go found: the first folder is a big one, its newest mail read.
    Begun,
    /// The first folder's messages (Sent Items': the user's answers).
    First,
}

/// What a look found so far.
pub(super) struct Answer {
    pub(super) id: u64,
    /// `None`: nothing to tell yet.
    pub(super) found: Option<Vec<Summary>>,
    /// Folders are left to read: to be asked again.
    pub(super) more: Option<Ask>,
}

/// The folders' lists by Message-ID, by account and folder, and what making them and looking
/// through them read (for the tests of what a conversation costs).
#[derive(Default)]
pub(crate) struct Ids {
    folders: HashMap<(String, String), ThreadIds>,
    /// Pages read to index them.
    pub(crate) indexed: u64,
    /// Pages read for the messages found.
    pub(crate) opened: u64,
}

impl Ids {
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.folders.values().map(ThreadIds::bytes).sum()
    }
}

/// Work for the window's lane: the messages of a conversation in the other folders
/// ([`Session::take_elsewhere_work`]).
pub struct ElsewhereWork {
    pub(super) store: Store,
    pub(super) ask: Ask,
    pub(super) latest: Arc<AtomicU64>,
    pub(super) ids: Arc<Mutex<Ids>>,
    pub(super) answer: Arc<Mutex<Option<Answer>>>,
    /// How many pages may be indexed in this run.
    pub(super) pages: usize,
}

impl ElsewhereWork {
    pub fn run(self) {
        let answer = {
            let mut ids = self.ids.lock().unwrap_or_else(PoisonError::into_inner);
            self.look(&mut ids)
        };
        *self.answer.lock().unwrap_or_else(PoisonError::into_inner) = Some(answer);
    }

    fn look(&self, ids: &mut Ids) -> Answer {
        let ask = &self.ask;
        ids.folders.retain(|(a, f), _| if *a == ask.account { ask.folders.contains(f) || !self.is_gone(f) } else { ask.accounts.contains(a) });
        let mut left = self.pages;
        let (mut whole, mut first) = (0usize, false);
        for f in &ask.folders {
            // Another message was opened since, or nobody waits any more: what's indexed is kept.
            if self.latest.load(Ordering::Relaxed) != ask.id || Arc::strong_count(&self.answer) == 1 {
                return Answer { id: ask.id, found: None, more: None };
            }
            let k = (ask.account.clone(), f.clone());
            // Sent Items first: the user's answers are told before another folder is read (those
            // read already are looked in too).
            if first && ask.told != Told::First {
                left = 0;
            }
            let before = left;
            let mut read = true;
            match self.store.thread_ids(&ask.account, f, ids.folders.remove(&k).unwrap_or_default(), &mut left) {
                Ok((now, done)) => {
                    ids.folders.insert(k, now);
                    read = done;
                }
                // Passed over: its messages aren't shown, the others' are.
                Err(e) => {
                    log::warn!("a folder's list couldn't be read for a conversation: {e}");
                }
            }
            ids.indexed = ids.indexed.saturating_add(u64::try_from(before.saturating_sub(left)).unwrap_or(0));
            if !read {
                break;
            }
            whole = whole.saturating_add(1);
            first = true;
        }
        if whole >= ask.folders.len() {
            return Answer { id: ask.id, found: Some(gather(&self.store, ids, ask)), more: None };
        }
        let told = if first { Told::First } else { Told::Begun };
        let found = (told != ask.told && ask.told != Told::First).then(|| gather(&self.store, ids, ask));
        Answer { id: ask.id, found, more: Some(Ask { told, ..ask.clone() }) }
    }

    /// Whether a folder isn't the account's any more (the one open isn't looked in, and is).
    fn is_gone(&self, folder: &str) -> bool {
        self.store.load_folders(&self.ask.account).is_ok_and(|l| !l.iter().any(|f| f.path == folder))
    }
}

/// The numbers a message is found by, and finds others by.
fn numbers(m: &Summary) -> Vec<u32> {
    message_ids(&m.message_id, &m.in_reply_to, &m.references)
}

/// The messages of the folders asked that are in the conversation of the list's.
fn gather(store: &Store, ids: &mut Ids, ask: &Ask) -> Vec<Summary> {
    let mut asked: HashSet<u32> = HashSet::new();
    let mut next: Vec<u32> = ask.seeds.iter().flat_map(|m| numbers(m)).filter(|id| asked.insert(*id)).collect();
    // Replies that lost their references, by the subject: none from before the conversation.
    let subjects: Vec<u32> = ask.seeds.iter().filter_map(|m| subject_id(&base_subject(&m.subject))).filter(|id| asked.insert(*id)).collect();
    let begun = ask.seeds.iter().map(|m| m.received_at()).min().unwrap_or(0);
    next.extend(&subjects);
    let mut seen: HashSet<(usize, u32)> = HashSet::new();
    let mut found: Vec<Summary> = Vec::new();
    let mut pages = 0usize;
    for _ in 0..ROUNDS {
        if next.is_empty() || found.len() >= ELSEWHERE_MAX {
            break;
        }
        let mut come: Vec<Summary> = Vec::new();
        for (i, f) in ask.folders.iter().enumerate() {
            let Some(list) = ids.folders.get(&(ask.account.clone(), f.clone())) else { continue };
            let mut uids: Vec<u32> = Vec::new();
            next.iter().for_each(|id| list.find(*id, &mut uids));
            uids.sort_unstable_by(|a, b| b.cmp(a));
            uids.dedup();
            uids.retain(|uid| !seen.contains(&(i, *uid)));
            uids.truncate(ELSEWHERE_MAX.saturating_sub(found.len()).saturating_sub(come.len()));
            seen.extend(uids.iter().map(|uid| (i, *uid)));
            let mut wanted: HashSet<u32> = uids.iter().copied().collect();
            for uid in uids {
                if !wanted.contains(&uid) || pages >= PAGES_MAX {
                    continue;
                }
                pages += 1;
                let page = store.load_page_of(&ask.account, f, uid).unwrap_or_else(|e| {
                    log::warn!("a page of a folder's list couldn't be read for a conversation: {e}");
                    Vec::new()
                });
                come.extend(page.into_iter().filter(|m| wanted.remove(&m.key.uid)).filter(|m| !m.flags.deleted));
                wanted.remove(&uid);
            }
        }
        // Named by nothing but its subject: only one come after the conversation began.
        come.retain(|m| m.received_at() >= begun || numbers(m).iter().any(|id| asked.contains(id)));
        next = come.iter().flat_map(numbers).filter(|id| asked.insert(*id)).collect();
        found.extend(come);
    }
    ids.opened = ids.opened.saturating_add(u64::try_from(pages).unwrap_or(0));
    in_conversation(&ask.seeds, found)
}

/// Those of `found` in a conversation with one of `seeds`, by the rules the list's conversations
/// are worked out by; the same mail in two folders (Gmail's All Mail) once, the list's own
/// first, then the first folder's.
fn in_conversation(seeds: &[Arc<Summary>], found: Vec<Summary>) -> Vec<Summary> {
    let mut have: HashSet<String> = seeds.iter().map(|m| norm_id(&m.message_id)).collect();
    let found: Vec<Arc<Summary>> = found
        .into_iter()
        .filter(|m| {
            let id = norm_id(&m.message_id);
            id.is_empty() || have.insert(id)
        })
        .map(Arc::new)
        .collect();
    let all: Vec<Arc<Summary>> = seeds.iter().chain(&found).cloned().collect();
    let mut keep: Vec<usize> = threads(&all)
        .into_iter()
        .filter(|t| t.messages.iter().any(|&i| i < seeds.len()))
        .flat_map(|t| t.messages)
        .filter_map(|i| i.checked_sub(seeds.len()))
        .collect();
    keep.sort_unstable();
    keep.into_iter().filter_map(|i| found.get(i)).map(|m| Summary::clone(m)).collect()
}
