// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is announced of the new messages the worker reports ([`webex::Event::News`]), by the rules of
//! Teams' and Talk's: nothing of the space looked at (it is read instead; scrolled up, its
//! last messages are out of sight, and announced), nor of a space muted or whose
//! level is "Nothing"; a mention only for "Mentions only"; everything for "All messages"; else as the
//! service's card in File › Options › Notifications says. Nothing while Do not disturb holds, now or
//! later. Each message once. A mention of everyone is one of the user: the worker says it so
//! ([`News::mentions_me`]). It also leaves out what waited too long to be read
//! ([`webex::ANNOUNCED_WITHIN_MS`]), by the server's clock, which this computer's may be far from.

use quatrelle_model::pim::teams::{Announce, EVENT_ITEMS, News, should_announce};
use quatrelle_model::pim::webex::webex_id_ok;

use super::*;

impl Session {
    /// New messages from others.
    pub(super) fn webex_news(&mut self, news: Vec<News>) {
        let now = self.clock.now;
        let (own, silent) = (self.prefs.chat_notify(ChatService::Webex), self.silence().is_some());
        self.webex_came_on_screen();
        self.webex_chats.announcer.release(now, self.webex_chats.reading.looked.as_deref());
        for n in news.into_iter().take(EVENT_ITEMS) {
            if !webex_id_ok(&n.chat) || !webex_id_ok(&n.message) || n.hidden || self.webex_seen(&n.chat) {
                continue;
            }
            let (level, muted) = self.webex_chats.keeping.notify(&n.chat, now);
            let direct = n.direct || n.mentions_me;
            if !should_announce(&Announce { notify: own.show, level, muted, of: own.of, direct, mentioned: n.mentions_me }) {
                continue;
            }
            let announcer = &mut self.webex_chats.announcer;
            if announcer.seen.insert(&n.chat, &n.message, n.at) && !silent {
                announcer.add(TeamsAnnouncement::of(n), now);
            }
        }
    }

    /// Whether anything of Webex may be announced: its chat runs, and its notifications are on.
    fn webex_announces(&self) -> bool {
        self.webex_unavailable().is_none() && self.prefs.chat_notify(ChatService::Webex).show
    }

    /// The announcements due, for the window to show (it takes them each frame). What was held is
    /// forgotten while notifications are off or Do not disturb holds.
    pub fn take_webex_announcements(&mut self) -> Vec<TeamsAnnouncement> {
        if !self.webex_announces() {
            self.webex_chats.announcer = Announcer::default();
            return Vec::new();
        }
        if self.silence().is_some() {
            self.webex_chats.announcer.hush();
            return Vec::new();
        }
        // The space on screen now, even if the window hasn't said so yet this frame.
        let looked_at = self.webex_chats.open.clone().filter(|o| self.webex_seen(o));
        self.webex_chats.announcer.release(self.clock.now, looked_at.as_deref());
        self.webex_chats.announcer.queue.drain(..).collect()
    }

    /// When the next announcement held is due, in Unix seconds (the window looks again then).
    pub fn webex_next_announcement(&self) -> Option<i64> {
        self.webex_announces().then(|| self.webex_chats.announcer.next_due(self.clock.now)).flatten()
    }
}
