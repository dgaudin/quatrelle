// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages the fake Nextcloud's Talk sends later (`…/chat/<token>/schedule`): the user's own,
//! in each room ([`ChatRoom::laters`]). Coupled to the feature `scheduled-messages`; a room of
//! another server has none. They go when the test says so ([`Chat::send_laters`]), as a server's
//! tasks run: late, and sometimes a message that went stays in the list as one that didn't.

use super::rooms::error;
use super::*;

/// How the fake takes what is to be sent later.
#[derive(Clone, Debug, Default)]
pub struct Scheduling {
    /// The next call is answered with this status and this word, nothing done.
    pub refuse_next: Option<(u16, &'static str)>,
    /// The next making, change or deletion is done but its answer is lost: the connection closes.
    pub lose_next: bool,
    /// The next one is neither done nor answered.
    pub drop_next: bool,
    /// The next one is done, and a proxy answers this status in the server's place.
    pub done_but_says: Option<u16>,
    /// The words are kept another way than they were given.
    pub rewrites: bool,
    /// So many lists are given, then none is: the connection closes.
    pub lists_left: Option<usize>,
    /// How many were made: each its number.
    pub made: u64,
}

/// A message waiting, as the server keeps it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FakeLater {
    /// 64 bits written in digits.
    pub id: String,
    pub text: String,
    /// When it goes, in seconds since 1970 (`sendAt`).
    pub at: i64,
    pub silent: bool,
    pub thread: i64,
    /// The title of the thread it begins.
    pub title: String,
    /// The message it answers, as Talk's `parent`; null for none.
    pub parent: Value,
    /// When it was to go, for one the server says it couldn't send (`originalSendAt`); 0: it waits.
    pub failed_at: i64,
}

impl FakeLater {
    pub fn new(id: &str, text: &str, at: i64) -> FakeLater {
        FakeLater { id: id.into(), text: text.into(), at, ..FakeLater::default() }
    }

    fn json(&self) -> Value {
        let mut v = json!({
            "id": self.id, "actorType": "users", "actorId": LOGIN, "actorDisplayName": LOGIN, "message": self.text,
            "messageType": "comment", "createdAt": 1_792_000_000, "sendAt": self.at, "silent": self.silent, "threadId": self.thread,
            "originalSendAt": if self.failed_at > 0 { json!(self.failed_at) } else { Value::Null },
        });
        if !self.title.is_empty() {
            v["threadTitle"] = json!(self.title);
        }
        if !self.parent.is_null() {
            v["parent"] = self.parent.clone();
        }
        v
    }
}

impl Chat {
    /// The server's tasks run at `now`: the messages of room `token` whose time came are said in
    /// it; `left`: they stay in the list all the same, as ones that weren't sent.
    pub fn send_laters(&mut self, token: &str, now: i64, left: bool) {
        let Some(at) = self.rooms.iter().position(|r| r.token == token) else { return };
        let room = &mut self.rooms[at];
        let (due, waiting): (Vec<FakeLater>, Vec<FakeLater>) =
            std::mem::take(&mut room.laters).into_iter().partition(|l| l.failed_at == 0 && l.at <= now);
        room.laters = waiting;
        for later in due {
            self.next_message += 1;
            let said = Message { silent: later.silent, parent: later.parent.clone(), ..Message::said(self.next_message, LOGIN, &later.text) };
            let title = Some(later.title.clone()).filter(|t| !t.is_empty());
            let aim = Aim { reply_to: later.parent["id"].as_i64(), thread: Some(later.thread).filter(|t| *t > 0), title };
            // One whose thread is gone by then isn't sent.
            let gone = self.put_message(at, said, &aim).is_err();
            if left || gone {
                self.rooms[at].laters.push(FakeLater { failed_at: later.at, ..later });
            }
        }
    }
}

