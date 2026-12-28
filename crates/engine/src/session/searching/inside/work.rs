// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files attached to mail read for search, on a lane of their own: folder after folder (the
//! Inbox, then those with the newest mail: `count.rs`), the newest message first, one at a time
//! with a rest as long as it took. What a message's files say is kept as soon as it's read, the
//! folder's words now and then and at its end (`words.rs`), when the search is given them too:
//! stopped anywhere (someone is back at the window, Quatrelle closes), what was read is found, and
//! it goes on from there the next time.
//!
//! Nobody opened these files, so what one can cost is bounded: the size of a message, the time
//! given to one ([`BUDGET`]), what its files give ([`mime::files_text`]). A reader that breaks
//! costs its file; one that takes the whole app down with it (the stack, the memory) is told by
//! the note left on the disk before the message was begun ([`Note`]): those of the note are read
//! one by one at the next start, and one that does it again, alone, isn't read any more. Nothing is
//! fetched: only a message whose source is here is read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use quatrelle_mime as mime;
use quatrelle_model::search::{Excerpt, FileText, FolderIndex, Term, file_excerpt};
use quatrelle_model::{MessageKey, Summary};
use quatrelle_store::{FilesPass, FolderState, KeptFiles, Store};
use serde::{Deserialize, Serialize};

use super::Inside;

mod count;
pub(super) use count::Counted;
use count::{in_order, newest, readable};
mod words;
use words::{AS_READ, STOPPED, WORTH_WRITING, WRITTEN_EVERY, Words};
pub(super) use words::{KeptWords, kept_words};

/// The time given to one message's files: past it, what was read of them is what's kept.
const BUDGET: Duration = Duration::from_secs(20);
/// The rest after a message, at least; as long as the message took when that was longer.
const REST: Duration = Duration::from_millis(5);
const LONGEST_REST: Duration = Duration::from_secs(2);
/// What a folder's texts and words take is measured again as it's read, at most so often, and for a
/// fiftieth of the time at most.
const MEASURED_EVERY: Duration = Duration::from_secs(5);
const MEASURED_SHARE: u32 = 50;
/// Messages a note names: written once for as many.
const NOTED: usize = 50;
/// How many times a message read alone may be found in the note before it's given up: with the time
/// it was among others, the app stops twice at most.
const TRIES: u8 = 1;
/// The note's name among an account's documents.
const NOTE: &str = "files-reading.json";

/// What was being read when the app stopped without an end: written before, removed after.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Note {
    pub(super) folder: String,
    pub(super) messages: Vec<(u32, u32)>,
    /// Times it was begun, for a message alone.
    pub(super) tries: u8,
}

/// What the session and the lane's work share.
#[derive(Default)]
pub(super) struct Shared {
    /// The work ends with the step it's at.
    pub(super) stop: Arc<AtomicBool>,
    /// The session went on without its thread: whatever comes back writes nothing.
    pub(super) left: AtomicBool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The work is out (on the lane, or on its way there).
    out: bool,
    /// Whether the search has an index the words read can join.
    searched: bool,
    /// The message being read, and how many were before it (a session that sees the same one again
    /// and again gives it up).
    working: Option<Working>,
    read: u64,
    /// Folders gone through, and what is left to know of each.
    passed: Vec<(Folder, Passed)>,
    /// Folders counted; the one being read, as it goes.
    counted: HashMap<Folder, Counted>,
    /// Bytes what's kept of a folder takes.
    sizes: Vec<(Folder, u64)>,
    /// Folders' words, for the search: the last of each.
    words: Vec<(Folder, Given)>,
    /// Where the files of the messages asked about answer the search named.
    excerpts: Vec<(String, MessageKey, Option<Excerpt>)>,
}

type Folder = (String, String);

/// A message being read.
#[derive(Clone, Debug)]
pub(super) struct Working {
    pub(super) key: MessageKey,
    pub(super) n: u64,
    /// Its account's removals when the work was given out ([`Store::while_kept`]).
    pub(super) seen: u64,
}

/// A folder's words as they were read, for the search.
pub(super) struct Given {
    pub(super) inside: Inside,
    /// Some of its messages went or were read again: what the search told of them may not stand.
    pub(super) less: bool,
}

