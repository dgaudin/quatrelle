// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the presence of the people of Talk's conversations: the status a one-to-one room
//! carries, the participants of a room, and the worker's reading of the open room's participants.
//! The fake Nextcloud serves them; the hostile answers are written by hand.

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{Event, MAX_PEOPLE, StatusKind, TalkPerson, TalkStatus};
use quatrelle_model::pim::teams::Status;
use serde_json::json;

use super::super::worker_tests::{ACCOUNT, Harness, harness, room, serving};
use super::*;
use crate::fake_nextcloud::{APP_PASSWORD, ChatRoom, LOGIN, Server};

/// A room's settings, the user's rights in it and its avatar.
mod fields;

fn signed_in(server: &Server) -> Nextcloud {
    Nextcloud::on(&server.base).with_app_password(LOGIN, Secret::from(APP_PASSWORD))
}

/// What an OCS answer with this `data` looks like on the wire.
fn wire(data: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": data}}).to_string().into_bytes()
}

fn one_to_one(token: &str, peer: &str) -> ChatRoom {
    ChatRoom { peer: peer.into(), ..ChatRoom::new(token, "Bob", 1) }
}

fn member(kind: &str, id: &str, name: &str) -> (String, String, String) {
    (kind.into(), id.into(), name.into())
}

#[test]
fn a_one_to_one_room_carries_its_status() {
    let server = serving(vec![one_to_one("abc123", "bob"), one_to_one("def456", "cy")]);
    server.set_user_status("bob", "dnd", "📅", "In a meeting", 1_900_000_000);
    let got = signed_in(&server).talk_rooms(None, false).unwrap();
    // The list asks for the statuses.
    let call = &server.calls()[0];
    assert!(call.target.contains("includeStatus=1"), "{}", call.target);
    let status = got.rooms.iter().find(|r| r.token == "abc123").unwrap().status.clone();
    assert_eq!(status, Some(TalkStatus { kind: StatusKind::Dnd, icon: "📅".into(), message: "In a meeting".into(), clear_at: 1_900_000_000 }));
    // The other has none: no dot, never an invented "offline".
    assert_eq!(got.rooms.iter().find(|r| r.token == "def456").unwrap().status, None);
    // What changed since is asked with it too.
    signed_in(&server).talk_rooms(Some(5), true).unwrap();
    assert!(server.calls()[1].target.contains("includeStatus=1"), "{}", server.calls()[1].target);
}

#[test]
fn a_status_on_a_group_room_is_left_out() {
    // A group (type 2) that says a status, a public room (3) and a one-to-one (1) that does.
    let given = json!([
        {"token": "grp123", "type": 2, "name": "Team", "status": "online", "statusMessage": "hi"},
        {"token": "pub123", "type": 3, "name": "Open", "status": "dnd"},
        {"token": "duo123", "type": 1, "name": "Bob", "status": "away", "statusMessage": "brb"},
    ]);
    let rooms = rooms_of(&wire(given)).unwrap();
    let by = |t: &str| rooms.iter().find(|r| r.token == t).unwrap();
    assert_eq!((by("grp123").status.clone(), by("pub123").status.clone()), (None, None));
    assert_eq!(by("duo123").status.as_ref().map(|s| (s.kind, s.message.as_str())), Some((StatusKind::Away, "brb")));
}

#[test]
fn a_guest_has_no_status() {
    let given = json!([
        {"actorType": "guests", "actorId": "g1", "displayName": "Guest", "status": "online", "statusMessage": "hi"},
        {"actorType": "emails", "actorId": "m1", "displayName": "Mail", "status": "dnd"},
        {"actorType": "federated_users", "actorId": "fay@other.example", "displayName": "Fay", "status": "away"},
        {"actorType": "users", "actorId": "bob", "displayName": "Bob", "status": "away", "statusIcon": "☕", "statusMessage": "Coffee"},
    ]);
    let people = people_of(&wire(given)).unwrap();
    assert_eq!(people.len(), 4);
    for p in &people[..3] {
        assert_eq!(p.status, None, "{p:?}");
    }
    assert!(matches!(people[0].who, Sender::Guest { .. }));
    assert!(matches!(people[2].who, Sender::Federated { .. }));
    assert_eq!(people[3].status.as_ref().map(|s| (s.kind, s.icon.as_str())), Some((StatusKind::Away, "☕")));
    // Through the server too: a guest is listed, whatever status the id has among the users.
    let server = serving(vec![ChatRoom {
        members: vec![member("guests", "g1", "Guest"), member("users", "bob", "Bob")],
        ..ChatRoom::new("abc123", "Team", 2)
    }]);
    server.set_user_status("g1", "online", "", "", 0);
    server.set_user_status("bob", "dnd", "", "", 0);
    let (people, count) = signed_in(&server).talk_people("abc123").unwrap();
    assert_eq!((people.len(), count), (2, 2));
    assert_eq!(people[0].status, None);
    assert_eq!(people[1].status.as_ref().map(|s| s.kind), Some(StatusKind::Dnd));
    let call = server.calls().into_iter().find(|c| c.target.contains("/participants")).unwrap();
    assert!(call.target.contains("includeStatus=1") && call.method == "GET", "{call:?}");
    // Who isn't a user, or has no id, isn't listed at all.
    let given = json!([{"actorType": "weird", "actorId": "x"}, {"actorType": "users", "actorId": ""}, {"actorType": "deleted_users", "actorId": "d"}, 7, null]);
    assert!(people_of(&wire(given)).unwrap().is_empty());
}

