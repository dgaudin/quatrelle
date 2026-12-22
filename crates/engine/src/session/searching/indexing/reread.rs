// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: mail indexed by an earlier version, whose text is read otherwise now
//! ([`mime::INDEX_RULE`]), read again a message at a time behind the search. The kept indexes stay
//! in use meanwhile: a search finds all it found before, at once, and more as they are gone
//! through. Read again before answering, a mailbox of 550,000 messages is searched in part for 7
//! minutes of frames at best, its sources in the disk's cache (some 27 GB of them); behind the
//! search it's 31 minutes, 2 of them a processor's, with nothing missing meanwhile
//! (`bench/search.rs`, `reading_again`).
//!
//! It's done on the window's search lane ([`RereadWork`]), once a search has read its folders, and
//! gives way to it: a message, then a rest. What each message's text was read by is kept with its
//! folder's index, so it goes on where it was at the next run, and ends. Where the window has no
//! lane (the browser keeps no index; the command line), nothing is read again.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use quatrelle_store::Store;

use super::*;

/// The rest after each message read again: reading one is under a millisecond, so this takes the
/// lane, and the disk, a part of their time.
const REST: Duration = Duration::from_millis(3);
/// The texts read again held before they're added to their folder's index, written whole: at most
/// so many bytes, so that a folder of 150,000 messages is written some ten times, not hundreds.
const HELD_BYTES: usize = 64 << 20;
/// Messages whose new words wait for the window's index, at most: past them, the lane waits for
/// the window to have taken them.
const WAITING: usize = 2_000;
/// Messages whose new words join the index a frame, when no search is on screen to do it.
const A_FRAME: usize = 4;

/// What the session and the lane's work share.
#[derive(Default)]
struct Shared {
    folders: VecDeque<(String, String)>,
    /// The words read that the kept index hadn't, by message: the window's hasn't either.
    gained: Vec<(MessageKey, String)>,
    /// The work is out.
    out: bool,
    /// The search wants the lane: the work ends with the message it's at.
    give_way: bool,
}

