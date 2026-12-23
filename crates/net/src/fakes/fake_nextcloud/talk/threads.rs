// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of the fake Nextcloud's rooms, as Talk's published interface has them: begun by a title
//! sent with a message or a file, answered by `threadId` or by a quote of one of their messages, read
//! alone (`threadId` to the chat's own calls), listed for a room (`…/threads/recent`) and for the user
//! (`…/chat/subscribed-threads`), renamed, and told how to tell of their replies. Coupled to the
//! feature `threads`: without it nothing of them is taken nor written.
//!
//! Its traps, each what a real server does or may do:
//! * a thread is begun in two steps when a test asks it ([`ThreadBook::in_two_steps`]): the message
//!   is there first as any other, its thread only at [`Chat::make_waiting_threads`];
//! * `thread_created` has no `parent`, and neither it nor `thread_renamed` says which thread it is of
//!   but in its words;
//! * an answer in no thread carries a `threadId` too: the message it quotes;
//! * only the first message says that there is a thread, or all of them do ([`FakeThread::all_say`]);
//! * a thread that isn't there is a 404 with the word `thread`, of the room's own calls as well;
//! * a first message deleted or expired leaves its thread listed; the history cleared doesn't;
//! * a title is cut at 200 characters.

use super::rooms::error;
use super::*;

/// The most characters of a title kept.
const TITLE: usize = 200;

/// A thread of a room.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FakeThread {
    /// The number of its first message.
    pub id: i64,
    pub title: String,
    /// `attendee.notificationLevel`: 0 as the room, 1 all, 2 mentions, 3 never.
    pub level: u8,
    /// The user follows it: they began it, or answered in it.
    pub followed: bool,
    /// Each of its messages says what its first one does (`isThread`, `threadTitle`,
    /// `threadReplies`).
    pub all_say: bool,
    /// It says how many replies it has, and neither which is the last nor its number.
    pub last_unsaid: bool,
}

impl FakeThread {
    pub fn new(id: i64, title: &str) -> FakeThread {
        FakeThread { id, title: title.into(), ..FakeThread::default() }
    }
}

/// How the fake takes what is asked of threads.
#[derive(Clone, Debug, Default)]
pub struct ThreadBook {
    /// The next call about threads is answered with this status and this word, nothing done.
    pub refuse_next: Option<(u16, &'static str)>,
    /// A message sent with a title is there as any other, its thread only made by
    /// [`Chat::make_waiting_threads`].
    pub in_two_steps: bool,
    /// Every page of the threads followed is the first.
    pub stuck_pages: bool,
    /// The rooms are bridged to another network, whose threads aren't renamed (406).
    pub bridged: bool,
    /// The threads to be made: their room's token, their first message, their title, who began them.
    pub waiting: Vec<(String, i64, String, String)>,
}

/// Where a message goes: what `replyTo`, `threadId` and `threadTitle` say, wherever they are written.
#[derive(Clone, Debug, Default)]
pub(in super::super) struct Aim {
    pub(in super::super) reply_to: Option<i64>,
    pub(in super::super) thread: Option<i64>,
    pub(in super::super) title: Option<String>,
}

impl ChatRoom {
    /// The messages of thread `id`, its first one among them, oldest first.
    fn of_thread(&self, id: i64) -> Vec<&Message> {
        let mut all: Vec<&Message> = self.messages.iter().filter(|m| m.id == id || (m.thread == id && m.system.is_empty())).collect();
        all.sort_by_key(|m| m.id);
        all
    }

    /// Message `m` as Talk gives it, with what it says of its thread unless the server has none.
    pub(super) fn said(&self, m: &Message, off: &[&str]) -> Value {
        let mut v = m.json(&self.token);
        if off.contains(&"threads") || m.thread <= 0 {
            return v;
        }
        v["threadId"] = json!(m.thread);
        if let Some(t) = self.threads.iter().find(|t| t.id == m.thread) {
            if m.id == t.id {
                v["metaData"] = json!({"threadId": t.id, "threadTitle": t.title});
            }
            if m.id == t.id || t.all_say {
                (v["isThread"], v["threadTitle"], v["threadReplies"]) = (json!(true), json!(t.title), json!(self.replies(t.id)));
            }
        }
        v
    }

    fn replies(&self, thread: i64) -> usize {
        self.of_thread(thread).iter().filter(|m| m.id != thread).count()
    }

    /// When something last came in `thread`.
    fn thread_activity(&self, thread: i64) -> i64 {
        self.of_thread(thread).last().map_or(0, |m| m.timestamp)
    }

    /// Thread `t` as Talk says it: what it is, how it tells the user of its replies, its first and its
    /// last message (null when they aren't there).
    fn thread_json(&self, t: &FakeThread, off: &[&str]) -> Value {
        let all = self.of_thread(t.id);
        let last = all.last().filter(|m| m.id != t.id && !t.last_unsaid);
        let one = |m: Option<&&Message>| m.map_or(Value::Null, |m| self.said(m, off));
        json!({
            "thread": {
                "id": t.id, "roomToken": self.token, "title": t.title, "lastMessageId": last.map_or(0, |m| m.id),
                "lastActivity": self.thread_activity(t.id), "numReplies": self.replies(t.id),
            },
            "attendee": {"notificationLevel": t.level},
            "first": one(all.first().filter(|m| m.id == t.id)),
            "last": one(last),
        })
    }
}

impl Chat {
    fn has_threads(&self) -> bool {
        !self.features_off.contains(&"threads")
    }

