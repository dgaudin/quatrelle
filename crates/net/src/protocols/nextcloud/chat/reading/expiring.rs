// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What has expired goes from the copy: Talk dates the end of a message, and it is to be gone
//! then without a word ([`quatrelle_model::pim::talk::is_over`]). Each turn of the loop looks,
//! whether the server can be reached or not, and so does the start before anything of the copy is
//! told; the loop wakes for the next end. Nothing is told of it: the engine takes away what it
//! shows by itself.
//!
//! The time is the server's, which dated the end ([`ServerClock`](super::super::ServerClock)): this
//! computer's clock, an hour ahead, would lose the message an hour early. How far the two are is
//! kept in the copy, for the next start (where a lead takes nothing out before the server says it
//! again), and told to the engine.
//!
//! What is hostile here: the ends, dates of a server's or of a damaged file's (checked as they are
//! read; a page is looked at again only while it has one that is past), and a server that still
//! gives what has expired here (its clock is behind this one's): never kept, so never asked for
//! again and again.

use std::time::Duration;

use quatrelle_model::pim::talk::{Event, TalkHit, is_over};
use quatrelle_model::pim::teams::ChatMessage;

use super::super::store::id_of;
use super::super::worker::{Worker, short};

impl Worker {
    /// How far ahead the server's clock is, kept and told when it changed.
    pub(in super::super) fn tell_ahead(&mut self) {
        let ahead = self.server_clock.ahead();
        if ahead == self.ahead_told {
            return;
        }
        self.ahead_told = ahead;
        if self.copy.ahead() != ahead
            && let Err(e) = self.copy.set_ahead(ahead)
        {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.emit(Event::ServerTime { account: self.account.clone(), ahead });
    }

    /// What has expired taken out of the copy. The room open left without any message is read
    /// again: the server may have older ones that last.
    pub(in super::super) fn expiring(&mut self) {
        let (now, unix) = (self.now(), self.server_clock.now());
        self.threads_expiring(unix);
        if now < self.expire_after {
            return;
        }
        for (token, rec) in self.rooms.iter_mut().filter(|(_, r)| is_over(r.next_expiry(), unix)) {
            let had = !rec.pages.is_empty();
            if let Err(e) = self.copy.expire(rec, unix) {
                log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
                self.expire_after = now + self.d.timing.list;
                return;
            }
            if had
                && rec.pages.is_empty()
                && let Some(open) = self.open.as_mut().filter(|o| o.token == *token)
            {
                (open.loaded, open.repaired) = (false, false);
                self.poll = None;
            }
        }
    }

    /// When the next message expires.
    pub(in super::super) fn expiry_due(&self) -> Option<Duration> {
        let end = self.rooms.values().filter_map(|r| r.next_expiry()).min()?;
        let left = u64::try_from((end / 1000).saturating_sub(self.server_clock.now())).unwrap_or(0);
        Some(self.now().saturating_add(Duration::from_secs(left)).max(self.expire_after))
    }

    /// `messages` of the server without those that have expired here.
    pub(in super::super) fn lasting(&self, mut messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
        let unix = self.server_clock.now();
        messages.retain(|m| !m.expired(unix));
        messages
    }

    /// When the message a search found expires, as the copy says when it has it.
    pub(in super::super) fn expiry_of(&self, hit: &TalkHit) -> Option<i64> {
        let rec = self.rooms.get(&hit.token).filter(|r| r.next_expiry().is_some())?;
        self.copy.before(rec, hit.message.saturating_add(1), 1).pop().filter(|m| id_of(m) == hit.message)?.expires
    }
}
