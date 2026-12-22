// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A conversation made with people, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, NewRoom};

use super::super::worker_tests::{connecting, harness, room, serving};
use crate::fake_nextcloud::{FakeEntry, Membership};

/// Whatever is asked gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_the_directory_and_of_a_new_room_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    h.job(Job::Find { account: "n1".into(), ask: 1, query: "\u{0}".into(), room: Some("../x".into()) });
    h.job(Job::StartRoom { account: "n1".into(), ask: 2, room: NewRoom::default(), local: String::new(), text: String::new() });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::FoundPeople { ask: 1, failed: true, .. })), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::RoomStarted { ask: 2, result: Err(_), .. })), "{events:?}");
}

/// What a server says of making groups and of whom it takes in is read where it says it: among
/// Talk's features, and in its settings.
#[test]
fn a_server_says_whom_a_conversation_can_be_made_with() {
    let server = serving(vec![]);
    let caps = || connecting(&server)().unwrap().capabilities().unwrap();
    let all = caps();
    assert!(all.create_all && all.create_groups && all.invite_groups && all.teams && all.invite_servers);
    {
        let mut data = server.data.lock().unwrap();
        data.chat.features_off = vec!["conversation-creation-all", "invite-groups-and-mails", "circles-support"];
        data.chat.membership = Membership { no_groups: true, no_federation: true };
    }
    let none = caps();
    assert!(!none.create_all && !none.create_groups && !none.invite_groups && !none.teams && !none.invite_servers);
}

/// The fake's directory is asked as Talk's own window asks it: naming the conversation, or `new`.
#[test]
fn the_fake_directory_wants_the_conversation_named() {
    let server = serving(vec![]);
    let bruno = FakeEntry { source: "users".into(), id: "bruno".into(), label: "Bruno Modèle".into(), subline: String::new() };
    server.data.lock().unwrap().directory.entries = vec![bruno];
    let asked = |fields: &[(&str, &str)]| {
        connecting(&server)().unwrap().ocs("GET", "core/autocomplete/get", fields, std::time::Duration::from_secs(60)).map(|a| a.body)
    };
    assert!(asked(&[("search", "br"), ("itemType", "call")]).is_err());
    let found = asked(&[("search", "br"), ("itemType", "call"), ("itemId", "new")]).unwrap();
    assert!(String::from_utf8_lossy(&found).contains("bruno"));
}
