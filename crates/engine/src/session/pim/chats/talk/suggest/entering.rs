// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The conversations a server opens to its users, looked for (`talk.openRooms`) and joined
//! (`talk.joinRoom`), and the user's conversation with themself (`talk.note`), as the engine keeps
//! them ([`Entering`]). What an agent looks for has a place of its own: the window's list stays the
//! user's.
//!
//! What is hostile here: the names and descriptions are strangers', whom the user has nothing to do
//! with (the worker cleaned them), and the command's token, which must be of a list that was read.
//! Nothing is joined without being asked, nor twice: one joined already is opened. A password is a
//! [`Secret`](quatrelle_model::job::Secret), which goes with its job.

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{ListedRoom, NOT_YET, NotEntered};

use super::super::*;

/// An open conversation can be found and joined, the note opened: said once they can.
const WRITTEN: bool = false;

/// The open conversations found on a server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkListed {
    pub account: String,
    /// What was looked for; empty: all of them.
    pub term: String,
    pub rooms: Vec<ListedRoom>,
    /// The ask waited for.
    pub waiting: Option<u64>,
    /// Why they couldn't be looked for.
    pub error: Option<String>,
}

/// Where joining a conversation, or opening the note, stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkEntering {
    /// Asked of `account`; `token`: the conversation to join, none for the note.
    Waiting {
        ask: u64,
        account: String,
        token: Option<String>,
    },
    Failed {
        token: Option<String>,
        why: NotEntered,
    },
}

/// What `talk.note` gave back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkNoted {
    /// It is listed: now open (its row id).
    Chat(String),
    Asked(u64),
}

/// What the engine keeps of the conversations to join.
#[derive(Debug, Default)]
pub struct Entering {
    /// The open conversations the window looks through.
    pub listed: Option<TalkListed>,
    /// Those an agent last looked for: only for it to name one.
    pub(crate) agents: Option<TalkListed>,
    /// What was last asked, until the window has seen how it went or another is asked. One joined
    /// opens as a conversation just made does (`Session::take_talk_created`).
    pub going: Option<TalkEntering>,
}

impl Entering {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        self.listed.take_if(|l| l.account == account);
        self.agents.take_if(|l| l.account == account);
        self.going.take_if(|g| matches!(g, TalkEntering::Waiting { account: a, .. } if a == account));
    }

    /// The open conversation `token` of `account`'s server, as the last list that has it says it.
    pub(crate) fn listed_room(&self, account: &str, token: &str) -> Option<&ListedRoom> {
        let lists = [&self.listed, &self.agents];
        lists.into_iter().flatten().filter(|l| l.account == account).find_map(|l| l.rooms.iter().find(|r| r.token == token))
    }
}

impl Session {
    /// The accounts whose server opens conversations to its users, in the order of the accounts.
    pub fn talk_open_rooms_on(&self) -> Vec<&str> {
        self.talk_writers().into_iter().filter(|a| self.talk_open_rooms_refused(a).is_none()).collect()
    }

    fn talk_open_rooms_refused(&self, account: &str) -> Option<&'static str> {
        if !self.talk_caps(account).is_some_and(|c| c.open_rooms) {
            return Some(NOT_THERE);
        }
        (!WRITTEN).then_some(NOT_YET)
    }

    /// Whether the user has a conversation with themself on some account's server.
    pub fn talk_can_note(&self) -> bool {
        self.talk_note_account(None).is_ok_and(|a| self.talk_note_refused(&a).is_none())
    }

    fn talk_note_refused(&self, account: &str) -> Option<&'static str> {
        if !self.talk_caps(account).is_some_and(|c| c.note) {
            return Some(NOT_THERE);
        }
        (!WRITTEN).then_some(NOT_YET)
    }

    /// The account whose note `given` names; without one, the current account's, else the first
    /// that has one.
    pub(in super::super) fn talk_note_account(&self, given: Option<&str>) -> Result<String, CmdError> {
        if let Some(account) = given {
            return self.talk_group_account(account).map(|()| account.to_string());
        }
        let has = |a: &str| self.talk_caps(a).is_some_and(|c| c.note);
        let current = self.current_account().map(|a| a.config.id.as_str()).filter(|a| self.talk_chats.runs_for(a) && has(a));
        current.or_else(|| self.talk_writers().into_iter().find(|a| has(a))).map(str::to_string).ok_or_else(|| CmdError::Disabled(NOT_THERE.into()))
    }

    /// The listed conversation of the user with themself on `account`'s server (its row id).
    pub(in super::super) fn talk_note_row(&self, account: &str) -> Option<&str> {
        let mut rows = self.talk_chats.rows.iter().filter(|r| r.kind == ChatKind::NoteToSelf && r.source.as_deref() == Some(account));
        rows.next().map(|r| r.id.as_str())
    }

    /// `term` (checked; empty: all) looked for among the conversations `account`'s server opens; the
    /// ask.
    pub(crate) fn talk_look_for_rooms(&mut self, account: &str, _term: &str) -> Result<u64, CmdError> {
        self.talk_group_account(account)?;
        Err(CmdError::Disabled(self.talk_open_rooms_refused(account).unwrap_or(NOT_YET).into()))
    }

    /// The open conversation `token` of `account`'s server joined, one of a list that was read; the
    /// ask.
    pub(crate) fn talk_enter(&mut self, account: &str, token: &str, _password: Option<Secret>) -> Result<u64, CmdError> {
        self.talk_group_account(account)?;
        if self.talk_chats.entering.listed_room(account, token).is_none() {
            return Err(CmdError::Params("`token` names a conversation `talk.openRooms` found".into()));
        }
        Err(CmdError::Disabled(self.talk_open_rooms_refused(account).unwrap_or(NOT_YET).into()))
    }

    /// The user's conversation with themself on `account`'s server, open, or asked for when it isn't
    /// listed.
    pub(crate) fn talk_open_note(&mut self, account: Option<&str>) -> Result<TalkNoted, CmdError> {
        let account = self.talk_note_account(account)?;
        Err(CmdError::Disabled(self.talk_note_refused(&account).unwrap_or(NOT_YET).into()))
    }

    /// [`talk::Event::ListedFound`].
    pub(in super::super) fn talk_listed_found(&mut self, account: &str, ask: u64, _result: Result<Vec<ListedRoom>, String>) {
        let e = &mut self.talk_chats.entering;
        for l in [&mut e.listed, &mut e.agents].into_iter().flatten().filter(|l| l.account == account) {
            l.waiting.take_if(|a| *a == ask);
        }
    }

    /// [`talk::Event::Entered`], for the note too.
    pub(in super::super) fn talk_entered(&mut self, account: &str, ask: u64, _result: Result<Box<TalkRoom>, NotEntered>) {
        let waited = |g: &mut TalkEntering| matches!(g, TalkEntering::Waiting { ask: k, account: a, .. } if *k == ask && a == account);
        self.talk_chats.entering.going.take_if(waited);
    }
}
