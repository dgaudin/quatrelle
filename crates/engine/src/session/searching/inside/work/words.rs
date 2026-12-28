// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder's words as they're put together, and when they're written.
//!
//! They're one file, written again whole each time, so not at every message: once those come since
//! are a share of those in it ([`Words::due`]). Whatever a folder holds, what is written on the way
//! is then so many times its last file at most, where a fixed number of messages would cost the
//! square of its size. What came since is in the texts, message by message, and joins the words as
//! they're read back ([`kept_words`]).

use std::collections::HashSet;

use quatrelle_mime as mime;
use quatrelle_model::MessageKey;
use quatrelle_model::search::{FileText, FolderIndex};
use quatrelle_store::Store;

/// The words are written when at least so many messages came or went, or when that long after the
/// last time (seconds) any did.
pub(super) const WORTH_WRITING: usize = 50;
pub(super) const WRITTEN_EVERY: i64 = 3600;
/// As a folder is read, they're written once those read since are this share of those written: a
/// quarter, five times the last file in all.
pub(super) const AS_READ: usize = 4;
/// Stopped before the folder's end, they're written for fewer: a search may come at once, in this
/// run or the next.
pub(super) const STOPPED: usize = 16;
/// Messages not in the words kept whose texts are read for a search, and their bytes: enough for
/// what a reading stopped leaves of a folder of 32,000 ([`STOPPED`]).
const TOPPED_UP: usize = 2_000;
const HELD_BYTES: usize = 32 << 20;
/// Different words indexed of one message's files, and of a folder's: past the second, only the
/// words the folder has already are added. Without them, some hundred files of words found
/// nowhere else fill the memory at each search. What's left out is counted, and said in the
/// options.
const WORDS_A_MESSAGE: usize = 3_000;
const WORDS_A_FOLDER: usize = 1_000_000;

/// A folder's words, and when its newest message is from (once gone through; before, when they were
/// written: it's being read, and the folders read first are those looked for most).
pub(in super::super) struct KeptWords {
    pub(in super::super) index: FolderIndex,
    pub(in super::super) newest: i64,
}

/// A folder's words being put together.
pub(super) struct Words {
    pub(super) index: FolderIndex,
    /// Messages come or gone since they were written, and those in them then.
    pub(super) new: usize,
    written: usize,
    /// Bytes of text in since.
    held: usize,
    /// Messages in them when the search was last given them, and whether some went before.
    given: usize,
    less: bool,
}

impl Words {
    /// Those a file had, less the messages `gone` since.
    pub(super) fn of(index: FolderIndex, gone: usize) -> Words {
        let given = index.keys.len();
        Words { index, new: gone, written: given.saturating_add(gone), held: 0, given, less: gone > 0 }
    }

    pub(super) fn add(&mut self, key: &MessageKey, files: &[FileText]) {
        let doc = self.index.push(key.clone(), mime::FILES_RULE);
        // Said apart: a message whose files say nothing has no text to read again.
        self.index.index.add(doc, "");
        let (mut left, mut whole) = (WORDS_A_MESSAGE, true);
        for f in files {
            let all;
            (left, all) = self.index.index.add_within(doc, &f.text, left, WORDS_A_FOLDER);
            whole &= all;
            self.held = self.held.saturating_add(f.text.len());
        }
        // (A sum isn't needed of files: it says that some of their words were left out.)
        self.index.sums.resize(doc as usize, 0);
        self.index.sums.push(u64::from(!whole));
        self.new = self.new.saturating_add(1);
    }

    /// Whether enough changed for them to be written again: a `share` of those written, fifty at
    /// least.
    pub(super) fn due(&self, share: usize) -> bool {
        self.new >= WORTH_WRITING.max(self.written.checked_div(share).unwrap_or(0))
    }

    /// Whether they're to be written as they come: enough changed, or as much text waits as a
    /// search takes back ([`kept_words`]), past which what was read would be found by no one.
    pub(super) fn full(&self, share: usize) -> bool {
        self.due(share) || self.held >= HELD_BYTES
    }

