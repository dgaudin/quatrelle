// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The open room's polls, as the engine keeps them ([`Polls`]): those the window asked for
//! (`talk.poll`), a vote or an end going out, and the making of one. Asked now or never: none of
//! it waits in the outbox, where it could go once the poll has ended.
//!
//! What is hostile here: a poll is a stranger's (the worker brought it within the model's bounds,
//! the engine checks it is one of the open room it asked for), and the commands' params, checked
//! before anything is asked: a vote names answers the poll has, in a poll shown whole. Only the
//! polls the window shows are read, and at most [`talk::POLLS_KEPT`] are kept: someone who posts
//! more of them than that makes the oldest go, never the reading start again and again.

use quatrelle_model::pim::talk::{
    NewPoll, POLL_ANSWER, POLL_CLOSED_ROOM, POLL_CUT, POLL_ENDED, POLL_GONE, POLL_NAMES, POLL_NOT_HERE, POLL_NOT_YOURS, POLL_OFFLINE,
    POLL_OPTIONS_READ, POLL_QUESTION, POLLS_KEPT, TalkPoll, poll_number,
};
use quatrelle_model::pim::teams::{Attachment, Sender, short_line};

use super::super::*;

/// How long the answer to a poll asked for is waited for, in seconds: asked again after that when
/// the window still wants it.
const ASKED_SECS: i64 = 60;

/// Where the making of a poll stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PollMaking {
    /// Asked, `ask` its number: the window waits.
    Waiting { ask: u64 },
    /// It is in the conversation: the window closes.
    Made,
    /// It isn't, or its answer was lost: why, one of the model's sentences. What was typed stays.
    Failed { why: String },
}

/// The polls of the open room.
#[derive(Clone, Debug, Default)]
pub struct Polls {
    /// As the server last said them, by number; at most [`talk::POLLS_KEPT`].
    pub known: HashMap<i64, TalkPoll>,
    /// Asked for and not answered.
    pub asked: HashSet<i64>,
    /// When each of `asked` was, by the clock's seconds.
    pub asked_at: HashMap<i64, i64>,
    /// No longer on the server: shown by their question alone.
    pub gone: HashSet<i64>,
    /// A vote or an end going out, by poll: its buttons wait for the answer.
    pub changing: HashMap<i64, u64>,
    /// Why the last vote in a poll, or its end, wasn't taken, by poll; until it is asked again.
    pub refused: HashMap<i64, String>,
    /// How the making last asked for went; none again as soon as another is asked, and when that
    /// one is refused before it goes.
    pub making: Option<PollMaking>,
}

impl Polls {
    /// Whether poll `n` is one the window asked for in this room.
    fn holds(&self, n: i64) -> bool {
        self.known.contains_key(&n) || self.asked.contains(&n) || self.gone.contains(&n)
    }

    /// Everything of poll `n` let go.
    fn forget(&mut self, n: i64) {
        self.known.remove(&n);
        self.answered(n);
        self.gone.remove(&n);
        self.changing.remove(&n);
        self.refused.remove(&n);
    }

    /// Poll `n` is no longer waited for.
    fn answered(&mut self, n: i64) {
        self.asked.remove(&n);
        self.asked_at.remove(&n);
    }

    /// Room for poll `n` among the [`POLLS_KEPT`]; false when there is none. One the window no
    /// longer shows (not in `shown`) goes first, the oldest; else the oldest of all when `n` is
    /// newer. So the polls of a window that shows too many settle on its newest, none asked for in
    /// turns with another.
    fn room_for(&mut self, n: i64, shown: &HashSet<i64>) -> bool {
        let held: HashSet<i64> = self.known.keys().chain(&self.asked).chain(&self.gone).copied().collect();
        if held.contains(&n) || held.len() < POLLS_KEPT {
            return true;
        }
        let unseen = held.iter().filter(|h| !shown.contains(h)).min();
        match unseen.or_else(|| held.iter().min().filter(|h| **h < n)).copied() {
            Some(out) => {
                self.forget(out);
                true
            }
            None => false,
        }
    }
}

