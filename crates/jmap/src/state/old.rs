// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The numbers given before they were set aside first ([`super::counter`]): after a sync cut
//! short, one could be given again, and stand on the server for another message than the one
//! listed. Which ones can't be told from here, so what each was listed as (its Message-ID) is
//! noted once, as the account's numbering is first read by a version that sets them aside, and
//! the server is asked what one is before the first change made to it, or its first download. One
//! that is another message is let go of, and its folder listed again.

use std::collections::{BTreeSet, HashMap, HashSet};

use quatrelle_model::{MessageKey, Summary};
use quatrelle_store::{Store, StoreError, fnv64};

use super::State;
use super::counter::{Counter, Kept, NUMBERS_DOC};
use crate::{Result, VALIDITY};

/// What the numbers from before were listed as: 16 bytes each, by number.
const OLD_FILE: &str = "numbers-old.bin";
/// An entry of it: the number, its folder (a hash's low half), what it was listed as ([`mark_of`]).
const ENTRY: usize = 16;
/// What a message no list had is noted as: no message is ([`mark_of`]'s are hashes of words).
const UNKNOWN: u64 = 0;
/// The most messages shown from no list kept in mind on one run.
const SHOWN_MOST: usize = 20_000;
/// Numbers passed over when a damaged list or change hides which were given: further than any
/// connection of an earlier version went ahead of the others.
const HIDDEN: u32 = 10_000_000;

/// What tells a message from another: its Message-ID, or when it came for one that has none.
pub fn mark_of(m: &Summary) -> u64 {
    match m.message_id.trim() {
        "" => fnv64(&format!("\0{}", m.received)),
        id => fnv64(id),
    }
}

fn folder_mark(folder: &str) -> u32 {
    let [a, b, c, d, ..] = fnv64(folder).to_le_bytes();
    u32::from_le_bytes([a, b, c, d])
}

/// The numbers the account set aside. The first time, what the lists and the changes waiting
/// have: the numbering alone may be behind them; with the numbers two lists give to different
/// messages, which one was given again.
///
/// A folder list or a change that is damaged doesn't stop it (each is set aside later, by what
/// replaces it): the numbering names the folders too. One that can't be read now does.
fn numbers_kept(store: &Store, account: &str, numbered: u32, mailboxes: &[String]) -> Result<(Kept, HashSet<u32>)> {
    let kept: Kept = store.load_account_doc_strict(account, NUMBERS_DOC)?;
    if kept.upto > 0 {
        return Ok((Kept { upto: kept.upto.max(numbered), ..kept }, HashSet::new()));
    }
    let mut last = numbered;
    let mut listed: Vec<(u32, u32, u64)> = Vec::new();
    let mut hidden = false;
    let mut paths: BTreeSet<String> = mailboxes.iter().cloned().collect();
    match store.load_folders(account) {
        Ok(folders) => paths.extend(folders.into_iter().map(|f| f.path)),
        Err(StoreError::Damaged { .. }) => hidden = true,
        Err(e) => return Err(e.into()),
    }
    for path in &paths {
        let list = store.load_folder(account, path)?;
        if list.validity == VALIDITY {
            let folder = folder_mark(path);
            listed.extend(list.messages.iter().map(|m| (m.key.uid, folder, mark_of(m))));
        }
    }
    let waiting = match store.load_ops(account) {
        Err(StoreError::Damaged { .. }) => {
            hidden = true;
            Vec::new()
        }
        r => r?,
    };
    // What a change waiting names and no list has any more (the change took it off): what it was
    // listed as can't be told, whatever is shown under that number later.
    let mut unlisted: BTreeSet<(u32, u32)> = BTreeSet::new();
    for op in &waiting {
        for k in op.keys().iter().filter(|k| k.validity == VALIDITY) {
            last = last.max(k.uid);
            unlisted.insert((k.uid, folder_mark(&k.folder)));
        }
    }
    last = listed.iter().map(|(n, ..)| *n).fold(last, u32::max);
    if hidden {
        last = last.saturating_add(HIDDEN);
    }
    if last == 0 {
        return Ok((kept, HashSet::new()));
    }
    listed.sort_unstable();
    let pairs = listed.iter().zip(listed.iter().skip(1));
    let twice = pairs.filter(|((a, _, one), (b, _, other))| a == b && one != other).map(|((n, ..), _)| *n).collect();
    unlisted.retain(|(n, _)| listed.binary_search_by_key(n, |(m, ..)| *m).is_err());
    listed.extend(unlisted.into_iter().map(|(n, folder)| (n, folder, UNKNOWN)));
    listed.sort_unstable();
    let mut bytes = Vec::with_capacity(listed.len().saturating_mul(ENTRY));
    for (n, folder, mark) in listed {
        bytes.extend_from_slice(&n.to_le_bytes());
        bytes.extend_from_slice(&folder.to_le_bytes());
        bytes.extend_from_slice(&mark.to_le_bytes());
    }
    // What they were first: once the numbers are noted, this isn't made again.
    store.write_account_files(account, &[(OLD_FILE.to_string(), bytes)])?;
    let kept = Kept { upto: last, before: last };
    store.save_account_doc(account, NUMBERS_DOC, &kept)?;
    Ok((kept, twice))
}