    /// [`Words::full`] once the reading stops: a search takes back so many messages too.
    pub(super) fn left_over(&self, share: usize) -> bool {
        self.full(share) || self.new >= TOPPED_UP
    }

    /// Whether the search wasn't given all there is.
    pub(super) fn has_more(&self) -> bool {
        self.less || self.index.keys.len() > self.given
    }

    /// The search is given them: whether some went since the last time.
    pub(super) fn given(&mut self) -> bool {
        self.given = self.index.keys.len();
        std::mem::take(&mut self.less)
    }

    /// The file they're written as, at `now`.
    pub(super) fn file(&mut self, now: i64) -> Vec<u8> {
        (self.new, self.held, self.written) = (0, 0, self.index.keys.len());
        self.index.stamp = u64::try_from(now).unwrap_or(0);
        self.index.to_bytes()
    }

    /// When they were written (0: never).
    pub(super) fn when(&self) -> i64 {
        i64::try_from(self.index.stamp).unwrap_or(0)
    }

    pub(super) fn cut(&self) -> usize {
        self.index.sums.iter().filter(|s| **s != 0).count()
    }
}

/// A folder's words as they were kept, and those of the messages read since; `None` when nothing
/// was read there.
pub(in super::super) fn kept_words(store: &Store, account: &str, folder: &str) -> Option<KeptWords> {
    let bytes = store.load_files_index(account, folder);
    let kept = bytes.as_deref().and_then(|b| FolderIndex::from_bytes(account, folder, b));
    if bytes.is_some() && kept.is_none() {
        log::warn!("the words of the files of {account}/{folder} can't be read: they're put together again");
        store.forget_files_pass(account, folder);
    }
    let pass = store.load_files_pass(account, folder);
    let mut words = Words::of(kept.unwrap_or_else(|| FolderIndex::new(0)), 0);
    let have: HashSet<(u32, u32)> = words.index.keys.iter().map(|k| (k.validity, k.uid)).collect();
    let mut since: Vec<(u32, u32)> = store.files_read(account, folder).into_iter().filter(|k| !have.contains(k)).collect();
    since.sort_unstable_by(|a, b| b.cmp(a));
    for (validity, uid) in since.into_iter().take(TOPPED_UP) {
        if words.held >= HELD_BYTES {
            break;
        }
        let key = MessageKey { account: account.to_string(), folder: folder.to_string(), validity, uid };
        if let Some(k) = store.load_files_text(&key).filter(|k| k.rule == mime::FILES_RULE) {
            words.add(&key, &k.files);
        }
    }
    let newest = pass.map_or_else(|| words.when(), |p| p.newest);
    (!words.index.keys.is_empty()).then_some(KeptWords { index: words.index, newest })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages read one after the other into one folder: how often its words are written, and
    /// what that comes to beside the last file (in messages, a file being as big as those in it).
    fn written(share: usize, messages: usize) -> (usize, f64) {
        let mut w = Words::of(FolderIndex::new(0), 0);
        let (mut times, mut all) = (0usize, 0usize);
        for n in 1..=messages {
            w.new += 1;
            if w.due(share) {
                (w.new, w.written) = (0, n);
                times += 1;
                all += n;
            }
        }
        (times, all as f64 / messages as f64)
    }

    /// What is written stays in proportion to the folder, however big: it doesn't grow as its square.
    #[test]
    fn what_is_written_is_in_proportion_to_the_folder() {
        for n in [1_000, 10_000, 100_000, 1_000_000] {
            let (times, all) = written(AS_READ, n);
            assert!(all <= 1.0 + AS_READ as f64 + 0.5, "{n}: {all} times the folder, in {times}");
            assert!(times < 60, "{n}: {times}");
            assert!(written(STOPPED, n).1 <= 1.0 + STOPPED as f64 + 0.5, "{n}");
        }
        assert_eq!(written(AS_READ, 49).0, 0);
        assert_eq!(written(AS_READ, 50).0, 1);
    }
}
