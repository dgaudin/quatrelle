// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is in a conversation, and what a moderator changes of it, on the fake server.

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, Job, Left, MEMBERS_HIDDEN, MEMBERS_MAX, MemberError, Place, TalkMember, TalkPick, TalkRole, TalkSource};
use serde_json::{Value, json};

use super::super::worker_tests::{ACCOUNT, Harness, connecting, room, serving};
use super::making_tests::{pick, posts, ready, turns_until};
use super::members_of;
use crate::fake_nextcloud::ChatRoom;

type Read = Result<(Vec<TalkMember>, bool), String>;

/// A group's room the user (`ana`, number 1) moderates as `role`, with Bruno (2) an owner, Carl (3)
/// and the guest Eve (4).
fn staffed(role: u8) -> ChatRoom {
    let who = |kind: &str, id: &str, name: &str| (kind.to_string(), id.to_string(), name.to_string());
    ChatRoom {
        members: vec![who("users", "ana", "Ana"), who("users", "bruno", "Bruno"), who("users", "carl", "Carl"), who("guests", "g1", "")],
        attendees: vec![(1, role), (2, 1), (3, 3), (4, 4)],
        participant_type: role,
        ..room("abc123", 1..=1)
    }
}

fn add(h: &mut Harness, ask: u64, people: Vec<TalkPick>) {
    h.job(Job::AddPeople { account: ACCOUNT.into(), room: "abc123".into(), ask, people });
}

/// How an addition went, and the list that follows it.
fn added(h: &mut Harness, ask: u64) -> (Vec<(String, Left)>, bool, Read) {
    let told = turns_until(h, |e| matches!(e, Event::MembersRead { ask: of, .. } if *of == ask));
    let mut went = None;
    for e in told {
        match e {
            Event::PeopleAdded { ask: of, left, opened, room, .. } if of == ask => {
                assert!(went.is_none() && room == "abc123");
                went = Some((left.into_iter().map(|(p, why)| (p.id, why)).collect(), opened));
            }
            Event::MembersRead { ask: of, result, .. } if of == ask => {
                let (left, opened) = went.expect("told before the list");
                return (left, opened, result);
            }
            _ => {}
        }
    }
    panic!("no list")
}

/// How a change of participant `attendee` went, and the list that follows it.
fn change(h: &mut Harness, what: &str, attendee: i64) -> (Option<MemberError>, Read) {
    let (account, room, ask) = (ACCOUNT.to_string(), "abc123".to_string(), 9);
    h.job(match what {
        "remove" => Job::RemoveMember { account, room, ask, attendee },
        what => Job::SetModerator { account, room, ask, attendee, on: what == "on" },
    });
    match h.take().as_slice() {
        [.., Event::MemberChanged { ask: 9, error, .. }, Event::MembersRead { ask: 9, result, .. }] => (*error, result.clone()),
        told => panic!("a change, then the list: {told:?}"),
    }
}

fn members(h: &mut Harness) -> Read {
    h.job(Job::Members { account: ACCOUNT.into(), room: format!("abc123@{ACCOUNT}"), ask: 1 });
    let told = h.take().into_iter().find_map(|e| match e {
        Event::MembersRead { room, result, .. } => Some((room, result)),
        _ => None,
    });
    let (room, result) = told.expect("an answer");
    assert_eq!(room, "abc123");
    result
}

fn ids(read: &Read) -> Vec<&str> {
    read.as_ref().unwrap().0.iter().map(|m| m.id.as_str()).collect()
}

fn role_of(read: &Read, id: &str) -> Option<TalkRole> {
    read.as_ref().unwrap().0.iter().find(|m| m.id == id).and_then(|m| m.role)
}

fn wire(data: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {}, "data": data}}).to_string().into_bytes()
}