/// What number `n` was listed as in each folder.
fn listed_as(bytes: &[u8], n: u32) -> Vec<(u32, u64)> {
    let entry = |i: usize| -> Option<(u32, u32, u64)> {
        let at = i.checked_mul(ENTRY)?;
        let (number, rest) = bytes.get(at..at.checked_add(ENTRY)?)?.split_first_chunk::<4>()?;
        let (folder, mark) = rest.split_first_chunk::<4>()?;
        Some((u32::from_le_bytes(*number), u32::from_le_bytes(*folder), u64::from_le_bytes(mark.try_into().ok()?)))
    };
    let (mut low, mut high) = (0, bytes.len() / ENTRY);
    while low < high {
        let middle = low + (high - low) / 2;
        if entry(middle).is_some_and(|(number, ..)| number < n) { low = middle + 1 } else { high = middle }
    }
    (low..).map_while(entry).take_while(|(number, ..)| *number == n).map(|(_, folder, mark)| (folder, mark)).collect()
}

impl State {
    /// Messages the server just told of and that are shown without being listed here: what a
    /// search found, a page of older mail. One numbered before numbers were set aside is then
    /// known by what it was shown as, no list saying it ([`State::checked`]).
    pub fn shown(&mut self, items: &[Summary]) {
        if self.shown.len().saturating_add(items.len()) > SHOWN_MOST {
            self.shown.clear();
        }
        let old = items.iter().filter(|m| m.key.validity == VALIDITY && m.key.uid <= self.counter.before);
        self.shown.extend(old.map(|m| (m.key.uid, mark_of(m))));
    }

    /// Of `keys`, the messages numbered before numbers were set aside, not asked about yet on
    /// this run, each with the id its number stands for: the server is to say what they are
    /// ([`State::checked`]) before anything is done with them.
    pub fn to_check(&self, keys: &[MessageKey]) -> Vec<(MessageKey, String)> {
        keys.iter()
            .filter(|k| k.validity == VALIDITY && k.uid <= self.counter.before && !self.right.contains(&k.uid))
            .filter_map(|k| Some((k.clone(), self.id(k.uid)?)))
            .collect()
    }

