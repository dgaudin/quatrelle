// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The lists of the folders an import writes in. It may not be alone there: a POP account gone on with after a
//! stop downloads its mail in the same Inbox, and the user files messages in it. So each list is changed at the
//! account's turn ([`lists`]), from what the disk has then, and all of it that the import didn't write stays; the
//! numbers it gives in between are set aside, and nobody else gives them.

use std::collections::HashSet;

use quatrelle_model::Summary;
use quatrelle_store::{NumbersAside, StoreError, lists};

use super::*;

/// How many numbers are set aside at a time.
const NUMBERS: u32 = 4096;

/// A folder being read.
pub(in super::super) struct Open {
    /// The folder's node in the data file (none: a folder the file doesn't have).
    pub(in super::super) node: Option<u32>,
    /// The number its next message takes, and the first that isn't set aside for it.
    pub(in super::super) uid_next: u32,
    until: u32,
    aside: Option<NumbersAside>,
    /// Messages whose sources may not be written yet (they go to the list once they are).
    pub(super) waiting: Vec<Summary>,
    list: quatrelle_store::ListWriter,
    /// The list on the disk as it was last written here ([`Store::folder_version`]; 0: none yet).
    version: u64,
    /// The number from which on the import's journal doesn't note them, as it was opened.
    noted: u32,
    /// What the list had that the journal doesn't note, each by [`print_of`], and how many: written by a
    /// run cut short, or come there some other way. Which of the two isn't known: one that comes in again is
    /// there already, and the others stay.
    unnoted: HashMap<u64, u32>,
}

/// What tells a message from another in a folder's list, as far as an import is concerned.
fn print_of(m: &Summary) -> u64 {
    quatrelle_store::fnv64(&format!("{}\0{}\0{}\0{}", m.message_id, m.date, m.size, m.subject))
}

impl Open {
    /// The list the folder has, to go on with. The messages numbered from `noted` on aren't in the journal.
    fn of(store: &Store, account: &str, path: &str, node: Option<u32>, noted: u32) -> Result<Open, StoreError> {
        let lists = lists(account);
        let _turn = lists.hold();
        let list = store.list_writer_from(account, path)?;
        let uid_next = store.folder_next(account, path)?.1.max(list.next_number()).max(1);
        let mut unnoted = HashMap::new();
        if list.next_number() > noted {
            for m in store.load_folder(account, path)?.messages.iter().filter(|m| m.key.uid >= noted) {
                let n: &mut u32 = unnoted.entry(print_of(m)).or_default();
                *n = n.saturating_add(1);
            }
        }
        let version = store.folder_version(account, path);
        Ok(Open { node, uid_next, until: uid_next, aside: None, waiting: Vec::new(), list, version, noted, unnoted })
    }

    /// A number for the next message.
    pub(super) fn number(&mut self, store: &Store, account: &str, path: &str) -> Result<u32, StoreError> {
        if self.uid_next >= self.until {
            let lists = lists(account);
            let _turn = lists.hold();
            // Past what others filed since.
            self.uid_next = self.uid_next.max(store.folder_next(account, path)?.1);
            self.until = self.uid_next.saturating_add(NUMBERS);
            self.aside = Some(store.set_numbers_aside(account, path, self.until));
        }
        FolderState::take_uid(&mut self.uid_next, account, path)
    }

    /// The number the journal is to say its next message takes: the one it said, as long as messages it doesn't
    /// note may still come in again, to be known then. Once the folder was `read` to its end, those left are the
    /// account's own.
    pub(in super::super) fn next_noted(&self, read: bool) -> u32 {
        if !read && self.unnoted.values().any(|n| *n > 0) { self.noted.min(self.uid_next) } else { self.uid_next }
    }

    /// Whether `m` is one the list had already, not noted: it counts as that one, once.
    pub(super) fn has(&mut self, m: &Summary) -> bool {
        match self.unnoted.get_mut(&print_of(m)).filter(|n| **n > 0) {
            Some(n) => {
                *n = n.saturating_sub(1);
                true
            }
            None => false,
        }
    }

