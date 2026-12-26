// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The files attached to mail read for search, on a lane of their own: folder after folder, the
//! newest message first, one at a time with a rest as long as it took. What a message's files say
//! is kept as soon as it's read, the folder's words now and then and at its end: stopped anywhere
//! (someone is back at the window, Quatrelle closes), it goes on from there the next time.
//!
//! Nobody opened these files, so what one can cost is bounded: the size of a message, the time
//! given to one ([`BUDGET`]), what its files give ([`mime::files_text`]). A reader that breaks
//! costs its file; one that takes the whole app down with it (the stack, the memory) is told by
//! the note left on the disk before the message was begun ([`Note`]): those of the note are read
//! one by one at the next start, and one that did it twice isn't read again. Nothing is fetched:
//! only a message whose source is here is read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use quatrelle_mime as mime;
use quatrelle_model::MessageKey;
use quatrelle_model::search::{FileText, FolderIndex};
use quatrelle_store::{KeptFiles, Store};
use serde::{Deserialize, Serialize};

/// The time given to one message's files: past it, what was read of them is what's kept.
const BUDGET: Duration = Duration::from_secs(20);
/// The rest after a message, at least; as long as the message took when that was longer.
const REST: Duration = Duration::from_millis(5);
const LONGEST_REST: Duration = Duration::from_secs(2);
/// A folder's words are written once so many bytes of text more are in, or at its end.
const HELD_BYTES: usize = 32 << 20;
/// Stopped before that, they're written when at least so many messages more are in (the texts are
/// kept already: fewer are added again the next time).
const WORTH_WRITING: usize = 50;
/// Messages a note names: written once for as many.
const NOTED: usize = 50;
/// How many times a message read alone may be found in the note before it's given up.
const TRIES: u8 = 2;
/// Different words indexed of one message's files (a book of a thousand pages has fewer), and of a
/// folder's: past the second, no message more is indexed there. Without them, some hundred files
/// of words found nowhere else fill the memory at each search.
const WORDS_A_MESSAGE: usize = 20_000;
const WORDS_A_FOLDER: usize = 2_000_000;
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
    working: Option<(MessageKey, u64)>,
    read: u64,
    /// Folders gone through, and what is left to know of each.
    passed: Vec<(Folder, Passed)>,
    /// Bytes what's kept of a folder takes.
    sizes: Vec<(Folder, u64)>,
    /// Folders' words, for the search.
    words: Vec<(Folder, FolderIndex)>,
}

type Folder = (String, String);

/// A folder gone through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Passed {
    /// Its list's version then ([`Store::folder_version`]).
    pub(super) version: u64,
    /// Some of its messages have files and no source here yet.
    pub(super) waiting: bool,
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

    pub(super) fn working(&self) -> Option<(MessageKey, u64)> {
        self.state().working.clone()
    }

    /// A message being read, for the tests of one that never ends.
    #[cfg(test)]
    pub(super) fn begin_with(&self, key: MessageKey) {
        self.begin(false);
        self.state().working = Some((key, 1));
    }

    pub(super) fn take_passed(&self) -> Vec<(Folder, Passed)> {
        std::mem::take(&mut self.state().passed)
    }

    pub(super) fn take_sizes(&self) -> Vec<(Folder, u64)> {
        std::mem::take(&mut self.state().sizes)
    }

    pub(super) fn take_words(&self) -> Vec<(Folder, FolderIndex)> {
        std::mem::take(&mut self.state().words)
    }
}

/// What is to be done of each folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Task {
    Read,
    /// The option is off: what was read is let go of.
    Forget,
    /// What was read is measured.
    Measure,
}

/// Work for the window's lane of its own.
pub struct InsideWork {
    pub(super) store: Store,
    pub(super) shared: Arc<Shared>,
    pub(super) task: Task,
    /// The folders, each with its account's removals counted when it was given out
    /// ([`Store::while_kept`]).
    pub(super) folders: VecDeque<(String, String, u64)>,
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
        let mut notes: HashMap<&str, Note> = HashMap::new();
        let mut folders: Vec<&(String, String, u64)> = self.folders.iter().collect();
        if self.task == Task::Read {
            for one in folders.iter().map(|k| self.one(k)) {
                if !notes.contains_key(one.account) {
                    notes.insert(one.account, one.left_behind());
                }
            }
            // First where an earlier run stopped: its note is there until those are read.
            folders.sort_by_key(|(a, f, _)| notes.get(a.as_str()).is_none_or(|n| n.messages.is_empty() || n.folder != *f));
        }
        for k in folders {
            let (account, folder, seen) = k;
            if self.stopped() {
                return;
            }
            let one = self.one(k);
            match self.task {
                Task::Forget => {
                    let _ = self.store.while_kept(account, *seen, || self.store.forget_files(account, folder)).transpose().inspect_err(|e| {
                        log::warn!("what the files of {account}/{folder} say couldn't be let go of: {e}");
                    });
                    one.measure();
                }
                Task::Measure => one.measure(),
                Task::Read => {
                    let left = notes.get(account.as_str()).filter(|n| n.folder == *folder).cloned().unwrap_or_default();
                    one.pass(&left);
                }
            }
        }
    }

    fn one<'a>(&'a self, (account, folder, seen): &'a (String, String, u64)) -> One<'a> {
        One { work: self, account, folder, seen: *seen }
    }

    fn stopped(&self) -> bool {
        self.shared.stop.load(Ordering::Relaxed)
    }
}

