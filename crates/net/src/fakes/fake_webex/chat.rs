// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake Webex's spaces: what an account has, and what a server that goes wrong, or means harm,
//! answers instead. What each route says is in its file: what is read ([`spaces`]), what is written
//! ([`posting`]), the files ([`contents`]). A route that is known and not written yet answers 501.

use serde_json::{Value, json};

use super::Reply;
use crate::fakes::fake_graph::{http_date, rfc3339};
use crate::oauth::unpct;

mod contents;
mod posting;
mod spaces;

pub use contents::{Form, Got};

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
    /// This many of the next messages posted are cut off, nothing done of them.
    pub cut: usize,
    /// A message deleted still shows the next time its space is read.
    pub lingers: bool,
    /// What `HEAD` on a file answers.
    pub file: (u16, Vec<(String, String)>),
    /// What the next `GET`s of a file answer; the last one stays. None: 404.
    pub gets: Vec<Got>,
    /// The messages posted with a file, as their forms said them.
    pub forms: Vec<Form>,
    /// The time of the next thing done here, in milliseconds.
    pub clock: i64,
    /// What says the time each answer is dated with, in seconds; none: they aren't, but by `headers`.
    pub dated: Option<Box<dyn Fn() -> i64 + Send>>,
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
            cut: 0,
            lingers: false,
            file: (200, vec![("Content-Type".into(), "text/plain".into()), ("Content-Length".into(), "9".into())]),
            gets: Vec::new(),
            forms: Vec::new(),
            clock: T0 + 100_000_000,
            dated: None,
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
        if let Some(now) = &self.dated {
            reply.headers.push(("Date".into(), http_date(now())));
        }
        Some(reply)
    }

    fn routed(&mut self, base: &str, method: &str, target: &str, body: &[u8]) -> Option<Reply> {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let (rest, asked) = (path.strip_prefix("/v1/")?, target.strip_prefix("/v1/")?);
        let (what, one) = rest.split_once('/').map_or((rest, None), |(what, id)| (what, Some(unpct(id))));
        let ask = Ask { base, method, what, one: one.as_deref(), query, asked, body };
        self.read(&ask).or_else(|| self.contents(&ask)).or_else(|| self.written(&ask))
    }
}

/// A request about the spaces, taken apart.
struct Ask<'a> {
    base: &'a str,
    method: &'a str,
    /// `rooms`, `messages`…
    what: &'a str,
    /// The one of them it is about, by its id.
    one: Option<&'a str>,
    query: &'a str,
    /// The path under the API, with its query.
    asked: &'a str,
    body: &'a [u8],
}

impl Ask<'_> {
    fn get(&self, name: &str) -> Option<String> {
        self.query.split('&').filter_map(|kv| kv.split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| unpct(v))
    }

    fn number(&self, name: &str) -> Option<usize> {
        self.get(name).and_then(|v| v.parse().ok())
    }

    fn json(&self) -> Value {
        serde_json::from_slice(self.body).unwrap_or_default()
    }
}

fn gone() -> Reply {
    (404, json!({"message": "The requested resource could not be found."})).into()
}

/// What a route that isn't written yet answers.
fn not_yet() -> Reply {
    (501, json!({"message": "The fake doesn't do this yet."})).into()
}
