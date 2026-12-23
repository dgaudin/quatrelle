// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Nextcloud's notifications (the `notifications` app, API v2): the list with an ETag
//! that changes when a notification comes or goes (`If-None-Match` with it: 304), the app absent
//! (404), and a count of the `DELETE`s it was sent (Quatrelle sends none).

use super::*;

/// The notifications' path.
const NOTIFICATIONS: &str = "/ocs/v2.php/apps/notifications/api/v2/notifications";

/// A notification of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeNote {
    /// Set by [`Server::add_note`].
    pub id: i64,
    pub app: String,
    /// `call`, `chat` (`object_id` is `<token>/<message>`, or `<token>/<message>/<thread>`) or `room`.
    pub object_type: String,
    pub object_id: String,
    /// The user it comes from, empty for none.
    pub actor: String,
    /// The actor is a guest.
    pub guest: bool,
    pub room_name: String,
    /// ISO 8601, as the server writes it.
    pub datetime: String,
    pub should_notify: bool,
    /// The raw subject (`reminder` for a reminder that is due), empty: `A notification`.
    pub subject: String,
    /// The message a reminder is about, 0 for none (kept here: the API says it in `object_id`).
    pub message_id: i64,
}

impl FakeNote {
    fn of(object_type: &str, object_id: String, actor: &str) -> FakeNote {
        FakeNote {
            id: 0,
            app: "spreed".into(),
            object_type: object_type.into(),
            object_id,
            actor: actor.into(),
            guest: false,
            room_name: "Budget".into(),
            datetime: "2026-12-14T10:00:00+00:00".into(),
            should_notify: true,
            subject: String::new(),
            message_id: 0,
        }
    }

    /// A reminder of message `message` of `actor` in the room `token`, due at `due` (seconds): Talk
    /// makes it `object_type` `reminder` dated at that time, and the API names the message after
    /// the token as for a message (a room the user keeps private would say the token alone).
    pub fn reminder(token: &str, message: i64, actor: &str, due: i64) -> FakeNote {
        let at = FakeNote::of("reminder", format!("{token}/{message}"), actor);
        FakeNote { subject: "reminder".into(), message_id: message, datetime: iso(due), ..at }
    }

    /// A call of `actor` in the room `token`.
    pub fn call(token: &str, actor: &str) -> FakeNote {
        FakeNote::of("call", token.into(), actor)
    }

    /// A message `message` of `actor` in the room `token`.
    pub fn chat(token: &str, message: i64, actor: &str) -> FakeNote {
        FakeNote::of("chat", format!("{token}/{message}"), actor)
    }

    /// The same, of a message in the thread `thread`, which the server names after it.
    pub fn in_thread(token: &str, message: i64, thread: i64, actor: &str) -> FakeNote {
        FakeNote::of("chat", format!("{token}/{message}/{thread}"), actor)
    }

    /// An invitation of `actor` to the room `token`.
    pub fn room(token: &str, actor: &str) -> FakeNote {
        FakeNote::of("room", token.into(), actor)
    }

    fn json(&self) -> Value {
        let mut params = json!({"call": {"type": "call", "id": "1", "name": self.room_name}});
        if !self.actor.is_empty() {
            let kind = if self.guest { "guest" } else { "user" };
            params[kind] = json!({"type": kind, "id": self.actor, "name": self.actor});
        }
        let subject = if self.subject.is_empty() { "A notification" } else { self.subject.as_str() };
        json!({
            "notification_id": self.id, "app": self.app, "user": LOGIN, "datetime": self.datetime,
            "object_type": self.object_type, "object_id": self.object_id, "subject": subject,
            "message": "", "link": "http://127.0.0.1:1/never-opened", "subjectRichParameters": params,
            "shouldNotify": self.should_notify,
        })
    }
}

/// A time in seconds since 1970 as the server writes it.
fn iso(t: i64) -> String {
    let (y, m, d) = quatrelle_model::dates::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}+00:00", s / 3_600, s % 3_600 / 60, s % 60)
}

