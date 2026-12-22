// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Voice messages: sent and listened to on the fake server.

use quatrelle_model::pim::talk::{Event, Job};

use super::super::worker_tests::{harness, room};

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