/// One folder gone through.
struct One<'a> {
    work: &'a InsideWork,
    account: &'a str,
    folder: &'a str,
    seen: u64,
}

/// A folder's words being put together.
struct Words {
    index: FolderIndex,
    /// Messages and bytes in since it was written.
    new: usize,
    held: usize,
}

impl Words {
    fn add(&mut self, key: &MessageKey, files: &[FileText]) {
        let doc = self.index.push(key.clone(), mime::FILES_RULE);
        // Said apart: a message whose files say nothing has no text to read again.
        self.index.index.add(doc, "");
        let mut left = WORDS_A_MESSAGE;
        for f in files {
            if self.index.index.words() < WORDS_A_FOLDER {
                left = self.index.index.add_at_most(doc, &f.text, left);
            }
            self.held = self.held.saturating_add(f.text.len());
        }
        self.new += 1;
    }
}

impl One<'_> {
    fn store(&self) -> &Store {
        &self.work.store
    }

    fn key(&self, (validity, uid): (u32, u32)) -> MessageKey {
        MessageKey { account: self.account.to_string(), folder: self.folder.to_string(), validity, uid }
    }

    /// Something written, unless the account was removed meanwhile (then whatever is left to do
    /// of it is given up).
    fn write(&self, what: impl FnOnce(&Store) -> quatrelle_store::Result<()>) -> bool {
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

    fn measure(&self) {
        let size = self.store().files_index_size(self.account, self.folder);
        self.work.shared.state().sizes.push(((self.account.to_string(), self.folder.to_string()), size));
    }

    /// The folder's words as they were left, less the messages gone or read otherwise.
    fn kept(&self, wanted: &HashSet<(u32, u32)>, read: &HashSet<(u32, u32)>) -> (Words, bool) {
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
        let gone = index.retain(&keep) > 0;
        (Words { index, new: 0, held: 0 }, gone)
    }

    /// The folder gone through: what went is let go of, what came is read. `left`: the messages
    /// an earlier run stopped at, read one by one.
    fn pass(&self, left: &Note) {
        let version = self.store().folder_version(self.account, self.folder);
        let list = match self.store().load_folder(self.account, self.folder) {
            Ok(l) => l,
            Err(e) => {
                log::warn!("the files of {}/{} aren't read for search: {e}", self.account, self.folder);
                return;
            }
        };
        let here: HashSet<u32> = self.store().cached_bodies(self.account, self.folder, list.validity).into_iter().collect();
        let mut waiting = false;
        // The newest first, as they're listed.
        let mut order: Vec<((u32, u32), u32)> = Vec::new();
        for m in list.messages.iter().filter(|m| m.has_attachments) {
            if m.key.validity == list.validity && here.contains(&m.key.uid) {
                order.push(((m.key.validity, m.key.uid), m.size));
            } else {
                waiting = true;
            }
        }
        drop(list);
        let wanted: HashSet<(u32, u32)> = order.iter().map(|(k, _)| *k).collect();
        let read = self.store().files_read(self.account, self.folder);
        let (mut words, mut changed) = self.kept(&wanted, &read);
        for gone in read.difference(&wanted) {
            changed = true;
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
        let whole = self.read_all(&todo, &read, left, &mut words);
        let Some(whole) = whole else { return };
        if words.index.keys.is_empty() {
            if changed && !self.write(|s| s.forget_files(self.account, self.folder)) {
                return;
            }
        } else if (changed || words.new > 0) && (whole || words.new >= WORTH_WRITING) && !self.save(&mut words) {
            return;
        }
        self.measure();
        let k = (self.account.to_string(), self.folder.to_string());
        let mut s = self.work.shared.state();
        if s.searched && (changed || words.index.keys.len() > have.len()) {
            s.words.push((k.clone(), words.index));
        }
        if whole {
            s.passed.push((k, Passed { version, waiting }));
        }
    }

    fn save(&self, words: &mut Words) -> bool {
        (words.new, words.held) = (0, 0);
        let bytes = words.index.to_bytes();
        self.write(|s| s.save_files_index(self.account, self.folder, &bytes))
    }

    /// The messages read, one after the other. Whether to the end; `None` when nothing more can be
    /// kept (the account is gone, the disk full).
    fn read_all(&self, todo: &[((u32, u32), u32)], read: &HashSet<(u32, u32)>, left: &Note, words: &mut Words) -> Option<bool> {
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
            if words.held >= HELD_BYTES && !self.save(words) {
                return None;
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
            s.working = Some((key.clone(), n));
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