    /// Message `m` of the room at `at` put where `aim` says, by `actor`: beside what it quotes, in the
    /// thread named (404 when it isn't there), beginning one. Its number.
    pub(in super::super) fn put_message(&mut self, at: usize, mut m: Message, aim: &Aim) -> Result<i64, (u16, Value)> {
        let (has, id, actor) = (self.has_threads(), m.id, m.actor_id.clone());
        let room = &mut self.rooms[at];
        let quoted = aim.reply_to.and_then(|id| room.messages.iter().find(|m| m.id == id)).cloned();
        if let Some(quoted) = &quoted {
            if m.parent.is_null() {
                m.parent = quoted.json(&room.token);
            }
            m.thread = if !has {
                0
            } else if quoted.thread > 0 {
                quoted.thread
            } else {
                quoted.id
            };
        } else if let Some(thread) = aim.thread.filter(|_| has) {
            if !room.threads.iter().any(|t| t.id == thread) {
                return Err(error(404, "thread"));
            }
            m.thread = thread;
        }
        if let Some(t) = room.threads.iter_mut().find(|t| t.id == m.thread) {
            t.followed |= actor == LOGIN;
        }
        let begins = aim.title.as_deref().map(str::trim).filter(|t| has && !t.is_empty() && quoted.is_none() && aim.thread.is_none());
        let token = room.token.clone();
        room.messages.push(m);
        if let Some(title) = begins {
            let title: String = title.chars().take(TITLE).collect();
            self.threads.waiting.push((token, id, title, actor));
            if !self.threads.in_two_steps {
                self.make_waiting_threads();
            }
        }
        Ok(id)
    }

    /// The threads whose first message is there are made: it says so from now on, and the room gets
    /// the system message for it, which names no message.
    pub fn make_waiting_threads(&mut self) {
        for (token, id, title, actor) in std::mem::take(&mut self.threads.waiting) {
            let Some(room) = self.rooms.iter_mut().find(|r| r.token == token) else { continue };
            let Some(m) = room.messages.iter_mut().find(|m| m.id == id) else { continue };
            m.thread = id;
            room.threads.push(FakeThread { followed: actor == LOGIN, ..FakeThread::new(id, &title) });
            self.thread_said(&token, "thread_created", &actor, &title);
        }
    }

    /// The room `token` gets the system message `system` of a thread called `title`.
    fn thread_said(&mut self, token: &str, system: &str, actor: &str, title: &str) {
        self.next_message += 1;
        let mut said = Message::said(self.next_message, actor, "{actor} … {title}");
        said.system = system.into();
        said.parameters =
            json!({"actor": {"type": "user", "id": actor, "name": actor}, "title": {"type": "highlight", "id": "title", "name": title}});
        if let Some(room) = self.rooms.iter_mut().find(|r| r.token == token) {
            room.messages.push(said);
        }
    }

    /// `actor` begins a thread of room `token` from another place, with the message `text`; its number.
    pub fn thread_elsewhere(&mut self, token: &str, actor: &str, title: &str, text: &str) -> i64 {
        self.said_elsewhere(token, actor, text, &Aim { title: Some(title.into()), ..Aim::default() })
    }

    /// `actor` answers in thread `thread` of room `token` from another place; the message's number.
    pub fn reply_elsewhere(&mut self, token: &str, thread: i64, actor: &str, text: &str) -> i64 {
        self.said_elsewhere(token, actor, text, &Aim { thread: Some(thread), ..Aim::default() })
    }

    /// `actor` answers message `quoted` of room `token` from another place, as any quote does; the
    /// message's number.
    pub fn quote_elsewhere(&mut self, token: &str, quoted: i64, actor: &str, text: &str) -> i64 {
        self.said_elsewhere(token, actor, text, &Aim { reply_to: Some(quoted), ..Aim::default() })
    }

    fn said_elsewhere(&mut self, token: &str, actor: &str, text: &str, aim: &Aim) -> i64 {
        let at = self.rooms.iter().position(|r| r.token == token).expect("a room of the fake");
        self.next_message += 1;
        self.put_message(at, Message::said(self.next_message, actor, text), aim).expect("a thread of the room")
    }

    /// `actor` renames thread `thread` of room `token` from another place.
    pub fn rename_elsewhere(&mut self, token: &str, thread: i64, actor: &str, title: &str) {
        let room = self.rooms.iter_mut().find(|r| r.token == token);
        let Some(t) = room.and_then(|r| r.threads.iter_mut().find(|t| t.id == thread)) else { return };
        t.title = title.into();
        self.thread_said(token, "thread_renamed", actor, title);
    }
}

impl Data {
    /// The thread the chat's own call names (`threadId`): 404 for one the room doesn't have. None
    /// asked, or no threads here: every message is of the call.
    pub(super) fn asked_thread(&self, at: usize, sent: &[(String, String)]) -> Result<Option<i64>, (u16, Value)> {
        let asked = field(sent, "threadId").and_then(|n| n.parse::<i64>().ok()).filter(|n| *n > 0);
        match asked.filter(|_| self.chat.has_threads()) {
            Some(id) if self.chat.rooms[at].threads.iter().any(|t| t.id == id) => Ok(Some(id)),
            Some(_) => Err(error(404, "thread")),
            None => Ok(None),
        }
    }

