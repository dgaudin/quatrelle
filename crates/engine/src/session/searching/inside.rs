// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: search inside the files attached (PDF, Word, Excel, PowerPoint, OpenDocument,
//! text, HTML, attached messages), as Outlook's search finds what they say.
//!
//! Their text is read while nobody is at the window ([`InsideWork`], `work.rs`), only for the
//! messages kept on this computer; a folder's words are kept beside its mail
//! ([`Store::save_files_index`]), apart from the search's own index, which an older version still
//! reads. A search looks a word up in both: here each folder's words stay as they were kept
//! ([`Inside`]), with where each of their messages is in the search's index.

use std::collections::VecDeque;
use std::ops::Range;

use quatrelle_model::search::{Clause, Excerpt, FileText, Term, file_excerpt, holds};
use quatrelle_store::Store;

use super::*;

#[cfg(test)]
mod tests;
mod work;
pub use work::InsideWork;
use work::{Passed, Shared, Task};

/// Seconds with nobody at the window before files are read.
pub const FILES_AFTER_IDLE: u64 = 60;
/// Seconds between two looks at which folders have files to read.
const LOOK_EVERY: i64 = 5;
/// Seconds before a folder whose messages weren't all here is gone through again.
const WAITING_AGAIN: i64 = 600;
/// Seconds one message may take, by the window's clock, before it's given up: the reader is
/// caught where it can't be told to stop.
const STUCK: i64 = 90;
/// Excerpts worked out a call.
const EXCERPTS_A_CALL: usize = 3;
/// Bytes of files' texts looked in a call, once passed.
const EXCERPTS_BYTES: usize = 1 << 20;
/// Bytes of a message read whole for its excerpt.
const SHORT: u32 = 256 << 10;
/// Bytes of files' texts kept in memory for the messages a search looks at.
const TEXTS_BYTES: usize = 32 << 20;

/// A folder's files' words, as a search looks in them.
pub(super) struct Inside {
    index: Index,
    /// Its messages' numbers in it, by validity and number.
    at: HashMap<(u32, u32), usize>,
    /// Where each message is in the search's index; none, it isn't (or isn't yet).
    docs: Vec<Option<u32>>,
    /// The first and last of them.
    span: Option<(u32, u32)>,
}

impl Inside {
    fn new(kept: FolderIndex) -> Inside {
        let at = kept.keys.iter().enumerate().map(|(i, k)| ((k.validity, k.uid), i)).collect();
        Inside { index: kept.index, docs: vec![None; kept.keys.len()], at, span: None }
    }

    /// Its documents (of the search's index) with a word that starts with `prefix`.
    fn holding(&self, prefix: &str, docs: &Range<u64>, out: &mut BTreeSet<u32>) {
        let Some((first, last)) = self.span else { return };
        if docs.start > u64::from(last) || docs.end <= u64::from(first) {
            return;
        }
        let here = self.index.lists(prefix).flatten().filter_map(|d| self.docs.get(*d as usize).copied().flatten());
        out.extend(here.filter(|d| docs.contains(&u64::from(*d))));
    }
}

/// What a folder's kept words are for the search, read from the disk.
pub(super) fn load(store: &Store, account: &str, folder: &str) -> Option<Inside> {
    let bytes = store.load_files_index(account, folder)?;
    FolderIndex::from_bytes(account, folder, &bytes).filter(|k| !k.keys.is_empty()).map(Inside::new)
}

impl SearchIndex {
    /// The words of the files of the messages indexed, for [`Index::candidates_in`].
    pub(super) fn beside(&self, word: &str, docs: &Range<u64>, out: &mut BTreeSet<u32>) {
        self.inside.values().for_each(|i| i.holding(word, docs, out));
    }

    /// A folder's messages took their places in the index, or more of them did: its files' words
    /// follow, and the answer looks at the folder again.
    pub(super) fn place_inside(&mut self, k: &(String, String)) {
        let Some(mut inside) = self.inside.remove(k) else { return };
        inside.docs.fill(None);
        for d in self.ranges.get(k).into_iter().flatten().flat_map(|r| r.clone()) {
            let local = self.keys.get(d as usize).and_then(|m| inside.at.get(&(m.validity, m.uid)));
            if let Some(place) = local.and_then(|i| inside.docs.get_mut(*i)) {
                *place = Some(d);
            }
        }
        let placed = || inside.docs.iter().flatten().copied();
        inside.span = placed().min().zip(placed().max());
        if inside.span.is_some()
            && let Some(a) = self.answer.as_mut()
        {
            a.dirty.insert(k.clone());
        }
        self.inside.insert(k.clone(), inside);
    }

