// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: search inside the files attached (PDF, Word, Excel, PowerPoint, OpenDocument,
//! text, HTML, attached messages), as Outlook's search finds what they say.
//!
//! Their text is read while nobody is at the window ([`InsideWork`], `work.rs`), only for the
//! messages kept on this computer; a folder's words are kept beside its mail
//! ([`Store::save_files_index`]), apart from the search's own index, which an older version still
//! reads. A search looks a word up in both: here each folder's words stay as they were kept
//! ([`Inside`]), with where each of their messages is in the search's index. How far the reading is:
//! `progress.rs`.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use quatrelle_model::search::{Clause, Excerpt, FileText, Term, asked_of_files, file_excerpt, holds};
use quatrelle_store::Store;

use super::*;

mod progress;
pub use progress::{FilesStep, FilesUnsearched};
#[cfg(test)]
mod tests;
mod work;
pub use work::InsideWork;
use work::{Asked, Counted, Item, KeptWords, Passed, Shared, Task};

/// Seconds with nobody at the window before files are read.
pub const FILES_AFTER_IDLE: u64 = 60;
/// Seconds between two looks at which folders have files to read.
const LOOK_EVERY: i64 = 5;
/// Seconds before a folder whose messages weren't all here is gone through again.
const WAITING_AGAIN: i64 = 600;
/// How long one message may take before it's given up: the reader is caught where it can't be told
/// to stop. Counted look after look, each for a moment at most: a computer that slept on it isn't
/// a reader that's stuck.
const STUCK: Duration = Duration::from_secs(90);
const A_LOOK: Duration = Duration::from_secs(5);
/// Bytes the words of all the folders may take in memory during a search: past it, those of the
/// folders whose mail is the oldest are left out, and the options say so.
const MEMORY: usize = 256 << 20;
/// Excerpts worked out a call.
const EXCERPTS_A_CALL: usize = 3;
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
    /// When the folder's newest message is from, and the bytes its words take.
    newest: i64,
    memory: usize,
}

impl Inside {
    fn new(kept: KeptWords) -> Inside {
        let KeptWords { index: kept, newest } = kept;
        let at: HashMap<_, _> = kept.keys.iter().enumerate().map(|(i, k)| ((k.validity, k.uid), i)).collect();
        // (A message's place among them: some fifty bytes.)
        let memory = kept.index.memory().saturating_add(at.len().saturating_mul(48));
        Inside { index: kept.index, docs: vec![None; kept.keys.len()], at, span: None, newest, memory }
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
    work::kept_words(store, account, folder).map(Inside::new)
}

impl SearchIndex {
    /// The words of the files of the messages indexed, for [`Index::candidates_in`].
    pub(super) fn beside(&self, word: &str, docs: &Range<u64>, out: &mut BTreeSet<u32>) {
        self.inside.values().for_each(|i| i.holding(word, docs, out));
    }

