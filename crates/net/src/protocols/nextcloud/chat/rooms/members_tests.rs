// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is in a conversation, and what a moderator changes of it, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, TalkPick};

use super::super::worker_tests::{connecting, harness, room, serving};
use crate::fake_nextcloud::ChatRoom;

/// Whatever is asked gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_the_people_of_a_room_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let (account, room) = ("n1".to_string(), "abc123".to_string());
    h.job(Job::Members { account: account.clone(), room: room.clone(), ask: 1 });
    h.job(Job::AddPeople { account: account.clone(), room: room.clone(), ask: 2, people: vec![TalkPick::default()] });
    h.job(Job::RemoveMember { account: account.clone(), room: room.clone(), ask: 3, attendee: -1 });
    h.job(Job::SetModerator { account, room, ask: 4, attendee: i64::MAX, on: true });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::MembersRead { ask: 1, result: Err(_), .. })), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::PeopleAdded { ask: 2, left, .. } if left.len() == 1)), "{events:?}");
    for asked in [3, 4] {
        assert!(events.iter().any(|e| matches!(e, Event::MemberChanged { ask, error: Some(_), .. } if *ask == asked)), "{events:?}");
    }
}

/// The fake numbers a room's people and says their role; only a moderator changes who is there.
#[test]
fn the_fake_numbers_the_people_of_a_room() {
    let members = vec![("users".into(), "ana".into(), "Ana".into()), ("groups".into(), "studio".into(), "Studio".into())];
    let server = serving(vec![ChatRoom { members, attendees: vec![(41, 1)], participant_type: 3, ..room("abc123", 1..=1) }]);
    let asked = |method: &str, path: &str| {
        let path = format!("apps/spreed/api/v4/room/abc123/{path}");
        connecting(&server)().unwrap().ocs(method, &path, &[], std::time::Duration::from_secs(60))
    };
    let body: serde_json::Value = serde_json::from_slice(&asked("GET", "participants").unwrap().body).unwrap();
    let said: Vec<_> = body["ocs"]["data"].as_array().unwrap().iter().map(|p| (p["attendeeId"].as_i64(), p["participantType"].as_i64())).collect();
    assert_eq!(said, [(Some(41), Some(1)), (Some(2), Some(3))]);
    for (method, path) in [("POST", "participants"), ("DELETE", "attendees"), ("POST", "moderators"), ("DELETE", "moderators")] {
        let refused = asked(method, path);
        assert!(matches!(refused, Err(quatrelle_model::NextcloudError::Refused { status: 403, .. })), "{method} {path}: {refused:?}");
    }
}
