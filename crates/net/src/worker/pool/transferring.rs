// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: who does each step of a transfer between two accounts ([`transfer::Job`]). What needs
//! a server goes to that account's thread; what is done on this computer alone (the cache read
//! for a source that is offline, a target without a server, the carnet put in order) goes with
//! the changes to the cache, in the order they were made; and what is filed on a server goes to it
//! behind them.

use quatrelle_model::job::transfer;

use super::*;

impl Pool {
    pub(super) fn transfer(&mut self, job: transfer::Job) {
        let account = job.account().to_string();
        let running = self.workers.contains_key(&account);
        let here = match &job {
            transfer::Job::Read { .. } | transfer::Job::Check { .. } => !running,
            // An account with a server and no thread is answered there that it's offline.
            transfer::Job::File { local, .. } | transfer::Job::Find { local, .. } => *local || !running,
            // Behind the source's deletions, whichever thread makes them.
            transfer::Job::Settle { .. } => self.records_edits(&account),
        };
        if here {
            let unsent = match &self.edits {
                Some(tx) => tx.send(Edit::Transfer(job)).err().map(|mpsc::SendError(e)| e),
                None => Some(Edit::Transfer(job)),
            };
            if let Some(Edit::Transfer(job)) = unsent {
                changes::transfer_here(&self.store, &self.sink, job);
            }
            return;
        }
        match self.workers.get(&account) {
            // The folder it goes to may have been made just before.
            Some(h) if matches!(job, transfer::Job::File { .. }) => self.after_edits(Job::Transfer { job }, &h.tx),
            Some(h) => hand(&self.sink, Job::Transfer { job }, &h.tx),
            None => {
                if let Some(event) = job.waits(changes::OFFLINE) {
                    self.sink.emit(Event::Transfer { event });
                }
            }
        }
    }
}
