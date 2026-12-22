// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail going to another account, a step at a time ([`transfer::Job`]): read where it is and set
//! aside on this computer ([`read`]), then filed in its target and checked there. The state of
//! each message is in the carnet before what it announces is done; the events only say what the
//! carnet has already.

use quatrelle_model::job::transfer::{self, TransferState};

use super::*;

mod read;
mod verify;

pub(super) use verify::searched;

/// Why a step waits when its account has no connection.
pub(crate) const OFFLINE: &str = "the account is offline";
/// Why a step that panicked waits: it goes again at the account's next connection.
const UNEXPECTED: &str = "it stopped unexpectedly";

/// `work` for `job`, its answer said whatever happens: the session waits for one.
fn answered(sink: &Sink, job: transfer::Job, work: impl FnOnce(&transfer::Job) -> Option<transfer::Event>) {
    let event = connect::fenced(|| work(&job)).unwrap_or_else(|| {
        log::error!("{}: a step of a transfer failed unexpectedly", job.account());
        job.waits(UNEXPECTED)
    });
    if let Some(event) = event {
        sink.emit(Event::Transfer { event });
    }
}

/// The finished entries `keys` of a lot out of its carnet: never one that isn't settled.
fn settle(store: &Store, account: &str, lot: u64, keys: &[MessageKey]) -> transfer::Event {
    let keys: BTreeSet<&MessageKey> = keys.iter().collect();
    let done = store.update_transfer_lot(account, lot, |l| {
        l.entries.retain(|e| !(e.settled() && keys.contains(&e.key)));
        l.entries.is_empty()
    });
    let done = done.unwrap_or_else(|e| {
        log::warn!("{account}: the transfer {lot} can't be put in order: {e}");
        Some(false)
    });
    transfer::Event::Settled { account: account.to_string(), lot, done: done.unwrap_or(true) }
}

/// A step done on this computer alone, with the changes to the cache (the pool's thread for
/// them): the source read from the cache while its account is offline, the carnet put in order.
pub(crate) fn transfer_here(store: &Store, sink: &Sink, job: transfer::Job) {
    answered(sink, job, |job| match job {
        transfer::Job::Read { account, lot } => Some(read::from_the_cache(store, account, *lot)),
        transfer::Job::File { .. } => job.clone().waits(OFFLINE),
        transfer::Job::Settle { account, lot, keys } => Some(settle(store, account, *lot, keys)),
    });
}

impl Worker {
    pub(super) fn transfer(&mut self, job: transfer::Job) {
        let sink = self.sink.clone();
        answered(&sink, job, |job| match job {
            transfer::Job::Read { lot, .. } => Some(self.read_transfer(*lot)),
            transfer::Job::File { .. } => job.clone().waits(OFFLINE),
            transfer::Job::Settle { account, lot, keys } => Some(settle(&self.store, account, *lot, keys)),
        });
    }
}
