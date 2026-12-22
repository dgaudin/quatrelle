// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Polls: one read, made, voted in and ended ([`Job::Poll`], [`Job::MakePoll`], [`Job::Vote`],
//! [`Job::ClosePoll`]), and those of the open room read again when it says someone voted in them.
//!
//! [`Job::Poll`]: quatrelle_model::pim::talk::Job::Poll
//! [`Job::MakePoll`]: quatrelle_model::pim::talk::Job::MakePoll
//! [`Job::Vote`]: quatrelle_model::pim::talk::Job::Vote
//! [`Job::ClosePoll`]: quatrelle_model::pim::talk::Job::ClosePoll

use std::time::Duration;

use quatrelle_model::pim::talk::{Event, NOT_YET, NewPoll, TalkPoll};

use super::super::worker::Worker;
use super::*;

/// The polls the window asked for, and when they are read again.
#[derive(Default)]
pub(in super::super) struct Ballots {
    /// The soonest one is read again.
    next: Option<Duration>,
}

/// The poll of a `/poll/<token>/<id>` answer, within the bounds of the model. A fuzz target.
pub fn poll_of(_body: &[u8]) -> Result<TalkPoll, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

impl Worker {
    /// Poll `poll` of `room` (a token or a row's id) to be read, now and at each vote said.
    pub(in super::super) fn poll_job(&mut self, _room: &str, _poll: i64) {}

    /// `poll` made in `room`, once.
    pub(in super::super) fn make_poll_job(&mut self, _room: &str, ask: u64, _poll: &NewPoll) {
        self.poll_done(ask, Some(NOT_YET.into()));
    }

    /// The user's vote in poll `poll`: `options`, in place of the one before.
    pub(in super::super) fn vote_job(&mut self, _room: &str, ask: u64, _poll: i64, _options: &[u32]) {
        self.poll_done(ask, Some(NOT_YET.into()));
    }

    /// Poll `poll` ended.
    pub(in super::super) fn close_poll_job(&mut self, _room: &str, ask: u64, _poll: i64) {
        self.poll_done(ask, Some(NOT_YET.into()));
    }

    fn poll_done(&self, ask: u64, error: Option<String>) {
        self.emit(Event::PollDone { account: self.account.clone(), ask, error });
    }

    /// A page of room `token` says these polls changed.
    pub(in super::super) fn polls_said(&mut self, _token: &str, _polls: &[i64]) {}

    /// The polls due, read and told.
    pub(in super::super) fn ballots(&mut self) {}

    /// When the next poll is due, if one is.
    pub(in super::super) fn ballots_due(&self) -> Option<Duration> {
        self.ballots.next
    }
}
