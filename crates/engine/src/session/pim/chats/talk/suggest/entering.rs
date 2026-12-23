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
use quatrelle_model::pim::talk::{LISTED_MAX, LISTED_TEXT, ListedRoom, NotEntered, TALK_AWAY, valid_token};

use super::super::*;
use super::{TalkStarted, TalkStarting};

/// The refusal of a second conversation while one is being joined.
const BEING_JOINED: &str = "a conversation is already being joined";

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
    /// What was last asked, until it has gone well or the window has said how it went, or another is
    /// asked. One joined opens as a conversation just made does (`Session::take_talk_started`).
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
        None
    }

    /// Whether the user has a conversation with themself on some account's server.
    pub fn talk_can_note(&self) -> bool {
        self.talk_note_account(None).is_ok_and(|a| self.talk_note_refused(&a).is_none())
    }

    fn talk_note_refused(&self, account: &str) -> Option<&'static str> {
        if !self.talk_caps(account).is_some_and(|c| c.note) {
            return Some(NOT_THERE);
        }
        None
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
    /// ask. What an agent looks for is kept beside the window's; the same looked for again is asked
    /// once.
    pub(crate) fn talk_look_for_rooms(&mut self, account: &str, term: &str) -> Result<u64, CmdError> {
        self.talk_group_account(account)?;
        if let Some(why) = self.talk_open_rooms_refused(account) {
            return Err(CmdError::Disabled(why.into()));
        }
        if self.talk_offline(account) {
            return Err(CmdError::Disabled(TALK_AWAY.into()));
        }
        let ask = self.fresh_id();
        let by_agent = self.talk_chats.groups.by_agent;
        let e = &mut self.talk_chats.entering;
        let list = if by_agent { &mut e.agents } else { &mut e.listed };
        let before = list.take_if(|l| l.account == account);
        if let Some(l) = &before
            && l.term == term
            && let Some(ask) = l.waiting
        {
            *list = before;
            return Ok(ask);
        }
        // What was found stays until the answer: the list doesn't blink as one types.
        let rooms = before.map(|l| l.rooms).unwrap_or_default();
        *list = Some(TalkListed { account: account.to_string(), term: term.to_string(), rooms, waiting: Some(ask), error: None });
        self.push_job(Job::Talk { job: talk::Job::Listed { account: account.to_string(), ask, term: term.to_string() } });
        Ok(ask)
    }

    /// The open conversation `token` of `account`'s server joined, one of a list that was read; the
    /// ask. One the user is in already opens, with nothing asked.
    pub(crate) fn talk_enter(&mut self, account: &str, token: &str, password: Option<Secret>) -> Result<u64, CmdError> {
        self.talk_group_account(account)?;
        if self.talk_chats.entering.listed_room(account, token).is_none() {
            return Err(CmdError::Params("`token` names a conversation `talk.openRooms` found".into()));
        }
        if let Some(why) = self.talk_open_rooms_refused(account) {
            return Err(CmdError::Disabled(why.into()));
        }
        self.talk_can_enter()?;
        let row = talk::row_id(account, token);
        if self.talk_chats.row(&row).is_some() {
            self.talk_chats.entering.going = None;
            self.talk_entered_in(row);
            return Ok(self.fresh_id());
        }
        if self.talk_offline(account) {
            return Err(CmdError::Disabled(TALK_AWAY.into()));
        }
        let (ask, account, token) = (self.fresh_id(), account.to_string(), token.to_string());
        self.talk_chats.entering.going = Some(TalkEntering::Waiting { ask, account: account.clone(), token: Some(token.clone()) });
        self.push_job(Job::Talk { job: talk::Job::Enter { account, ask, token, password } });
        Ok(ask)
    }

    /// The user's conversation with themself on `account`'s server, open, or asked for when it isn't
    /// listed.
    pub(crate) fn talk_open_note(&mut self, account: Option<&str>) -> Result<TalkNoted, CmdError> {
        let account = self.talk_note_account(account)?;
        if let Some(why) = self.talk_note_refused(&account) {
            return Err(CmdError::Disabled(why.into()));
        }
        if let Some(row) = self.talk_note_row(&account).map(str::to_string) {
            self.talk_entered_in(row.clone());
            return Ok(TalkNoted::Chat(row));
        }
        // Asked for twice, it is opened once.
        if let Some(TalkEntering::Waiting { ask, account: a, token: None }) = &self.talk_chats.entering.going
            && *a == account
        {
            return Ok(TalkNoted::Asked(*ask));
        }
        self.talk_can_enter()?;
        if self.talk_offline(&account) {
            return Err(CmdError::Disabled(TALK_AWAY.into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.entering.going = Some(TalkEntering::Waiting { ask, account: account.clone(), token: None });
        self.push_job(Job::Talk { job: talk::Job::Note { account, ask } });
        Ok(TalkNoted::Asked(ask))
    }

    /// One at a time: which of two opens would be a matter of luck.
    fn talk_can_enter(&self) -> Result<(), CmdError> {
        match self.talk_chats.entering.going {
            Some(TalkEntering::Waiting { .. }) => Err(CmdError::Disabled(BEING_JOINED.into())),
            _ => Ok(()),
        }
    }

    /// The listed conversation `row`, just entered, open: the window leaves what it shows in its
    /// place, but for a conversation being made, whose own end does.
    fn talk_entered_in(&mut self, row: String) {
        if !matches!(self.talk_chats.groups.starting, Some(TalkStarting::Waiting { .. })) {
            self.talk_chats.groups.started = Some(TalkStarted { chat: row.clone(), left: Vec::new(), sent: true });
        }
        self.talk_show(Some(row));
    }

    /// Why the last conversation wasn't joined (its token), or the note opened (none), once: for
    /// the window to say.
    pub fn take_talk_not_entered(&mut self) -> Option<(Option<String>, NotEntered)> {
        match self.talk_chats.entering.going.take_if(|g| matches!(g, TalkEntering::Failed { .. }))? {
            TalkEntering::Failed { token, why } => Some((token, why)),
            TalkEntering::Waiting { .. } => None,
        }
    }

    /// [`talk::Event::ListedFound`]: for the search waited for only. A failure leaves what was found
    /// before.
    pub(in super::super) fn talk_listed_found(&mut self, account: &str, ask: u64, result: Result<Vec<ListedRoom>, String>) {
        let e = &mut self.talk_chats.entering;
        let Some(l) = [&mut e.listed, &mut e.agents].into_iter().flatten().find(|l| l.account == account && l.waiting == Some(ask)) else { return };
        l.waiting = None;
        match result {
            Ok(rooms) => {
                let mut kept: Vec<ListedRoom> = Vec::new();
                for r in rooms.into_iter().take(LISTED_MAX) {
                    if valid_token(&r.token) && !kept.iter().any(|k| k.token == r.token) {
                        let description = r.description.chars().take(LISTED_TEXT).collect();
                        kept.push(ListedRoom { name: bounded_name(&r.name), description, ..r });
                    }
                }
                (l.rooms, l.error) = (kept, None);
            }
            Err(why) => l.error = Some(bounded_name(&why)),
        }
    }

    /// [`talk::Event::Entered`], for the note too: for what is waited for only. It is listed (until
    /// the worker's list says it) and open; an answer about another conversation opens nothing.
    pub(in super::super) fn talk_entered(&mut self, account: &str, ask: u64, result: Result<Box<TalkRoom>, NotEntered>) {
        let going = &mut self.talk_chats.entering.going;
        let waited = |g: &mut TalkEntering| matches!(g, TalkEntering::Waiting { ask: k, account: a, .. } if *k == ask && a == account);
        let Some(TalkEntering::Waiting { token, .. }) = going.take_if(waited) else { return };
        let asked_for = |room: &TalkRoom| match &token {
            Some(token) => room.token == *token && matches!(room.kind, ChatKind::Group | ChatKind::Public),
            None => valid_token(&room.token) && room.kind == ChatKind::NoteToSelf,
        };
        let room = match result.and_then(|room| if asked_for(&room) { Ok(*room) } else { Err(NotEntered::Refused { status: 0 }) }) {
            Ok(room) => room,
            Err(why) => {
                *going = Some(TalkEntering::Failed { token, why });
                return;
            }
        };
        let row = talk::row_id(account, &room.token);
        let last_activity = if room.last_activity > 0 { room.last_activity } else { self.clock.now };
        let t = &mut self.talk_chats;
        if let Some(a) = t.accounts.get_mut(account) {
            // Listed meanwhile, the list's word stands.
            a.rooms.entry(room.token.clone()).or_insert(TalkRoom { name: bounded_name(&room.name), status: None, last_activity, ..room });
        }
        t.remake_rows();
        self.talk_entered_in(row);
    }
}
