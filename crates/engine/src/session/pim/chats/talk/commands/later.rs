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

use std::collections::VecDeque;

use quatrelle_model::pim::talk::{LATERS_MAX, LaterError, NewLater, TalkLater};

use super::*;

/// The most writes waiting for their answer, and the most of those not made kept for the window.
const GOING_MAX: usize = 16;
/// How long after a list was asked for the line under the bar asks again, in seconds: a server that
/// says some wait and lists none, or that doesn't answer, isn't asked at every frame.
const ASK_AGAIN: i64 = 60;

/// A conversation's messages that wait to be sent later.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TalkLaters {
    /// The soonest first; none until the server has said.
    pub list: Option<Vec<TalkLater>>,
    /// The ask waited for.
    pub waiting: Option<u64>,
    /// Why the list couldn't be read the last time.
    pub error: Option<LaterError>,
    /// When it was last asked for, in seconds since 1970.
    asked_at: i64,
}

/// A message that wasn't scheduled, changed or deleted, for the window to say so.
#[derive(Clone, Debug, PartialEq)]
pub struct TalkLaterLeft {
    /// The conversation (a row id).
    pub chat: String,
    /// The scheduled message that was to change; none for one to be made.
    pub id: Option<String>,
    /// What `talk.schedule` was given, for its box to have it back.
    pub params: Value,
    pub why: LaterError,
}

/// A write the server hasn't answered.
#[derive(Debug)]
struct Going {
    chat: String,
    id: Option<String>,
    params: Value,
    by_agent: bool,
}

/// What the engine keeps of the messages to be sent later.
#[derive(Debug, Default)]
pub(crate) struct Laters {
    /// By conversation (a row id): the window's and an agent's alike.
    rooms: HashMap<String, TalkLaters>,
    /// The writes on their way, by their ask: kept when their conversation goes, what was written
    /// isn't lost with it.
    going: HashMap<u64, Going>,
    /// Those that weren't made, until the window takes them.
    left: VecDeque<TalkLaterLeft>,
}

impl Laters {
    /// `account` is no longer read: no answer comes for what was on its way, which may be made.
    pub(in super::super) fn forget_account(&mut self, account: &str) {
        let of = |row: &str| talk::split_row_id(row).is_none_or(|(a, _)| a == account);
        self.rooms.retain(|row, _| !of(row));
        let mut asks: Vec<u64> = self.going.iter().filter(|(_, g)| of(&g.chat)).map(|(ask, _)| *ask).collect();
        asks.sort_unstable();
        for ask in asks {
            if let Some(g) = self.going.remove(&ask) {
                // A change or a deletion asked again does no harm: only a new one may be there twice.
                let why = if g.id.is_some() { LaterError::Offline } else { LaterError::MaybeMade };
                self.leave(g, why);
            }
        }
    }

    pub(in super::super) fn forget_room(&mut self, row: &str) {
        self.rooms.remove(row);
    }

    /// `g` wasn't made: kept for the window, the oldest let go of past [`GOING_MAX`]; an agent's isn't.
    fn leave(&mut self, g: Going, why: LaterError) {
        if g.by_agent {
            return;
        }
        self.left.push_back(TalkLaterLeft { chat: g.chat, id: g.id, params: g.params, why });
        while self.left.len() > GOING_MAX {
            self.left.pop_front();
        }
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

    /// Whether the message `id` of `chat` is being changed or deleted: until the list says how it is
    /// now, or the window has taken why it couldn't be.
    pub fn later_going(&self, chat: &str, id: &str) -> bool {
        let same = |c: &str, i: Option<&str>| c == chat && i == Some(id);
        self.laters.going.values().any(|g| same(&g.chat, g.id.as_deref())) || self.laters.left.iter().any(|l| same(&l.chat, l.id.as_deref()))
    }
}

impl Session {
    /// Whether some account's server sends messages later: their list then has its place in the
    /// menus.
    pub(in crate::session::pim::chats) fn talk_has_laters(&self) -> bool {
        self.talk_some_can(|c| c.later)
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
        (room.federated || !self.talk_caps(&account).is_some_and(|c| c.later)).then_some(NOT_THERE)
    }

    fn talk_schedule_refused(&self, chat: &str) -> Option<&'static str> {
        if self.talk_chats.room(chat).is_some() && !self.talk_chats.can_write(chat) {
            return Some("this conversation is read-only");
        }
        self.talk_laters_refused(chat)
    }

    /// The server of `chat` can't be reached now: nothing of its scheduled messages can be asked.
    pub fn talk_away(&self, chat: &str) -> bool {
        self.talk_chats.account_of(chat).is_some_and(|a| self.talk_offline(a))
    }

    /// Whether the list of `chat` is to be asked for without the user doing anything: the server says
    /// some wait there and the list there is doesn't have them. Never offline, nor twice in
    /// [`ASK_AGAIN`].
    pub fn talk_wants_laters(&self, chat: &str) -> bool {
        let Some(waiting) = self.talk_chats.room(chat).map(|r| r.scheduled as usize).filter(|n| *n > 0) else { return false };
        let lacks = self.talk_chats.laters(chat).is_none_or(|l| {
            let has = l.list.as_ref().map_or(0, Vec::len);
            l.waiting.is_none() && has < waiting.min(LATERS_MAX) && (self.clock.now - l.asked_at).abs() >= ASK_AGAIN
        });
        lacks && self.talk_can_scheduled(chat) && !self.talk_away(chat)
    }

