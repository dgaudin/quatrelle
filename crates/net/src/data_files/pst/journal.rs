// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An import that is followed, can be stopped and gone on with: its journal (`import.json`, an
//! account document) notes the data file and, folder by folder, the items dealt with. It is
//! written after each page of mail (and each folder, when enough came in since), after the lists
//! and the contacts and calendar, so a quit or a crash leaves at most items written but not
//! noted; going on, each of those is known as it comes in again (`out/lists.rs`), so nothing comes
//! in twice, and what came in those folders some other way stays.

use std::time::{Duration, Instant};

use quatrelle_model::{
    IMPORT_DOC, IMPORT_FILE_CHANGED, IMPORT_NO_JOURNAL, IMPORT_PIM_DOC, ImportJournal, ImportedFolder, MAX_IMPORT_FOLDERS, MAX_IMPORT_IDS,
};

use super::out::Counts;
use super::*;

/// A folder's end writes the journal when this many items were dealt with since it was written…
const FOLDER_ITEMS: usize = 512;
/// …or this long has passed.
const FOLDER_WAIT: Duration = Duration::from_secs(2);

/// How an import is run.
#[derive(Clone, Copy, Default)]
pub struct Run<'a> {
    /// Asked before each item: true ends the import there, what came in kept.
    pub stop: Option<&'a (dyn Fn() -> bool + 'a)>,
    /// Go on with the account's import, from its journal, instead of starting one.
    pub resume: bool,
    /// Going on with a file that isn't the one the import began with (another size or date):
    /// bring in what the journal doesn't have, instead of ending with [`IMPORT_FILE_CHANGED`].
    pub allow_changed: bool,
}

/// How far an import has come.
#[derive(Clone, Copy, Debug)]
pub struct Progress<'a> {
    pub messages: usize,
    /// The messages of the folders that are imported; `None` when their counts can't be read.
    pub total: Option<usize>,
    /// The folder being read (its path in the account).
    pub folder: &'a str,
}

/// Who is told how far the import has come.
pub(super) enum Tell<'a> {
    /// The messages in so far, every so often.
    Count(&'a mut dyn FnMut(usize)),
    /// The same with the total and the folder, and at each folder begun.
    Full(&'a mut dyn FnMut(&Progress<'_>)),
}

/// An import's journal as it is kept while the import runs.
#[derive(Default)]
pub(super) struct Log {
    /// The journal; none (no path) for what is written without one (a test's own `Out`).
    journal: ImportJournal,
    /// Where each folder of the data file is in the journal, by its node.
    at: HashMap<u32, usize>,
    /// The items an earlier run dealt with, by folder node (sorted).
    before: HashMap<u32, Vec<u32>>,
    /// Folders an earlier run began, met again: their node and next number. Their list is
    /// opened again only when a message comes for it.
    pub(super) resumed: HashMap<String, (u32, u32)>,
    /// Folders the account has that the journal doesn't: made by the user, or by a run after
    /// the journal was last written. They are out of the way while the file's folders are made
    /// (one the file has is made again, its list from the start), and back at the end.
    aside: Vec<Folder>,
    /// Item ids in the journal.
    held: usize,
    /// Items dealt with since the journal was written, and when it was.
    since: usize,
    written: Option<Instant>,
    /// No longer written: it would be past its caps, or a batch of mail couldn't be written (its
    /// items are noted, so the journal as it was last written is the one to go on from).
    pub(super) off: bool,
}

/// A file's size and when it was last changed (milliseconds since 1970).
fn stamp(path: &Path) -> io::Result<(u64, i64)> {
    let meta = std::fs::metadata(path)?;
    let modified = meta.modified()?.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    Ok((meta.len(), modified))
}

/// The number in the id an import by 1.14 or before gave a contact, calendar item, note or task of `account`.
fn pim_number(uid: &str, account: &str) -> Option<usize> {
    uid.strip_prefix("pst-")?.strip_prefix(account)?.strip_prefix('-')?.strip_suffix("@quatrelle.invalid")?.parse().ok()
}