/// A folder gone through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Passed {
    /// Its list's version then ([`Store::folder_version`]).
    pub(super) version: u64,
    /// Some of its messages have files and no source here yet.
    pub(super) waiting: bool,
    /// Some came or went since its words were written.
    pub(super) unwritten: bool,
    /// Messages whose files have more words than are kept.
    pub(super) cut: usize,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn is_out(&self) -> bool {
        self.state().out
    }

    pub(super) fn begin(&self, searched: bool) {
        self.stop.store(false, Ordering::Relaxed);
        let mut s = self.state();
        (s.out, s.searched) = (true, searched);
    }

    /// A search has an index now that the words may join.
    pub(super) fn set_searched(&self, searched: bool) {
        self.state().searched = searched;
    }

    pub(super) fn working(&self) -> Option<Working> {
        self.state().working.clone()
    }

    /// A message being read, for the tests of one that never ends.
    #[cfg(test)]
    pub(super) fn begin_with(&self, key: MessageKey) {
        self.begin(false);
        self.state().working = Some(Working { key, n: 1, seen: 0 });
    }

    pub(super) fn take_passed(&self) -> Vec<(Folder, Passed)> {
        std::mem::take(&mut self.state().passed)
    }

    pub(super) fn take_sizes(&self) -> Vec<(Folder, u64)> {
        std::mem::take(&mut self.state().sizes)
    }

    pub(super) fn take_counted(&self) -> HashMap<Folder, Counted> {
        std::mem::take(&mut self.state().counted)
    }

    pub(super) fn take_words(&self) -> Vec<(Folder, Given)> {
        std::mem::take(&mut self.state().words)
    }

    /// A folder's words for the search, in place of those it wasn't given yet.
    pub(super) fn give(&self, place: Folder, inside: Inside, less: bool) {
        let mut s = self.state();
        let before = s.words.iter().position(|(k, _)| *k == place).map(|i| s.words.swap_remove(i));
        let less = less || before.as_ref().is_some_and(|(_, g)| g.less);
        s.words.push((place, Given { inside, less }));
        drop(s);
        // (Their memory is given back with the lock free.)
        drop(before);
    }

    pub(super) fn take_excerpts(&self) -> Vec<(String, MessageKey, Option<Excerpt>)> {
        std::mem::take(&mut self.state().excerpts)
    }
}

/// What is to be done of each folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Read,
    /// The option is off: what was read is let go of.
    Forget,
    /// What was read is measured, and what there is to read counted.
    Measure,
    /// Its words are read back, for the search on screen.
    Words,
    /// Where files answer the search on screen ([`InsideWork::excerpts`]): no folder's.
    Excerpts,
}

/// A folder, and what is to be done of it.
pub(super) struct Item {
    pub(super) account: String,
    pub(super) folder: String,
    /// Its account's removals counted when it was given out ([`Store::while_kept`]).
    pub(super) seen: u64,
    pub(super) task: Task,
    pub(super) inbox: bool,
    /// How it was counted last.
    pub(super) counted: Option<Counted>,
}

/// What a search on screen asks of messages' files.
#[derive(Default)]
pub(super) struct Asked {
    pub(super) query: String,
    pub(super) messages: Vec<(MessageKey, Vec<Term>)>,
}

/// Work for the window's lane of its own.
pub struct InsideWork {
    pub(super) store: Store,
    pub(super) shared: Arc<Shared>,
    pub(super) folders: VecDeque<Item>,
    pub(super) excerpts: Asked,
    /// Whether what there is to read is counted (not once the option is off).
    pub(super) counts: bool,
    /// The window's clock.
    pub(super) now: i64,
}

impl InsideWork {
    /// What stops it, for the lane.
    pub fn cancelled(&self) -> Arc<AtomicBool> {
        self.shared.stop.clone()
    }

