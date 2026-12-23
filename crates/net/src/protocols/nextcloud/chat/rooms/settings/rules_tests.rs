// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a room, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, RoomRule};

use super::super::super::worker_tests::{ACCOUNT, harness, room};

/// Whatever setting is asked for gets its answer: the window never waits for nothing.
#[test]
fn a_setting_asked_for_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    for (ask, room, rule) in [(1, "abc123", RoomRule::ReadOnly(true)), (2, "../x", RoomRule::Password(Some("s3same!".into())))] {
        h.job(Job::Rule { account: ACCOUNT.into(), room: room.into(), ask, rule });
        let events = h.take();
        assert!(events.iter().any(|e| matches!(e, Event::RuleDone { ask: a, result: Err(_), .. } if *a == ask)), "{events:?}");
    }
}