#[test]
fn hostile_statuses_are_bounded() {
    let long = format!("\u{202E}{}\u{200B}\n\tend", "é".repeat(10_000));
    let icon = "🎉".repeat(40);
    let room = |extra: Value| {
        let mut v = json!({"token": "duo123", "type": 1, "name": "Bob", "status": "dnd", "statusMessage": long, "statusIcon": icon});
        for (k, e) in extra.as_object().unwrap() {
            v[k] = e.clone();
        }
        rooms_of(&wire(json!([v]))).unwrap().remove(0)
    };
    for clear in [json!(-5), json!(1e30), json!(i64::MAX), json!("soon"), json!(null), json!(1_900_000_000)] {
        let status = room(json!({"statusClearAt": clear})).status.unwrap();
        assert!(status.message.chars().count() <= 100, "{}", status.message.chars().count());
        assert!(!status.message.contains(['\u{202E}', '\u{200B}', '\n', '\t']), "{:?}", status.message);
        assert!(status.message.starts_with('é'));
        assert!(status.icon.chars().count() <= 8 && !status.icon.is_empty(), "{:?}", status.icon);
        assert!((0..=253_402_300_799).contains(&status.clear_at), "{}", status.clear_at);
    }
    assert_eq!(room(json!({"statusClearAt": -5})).status.unwrap().clear_at, 0);
    assert_eq!(room(json!({"statusClearAt": 1_900_000_000})).status.unwrap().clear_at, 1_900_000_000);
    // A control character or a direction mark in the icon doesn't survive either.
    let marked = room(json!({"statusIcon": "\u{202E}\u{7}☕\n"})).status.unwrap();
    assert_eq!(marked.icon, "☕");
    // A word nobody knows draws no dot; "offline" is never made up for it.
    for word in [json!("weird"), json!(""), json!(null), json!(5), json!("\u{202E}online")] {
        assert_eq!(room(json!({"status": word})).status, None);
    }
    // No status at all, none.
    let none = rooms_of(&wire(json!([{"token": "duo123", "type": 1, "name": "Bob"}]))).unwrap().remove(0);
    assert_eq!(none.status, None);
    // The same limits for a participant, whose name is one line too.
    let given =
        json!([{"actorType": "users", "actorId": "bob", "displayName": "B\u{202E}o\nb", "status": "dnd", "statusMessage": long, "statusIcon": icon}]);
    let people = people_of(&wire(given)).unwrap();
    let status = people[0].status.as_ref().unwrap();
    assert!(status.message.chars().count() <= 100 && status.icon.chars().count() <= 8);
    assert!(matches!(&people[0].who, Sender::User { name, .. } if !name.contains(['\u{202E}', '\n'])), "{:?}", people[0]);
}

#[test]
fn participants_are_capped_before_they_are_read() {
    let user = |i: usize| json!({"actorType": "users", "actorId": format!("u{i}"), "displayName": format!("User {i}"), "status": "online"});
    let many: Vec<Value> = (0..5_000).map(user).collect();
    assert_eq!(people_of(&wire(json!(many))).unwrap().len(), MAX_PEOPLE);
    // Only so many entries are even looked at: junk first leaves the good ones past the limit unread.
    let mut junk: Vec<Value> = (0..MAX_PEOPLE * 4).map(|_| json!({"actorType": "weird"})).collect();
    junk.extend((0..MAX_PEOPLE).map(user));
    assert!(people_of(&wire(json!(junk))).unwrap().is_empty());
    // Not a list, not an answer.
    assert!(people_of(&wire(json!({"a": 1}))).unwrap().is_empty());
    assert!(people_of(b"nonsense").is_err());
}