    pub fn run(self) {
        // (Out again whatever happens in it: a panic is the lane's to catch.)
        struct Back<'a>(&'a Shared);
        impl Drop for Back<'_> {
            fn drop(&mut self) {
                let mut s = self.0.state();
                (s.out, s.working) = (false, None);
            }
        }
        let _back = Back(&self.shared);
        for (key, terms) in &self.excerpts.messages {
            if self.stopped() {
                return;
            }
            let kept = self.store.load_files_text(key);
            let found = kept.and_then(|k| file_excerpt(terms, &k.files));
            self.shared.state().excerpts.push((self.excerpts.query.clone(), key.clone(), found));
        }
        for one in self.folders.iter().map(|i| self.one(i)) {
            if self.stopped() {
                return;
            }
            match one.item.task {
                Task::Forget => {
                    one.write(|s| s.forget_files(one.account, one.folder));
                    one.measure();
                }
                Task::Measure => {
                    one.measure();
                    if self.counts {
                        one.counted(one.count());
                    }
                }
                Task::Words => {
                    if let Some(words) = kept_words(&self.store, one.account, one.folder) {
                        self.shared.give(one.place(), Inside::new(words), false);
                    }
                }
                Task::Read | Task::Excerpts => {}
            }
        }
        self.read();
    }

    /// The files of the folders given for it read, those of the first ones first.
    fn read(&self) {
        let mut notes: HashMap<&str, Note> = HashMap::new();
        let mut folders = Vec::new();
        for one in self.folders.iter().filter(|i| i.task == Task::Read).map(|i| self.one(i)) {
            if self.stopped() {
                return;
            }
            if !notes.contains_key(one.account) {
                notes.insert(one.account, one.left_behind());
            }
            let counted = one.count();
            one.counted(counted);
            folders.push((one.item, counted));
        }
        let note = |i: &Item| notes.get(i.account.as_str()).filter(|n| !n.messages.is_empty() && n.folder == i.folder);
        for item in in_order(folders, |i| note(i).is_some()) {
            if self.stopped() {
                return;
            }
            self.one(item).pass(&note(item).cloned().unwrap_or_default());
        }
    }

    fn one<'a>(&'a self, i: &'a Item) -> One<'a> {
        One { work: self, item: i, account: &i.account, folder: &i.folder, seen: i.seen }
    }

    fn stopped(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }
}

/// One folder gone through.
struct One<'a> {
    work: &'a InsideWork,
    item: &'a Item,
    account: &'a str,
    folder: &'a str,
    seen: u64,
}

