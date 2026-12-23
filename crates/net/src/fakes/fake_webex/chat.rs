// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Webex's spaces: listed by pages, their messages read, posted, changed and deleted,
//! their members, the people and the files; and what a server that goes wrong, or means harm,
//! answers instead.

use serde_json::{Value, json};

use super::Reply;
use crate::fakes::fake_graph::rfc3339;
use crate::oauth::unpct;

/// The time of the first message, in milliseconds.
pub const T0: i64 = 1_790_812_800_000;
/// The host the photos are on.
pub const PHOTOS: &str = "photos.webexcontent.example";

/// An id as Webex makes them: a kind and a name of its own, in base64.
pub fn id(kind: &str, name: &str) -> String {
    crate::oauth::b64url(format!("ciscospark://us/{kind}/{name}").as_bytes())
}

/// A space.
pub struct Space {
    pub id: String,
    /// `direct`, `group`.
    pub kind: &'static str,
    pub title: String,
    pub team: bool,
    /// When something last happened in it, in milliseconds.
    pub at: i64,
    /// The newest first, as Webex lists them.
    pub messages: Vec<Value>,
    pub members: Vec<Value>,
    /// Fields its row has besides (`errors`), or has instead.
    pub odd: Value,
}

impl Space {
    pub fn new(name: &str, kind: &'static str, title: &str, at: i64) -> Space {
        Space { id: id("ROOM", name), kind, title: title.into(), team: false, at, messages: Vec::new(), members: Vec::new(), odd: json!({}) }
    }

    fn row(&self) -> Value {
        let mut row = json!({"id": self.id, "title": self.title, "type": self.kind, "isLocked": false, "lastActivity": rfc3339(self.at), "created": rfc3339(T0)});
        if self.team {
            row["teamId"] = json!(id("TEAM", "one"));
        }
        for (k, v) in self.odd.as_object().into_iter().flatten() {
            row[k] = v.clone();
        }
        row
    }
}