#[test]
fn people_of_a_room_that_cant_be_listed_is_none_and_a_bad_token_asks_nothing() {
    let server = serving(vec![ChatRoom::new("abc123", "Team", 2)]);
    let n = signed_in(&server);
    for status in [403, 404] {
        server.data.lock().unwrap().next.push_back((status, "{}".into()));
        assert_eq!(n.talk_people("abc123").unwrap(), (Vec::<TalkPerson>::new(), 0), "{status}");
    }
    server.data.lock().unwrap().next.push_back((500, "{}".into()));
    assert!(n.talk_people("abc123").is_err());
    let before = server.calls().len();
    for bad in ["../x", "", "a/b", "abc?x=1"] {
        assert!(n.talk_people(bad).is_err(), "{bad}");
    }
    assert_eq!(server.calls().len(), before, "a token out of Talk's pattern is never put in a path");
}

fn team(token: &str) -> ChatRoom {
    ChatRoom { members: vec![member("users", "ana", "Ana"), member("users", "bob", "Bob"), member("guests", "g1", "Guest")], ..room(token, 1..=3) }
}

fn told(events: &[Event]) -> Vec<Vec<TalkPerson>> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::People { account, people, .. } if account == ACCOUNT => Some(people.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_open_room_participants_are_read_once_a_minute() {
    let mut h = harness(vec![team("abc123")]);
    h.server().set_user_status("bob", "away", "☕", "Coffee", 0);
    h.settle();
    // Nothing is read while no room is open.
    assert!(h.routes_matching("/participants").is_empty());
    h.open("abc123", true);
    h.settle();
    assert_eq!(h.routes_matching("/participants").len(), 1);
    let first = told(&h.take());
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].len(), 3);
    assert_eq!(first[0][1].status.as_ref().map(|s| (s.kind, s.message.as_str())), Some((StatusKind::Away, "Coffee")));
    assert_eq!(first[0][2].status, None);
    // Not at 30 seconds…
    h.advance(30);
    h.settle();
    assert_eq!(h.routes_matching("/participants").len(), 1);
    // …but at 61.
    h.advance(31);
    h.settle();
    assert_eq!(h.routes_matching("/participants").len(), 2);
    // Each reading asks for the statuses, and reads nothing else of the room.
    for call in h.server().calls().into_iter().filter(|c| c.target.contains("/participants")) {
        assert!(call.target.contains("includeStatus=1") && call.method == "GET", "{call:?}");
    }
}

/// How many participants there are is their list's to say (a room listed doesn't). Past the most
/// kept, the list is read once when the room opens, not each minute for its dots.
#[test]
fn a_big_room_is_read_once_when_it_opens() {
    let mut big = team("abc123");
    big.members.extend((0..147).map(|i| member("users", &format!("u{i}"), &format!("User {i}"))));
    // A group and a team are in the list beside their members: nobody more.
    big.members.extend([member("groups", "staff", "Staff"), member("circles", "c1", "Crew")]);
    let mut h = harness(vec![big, team("def456")]);
    h.server().set_user_status("bob", "away", "☕", "Coffee", 0);
    let minutes = |h: &mut Harness| {
        for _ in 0..3 {
            h.advance(61);
            h.settle();
        }
    };
    let reads = |h: &Harness, token: &str| h.routes_matching(&format!("/room/{token}/participants")).len();
    let said = |h: &Harness| -> Vec<(usize, u32, bool)> {
        h.take()
            .into_iter()
            .filter_map(|e| match e {
                Event::People { people, count, .. } => Some((people.len(), count, people.iter().any(|p| p.status.is_some()))),
                _ => None,
            })
            .collect()
    };
    h.open("abc123", true);
    h.settle();
    minutes(&mut h);
    assert_eq!(reads(&h, "abc123"), 1);
    assert_eq!(said(&h), [(MAX_PEOPLE, 150, false)], "no dot that would grow old");
    // A room of the size the cap allows is read each minute, its dots with it.
    h.open("def456", true);
    h.settle();
    minutes(&mut h);
    assert_eq!((reads(&h, "def456"), said(&h)), (4, vec![(3, 3, true)]));
    // Opened again, once more.
    h.open("abc123", true);
    h.settle();
    minutes(&mut h);
    assert_eq!((reads(&h, "abc123"), said(&h)), (2, vec![(MAX_PEOPLE, 150, false)]));
}

/// A list too long to be read at all is a big room's too.
#[test]
fn a_list_of_participants_too_large_is_not_asked_for_each_minute() {
    let mut big = team("abc123");
    big.members.extend((0..100).map(|i| member("users", &format!("u{i}"), &"n".repeat(3_000))));
    let mut h = harness(vec![big]);
    h.open("abc123", true);
    h.settle();
    for _ in 0..3 {
        h.advance(61);
        h.settle();
    }
    assert_eq!(h.routes_matching("/participants").len(), 1);
    assert!(!h.take().iter().any(|e| matches!(e, Event::People { .. } | Event::Status { status: Status::Failed { .. }, .. })));
}

