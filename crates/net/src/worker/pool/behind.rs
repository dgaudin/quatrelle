// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: a job given to the thread of its account, at once or behind the changes made before it.

use super::*;

/// `job` given to the thread of its account; one that stopped is said, and a transfer waits for it.
pub(super) fn hand(sink: &Sink, job: Job, worker: &Sender<Job>) {
    let Err(mpsc::SendError(unsent)) = worker.send(job) else { return };
    let account = unsent.account().to_string();
    if let Some(change) = unsent.rule_change() {
        sink.emit(changes::rules::rules_failed(&account, change, "the account is offline".into(), false, None));
    }
    match unsent {
        Job::Transfer { job } => {
            if let Some(event) = job.waits(changes::OFFLINE) {
                sink.emit(Event::Transfer { event });
            }
        }
        _ => {
            let message = "the account's connection stopped; restart it from the account menu".into();
            sink.emit(Event::Notice { account, message });
        }
    }
}

impl Pool {
    /// `job`, which names a folder, given to the thread `worker` of its account behind the changes made
    /// before it: those go through the disk first ([`edit_writer`]), and on a slow one mail got to the
    /// server ahead of the folder made for it, which refused it.
    pub(super) fn after_edits(&self, job: Job, worker: &Sender<Job>) {
        let edit = Edit::Hand(Box::new(job), worker.clone());
        let unsent = match &self.edits {
            Some(tx) => tx.send(edit).err().map(|mpsc::SendError(e)| e),
            None => Some(edit),
        };
        if let Some(Edit::Hand(job, worker)) = unsent {
            hand(&self.sink, *job, &worker);
        }
    }
}