/// Whatever is asked gets its answer: the window never waits for nothing.
#[test]
fn what_is_asked_of_the_people_of_a_room_is_always_answered() {
    let mut h = ready(vec![staffed(2)]);
    let before = h.calls();
    let (account, nowhere) = (ACCOUNT.to_string(), "../x".to_string());
    h.job(Job::Members { account: account.clone(), room: nowhere.clone(), ask: 1 });
    h.job(Job::AddPeople { account: account.clone(), room: nowhere.clone(), ask: 2, people: vec![pick(TalkSource::User, "carl")] });
    h.job(Job::RemoveMember { account: account.clone(), room: nowhere.clone(), ask: 3, attendee: 3 });
    h.job(Job::SetModerator { account, room: nowhere, ask: 4, attendee: 3, on: true });
    let events = h.take();
    assert!(events.iter().any(|e| matches!(e, Event::MembersRead { ask: 1, result: Err(_), .. })), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::PeopleAdded { ask: 2, left, .. } if left.len() == 1)), "{events:?}");
    for asked in [3, 4] {
        let gone = Some(MemberError::Gone);
        assert!(events.iter().any(|e| matches!(e, Event::MemberChanged { ask, error, .. } if *ask == asked && *error == gone)), "{events:?}");
    }
    assert_eq!(h.calls(), before, "nothing asked");
    // Without the network too.
    h.w.set_offline(true);
    assert_eq!(members(&mut h), Err("Nextcloud can't be reached right now".into()));
    add(&mut h, 5, vec![pick(TalkSource::User, "dora")]);
    assert_eq!(added(&mut h, 5).0, [("dora".to_string(), Left::Offline)], "nothing went");
    assert_eq!(change(&mut h, "remove", 3).0, Some(MemberError::Offline));
    assert_eq!(h.calls(), before);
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
    let body: Value = serde_json::from_slice(&asked("GET", "participants").unwrap().body).unwrap();
    let said: Vec<_> = body["ocs"]["data"].as_array().unwrap().iter().map(|p| (p["attendeeId"].as_i64(), p["participantType"].as_i64())).collect();
    assert_eq!(said, [(Some(41), Some(1)), (Some(2), Some(3))]);
    for (method, path) in [("POST", "participants"), ("DELETE", "attendees"), ("POST", "moderators"), ("DELETE", "moderators")] {
        let refused = asked(method, path);
        assert!(matches!(refused, Err(NextcloudError::Refused { status: 403, .. })), "{method} {path}: {refused:?}");
    }
}

/// The list is a stranger's: nobody without a number to act on them by, or without an id; a role not
/// known is none (so nothing can be done to them); a name on one line that turns nothing over.
#[test]
fn the_people_of_a_room_are_read_within_their_bounds() {
    let one = |n: Value, kind: &str, id: &str, name: &str, role: Value| json!({"attendeeId": n, "actorType": kind, "actorId": id, "displayName": name, "participantType": role});
    let body = wire(json!([
        one(json!(-3), "users", "minus", "Minus", json!(3)),
        one(json!(0), "users", "zero", "Zero", json!(3)),
        one(json!(1.5), "users", "half", "Half", json!(3)),
        one(json!("7"), "users", "text", "Text", json!(3)),
        one(json!(u64::MAX), "users", "far", "", json!(99)),
        one(json!(8), "users", "", "No id", json!(3)),
        one(json!(9), "users", "ANA", "\u{202E}anA\n", json!(2)),
        one(json!(9), "users", "twice", "Twice", json!(1)),
        one(json!(10), "guests", "ana", "", json!(4)),
        one(json!(11), "circles", "crew", "Crew", json!(3)),
        one(json!(12), "bots", "b", "Bot", json!("1")),
        one(json!(13), "users", &"y".repeat(4_000), &"é".repeat(4_000), json!(1)),
        null,
        [],
    ]));
    let (people, more) = members_of(&body, "ana").unwrap();
    assert!(!more);
    let said: Vec<_> = people.iter().map(|p| (p.attendee, p.source, p.role, p.me)).collect();
    assert_eq!(
        said,
        [
            (13, TalkSource::User, Some(TalkRole::Owner), false),
            (9, TalkSource::User, Some(TalkRole::Moderator), true),
            (10, TalkSource::Guest, Some(TalkRole::Guest), false),
            (12, TalkSource::Other, None, false),
            (i64::MAX, TalkSource::User, None, false),
            (11, TalkSource::Team, Some(TalkRole::User), false),
        ]
    );
    assert_eq!((people[1].name.as_str(), people[2].name.as_str(), people[4].name.as_str()), ("anA", "", "far"));
    assert_eq!((people[0].id.chars().count(), people[0].name.chars().count()), (255, 255));
    // Too many: the first of them, and that there are more.
    let many = |n: i64| wire(json!((1..=n).map(|i| one(json!(i), "users", &format!("u{i}"), "Someone", json!(3))).collect::<Vec<_>>()));
    let max = i64::try_from(MEMBERS_MAX).unwrap();
    let count = |n: i64| members_of(&many(n), "ana").map(|(p, more)| (p.len(), more)).unwrap();
    assert_eq!((count(max), count(max + 1), count(4 * max)), ((MEMBERS_MAX, false), (MEMBERS_MAX, true), (MEMBERS_MAX, true)));
    assert!(members_of(&wire(json!({"a": 1})), "ana").is_err() && members_of(b"", "ana").is_err());
}