    /// Whether a message's files were read.
    fn has_inside(&self, key: &MessageKey) -> bool {
        self.inside.get(&(key.account.clone(), key.folder.clone())).is_some_and(|i| i.at.contains_key(&(key.validity, key.uid)))
    }
}

/// The reading of the files, as the session follows it.
#[derive(Default)]
pub(crate) struct FilesReading {
    shared: Arc<Shared>,
    /// No thread could be started for it: nothing is read in this run.
    no_lane: bool,
    /// Folders gone through, and when.
    passed: HashMap<(String, String), (Passed, i64)>,
    /// Bytes what's kept of each folder takes, as far as it was measured.
    sizes: HashMap<(String, String), u64>,
    /// The options ask what it all takes.
    measure: bool,
    looked: i64,
    /// What the work out does.
    task: Option<Task>,
    /// The message seen being read, and since when.
    seen: Option<(MessageKey, u64, i64)>,
    /// The option is off and what was read was let go of, once in this run: it may have been
    /// turned off as the app closed.
    cleared: bool,
    /// Texts read for the search on screen, their size.
    texts: HashMap<MessageKey, Arc<Vec<FileText>>>,
    texts_bytes: usize,
    /// Where the files of the messages found answer the search (`None`: the message itself does),
    /// for the search named.
    excerpts: (String, HashMap<MessageKey, Option<Excerpt>>),
}

