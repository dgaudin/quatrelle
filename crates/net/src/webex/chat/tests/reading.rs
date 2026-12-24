// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the list, the open space, the copy and the people, over the fake server. Here, what they
//! share, and the first reading; the rest by what it is about.

use quatrelle_model::pim::teams::{ChatMessage, ChatRow, News};
use quatrelle_model::pim::webex::MayWrite;
use serde_json::Value;

use super::*;
use crate::fake_webex::chat::{Space, T0};
use crate::teams::sync::rfc3339;

mod asked;
mod copy;
mod hostile;
mod lagging;
mod listed;
mod messages;
mod order;
mod outsiders;
mod people;
mod trusted;

/// Someone: their name in the ids, and how they are called.
pub(super) fn person(who: &str, name: &str, org: &str) -> Value {
    json!({"id": id("PEOPLE", who), "displayName": name, "emails": [format!("{who}@{org}.example")], "orgId": id("ORGANIZATION", org)})
}

pub(super) fn everyone() -> Vec<Value> {
    vec![person("ana", "Ana Exemple", "studio"), person("bruno", "Bruno Lemaire", "studio"), person("karim", "Karim Exemple", "fabrikam")]
}

pub(super) fn member(p: &Value) -> Value {
    json!({"id": id("MEMBERSHIP", "x"), "personId": p["id"], "personDisplayName": p["displayName"], "personEmail": p["emails"][0],
        "personOrgId": p["orgId"], "isModerator": false})
}

/// A message `name` of `who`, created at `at`.
pub(super) fn message(name: &str, who: &str, at: i64, text: &str) -> Value {
    json!({"id": id("MESSAGE", name), "text": text, "personId": id("PEOPLE", who), "personEmail": format!("{who}@studio.example"),
        "created": rfc3339(at)})
}

/// A group of the three, with `messages` as `(who, text)`, a minute apart, up to `at`.
pub(super) fn group(name: &str, at: i64, messages: &[(&str, &str)]) -> Space {
    let mut s = Space::new(name, "group", &format!("Space {name}"), at);
    s.members = everyone().iter().map(member).collect();
    let n = i64::try_from(messages.len()).unwrap();
    for (i, (who, text)) in (1i64..).zip(messages) {
        s.messages.insert(0, message(&format!("{name}-{i}"), who, at - (n - i) * 60_000, text));
    }
    s
}

/// An account of `n` groups, the first one the most recently active, each with three messages.
pub(crate) fn account(n: usize) -> Chat {
    let mut chat = empty();
    chat.people = everyone();
    let texts = [("karim", "Here is the plan"), ("ana", "Thank you"), ("bruno", "Thirty-five percent")];
    chat.spaces = (0..n).map(|i| group(&format!("s{i}"), T0 + 1_000_000_000 - i64::try_from(i).unwrap() * 3_600_000, &texts)).collect();
    chat
}

pub(super) fn space_id(name: &str) -> String {
    id("ROOM", name)
}

pub(super) fn message_id(name: &str) -> String {
    id("MESSAGE", name)
}

impl Harness {
    pub(super) fn fake<T>(&self, change: impl FnOnce(&mut Chat) -> T) -> T {
        change(self.server.data.lock().unwrap().chat.as_mut().unwrap())
    }

    /// The time, in milliseconds.
    pub(super) fn ms(&self) -> i64 {
        self.clock.unix() * 1_000
    }

    /// Someone writes in the space `name`, now or `ago` seconds ago; whether its activity says so.
    pub(super) fn write(&self, name: &str, m: &str, who: &str, ago: i64, moves: bool) {
        let at = self.ms() - ago * 1_000;
        self.fake(|c| {
            let s = c.spaces.iter_mut().find(|s| s.id == space_id(name)).unwrap();
            s.messages.insert(0, message(m, who, at, &format!("Said {m}")));
            if moves {
                s.at = at;
            }
        });
    }

    /// The first reading made, and what it told let go.
    pub(super) fn read_first(&mut self) {
        self.during(130);
        self.told();
    }

    pub(super) fn open(&mut self, name: &str, focused: bool) {
        self.job(Job::Open { chat: Some(space_id(name)), focused });
    }

    /// The same copy and account, started again later.
    pub(super) fn again(self) -> Harness {
        let Harness { w, server, clock, store, .. } = self;
        let proves = w.d.absence_proves;
        drop(w);
        harness_on(store, server, clock).supposing(proves)
    }