/// The account's spaces, and how the server answers about them.
pub struct Chat {
    /// Who is signed in (`/people/me`).
    pub me: Value,
    pub spaces: Vec<Space>,
    pub people: Vec<Value>,
    /// The most rows and the most messages in a page, whatever was asked.
    pub rooms_cap: usize,
    pub messages_cap: usize,
    /// The spaces come in no order, whatever was asked.
    pub unsorted: bool,
    /// The `Link` header of every listing, in place of the right one.
    pub link: Option<String>,
    /// Headers every answer has.
    pub headers: Vec<(String, String)>,
    /// How many requests are answered before a 429, and its `Retry-After`.
    pub limited: Option<(usize, Option<String>)>,
    /// How many times it says so before it answers again.
    pub limited_times: usize,
    /// Someone else's message, that comes just after the first one posted here.
    pub meanwhile: Option<Value>,
    /// Requests that begin so (`GET /v1/people?`) get this answer instead: a string goes out as it is.
    pub instead: Vec<(&'static str, u16, Value)>,
    /// What moves a space's `lastActivity`: `send`, `reply`, `edit`, `delete`.
    pub moves: Vec<&'static str>,
    /// The next of these is done, and its answer lost.
    pub lost: Option<&'static str>,
    /// A message deleted still shows the next time its space is read.
    pub lingers: bool,
    /// What `HEAD` on a file answers.
    pub file: (u16, Vec<(String, String)>),
    /// The time of the next thing done here, in milliseconds.
    pub clock: i64,
    /// Requests answered, and messages posted.
    pub asked: usize,
    pub posted: usize,
    /// What was posted, changed and deleted, in order: the gesture and the space's id.
    pub done: Vec<(&'static str, String)>,
}

impl Chat {
    pub fn new(me: Value) -> Chat {
        Chat {
            me,
            spaces: Vec::new(),
            people: Vec::new(),
            rooms_cap: 1000,
            messages_cap: 1000,
            unsorted: false,
            link: None,
            headers: Vec::new(),
            limited: None,
            limited_times: usize::MAX,
            meanwhile: None,
            instead: Vec::new(),
            moves: vec!["send", "reply"],
            lost: None,
            lingers: false,
            file: (200, vec![("Content-Type".into(), "text/plain".into()), ("Content-Length".into(), "9".into())]),
            clock: T0 + 100_000_000,
            asked: 0,
            posted: 0,
            done: Vec::new(),
        }
    }

    /// The answer to a request about the spaces; `None`: it's about something else.
    pub fn answer(&mut self, base: &str, method: &str, target: &str, body: &[u8]) -> Option<Reply> {
        let call = format!("{method} {target}");
        self.asked += 1;
        let mut reply = if self.limited_times > 0 && self.limited.as_ref().is_some_and(|(after, _)| self.asked > *after) {
            self.limited_times -= 1;
            let mut reply = Reply::from((429, json!({"message": "Too many requests"})));
            reply.headers.extend(self.limited.iter().filter_map(|(_, wait)| wait.clone()).map(|wait| ("Retry-After".to_string(), wait)));
            reply
        } else if let Some((_, status, body)) = self.instead.iter().find(|(start, _, _)| call.starts_with(start)) {
            (*status, body.clone()).into()
        } else {
            self.routed(base, method, target, body)?
        };
        reply.headers.extend(self.headers.iter().cloned());
        Some(reply)
    }

    fn routed(&mut self, base: &str, method: &str, target: &str, body: &[u8]) -> Option<Reply> {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let get = |name: &str| query.split('&').filter_map(|kv| kv.split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| unpct(v));
        let number = |name: &str| get(name).and_then(|v| v.parse::<usize>().ok());
        let (rest, asked) = (path.strip_prefix("/v1/")?, target.strip_prefix("/v1/")?);
        let (what, one) = rest.split_once('/').map_or((rest, None), |(what, id)| (what, Some(unpct(id))));
        let gone = || Reply::from((404, json!({"message": "The requested resource could not be found."})));
        Some(match (method, what, one) {
            ("GET", "people", Some(one)) if one == "me" => (200, self.me.clone()).into(),
            ("GET", "people", None) => {
                let ids = get("id").unwrap_or_default();
                let found: Vec<Value> = self.people.iter().filter(|p| ids.split(',').any(|i| p["id"] == i)).cloned().collect();
                (200, json!({"items": found, "notFoundIds": null})).into()
            }
            ("GET", "rooms", None) => {
                let mut order: Vec<&Space> = self.spaces.iter().collect();
                if get("sortBy").as_deref() == Some("lastactivity") && !self.unsorted {
                    order.sort_by_key(|s| std::cmp::Reverse(s.at));
                }
                let rows = order.iter().map(|s| s.row()).collect();
                self.page(base, asked, rows, number("cursor"), number("max").unwrap_or(100).min(self.rooms_cap))
            }
            ("GET", "rooms", Some(one)) => self.spaces.iter().find(|s| s.id == one).map_or_else(gone, |s| (200, s.row()).into()),
            ("GET", "memberships", None) => match self.spaces.iter().find(|s| Some(&s.id) == get("roomId").as_ref()) {
                None => gone(),
                Some(s) => self.page(base, asked, s.members.clone(), number("cursor"), number("max").unwrap_or(100)),
            },
            ("GET", "messages", None) => match self.spaces.iter().position(|s| Some(&s.id) == get("roomId").as_ref()) {
                None => gone(),
                Some(i) => {
                    let rows = self.spaces.get(i).map(|s| s.messages.clone()).unwrap_or_default();
                    self.spaces.iter_mut().for_each(|s| s.messages.retain(|m| m["deleted"].is_null()));
                    self.page(base, asked, rows, number("cursor"), number("max").unwrap_or(50).min(self.messages_cap))
                }
            },
            ("GET", "messages", Some(one)) => {
                self.spaces.iter().flat_map(|s| &s.messages).find(|m| m["id"] == one).map_or_else(gone, |m| (200, m.clone()).into())
            }
            ("HEAD", "contents", Some(_)) => Reply { headers: self.file.1.clone(), ..(self.file.0, Value::Null).into() },
            ("POST", "messages", None) => self.post(&serde_json::from_slice(body).unwrap_or_default()),
            ("PUT", "messages", Some(one)) => self.change(&one, &serde_json::from_slice(body).unwrap_or_default()),
            ("DELETE", "messages", Some(one)) => self.delete(&one),
            _ => return None,
        })
    }

    /// A page of `rows` from `at`, with a `Link` to the next one when some are left.
    fn page(&self, base: &str, asked: &str, rows: Vec<Value>, at: Option<usize>, most: usize) -> Reply {
        let at = at.unwrap_or(0);
        let end = at.saturating_add(most);
        let query: String =
            asked.split_once('?').map_or("", |(_, q)| q).split('&').filter(|kv| !kv.starts_with("cursor=")).map(|kv| format!("{kv}&")).collect();
        let path = asked.split('?').next().unwrap_or_default();
        let link = self.link.clone().or_else(|| (end < rows.len()).then(|| format!("<{base}/{path}?{query}cursor={end}>; rel=\"next\"")));
        let mut reply = Reply::from((200, json!({"items": rows.iter().skip(at).take(most).collect::<Vec<_>>()})));
        reply.headers.extend(link.map(|link| ("Link".to_string(), link)));
        reply
    }

    /// Something done in the space at `i`: its answer, or none when it's to be lost.
    fn did(&mut self, i: usize, gesture: &'static str, answer: (u16, Value)) -> Reply {
        self.clock += 1000;
        if let Some(s) = self.spaces.get_mut(i) {
            if self.moves.contains(&gesture) {
                s.at = self.clock;
            }
            self.done.push((gesture, s.id.clone()));
        }
        Reply { lost: self.lost.take_if(|l| *l == gesture).is_some(), ..answer.into() }
    }

    fn holder(&self, message: &str) -> Option<usize> {
        self.spaces.iter().position(|s| s.messages.iter().any(|m| m["id"] == message))
    }

    fn post(&mut self, body: &Value) -> Reply {
        let Some(i) = self.spaces.iter().position(|s| s.id == body["roomId"]) else {
            return (404, json!({"message": "The requested resource could not be found."})).into();
        };
        self.posted += 1;
        let mut m = json!({
            "id": id("MESSAGE", &format!("posted-{}", self.posted)),
            "roomId": body["roomId"], "text": body["text"], "personId": self.me["id"], "created": rfc3339(self.clock)
        });
        let reply = !body["parentId"].is_null();
        if reply {
            m["parentId"] = body["parentId"].clone();
        }
        if let Some(s) = self.spaces.get_mut(i) {
            s.messages.insert(0, m.clone());
            if let Some(theirs) = self.meanwhile.take() {
                s.messages.insert(0, theirs);
            }
        }
        self.did(i, if reply { "reply" } else { "send" }, (200, m))
    }

    fn change(&mut self, message: &str, body: &Value) -> Reply {
        let Some(i) = self.holder(message) else {
            return (404, json!({"message": "The requested resource could not be found."})).into();
        };
        let at = rfc3339(self.clock);
        let mut changed = Value::Null;
        for m in self.spaces.get_mut(i).into_iter().flat_map(|s| &mut s.messages).filter(|m| m["id"] == message) {
            m["text"] = body["text"].clone();
            m["updated"] = json!(at);
            changed = m.clone();
        }
        self.did(i, "edit", (200, changed))
    }

    fn delete(&mut self, message: &str) -> Reply {
        let Some(i) = self.holder(message) else {
            return (404, json!({"message": "The requested resource could not be found."})).into();
        };
        if let Some(s) = self.spaces.get_mut(i) {
            s.messages.iter_mut().filter(|m| m["id"] == message).for_each(|m| m["deleted"] = json!(true));
            s.messages.retain(|m| self.lingers || m["deleted"].is_null());
        }
        self.did(i, "delete", (204, Value::Null))
    }
}