#[test]
fn the_people_are_listed_or_it_is_said_why_not() {
    let mut h = ready(vec![staffed(2)]);
    assert_eq!(ids(&members(&mut h)), ["bruno", "ana", "g1", "carl"]);
    let asked = h.server().calls().pop().unwrap();
    assert!(asked.method == "GET" && !asked.target.contains("includeStatus"), "{asked:?}");
    // One person of 5 MiB: nobody can be read of it, and the messages go on.
    let person = json!({"attendeeId": 1, "actorType": "users", "actorId": "x", "displayName": "x".repeat(5 << 20)});
    h.server().data.lock().unwrap().next.push_back((200, String::from_utf8(wire(json!([person]))).unwrap()));
    assert!(members(&mut h).is_err());
    assert!(members(&mut h).is_ok());
    // Kept for the moderators; gone; and never the server's own words.
    h.server().data.lock().unwrap().chat.rooms[0].people_refused = 403;
    assert_eq!(members(&mut h), Err(MEMBERS_HIDDEN.into()));
    h.server().data.lock().unwrap().chat.rooms[0].people_refused = 404;
    assert_eq!(members(&mut h), Err(NextcloudError::Gone.to_string()));
    let words = json!({"ocs": {"meta": {"message": "call this number"}, "data": {}}});
    h.server().data.lock().unwrap().next.push_back((400, words.to_string()));
    assert_eq!(members(&mut h), Err("Nextcloud answered 400: 400".into()));
}

/// Each refusal of the server has its cause; what isn't known is told by its status.
#[test]
fn why_someone_was_not_added_is_told() {
    let mut h = ready(vec![staffed(2)]);
    let causes = [
        (400, "ban", Left::Banned),
        (400, "classified", Left::Guests),
        (400, "cloud-id", Left::OtherServers),
        (400, "federation", Left::OtherServers),
        (400, "outgoing", Left::OtherServers),
        (400, "reach-remote", Left::OtherServers),
        (400, "trusted-servers", Left::OtherServers),
        (400, "moderator", Left::NotModerator),
        (403, "", Left::NotModerator),
        (400, "new-participant", Left::NotFound),
        (404, "", Left::NotFound),
        (400, "room-type", Left::Refused { status: 400 }),
        (500, "sip", Left::Refused { status: 500 }),
        (504, "", Left::NoAnswer),
    ];
    let people: Vec<TalkPick> = (0..causes.len()).map(|i| pick(TalkSource::User, &format!("u{i}"))).collect();
    h.server().data.lock().unwrap().chat.membership.refused = causes.iter().enumerate().map(|(i, c)| (format!("u{i}"), c.0, c.1)).collect();
    add(&mut h, 1, people);
    let (left, opened, read) = added(&mut h, 1);
    assert_eq!(left, causes.iter().enumerate().map(|(i, c)| (format!("u{i}"), c.2)).collect::<Vec<_>>());
    assert!(!opened && ids(&read).len() == 4);
}

