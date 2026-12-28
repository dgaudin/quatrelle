// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How many messages have files to read, and what is read first: the Inbox, then the folders with
//! the newest mail.
//!
//! Counted folder by folder, off the window's thread: a folder that didn't change since its files
//! were all read is told by what was kept of it, another by its list. The session keeps the counts
//! while the folders' lists stay the same ([`Counted::version`]).

use super::*;

/// The messages of a folder that have files, and their source on this computer: how many, and how
/// many were read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in super::super) struct Counted {
    /// Its list's version then ([`Store::folder_version`]).
    pub(in super::super) version: u64,
    pub(in super::super) read: usize,
    pub(in super::super) of: usize,
    /// When its newest message is from.
    pub(in super::super) newest: i64,
}

impl One<'_> {
    /// The folder counted, from its list when nothing else tells.
    pub(super) fn count(&self) -> Counted {
        let version = self.store().folder_version(self.account, self.folder);
        if let Some(known) = self.item.counted.filter(|c| c.version == version) {
            return known;
        }
        let read = self.store().files_read(self.account, self.folder);
        let last = self.store().load_files_pass(self.account, self.folder);
        if let Some(p) = last.filter(|p| p.rule == mime::FILES_RULE && p.version == version) {
            // Gone through to its end: the messages that couldn't be read aren't counted.
            return Counted { version, read: read.len(), of: read.len(), newest: p.newest };
        }
        let Ok(list) = self.store().load_folder(self.account, self.folder) else { return Counted { version, ..Default::default() } };
        let here = self.sources(list.validity);
        let mut counted = Counted { version, newest: newest(&list), ..Default::default() };
        for m in list.messages.iter().filter(|m| readable(m, list.validity, &here)) {
            counted.of += 1;
            counted.read += usize::from(read.contains(&(m.key.validity, m.key.uid)));
        }
        counted
    }

    /// The numbers of the folder's messages whose source is on this computer.
    pub(super) fn sources(&self, validity: u32) -> HashSet<u32> {
        self.store().cached_bodies(self.account, self.folder, validity).into_iter().collect()
    }
}

/// Whether a message has files, and its source `here`.
pub(super) fn readable(m: &Summary, validity: u32, here: &HashSet<u32>) -> bool {
    m.has_attachments && m.key.validity == validity && here.contains(&m.key.uid)
}

/// When a folder's newest message is from.
pub(super) fn newest(list: &FolderState) -> i64 {
    list.messages.iter().map(|m| m.date).max().unwrap_or(0)
}

/// The folders in the order they're read in: one an earlier run stopped at first (`noted`: its
/// note is there until those messages are read), then the Inbox, then those with the newest mail.
pub(super) fn in_order(mut folders: Vec<(&Item, Counted)>, noted: impl Fn(&Item) -> bool) -> Vec<&Item> {
    folders.sort_by_key(|(i, c)| (!noted(i), !i.inbox, std::cmp::Reverse(c.newest)));
    folders.into_iter().map(|(i, _)| i).collect()
}