impl Log {
    fn on(&self) -> bool {
        self.journal.is_some()
    }

    /// The folders set aside while the file's are made.
    pub(super) fn aside(&self) -> &[Folder] {
        &self.aside
    }

    /// The folder the data file's folder `node` became in an earlier run, and its next number.
    fn folder_before(&self, node: u32) -> Option<(String, u32)> {
        let f = self.journal.folders.get(*self.at.get(&node)?)?;
        (self.before.contains_key(&node) && !f.path.is_empty()).then(|| (f.path.clone(), f.uid_next.max(1)))
    }

    /// The journal's entry for the data file's folder `node`, made when it has none.
    fn entry(&mut self, node: u32, path: &str) -> Option<&mut ImportedFolder> {
        let at = match self.at.get(&node) {
            Some(at) => *at,
            None => {
                if self.journal.folders.len() >= MAX_IMPORT_FOLDERS {
                    self.off = true;
                    return None;
                }
                self.journal.folders.push(ImportedFolder { node, path: path.to_string(), uid_next: 1, ids: Vec::new() });
                let at = self.journal.folders.len().saturating_sub(1);
                self.at.insert(node, at);
                at
            }
        };
        self.journal.folders.get_mut(at)
    }

    /// Item `id` of the folder `node` is dealt with.
    fn note(&mut self, node: u32, id: u32) {
        if !self.on() || self.off {
            return;
        }
        if self.held >= MAX_IMPORT_IDS {
            log::warn!("import: more items than its journal notes ({MAX_IMPORT_IDS}); stopped from here, it starts over from there");
            self.off = true;
            return;
        }
        if let Some(f) = self.entry(node, "") {
            f.ids.push(id);
            self.held = self.held.saturating_add(1);
            self.since = self.since.saturating_add(1);
        }
    }

    fn set_next(&mut self, node: Option<u32>, uid_next: u32) {
        if let Some(f) = node.and_then(|n| self.at.get(&n)).and_then(|at| self.journal.folders.get_mut(*at)) {
            f.uid_next = uid_next;
        }
    }
}

