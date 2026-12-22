// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is in a conversation ([`Job::Members`]), and what a moderator changes of it: people added
//! ([`Job::AddPeople`]), one taken out ([`Job::RemoveMember`]), a moderator made or unmade
//! ([`Job::SetModerator`]).
//!
//! [`Job::Members`]: quatrelle_model::pim::talk::Job::Members
//! [`Job::AddPeople`]: quatrelle_model::pim::talk::Job::AddPeople
//! [`Job::RemoveMember`]: quatrelle_model::pim::talk::Job::RemoveMember
//! [`Job::SetModerator`]: quatrelle_model::pim::talk::Job::SetModerator

use std::collections::VecDeque;

use quatrelle_model::pim::talk::{Event, Left, MemberError, NOT_YET, TalkMember, TalkPick};

use super::super::worker::Worker;
use super::*;

/// The additions under way: one is made at each turn of the worker, between its other work, so a
/// long list never holds the messages up.
#[derive(Default)]
pub(in super::super) struct Joining {
    /// What is left to try: the room, the ask, whom.
    waiting: VecDeque<(String, u64, TalkPick)>,
}

/// The people of a `…/participants` answer, within the bounds of the model, and whether there are
/// more; `me`: the user's own id. A fuzz target.
pub fn members_of(_body: &[u8], _me: &str) -> Result<(Vec<TalkMember>, bool), NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

impl Worker {
    /// Who is in `room` (a token or a row's id).
    pub(in super::super) fn members_job(&mut self, room: &str, ask: u64) {
        self.emit(Event::MembersRead { account: self.account.clone(), room: room.into(), ask, result: Err(NOT_YET.into()) });
    }

    /// `people` to be added to `room`, one at each turn ([`Worker::adding`]).
    pub(in super::super) fn add_people_job(&mut self, room: &str, ask: u64, people: Vec<TalkPick>) {
        let left = people.into_iter().map(|p| (p, Left::Refused { status: 0 })).collect();
        self.emit(Event::PeopleAdded { account: self.account.clone(), room: room.into(), ask, left, opened: false });
    }

    /// Participant `attendee` taken out of `room`.
    pub(in super::super) fn remove_member_job(&mut self, room: &str, ask: u64, _attendee: i64) {
        self.member_changed(room, ask);
    }

    /// Participant `attendee` of `room` made a moderator (`on`), or no longer one.
    pub(in super::super) fn set_moderator_job(&mut self, room: &str, ask: u64, _attendee: i64, _on: bool) {
        self.member_changed(room, ask);
    }

    fn member_changed(&self, room: &str, ask: u64) {
        let error = Some(MemberError::Refused { status: 0 });
        self.emit(Event::MemberChanged { account: self.account.clone(), room: room.into(), ask, error });
    }

    /// One addition of those waiting, for a conversation being made or one there is; the next at
    /// the next turn, at once.
    pub(in super::super) fn adding(&mut self) {
        let Some((room, ask, who)) = self.joining.waiting.pop_front() else { return };
        self.again |= !self.joining.waiting.is_empty();
        let left = vec![(who, Left::Refused { status: 0 })];
        self.emit(Event::PeopleAdded { account: self.account.clone(), room, ask, left, opened: false });
    }
}