    /// The requests but for the token's.
    pub(super) fn asked(&self) -> Vec<String> {
        self.calls().into_iter().filter(|c| c.starts_with("GET")).collect()
    }

    /// The spaces whose messages were asked for since the first `n` requests, by the names of `account`.
    pub(super) fn read_since(&self, n: usize) -> Vec<String> {
        let name = |c: &String| {
            let room = c.strip_prefix("GET /v1/messages?roomId=")?.split('&').next()?.to_string();
            let data = self.server.data.lock().unwrap();
            let s = data.chat.as_ref()?.spaces.iter().find(|s| s.id == room.replace("%3D", "="))?;
            Some(s.title.trim_start_matches("Space ").to_string())
        };
        self.asked().iter().skip(n).filter_map(name).collect()
    }
}

pub(super) fn news(told: &[Event]) -> Vec<News> {
    told.iter().filter_map(|e| if let Event::News { news } = e { Some(news.clone()) } else { None }).flatten().collect()
}

/// The last row told of the space `name`.
pub(super) fn row(told: &[Event], name: &str) -> Option<ChatRow> {
    let mut rows = told.iter().filter_map(|e| if let Event::Chats { rows, .. } = e { Some(rows) } else { None }).flatten();
    rows.rfind(|r| r.id == space_id(name)).cloned()
}

pub(super) fn gone(told: &[Event]) -> Vec<String> {
    told.iter().filter_map(|e| if let Event::Gone { chat } = e { Some(chat.clone()) } else { None }).collect()
}

/// The messages told: whether each lot is fresh, and its texts.
pub(super) fn said(told: &[Event]) -> Vec<(bool, Vec<String>)> {
    let texts = |all: &[ChatMessage]| all.iter().map(|m| m.body.plain()).collect::<Vec<_>>();
    told.iter().filter_map(|e| if let Event::Messages { messages, fresh, .. } = e { Some((*fresh, texts(messages))) } else { None }).collect()
}

pub(super) fn changed(told: &[Event]) -> Vec<ChatMessage> {
    told.iter().filter_map(|e| if let Event::Changed { messages, .. } = e { Some(messages.clone()) } else { None }).flatten().collect()
}

/// Thirty spaces: 62 requests at most, whose sign-in it is among them, spread over two minutes; everything
/// is read, and nothing is announced.
#[test]
fn the_first_reading_asks_little_and_announces_nothing() {
    let mut h = harness(account(40));
    h.during(118);
    let asked = h.asked();
    assert_eq!(asked.len(), 62, "{asked:#?}");
    assert_eq!(asked.iter().filter(|c| c.starts_with("GET /v1/messages?")).count(), 30);
    assert_eq!(asked.iter().filter(|c| c.starts_with("GET /v1/memberships?")).count(), 30);
    let told = h.told();
    assert_eq!((news(&told), status(&told)), (vec![], vec![(Status::UpToDate, None)]));
    // The most recently active first.
    assert_eq!(h.read_since(0)[..3], ["s0", "s1", "s2"]);
    for n in 0..40 {
        let r = row(&told, &format!("s{n}")).unwrap();
        assert_eq!((r.unread, r.members, r.external), (0, if n < 30 { 3 } else { 0 }, n < 30), "{n}");
        assert_eq!(r.last_line, if n < 30 { "Bruno: Thirty-five percent" } else { "" });
        assert_eq!(r.name, format!("Space s{n}"));
    }
    // It isn't made again by the next start.
    h.during(20);
    let mut h = h.again();
    let before = h.asked().len();
    h.during(25);
    let again = h.asked().split_off(before);
    assert!(again.len() <= 5, "whose it is, the list twice, a space in its turn: {again:?}");
}

/// An account that has fewer, or none: it ends all the same.
#[test]
fn a_small_account_is_read_whole() {
    let mut h = harness(account(2));
    h.during(7);
    assert_eq!(h.asked().len(), 2 + 4, "{:?}", h.asked());
    let mut h = harness(empty());
    h.during(60);
    assert_eq!(status(&h.told()), [(Status::UpToDate, None)]);
    assert!(h.asked().len() <= 6, "{:?}", h.asked());
    // The spaces an empty first answer kept quiet about are a first list still: nothing is new.
    h.fake(|c| c.spaces = account(3).spaces);
    h.during(60);
    let told = h.told();
    assert_eq!((news(&told), row(&told, "s1").unwrap().unread), (vec![], 0));
}