    /// A folder's files' words join the search, in place of those it had. Those of the folders
    /// with the oldest mail leave it when they'd all take more than `most` bytes: which.
    pub(super) fn hold_inside(&mut self, k: (String, String), inside: Inside, most: usize) -> Vec<(String, String)> {
        self.inside.insert(k, inside);
        let mut out = Vec::new();
        while self.inside.values().map(|i| i.memory).fold(0, usize::saturating_add) > most {
            let Some(oldest) = self.inside.iter().min_by_key(|(k, i)| (i.newest, *k)).map(|(k, _)| k.clone()) else { break };
            self.inside.remove(&oldest);
            out.push(oldest);
        }
        out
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
    /// How many messages each folder has with files to read, as far as they were counted, and the
    /// folders whose messages changed since.
    counted: HashMap<(String, String), Counted>,
    moved: HashSet<(String, String)>,
    /// The options ask what it all takes and how far it is; when that was last looked at, and when
    /// folders that changed were last counted again.
    measure: bool,
    asked_told: i64,
    told: i64,
    looked: i64,
    /// What the work out does.
    task: Option<Task>,
    /// The message seen being read, when it was last looked at, and how long it has taken.
    seen: Option<(u64, Instant, Duration)>,
    #[cfg(test)]
    ahead: Duration,
    /// A message was given up with the thread that reads it: no other is started for reading in
    /// this run, or each such message would leave one behind.
    stuck: bool,
    /// Folders no search looks in the files of (Junk Email, an online archive), let go of in this
    /// run.
    let_go: HashSet<(String, String)>,
    /// Folders whose words the search is to be given by the lane.
    wanted: BTreeSet<(String, String)>,
    /// Folders whose words are left out of the search, all of them taking too much memory.
    left_out: BTreeSet<(String, String)>,
    /// What the search on screen asks of the files of the messages shown, for the lane.
    asked: Asked,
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

impl FilesReading {
    /// A search has an index from now on: what is read is given to it.
    pub(super) fn searched(&self) {
        self.shared.set_searched(true);
    }
}

impl Session {
    /// Work reading the files attached, when nobody has been at the window for
    /// [`FILES_AFTER_IDLE`] seconds and there's some to read: the window sends it to a lane of
    /// its own. Someone back stops the work out. Never to be done on the window's thread.
    pub fn take_files_work(&mut self, idle_secs: u64) -> Option<InsideWork> {
        self.take_files_read();
        let busy = idle_secs < FILES_AFTER_IDLE || self.compacting_in_place().is_some();
        let on = self.prefs.search_in_files;
        let asked = on && !(self.files.asked.messages.is_empty() && self.files.wanted.is_empty());
        if self.files.shared.is_out() {
            // Someone back, or a search on screen waiting for the lane, stops the reading; that
            // search, the counting too (it goes on after).
            let stops = match self.files.task {
                Some(Task::Read) => busy || asked || !on,
                Some(Task::Measure) => asked || self.compacting_in_place().is_some(),
                _ => false,
            };
            if stops {
                self.files.shared.stop.store(true, Ordering::Relaxed);
            }
            self.files.shared.set_searched(self.index.is_some());
            self.give_up_stuck();
            return None;
        }
        self.files.seen = None;
        if !self.files_lane() || self.compacting_in_place().is_some() {
            return None;
        }
        let now = self.clock.now;
        // (What the search waits for, letting go of what was read, measuring and counting it, wait
        // for nobody.)
        let task = if !on && !self.files.cleared {
            Task::Forget
        } else if asked {
            Task::Excerpts
        } else if on && !busy && !self.files.stuck && now.saturating_sub(self.files.looked).abs() >= LOOK_EVERY {
            Task::Read
        } else {
            Task::Measure
        };
        let told = if matches!(task, Task::Read | Task::Measure) { self.files_told() } else { Vec::new() };
        if task == Task::Measure && told.is_empty() {
            return None;
        }
        let store = self.store.clone().filter(|s| !s.only_reads())?;
        let mut excerpts = Asked::default();
        let folders: Vec<((String, String), Task)> = match task {
            Task::Forget => {
                self.files.cleared = true;
                self.every_folder().into_iter().map(|k| (k, task)).collect()
            }
            Task::Measure => told.into_iter().map(|k| (k, task)).collect(),
            Task::Read => {
                self.files.looked = now;
                let read = self.files_folders();
                let others = self.every_folder().into_iter().filter(|k| !read.contains(k) && !self.files.let_go.contains(k));
                let others: Vec<_> = others.collect();
                self.files.let_go.extend(others.iter().cloned());
                let due: Vec<_> = read.into_iter().filter(|k| self.files_due(&store, k)).collect();
                // (Those read are measured and counted as they are.)
                let told = told.into_iter().filter(|k| !due.contains(k)).map(|k| (k, Task::Measure));
                let due = due.iter().cloned().map(|k| (k, Task::Read));
                others.into_iter().map(|k| (k, Task::Forget)).chain(told).chain(due).collect()
            }
            Task::Words | Task::Excerpts => {
                excerpts = std::mem::take(&mut self.files.asked);
                std::mem::take(&mut self.files.wanted).into_iter().map(|k| (k, Task::Words)).collect()
            }
        };
        if folders.is_empty() && excerpts.messages.is_empty() {
            return None;
        }
        let folders: VecDeque<Item> = folders
            .into_iter()
            .map(|(k, task)| {
                // (Sources may have come to one that waits for them, its list the same.)
                let waits = self.files.passed.get(&k).is_some_and(|(p, _)| p.waiting);
                let counted = self.files.counted.get(&k).filter(|_| !waits).copied();
                let inbox = self.folder(&k.0, &k.1).is_some_and(|f| f.role == FolderRole::Inbox);
                Item { seen: store.removals(&k.0), account: k.0, folder: k.1, task, inbox, counted }
            })
            .collect();
        // (Nothing to read: it's not reading.)
        let reads = task != Task::Read || folders.iter().any(|i| i.task == Task::Read);
        self.files.task = Some(if reads { task } else { Task::Measure });
        self.files.shared.begin(self.index.is_some());
        Some(InsideWork { store, shared: self.files.shared.clone(), folders, excerpts, counts: on, now })
    }

    /// The folders whose files are read: those every search looks in, less Junk Email and what is
    /// inside it (a stranger's files, that nobody is to open).
    fn files_folders(&self) -> Vec<(String, String)> {
        let junk: HashSet<(String, String)> = self
            .accounts
            .iter()
            .flat_map(|a| {
                let tops: Vec<&quatrelle_model::Folder> = a.folders.iter().filter(|f| f.role == FolderRole::Junk).collect();
                let within = move |path: &str| {
                    tops.iter()
                        .any(|t| path == t.path || t.delimiter.is_some_and(|d| path.strip_prefix(t.path.as_str()).is_some_and(|r| r.starts_with(d))))
                };
                a.folders.iter().filter(move |f| within(&f.path)).map(|f| (a.config.id.clone(), f.path.clone()))
            })
            .collect();
        self.scope_folders(SearchScope::All).into_iter().filter(|k| !junk.contains(k)).collect()
    }

    /// Every folder there is, those no search looks in too.
    fn every_folder(&self) -> Vec<(String, String)> {
        self.accounts.iter().flat_map(|a| a.folders.iter().map(|f| (a.config.id.clone(), f.path.clone()))).collect()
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
                p.version != store.folder_version(&k.0, &k.1)
                    || ((p.waiting || p.unwritten) && self.clock.now.saturating_sub(*at).abs() >= WAITING_AGAIN)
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
        for (k, c) in self.files.shared.take_counted() {
            self.files.moved.remove(&k);
            self.files.counted.insert(k, c);
        }
        let (mut words, excerpts) = (self.files.shared.take_words(), self.files.shared.take_excerpts());
        // An account taken off as its files were read: the lane gave what it had all the same.
        words.retain(|((account, _), _)| self.account(account).is_some());
        if !self.prefs.search_in_files {
            return;
        }
        for (q, key, found) in excerpts {
            if self.files.excerpts.0 == q {
                self.files.excerpts.1.insert(key, found);
            }
        }
        if words.is_empty() {
            return;
        }
        // What was worked out of a message's files stands as others are read.
        if words.iter().any(|(_, g)| g.less) {
            self.files.excerpts.1.clear();
            self.files.texts.clear();
            self.files.texts_bytes = 0;
        }
        let Some(mut ix) = self.index.take() else { return };
        for (k, given) in words {
            self.hold_inside(&mut ix, k.clone(), given.inside);
            ix.place_inside(&k);
        }
        if self.search.is_some() && ix.answer.is_some() {
            self.search_pending = true;
        }
        self.index = Some(ix);
    }

    /// A folder's files' words for the search, within the memory they may all take.
    pub(super) fn hold_inside(&mut self, ix: &mut SearchIndex, k: (String, String), inside: Inside) {
        self.files.left_out.remove(&k);
        let out = ix.hold_inside(k, inside, MEMORY);
        if !out.is_empty() && !out.iter().all(|k| self.files.left_out.contains(k)) {
            log::warn!("the words of the files of {} folders take too much memory: they're left out of the search", out.len());
        }
        self.files.left_out.extend(out);
    }

    fn steady(&self) -> Instant {
        #[cfg(test)]
        return Instant::now() + self.files.ahead;
        #[cfg(not(test))]
        Instant::now()
    }

    /// The message being read hasn't moved for too long: it's left as one whose files say nothing,
    /// and nothing more is read in this run: the thread that reads it can't be stopped, and one
    /// left behind is enough. Whatever it says once back isn't kept.
    fn give_up_stuck(&mut self) {
        let Some(at) = self.files.shared.working() else {
            self.files.seen = None;
            return;
        };
        let now = self.steady();
        let took = match self.files.seen {
            Some((n, last, took)) if n == at.n => took.saturating_add(now.saturating_duration_since(last).min(A_LOOK)),
            _ => Duration::ZERO,
        };
        self.files.seen = Some((at.n, now, took));
        if took < STUCK {
            return;
        }
        log::warn!("the files of a message can't be read for search in time: they're left out, and no more are read in this run");
        self.files.shared.left.store(true, Ordering::Relaxed);
        self.files.shared.stop.store(true, Ordering::Relaxed);
        if let Some(store) = &self.store {
            let given_up = quatrelle_store::KeptFiles { rule: mime::FILES_RULE, files: Vec::new() };
            if let Some(Err(e)) = store.while_kept(&at.key.account, at.seen, || store.save_files_text(&at.key, &given_up)) {
                log::warn!("that couldn't be kept: {e}");
            }
        }
        self.files.shared = Arc::default();
        self.files.seen = None;
        self.files.stuck = true;
    }

    /// An account went: nothing of its files stays in memory.
    pub(crate) fn files_account_gone(&mut self, account: &str) {
        let f = &mut self.files;
        f.texts.clear();
        f.texts_bytes = 0;
        f.excerpts = Default::default();
        f.asked = Asked::default();
        f.passed.retain(|(a, _), _| a != account);
        f.sizes.retain(|(a, _), _| a != account);
        f.counted.retain(|(a, _), _| a != account);
        f.moved.retain(|(a, _)| a != account);
        for set in [&mut f.wanted, &mut f.left_out] {
            set.retain(|(a, _)| a != account);
        }
        f.let_go.retain(|(a, _)| a != account);
        if let Some(ix) = self.index.as_mut() {
            ix.inside.retain(|(a, _), _| a != account);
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
        self.files.counted.clear();
        self.files.moved.clear();
        self.files.looked = 0;
        self.files.texts.clear();
        self.files.texts_bytes = 0;
        self.files.excerpts = Default::default();
        self.files.asked = Asked::default();
        self.files.wanted.clear();
        self.files.left_out.clear();
        self.files.cleared = on;
        if on {
            return;
        }
        self.files.shared.stop.store(true, Ordering::Relaxed);
        if let Some(ix) = self.index.as_mut()
            && !std::mem::take(&mut ix.inside).is_empty()
        {
            // What only the files answered isn't an answer any more.
            ix.answer = None;
            self.search_pending = self.search.is_some();
        }
        self.files.let_go.clear();
        // Without a lane (the command line), here.
        if !self.search_pace.lane
            && let Some(store) = self.store.clone().filter(|s| !s.only_reads())
        {
            self.files.cleared = true;
            for (a, f) in self.every_folder() {
                if let Err(e) = store.forget_files(&a, &f) {
                    log::warn!("what the files of {a}/{f} say couldn't be let go of: {e}");
                }
            }
        }
    }

    /// A folder's kept words, for the search that is to join it: asked of the lane when the search's
    /// own lane didn't look for them, read here without one.
    pub(super) fn load_inside(&mut self, ix: &mut SearchIndex, account: &str, folder: &str) {
        let k = (account.to_string(), folder.to_string());
        if !ix.words || !self.prefs.search_in_files || ix.looked_inside.contains(&k) {
            return;
        }
        ix.looked_inside.insert(k.clone());
        if self.files_lane() {
            self.files.wanted.insert(k);
        } else if let Some(i) = self.store.as_ref().and_then(|s| load(s, account, folder)) {
            self.hold_inside(ix, k, i);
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
    /// call, their texts gone through on the lane when there's one (one may be a million
    /// characters). Whether some are left.
    pub fn find_excerpts(&mut self, messages: &[Arc<Summary>]) -> bool {
        let Some((q, _)) = self.search.clone() else { return false };
        if self.files.excerpts.0 != q {
            self.files.excerpts = (q.clone(), HashMap::new());
        }
        let lane = self.files_lane();
        if lane && self.files.task == Some(Task::Excerpts) && self.files.shared.is_out() {
            return true;
        }
        let query = self.search_query(&q);
        let wanted: Vec<Arc<Summary>> = messages.iter().filter(|m| self.excerpt_wanted(m)).cloned().collect();
        let mut asked = Asked { query: q, messages: Vec::new() };
        let mut done = 0;
        for m in wanted.iter().take(EXCERPTS_A_CALL) {
            let terms = asked_of_files(&query, |t| self.says_itself(m, t));
            if lane && !terms.is_empty() {
                asked.messages.push((m.key.clone(), terms));
                continue;
            }
            let files = if terms.is_empty() { None } else { self.files_said(&m.key) };
            self.files.excerpts.1.insert(m.key.clone(), files.and_then(|files| file_excerpt(&terms, &files)));
            done += 1;
        }
        self.files.asked = asked;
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