impl Session {
    /// Work reading the files attached, when nobody has been at the window for
    /// [`FILES_AFTER_IDLE`] seconds and there's some to read: the window sends it to a lane of
    /// its own. Someone back stops the work out. Never to be done on the window's thread.
    pub fn take_files_work(&mut self, idle_secs: u64) -> Option<InsideWork> {
        self.take_files_read();
        let busy = idle_secs < FILES_AFTER_IDLE || self.compacting_in_place().is_some();
        let on = self.prefs.search_in_files;
        if self.files.shared.is_out() {
            if self.files.task == Some(Task::Read) && (busy || !on) {
                self.files.shared.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            self.files.shared.set_searched(self.index.is_some());
            self.give_up_stuck();
            return None;
        }
        self.files.seen = None;
        // (Letting go of what was read, and measuring it, wait for nobody.)
        let task = if !on && !self.files.cleared {
            Task::Forget
        } else if self.files.measure {
            Task::Measure
        } else if on && !busy {
            Task::Read
        } else {
            return None;
        };
        if !self.files_lane() || self.compacting_in_place().is_some() {
            return None;
        }
        let now = self.clock.now;
        if task == Task::Read && now.saturating_sub(self.files.looked).abs() < LOOK_EVERY {
            return None;
        }
        self.files.looked = now;
        let store = self.store.clone().filter(|s| !s.only_reads())?;
        let folders: VecDeque<(String, String, u64)> = self
            .scope_folders(SearchScope::All)
            .into_iter()
            .filter(|k| task != Task::Read || self.files_due(&store, k))
            .map(|(a, f)| {
                let seen = store.removals(&a);
                (a, f, seen)
            })
            .collect();
        match task {
            Task::Forget => self.files.cleared = true,
            Task::Measure => self.files.measure = false,
            Task::Read => {}
        }
        if folders.is_empty() {
            return None;
        }
        self.files.task = Some(task);
        self.files.shared.begin(self.index.is_some());
        Some(InsideWork { store, shared: self.files.shared.clone(), task, folders })
    }

    /// Whether the window has a lane to read files on (not in the browser).
    pub fn files_lane(&self) -> bool {
        self.search_pace.lane && !self.files.no_lane
    }

    /// The window couldn't start that lane: its work is let go of, and none is asked for again.
    pub fn no_files_lane(&mut self) {
        self.files.no_lane = true;
        self.files.shared = Arc::default();
    }

    /// Whether files are being read, or let go of, now.
    pub fn files_being_read(&self) -> bool {
        self.files.shared.is_out()
    }

    fn files_due(&self, store: &Store, k: &(String, String)) -> bool {
        match self.files.passed.get(k) {
            None => true,
            Some((p, at)) => {
                p.version != store.folder_version(&k.0, &k.1) || (p.waiting && self.clock.now.saturating_sub(*at).abs() >= WAITING_AGAIN)
            }
        }
    }

    /// What the work told since: folders gone through, and their words for the search there is.
    fn take_files_read(&mut self) {
        let now = self.clock.now;
        for (k, p) in self.files.shared.take_passed() {
            self.files.passed.insert(k, (p, now));
        }
        self.files.sizes.extend(self.files.shared.take_sizes());
        let words = self.files.shared.take_words();
        if words.is_empty() || !self.prefs.search_in_files {
            return;
        }
        self.files.excerpts.1.clear();
        self.files.texts.clear();
        self.files.texts_bytes = 0;
        let Some(ix) = self.index.as_mut() else { return };
        for (k, kept) in words {
            ix.inside.insert(k.clone(), Inside::new(kept));
            ix.place_inside(&k);
        }
        if self.search.is_some() && ix.answer.is_some() {
            self.search_pending = true;
        }
    }

    /// The message being read hasn't moved for too long: it's left as one whose files say nothing,
    /// and the lane goes on without the thread that reads it.
    fn give_up_stuck(&mut self) {
        let now = self.clock.now;
        let Some((key, n)) = self.files.shared.working() else {
            self.files.seen = None;
            return;
        };
        match &self.files.seen {
            Some((_, seen, since)) if *seen == n => {
                if now.saturating_sub(*since) < STUCK {
                    return;
                }
                log::warn!("the files of a message can't be read for search in time: they're left out");
                self.files.shared.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                if let Some(store) = self.store.as_ref().filter(|_| self.account(&key.account).is_some()) {
                    let given_up = quatrelle_store::KeptFiles { rule: mime::FILES_RULE, files: Vec::new() };
                    if let Err(e) = store.save_files_text(&key, &given_up) {
                        log::warn!("that couldn't be kept: {e}");
                    }
                }
                self.files.shared = Arc::default();
                self.files.seen = None;
            }
            _ => self.files.seen = Some((key, n, now)),
        }
    }

    /// Search inside attachments, or not: turned off, what was read of them goes, from the
    /// search at once and from the disk as soon as the lane is free.
    pub fn set_search_in_files(&mut self, on: bool) {
        if self.prefs.search_in_files == on {
            return;
        }
        self.prefs.search_in_files = on;
        self.files.passed.clear();
        self.files.looked = 0;
        self.files.texts.clear();
        self.files.texts_bytes = 0;
        self.files.excerpts = Default::default();
        self.files.cleared = on;
        if on {
            return;
        }
        self.files.shared.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(ix) = self.index.as_mut()
            && !std::mem::take(&mut ix.inside).is_empty()
        {
            // What only the files answered isn't an answer any more.
            ix.answer = None;
            self.search_pending = self.search.is_some();
        }
        // Without a lane (the command line), here.
        if !self.search_pace.lane
            && let Some(store) = self.store.clone().filter(|s| !s.only_reads())
        {
            self.files.cleared = true;
            for (a, f) in self.scope_folders(SearchScope::All) {
                if let Err(e) = store.forget_files(&a, &f) {
                    log::warn!("what the files of {a}/{f} say couldn't be let go of: {e}");
                }
            }
        }
    }

    /// Bytes what was read of the files takes; `None` until it's measured
    /// ([`Session::measure_files`]).
    pub fn files_kept_size(&self) -> Option<u64> {
        self.scope_folders(SearchScope::All).iter().map(|k| self.files.sizes.get(k)).sum()
    }

    /// Have what was read of the files measured on the lane, when it isn't yet; and how many of the
    /// folders were gone through in this run, of how many.
    pub fn measure_files(&mut self) -> (usize, usize) {
        let folders = self.scope_folders(SearchScope::All);
        self.files.measure = self.files_lane() && folders.iter().any(|k| !self.files.sizes.contains_key(k));
        (folders.iter().filter(|k| self.files.passed.contains_key(k)).count(), folders.len())
    }

    /// A folder's kept words, for the search that is to join it: read here when the search lane
    /// didn't.
    pub(super) fn load_inside(&mut self, ix: &mut SearchIndex, account: &str, folder: &str) {
        let k = (account.to_string(), folder.to_string());
        if !ix.words || !self.prefs.search_in_files || ix.inside.contains_key(&k) {
            return;
        }
        if let Some(i) = self.store.as_ref().and_then(|s| load(s, account, folder)) {
            ix.inside.insert(k, i);
        }
    }

    /// What a message's files say, read back once for the search on screen; `None` when they
    /// weren't read.
    pub(super) fn files_said(&mut self, key: &MessageKey) -> Option<Arc<Vec<FileText>>> {
        if !self.prefs.search_in_files {
            return None;
        }
        if let Some(t) = self.files.texts.get(key) {
            return Some(t.clone());
        }
        let kept = self.store.as_ref()?.load_files_text(key)?;
        let size: usize = kept.files.iter().map(|f| f.text.len()).sum();
        if self.files.texts_bytes.saturating_add(size) > TEXTS_BYTES {
            self.files.texts.clear();
            self.files.texts_bytes = 0;
        }
        self.files.texts_bytes += size;
        let files = Arc::new(kept.files);
        self.files.texts.insert(key.clone(), files.clone());
        Some(files)
    }

    /// Where a message's files answer the search on screen, when it's they and not the message
    /// that do; as far as [`Session::find_excerpts`] looked.
    pub fn excerpt_of(&self, key: &MessageKey) -> Option<&Excerpt> {
        let (q, _) = self.search.as_ref()?;
        self.files.excerpts.1.get(key).filter(|_| self.files.excerpts.0 == *q)?.as_ref()
    }

    /// Whether a message found is still to be looked at for [`Session::excerpt_of`].
    pub fn excerpt_wanted(&self, m: &Summary) -> bool {
        m.has_attachments
            && self.prefs.search_in_files
            && self.search.as_ref().is_some_and(|(q, _)| self.files.excerpts.0 != *q || !self.files.excerpts.1.contains_key(&m.key))
            && self.index.as_ref().is_some_and(|ix| ix.answer.is_some() && ix.has_inside(&m.key))
    }

    /// Where the files of these messages (those on screen) answer the search: a few of them a
    /// call. Whether some are left.
    pub fn find_excerpts(&mut self, messages: &[Arc<Summary>]) -> bool {
        let Some((q, _)) = self.search.clone() else { return false };
        if self.files.excerpts.0 != q {
            self.files.excerpts = (q.clone(), HashMap::new());
        }
        let query = self.search_query(&q);
        let wanted: Vec<Arc<Summary>> = messages.iter().filter(|m| self.excerpt_wanted(m)).cloned().collect();
        let (mut done, mut read) = (0, 0);
        for m in wanted.iter().take(EXCERPTS_A_CALL) {
            if read > EXCERPTS_BYTES {
                break;
            }
            let files = self.files_said(&m.key);
            read += files.iter().flat_map(|f| f.iter()).map(|f| f.text.len()).sum::<usize>();
            let found = files.filter(|f| !f.is_empty()).and_then(|files| file_excerpt(&query, |t| self.says_itself(m, t), &files));
            self.files.excerpts.1.insert(m.key.clone(), found);
            done += 1;
        }
        wanted.len() > done
    }

    /// Whether a message, its files aside, has a term's words: by the search's index, its source
    /// (long, with files in it) being read only for a phrase, and when it's short.
    fn says_itself(&mut self, m: &Summary, t: &Term) -> bool {
        if holds(t, &summary_text(m)) {
            return true;
        }
        let k = (m.key.account.clone(), m.key.folder.clone());
        let indexed = self.index.as_ref().is_some_and(|ix| {
            let doc = ix.inside.get(&k).and_then(|i| i.docs.get(*i.at.get(&(m.key.validity, m.key.uid))?).copied().flatten());
            let q = Query { clauses: vec![Clause { term: t.clone(), negated: false }], ..Default::default() };
            doc.is_some_and(|d| ix.index.candidates_in(&q, d..=d, &|_, _, _| {}).contains(&d))
        });
        match t {
            Term::Phrase(..) if indexed && m.size <= SHORT => self.words_of(&m.key).is_some_and(|w| holds(t, &w)),
            _ => indexed,
        }
    }
}
