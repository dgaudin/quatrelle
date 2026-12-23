// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's messages that wait on the server to be sent later, as the engine keeps them
//! ([`Laters`]): those of each conversation once asked for (`talk.scheduled`), one scheduled, changed
//! or deleted (`talk.schedule`, `talk.reschedule`, `talk.unschedule`), online only and one at a time.
//! Nothing of them is kept in the copy: the server sends them, Quatrelle can be closed.
//!
//! What is hostile here: the ids, texts and dates are the server's (the worker read them within
//! bounds), and the commands' params (an id is one of the list read, or nothing is asked). One the
//! server says it couldn't send may have gone: it is said so, and nothing is sent again on its own.

use quatrelle_model::pim::talk::{LATERS_MAX, LaterError, NOT_YET, NewLater, TalkLater};

use super::*;

/// Messages can be sent later: said once they can.
const WRITTEN: bool = false;

/// A conversation's messages that wait to be sent later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkLaters {
    /// The soonest first; none until the server has said.
    pub list: Option<Vec<TalkLater>>,
    /// The ask waited for.
    pub waiting: Option<u64>,
    /// Why the last thing asked wasn't done, or the list not read.
    pub error: Option<LaterError>,
}

/// What the engine keeps of the messages to be sent later.
#[derive(Debug, Default)]
pub(crate) struct Laters {
    /// By conversation (a row id): the window's and an agent's alike.
    rooms: HashMap<String, TalkLaters>,
}

impl Laters {
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        self.rooms.retain(|row, _| talk::split_row_id(row).is_some_and(|(a, _)| a != account));
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.rooms.remove(row);
    }
}

impl TalkChats {
    /// The messages of conversation `chat` (a row id) that wait to be sent later, once asked for.
    pub fn laters(&self, chat: &str) -> Option<&TalkLaters> {
        self.laters.rooms.get(chat)
    }

    /// The message `id` among them.
    pub fn later(&self, chat: &str, id: &str) -> Option<&TalkLater> {
        self.laters(chat)?.list.as_ref()?.iter().find(|l| l.id == id)
    }
}

impl Session {
    /// Whether some account's server sends messages later: their list then has its place in the
    /// menus.
    pub(in crate::session::pim::chats) fn talk_has_laters(&self) -> bool {
        WRITTEN && self.talk_some_can(|c| c.later)
    }

    /// Whether a message can be sent later to `chat` (a row id).
    pub fn talk_can_schedule(&self, chat: &str) -> bool {
        self.talk_schedule_refused(chat).is_none()
    }

    /// Whether the messages of `chat` that wait to be sent later can be shown.
    pub fn talk_can_scheduled(&self, chat: &str) -> bool {
        self.talk_laters_refused(chat).is_none()
    }

    /// Why no list of them can be had: the server doesn't send later, or the conversation is
    /// another server's.
    fn talk_laters_refused(&self, chat: &str) -> Option<&'static str> {
        let Ok((account, _, room)) = self.talk_aimed(chat) else { return Some("that conversation isn't listed") };
        if room.federated || !self.talk_caps(&account).is_some_and(|c| c.later) {
            return Some(NOT_THERE);
        }
        (!WRITTEN).then_some(NOT_YET)
    }

    fn talk_schedule_refused(&self, chat: &str) -> Option<&'static str> {
        if self.talk_chats.room(chat).is_some() && !self.talk_chats.can_write(chat) {
            return Some("this conversation is read-only");
        }
        self.talk_laters_refused(chat)
    }

    /// The messages of `chat` that wait to be sent later asked for; the ask.
    pub(crate) fn talk_ask_laters(&mut self, chat: &str) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        Err(CmdError::Disabled(self.talk_laters_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// `later` (checked: [`NewLater::check`]) to be sent in `chat` by its server; the ask.
    pub(crate) fn talk_schedule(&mut self, chat: &str, _later: NewLater) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        Err(CmdError::Disabled(self.talk_schedule_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// The scheduled message `id` of `chat` is to be `later` (checked), or, without one, deleted; the
    /// ask. Only one of the list read.
    pub(crate) fn talk_reschedule(&mut self, chat: &str, id: &str, _later: Option<NewLater>) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        if self.talk_chats.later(chat, id).is_none() {
            return Err(CmdError::Params("`scheduled` names a message of the list `talk.scheduled` read".into()));
        }
        Err(CmdError::Disabled(self.talk_laters_refused(chat).unwrap_or(NOT_YET).into()))
    }

    /// [`talk::Event::LatersRead`]: taken for the ask waited for, or (`ask` 0) read again by the
    /// worker itself. One that couldn't be read leaves the list there was.
    pub(in super::super) fn talk_laters_read(&mut self, account: &str, room: &str, ask: u64, result: Result<Vec<TalkLater>, LaterError>) {
        let row = talk::row_id(account, room);
        if self.talk_chats.room(&row).is_none() {
            return;
        }
        let l = self.talk_chats.laters.rooms.entry(row).or_default();
        if ask != 0 && l.waiting != Some(ask) {
            return;
        }
        l.waiting.take_if(|a| *a == ask);
        match result {
            Ok(list) => (l.list, l.error) = (Some(list.into_iter().take(LATERS_MAX).collect()), None),
            Err(why) => l.error = Some(why),
        }
    }

    /// [`talk::Event::LaterDone`]: how it went; the list comes after, for the same ask.
    pub(in super::super) fn talk_later_done(&mut self, account: &str, room: &str, ask: u64, error: Option<LaterError>) {
        if let Some(l) = self.talk_chats.laters.rooms.get_mut(&talk::row_id(account, room)).filter(|l| l.waiting == Some(ask)) {
            l.error = error;
        }
    }
}
