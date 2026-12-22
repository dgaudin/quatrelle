// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which numbers are given: each once, whatever happens. A folder's list is written as soon as it
//! is read, the numbering (tens of megabytes on a big mailbox) only later: cut in between (the
//! power gone, the process killed), the lists kept numbers the numbering read back didn't know,
//! and it gave them again, to other messages. So the numbers are set aside a block at a time in a
//! small document of their own ([`NUMBERS_DOC`]), written before the first of them is given; a
//! start goes on past the last block. Every connection of an account takes from the same counter.

use std::sync::{Arc, Mutex, PoisonError};

use quatrelle_store::Store;
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// How far an account's numbers were set aside.
pub(crate) const NUMBERS_DOC: &str = "numbers.json";
/// Numbers set aside at a time: one small write for so many messages met for the first time, and
/// at most so many never used at each start (430,000 starts before they run out).
pub(crate) const BLOCK: u32 = 10_000;

/// One block set aside at a time in this process: two numberings of an account (its second
/// connection's) read the document and write it with nothing in between.
static SETTING_ASIDE: Mutex<()> = Mutex::new(());

/// [`NUMBERS_DOC`].
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Kept {
    /// Every number up to this one may have been given.
    pub upto: u32,
    /// Those up to this one were given before numbers were set aside: one may stand for another
    /// message than the one listed ([`super::old`]).
    #[serde(default)]
    pub before: u32,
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
    /// Where blocks are noted; none: a numbering never read from a store, its numbers its own.
    kept: Option<(Store, String)>,
    pub before: u32,
}

impl Default for Counter {
    fn default() -> Counter {
        Counter { block: Mutex::new(Block { last: 0, end: u32::MAX }), kept: None, before: 0 }
    }
}

fn run_out() -> Error {
    Error::Refused("this account has no message numbers left".into())
}

impl Counter {
    /// The numbers of a numbering read from `store`: none is given before a block is set aside.
    pub fn of(store: &Store, account: &str, kept: Kept) -> Arc<Counter> {
        let block = Mutex::new(Block { last: kept.upto, end: kept.upto });
        Arc::new(Counter { block, kept: Some((store.clone(), account.to_string())), before: kept.before })
    }

    /// A number never given before.
    pub fn next(&self) -> Result<u32> {
        let mut block = self.block.lock().unwrap_or_else(PoisonError::into_inner);
        if block.last >= block.end {
            let Some((store, account)) = &self.kept else { return Err(run_out()) };
            let _alone = SETTING_ASIDE.lock().unwrap_or_else(PoisonError::into_inner);
            let on_disk: Kept = store.load_account_doc_strict(account, NUMBERS_DOC)?;
            let start = block.last.max(on_disk.upto);
            let end = start.checked_add(BLOCK).ok_or_else(run_out)?;
            store.save_account_doc(account, NUMBERS_DOC, &Kept { upto: end, before: self.before.max(on_disk.before) })?;
            *block = Block { last: start, end };
        }
        block.last = block.last.checked_add(1).ok_or_else(run_out)?;
        Ok(block.last)
    }

    /// `n` is a message's already.
    pub fn past(&self, n: u32) {
        let mut block = self.block.lock().unwrap_or_else(PoisonError::into_inner);
        if n > block.last {
            block.last = n;
            block.end = block.end.max(n);
        }
    }
}
