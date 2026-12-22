// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages that expire: Talk dates the end of a message (`expirationTimestamp`), and past it the
//! message goes from everywhere it is shown or kept, without a word. Whatever carries a message's
//! words carries its end: the message itself, its quote in an answer, a room's last message, a
//! pinned message, a search result. The time is the caller's: nothing here reads a clock.

use super::super::teams::{ChatMessage, Quote};
use super::TalkRoom;

/// Whether an end at `end` (milliseconds since 1970; none: never) is past at `now` (seconds).
pub fn is_over(end: Option<i64>, now: i64) -> bool {
    end.is_some_and(|end| end <= now.saturating_mul(1000))
}

impl ChatMessage {
    /// Whether the message is to be gone at `now` (seconds since 1970).
    pub fn expired(&self, now: i64) -> bool {
        is_over(self.expires, now)
    }

    /// When something of it next goes, in milliseconds: the message, or the one it quotes.
    pub fn next_expiry(&self) -> Option<i64> {
        self.expires.into_iter().chain(self.quoted.as_ref().and_then(|q| q.expires)).min()
    }

    /// Its quote of a message that has expired at `now` emptied, as a deleted message's is.
    pub fn drop_expired_quote(&mut self, now: i64) {
        if let Some(q) = self.quoted.as_mut().filter(|q| is_over(q.expires, now)) {
            *q = Quote { id: std::mem::take(&mut q.id), sender: std::mem::take(&mut q.sender), deleted: true, ..Quote::default() };
        }
    }
}

impl TalkRoom {
    /// The last message's words gone once it has expired at `now`; whether they were.
    pub fn drop_expired_preview(&mut self, now: i64) -> bool {
        self.preview.take_if(|p| is_over(p.expires, now)).is_some()
    }
}