#[test]
fn people_are_added_then_the_list_is_told() {
    let mut h = ready(vec![staffed(2)]);
    h.server().data.lock().unwrap().chat.membership.groups =
        vec![("studio".into(), vec![("dora".into(), "Dora".into()), ("carl".into(), "Carl".into())])];
    add(&mut h, 1, vec![pick(TalkSource::Group, "studio"), pick(TalkSource::Federated, "eve@cloud.example.org")]);
    let (left, opened, read) = added(&mut h, 1);
    assert_eq!((left.len(), opened), (0, false));
    assert_eq!(ids(&read), ["bruno", "ana", "g1", "carl", "dora", "eve@cloud.example.org", "studio"]);
    // An address: the conversation is now one that guests can join, and its row says so at once.
    add(&mut h, 2, vec![pick(TalkSource::Email, "guest@example.org")]);
    assert!(added(&mut h, 2).1);
    h.w.work();
    let kinds: Vec<_> =
        h.take().into_iter().filter_map(|e| if let Event::Rooms { rooms, .. } = e { Some(rooms) } else { None }).flatten().map(|r| r.kind).collect();
    assert!(kinds.is_empty() || kinds == [quatrelle_model::pim::teams::ChatKind::Public], "{kinds:?}");
    // The group leaves with those who are there only through it.
    let (error, read) = change(&mut h, "remove", 5);
    assert_eq!(error, None);
    assert!(!ids(&read).contains(&"dora") && !ids(&read).contains(&"studio"), "{read:?}");
    // Nobody the user can't ask for: themself, someone twice, too many; nothing is asked.
    let before = h.calls();
    let many = (0..21).map(|i| pick(TalkSource::User, &format!("u{i}"))).collect();
    for people in
        [vec![pick(TalkSource::User, "ANA")], vec![pick(TalkSource::User, "x"), pick(TalkSource::User, "x")], many, vec![TalkPick::default()]]
    {
        let asked = people.len();
        h.job(Job::AddPeople { account: ACCOUNT.into(), room: "abc123".into(), ask: 3, people });
        let told = h.take();
        let all = |left: &[(TalkPick, Left)]| left.len() == asked && left.iter().all(|l| l.1 == Left::Refused { status: 0 });
        assert!(matches!(&told[0], Event::PeopleAdded { left, .. } if all(left)), "{told:?}");
    }
    assert_eq!((posts(&h, "v4/room/abc123/participants"), h.calls() - before), (3, 4), "the list alone, each time");
}

/// Twenty people are added a turn at a time: a message sent meanwhile goes before the last of them,
/// and others aren't added at once.
#[test]
fn a_message_goes_between_two_additions() {
    let mut h = ready(vec![staffed(2)]);
    let people: Vec<TalkPick> = (0..20).map(|i| pick(TalkSource::User, &format!("u{i}"))).collect();
    add(&mut h, 1, people);
    for _ in 0..3 {
        h.w.work();
    }
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "l1".into(), text: "Meanwhile".into(), place: Place::default() });
    add(&mut h, 2, vec![pick(TalkSource::User, "dora")]);
    h.w.work();
    let writes = h.server().data.lock().unwrap().chat.writes();
    let at = writes.iter().position(|(_, p)| p == "v1/chat/abc123");
    assert_eq!((at, writes.len()), (Some(3), 5), "{writes:?}");
    assert!(h.take().iter().any(|e| matches!(e, Event::PeopleAdded { ask: 2, left, .. } if left[0].1 == Left::Refused { status: 0 })));
    assert_eq!(added(&mut h, 1).0.len(), 20);
    assert_eq!(posts(&h, "v4/room/abc123/participants"), 20);
}

