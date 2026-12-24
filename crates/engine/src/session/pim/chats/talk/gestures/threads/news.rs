// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What came in the threads: a reply goes in the open thread, not in the conversation; it is new
//! until its thread is on screen (kept on this computer by the worker, [`talk::Job::ThreadSeen`]: the
//! server only knows how far the conversation is read); it is announced as its thread says, else as
//! its conversation does.
//!
//! On screen, a conversation and its open thread are two places: drawn alone, the thread hides the
//! conversation, which then is neither marked read nor silent; open and not drawn, the thread isn't
//! seen. Seen, the conversation still doesn't show what comes in a thread that isn't open: of that,
//! what mentions the user is announced, and all of a thread they asked to be told everything of; for the
//! rest its "new replies" is enough.
//!
//! What is hostile here: the replies are strangers', a server says which thread they are in. One of a
//! thread that isn't known is the conversation's, and announced as such.

use quatrelle_model::pim::teams::Fresh;

use super::*;

/// What is announced of a message that answers in a thread.
pub(in crate::session::pim::chats::talk) struct InThread {
    pub(in crate::session::pim::chats::talk) root: i64,
    pub(in crate::session::pim::chats::talk) title: String,
    /// How it tells of its replies; by default as its conversation does.
    pub(in crate::session::pim::chats::talk) level: NotifyLevel,
}

impl InThread {
    /// The level that decides, `room` being the conversation's.
    pub(in crate::session::pim::chats::talk) fn level_in(&self, room: NotifyLevel) -> NotifyLevel {
        if self.level == NotifyLevel::Default { room } else { self.level }
    }

    pub(in crate::session::pim::chats::talk) fn named(&self) -> (String, String) {
        (self.root.to_string(), self.title.clone())
    }
}

impl Threads {
    /// The last message known of conversation `row`, whether its list shows it or not; 0: not said.
    pub(in crate::session::pim::chats::talk) fn up_to(&self, row: &str) -> i64 {
        self.ends.get(row).copied().unwrap_or(0)
    }

    /// Conversation `row` has messages up to `last`.
    pub(in crate::session::pim::chats::talk) fn reaches(&mut self, row: &str, last: i64) {
        let end = self.ends.entry(row.to_string()).or_insert(0);
        *end = (*end).max(last);
    }
}

impl TalkChats {
    /// What of `messages`, just come in the open conversation, its own window takes: not the replies
    /// of the threads known, which go in the open one or are only counted as new.
    pub(in crate::session::pim::chats::talk) fn sort_news(&mut self, token: &str, messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
        let Some(row) = self.open.clone() else { return messages };
        let mut here = Vec::with_capacity(messages.len());
        let mut there = Vec::new();
        for m in messages {
            match self.thread_answered(&row, &m) {
                Some(root) if self.thread.as_ref().is_some_and(|t| t.root == root) => there.push(m),
                Some(_) => {}
                None => here.push(m),
            }
        }
        if let Some(t) = self.thread.as_mut() {
            // Before those shown there would be a hole: they come with their page.
            let first = t.window.front().map(|m| m.created).filter(|_| t.more_before);
            there.retain(|m| first.is_none_or(|first| m.created >= first));
            t.take(token, there, false);
        }
        here
    }

    /// The replies the open conversation `row` shows of threads known since (one is begun after its
    /// first message is sent) moved where they are read. Whether nothing is left to show.
    pub(super) fn sort_window(&mut self, row: &str) -> bool {
        let token = talk::split_row_id(row).map(|(_, token)| token.to_string());
        let Some(token) = token.filter(|_| self.open.as_deref() == Some(row)) else { return false };
        if !self.window.iter().any(|m| self.thread_answered(row, m).is_some()) {
            return false;
        }
        let all: Vec<ChatMessage> = std::mem::take(&mut self.window).into();
        self.window = self.sort_news(&token, all).into();
        self.focus.take_if(|f| !self.window.iter().any(|m| m.id == *f));
        self.window.is_empty()
    }

    /// The thread that message `m` of conversation `row` answers in, for its announcement.
    pub(in crate::session::pim::chats::talk) fn told_in(&self, row: &str, m: &ChatMessage) -> Option<InThread> {
        self.told_of(row, self.thread_answered(row, m)?)
    }

    /// The thread `root` of conversation `row`, when it is kept apart from it.
    pub(in crate::session::pim::chats::talk) fn told_of(&self, row: &str, root: i64) -> Option<InThread> {
        if !self.apart(row, &root.to_string()) {
            return None;
        }
        let known = self.thread_known(row, root)?;
        Some(InThread { root, title: bounded_name(known.title.as_deref().unwrap_or_default()), level: known.level })
    }
}

impl Session {
    /// Whether the last messages of conversation `room` (a row id) are on screen, looked at: a thread
    /// drawn in their place hides them, and scrolled up, they are out of sight.
    pub(in crate::session::pim::chats::talk) fn talk_seen(&self, room: &str) -> bool {
        self.talk_on_screen(room) && self.talk_chats.end.of(room) && !self.talk_chats.thread.as_ref().is_some_and(|t| t.alone)
    }