    /// What the server says the messages of [`State::to_check`] are ([`mark_of`], by id; one it
    /// no longer has isn't said): those that aren't what was listed are let go of. The folders
    /// they're listed in, to be listed again.
    pub fn checked(&mut self, store: &Store, account: &str, asked: &[(MessageKey, String)], said: &[(String, u64)]) -> Result<Vec<String>> {
        let old = store.account_file(account, OLD_FILE)?.unwrap_or_default();
        let said: HashMap<&str, u64> = said.iter().map(|(id, mark)| (id.as_str(), *mark)).collect();
        // As they're listed now, each folder's list read once.
        let numbers: HashSet<u32> = asked.iter().map(|(k, _)| k.uid).collect();
        let mut lists: HashMap<&str, HashMap<u32, u64>> = HashMap::new();
        for (key, _) in asked {
            if !lists.contains_key(key.folder.as_str()) {
                let list = store.load_folder(account, &key.folder)?;
                let marks = list.messages.iter().filter(|m| numbers.contains(&m.key.uid)).map(|m| (m.key.uid, mark_of(m)));
                lists.insert(&key.folder, marks.collect());
            }
        }
        let mut wrong: Vec<String> = Vec::new();
        for (key, id) in asked {
            let Some(is) = said.get(id.as_str()) else { continue };
            // Or as it was before a change took it off the list.
            let here = lists.get(key.folder.as_str()).and_then(|l| l.get(&key.uid)).copied();
            let listed = here.or_else(|| {
                let was = listed_as(&old, key.uid);
                let folder = folder_mark(&key.folder);
                let there = was.iter().find(|(f, _)| *f == folder).or_else(|| was.first().filter(|(_, m)| was.iter().all(|(_, o)| o == m)));
                there.map(|(_, mark)| *mark)
            });
            // Listed nowhere, now or then: as it was shown.
            let listed = listed.or_else(|| self.shown.get(&key.uid).copied());
            if listed.as_ref() == Some(is) {
                self.right.insert(key.uid);
                continue;
            }
            log::warn!("{account}: #{} isn't the message listed: let go of, its folder is listed again", key.uid);
            self.ids.retain(|n| n != key.uid);
            if !wrong.contains(&key.folder) {
                wrong.push(key.folder.clone());
            }
        }
        Ok(wrong)
    }

    /// Whether a list has a message whose number the numbering doesn't know (a sync cut before
    /// it was written): what changed since says nothing of it, the folder is to be listed whole.
    pub fn lost_any(&self, listed: &[Summary]) -> bool {
        listed.iter().any(|m| !self.ids.has(m.key.uid) && !self.base.as_ref().is_some_and(|b| b.ids.has(m.key.uid)))
    }

    /// The account's numbers taken from where it set them aside. Those found given twice stand
    /// for nothing any more: the folders listing them are listed whole at their next sync.
    pub(super) fn count_from(&mut self, store: &Store, account: &str) -> Result<()> {
        let mailboxes: Vec<String> = self.mailboxes.keys().cloned().collect();
        let (kept, twice) = numbers_kept(store, account, self.next, &mailboxes)?;
        if !twice.is_empty() {
            log::warn!("{account}: {} numbers were given to two messages: let go of, their folders are listed again", twice.len());
            self.ids.retain(|n| !twice.contains(&n));
        }
        self.counter = Counter::of(store, account, kept);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Entries are found by number, each folder's; a file cut short or damaged finds less, or
    /// nothing.
    #[test]
    fn what_was_listed_is_found_by_number_whatever_the_file_is() {
        let mut bytes = Vec::new();
        for (n, folder, mark) in [(2u32, 1u32, 20u64), (5, 1, 50), (5, 2, 51), (9, 1, 90)] {
            bytes.extend_from_slice(&n.to_le_bytes());
            bytes.extend_from_slice(&folder.to_le_bytes());
            bytes.extend_from_slice(&mark.to_le_bytes());
        }
        assert_eq!(listed_as(&bytes, 5), [(1, 50), (2, 51)]);
        assert_eq!((listed_as(&bytes, 2), listed_as(&bytes, 9)), (vec![(1, 20)], vec![(1, 90)]));
        assert!([0, 3, 10, u32::MAX].iter().all(|n| listed_as(&bytes, *n).is_empty()));
        for cut in 0..bytes.len() {
            let _ = listed_as(&bytes[..cut], 5);
        }
        assert_eq!(listed_as(&bytes[..40], 5), [(1, 50)]);
        assert!(listed_as(&[0xff; 47], 5).is_empty());
    }
}