    /// Something of the scheduled messages of `chat` asked of its server, `refused` being why it can't
    /// be there; the ask. Now or never: nothing is kept to be asked once online.
    fn talk_later_ask(&mut self, chat: &str, refused: Option<&str>, job: impl FnOnce(String, String, u64) -> talk::Job) -> Result<u64, CmdError> {
        let (account, room, _) = self.talk_aimed(chat)?;
        if let Some(why) = refused {
            return Err(CmdError::Disabled(why.into()));
        }
        if self.talk_offline(&account) {
            return Err(CmdError::Failed(LaterError::Offline.said().into()));
        }
        let (ask, now) = (self.fresh_id(), self.clock.now);
        let l = self.talk_chats.laters.rooms.entry(talk::row_id(&account, &room)).or_default();
        (l.waiting, l.asked_at) = (Some(ask), now);
        self.push_job(Job::Talk { job: job(account, room, ask) });
        Ok(ask)
    }

    /// A write of `chat`'s (of its message `id`, or a new one, given as `params`), as
    /// [`Self::talk_later_ask`] asks.
    fn talk_later_write(
        &mut self,
        (chat, id, params): (&str, Option<&str>, Value),
        refused: Option<&str>,
        job: impl FnOnce(String, String, u64) -> talk::Job,
    ) -> Result<u64, CmdError> {
        if self.talk_chats.laters.going.len() >= GOING_MAX || id.is_some_and(|id| self.talk_chats.later_going(chat, id)) {
            return Err(CmdError::Disabled("the server hasn't answered yet: try again in a moment".into()));
        }
        let ask = self.talk_later_ask(chat, refused, job)?;
        let by_agent = self.talk_chats.groups.by_agent;
        self.talk_chats.laters.going.insert(ask, Going { chat: chat.to_string(), id: id.map(str::to_string), params, by_agent });
        Ok(ask)
    }

    /// The messages of `chat` that wait to be sent later asked for; the ask.
    pub(crate) fn talk_ask_laters(&mut self, chat: &str) -> Result<u64, CmdError> {
        let refused = self.talk_laters_refused(chat);
        self.talk_later_ask(chat, refused, |account, room, ask| talk::Job::Laters { account, room, ask })
    }

    /// `later` (checked: [`NewLater::check`]) to be sent in `chat` by its server; the ask. `params`,
    /// what the command was given, come back with a refusal ([`Self::take_talk_later_left`]).
    pub(crate) fn talk_schedule(&mut self, chat: &str, later: NewLater, params: &Value) -> Result<u64, CmdError> {
        let refused = self.talk_schedule_refused(chat);
        self.talk_later_write((chat, None, params.clone()), refused, |account, room, ask| talk::Job::MakeLater { account, room, ask, later })
    }

    /// The scheduled message `id` of `chat` is to be `later` (checked), or, without one, deleted; the
    /// ask. Only one of the list read.
    pub(crate) fn talk_reschedule(&mut self, chat: &str, id: &str, later: Option<NewLater>) -> Result<u64, CmdError> {
        self.talk_aimed(chat)?;
        if self.talk_chats.later(chat, id).is_none() {
            return Err(CmdError::Params("`scheduled` names a message of the list `talk.scheduled` read".into()));
        }
        let (refused, of) = (self.talk_laters_refused(chat), id.to_string());
        self.talk_later_write((chat, Some(id), Value::Null), refused, |account, room, ask| match later {
            Some(later) => talk::Job::ChangeLater { account, room, ask, id: of, later },
            None => talk::Job::DropLater { account, room, ask, id: of },
        })
    }

    /// How many messages of the user's own (not an agent's) are being scheduled: not known to be if
    /// Quatrelle closes now. A change or a deletion of one leaves it on the server, as it was.
    pub fn talk_laters_writing(&self) -> usize {
        self.talk_chats.laters.going.values().filter(|g| g.id.is_none() && !g.by_agent).count()
    }

    /// The oldest write that wasn't made, once, for the window: a new message goes back in its box.
    pub fn take_talk_later_left(&mut self) -> Option<TalkLaterLeft> {
        self.talk_chats.laters.left.pop_front()
    }

    /// [`talk::Event::LatersRead`]: taken for the ask waited for, or (`ask` 0) read again by the
    /// worker itself. One that couldn't be read leaves the list there was.
    pub(in super::super) fn talk_laters_read(&mut self, account: &str, room: &str, ask: u64, result: Result<Vec<TalkLater>, LaterError>) {
        let row = talk::row_id(account, room);
        // The last word on what was written with this ask.
        if self.talk_chats.laters.going.get(&ask).is_some_and(|g| g.chat == row) {
            self.talk_chats.laters.going.remove(&ask);
        }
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

    /// [`talk::Event::LaterDone`]: how it went; the list comes after, for the same ask. What wasn't
    /// done goes back to the window; an agent's is said as a notice, never put in the user's box.
    pub(in super::super) fn talk_later_done(&mut self, account: &str, room: &str, ask: u64, error: Option<LaterError>) {
        let laters = &mut self.talk_chats.laters;
        let (Some(why), Some(g)) = (error, laters.going.get(&ask)) else { return };
        if g.chat != talk::row_id(account, room) {
            return;
        }
        let Some(g) = laters.going.remove(&ask) else { return };
        if g.by_agent {
            self.talk_chats.error = Some(why.said().into());
        } else {
            laters.leave(g, why);
        }
    }
}