/// `p` within the model's bounds, as the worker gives it: what doesn't fit is let go, and the poll
/// said cut when that is an answer or a vote of the user's.
fn bounded(mut p: TalkPoll) -> TalkPoll {
    p.cut |= p.options.len() > POLL_OPTIONS_READ;
    p.options.truncate(POLL_OPTIONS_READ);
    p.question = short_line(&p.question, POLL_QUESTION);
    p.options.iter_mut().for_each(|o| *o = short_line(o, POLL_ANSWER));
    let answers = p.options.len();
    let known = |n: u32| usize::try_from(n).is_ok_and(|n| n < answers);
    p.cut |= p.mine.iter().any(|n| !known(*n));
    p.mine.retain(|n| known(*n));
    p.mine.sort_unstable();
    p.mine.dedup();
    if let Some(votes) = p.votes.as_mut() {
        votes.truncate(answers);
    }
    p.details.retain(|(n, _)| known(*n));
    p.details.truncate(POLL_NAMES);
    p
}

/// A poll of the open room about to be changed.
struct Aimed {
    account: String,
    token: String,
    room: TalkRoom,
    poll: TalkPoll,
}

impl TalkChats {
    /// Whether the user can write in `chat` (a row id), the room `room`, now: they may, and it isn't
    /// a waiting room to them.
    fn writable(&self, chat: &str, room: &TalkRoom) -> bool {
        self.can_write(chat) && (!room.lobby || room.moderates())
    }

    /// Why no poll can be made in `chat` (a row id), the room `room`; none when one can.
    fn no_poll_in(&self, chat: &str, room: &TalkRoom) -> Option<&'static str> {
        if matches!(room.kind, ChatKind::OneOnOne | ChatKind::NoteToSelf) {
            Some(POLL_NOT_HERE)
        } else if !self.writable(chat, room) {
            Some(POLL_CLOSED_ROOM)
        } else {
            None
        }
    }
}

