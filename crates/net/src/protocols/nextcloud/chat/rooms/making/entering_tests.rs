// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Open conversations and the note to oneself, on the fake server.

use quatrelle_model::pim::talk::{Event, Job};

use super::super::super::worker_tests::{ACCOUNT, harness, room};

/// Whatever is asked of open conversations gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_open_conversations_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let account = ACCOUNT.to_string();
    h.job(Job::Listed { account: account.clone(), ask: 1, term: String::new() });
    h.job(Job::Enter { account: account.clone(), ask: 2, token: "../x".into(), password: Some("s3same!".into()) });
    h.job(Job::Note { account, ask: 3 });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::ListedFound { ask: 1, .. })), "{events:?}");
    assert!((2..=3).all(|ask| events.iter().any(|e| matches!(e, Event::Entered { ask: a, .. } if *a == ask))), "{events:?}");
}
