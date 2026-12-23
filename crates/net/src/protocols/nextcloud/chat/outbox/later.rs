// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's messages the server sends later in a room: read ([`Job::Laters`]), made
//! ([`Job::MakeLater`]), changed ([`Job::ChangeLater`]) and deleted ([`Job::DropLater`]). They are
//! the server's to keep and to send: nothing of them is in the copy, nor in the outbox beside.
//!
//! Not written yet: nothing is asked of the server.
//!
//! [`Job::Laters`]: quatrelle_model::pim::talk::Job::Laters
//! [`Job::MakeLater`]: quatrelle_model::pim::talk::Job::MakeLater
//! [`Job::ChangeLater`]: quatrelle_model::pim::talk::Job::ChangeLater
//! [`Job::DropLater`]: quatrelle_model::pim::talk::Job::DropLater

use std::time::Duration;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, LaterError, NOT_YET, NewLater, TalkLater};

use super::super::worker::{Worker, token_of};

/// What the worker holds of the scheduled messages, in memory only.
#[derive(Default)]
pub(in super::super) struct Laters {
    /// The soonest a room's are read again by the worker itself: a while after one was to go.
    next: Option<Duration>,
}

/// The user's scheduled messages of a `…/schedule` answer, the soonest first, within the bounds of
/// the model. A fuzz target.
pub fn laters_of(_body: &[u8]) -> Result<Vec<TalkLater>, NextcloudError> {
    Err(NextcloudError::Failed(NOT_YET.into()))
}

/// What is asked of a scheduled message.
enum Wish<'a> {
    Make(&'a NewLater),
    Change(&'a str, &'a NewLater),
    Drop(&'a str),
}

impl Worker {
    /// The user's scheduled messages of `room` (a token or a row's id).
    pub(in super::super) fn laters_job(&mut self, room: &str, ask: u64) {
        self.laters_read(room, ask, Err(LaterError::Refused { status: 0 }));
    }

    /// `later` to be sent in `room` by the server, at its time.
    pub(in super::super) fn make_later_job(&mut self, room: &str, ask: u64, later: &NewLater) {
        self.wish(room, ask, &Wish::Make(later));
    }

    /// The scheduled message `id` of `room` is now `later`.
    pub(in super::super) fn change_later_job(&mut self, room: &str, ask: u64, id: &str, later: &NewLater) {
        self.wish(room, ask, &Wish::Change(id, later));
    }

    /// The scheduled message `id` of `room` isn't to be sent.
    pub(in super::super) fn drop_later_job(&mut self, room: &str, ask: u64, id: &str) {
        self.wish(room, ask, &Wish::Drop(id));
    }

    /// One write at a time, then the list: how it went is told, then what waits now.
    fn wish(&mut self, room: &str, ask: u64, wish: &Wish<'_>) {
        let error = match wish {
            Wish::Make(later) | Wish::Change(_, later) if later.text.trim().is_empty() => LaterError::Refused { status: 0 },
            Wish::Change(id, _) | Wish::Drop(id) if id.is_empty() => LaterError::Gone,
            Wish::Make(_) | Wish::Change(..) | Wish::Drop(_) => LaterError::Refused { status: 0 },
        };
        self.emit(Event::LaterDone { account: self.account.clone(), room: said_of(room), ask, error: Some(error) });
        self.laters_job(room, ask);
    }

    fn laters_read(&self, room: &str, ask: u64, result: Result<Vec<TalkLater>, LaterError>) {
        self.emit(Event::LatersRead { account: self.account.clone(), room: said_of(room), ask, result });
    }

    /// The scheduled messages due to be read again, read and told (`ask` 0).
    pub(in super::super) fn laters_turn(&mut self) {}

    /// When that is next due, if it is.
    pub(in super::super) fn laters_due(&self) -> Option<Duration> {
        self.laters.next
    }
}

/// The room a job names as the events say it: its token, else as it came.
fn said_of(room: &str) -> String {
    token_of(room).unwrap_or_else(|| room.to_string())
}