    /// Whether what comes in conversation `room`, in the thread `within` when it is in one, needs no
    /// announcement: it is looked at, or, for a thread that isn't, its conversation is and that is
    /// enough. Not enough for what mentions the user, nor for a thread that tells everything.
    pub(in crate::session::pim::chats::talk) fn talk_shown_already(&self, room: &str, within: Option<&InThread>, mentioned: bool) -> bool {
        match within {
            None => self.talk_seen(room),
            Some(t) if self.talk_thread_seen(room, t.root) => true,
            Some(t) => self.talk_seen(room) && !mentioned && t.level != NotifyLevel::All,
        }
    }

    /// Whether message `id` of conversation `room`, looked at, came in one of its threads that isn't
    /// open: it isn't among those shown, though what came since is known. For a notification that
    /// doesn't say its thread.
    pub(in crate::session::pim::chats::talk) fn talk_hidden_reply(&self, room: &str, id: i64) -> bool {
        let t = &self.talk_chats;
        let first = t.window.front().and_then(|m| m.id.parse::<i64>().ok());
        self.talk_seen(room)
            && !t.newer_left_out
            && first.is_some_and(|first| first < id)
            && id <= t.threads.up_to(room)
            && t.held(&id.to_string()).is_none()
    }

    fn talk_thread_seen(&self, room: &str, root: i64) -> bool {
        self.talk_on_screen(room) && self.talk_chats.thread.as_ref().is_some_and(|t| t.root == root && !t.hidden)
    }

    /// The news waiting their turn that are looked at now, forgotten: the open thread's; and, the
    /// conversation seen, those of its threads that would no longer be announced.
    pub(in crate::session::pim::chats::talk) fn talk_forget_seen(&mut self) {
        let Some(room) = self.talk_chats.open.clone().filter(|o| self.talk_on_screen(o)) else { return };
        let open = self.talk_chats.thread.as_ref().filter(|t| !t.hidden).map(|t| t.root);
        if let Some(root) = open {
            self.talk_chats.announcer.forget(&talk::place_key(&room, root));
        }
        if !self.talk_seen(&room) {
            return;
        }
        let all: Vec<String> = self.talk_chats.threads_of(&room).iter().filter(|t| t.level == NotifyLevel::All).map(|t| t.root.clone()).collect();
        let kept = |a: &TeamsAnnouncement| a.mentioned || a.thread.as_ref().is_some_and(|(root, _)| all.contains(root));
        self.talk_chats.announcer.forget_threads(&room, kept);
    }

    /// The open thread, on screen since the last frame, seen up to its last reply: told to the
    /// worker once for each last reply.
    pub(in crate::session::pim::chats::talk) fn talk_mark_thread_seen(&mut self) {
        let Some(row) = self.talk_chats.open.clone().filter(|o| self.talk_on_screen(o)) else { return };
        let Ok((account, room)) = self.talk_open_room() else { return };
        let Some(t) = self.talk_chats.thread.as_mut().filter(|t| !t.newer_left_out && !t.loading && !t.hidden) else { return };
        let Some(last) = t.window.back().and_then(|m| m.id.parse::<i64>().ok()).filter(|last| *last > t.seen) else { return };
        t.seen = last;
        let thread = t.root;
        self.talk_chats.not_new(&row, Some(thread));
        self.talk_forget_seen();
        self.push_job(Job::Talk { job: talk::Job::ThreadSeen { account, room, thread, last } });
    }

    /// Conversation `row` marked read by the user: what is new in its threads is too.
    pub(in crate::session::pim::chats::talk) fn talk_threads_read(&mut self, row: &str) {
        let last = self.talk_chats.threads.up_to(row);
        let Some((account, room)) = talk::split_row_id(row).map(|(a, t)| (a.to_string(), t.to_string())).filter(|_| last > 0) else { return };
        let new: Vec<i64> = self.talk_chats.threads_of(row).iter().filter(|t| t.fresh.any()).filter_map(|t| t.root.parse().ok()).collect();
        self.talk_chats.not_new(row, None);
        for thread in new {
            self.push_job(Job::Talk { job: talk::Job::ThreadSeen { account: account.clone(), room: room.clone(), thread, last } });
        }
    }
}

impl TalkChats {
    /// Nothing is new in the thread `root` of conversation `row`, or in any of its threads, until
    /// its worker says so again.
    fn not_new(&mut self, row: &str, root: Option<i64>) {
        let root = root.map(|r| r.to_string());
        let listed = self.threads.rooms.get_mut(row).into_iter().flatten();
        let followed = self.followed.list.iter_mut().filter(|(r, _)| r == row).map(|(_, t)| t);
        let open = self.thread.iter_mut().filter(|_| self.open.as_deref() == Some(row)).map(|t| &mut t.summary);
        for t in listed.chain(followed).chain(open).filter(|t| root.as_ref().is_none_or(|r| *r == t.root)) {
            t.fresh = Fresh::No;
        }
    }
}
