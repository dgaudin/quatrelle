// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message whose text the server worded for the reader at the time (`{actor} …`, a file not yet
//! visible to the account) is read again later, a few times at most; and a copy that holds an
//! older version of a message is repaired when the room opens.

use quatrelle_model::pim::talk::Event;
use quatrelle_model::pim::teams::ChatMessage;
use serde_json::json;

use super::super::store::{Copy, Identity};
use super::super::worker_tests::{ACCOUNT, Harness, connecting, harness, harness_with, room};
use crate::fake_nextcloud::Message;

/// What Talk says when the file isn't visible to the reader yet.
fn worded(id: i64) -> Message {
    let mut m = Message::said(id, "bob", "{actor} shared a file which is no longer available");
    m.parameters = json!({"actor": {"type": "user", "id": "bob", "name": "Bob"}});
    m
}

/// The message once the file can be seen.
fn shared(id: i64) -> Message {
    let mut m = Message::said(id, "bob", "{file}");
    m.parameters = json!({"file": {
        "type": "file", "id": "77", "name": "photo.png", "path": "Talk/photo.png",
        "link": "https://example.org/f/77", "size": 10, "mimetype": "image/png"
    }});
    m
}

fn server_has(h: &Harness, m: Message) {
    let mut data = h.server().data.lock().unwrap();
    let room = data.chat.rooms.iter_mut().find(|r| r.token == "abc123").unwrap();
    room.messages.retain(|x| x.id != m.id);
    room.messages.push(m);
}

fn with_worded(ids: std::ops::RangeInclusive<i64>) -> Harness {
    let mut r = room("abc123", 1..=3);
    r.messages.extend(ids.map(worded));
    harness(vec![r])
}

fn kept(h: &Harness, id: i64) -> Option<ChatMessage> {
    let (copy, _) = Copy::open(h.store.clone(), &Identity { base: h.server().base.clone(), user: "ana".into() }).unwrap();
    let rec = copy.room("abc123")?;
    copy.before(&rec, i64::MAX, 10_000).into_iter().find(|m| m.id == id.to_string())
}

fn context_asks(h: &Harness) -> Vec<String> {
    h.routes_matching("/context")
}

#[test]
fn a_message_the_server_worded_too_early_is_read_again_and_replaced() {
    let mut h = with_worded(4..=4);
    h.open("abc123", true);
    h.settle();
    assert!(kept(&h, 4).is_some_and(|m| m.attachments.is_empty()));
    server_has(&h, shared(4));
    h.pass_time(6);
    h.settle();
    assert!(kept(&h, 4).is_some_and(|m| m.attachments.len() == 1), "the copy has the file");
    let told = h.take();
    let changed =
        told.iter().any(|e| matches!(e, Event::Changed { messages, .. } if messages.iter().any(|m| m.id == "4" && m.attachments.len() == 1)));
    assert!(changed, "{told:?}");
}

#[test]
fn a_message_that_stays_worded_is_read_at_most_three_times() {
    let mut h = with_worded(4..=4);
    h.open("abc123", true);
    h.settle();
    h.pass_time(600);
    h.settle();
    assert_eq!(context_asks(&h).len(), 3, "{:?}", context_asks(&h));
    h.pass_time(600);
    h.settle();
    assert_eq!(context_asks(&h).len(), 3);
}

#[test]
fn at_most_twenty_messages_wait_and_the_oldest_go() {
    let mut h = with_worded(4..=28);
    h.open("abc123", true);
    h.settle();
    h.pass_time(6);
    h.settle();
    let asks = context_asks(&h);
    assert_eq!(asks.len(), 20, "{asks:?}");
    assert!(asks.iter().all(|a| !a.contains("/4/") && !a.contains("/8/")), "{asks:?}");
}

#[test]
fn nothing_is_read_again_while_offline() {
    let mut h = with_worded(4..=4);
    h.open("abc123", true);
    h.settle();
    h.w.set_offline(true);
    h.pass_time(300);
    assert!(context_asks(&h).is_empty());
}

#[test]
fn a_copy_with_an_older_version_is_repaired_when_the_room_opens() {
    let mut h = with_worded(4..=4);
    h.open("abc123", true);
    h.settle();
    assert!(kept(&h, 4).is_some_and(|m| m.attachments.is_empty()));
    server_has(&h, shared(4));
    let (store, server, clock) = (h.store.clone(), h.server.clone().unwrap(), h.clock.clone());
    let connect = connecting(&server);
    let base = server.base.clone();
    let mut h2 = harness_with(store, Some(server), connect, clock, &base, "ana");
    h2.take();
    h2.open("abc123", true);
    h2.settle();
    assert!(kept(&h2, 4).is_some_and(|m| m.attachments.len() == 1), "repaired");
    let told = h2.take();
    assert!(
        told.iter().any(|e| matches!(e, Event::Changed { room, messages, .. } if room == "abc123" && messages.iter().any(|m| m.id == "4"))),
        "{told:?}"
    );
    let _ = ACCOUNT;
}