/// An addition whose answer was lost isn't made again: they may be there, and the list says.
#[test]
fn someone_whose_addition_was_lost_is_not_added_twice() {
    let mut h = ready(vec![staffed(2)]);
    h.server().data.lock().unwrap().chat.membership.lose_next_change = true;
    add(&mut h, 1, vec![pick(TalkSource::User, "dora"), pick(TalkSource::Group, "studio")]);
    let (left, _, read) = added(&mut h, 1);
    assert_eq!(left, [("dora".to_string(), Left::NoAnswer), ("studio".to_string(), Left::Offline)], "the second was never asked for");
    assert!(read.is_err(), "the server is waited on");
    h.pass_time(301);
    h.settle();
    assert_eq!(posts(&h, "v4/room/abc123/participants"), 1);
    h.take();
    assert!(ids(&members(&mut h)).contains(&"dora"));
}

/// A server that asks to wait added nobody: the same one is asked again after it, a few times.
#[test]
fn a_server_that_asks_to_wait_gets_the_same_one_again() {
    let mut h = ready(vec![staffed(2)]);
    h.server().data.lock().unwrap().chat.busy = 1;
    add(&mut h, 1, vec![pick(TalkSource::User, "dora")]);
    h.w.work();
    h.w.work();
    assert!(!h.take().iter().any(|e| matches!(e, Event::PeopleAdded { .. })), "it waits");
    h.advance(31);
    let (left, _, read) = added(&mut h, 1);
    assert!(left.is_empty() && ids(&read).contains(&"dora"), "{left:?}");
    // One that always does for someone is given up: the window has its answer.
    h.server().data.lock().unwrap().chat.membership.refused = vec![("x".into(), 429, "")];
    add(&mut h, 2, vec![pick(TalkSource::User, "x"), pick(TalkSource::User, "carl")]);
    let left = waited(&mut h, 2);
    assert_eq!(left, [Left::Refused { status: 429 }; 2]);
    assert_eq!(posts(&h, "v4/room/abc123/participants"), 1 + 4);
}

/// Why those of addition `ask` weren't added, a minute going by between two turns.
fn waited(h: &mut Harness, ask: u64) -> Vec<Left> {
    for _ in 0..30 {
        h.w.work();
        for e in h.take() {
            if let Event::PeopleAdded { ask: of, left, .. } = e {
                assert_eq!(of, ask);
                return left.into_iter().map(|(_, why)| why).collect();
            }
        }
        h.advance(60);
    }
    panic!("half an hour without an answer")
}

/// While nothing goes through, people don't wait for ever, and aren't added once it does: working
/// offline, or a server that keeps every request waiting.
#[test]
fn nobody_is_added_long_after_it_was_asked() {
    for offline in [true, false] {
        let mut h = ready(vec![staffed(2)]);
        add(&mut h, 1, vec![pick(TalkSource::User, "dora"), pick(TalkSource::Group, "studio")]);
        if offline {
            h.w.set_offline(true);
        } else {
            h.server().data.lock().unwrap().chat.busy = usize::MAX;
        }
        let why = if offline { Left::Offline } else { Left::Refused { status: 429 } };
        assert_eq!(waited(&mut h, 1), [why; 2], "nobody was asked for, or the server said to wait");
        h.server().data.lock().unwrap().chat.busy = 0;
        h.w.set_offline(false);
        h.pass_time(600);
        h.settle();
        assert!(!ids(&members(&mut h)).contains(&"dora"), "offline: {offline}");
    }
}

/// A server that asks to wait longer than people wait here said no: it is told as a refusal, not as
/// an answer that never came, and nobody is asked for again.
#[test]
fn a_wait_longer_than_ours_is_a_refusal() {
    let mut h = ready(vec![staffed(2)]);
    {
        let m = &mut h.server().data.lock().unwrap().chat.membership;
        (m.refused, m.retry_after) = (vec![("x".into(), 429, "")], 600);
    }
    add(&mut h, 1, vec![pick(TalkSource::User, "x"), pick(TalkSource::User, "dora")]);
    assert_eq!(waited(&mut h, 1), [Left::Refused { status: 429 }; 2]);
    h.pass_time(900);
    h.settle();
    assert_eq!(posts(&h, "v4/room/abc123/participants"), 1);
}

