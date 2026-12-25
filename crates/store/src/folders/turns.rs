// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The store: turns to change an account's lists, for mail that is on this computer alone, and message numbers
//! set aside for who gives many without holding the turn for all of them (an Outlook data file coming in).

use std::sync::{MutexGuard, PoisonError};

use super::*;

/// The folders' lists of an account whose mail is on this computer alone, changed by one thread at a time: the
/// edit writer files a message, or takes one out, while the account's thread downloads others, an import brings
/// a data file in and the window marks a message, and a list read before and saved after is that message lost,
/// its number given to another. Held from the reading of a list to its saving (and the change queued with it),
/// by whoever takes a number in it; never while a server is waited for. It's taken before any other lock (the
/// store's among them), and by no one who holds it already.
pub struct Lists(Arc<Mutex<u64>>);

impl Lists {
    /// Whose turn it is, counted: a list read at one and not at the last may have changed since.
    pub fn hold(&self) -> MutexGuard<'_, u64> {
        let mut turn = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *turn = turn.wrapping_add(1);
        turn
    }
}

/// `account`'s [`Lists`].
pub fn lists(account: &str) -> Lists {
    static ALL: Mutex<BTreeMap<String, Arc<Mutex<u64>>>> = Mutex::new(BTreeMap::new());
    let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
    Lists(Arc::clone(all.entry(account.to_string()).or_default()))
}

/// The numbers set aside, by account and folder: the first that isn't.
pub(crate) type Aside = HashMap<(String, String), u32>;

/// Numbers set aside in a folder ([`Store::set_numbers_aside`]), given back as it's dropped.
#[must_use]
#[derive(Debug)]
pub struct NumbersAside {
    all: Arc<Mutex<Aside>>,
    at: (String, String),
    upto: u32,
}

impl Drop for NumbersAside {
    fn drop(&mut self) {
        let mut all = self.all.lock().unwrap_or_else(PoisonError::into_inner);
        // More set aside since stay so.
        if all.get(&self.at) == Some(&self.upto) {
            all.remove(&self.at);
        }
    }
}

impl Store {
    /// The numbers under `upto` in a folder are the caller's to give while it keeps what's returned, though the
    /// list doesn't have them yet: whoever reads the list to file a message in it numbers it from `upto` on. In
    /// this program only, where only one at a time does so for a folder; the account's [`Lists`] held.
    pub fn set_numbers_aside(&self, account: &str, folder: &str, upto: u32) -> NumbersAside {
        let at = (account.to_string(), folder.to_string());
        self.aside.lock().unwrap_or_else(PoisonError::into_inner).insert(at.clone(), upto);
        NumbersAside { all: Arc::clone(&self.aside), at, upto }
    }

    /// The first number of a folder that isn't set aside (0: none is).
    pub(super) fn past_aside(&self, account: &str, folder: &str) -> u32 {
        let all = self.aside.lock().unwrap_or_else(PoisonError::into_inner);
        if all.is_empty() { 0 } else { all.get(&(account.to_string(), folder.to_string())).copied().unwrap_or(0) }
    }
}
