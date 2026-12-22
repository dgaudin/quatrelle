// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation made with people: the server's directory searched for them ([`Job::Find`]), then
//! the conversation of two or the group's made, and its first message handed to the outbox
//! ([`Job::StartRoom`]).
//!
//! [`Job::Find`]: quatrelle_model::pim::talk::Job::Find
//! [`Job::StartRoom`]: quatrelle_model::pim::talk::Job::StartRoom

use quatrelle_model::pim::talk::{Event, NOT_YET, NewRoom, NotStarted, TalkPick};

use super::super::worker::Worker;
use super::*;

/// The people, groups and teams of an answer of the directory (`core/autocomplete/get`), within
/// the bounds of the model. A fuzz target.
pub fn found_of(_body: &[u8]) -> Result<Vec<TalkPick>, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

impl Worker {
    /// `query` looked for in the directory; `room` (a token or a row's id): those in it left out.
    pub(in super::super) fn find_job(&mut self, ask: u64, _query: &str, _room: Option<&str>) {
        self.emit(Event::FoundPeople { account: self.account.clone(), ask, people: Vec::new(), failed: true });
    }

    /// `room` made or found, then `text` sent to it as `local`.
    pub(in super::super) fn start_room_job(&mut self, ask: u64, _room: NewRoom, _local: String, _text: String) {
        self.emit(Event::RoomStarted { account: self.account.clone(), ask, result: Err(NotStarted::Refused { status: 0 }) });
    }
}
