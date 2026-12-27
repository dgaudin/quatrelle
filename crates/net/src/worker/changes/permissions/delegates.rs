// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: the mailbox's delegates on its Exchange server, read, or changed and read
//! again, answered with [`Event::Delegates`]. Nothing of it is kept, and the log says how many,
//! never whose.

use quatrelle_model::job::{DelegatesAnswer, DelegatesWrite};

use super::*;

impl Worker {
    pub(in crate::worker::changes) fn delegates(&mut self, ask: u64, write: Option<Box<DelegatesWrite>>) {
        let account = self.id();
        let connected = if self.conn.is_none() { self.connect().err() } else { None };
        let (mut answer, error) = match (connected, self.conn.as_ref()) {
            (Some(e), _) => (DelegatesAnswer::default(), Some(e)),
            (None, Some(Conn::Ews(c))) => match write {
                Some(write) => c.save_delegates(&write),
                None => match c.delegates() {
                    Ok(read) => (DelegatesAnswer { read: Some(read), ..Default::default() }, None),
                    Err(e) => (DelegatesAnswer::default(), Some(e)),
                },
            },
            (None, _) => (DelegatesAnswer::default(), Some(NetError::Refused("only an Exchange server keeps delegates".into()))),
        };
        let listed = answer.read.as_ref().map_or(0, |r| r.people.len());
        let refused = answer.refused.len();
        log::info!(
            "{account}: {listed} delegates{}",
            if answer.wrote || refused > 0 { format!(", after a write ({refused} refused)") } else { String::new() }
        );
        answer.error = error.map(|e| self.broken(e));
        self.sink.emit(Event::Delegates { account, ask, answer: Box::new(answer) });
    }
}
