// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages sent later, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, NewLater};

use super::super::worker_tests::{ACCOUNT, harness, room};

/// Whatever is asked of a scheduled message gets its answer, then the list's: the window never waits
/// for nothing.
#[test]
fn what_is_asked_of_scheduled_messages_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let (account, room) = (ACCOUNT.to_string(), "abc123".to_string());
    let later = NewLater { text: "Hello".into(), at: 1_900_000_000, ..NewLater::default() };
    h.job(Job::Laters { account: account.clone(), room: room.clone(), ask: 1 });
    h.job(Job::MakeLater { account: account.clone(), room: room.clone(), ask: 2, later: later.clone() });
    h.job(Job::ChangeLater { account: account.clone(), room: room.clone(), ask: 3, id: "../7".into(), later });
    h.job(Job::DropLater { account, room, ask: 4, id: String::new() });
    let events = h.take();
    let read = |ask: u64| events.iter().position(|e| matches!(e, Event::LatersRead { ask: a, .. } if *a == ask));
    let done = |ask: u64| events.iter().position(|e| matches!(e, Event::LaterDone { ask: a, error: Some(_), .. } if *a == ask));
    assert!(read(1).is_some() && done(1).is_none());
    assert!((2..=4).all(|ask| done(ask).is_some_and(|d| read(ask).is_some_and(|r| d < r))), "{events:?}");
}