/// While the server is left alone (it asked to wait), nothing goes and it is said so.
#[test]
fn nothing_goes_while_the_server_is_waited_on() {
    let mut h = ready(vec![staffed(2)]);
    h.w.back_off(None);
    let before = h.calls();
    add(&mut h, 1, vec![pick(TalkSource::User, "dora")]);
    assert_eq!((added(&mut h, 1).0, h.calls()), (vec![("dora".to_string(), Left::Offline)], before));
}

/// A conversation of thousands: the first of them come, and it is said that there are more.
#[test]
fn a_list_longer_than_what_is_read_gives_the_first() {
    let mut h = ready(vec![staffed(2)]);
    for (people, long, at_least) in [(3_000, 300, MEMBERS_MAX), (2_000, 3_000, 200)] {
        {
            let room = &mut h.server().data.lock().unwrap().chat.rooms[0];
            room.members = (0..people).map(|i| ("users".into(), format!("u{i}"), format!("{i} {}", "x".repeat(long)))).collect();
            room.attendees = Vec::new();
        }
        let (read, more) = members(&mut h).unwrap();
        assert!(more && (at_least..=MEMBERS_MAX).contains(&read.len()), "{} {more}", read.len());
        // Whole people only, those the server gives first.
        assert!(read.iter().all(|m| m.role == Some(TalkRole::User) && m.name.chars().count() > 250));
        let mut numbers: Vec<i64> = read.iter().map(|m| m.attendee).collect();
        numbers.sort();
        assert_eq!(numbers, (1..=i64::try_from(read.len()).unwrap()).collect::<Vec<_>>());
    }
}

/// Who is in another server's conversation isn't changed from here: Talk has no call for it.
#[test]
fn the_people_of_another_servers_room_are_never_changed() {
    let mut h = ready(vec![ChatRoom { remote: "https://cloud.example.org".into(), ..staffed(2) }]);
    add(&mut h, 1, vec![pick(TalkSource::User, "dora")]);
    assert_eq!(added(&mut h, 1).0, [("dora".to_string(), Left::Refused { status: 0 })]);
    for what in ["remove", "on", "off"] {
        let (error, read) = change(&mut h, what, 3);
        assert_eq!((error, ids(&read).len()), (Some(MemberError::Refused { status: 0 }), 4), "{what}");
    }
    assert_eq!(h.server().data.lock().unwrap().chat.writes(), [], "nothing was asked");
}

/// The fake refuses it, as the API has no way to say whose conversation it is.
#[test]
fn the_fake_changes_nobody_in_another_servers_room() {
    let h = ready(vec![ChatRoom { remote: "https://cloud.example.org".into(), ..staffed(2) }]);
    let n = connecting(h.server.as_ref().unwrap())().unwrap();
    let room = "apps/spreed/api/v4/room/abc123";
    let dora = json!({"newParticipant": "dora", "source": "users"});
    for (method, what, attendee, body) in [
        ("POST", "participants", None, Some(dora)),
        ("DELETE", "attendees", Some(3), None),
        ("POST", "moderators", None, Some(json!({"attendeeId": 3}))),
    ] {
        assert_eq!(n.talk_people_write(method, &format!("{room}/{what}"), attendee, body).unwrap().status, 400, "{what}");
    }
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].members.len(), 4);
}