impl<'a> Out<'a> {
    /// Told in full how far the import has come.
    pub(super) fn watched(store: &'a Store, account: &'a str, tell: Tell<'a>, run: Run<'a>) -> Out<'a> {
        let mut out = Out::told(store, account, tell);
        out.stop = run.stop;
        out
    }

    /// Begin the journal of the import of the data file at `path`: a new one, or the account's,
    /// with what an earlier run wrote taken up again.
    pub(super) fn begin(&mut self, path: &Path, run: &Run<'_>) -> Result<(), String> {
        let now = stamp(path);
        // What an earlier run brought in that the session hasn't taken in: written with what comes now, never over.
        self.pim = self.store.load_account_doc(self.account, IMPORT_PIM_DOC).map_err(|e| e.to_string())?;
        self.there.add(&self.pim);
        // The account's own, only read: they are the session's to write. One that can't be read says nothing is there
        // already; the session looks again as it takes in what came.
        let own: Pim = self.store.load_account_doc_strict(self.account, PIM_DOC).unwrap_or_else(|e| {
            log::warn!("import: the account's calendar and contacts couldn't be read: {e}");
            Pim::default()
        });
        self.there.add(&own);
        if !run.resume {
            let (size, modified) = now.unwrap_or_default();
            self.log.journal = ImportJournal { path: path.to_string_lossy().into_owned(), size, modified, ..Default::default() };
            return Ok(());
        }
        // A damaged journal was set aside as it was read, and reads as none.
        let mut journal: ImportJournal = self.store.load_account_doc(self.account, IMPORT_DOC).map_err(|e| e.to_string())?;
        if !journal.is_some() {
            return Err(IMPORT_NO_JOURNAL.into());
        }
        let (size, modified) = now.map_err(|e| format!("the data file can't be read ({e})"))?;
        if (size, modified) != (journal.size, journal.modified) && !run.allow_changed {
            return Err(IMPORT_FILE_CHANGED.into());
        }
        let noted: std::collections::HashSet<&str> = journal.folders.iter().map(|f| f.path.as_str()).collect();
        let (folders, aside) =
            self.store.load_folders(self.account).map_err(|e| e.to_string())?.into_iter().partition(|f| noted.contains(f.path.as_str()));
        (self.folders, self.log.aside) = (folders, aside);
        let Counts { contacts, events, notes, tasks } = &mut self.brought;
        (*contacts, *events, *notes, *tasks) = (journal.contacts, journal.events, journal.notes, journal.tasks);
        self.pim_files = journal.pim_files;
        self.begun_before(&journal, own);
        (self.imported, self.skipped) = (journal.messages, journal.skipped);
        for (at, f) in journal.folders.iter_mut().enumerate() {
            f.ids.sort_unstable();
            f.ids.dedup();
            if let std::collections::hash_map::Entry::Vacant(e) = self.log.at.entry(f.node) {
                e.insert(at);
                self.log.before.insert(f.node, f.ids.clone());
            }
        }
        self.log.held = journal.ids();
        journal.path = path.to_string_lossy().into_owned();
        (journal.size, journal.modified, journal.finished) = (size, modified, false);
        self.log.journal = journal;
        Ok(())
    }

    /// An import begun by 1.14 or before, going on: it wrote its contacts, calendar items, notes and tasks among the
    /// account's `own`. Those its journal notes are counted from there; those it doesn't come in again, and are known
    /// by what they are, under a number at or past the journal's.
    fn begun_before(&mut self, journal: &ImportJournal, own: Pim) {
        let (account, next) = (self.account, journal.pim_next);
        let number = |uid: &str| pim_number(uid, account);
        let late = |uid: &str| number(uid).is_some_and(|n| n >= next);
        for e in own.events.iter().filter(|e| e.event.recurrence_id.is_none() && late(&e.event.uid)) {
            self.there.add_unnamed(&Pim { events: vec![e.clone()], ..Default::default() });
        }
        for c in own.cards.iter().filter(|c| late(&c.card.uid)) {
            self.there.add_unnamed(&Pim { cards: vec![c.clone()], ..Default::default() });
        }
        for n in own.notes.iter().filter(|n| late(&n.note.uid)) {
            self.there.add_unnamed(&Pim { notes: vec![n.clone()], ..Default::default() });
        }
        for t in own.tasks.iter().filter(|t| late(&t.task.uid)) {
            self.there.add_unnamed(&Pim { tasks: vec![t.clone()], ..Default::default() });
        }
        if next > 0 && self.brought.none() {
            let noted = |uid: &str| number(uid).is_some_and(|n| n < next);
            let mut before = own;
            before.events.truncate(journal.pim_events);
            before.cards.retain(|c| noted(&c.card.uid));
            before.notes.retain(|n| noted(&n.note.uid));
            before.tasks.retain(|t| noted(&t.task.uid));
            self.brought.add(&before);
        }
    }

    /// The file's folders are about to be read, `total` messages in those that are imported:
    /// the journal is written a first time (an import cut short before its first page can be
    /// gone on with), and the count told.
    pub(super) fn started(&mut self, total: Option<usize>) {
        self.total = total;
        if self.log.on() {
            self.log.journal.total = total;
            self.write_journal(false);
        }
        self.tell(true);
    }

    /// Whether the import was asked to stop (asked before each item).
    pub(super) fn stop(&mut self) -> bool {
        if !self.stopped && self.stop.is_some_and(|asked| asked()) {
            self.stopped = true;
        }
        self.stopped
    }

    /// Whether an earlier run dealt with item `id` of the data file's folder `node`.
    pub(super) fn seen(&self, node: u32, id: u32) -> bool {
        self.log.before.get(&node).is_some_and(|ids| ids.binary_search(&id).is_ok())
    }

    /// Item `id` of the data file's folder `node` is dealt with: noted, and the journal written
    /// when a page of mail went out with it.
    pub(super) fn item_done(&mut self, node: u32, id: u32) {
        self.log.note(node, id);
        if std::mem::take(&mut self.page_out) {
            self.checkpoint();
        }
    }

    /// A folder is read to its end: the journal is written when enough came in since it was.
    pub(super) fn folder_done(&mut self) {
        if self.log.since >= FOLDER_ITEMS || (self.log.since > 0 && self.log.written.is_none_or(|t| t.elapsed() >= FOLDER_WAIT)) {
            self.checkpoint();
        }
    }

    /// The folder for the data file's folder `node`, named `name` under `parent`: the one an
    /// earlier run made for it, or a new one.
    pub(super) fn folder_for(&mut self, node: u32, parent: Option<&str>, name: &str) -> String {
        let path = match self.log.folder_before(node) {
            Some((path, next)) => {
                if self.folders.iter().any(|f| f.path == path) {
                    self.log.resumed.insert(path.clone(), (node, next));
                } else {
                    // Its list was written, the folder list not yet: the folder is made again.
                    let role = self.role_for(parent, &self.clean(name));
                    self.push_folder(&path, role);
                    self.open_list(&path, Some(node), next);
                }
                path
            }
            None => {
                let path = self.add_folder(parent, name);
                if let Some(st) = self.states.get_mut(&path) {
                    st.node = Some(node);
                }
                if self.log.on() {
                    self.log.entry(node, &path);
                }
                path
            }
        };
        self.folder_now.clone_from(&path);
        self.tell(true);
        path
    }

    /// Say how far the import has come (`folder`: a folder was begun, told only to who follows
    /// them).
    pub(super) fn tell(&mut self, folder: bool) {
        match &mut self.tell {
            Tell::Count(f) if !folder => f(self.imported),
            Tell::Count(_) => {}
            Tell::Full(f) => f(&Progress { messages: self.imported, total: self.total, folder: &self.folder_now }),
        }
    }

    /// Everything read so far kept: the mail and the lists of the folders being read, the
    /// contacts and calendar, then the journal, then the folder list.
    pub(super) fn checkpoint(&mut self) {
        if !self.log.on() {
            return;
        }
        self.flush();
        let mut kept = true;
        let paths: Vec<String> = self.states.keys().cloned().collect();
        for path in paths {
            if !self.list_out(&path) {
                kept = false;
            } else if let Some(st) = self.states.get(&path) {
                self.log.set_next(st.node, st.uid_next);
            }
        }
        if self.pim_changed
            && let Err(e) = self.save_pim()
        {
            log::warn!("import: {e}");
            kept = false;
        }
        // What couldn't be kept isn't noted as kept: the journal stays as it was.
        if kept {
            self.write_journal(false);
        }
        if let Err(e) = self.store.save_folders(self.account, &self.all_folders()) {
            log::warn!("import: {e}");
        }
    }

    /// The folders set aside while the file's were made come back, those not made again.
    pub(super) fn folders_back(&mut self) {
        self.folders = self.all_folders();
        self.log.aside.clear();
    }

    /// A folder's list is finished: its next number, for the journal.
    pub(super) fn closed(&mut self, node: Option<u32>, uid_next: u32) {
        self.log.set_next(node, uid_next);
    }

    /// Write the journal as it stands (`finished`: the whole file was read).
    pub(super) fn write_journal(&mut self, finished: bool) {
        if !self.log.on() || self.log.off {
            return;
        }
        let j = &mut self.log.journal;
        (j.messages, j.skipped, j.pim_files, j.finished) = (self.imported, self.skipped, self.pim_files, finished);
        (j.contacts, j.events, j.notes, j.tasks) = (self.brought.contacts, self.brought.events, self.brought.notes, self.brought.tasks);
        for f in &mut j.folders {
            f.ids.sort_unstable();
        }
        if !j.fits() {
            self.log.off = true;
            return;
        }
        match self.store.save_account_doc(self.account, IMPORT_DOC, &self.log.journal) {
            Ok(()) => (self.log.since, self.log.written) = (0, Some(Instant::now())),
            Err(e) => log::warn!("import: its journal could not be written: {e}"),
        }
    }
}
