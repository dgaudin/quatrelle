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
use super::counter::{Counter, Kept, NUMBERS_DOC, alone};
use super::right::Right;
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

/// The numbering just read, as far as [`numbers_kept`] goes by it.
struct Read {
    /// The last number it knows of.
    last: u32,
    /// The folders it names.
    mailboxes: Vec<String>,
    /// Written by a version that sets its numbers aside (or there's none yet).
    counted: bool,
    /// A digest of it.
    digest: u64,
}

/// The numbers the account set aside. The first time, what the lists and the changes waiting
/// have: the numbering alone may be behind them; with the numbers two lists give to different
/// messages, which one was given again.
///
/// The same again when an earlier version ran since: it wrote the numbering (`counted` gone from
/// it), or was cut before it did, its lists further than what was set aside. What it numbered is
/// then as old as the rest, and nothing the server confirmed before stands.
///
/// A folder list or a change that is damaged doesn't stop it (each is set aside later, by what
/// replaces it): the numbering names the folders too. One that can't be read now does.
fn numbers_kept(store: &Store, account: &str, read: &Read) -> Result<(Kept, HashSet<u32>)> {
    let _alone = alone();
    let kept: Kept = store.load_account_doc_strict(account, NUMBERS_DOC)?;
    let numbered = read.last;
    let known = kept.upto.max(numbered);
    let mut paths: BTreeSet<String> = read.mailboxes.iter().cloned().collect();
    if kept.upto > 0 && (read.counted || kept.seen == Some(read.digest)) {
        // What can't be read says nothing of an earlier version: the account isn't held up for it.
        paths.extend(store.load_folders(account).unwrap_or_default().into_iter().map(|f| f.path));
        let further = |path: &String| store.folder_next(account, path).is_ok_and(|(v, next)| v == VALIDITY && next.saturating_sub(1) > known);
        if !paths.iter().any(further) {
            return Ok((Kept { upto: known, ..kept }, HashSet::new()));
        }
    }
    let mut hidden = false;
    match store.load_folders(account) {
        Ok(folders) => paths.extend(folders.into_iter().map(|f| f.path)),
        Err(StoreError::Damaged { .. }) => hidden = true,
        Err(e) => return Err(e.into()),
    }
    let mut last = numbered;
    let mut listed: Vec<(u32, u32, u64)> = Vec::new();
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
        last = last.max(kept.upto).saturating_add(HIDDEN);
    }
    if last == 0 {
        return Ok((kept, HashSet::new()));
    }
    listed.sort_unstable();
    let pairs = listed.iter().zip(listed.iter().skip(1));
    let twice = pairs.filter(|((a, _, one), (b, _, other))| a == b && one != other).map(|((n, ..), _)| *n).collect();
    if kept.upto > 0 {
        log::info!("{account}: an earlier version ran since: the numbers up to {last} are checked with the server as they're used");
        Right::forget(store, account)?;
        // What was listed the time before, for the messages no longer listed.
        let now: HashSet<(u32, u32)> = listed.iter().map(|(n, folder, _)| (*n, *folder)).collect();
        let before = store.account_file(account, OLD_FILE)?.unwrap_or_default();
        listed.extend((0..before.len() / ENTRY).map_while(|i| entry(&before, i)).filter(|(n, folder, _)| !now.contains(&(*n, *folder))));
        listed.sort_unstable();
    }
    // (Said by a list, now or the time before, one a change names is known.)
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
    let kept = Kept { upto: last.max(kept.upto), before: last.max(kept.before), seen: Some(read.digest) };
    store.save_account_doc(account, NUMBERS_DOC, &kept)?;
    Ok((kept, twice))
}

/// The entry at place `i` of [`OLD_FILE`].
fn entry(bytes: &[u8], i: usize) -> Option<(u32, u32, u64)> {
    let at = i.checked_mul(ENTRY)?;
    let (number, rest) = bytes.get(at..at.checked_add(ENTRY)?)?.split_first_chunk::<4>()?;
    let (folder, mark) = rest.split_first_chunk::<4>()?;
    Some((u32::from_le_bytes(*number), u32::from_le_bytes(*folder), u64::from_le_bytes(mark.try_into().ok()?)))
}

/// What number `n` was listed as in each folder.
fn listed_as(bytes: &[u8], n: u32) -> Vec<(u32, u64)> {
    let (mut low, mut high) = (0, bytes.len() / ENTRY);
    while low < high {
        let middle = low + (high - low) / 2;
        if entry(bytes, middle).is_some_and(|(number, ..)| number < n) { low = middle + 1 } else { high = middle }
    }
    (low..).map_while(|i| entry(bytes, i)).take_while(|(number, ..)| *number == n).map(|(_, folder, mark)| (folder, mark)).collect()
}

/// What the server said of messages, by id: what each is ([`mark_of`]), or none for one it says
/// it no longer has. One it said nothing sure of (busy, an error of its own) isn't there.
pub type Said = Vec<(String, Option<u64>)>;