/// Someone who is there already: whichever way a real server answers, they are there once, and a
/// refusal is told as one.
#[test]
fn someone_already_there_is_there_once() {
    for (status, left) in [(0, vec![]), (400, vec![("carl".to_string(), Left::Refused { status: 400 })])] {
        let mut h = ready(vec![staffed(2)]);
        h.server().data.lock().unwrap().chat.membership.already_there = status;
        add(&mut h, 1, vec![pick(TalkSource::User, "carl"), pick(TalkSource::User, "dora")]);
        let (said, _, read) = added(&mut h, 1);
        assert_eq!((said, ids(&read)), (left, vec!["bruno", "ana", "g1", "carl", "dora"]));
    }
}

#[test]
fn a_role_is_given_and_taken_back() {
    let mut h = ready(vec![staffed(2)]);
    let (error, read) = change(&mut h, "on", 3);
    assert_eq!((error, role_of(&read, "carl")), (None, Some(TalkRole::Moderator)));
    let (error, read) = change(&mut h, "off", 3);
    assert_eq!((error, role_of(&read, "carl")), (None, Some(TalkRole::User)));
    assert_eq!(role_of(&change(&mut h, "on", 4).1, "g1"), Some(TalkRole::GuestModerator));
    let (error, read) = change(&mut h, "remove", 3);
    assert_eq!((error, ids(&read)), (None, vec!["bruno", "g1", "ana"]));
}

/// Why it wasn't changed is told, with the list as the server has it.
#[test]
fn why_someone_was_not_changed_is_told() {
    let mut h = ready(vec![staffed(2)]);
    assert_eq!(change(&mut h, "remove", 2).0, Some(MemberError::Owner));
    let (error, read) = change(&mut h, "remove", 77);
    assert_eq!((error, ids(&read).len()), (Some(MemberError::NotHere), 4));
    assert_eq!(change(&mut h, "on", 2).0, Some(MemberError::Owner));
    assert_eq!(change(&mut h, "off", 3).0, Some(MemberError::Refused { status: 400 }));
    // A number no one can have isn't asked for.
    let before = h.calls();
    for n in [0, -1, i64::MIN] {
        assert_eq!(change(&mut h, "remove", n).0, Some(MemberError::NotHere));
        assert_eq!(change(&mut h, "on", n).0, Some(MemberError::NotHere));
    }
    assert!(h.server().calls()[before..].iter().all(|c| c.method == "GET"));
    // The last moderator; no longer a moderator; the conversation gone; the answer lost.
    h.server().data.lock().unwrap().chat.rooms[0].attendees = vec![(1, 2), (2, 3), (3, 3), (4, 4)];
    assert_eq!(change(&mut h, "off", 1).0, Some(MemberError::LastModerator));
    h.server().data.lock().unwrap().chat.rooms[0].participant_type = 3;
    assert_eq!(change(&mut h, "remove", 3).0, Some(MemberError::NotModerator));
    h.server().data.lock().unwrap().chat.rooms[0].participant_type = 2;
    h.server().data.lock().unwrap().chat.rooms[0].gone = true;
    assert_eq!(change(&mut h, "remove", 3), (Some(MemberError::Gone), Err(NextcloudError::Gone.to_string())));
    h.server().data.lock().unwrap().chat.rooms[0].gone = false;
    h.server().data.lock().unwrap().chat.membership.lose_next_change = true;
    assert_eq!(change(&mut h, "remove", 3).0, Some(MemberError::Offline));
}

/// A seed of the fuzz target (`fuzz/seeds/talk_people`).
fn seed(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/seeds/talk_people").join(name)).unwrap()
}

#[test]
fn the_fuzz_seeds_hold_what_they_were_written_for() {
    let found = super::found_of(&seed("directory")).unwrap();
    let kinds: Vec<TalkSource> = found.iter().map(|p| p.source).collect();
    assert_eq!(kinds, TalkSource::PICKED);
    let (people, more) = members_of(&seed("participants"), "ana").unwrap();
    assert_eq!((people.len(), more, people.iter().filter(|p| p.me).count()), (7, false, 1));
    assert!(people.iter().any(|p| p.role.is_none()) && people.iter().any(|p| p.is_group()));
}