impl ChatRoom {
    /// What the room says of them (`hasScheduledMessages`): how many there are, or what the test has
    /// it say.
    pub(super) fn scheduled_said(&self) -> Value {
        if let Some(says) = &self.scheduled_says {
            return says.clone();
        }
        json!(self.laters.iter().filter(|l| !l.id.is_empty() && !l.text.is_empty() && l.at > 0).count())
    }
}

impl Data {
    /// A call to `…/chat/<token>/schedule` of the room at `at`, or to one of its messages (`id`).
    pub(super) fn schedule_call(&mut self, at: usize, method: &str, id: Option<&str>, _sent: &[(String, String)], body: &[u8]) -> (u16, Value) {
        if self.lacks("scheduled-messages") || self.chat.rooms.get(at).is_none_or(|r| !r.remote.is_empty()) {
            return ocs(404, json!({}));
        }
        if let Some((status, why)) = self.chat.scheduling.refuse_next.take() {
            return error(status, why);
        }
        if method == "GET" {
            return self.schedule_list(at);
        }
        if std::mem::take(&mut self.chat.scheduling.drop_next) {
            return (0, Value::Null);
        }
        let answer = self.schedule_write(at, method, id, &serde_json::from_slice(body).unwrap_or_default());
        if std::mem::take(&mut self.chat.scheduling.lose_next) {
            return (0, Value::Null);
        }
        match self.chat.scheduling.done_but_says.take() {
            Some(status) => (status, Value::String("<html>".into())),
            None => answer,
        }
    }

    fn schedule_list(&mut self, at: usize) -> (u16, Value) {
        match &mut self.chat.scheduling.lists_left {
            Some(0) => return (0, Value::Null),
            Some(n) => *n -= 1,
            None => {}
        }
        ocs(200, json!(self.chat.rooms[at].laters.iter().map(FakeLater::json).collect::<Vec<_>>()))
    }

    fn schedule_write(&mut self, at: usize, method: &str, id: Option<&str>, asked: &Value) -> (u16, Value) {
        let known = id.map(|id| self.chat.rooms[at].laters.iter().position(|l| l.id == id));
        let now = self.dated_by.as_ref().map_or_else(|| self.now_seconds(), |now| now());
        let place = match (method, known) {
            (_, Some(None)) => return ocs(404, json!({})),
            ("DELETE", Some(Some(i))) => {
                self.chat.rooms[at].laters.remove(i);
                return ocs(200, json!([]));
            }
            ("POST", Some(place)) => place,
            ("POST", None) => None,
            _ => return ocs(405, json!({})),
        };
        let (text, send_at) = (asked["message"].as_str().unwrap_or_default().trim(), asked["sendAt"].as_i64().unwrap_or(0));
        if text.is_empty() {
            return error(400, "message");
        }
        if text.chars().count() > self.chat.max_length {
            return ocs(413, json!({}));
        }
        if send_at <= now {
            return error(400, "send-at");
        }
        let silent = asked["silent"] == true;
        if let Some(i) = place {
            let later = &mut self.chat.rooms[at].laters[i];
            (later.text, later.at, later.silent, later.failed_at) = (text.into(), send_at, silent, 0);
            return ocs(202, later.json());
        }
        let parent = match asked["replyTo"].as_i64() {
            Some(id) => match self.chat.rooms[at].messages.iter().find(|m| m.id == id) {
                Some(m) => m.json(&self.chat.rooms[at].token),
                None => return error(400, "reply-to"),
            },
            None => Value::Null,
        };
        self.chat.scheduling.made += 1;
        let later = FakeLater {
            // Longer than a number a double holds.
            id: (7_277_186_123_456_789_000 + self.chat.scheduling.made).to_string(),
            text: if self.chat.scheduling.rewrites { text.to_uppercase() } else { text.into() },
            at: send_at,
            silent,
            thread: asked["threadId"].as_i64().unwrap_or(0),
            title: asked["threadTitle"].as_str().unwrap_or_default().into(),
            parent,
            failed_at: 0,
        };
        let json = later.json();
        self.chat.rooms[at].laters.push(later);
        ocs(201, json)
    }
}