impl One<'_> {
    fn store(&self) -> &Store {
        &self.work.store
    }

    fn key(&self, (validity, uid): (u32, u32)) -> MessageKey {
        MessageKey { account: self.account.to_string(), folder: self.folder.to_string(), validity, uid }
    }

    /// Something written, unless the account was removed meanwhile (then whatever is left to do
    /// of it is given up), or the session went on without this thread.
    fn write(&self, what: impl FnOnce(&Store) -> quatrelle_store::Result<()>) -> bool {
        if self.work.shared.left.load(Ordering::Relaxed) {
            return false;
        }
        match self.store().while_kept(self.account, self.seen, || what(self.store())) {
            None => false,
            Some(Ok(())) => true,
            Some(Err(e)) => {
                log::warn!("what the files of {}/{} say couldn't be kept: {e}", self.account, self.folder);
                false
            }
        }
    }

    /// The note an earlier run left, taken as this one begins: a message that was read alone too
    /// many times is given up.
    fn left_behind(&self) -> Note {
        let note: Note = self.store().load_account_doc_within(self.account, NOTE, 1 << 20).unwrap_or_default();
        if let ([one], true) = (note.messages.as_slice(), note.tries >= TRIES) {
            log::warn!("the files of a message stopped the app twice as they were read for search: they aren't read again");
            let key = MessageKey { folder: note.folder.clone(), ..self.key(*one) };
            self.write(|s| s.save_files_text(&key, &KeptFiles { rule: mime::FILES_RULE, files: Vec::new() }));
            self.write(|s| s.remove_account_doc(self.account, NOTE));
            return Note::default();
        }
        note
    }

    fn place(&self) -> Folder {
        (self.account.to_string(), self.folder.to_string())
    }

    fn counted(&self, c: Counted) {
        self.work.shared.state().counted.insert(self.place(), c);
    }

    fn measure(&self) {
        let size = self.store().files_index_size(self.account, self.folder);
        self.work.shared.state().sizes.push((self.place(), size));
    }

    /// The folder's words as they were left, less the messages gone or read otherwise.
    fn kept(&self, wanted: &HashSet<(u32, u32)>, read: &HashSet<(u32, u32)>) -> Words {
        let kept = self.store().load_files_index(self.account, self.folder).and_then(|b| FolderIndex::from_bytes(self.account, self.folder, &b));
        let mut index = kept.unwrap_or_else(|| FolderIndex::new(0));
        let mut once = HashSet::new();
        let keep: Vec<bool> = index
            .keys
            .iter()
            .zip(&index.read_by)
            .map(|(k, by)| {
                let k = (k.validity, k.uid);
                *by == mime::FILES_RULE && wanted.contains(&k) && read.contains(&k) && once.insert(k)
            })
            .collect();
        let gone = index.retain(&keep);
        Words::of(index, gone)
    }

    /// The folder gone through: what went is let go of, what came is read. `left`: the messages
    /// an earlier run stopped at, read one by one.
    fn pass(&self, left: &Note) {
        let version = self.store().folder_version(self.account, self.folder);
        let last = self.store().load_files_pass(self.account, self.folder).filter(|p| p.rule == mime::FILES_RULE);
        let lately = |written: i64| self.work.now.saturating_sub(written).abs() < WRITTEN_EVERY;
        // Nothing came or went since the last time, in this run or another.
        if let Some(p) = last.filter(|p| left.messages.is_empty() && p.version == version && (p.unwritten == 0 || lately(p.written))) {
            self.passed(&p);
            return;
        }
        let list = match self.store().load_folder(self.account, self.folder) {
            Ok(l) => l,
            Err(e) => {
                log::warn!("the files of {}/{} aren't read for search: {e}", self.account, self.folder);
                return;
            }
        };
        let here = self.sources(list.validity);
        let mut waiting = false;
        // The newest first, as they're listed.
        let mut order: Vec<((u32, u32), u32)> = Vec::new();
        let newest = newest(&list);
        for m in list.messages.iter().filter(|m| m.has_attachments) {
            if readable(m, list.validity, &here) {
                order.push(((m.key.validity, m.key.uid), m.size));
            } else {
                waiting = true;
            }
        }
        drop(list);
        let wanted: HashSet<(u32, u32)> = order.iter().map(|(k, _)| *k).collect();
        let read = self.store().files_read(self.account, self.folder);
        let known = wanted.iter().filter(|k| read.contains(k)).count();
        let mut counted = Counted { version, read: known, of: wanted.len(), newest };
        self.counted(counted);
        let mut words = self.kept(&wanted, &read);
        for gone in read.difference(&wanted) {
            let key = self.key(*gone);
            if !self.write(|s| {
                s.remove_files_text(&key);
                Ok(())
            }) {
                return;
            }
        }
        let have: HashSet<(u32, u32)> = words.index.keys.iter().map(|k| (k.validity, k.uid)).collect();
        let todo: Vec<((u32, u32), u32)> = order.into_iter().filter(|(k, _)| !have.contains(k)).collect();
        drop((have, wanted));
        let whole = self.read_all(&todo, &read, left, &mut words, &mut counted);
        let Some(whole) = whole else { return };
        let mut pass = FilesPass { rule: mime::FILES_RULE, version, newest, waiting, cut: words.cut(), ..Default::default() };
        if words.new > 0 {
            // Written when it's worth it: at once the first time, so the next run has them, and
            // sooner when it was stopped.
            let due = words.left_over(STOPPED) || (whole && (words.new >= WORTH_WRITING || !lately(words.when())));
            if words.index.keys.is_empty() {
                if !self.write(|s| s.forget_files(self.account, self.folder)) {
                    return;
                }
            } else if due {
                if !self.save(&mut words) {
                    return;
                }
            } else {
                pass.unwritten = words.new;
            }
        }
        pass.written = words.when();
        if whole && !self.write(|s| s.save_files_pass(self.account, self.folder, &pass)) {
            return;
        }
        // (Asked once they're written: a search begun before has them given, one after reads them.)
        let read = words.index.keys.len();
        if self.work.shared.state().searched && words.has_more() {
            let less = words.given();
            self.work.shared.give(self.place(), Inside::new(KeptWords { index: words.index, newest }), less);
        }
        if whole {
            // (Those whose source couldn't be read after all aren't waited for.)
            self.counted(Counted { version, read, of: read, newest });
            self.passed(&pass);
        } else {
            self.measure();
        }
    }

    fn passed(&self, p: &FilesPass) {
        self.measure();
        let passed = Passed { version: p.version, waiting: p.waiting, unwritten: p.unwritten > 0, cut: p.cut };
        self.work.shared.state().passed.push((self.place(), passed));
    }

    fn save(&self, words: &mut Words) -> bool {
        let bytes = words.file(self.work.now);
        self.write(|s| s.save_files_index(self.account, self.folder, &bytes))
    }

    /// The words of a folder still being read, written, and given to the search there is.
    fn hand_over(&self, words: &mut Words, newest: i64) -> bool {
        if !self.save(words) {
            return false;
        }
        self.measure();
        if self.work.shared.state().searched {
            let index = words.index.clone();
            let less = words.given();
            self.work.shared.give(self.place(), Inside::new(KeptWords { index, newest }), less);
        }
        true
    }

    /// The messages read, one after the other. Whether to the end; `None` when nothing more can be
    /// kept (the account is gone, the disk full).
    fn read_all(
        &self,
        todo: &[((u32, u32), u32)],
        read: &HashSet<(u32, u32)>,
        left: &Note,
        words: &mut Words,
        counted: &mut Counted,
    ) -> Option<bool> {
        let (mut measured, mut every) = (Instant::now(), MEASURED_EVERY);
        let mut noted: HashSet<(u32, u32)> = HashSet::new();
        let suspects: HashSet<(u32, u32)> = left.messages.iter().copied().collect();
        let mut whole = true;
        for (i, (k, size)) in todo.iter().enumerate() {
            if self.work.stopped() {
                whole = false;
                break;
            }
            let key = self.key(*k);
            // Read already, its words not written yet when it was stopped.
            if let Some(kept) = read.contains(k).then(|| self.store().load_files_text(&key)).flatten()
                && kept.rule == mime::FILES_RULE
            {
                words.add(&key, &kept.files);
                if words.full(AS_READ) && !self.hand_over(words, counted.newest) {
                    return None;
                }
                continue;
            }
            let files = if *size as usize > mime::MAX_FILES_SOURCE {
                Vec::new()
            } else {
                let Some(raw) = self.store().read_body_within(&key, mime::MAX_FILES_SOURCE as u64) else { continue };
                if suspects.contains(k) {
                    let before = if left.messages == [*k] { left.tries } else { 0 };
                    self.note(Note { folder: self.folder.to_string(), messages: vec![*k], tries: before.saturating_add(1) })?;
                    noted.clear();
                } else if !noted.contains(k) {
                    let next: Vec<(u32, u32)> = todo.iter().skip(i).map(|(k, _)| *k).filter(|k| !suspects.contains(k)).take(NOTED).collect();
                    self.note(Note { folder: self.folder.to_string(), messages: next.clone(), tries: 0 })?;
                    noted = next.into_iter().collect();
                }
                match self.read_one(&key, &raw) {
                    Some(files) => files,
                    None => {
                        whole = false;
                        break;
                    }
                }
            };
            let kept = KeptFiles { rule: mime::FILES_RULE, files };
            if !self.write(|s| s.save_files_text(&key, &kept)) {
                return None;
            }
            words.add(&key, &kept.files);
            counted.read = counted.read.saturating_add(1);
            self.counted(*counted);
            if words.full(AS_READ) && !self.hand_over(words, counted.newest) {
                return None;
            }
            if measured.elapsed() >= every {
                let began = Instant::now();
                self.measure();
                (measured, every) = (Instant::now(), MEASURED_EVERY.max(began.elapsed().saturating_mul(MEASURED_SHARE)));
            }
        }
        if !noted.is_empty() || !suspects.is_empty() {
            self.write(|s| s.remove_account_doc(self.account, NOTE));
        }
        Some(whole)
    }

    fn note(&self, note: Note) -> Option<()> {
        self.write(|s| s.save_account_doc(self.account, NOTE, &note)).then_some(())
    }

    /// One message's files; `None` when it was stopped.
    fn read_one(&self, key: &MessageKey, raw: &[u8]) -> Option<Vec<FileText>> {
        {
            let mut s = self.work.shared.state();
            s.read = s.read.wrapping_add(1);
            let n = s.read;
            s.working = Some(Working { key: key.clone(), n, seen: self.seen });
        }
        let began = Instant::now();
        let got = mime::files_text(raw, &mut || !self.work.stopped() && began.elapsed() < BUDGET);
        self.work.shared.state().working = None;
        if self.work.stopped() {
            return None;
        }
        if got.stopped || got.broken > 0 {
            log::info!("the files of a message read for search in part ({} of them unreadable, out of time: {})", got.broken, got.stopped);
        }
        std::thread::sleep(began.elapsed().clamp(REST, LONGEST_REST));
        Some(got.files)
    }
}