impl Session {
    /// Why polls can't be used now, for a command to say.
    pub(crate) fn talk_polls_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable()
    }

    /// Whether `account`'s server has polls.
    fn talk_has_polls(&self, account: &str) -> bool {
        self.talk_caps(account).is_some_and(|c| c.polls)
    }

    /// Whether the polls of `chat` (a row id) can be read: its account's server has them.
    pub fn talk_reads_polls(&self, chat: &str) -> bool {
        self.talk_polls_unavailable().is_none() && self.talk_aimed(chat).is_ok_and(|(account, ..)| self.talk_has_polls(&account))
    }

    /// Whether a poll can be made in `chat` (a row id): offered only where it is. Being offline
    /// doesn't take the offer away: the making says it.
    pub fn talk_can_poll(&self, chat: &str) -> bool {
        self.talk_aimed(chat).is_ok_and(|(account, _, room)| self.talk_has_polls(&account) && self.talk_chats.no_poll_in(chat, &room).is_none())
    }

    /// Whether the user can end `poll` of `chat`: its author, or a moderator, where the
    /// conversation can be written in.
    pub fn talk_can_end_poll(&self, chat: &str, poll: &TalkPoll) -> bool {
        self.talk_aimed(chat).is_ok_and(|(account, _, room)| {
            !poll.closed && self.talk_has_polls(&account) && self.talk_chats.writable(chat, &room) && self.talk_ends_poll(&account, &room, poll)
        })
    }

    /// Whether `poll` is the user's, or `room` one they moderate.
    fn talk_ends_poll(&self, account: &str, room: &TalkRoom, poll: &TalkPoll) -> bool {
        let me = self.talk_me(account);
        room.moderates() || (!me.is_empty() && matches!(&poll.author, Sender::User { id, .. } if *id == me))
    }

    /// The open room `chat`, listed and on a server with polls: its account, token and room.
    fn talk_poll_room(&self, chat: &str) -> Result<(String, String, TalkRoom), CmdError> {
        self.talk_still_open(chat)?;
        let (account, token, room) = self.talk_aimed(chat)?;
        if !self.talk_has_polls(&account) {
            return Err(CmdError::Disabled("this Nextcloud server's Talk has no polls".into()));
        }
        Ok((account, token, room))
    }

    /// The numbers of the polls the window's messages show.
    fn talk_polls_shown(&self) -> HashSet<i64> {
        let t = &self.talk_chats;
        let messages = t.window.iter().chain(t.thread_messages()).filter(|m| m.deleted.is_none());
        messages.flat_map(|m| &m.attachments).filter_map(|a| if let Attachment::Poll { id, .. } = a { poll_number(id) } else { None }).collect()
    }

    /// Poll `poll` (its number, as a message says it) of the open room `chat` asked for; whether
    /// it was: not again while its answer is waited for ([`ASKED_SECS`] at most), nor once it is
    /// gone, nor while the account is offline (the window asks again later), nor when the window
    /// shows more polls than are kept, all newer.
    pub(crate) fn talk_ask_poll(&mut self, chat: &str, poll: &str) -> Result<bool, CmdError> {
        let (account, room, _) = self.talk_poll_room(chat)?;
        let n = numbered_poll(poll)?;
        let shown = self.talk_polls_shown();
        if !shown.contains(&n) {
            return Err(CmdError::Disabled("that poll isn't in the open conversation".into()));
        }
        let now = self.clock.now;
        let offline = self.talk_offline(&account);
        let p = &mut self.talk_chats.polls;
        let waited = p.asked.contains(&n) && p.asked_at.get(&n).is_some_and(|at| now.saturating_sub(*at) < ASKED_SECS);
        if offline || waited || p.gone.contains(&n) || !p.room_for(n, &shown) {
            return Ok(false);
        }
        p.asked.insert(n);
        p.asked_at.insert(n, now);
        self.push_job(Job::Talk { job: talk::Job::Poll { account, room, poll: n } });
        Ok(true)
    }

    /// `poll` made in the open room `chat`, in the open thread when `place` says so; its ask. Asked
    /// once, and never kept waiting.
    pub(crate) fn talk_make_poll(&mut self, chat: &str, poll: NewPoll, place: talk::Place) -> Result<u64, CmdError> {
        self.talk_chats.polls.making = None;
        let (account, token, room) = self.talk_poll_room(chat)?;
        if let Some(why) = self.talk_chats.no_poll_in(chat, &room) {
            return Err(CmdError::Disabled(why.into()));
        }
        poll.check().map_err(|e| CmdError::Params(e.said().into()))?;
        if self.talk_offline(&account) {
            return Err(CmdError::Failed(POLL_OFFLINE.into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.polls.making = Some(PollMaking::Waiting { ask });
        self.push_job(Job::Talk { job: talk::Job::MakePoll { account, room: token, ask, poll, place } });
        Ok(ask)
    }

    /// Poll `poll` of the open room `chat`, to be voted in or ended: read, not ended, in a room
    /// that can be written in, and nothing of the user's on its way to it.
    fn talk_poll_aimed(&self, chat: &str, poll: &str) -> Result<Aimed, CmdError> {
        let (account, token, room) = self.talk_poll_room(chat)?;
        let n = numbered_poll(poll)?;
        let p = &self.talk_chats.polls;
        let refused = |why: &str| Err(CmdError::Disabled(why.into()));
        if p.gone.contains(&n) {
            return refused(POLL_GONE);
        }
        let Some(poll) = p.known.get(&n).cloned() else { return refused("read that poll first") };
        if poll.closed {
            return refused(POLL_ENDED);
        }
        if !self.talk_chats.writable(chat, &room) {
            return refused(POLL_CLOSED_ROOM);
        }
        if p.changing.contains_key(&n) {
            return refused("a vote or an end is on its way to that poll: wait for its answer");
        }
        Ok(Aimed { account, token, room, poll })
    }

    /// The change of poll `n` about to be asked: its ask, what the one before said forgotten.
    /// Offline it is refused, and the poll says so.
    fn talk_poll_changes(&mut self, account: &str, n: i64) -> Result<u64, CmdError> {
        if self.talk_offline(account) {
            self.talk_chats.polls.refused.insert(n, POLL_OFFLINE.into());
            return Err(CmdError::Failed(POLL_OFFLINE.into()));
        }
        let ask = self.fresh_id();
        self.talk_chats.polls.refused.remove(&n);
        self.talk_chats.polls.changing.insert(n, ask);
        Ok(ask)
    }

    /// The user's vote in `poll` of the open room `chat`: `options`, in place of the one before
    /// (none: taken back); its ask.
    pub(crate) fn talk_vote(&mut self, chat: &str, poll: &str, mut options: Vec<u32>) -> Result<u64, CmdError> {
        let Aimed { account, token, poll, .. } = self.talk_poll_aimed(chat, poll)?;
        if !poll.votable() {
            return Err(CmdError::Disabled(POLL_CUT.into()));
        }
        if !poll.choice_ok(&options) {
            return Err(CmdError::Params("`options` are answers of the poll, each once, no more than it takes".into()));
        }
        options.sort_unstable();
        let ask = self.talk_poll_changes(&account, poll.id)?;
        self.push_job(Job::Talk { job: talk::Job::Vote { account, room: token, ask, poll: poll.id, options } });
        Ok(ask)
    }

    /// `poll` of the open room `chat` ended; its ask.
    pub(crate) fn talk_end_poll(&mut self, chat: &str, poll: &str) -> Result<u64, CmdError> {
        let Aimed { account, token, room, poll } = self.talk_poll_aimed(chat, poll)?;
        if !self.talk_ends_poll(&account, &room, &poll) {
            return Err(CmdError::Disabled(POLL_NOT_YOURS.into()));
        }
        let ask = self.talk_poll_changes(&account, poll.id)?;
        self.push_job(Job::Talk { job: talk::Job::ClosePoll { account, room: token, ask, poll: poll.id } });
        Ok(ask)
    }

    /// Whether room `room` of `account` is the open one.
    fn talk_poll_here(&self, account: &str, room: &str) -> bool {
        self.talk_chats.open.as_deref() == Some(talk::row_id(account, room).as_str())
    }

    /// [`talk::Event::Poll`]: taken for the open room, and only a poll the window asked for.
    pub(in super::super) fn talk_poll_said(&mut self, account: &str, room: &str, poll: TalkPoll) {
        if !self.talk_poll_here(account, room) || !self.talk_chats.polls.holds(poll.id) {
            return;
        }
        let p = &mut self.talk_chats.polls;
        p.answered(poll.id);
        p.gone.remove(&poll.id);
        p.known.insert(poll.id, bounded(poll));
    }

    /// [`talk::Event::PollDone`]: how the making waited for went, or a vote or an end of the open
    /// room; one of a room left is passed over.
    pub(in super::super) fn talk_poll_done(&mut self, account: &str, ask: u64, error: Option<String>) {
        if self.talk_chats.open.as_deref().and_then(talk::split_row_id).is_none_or(|(a, _)| a != account) {
            return;
        }
        let error = error.map(|why| bounded_name(&why));
        let p = &mut self.talk_chats.polls;
        if p.making == Some(PollMaking::Waiting { ask }) {
            p.making = Some(error.map_or(PollMaking::Made, |why| PollMaking::Failed { why }));
            return;
        }
        let Some(n) = p.changing.iter().find(|(_, a)| **a == ask).map(|(n, _)| *n) else { return };
        p.changing.remove(&n);
        if let Some(why) = error {
            p.refused.insert(n, why);
        }
    }

    /// [`talk::Event::PollGone`]: a poll the window asked for goes back to its question.
    pub(in super::super) fn talk_poll_gone(&mut self, account: &str, room: &str, poll: i64) {
        if !self.talk_poll_here(account, room) || !self.talk_chats.polls.holds(poll) {
            return;
        }
        let p = &mut self.talk_chats.polls;
        p.forget(poll);
        p.gone.insert(poll);
    }
}

/// The `poll` param as the server numbers it: it goes into an address.
fn numbered_poll(poll: &str) -> Result<i64, CmdError> {
    poll_number(poll).ok_or_else(|| CmdError::Params("`poll` is a poll's number: one to nineteen digits".into()))
}