    /// Those of `messages` that are of `thread`; all of them without one.
    pub(super) fn only_of(messages: &mut Vec<&Message>, thread: Option<i64>) {
        if let Some(id) = thread {
            messages.retain(|m| m.id == id || (m.thread == id && m.system.is_empty()));
        }
    }

    /// `GET …/chat/subscribed-threads`: the threads the user follows, in every room, the most recently
    /// active first; those told never to tell are left out.
    pub(super) fn followed_threads(&mut self, sent: &[(String, String)]) -> (u16, Value) {
        if self.lacks("threads") {
            return ocs(404, json!({}));
        }
        if let Some((status, why)) = self.chat.threads.refuse_next.take() {
            return error(status, why);
        }
        let number = |k: &str| field(sent, k).and_then(|n| n.parse::<usize>().ok());
        let limit = number("limit").unwrap_or(100).clamp(1, 100);
        let from = if self.chat.threads.stuck_pages { 0 } else { number("offset").unwrap_or(0) };
        let off = self.chat.absent();
        let rooms = self.chat.rooms.iter().filter(|r| !r.gone);
        let mut all: Vec<(i64, Value)> = rooms
            .flat_map(|r| r.threads.iter().filter(|t| t.followed && t.level != 3).map(|t| (r.thread_activity(t.id), r.thread_json(t, &off))))
            .collect();
        all.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        ocs(200, all.into_iter().skip(from).take(limit).map(|(_, t)| t).collect())
    }

    /// A call to `…/chat/<token>/threads/…` of the room at `at`, `rest` the path after it.
    pub(super) fn thread_call(&mut self, at: usize, method: &str, rest: &[&str], sent: &[(String, String)]) -> (u16, Value) {
        let off = self.chat.absent();
        let room = &self.chat.rooms[at];
        if self.lacks("threads") {
            return ocs(404, json!({}));
        }
        if room.lobby && !room.moderated() {
            return ocs(412, json!({}));
        }
        if let Some((status, why)) = self.chat.threads.refuse_next.take() {
            return error(status, why);
        }
        let room = &self.chat.rooms[at];
        let number = |n: &str| n.parse::<i64>().ok();
        let place = |id: Option<i64>| id.and_then(|id| room.threads.iter().position(|t| t.id == id));
        match (method, rest) {
            ("GET", ["recent"]) => {
                let limit = field(sent, "limit").and_then(|n| n.parse::<usize>().ok()).unwrap_or(50).clamp(1, 50);
                let mut all: Vec<&FakeThread> = room.threads.iter().collect();
                all.sort_by_key(|t| std::cmp::Reverse((room.thread_activity(t.id), t.id)));
                ocs(200, all.into_iter().take(limit).map(|t| room.thread_json(t, &off)).collect())
            }
            ("GET", [id]) => match place(number(id)) {
                Some(i) => ocs(200, room.thread_json(&room.threads[i], &off)),
                None => error(404, "thread"),
            },
            ("PUT", [id]) => {
                let title: String = field(sent, "threadTitle").unwrap_or_default().trim().chars().take(TITLE).collect();
                let Some(i) = place(number(id)) else { return error(404, "thread") };
                let mine = room.messages.iter().any(|m| m.id == room.threads[i].id && m.actor_id == LOGIN);
                if title.is_empty() {
                    return error(400, "title");
                }
                if room.read_only || !(mine || room.moderated()) {
                    return error(403, "permission");
                }
                if self.chat.threads.bridged {
                    return error(406, "matrix");
                }
                let (token, id) = (room.token.clone(), room.threads[i].id);
                self.chat.rename_elsewhere(&token, id, LOGIN, &title);
                let room = &self.chat.rooms[at];
                ocs(200, room.thread_json(&room.threads[i], &off))
            }
            ("POST", [id, "notify"]) => {
                // It names a message: one of no thread, or one that isn't its thread's first, is refused.
                let level = field(sent, "level").and_then(|n| n.parse::<u8>().ok()).filter(|l| *l <= 3);
                let Some(m) = number(id).and_then(|id| room.messages.iter().find(|m| m.id == id)) else { return error(404, "message") };
                let Some(i) = place(Some(m.id)) else { return error(404, "top-most") };
                let Some(level) = level else { return error(400, "level") };
                let t = &mut self.chat.rooms[at].threads[i];
                (t.level, t.followed) = (level, t.followed || level != 0);
                let room = &self.chat.rooms[at];
                ocs(200, room.thread_json(&room.threads[i], &off))
            }
            _ => ocs(405, json!({})),
        }
    }
}

#[cfg(test)]
mod tests;