    /// The messages waiting put in the list, as it is on the disk now.
    fn write(&mut self, store: &Store, account: &str, path: &str) -> Result<(), StoreError> {
        // Nothing to add, and the folder has a list.
        if self.waiting.is_empty() && self.version != 0 {
            return Ok(());
        }
        let lists = lists(account);
        let _turn = lists.hold();
        if store.folder_version(account, path) == self.version {
            let head = FolderState { validity: 1, uid_next: self.uid_next, ..Default::default() };
            // Once this fails, what is on the disk isn't what was written here: read again next time.
            self.version = u64::MAX;
            self.list.push(store, self.waiting.clone())?;
            self.list.save(store, &head)?;
        } else {
            // Another wrote it since: filed a message, took one out, marked one.
            self.version = u64::MAX;
            let past = store.folder_next(account, path)?.1;
            let mut now = store.load_folder(account, path)?;
            let there: HashSet<u32> = now.messages.iter().map(|m| m.key.uid).collect();
            now.messages.extend(self.waiting.iter().filter(|m| !there.contains(&m.key.uid)).cloned());
            now.validity = 1;
            now.uid_next = self.uid_next.max(past);
            now.uid_next = now.free_uid(account, path)?;
            quatrelle_model::sort_newest_first(&mut now.messages);
            store.save_folder(account, path, &now)?;
            self.list = store.list_writer_from(account, path)?;
            // The next ones after all of them: the list goes on in rising numbers.
            (self.uid_next, self.until) = (now.uid_next, now.uid_next);
        }
        self.waiting.clear();
        self.version = store.folder_version(account, path);
        Ok(())
    }
}

impl Out<'_> {
    /// Go on with the list the folder `path` has, or begin one. The messages of it numbered from `noted` on
    /// aren't in the journal.
    pub(in super::super) fn open_list(&mut self, path: &str, node: Option<u32>, noted: u32) {
        match Open::of(self.store, self.account, path, node, noted) {
            Ok(open) => drop(self.states.insert(path.to_string(), open)),
            Err(e) => {
                log::warn!("import: a folder's list could not be gone on with: {e}");
                // Its messages are left out: the journal stays as it was last written.
                self.log.off = true;
            }
        }
    }

    /// Hand a folder's messages whose sources are written to its list, and keep it, with its counts. `false` when
    /// it couldn't be: they wait for the next time.
    pub(in super::super) fn list_out(&mut self, path: &str) -> bool {
        let Some(st) = self.states.get_mut(path) else { return true };
        if let Err(e) = st.write(self.store, self.account, path) {
            log::warn!("import: {e}");
            return false;
        }
        let counts = st.list.counts();
        self.written.insert(path.to_string(), st.version);
        if let Some(f) = self.folders.iter_mut().find(|f| f.path == path) {
            (f.unread, f.total) = counts;
        }
        true
    }

    /// Write a folder's list and counts, then let go of it (only the counts are needed from here).
    /// `read`: it was read to its end.
    pub(in super::super) fn save_folder(&mut self, path: &str, read: bool) {
        self.flush();
        let kept = self.list_out(path);
        let Some(st) = self.states.remove(path) else { return };
        if kept {
            self.closed(st.node, st.next_noted(read));
        } else {
            // They're in no list: the journal, as it was last written, has them come in again.
            self.imported = self.imported.saturating_sub(st.waiting.len());
            self.skipped = self.skipped.saturating_add(st.waiting.len());
            self.log.off = true;
        }
    }

    /// The counts of the folders whose lists aren't as this run wrote them: changed since, marked beside their
    /// pages, or not written by it. Read whole, so not at the account's turn.
    pub(super) fn recount(&mut self) {
        for f in &mut self.folders {
            let now = self.store.folder_version(self.account, &f.path);
            let as_written = self.written.get(&f.path) == Some(&now) && !self.store.marked_beside(self.account, &f.path);
            if !as_written && let Ok(list) = self.store.load_folder(self.account, &f.path) {
                (f.unread, f.total) = (list.unread(), u32::try_from(list.messages.len()).unwrap_or(u32::MAX));
                self.written.insert(f.path.clone(), now);
            }
        }
    }

    /// The account's folder list, written with the import's folders in it, read and written at the account's turn:
    /// the others in it are the account's, as it has them now. One of the import's that was listed and isn't any
    /// more was renamed or deleted there: it isn't back, unless mail came for it since. The list as it is now, and
    /// why it couldn't be kept.
    pub(in super::super) fn keep_folders(&mut self) -> (Vec<Folder>, Result<(), StoreError>) {
        let lists = lists(self.account);
        let _turn = lists.hold();
        // One that can't be read isn't written over.
        let mut all = match self.store.load_folders(self.account) {
            Ok(all) => all,
            Err(e) => return (self.folders.clone(), Err(e)),
        };
        for f in &self.folders {
            match all.iter_mut().find(|there| there.path == f.path) {
                Some(there) if self.written.contains_key(&f.path) => (there.unread, there.total) = (f.unread, f.total),
                Some(_) => {}
                None if self.listed.contains(&f.path) && self.store.folder_version(self.account, &f.path) == 0 => {}
                None => all.push(f.clone()),
            }
        }
        let kept = self.store.save_folders(self.account, &all);
        if kept.is_ok() {
            self.listed.extend(self.folders.iter().map(|f| f.path.clone()));
        }
        (all, kept)
    }
}
