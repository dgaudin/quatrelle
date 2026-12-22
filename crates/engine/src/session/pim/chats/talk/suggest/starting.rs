// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation begun with people the directory gave (`talk.startWith`): with one of them, the
//! conversation of two (opened at once, and the text sent there, when it is listed); with several,
//! or a group, one made for them. Online only, one at a time, and never asked twice on its own: a
//! lost answer may have made it.

use quatrelle_model::pim::talk::{Left, NOT_YET, NotStarted, StartedRoom, TalkPick, TalkSource};

use super::super::*;

/// The refusal of `talk.startWith` while the server can't be reached.
pub const TALK_NEEDS_NETWORK: &str = "Talk can't be reached: a conversation is created online";
/// Its refusal of more than one person where the server makes no groups.
pub const TALK_ONLY_ONE: &str = "This server only lets you write to one person at a time";

/// Where the making of a conversation stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkStarting {
    /// Asked of `account`, `ask` its number.
    Waiting {
        ask: u64,
        account: String,
    },
    Failed {
        why: NotStarted,
    },
}

/// A conversation just made or found, now open, for the window once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkStarted {
    /// Its row id.
    pub chat: String,
    /// Those who aren't in it, and why.
    pub left: Vec<(TalkPick, Left)>,
    /// The first message goes; else it waits in the conversation's box.
    pub sent: bool,
}

/// What `talk.startWith` gave back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkBegun {
    /// A conversation of two there already, open, the message sent to it.
    Chat {
        chat: String,
        local: String,
    },
    Asked {
        ask: u64,
    },
}

impl Session {
    /// A conversation with `people` (as the directory gave them) on `account`'s server, named
    /// `name` (may be empty), begun with `text`.
    pub(crate) fn talk_start_with(
        &mut self,
        _account: &str,
        _people: &[(TalkSource, String)],
        _name: &str,
        _text: &str,
    ) -> Result<TalkBegun, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// The conversation just made, once: the window leaves the pane for it.
    pub fn take_talk_started(&mut self) -> Option<TalkStarted> {
        self.talk_chats.groups.started.take()
    }

    /// [`talk::Event::RoomStarted`].
    pub(in super::super) fn talk_room_started(&mut self, _account: &str, _ask: u64, _result: Result<StartedRoom, NotStarted>) {}
}
