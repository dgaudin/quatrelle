// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The numbers from before the server said are the messages listed ([`super::State::checked`]),
//! kept so that each is asked about once, not at every start. A bit each, in small pages of their
//! own: confirming a message is one small write, the page it's in, whatever the mailbox's size
//! (550,000 messages: 68 pages). Lost or damaged, they only have it asked again.

use std::collections::{BTreeSet, HashMap};

use quatrelle_store::Store;

/// Where the pages are kept with the account, each named by its place (`0.bin`).
const FOLDER: &str = "numbers-right";
/// A page's bytes.
const PAGE: usize = 1024;
/// The numbers in a page.
const EACH: u32 = 8192;

#[derive(Debug, Default)]
pub(super) struct Right {
    pages: HashMap<u32, Vec<u8>>,
    /// Those not written since they changed.
    changed: BTreeSet<u32>,
}

/// Where a number's bit is: its page, the byte there, and the bit.
fn place(n: u32) -> (u32, usize, u8) {
    let at = n % EACH;
    (n / EACH, usize::try_from(at / 8).unwrap_or(0), 1 << (at % 8))
}

fn rel(page: u32) -> String {
    format!("{FOLDER}/{page}.bin")
}

impl Right {
    /// Those kept of the numbers up to `before`. What can't be read is asked again.
    pub fn load(store: &Store, account: &str, before: u32) -> Right {
        let mut right = Right::default();
        if before == 0 {
            return right;
        }
        let last = before / EACH;
        let names = store.account_files_at_most(account, FOLDER, usize::try_from(last).unwrap_or(0).saturating_add(1)).unwrap_or_default();
        for page in names.iter().filter_map(|n| n.strip_suffix(".bin")?.parse::<u32>().ok()).filter(|p| *p <= last) {
            if let Some(bytes) = read(store, account, page) {
                right.pages.insert(page, bytes);
            }
        }
        right
    }

    pub fn has(&self, n: u32) -> bool {
        let (page, byte, bit) = place(n);
        self.pages.get(&page).and_then(|p| p.get(byte)).is_some_and(|b| b & bit != 0)
    }

    pub fn add(&mut self, n: u32) {
        let (page, byte, bit) = place(n);
        if let Some(b) = self.pages.entry(page).or_insert_with(|| vec![0; PAGE]).get_mut(byte)
            && *b & bit == 0
        {
            *b |= bit;
            self.changed.insert(page);
        }
    }

    /// The pages that changed written, with what another connection of the account wrote there
    /// meanwhile. Not written (the disk failing), they are the next time.
    pub fn save(&mut self, store: &Store, account: &str) {
        let mut files = Vec::with_capacity(self.changed.len());
        for page in &self.changed {
            let Some(bytes) = self.pages.get_mut(page) else { continue };
            if let Some(kept) = read(store, account, *page) {
                bytes.iter_mut().zip(kept).for_each(|(b, k)| *b |= k);
            }
            files.push((rel(*page), bytes.clone()));
        }
        if files.is_empty() {
            return;
        }
        match store.write_account_files(account, &files) {
            Ok(()) => self.changed.clear(),
            Err(e) => log::warn!("{account}: the messages the server confirmed aren't noted: {e}"),
        }
    }

    /// None is known to be right any more.
    pub fn forget(store: &Store, account: &str) -> quatrelle_store::Result<()> {
        store.remove_account_files(account, FOLDER)
    }
}

/// A page as kept; a damaged one is as none.
fn read(store: &Store, account: &str, page: u32) -> Option<Vec<u8>> {
    store.account_file_within(account, &rel(page), PAGE).ok().flatten().filter(|b| b.len() == PAGE)
}
