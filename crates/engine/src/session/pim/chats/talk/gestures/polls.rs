// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The open room's polls, as the engine keeps them ([`Polls`]): those the window asked for
//! (`talk.poll`), a vote or an end going out, and the making of one. Asked now or never: none of
//! it waits in the outbox, where it could go once the poll has ended.
//!
//! What is hostile here: a poll is a stranger's (the worker brought it within the model's bounds,
//! the engine checks it is one of the open room it asked for), and the commands' params, checked
//! before anything is asked: a vote names answers the poll has, in a poll shown whole.

use quatrelle_model::pim::talk::{NOT_YET, NewPoll, TalkPoll};

use super::super::*;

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
    /// No longer on the server: shown by their question alone.
    pub gone: HashSet<i64>,
    /// A vote or an end going out, by poll: its buttons wait for the answer.
    pub changing: HashMap<i64, u64>,
    /// Why the last vote in a poll, or its end, wasn't taken, by poll; until it is asked again.
    pub refused: HashMap<i64, String>,
    /// The making last asked for, until the window takes note of it ([`Session::talk_poll_noted`]).
    pub making: Option<PollMaking>,
}

impl Session {
    /// Why polls can't be used now, for a command to say.
    pub(crate) fn talk_polls_unavailable(&self) -> Option<&'static str> {
        self.talk_unavailable().or(Some(NOT_YET))
    }

    /// Whether a poll can be made in `chat` (a row id): offered only where it is.
    pub fn talk_can_poll(&self, _chat: &str) -> bool {
        false
    }

    /// Whether the user can end `poll` of `chat`: its author, or a moderator, where the
    /// conversation can be written in.
    pub fn talk_can_end_poll(&self, _chat: &str, _poll: &TalkPoll) -> bool {
        false
    }

    /// Poll `poll` (its number, as a message says it) of the open room `chat` asked for; whether
    /// it was: not again while its answer is waited for.
    pub(crate) fn talk_ask_poll(&mut self, _chat: &str, _poll: &str) -> Result<bool, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// `poll` made in the open room `chat`; its ask.
    pub(crate) fn talk_make_poll(&mut self, _chat: &str, _poll: NewPoll) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// The user's vote in `poll` of the open room `chat`: `options`, in place of the one before
    /// (none: taken back); its ask.
    pub(crate) fn talk_vote(&mut self, _chat: &str, _poll: &str, _options: Vec<u32>) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// `poll` of the open room `chat` ended; its ask.
    pub(crate) fn talk_end_poll(&mut self, _chat: &str, _poll: &str) -> Result<u64, CmdError> {
        Err(CmdError::Disabled(NOT_YET.into()))
    }

    /// The window has taken note of how the making went: said once.
    pub fn talk_poll_noted(&mut self) {
        self.talk_chats.polls.making = None;
    }

    /// [`talk::Event::Poll`].
    pub(in super::super) fn talk_poll_said(&mut self, _account: &str, _room: &str, _poll: TalkPoll) {}

    /// [`talk::Event::PollDone`].
    pub(in super::super) fn talk_poll_done(&mut self, _account: &str, _ask: u64, _error: Option<String>) {}

    /// [`talk::Event::PollGone`].
    pub(in super::super) fn talk_poll_gone(&mut self, _account: &str, _room: &str, _poll: i64) {}
}