/// The folders of a search's index with texts to read again, and the words that came of it.
#[derive(Default)]
pub(crate) struct Reread {
    shared: Arc<Mutex<Shared>>,
    /// By their number in the index, to join it.
    waiting: VecDeque<(u32, String)>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Reread {
    /// A folder's kept index taken back: noted when it has texts to read again.
    pub(super) fn note(&self, kept: &FolderIndex, account: &str, folder: &str) {
        if kept.read_before(mime::INDEX_RULE).next().is_some() {
            lock(&self.shared).folders.push_back((account.to_string(), folder.to_string()));
        }
    }

    /// Words wait to join the index.
    pub(super) fn has_words(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// The search has work of its own for the lane.
    pub(super) fn give_way(&self) {
        lock(&self.shared).give_way = true;
    }
}

impl SearchIndex {
    /// The new words of one message read again join the index, and the answer looks at it again.
    /// Whether there was one.
    pub(super) fn add_reread(&mut self) -> bool {
        let Some((d, words)) = self.reread.waiting.pop_front() else { return false };
        self.index.add(d, &words);
        if let Some(a) = self.answer.as_mut() {
            a.again.insert(d);
        }
        true
    }

    /// The words the lane gained, under their messages' numbers here.
    fn take_reread(&mut self) {
        let gained = std::mem::take(&mut lock(&self.reread.shared).gained);
        let mut by_folder: HashMap<(String, String), HashMap<(u32, u32), String>> = HashMap::new();
        for (k, words) in gained {
            by_folder.entry((k.account, k.folder)).or_default().insert((k.validity, k.uid), words);
        }
        for (folder, mut words) in by_folder {
            for d in self.ranges.get(&folder).into_iter().flatten().flat_map(|r| r.clone()) {
                if words.is_empty() {
                    break;
                }
                if let Some(w) = self.keys.get(d as usize).and_then(|k| words.remove(&(k.validity, k.uid))) {
                    self.reread.waiting.push_back((d, w));
                }
            }
        }
    }
}

/// Work for the window's search lane: the folders noted, gone through one after the other until
/// none is left, the search wants the lane, or its index is gone.
pub struct RereadWork {
    store: Store,
    shared: Arc<Mutex<Shared>>,
}

impl RereadWork {
    pub fn run(self) {
        while let Some((account, folder)) = self.next() {
            if !self.read_again(&account, &folder) {
                lock(&self.shared).folders.push_front((account, folder));
                break;
            }
        }
        lock(&self.shared).out = false;
    }

    fn next(&self) -> Option<(String, String)> {
        if self.wanted() { lock(&self.shared).folders.pop_front() } else { None }
    }

    fn wanted(&self) -> bool {
        let s = lock(&self.shared);
        Arc::strong_count(&self.shared) > 1 && !s.give_way && s.gained.len() < WAITING
    }

    fn kept(&self, account: &str, folder: &str) -> Option<FolderIndex> {
        FolderIndex::from_bytes(account, folder, &self.store.load_search_index(account, folder)?)
    }

    /// The folder's messages read by a rule before read again, the newest first as they were
    /// listed. Whether it was gone through to its end. One whose source can't be read now (let go
    /// of, its data file being compacted) stays as it is.
    fn read_again(&self, account: &str, folder: &str) -> bool {
        // Not held while its messages are read: a big folder's is as big as the window's own.
        let Some(todo) = self.kept(account, folder).map(|k| {
            let old = k.read_before(mime::INDEX_RULE).filter_map(|i| k.keys.get(i));
            old.map(|m| (m.validity, m.uid)).collect::<Vec<_>>()
        }) else {
            return true;
        };
        let (mut read, mut held, mut whole) = (HashMap::new(), 0usize, true);
        for (validity, uid) in todo {
            if !self.wanted() {
                whole = false;
                break;
            }
            let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity, uid };
            if let Some(raw) = self.store.read_body(&key) {
                // One that breaks the reader has no words more, and isn't read at each start.
                let words = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| BodyWords::of(&raw))).ok();
                held = held.saturating_add(words.as_ref().map_or(0, |w| w.len()));
                read.insert((validity, uid), words);
            }
            if held >= HELD_BYTES {
                self.keep(account, folder, std::mem::take(&mut read));
                held = 0;
            }
            std::thread::sleep(REST);
        }
        self.keep(account, folder, read);
        whole
    }

    /// The texts read added to the folder's kept index as it is now, and what they add told.
    fn keep(&self, account: &str, folder: &str, read: HashMap<(u32, u32), Option<BodyWords>>) {
        if read.is_empty() {
            return;
        }
        let Some(mut kept) = self.kept(account, folder) else { return };
        let old: Vec<usize> = kept.read_before(mime::INDEX_RULE).collect();
        let (mut gained, mut n) = (Vec::new(), 0);
        for i in old {
            let Some(key) = kept.keys.get(i).filter(|k| read.contains_key(&(k.validity, k.uid))).cloned() else { continue };
            let text = read.get(&(key.validity, key.uid)).and_then(Option::as_ref);
            let new = text.map(|t| kept.index.add_new(u32::try_from(i).unwrap_or(u32::MAX), t)).unwrap_or_default();
            kept.has_text(i, mime::INDEX_RULE);
            n += 1;
            if !new.is_empty() {
                gained.push((key, new));
            }
        }
        kept::keep_folder(&self.store, account, folder, &kept);
        log::info!("search index of {account}/{folder}: {n} messages read again, {} with words more", gained.len());
        lock(&self.shared).gained.extend(gained);
    }
}

impl Session {
    /// The work reading again what an earlier version indexed otherwise, when there's some and the
    /// search has done with the lane: the window sends it there after the search's own
    /// ([`Session::take_index_work`]). Never to be done on the window's thread: it rests between
    /// two messages. The words that came of it so far join the index.
    pub fn take_reread_work(&mut self) -> Option<RereadWork> {
        if !self.search_pace.lane || self.compacting_in_place().is_some() {
            return None;
        }
        let store = self.store.clone()?;
        let ix = self.index.as_mut().filter(|ix| ix.done)?;
        ix.take_reread();
        if ix.reread.has_words() {
            if self.search.is_some() && ix.answer.is_some() {
                // The search on screen adds them, a slice a frame, and shows what they find.
                self.search_pending = true;
            } else {
                for _ in 0..A_FRAME {
                    ix.add_reread();
                }
            }
        }
        let room = ix.reread.waiting.len() < WAITING / 2;
        let mut s = lock(&ix.reread.shared);
        if s.out || s.folders.is_empty() || !room {
            return None;
        }
        (s.out, s.give_way) = (true, false);
        Some(RereadWork { store, shared: ix.reread.shared.clone() })
    }
}
