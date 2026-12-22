// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which numbers are given: each once, whatever happens. A folder's list is written as soon as it
//! is read, the numbering (tens of megabytes on a big mailbox) only later: cut in between (the
//! power gone, the process killed), the lists kept numbers the numbering read back didn't know,
//! and it gave them again, to other messages. So the numbers are set aside a block at a time in a
//! small document of their own ([`NUMBERS_DOC`]), written before the first of them is given; a
//! start goes on past the last block. Every connection of an account takes from the same counter.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use quatrelle_store::Store;
use serde::{Deserialize, Serialize};

use super::right::Right;
use crate::{Error, Result};

/// How far an account's numbers were set aside.
pub(crate) const NUMBERS_DOC: &str = "numbers.json";
/// Numbers set aside at a time: one small write for so many messages met for the first time, and
/// at most so many never used at each start (430,000 starts before they run out).
pub(crate) const BLOCK: u32 = 10_000;

/// One block set aside at a time in this process: two numberings of an account (its second
/// connection's) read the document and write it with nothing in between.
static SETTING_ASIDE: Mutex<()> = Mutex::new(());

/// Held while the document is read and written.
pub(super) fn alone() -> MutexGuard<'static, ()> {
    SETTING_ASIDE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// [`NUMBERS_DOC`].
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Kept {
    /// Every number up to this one may have been given.
    pub upto: u32,
    /// Those up to this one were given before numbers were set aside: one may stand for another
    /// message than the one listed ([`super::old`]).
    #[serde(default)]
    pub before: u32,
    /// The numbering (a digest of it) the lists were last looked through with, when it was one
    /// an earlier version had written: it isn't done again till that numbering changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<u64>,
}

#[derive(Debug)]
struct Block {
    /// The last number given.
    last: u32,
    /// The last that may be, before another block is set aside.
    end: u32,
}

/// The numbers of one account.
#[derive(Debug)]
pub(crate) struct Counter {
    block: Mutex<Block>,
    /// Where blocks are noted.
    kept: Option<(Store, String)>,
    /// Those up to this one were given before numbers were set aside ([`Kept::before`]).
    before: u32,
    /// Those of them the server said are the messages listed, for every connection.
    right: Mutex<Right>,
}

/// The numbers of a numbering read from no store: it gives none. One left in an account's place
/// (its own not read, or lost to a mistake) would give 1, 2, 3 again to other messages.
impl Default for Counter {
    fn default() -> Counter {
        Counter { block: Mutex::new(Block { last: 0, end: 0 }), kept: None, before: 0, right: Mutex::default() }
    }
}

fn run_out() -> Error {
    Error::Refused("this account has no message numbers left".into())
}

impl Counter {
    /// The numbers of a numbering read from `store`: none is given before a block is set aside.
    pub fn of(store: &Store, account: &str, kept: Kept) -> Arc<Counter> {
        let block = Mutex::new(Block { last: kept.upto, end: kept.upto });
        let right = Mutex::new(Right::load(store, account, kept.before));
        Arc::new(Counter { block, kept: Some((store.clone(), account.to_string())), before: kept.before, right })
    }

    /// Numbers of its own from 1, kept nowhere ([`super::State::on_its_own`]).
    pub fn on_its_own() -> Arc<Counter> {
        Arc::new(Counter { block: Mutex::new(Block { last: 0, end: u32::MAX }), ..Counter::default() })
    }

    /// Whether it stands for nothing: never read from a store, nor made on its own.
    pub fn is_unread(&self) -> bool {
        self.kept.is_none() && self.block.lock().unwrap_or_else(PoisonError::into_inner).end == 0
    }

    /// A number never given before.
    pub fn next(&self) -> Result<u32> {
        let mut block = self.block.lock().unwrap_or_else(PoisonError::into_inner);
        if block.last >= block.end {
            let Some((store, account)) = &self.kept else {
                return Err(if block.end == 0 { Error::Refused(super::NUMBERING_UNREAD.into()) } else { run_out() });
            };
            let _alone = alone();
            let on_disk: Kept = store.load_account_doc_strict(account, NUMBERS_DOC)?;
            let start = block.last.max(on_disk.upto);
            let end = start.checked_add(BLOCK).ok_or_else(run_out)?;
            store.save_account_doc(account, NUMBERS_DOC, &Kept { upto: end, before: self.before.max(on_disk.before), seen: on_disk.seen })?;
            *block = Block { last: start, end };
        }
        block.last = block.last.checked_add(1).ok_or_else(run_out)?;
        Ok(block.last)
    }

    /// `n` is a message's already.
    pub fn past(&self, n: u32) {
        let mut block = self.block.lock().unwrap_or_else(PoisonError::into_inner);
        // (One that gives none still gives none.)
        if n > block.last && (block.end > 0 || self.kept.is_some()) {
            block.last = n;
            block.end = block.end.max(n);
        }
    }

    /// Whether a number may stand for another message than the one listed: given before numbers
    /// were set aside, and the server hasn't said it's the one.
    pub fn unsure(&self, n: u32) -> bool {
        n <= self.before && !self.right.lock().unwrap_or_else(PoisonError::into_inner).has(n)
    }

    /// The numbers from before numbers were set aside: up to this one (0: none).
    pub fn before(&self) -> u32 {
        self.before
    }

    /// The server said these are the messages listed: noted, for good.
    pub fn confirm(&self, numbers: &[u32]) {
        let mut right = self.right.lock().unwrap_or_else(PoisonError::into_inner);
        numbers.iter().for_each(|n| right.add(*n));
        if let Some((store, account)) = &self.kept {
            let _alone = alone();
            right.save(store, account);
        }
    }
}
