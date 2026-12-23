// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is changed of a thread: its title, for everyone ([`Job::RenameThread`]), and how it tells the
//! user of its replies ([`Job::ThreadLevel`]). Asked now or never: a title that would go hours later
//! would take everyone by surprise, so nothing of it waits in the outbox beside. What is written in a
//! thread goes by the outbox as any message ([`Place`](quatrelle_model::pim::talk::Place)).
//!
//! Not written yet: nothing is asked of the server.
//!
//! [`Job::RenameThread`]: quatrelle_model::pim::talk::Job::RenameThread
//! [`Job::ThreadLevel`]: quatrelle_model::pim::talk::Job::ThreadLevel

use quatrelle_model::pim::talk::{Event, NOT_YET};
use quatrelle_model::pim::teams::NotifyLevel;

use super::super::worker::{Worker, token_of};

impl Worker {
    /// `thread` of `room` (a token or a row's id) renamed `title`, for everyone.
    pub(in super::super) fn rename_thread_job(&mut self, room: &str, ask: u64, _thread: i64, _title: &str) {
        self.thread_done(room, ask, Some(NOT_YET.into()));
    }

    /// How `thread` of `room` tells of its replies.
    pub(in super::super) fn thread_level_job(&mut self, room: &str, ask: u64, _thread: i64, _level: NotifyLevel) {
        self.thread_done(room, ask, Some(NOT_YET.into()));
    }

    fn thread_done(&self, room: &str, ask: u64, error: Option<String>) {
        let room = token_of(room).unwrap_or_else(|| room.to_string());
        self.emit(Event::ThreadDone { account: self.account.clone(), room, ask, error });
    }
}
