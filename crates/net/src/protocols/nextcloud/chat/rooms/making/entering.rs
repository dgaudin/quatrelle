// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversations a server opens to its users: looked for ([`Job::Listed`]) and joined
//! ([`Job::Enter`]), the session that joining begins ended at once; and the user's conversation with
//! themself ([`Job::Note`]).
//!
//! Not written yet: nothing is asked of the server.
//!
//! [`Job::Listed`]: quatrelle_model::pim::talk::Job::Listed
//! [`Job::Enter`]: quatrelle_model::pim::talk::Job::Enter
//! [`Job::Note`]: quatrelle_model::pim::talk::Job::Note

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{ListedRoom, NOT_YET, NotEntered};

use super::*;

/// The open conversations of a `listed-room` answer, each once, within the bounds of the model. A
/// fuzz target.
pub fn listed_of(_body: &[u8]) -> Result<Vec<ListedRoom>, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

impl Worker {
    /// The open conversations `term` finds; empty: all of them.
    pub(in super::super::super) fn listed_job(&mut self, ask: u64, _term: &str) {
        self.emit(Event::ListedFound { account: self.account.clone(), ask, result: Err(NOT_YET.into()) });
    }

    /// The open conversation `token` joined for good, with `password` when it asks for one.
    pub(in super::super::super) fn enter_job(&mut self, ask: u64, _token: &str, _password: Option<Secret>) {
        self.entered(ask, Err(NotEntered::Refused { status: 0 }));
    }

    /// The user's conversation with themself, found or made.
    pub(in super::super::super) fn note_job(&mut self, ask: u64) {
        self.entered(ask, Err(NotEntered::Refused { status: 0 }));
    }

    fn entered(&self, ask: u64, result: Result<Box<TalkRoom>, NotEntered>) {
        self.emit(Event::Entered { account: self.account.clone(), ask, result });
    }
}
