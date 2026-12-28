// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: how far the reading of the files attached is, for the options and for the search
//! it leaves incomplete.
//!
//! Counted on the files' lane, folder by folder, once in a run, then as the reading goes; a folder
//! whose list changed since is counted again only while somebody is told ([`Session::files_told`]),
//! a minute apart at least. Nothing is counted on the window's thread: it adds the folders up.

use super::*;

/// Seconds before the folders that changed since they were counted are counted again.
const COUNT_AGAIN: i64 = 60;

/// What the reading of the files is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesStep {
    /// Some are to be read, once nobody has been at the window for [`FILES_AFTER_IDLE`] seconds.
    Waiting,
    Reading,
    /// Those of every message kept on this computer were read.
    Done,
    /// Stopped on a message for the rest of this run.
    Stopped,
}

impl FilesStep {
    /// Its name for `search.files`.
    pub(crate) fn code(self) -> &'static str {
        match self {
            FilesStep::Waiting => "waiting",
            FilesStep::Reading => "reading",
            FilesStep::Done => "done",
            FilesStep::Stopped => "stopped",
        }
    }
}

/// What a search can't be told of the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesUnsearched {
    /// They aren't searched, and the search asks for them by name (`infile:`).
    Off,
    /// Those of so many messages aren't read yet, where it looks.
    Unread(usize),
}

impl Session {
    /// What the reading of the files is at, and how many messages with files on this computer were
    /// read, of how many (`None` until they're counted).
    pub fn files_progress(&self) -> (FilesStep, Option<(usize, usize)>) {
        let counted = self.files_counted(self.files_folders());
        let reading = self.files.task == Some(Task::Read) && self.files.shared.is_out() && !self.files.shared.stop.load(Ordering::Relaxed);
        let step = if self.files.stuck {
            FilesStep::Stopped
        } else if reading {
            FilesStep::Reading
        } else if counted.is_some_and(|(read, of)| read >= of) {
            FilesStep::Done
        } else {
            FilesStep::Waiting
        };
        (step, counted)
    }

    /// The messages of these folders with files on this computer: how many were read, of how
    /// many; `None` when a folder wasn't counted.
    fn files_counted(&self, folders: Vec<(String, String)>) -> Option<(usize, usize)> {
        let mut sum = (0usize, 0usize);
        for k in folders {
            let c = self.files.counted.get(&k)?;
            sum = (sum.0.saturating_add(c.read), sum.1.saturating_add(c.of));
        }
        Some(sum)
    }

    /// What the search on screen can't be told of the files: they aren't searched while it asks
    /// for them by name, or some of the folders it looks in aren't read yet.
    pub fn files_unsearched(&self) -> Option<FilesUnsearched> {
        let (q, scope) = self.search.as_ref()?;
        if !self.files_lane() {
            return None;
        }
        if !self.prefs.search_in_files {
            return self.search_names_files().then_some(FilesUnsearched::Off);
        }
        if !self.search_names_files() && asked_of_files(&Query::parse(q), |_| false).is_empty() {
            return None;
        }
        let looked: HashSet<(String, String)> = self.scope_folders(*scope).into_iter().collect();
        let folders = self.files_folders().into_iter().filter(|k| looked.contains(k)).collect();
        let (read, of) = self.files_counted(folders)?;
        Some(of.saturating_sub(read)).filter(|n| *n > 0).map(FilesUnsearched::Unread)
    }

    /// Whether the search on screen asks what the files say by name (`infile:`).
    pub fn search_names_files(&self) -> bool {
        self.search.as_ref().is_some_and(|(q, _)| Query::parse(q).asks_files())
    }

    /// Whether the window waits for the files' lane to come back: the search has something to be
    /// given, or the options to be told.
    pub fn files_awaited(&self) -> bool {
        self.files.shared.is_out() && (self.files.task != Some(Task::Read) || self.files.shared.stop.load(Ordering::Relaxed))
    }

    /// As Quatrelle closes: the reading stops where it is, what was read is written. Whether it's
    /// still at it.
    pub fn files_closing(&mut self) -> bool {
        self.files.shared.stop.store(true, Ordering::Relaxed);
        self.files.shared.is_out()
    }

    /// What isn't found of the files read: the folders whose words are left out of the search for
    /// the memory they'd take, and the messages with more words than are kept.
    pub fn files_left_out(&self) -> (usize, usize) {
        let cut = self.files.passed.values().map(|(p, _)| p.cut).fold(0, usize::saturating_add);
        (self.files.left_out.len(), cut)
    }

    /// Bytes what was read of the files takes; `None` until it's measured
    /// ([`Session::measure_files`]).
    pub fn files_kept_size(&self) -> Option<u64> {
        self.files_folders().iter().map(|k| self.files.sizes.get(k)).sum()
    }

    /// Have what was read of the files measured and counted on the lane, where it isn't yet; and
    /// how many of the folders were gone through in this run, of how many.
    pub fn measure_files(&mut self) -> (usize, usize) {
        self.files.measure = self.files_to_measure();
        let folders = self.files_folders();
        (folders.iter().filter(|k| self.files.passed.contains_key(k)).count(), folders.len())
    }

    /// Whether the options have something to ask ([`Session::measure_files`]).
    pub fn files_to_measure(&self) -> bool {
        self.files_lane() && self.files_folders().iter().any(|k| self.files_unknown(k))
    }

    /// Whether a folder wasn't measured or counted, or was and changed a while ago.
    fn files_unknown(&self, k: &(String, String)) -> bool {
        !self.files.sizes.contains_key(k)
            || self.prefs.search_in_files
                && (!self.files.counted.contains_key(k)
                    || self.files.moved.contains(k) && self.clock.now.saturating_sub(self.files.told).abs() >= COUNT_AGAIN)
    }

    /// The options, or the search on screen, are to say how far the reading is: asked when the
    /// lane is free. The folders to measure and count for it.
    pub(super) fn files_told(&mut self) -> Vec<(String, String)> {
        // (Looked at once a second for the search: this is asked at every frame.)
        let searched = self.prefs.search_in_files && self.search.is_some() && self.files.asked_told != self.clock.now;
        if !std::mem::take(&mut self.files.measure) && !searched {
            return Vec::new();
        }
        self.files.asked_told = self.clock.now;
        let unknown: Vec<(String, String)> = self.files_folders().into_iter().filter(|k| self.files_unknown(k)).collect();
        if unknown.iter().any(|k| self.files.moved.contains(k)) {
            self.files.told = self.clock.now;
        }
        unknown
    }

    /// A folder's messages changed: it's to be counted again.
    pub(crate) fn files_folder_moved(&mut self, account: &str, folder: &str) {
        let k = (account.to_string(), folder.to_string());
        if self.files.counted.contains_key(&k) {
            self.files.moved.insert(k);
        }
    }
}