/// What came of asking the server what messages are ([`State::checked`]).
#[derive(Debug, Default)]
pub struct Checked {
    /// The folders of those that aren't what was listed, to be listed again.
    pub wrong: Vec<String>,
    /// The server said nothing of one: nothing is to be done with it for now.
    pub unsaid: bool,
}

impl State {
    /// Messages the server just told of and that are shown without being listed here: what a
    /// search found, a page of older mail. One numbered before numbers were set aside is then
    /// known by what it was shown as, no list saying it ([`State::checked`]).
    pub fn shown(&mut self, items: &[Summary]) {
        if self.shown.len().saturating_add(items.len()) > SHOWN_MOST {
            self.shown.clear();
        }
        let old = items.iter().filter(|m| m.key.validity == VALIDITY && self.counter.unsure(m.key.uid));
        self.shown.extend(old.map(|m| (m.key.uid, mark_of(m))));
    }

    /// Of `keys`, the messages numbered before numbers were set aside that the server hasn't
    /// confirmed, each with the id its number stands for: it's to say what they are
    /// ([`State::checked`]) before anything is done with them.
    pub fn to_check(&self, keys: &[MessageKey]) -> Vec<(MessageKey, String)> {
        keys.iter().filter(|k| k.validity == VALIDITY && self.counter.unsure(k.uid)).filter_map(|k| Some((k.clone(), self.id(k.uid)?))).collect()
    }

    /// What the server said the messages of [`State::to_check`] are. Those listed so are
    /// confirmed for good; those that aren't what was listed are let go of, with the source kept
    /// here under them (another message's).
    pub fn checked(&mut self, store: &Store, account: &str, asked: &[(MessageKey, String)], said: &Said) -> Result<Checked> {
        let mut out = Checked::default();
        if asked.is_empty() {
            return Ok(out);
        }
        let mut old: Option<Vec<u8>> = None;
        let said: HashMap<&str, Option<u64>> = said.iter().map(|(id, mark)| (id.as_str(), *mark)).collect();
        // As they're listed now: of a big folder's list, the pages they're in alone, each once.
        let mut lists: HashMap<&str, HashMap<u32, u64>> = HashMap::new();
        let (mut right, mut wrong) = (Vec::new(), HashSet::new());
        for (key, id) in asked {
            let is = match said.get(id.as_str()) {
                None => {
                    out.unsaid = true;
                    continue;
                }
                // Gone from the server: whatever is asked of it there touches nothing.
                Some(None) => continue,
                Some(Some(is)) => is,
            };
            // Or as it was before a change took it off the list.
            let list = lists.entry(key.folder.as_str()).or_default();
            if !list.contains_key(&key.uid) {
                list.extend(store.load_page_of(account, &key.folder, key.uid)?.iter().map(|m| (m.key.uid, mark_of(m))));
            }
            let mut listed = list.get(&key.uid).copied();
            if listed.is_none() {
                let old = match &mut old {
                    Some(old) => old,
                    none => none.insert(store.account_file(account, OLD_FILE)?.unwrap_or_default()),
                };
                let was = listed_as(old, key.uid);
                let folder = folder_mark(&key.folder);
                let there = was.iter().find(|(f, _)| *f == folder).or_else(|| was.first().filter(|(_, m)| was.iter().all(|(_, o)| o == m)));
                // Listed nowhere, now or then: as it was shown.
                listed = there.map(|(_, mark)| *mark).or_else(|| self.shown.get(&key.uid).copied());
            }
            if listed.as_ref() == Some(is) {
                right.push(key.uid);
                continue;
            }
            log::warn!("{account}: #{} isn't the message listed: let go of, its folder is listed again", key.uid);
            wrong.insert(key.uid);
            store.remove_body(key);
            if !out.wrong.contains(&key.folder) {
                out.wrong.push(key.folder.clone());
            }
        }
        // (One number in two folders may be right in one of them only: it's let go of.)
        right.retain(|n| !wrong.contains(n));
        if !right.is_empty() {
            self.counter.confirm(&right);
        }
        if !wrong.is_empty() {
            self.ids.retain(|n| !wrong.contains(&n));
        }
        Ok(out)
    }

    /// The numbers from before numbers were set aside: up to this one, each to be confirmed
    /// ([`State::to_check`]); none when it's 0.
    pub fn old_up_to(&self) -> u32 {
        self.counter.before()
    }

    /// Whether a list has a message whose number the numbering doesn't know (a sync cut before
    /// it was written): what changed since says nothing of it, the folder is to be listed whole.
    pub fn lost_any(&self, listed: &[Summary]) -> bool {
        listed.iter().any(|m| !self.ids.has(m.key.uid) && !self.base.as_ref().is_some_and(|b| b.ids.has(m.key.uid)))
    }

    /// The account's numbers taken from where it set them aside. Those found given twice stand
    /// for nothing any more: the folders listing them are listed whole at their next sync.
    pub(super) fn count_from(&mut self, store: &Store, account: &str, digest: u64) -> Result<()> {
        let mailboxes: Vec<String> = self.mailboxes.keys().cloned().collect();
        let read = Read { last: self.next, mailboxes, counted: self.counted || self.ids.is_empty(), digest };
        let (kept, twice) = numbers_kept(store, account, &read)?;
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
