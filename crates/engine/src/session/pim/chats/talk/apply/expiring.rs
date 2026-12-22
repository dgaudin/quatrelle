// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message that expires (Talk's `expirationTimestamp`) goes from all the engine shows once its
//! time is past by the session's clock, without a word: the open room's window, the quotes of it,
//! the pinned band, the list's last line, the results of a search. Looked at after each event of a
//! worker and at each tick ([`Session::tick`]), so whether a server can be reached or not;
//! [`Session::talk_next_expiry`] says when the window is to look again.

use quatrelle_model::pim::talk::is_over;

use super::*;

impl TalkChats {
    fn expire(&mut self, now: i64) {
        if self.window.iter().any(|m| is_over(m.next_expiry(), now)) {
            self.window.retain_mut(|m| {
                m.drop_expired_quote(now);
                !m.expired(now)
            });
            self.focus.take_if(|f| !self.window.iter().any(|m| m.id == *f));
        }
        if let Some((_, pinned)) = self.pinned.as_mut() {
            pinned.retain(|p| !is_over(p.expires, now));
        }
        for g in self.search.iter_mut().flat_map(|s| s.groups.iter_mut()) {
            g.hits.retain(|h| !is_over(h.expires, now));
        }
        let mut rows = false;
        for room in self.accounts.values_mut().flat_map(|a| a.rooms.values_mut()) {
            rows |= room.drop_expired_preview(now);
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

    /// When the next message shown expires, in Unix seconds (the window looks again then).
    pub fn talk_next_expiry(&self) -> Option<i64> {
        let t = &self.talk_chats;
        let window = t.window.iter().filter_map(ChatMessage::next_expiry);
        let pinned = t.pinned.iter().flat_map(|(_, l)| l).filter_map(|p| p.expires);
        let hits = t.search.iter().flat_map(|s| &s.groups).flat_map(|g| &g.hits).filter_map(|h| h.expires);
        let rooms = t.accounts.values().flat_map(|a| a.rooms.values()).filter_map(|r| r.preview.as_ref()?.expires);
        window.chain(pinned).chain(hits).chain(rooms).chain(self.talk_members_again()).min().map(|end| end / 1000)
    }
}