#[test]
fn the_same_participants_are_told_once() {
    let mut h = harness(vec![team("abc123")]);
    h.open("abc123", true);
    h.settle();
    h.advance(61);
    h.settle();
    h.advance(61);
    h.settle();
    assert_eq!(h.routes_matching("/participants").len(), 3);
    assert_eq!(told(&h.take()).len(), 1);
    // A change is told, and then again once.
    h.server().data.lock().unwrap().chat.rooms[0].members.push(member("users", "cy", "Cy"));
    h.advance(61);
    h.settle();
    h.advance(61);
    h.settle();
    let after = told(&h.take());
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].len(), 4);
    // A status that changed is a change too.
    h.server().set_user_status("bob", "dnd", "", "", 0);
    h.advance(61);
    h.settle();
    assert_eq!(told(&h.take()).len(), 1);
    // Going back to a room says its people again.
    h.open("abc123", true);
    h.job(quatrelle_model::pim::talk::Job::Open { account: ACCOUNT.into(), room: None, focused: true });
    h.take();
    h.open("abc123", true);
    h.settle();
    assert_eq!(told(&h.take()).len(), 1);
}

#[test]
fn leaving_a_room_stops_reading_its_participants() {
    let mut h = harness(vec![team("abc123")]);
    h.open("abc123", true);
    h.settle();
    assert_eq!(h.routes_matching("/participants").len(), 1);
    h.job(quatrelle_model::pim::talk::Job::Open { account: ACCOUNT.into(), room: None, focused: true });
    for _ in 0..3 {
        h.advance(61);
        h.settle();
    }
    assert_eq!(h.routes_matching("/participants").len(), 1);
}

#[test]
fn a_room_that_is_gone_or_refuses_is_not_a_failure() {
    let mut h = harness(vec![team("abc123")]);
    h.open("abc123", true);
    h.settle();
    h.take();
    // The participants can't be listed (403): an empty list, said once, and the room stays.
    h.server().data.lock().unwrap().chat.rooms[0].people_refused = 403;
    h.advance(61);
    h.settle();
    let events = h.take();
    assert_eq!(told(&events), vec![Vec::<TalkPerson>::new()], "{events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. } | Event::Status { .. })), "{events:?}");
}

/// A body of `n` participants of about `each` bytes.
fn participants_of_size(n: usize, each: usize) -> String {
    let one = |i: usize| {
        json!({"actorType": "users", "actorId": format!("user{i}"), "displayName": format!("User {i}"), "status": "away", "statusMessage": "m",
            "sessionIds": ["x".repeat(each)]})
    };
    wire_of(json!((0..n).map(one).collect::<Vec<_>>()))
}

fn wire_of(data: Value) -> String {
    String::from_utf8(wire(data)).unwrap_or_default()
}

#[test]
fn the_participants_are_read_for_at_most_a_small_answer() {
    // 100 participants of a real server (about 1.5 kB each) are an answer of 150 kB: read.
    let server = serving(vec![team("abc123")]);
    server.data.lock().unwrap().next.push_back((200, participants_of_size(100, 1_400)));
    let (people, count) = signed_in(&server).talk_people("abc123").unwrap();
    assert_eq!((people.len(), count), (MAX_PEOPLE, 100));
    // An answer of 300 kB is refused as too large, not read into memory and cut.
    let server = serving(vec![team("abc123")]);
    server.data.lock().unwrap().next.push_back((200, participants_of_size(3, 100_000)));
    assert!(signed_in(&server).talk_people("abc123").is_err());
}

/// A seed of a fuzz target (`fuzz/seeds/talk_rooms`).
fn seed(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/talk_rooms").join(name)).unwrap()
}

#[test]
fn the_fuzz_seeds_hold_what_they_were_written_for() {
    // A room of two with a status, the participants (a user with one, a guest and a user of another
    // server without), the own status and the ready-made messages: each reader gets its valid start.
    let rooms = rooms_of(&seed("one_status_room")).unwrap();
    assert_eq!(rooms[0].status.as_ref().map(|s| (s.kind, s.message.as_str())), Some((StatusKind::Dnd, "In a meeting")));
    let people = people_of(&seed("participants")).unwrap();
    assert_eq!(people.iter().map(|p| p.status.is_some()).collect::<Vec<_>>(), [true, false, false]);
    let own = own_of(&seed("own_status")).unwrap().expect("a status");
    assert!(own.user_defined && own.status.kind == StatusKind::Dnd);
    let ready = predefined_of(&seed("predefined")).unwrap();
    assert_eq!(ready.len(), 5);
    assert_eq!(ready[1].clear, quatrelle_model::pim::talk::ClearAfter::Minutes(30));
}