/// What the fake keeps of the notifications.
pub struct Notes {
    /// The `notifications` app is installed.
    pub app: bool,
    pub list: Vec<FakeNote>,
    /// The `DELETE`s seen.
    pub deleted: usize,
    /// Answered as the ETag, in place of the counter's.
    pub etag_out: Option<String>,
    /// The notifications alone answer 429 with this `Retry-After` (seconds).
    pub busy: Option<u64>,
    next_id: i64,
    /// Changed at each notification added or removed: it makes the ETag.
    version: u64,
}

impl Default for Notes {
    fn default() -> Notes {
        Notes { app: true, list: Vec::new(), deleted: 0, etag_out: None, busy: None, next_id: 100, version: 1 }
    }
}

impl Notes {
    /// Add a notification; its id.
    pub(super) fn add(&mut self, mut note: FakeNote) -> i64 {
        self.next_id += 1;
        note.id = self.next_id;
        self.version += 1;
        self.list.push(note);
        self.next_id
    }

    /// Remove the notifications for which `gone` says so.
    pub(super) fn remove_where(&mut self, gone: impl Fn(&FakeNote) -> bool) {
        let before = self.list.len();
        self.list.retain(|n| !gone(n));
        if self.list.len() != before {
            self.version += 1;
        }
    }
}

impl Data {
    /// Whether this path is the notifications'.
    pub(super) fn is_notes(path: &str) -> bool {
        path == NOTIFICATIONS || path.strip_prefix(NOTIFICATIONS).is_some_and(|rest| rest.starts_with('/'))
    }

    /// A call to the notifications; `matched` is the request's `If-None-Match`.
    pub(super) fn notes_call(&mut self, method: &str, path: &str, matched: Option<&str>) -> (u16, Value) {
        if !self.notes.app {
            return (404, json!({"message": "Page not found"}));
        }
        if let Some(wait) = self.notes.busy {
            self.headers_out.push(("Retry-After".into(), wait.to_string()));
            return ocs(429, json!({}));
        }
        match (method, path == NOTIFICATIONS) {
            ("GET", true) => {
                let etag = self.notes.etag_out.clone().unwrap_or_else(|| format!("\"notes-{}\"", self.notes.version));
                if matched == Some(etag.as_str()) {
                    self.headers_out.push(("ETag".into(), etag));
                    return (304, Value::Null);
                }
                self.headers_out.push(("ETag".into(), etag));
                ocs(200, json!(self.notes.list.iter().map(FakeNote::json).collect::<Vec<_>>()))
            }
            ("DELETE", _) => {
                self.notes.deleted += 1;
                ocs(200, json!([]))
            }
            _ => ocs(405, json!({})),
        }
    }
}

impl Server {
    /// Add a notification; its id.
    pub fn add_note(&self, mut note: FakeNote) -> i64 {
        let mut data = self.data.lock().unwrap();
        data.notes.next_id += 1;
        note.id = data.notes.next_id;
        data.notes.version += 1;
        data.notes.list.push(note.clone());
        note.id
    }

    /// Remove a notification (the call ended, the message was read elsewhere).
    pub fn remove_note(&self, id: i64) {
        let mut data = self.data.lock().unwrap();
        data.notes.list.retain(|n| n.id != id);
        data.notes.version += 1;
    }

    /// Install the `notifications` app, or take it away (every call is 404).
    pub fn set_notifications_app(&self, installed: bool) {
        self.data.lock().unwrap().notes.app = installed;
    }

    /// The notifications alone are refused (429, `Retry-After` of this many seconds), or answer
    /// again (`None`); the rest of the server goes on.
    pub fn set_notes_busy(&self, retry_after: Option<u64>) {
        self.data.lock().unwrap().notes.busy = retry_after;
    }

    /// How many `DELETE`s of notifications the server was sent.
    pub fn notes_deleted(&self) -> usize {
        self.data.lock().unwrap().notes.deleted
    }

    /// The call of room `token` began at `started` (seconds since 1970); 0: it is over.
    pub fn set_call(&self, token: &str, started: i64) {
        let mut data = self.data.lock().unwrap();
        for room in data.chat.rooms.iter_mut().filter(|r| r.token == token) {
            room.call_started = started;
        }
    }
}
