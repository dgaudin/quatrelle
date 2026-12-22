// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people of a conversation (`talk.members`), and what a moderator changes of them: people
//! added (`talk.addPeople`), someone taken out (`talk.removePerson`), a moderator made or unmade
//! (`talk.setModerator`). The list shown is always the server's: read again after each change.
//!
//! What is hostile here: the list (bounded by the worker, checked again), a right the server
//! announces (a hint for showing an entry, never a permission: its refusal decides), and the
//! commands' params: only someone of the list last read is acted on, only someone the directory
//! gave is added.

use quatrelle_model::pim::talk::{Left, MemberError, NOT_YET, TalkMember, TalkPick, TalkSource};

use super::super::*;

/// The people of a conversation, as the window shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkMembers {
    /// The conversation (its row id).
    pub chat: String,
    /// As the server last said them, in the order they are shown.
    pub people: Vec<TalkMember>,
    /// There are more than are kept.
    pub cut: bool,
    /// The list is waited for (what is shown is the one before).
    pub waiting: bool,
    /// Why it can't be read.
    pub error: Option<String>,
    /// People are being added.
    pub adding: bool,
    /// Those not added the last time, and why.
    pub not_added: Vec<(TalkPick, Left)>,
    /// The last addition made it a conversation guests can join by its link.
    pub opened: bool,
    /// Those a change is under way for, by number.
    pub changing: HashSet<i64>,
    /// Why the last change wasn't made, and of whom.
    pub refused: Option<(i64, MemberError)>,
}

impl Session {
    /// Whether `chat` (a row id) has people to manage: a group's or a public conversation of this
    /// server. The entry of its menu is offered only then.
    pub fn talk_has_people(&self, _chat: &str) -> bool {
        false
    }

    /// Whether the user can add and take out people of `chat`: they moderate it.
    pub fn talk_manages_people(&self, _chat: &str) -> bool {
        false
    }

    /// The people of `chat` asked for; the ask.
    pub(crate) fn talk_ask_members(&mut self, _chat: &str) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// `people` (as the directory gave them) added to `chat`; the ask.
    pub(crate) fn talk_add_people(&mut self, _chat: &str, _people: &[(TalkSource, String)]) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// Participant `person` (their number) taken out of `chat`; the ask.
    pub(crate) fn talk_remove_person(&mut self, _chat: &str, _person: i64) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// Participant `person` of `chat` made a moderator, or no longer one; the ask.
    pub(crate) fn talk_set_moderator(&mut self, _chat: &str, _person: i64, _on: bool) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// [`talk::Event::MembersRead`].
    pub(in super::super) fn talk_members_read(&mut self, _account: &str, _room: &str, _ask: u64, _result: Result<(Vec<TalkMember>, bool), String>) {}

    /// [`talk::Event::PeopleAdded`].
    pub(in super::super) fn talk_people_added(&mut self, _account: &str, _room: &str, _ask: u64, _left: Vec<(TalkPick, Left)>, _opened: bool) {}

    /// [`talk::Event::MemberChanged`].
    pub(in super::super) fn talk_member_changed(&mut self, _account: &str, _room: &str, _ask: u64, _error: Option<MemberError>) {}
}
