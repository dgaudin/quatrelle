// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Voice messages: sent and listened to on the fake server.

use quatrelle_model::pim::talk::{Event, Job};

use super::super::worker_tests::{connecting, harness, room, serving};
use crate::fake_nextcloud::{ChatRoom, Message};

/// A sound sent or asked for gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_a_sound_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let (account, room) = ("n1".to_string(), "abc123".to_string());
    h.job(Job::Voice { account: account.clone(), room: room.clone(), ask: 1, file: "/nowhere/a.wav".into(), reply_to: None });
    h.job(Job::Listen { account, room, ask: 2, path: "/../a.mp3".into(), size: Some(u64::MAX) });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::VoiceSent { ask: 1, error: Some(_), .. })), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Heard { ask: 2, result: Err(_), .. })), "{events:?}");
}

/// The fake says a voice message and a read-only room as Talk does.
#[test]
fn the_fake_says_a_voice_message_and_a_read_only_room() {
    let spoken = Message { voice: true, ..Message::said(4, "bob", "{file}") };
    let server = serving(vec![ChatRoom { read_only: true, messages: vec![spoken], ..room("abc123", 1..=1) }]);
    let n = connecting(&server)().unwrap();
    assert!(n.talk_rooms(None, false).unwrap().rooms[0].read_only);
    let fields = [("lookIntoFuture", "0"), ("limit", "10")];
    let page = n.ocs("GET", "apps/spreed/api/v1/chat/abc123", &fields, std::time::Duration::from_secs(60)).unwrap();
    assert!(String::from_utf8_lossy(&page.body).contains(r#""messageType":"voice-message""#));
}
