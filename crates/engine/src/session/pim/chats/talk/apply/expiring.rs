// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message that expires (Talk's `expirationTimestamp`) goes from all the engine shows once its
//! time is past by its server's clock (the session's, and how far ahead the worker says the server
//! is), without a word: the open room's window and what was shared in it, the quotes of it,
//! the pinned band, the list's last line, the results of a search. Looked at after each event of a
//! worker and at each tick ([`Session::tick`]), so whether a server can be reached or not;
//! [`Session::talk_next_expiry`] says when the window is to look again.

use quatrelle_model::pim::talk::is_over;

use super::*;

/// The farthest a server's clock is taken to be from the session's, in seconds: a day.
const FARTHEST: i64 = 86_400;

impl TalkChats {
    /// What time it is on the server of `account` when it is `now` here.
    pub(in super::super) fn server_now(&self, account: &str, now: i64) -> i64 {
        now.saturating_add(self.ahead_of(account))
    }

    fn ahead_of(&self, account: &str) -> i64 {
        self.accounts.get(account).map_or(0, |a| a.ahead)
    }

    /// [`ahead_of`](Self::ahead_of) the account of a row; 0 for none.
    fn row_ahead(&self, row: Option<&str>) -> i64 {
        row.and_then(|r| self.account_of(r)).map_or(0, |a| self.ahead_of(a))
    }

    fn expire(&mut self, here: i64) {
        let now = here.saturating_add(self.row_ahead(self.open.as_deref()));
        if self.window.iter().any(|m| is_over(m.next_expiry(), now)) {
            self.window.retain_mut(|m| {
                m.drop_expired_quote(now);
                !m.expired(now)
            });
            self.focus.take_if(|f| !self.window.iter().any(|m| m.id == *f));
        }
        self.expire_thread(now);
        self.shared.expire(now);
        let now = here.saturating_add(self.row_ahead(self.pinned.as_ref().map(|(row, _)| row.as_str())));
        if let Some((_, pinned)) = self.pinned.as_mut() {
            pinned.retain(|p| !is_over(p.expires, now));
        }
        for g in self.search.iter_mut().flat_map(|s| s.groups.iter_mut()) {
            let now = here.saturating_add(self.accounts.get(&g.account).map_or(0, |a| a.ahead));
            g.hits.retain(|h| !is_over(h.expires, now));
        }
        let mut rows = false;
        for a in self.accounts.values_mut() {
            let now = here.saturating_add(a.ahead);
            for room in a.rooms.values_mut() {
                rows |= room.drop_expired_preview(now);
            }
        }
        if rows {
            self.remake_rows();
        }
    }
}

impl Session {
    /// What has expired taken away. Called from [`Session::tick`]: cheap when nothing has.
    pub(crate) fn talk_expire(&mut self) {
        self.talk_chats.expire(self.clock.now);
        self.talk_members_due();
    }

    /// [`talk::Event::ServerTime`].
    pub(super) fn talk_server_time(&mut self, account: String, ahead: i64) {
        self.talk_chats.accounts.entry(account).or_default().ahead = ahead.clamp(-FARTHEST, FARTHEST);
    }

    /// When the next message shown expires, in Unix seconds by the session's clock (the window looks
    /// again then).
    pub fn talk_next_expiry(&self) -> Option<i64> {
        let t = &self.talk_chats;
        // By the server's clock, brought to this one.
        let here = |ahead: i64| move |end: i64| (end / 1000).saturating_sub(ahead);
        let window = t.window.iter().chain(t.thread_messages()).filter_map(ChatMessage::next_expiry).chain(t.shared.next_expiry());
        let window = window.map(here(t.row_ahead(t.open.as_deref())));
        let pinned = t.pinned.iter().flat_map(|(row, l)| l.iter().filter_map(|p| p.expires).map(here(t.row_ahead(Some(row)))));
        let groups = t.search.iter().flat_map(|s| &s.groups);
        let hits = groups.flat_map(|g| g.hits.iter().filter_map(|h| h.expires).map(here(t.ahead_of(&g.account))));
        let rooms = t.accounts.values().flat_map(|a| a.rooms.values().filter_map(|r| r.preview.as_ref()?.expires).map(here(a.ahead)));
        // By this computer's: a list of people to read again.
        let again = self.talk_members_again().map(|at| at / 1000);
        window.chain(pinned).chain(hits).chain(rooms).chain(again).min()
    }
}
