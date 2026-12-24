// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Teams announces of its new messages: the rules and the marking read (the announcer
//! itself, shared with Talk, is `chats/announce.rs`).

use quatrelle_model::pim::teams::{Announce, EVENT_ITEMS, News, should_announce};

use super::*;

/// The time a stranger is remembered as announced by, in the place of their message's: no message's.
const STRANGER: i64 = i64::MIN;

impl TeamsState {
    /// Whether `chat` may be marked read in Teams from here: listed, the user still in it, Teams
    /// letting it be read here (one it doesn't keeps its unread mark there), and not marked unread
    /// by the user since it was opened ([`TeamsState::unread_kept`]).
    pub(super) fn may_mark_read(&self, chat: &str) -> bool {
        self.row(chat).is_some_and(|r| !r.left && !r.unreadable) && self.unread_kept.as_deref() != Some(chat)
    }

    /// Whether `chat` has messages unread, as its row says, that may be marked read from here.
    pub(super) fn to_mark_read(&self, chat: &str) -> bool {
        self.row(chat).is_some_and(|r| r.unread > 0) && self.may_mark_read(chat)
    }

    /// How many chats the announcements hold.
    #[cfg(test)]
    pub(crate) fn announcements_held(&self) -> usize {
        self.announcer.held.len()
    }
}

impl Session {
    /// Whether `chat` is on screen, looked at: open in Conversations, in a window with the focus.
    /// With another module shown, or the window in the background (in the tray, another
    /// application in front), it isn't: its news are announced and a message not sent there is
    /// said, as any other chat's.
    pub(super) fn teams_on_screen(&self, chat: &str) -> bool {
        self.module == Module::Conversations && !self.teams.background && self.teams.open.as_deref() == Some(chat)
    }

    /// Whether `chat`'s last messages are looked at: it is on screen, and not scrolled up. They are then
    /// read, not announced.
    fn teams_seen(&self, chat: &str) -> bool {
        self.teams_on_screen(chat) && self.teams.end.of(chat)
    }

    /// Whether the window has the focus, as it says each frame. The open chat come on screen since
    /// the last frame, whichever way (the window focused again, from another application or the
    /// tray, Conversations shown again, or scrolled to its end): marked read when it has messages
    /// unread, as the user now sees them (its row stays as it is until the worker says it's read), and its news
    /// waiting not announced.
    pub fn teams_focus(&mut self, focused: bool) {
        self.teams.background = !focused;
        self.teams.local_unmuted(self.clock.now);
        if let Some(chat) = self.teams_came_on_screen().filter(|c| self.teams.to_mark_read(c)) {
            self.teams_mark_read(chat);
        }
    }

    /// The chat on screen noted: one come on screen since it was last noted has its news waiting
    /// forgotten, and is returned (for its caller to mark it read, once for its coming).
    pub(super) fn teams_came_on_screen(&mut self) -> Option<String> {
        let on = self.teams.open.as_deref().filter(|c| self.teams_seen(c));
        if on == self.teams.looked.as_deref() {
            return None;
        }
        let on = on.map(str::to_string);
        self.teams.looked.clone_from(&on);
        let chat = on?;
        // Whoever it is, said against the people the user knows (`teams_outsiders`).
        if self.teams.open_is_strangers() {
            self.keep_senders();
        }
        self.teams.announcer.forget(&chat);
        Some(chat)
    }

    pub(super) fn teams_mark_read(&mut self, chat: String) {
        self.push_job(Job::Teams { job: teams::Job::Op { op: Op::MarkRead { chat } } });
    }

    /// [`teams::Event::News`]: the open chat looked at is marked read (once for the event, its
    /// coming on screen included) whatever the settings say, and its news aren't announced; the
    /// others' are, as the settings say (the account's, then the chat's level and mute kept on
    /// this computer: [`should_announce`]), each message once, and a stranger once in all; none while
    /// Do not disturb holds.
    pub(super) fn teams_news(&mut self, news: Vec<News>) {
        let now = self.clock.now;
        let (own, silent) = (self.prefs.chat_notify(ChatService::Teams), self.silence().is_some());
        let show_unreadable = self.prefs.teams.show_unreadable;
        let came = self.teams_came_on_screen().filter(|c| self.teams.to_mark_read(c));
        self.teams.announcer.release(now, self.teams.looked.as_deref());
        let mut looked_at = None;
        for n in news.into_iter().take(EVENT_ITEMS) {
            if n.chat.is_empty() || n.chat.len() > MAX_ID || n.message.len() > MAX_ID {
                continue;
            }
            if self.teams_seen(&n.chat) {
                looked_at = Some(n.chat);
                continue;
            }
            // Hidden, or left out of the list (Graph won't serve it, and those aren't shown).
            let hidden = n.hidden || self.teams.row(&n.chat).is_some_and(|r| !TeamsState::is_listed(r, show_unreadable));
            // The chat's own level and mute, kept on this computer (`local.rs`).
            let (level, muted) = self.teams.local_notify(&n.chat, now);
            let direct = n.direct || n.mentions_me;
            if hidden || !should_announce(&Announce { notify: own.show, level, muted, of: own.of, direct, mentioned: n.mentions_me }) {
                continue;
            }
            // A stranger once, whatever they write next.
            let new = match n.stranger {
                true => self.teams.announcer.seen.insert(&n.chat, "", STRANGER),
                false => self.teams.announcer.seen.insert(&n.chat, &n.message, n.at),
            };
            if new && !silent {
                self.teams.announcer.add(TeamsAnnouncement::of(n), now);
            }
        }
        if let Some(chat) = came.or(looked_at.filter(|c| self.teams.may_mark_read(c))) {
            self.teams_mark_read(chat);
        }
    }

    /// The announcements due, for the window to show (it takes them each frame). None while
    /// Teams is off, signed out, or its notifications are, nor while Do not disturb holds: what was
    /// held is then forgotten.
    pub fn take_teams_announcements(&mut self) -> Vec<TeamsAnnouncement> {
        if !self.teams_announces() {
            self.teams.announcer = super::super::announce::Announcer::default();
            return Vec::new();
        }
        if self.silence().is_some() {
            self.teams.announcer.hush();
            return Vec::new();
        }
        // The chat on screen now, even if the window hasn't said so yet this frame: what waited
        // there isn't announced.
        let shown = self.teams.open.as_deref().is_some_and(|c| self.teams_seen(c));
        let looked_at = self.teams.open.as_deref().filter(|_| shown);
        self.teams.announcer.release(self.clock.now, looked_at);
        self.teams.announcer.queue.drain(..).collect()
    }

    /// When the next announcement held is due, in Unix seconds (the window looks again then).
    pub fn teams_next_announcement(&self) -> Option<i64> {
        if !self.teams_announces() {
            return None;
        }
        self.teams.announcer.next_due(self.clock.now)
    }

    fn teams_announces(&self) -> bool {
        let t = &self.prefs.teams;
        t.on && t.signed_in && t.notify
    }
}
