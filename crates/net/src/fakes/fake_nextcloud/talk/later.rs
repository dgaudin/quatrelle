// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages the fake Nextcloud's Talk sends later (`…/chat/<token>/schedule`): the user's own,
//! in each room ([`ChatRoom::laters`]). Coupled to the feature `scheduled-messages`; a room of
//! another server has none.
//!
//! Not written yet: 501 to everything.

use super::rooms::error;
use super::*;

/// How the fake takes what is to be sent later.
#[derive(Clone, Debug, Default)]
pub struct Scheduling {
    /// The next call is answered with this status and this word, nothing done.
    pub refuse_next: Option<(u16, &'static str)>,
}

/// A message waiting, as the server keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeLater {
    /// 64 bits written in digits.
    pub id: String,
    pub text: String,
    /// When it goes, in seconds since 1970 (`sendAt`).
    pub at: i64,
}

impl FakeLater {
    pub fn new(id: &str, text: &str, at: i64) -> FakeLater {
        FakeLater { id: id.into(), text: text.into(), at }
    }
}

impl ChatRoom {
    /// What the room says of them (`hasScheduledMessages`): how many there are.
    pub(super) fn scheduled_said(&self) -> Value {
        json!(self.laters.iter().filter(|l| !l.id.is_empty() && !l.text.is_empty() && l.at > 0).count())
    }
}

impl Data {
    /// A call to `…/chat/<token>/schedule` of the room at `at`, or to one of its messages (`id`).
    pub(super) fn schedule_call(&mut self, at: usize, _method: &str, _id: Option<&str>, _sent: &[(String, String)], _body: &[u8]) -> (u16, Value) {
        if self.lacks("scheduled-messages") || self.chat.rooms.get(at).is_none_or(|r| !r.remote.is_empty()) {
            return ocs(404, json!({}));
        }
        match self.chat.scheduling.refuse_next.take() {
            Some((status, why)) => error(status, why),
            None => ocs(501, json!({})),
        }
    }
}
