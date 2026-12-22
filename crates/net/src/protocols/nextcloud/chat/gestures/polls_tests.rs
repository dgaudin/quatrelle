// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Polls: read, made, voted in and ended on the fake server.

use quatrelle_model::pim::talk::{Event, Job, NewPoll};

use super::super::worker_tests::{connecting, harness, room, serving};
use crate::fake_nextcloud::{FakePoll, Polls};

/// Whatever is asked of a poll gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_a_poll_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let (account, room) = ("n1".to_string(), "abc123".to_string());
    for job in [
        Job::MakePoll { account: account.clone(), room: room.clone(), ask: 1, poll: NewPoll::default() },
        Job::Vote { account: account.clone(), room: room.clone(), ask: 2, poll: -7, options: vec![u32::MAX] },
        Job::ClosePoll { account, room, ask: 3, poll: 0 },
    ] {
        h.job(job);
    }
    let asks: Vec<u64> =
        h.take().iter().filter_map(|e| if let Event::PollDone { ask, error: Some(_), .. } = e { Some(*ask) } else { None }).collect();
    assert_eq!(asks, [1, 2, 3]);
}

/// A server says whether it has polls; one without them has none of their routes.
#[test]
fn a_server_says_whether_it_has_polls() {
    let server = serving(vec![room("abc123", 1..=3)]);
    let asked = |server: &std::sync::Arc<crate::fake_nextcloud::Server>, id: i64| {
        let path = format!("apps/spreed/api/v1/poll/abc123/{id}");
        connecting(server)().unwrap().ocs("GET", &path, &[], std::time::Duration::from_secs(60)).map(|a| a.status)
    };
    server.data.lock().unwrap().chat.polls = Polls { all: vec![("abc123".into(), FakePoll { id: 7, ..FakePoll::default() })] };
    let caps = connecting(&server)().unwrap().capabilities().unwrap();
    assert!(caps.polls && caps.voice);
    assert!(matches!(asked(&server, 8), Err(quatrelle_model::NextcloudError::Refused { status: 404, .. })), "a poll there isn't");
    server.data.lock().unwrap().chat.features_off = vec!["talk-polls", "voice-message-sharing"];
    let caps = connecting(&server)().unwrap().capabilities().unwrap();
    assert!(!caps.polls && !caps.voice);
    assert!(matches!(asked(&server, 7), Err(quatrelle_model::NextcloudError::Refused { status: 404, .. })));
}
