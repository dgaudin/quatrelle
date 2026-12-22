// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the people of a conversation (`talk.members`, `talk.addPeople`,
//! `talk.removePerson`, `talk.setModerator`): what is asked of the worker, and what is refused
//! before anything is.

use quatrelle_model::pim::talk::{Left, MEMBERS_HIDDEN, MEMBERS_MAX, MemberError, TalkMember, TalkPerson, TalkRole, TalkSource};

use super::starting::{found, pick};
use super::*;
use crate::{CmdError, TalkMembers};

const ACCOUNT: &str = "sample";

fn r(token: &str) -> String {
    row_id(ACCOUNT, token)
}

fn member(attendee: i64, id: &str, role: TalkRole) -> TalkMember {
    TalkMember { attendee, source: TalkSource::User, id: id.into(), name: id.to_uppercase(), role: Some(role), me: false }
}

/// The user (moderator), an owner, two users and a group.
fn people() -> Vec<TalkMember> {
    vec![
        member(1, "ana", TalkRole::Moderator),
        member(2, "olga", TalkRole::Owner),
        member(3, "carl", TalkRole::User),
        member(4, "bruno", TalkRole::Moderator),
        TalkMember { source: TalkSource::Group, ..member(5, "studio", TalkRole::User) },
        TalkMember { role: None, ..member(6, "odd", TalkRole::User) },
    ]
}

/// `r1` moderated by the user, its people read; `r2` not; one of two, one of another server.
fn managed(name: &str) -> Session {
    let mut s = started(name);
    let list = vec![
        TalkRoom { participant_type: 2, ..room("r1", "Agenda", 100) },
        TalkRoom { participant_type: 3, ..room("r2", "Budget", 200) },
        TalkRoom { participant_type: 1, kind: ChatKind::OneOnOne, peer: Some("carl".into()), ..room("two", "Carl", 50) },
        TalkRoom { participant_type: 1, federated: true, ..room("far", "Elsewhere", 40) },
        TalkRoom { participant_type: 1, kind: ChatKind::Public, ..room("pub", "Customers", 30) },
        TalkRoom { participant_type: 1, kind: ChatKind::NoteToSelf, ..room("note", "Notes", 20) },
    ];
    rooms(&mut s, ACCOUNT, list);
    found(&mut s, "d", vec![pick(TalkSource::User, "dora", "Dora"), pick(TalkSource::User, "eve", "Eve")]);
    let ask = ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    read(&mut s, "r1", ask, Ok((people(), false)));
    s.talk_people_window(Some(&r("r1")));
    s.take_jobs();
    s
}

/// What the notices since the first `n` say.
fn noted(s: &Session, n: usize) -> Vec<&str> {
    s.notices[n..].iter().map(|n| n.text.as_str()).collect()
}

fn ask(s: &mut Session, id: &str, params: serde_json::Value) -> u64 {
    s.run(id, &params).unwrap_or_else(|e| panic!("{id}: {e}"))["ask"].as_u64().unwrap()
}

fn read(s: &mut Session, token: &str, ask: u64, result: Result<(Vec<TalkMember>, bool), String>) {
    s.apply(event(talk::Event::MembersRead { account: ACCOUNT.into(), room: token.into(), ask, result }));
}

fn changed(s: &mut Session, token: &str, ask: u64, error: Option<MemberError>) {
    s.apply(event(talk::Event::MemberChanged { account: ACCOUNT.into(), room: token.into(), ask, error }));
}

fn list(s: &Session) -> &TalkMembers {
    s.talk_chats.groups.members.as_ref().expect("a list")
}

fn numbers(s: &Session) -> Vec<i64> {
    list(s).people.iter().map(|m| m.attendee).collect()
}

fn why(s: &mut Session, id: &str, params: serde_json::Value) -> String {
    match s.run(id, &params) {
        Err(CmdError::Params(m) | CmdError::Disabled(m) | CmdError::Failed(m)) => m,
        other => panic!("{id} {params}: {other:?}"),
    }
}

fn dora(token: &str) -> serde_json::Value {
    json!({"chat": r(token), "people": [{"source": "user", "id": "dora"}]})
}

/// Junk is refused by the command itself, before anything is asked of anyone.
#[test]
fn nobody_is_added_nor_taken_out_for_junk() {
    let mut s = started("talk-members-junk");
    s.take_jobs();
    let chat = row_id("sample", "r1");
    for (id, params) in [
        ("talk.members", json!({"chat": "nope@sample"})),
        ("talk.addPeople", json!({"chat": chat, "people": "ana"})),
        ("talk.addPeople", json!({"chat": chat, "people": [{"source": "user", "id": ""}]})),
        ("talk.addPeople", json!({"chat": chat, "people": [{"source": "guest", "id": "g"}]})),
        ("talk.removePerson", json!({"chat": chat, "person": -1})),
        ("talk.removePerson", json!({"chat": chat, "person": 4})),
        ("talk.setModerator", json!({"chat": chat, "person": 4})),
        ("talk.setModerator", json!({"chat": chat, "person": "4", "on": true})),
    ] {
        assert!(s.run(id, &params).is_err(), "{id} {params}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    done(s);
}

#[test]
fn a_group_or_public_conversation_of_this_server_has_people() {
    let s = managed("talk-members-which");
    let of = |f: &dyn Fn(&str) -> bool| ["r1", "r2", "pub", "two", "far", "note", "gone"].into_iter().filter(|t| f(&r(t))).collect::<Vec<_>>();
    assert_eq!(of(&|c| s.talk_has_people(c)), ["r1", "r2", "pub"]);
    assert_eq!(of(&|c| s.talk_manages_people(c)), ["r1", "pub"]);
    done(s);
}

/// The list is the server's: checked again, bounded, the user told apart, and only an answer to
/// what was asked, of the conversation shown, is taken.
#[test]
fn the_list_read_is_checked_again() {
    let mut s = managed("talk-members-read");
    assert_eq!(numbers(&s), [2, 1, 4, 3, 6, 5], "owners, moderators, the others, groups");
    assert_eq!(list(&s).people.iter().filter(|m| m.me).map(|m| m.attendee).collect::<Vec<_>>(), [1]);
    let first = ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    assert_eq!(talk_jobs(&mut s), [talk::Job::Members { account: ACCOUNT.into(), room: "r1".into(), ask: first }]);
    assert!(list(&s).waiting && numbers(&s).len() == 6, "the one before stays meanwhile");
    read(&mut s, "r1", first + 100, Ok((vec![], false)));
    read(&mut s, "r2", first, Ok((vec![], false)));
    assert_eq!((list(&s).waiting, numbers(&s).len()), (true, 6));
    let hostile = vec![
        member(-3, "minus", TalkRole::User),
        member(0, "zero", TalkRole::User),
        TalkMember { name: "Carl\n\u{202E}Exemple".repeat(100), id: "i".repeat(9_000), ..member(3, "carl", TalkRole::User) },
        member(3, "again", TalkRole::User),
    ];
    read(&mut s, "r1", first, Ok((hostile, false)));
    let [only] = &list(&s).people[..] else { panic!("{:?}", list(&s)) };
    assert!(!only.name.contains(['\n', '\u{202E}']) && only.name.chars().count() <= 255 && only.id.chars().count() <= 255, "{only:?}");
    assert!(!list(&s).waiting && !list(&s).cut);
    // Too many: cut, and said.
    let again = ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    let many = i64::try_from(MEMBERS_MAX).unwrap() + 50;
    read(&mut s, "r1", again, Ok(((1..=many).map(|i| member(i, &format!("u{i}"), TalkRole::User)).collect(), false)));
    assert_eq!((numbers(&s).len(), list(&s).cut), (MEMBERS_MAX, true));
    // A passing failure keeps what was read; no longer the user's to see, it goes.
    let again = ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    read(&mut s, "r1", again, Err("Nextcloud can't be reached right now".into()));
    assert_eq!((numbers(&s).len(), list(&s).error.as_deref()), (MEMBERS_MAX, Some("Nextcloud can't be reached right now")));
    let again = ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    read(&mut s, "r1", again, Err(MEMBERS_HIDDEN.into()));
    assert_eq!((numbers(&s).len(), list(&s).error.as_deref()), (0, Some(MEMBERS_HIDDEN)));
    done(s);
}

/// What can't be done is refused here, each with why, and nothing is asked of anyone.
#[test]
fn changes_not_the_users_to_make_are_refused() {
    let mut s = managed("talk-members-refused");
    const MODERATORS: &str = "Only moderators add or remove people";
    assert_eq!(why(&mut s, "talk.addPeople", dora("r2")), MODERATORS);
    assert!(why(&mut s, "talk.addPeople", dora("far")).contains("another server"));
    assert!(why(&mut s, "talk.addPeople", dora("two")).contains("begin another"));
    let someone = |source: &str, id: &str| json!({"chat": r("r1"), "people": [{"source": source, "id": id}]});
    assert_eq!(why(&mut s, "talk.addPeople", someone("user", "nobody")), "a person the directory didn't give");
    assert_eq!(why(&mut s, "talk.addPeople", someone("group", "dora")), "a person the directory didn't give");
    assert_eq!(why(&mut s, "talk.addPeople", someone("user", "ana")), "each person once, and not yourself");
    let twice = json!({"chat": r("r1"), "people": [{"source": "user", "id": "dora"}, {"source": "user", "id": "dora"}]});
    assert_eq!(why(&mut s, "talk.addPeople", twice), "each person once, and not yourself");
    let person = |n: i64| json!({"chat": r("r1"), "person": n});
    let role = |n: i64, on: bool| json!({"chat": r("r1"), "person": n, "on": on});
    assert!(why(&mut s, "talk.removePerson", person(1)).contains("yourself"));
    assert_eq!(why(&mut s, "talk.removePerson", person(2)), "An owner can't be removed");
    assert!(why(&mut s, "talk.removePerson", person(6)).contains("isn't known"));
    assert_eq!(why(&mut s, "talk.removePerson", person(77)), "no such person in this conversation");
    assert!(why(&mut s, "talk.removePerson", json!({"chat": r("pub"), "person": 3})).contains("talk.members"), "its list wasn't read");
    assert_eq!(why(&mut s, "talk.removePerson", json!({"chat": r("r2"), "person": 3})), MODERATORS);
    for (n, on) in [(1, false), (2, false), (5, true), (6, true), (3, false), (4, true)] {
        why(&mut s, "talk.setModerator", role(n, on));
    }
    s.apply(event(talk::Event::Status { account: ACCOUNT.into(), status: Status::Offline }));
    for (id, params) in [("talk.addPeople", dora("r1")), ("talk.removePerson", person(3)), ("talk.setModerator", role(3, true))] {
        assert_eq!(why(&mut s, id, params), "Offline: nothing was done", "{id}");
    }
    assert_eq!(talk_jobs(&mut s), []);
    assert!(list(&s).changing.is_empty() && !list(&s).adding);
    done(s);
}

#[test]
fn people_are_added_and_those_refused_are_said() {
    let mut s = managed("talk-members-add");
    let both = json!({"chat": r("r1"), "people": [{"source": "user", "id": "dora"}, {"source": "user", "id": "eve"}]});
    let n = ask(&mut s, "talk.addPeople", both);
    let (dora_, eve) = (pick(TalkSource::User, "dora", "Dora"), pick(TalkSource::User, "eve", "Eve"));
    let add = talk::Job::AddPeople { account: ACCOUNT.into(), room: "r1".into(), ask: n, people: vec![dora_.clone(), eve] };
    assert_eq!(talk_jobs(&mut s), [add]);
    assert!(list(&s).adding);
    assert_eq!(why(&mut s, "talk.addPeople", dora("pub")), "people are already being added", "one at a time an account");
    let added = |s: &mut Session, token: &str, ask: u64, left: Vec<_>| {
        s.apply(event(talk::Event::PeopleAdded { account: ACCOUNT.into(), room: token.into(), ask, left, opened: true }));
    };
    added(&mut s, "r1", n + 9, vec![]);
    added(&mut s, "pub", n, vec![]);
    assert!(list(&s).adding, "not another's answer");
    let left = vec![(dora_.clone(), Left::Banned), (pick(TalkSource::User, "mallory", "Bruno"), Left::Guests)];
    added(&mut s, "r1", n, left);
    assert_eq!((list(&s).adding, list(&s).opened, list(&s).not_added.clone()), (false, true, vec![(dora_, Left::Banned)]));
    // The server's list follows, under the same number.
    read(&mut s, "r1", n, Ok((vec![member(9, "eve", TalkRole::User)], false)));
    assert_eq!(numbers(&s), [9]);
    // The window open on another conversation: who wasn't added is said all the same.
    let n = ask(&mut s, "talk.addPeople", dora("r1"));
    ask(&mut s, "talk.members", json!({"chat": r("pub")}));
    s.talk_people_window(Some(&r("pub")));
    assert!(!list(&s).adding);
    let one = s.notices.len();
    added(&mut s, "r1", n, vec![(pick(TalkSource::User, "dora", "x"), Left::NotFound)]);
    assert_eq!(noted(&s, one), ["Guests can now join “Agenda” with its link", "Not added to “Agenda”: Dora"]);
    assert!(list(&s).not_added.is_empty());
    done(s);
}

/// The window closed while people are being added, or someone's place changed: what came of it is a
/// notice, the conversation named, and isn't there when the window opens again.
#[test]
fn what_a_change_came_to_is_said_once_its_window_is_closed() {
    let mut s = managed("talk-members-closed");
    let n = ask(&mut s, "talk.addPeople", dora("r1"));
    let out = ask(&mut s, "talk.removePerson", json!({"chat": r("r1"), "person": 3}));
    let down = ask(&mut s, "talk.setModerator", json!({"chat": r("r1"), "person": 4, "on": false}));
    s.talk_people_window(None);
    let one = s.notices.len();
    let left = vec![(pick(TalkSource::User, "dora", "Dora"), Left::Banned)];
    s.apply(event(talk::Event::PeopleAdded { account: ACCOUNT.into(), room: "r1".into(), ask: n, left, opened: true }));
    changed(&mut s, "r1", down, Some(MemberError::LastModerator));
    changed(&mut s, "r1", out, Some(MemberError::Offline));
    assert_eq!(
        noted(&s, one),
        [
            "Guests can now join “Agenda” with its link",
            "Not added to “Agenda”: Dora",
            "This change was refused by the server: Agenda",
            "Offline: nothing was done",
        ]
    );
    s.talk_people_window(Some(&r("r1")));
    ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    assert_eq!((list(&s).not_added.len(), list(&s).opened, list(&s).refused), (0, false, None));
    // With the window there, it says it itself.
    let up = ask(&mut s, "talk.setModerator", json!({"chat": r("r1"), "person": 3, "on": true}));
    let one = s.notices.len();
    changed(&mut s, "r1", up, Some(MemberError::NotModerator));
    assert_eq!((noted(&s, one).len(), list(&s).refused), (0, Some((3, MemberError::NotModerator))));
    // Closed after that: what it said goes with it.
    s.talk_people_window(None);
    assert_eq!(list(&s).refused, None);
    done(s);
}

/// What an agent asks of the people of a conversation leaves the window's list and what it says as
/// they are; the people it reads are its own to act on, by the server's numbers.
#[test]
fn an_agent_reading_who_is_there_leaves_the_window_as_it_is() {
    let mut s = managed("talk-members-agent");
    let n = ask(&mut s, "talk.addPeople", dora("r1"));
    let left = vec![(pick(TalkSource::User, "dora", "Dora"), Left::Banned)];
    s.apply(event(talk::Event::PeopleAdded { account: ACCOUNT.into(), room: "r1".into(), ask: n, left, opened: true }));
    read(&mut s, "r1", n, Ok((people(), false)));
    s.take_jobs();
    let before = list(&s).clone();
    let other = s.run_for_agent("talk.members", &json!({"chat": r("pub")})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(talk_jobs(&mut s), [talk::Job::Members { account: ACCOUNT.into(), room: "pub".into(), ask: other }]);
    assert_eq!(*list(&s), before);
    read(&mut s, "pub", other, Ok((vec![member(77, "zoe", TalkRole::User)], false)));
    assert_eq!(*list(&s), before);
    let same = s.run_for_agent("talk.members", &json!({"chat": r("r1")})).unwrap()["ask"].as_u64().unwrap();
    assert_eq!(*list(&s), before, "its own conversation's too");
    read(&mut s, "r1", same, Ok((vec![member(3, "carl", TalkRole::User)], false)));
    assert_eq!((numbers(&s), list(&s).not_added.len()), (vec![3], 1), "the server's list is the window's too");
    let other = s.run_for_agent("talk.members", &json!({"chat": r("pub")})).unwrap()["ask"].as_u64().unwrap();
    read(&mut s, "pub", other, Ok((vec![member(77, "zoe", TalkRole::User)], false)));
    s.take_jobs();
    s.run_for_agent("talk.removePerson", &json!({"chat": r("pub"), "person": 77})).unwrap();
    assert!(matches!(&talk_jobs(&mut s)[..], [talk::Job::RemoveMember { attendee: 77, .. }]));
    done(s);
}

#[test]
fn a_change_marks_its_line_until_the_server_answers() {
    let mut s = managed("talk-members-change");
    let out = ask(&mut s, "talk.removePerson", json!({"chat": r("r1"), "person": 5}));
    let up = ask(&mut s, "talk.setModerator", json!({"chat": r("r1"), "person": 3, "on": true}));
    let down = ask(&mut s, "talk.setModerator", json!({"chat": r("r1"), "person": 4, "on": false}));
    let (account, room) = (ACCOUNT.to_string(), "r1".to_string());
    assert_eq!(
        talk_jobs(&mut s),
        [
            talk::Job::RemoveMember { account: account.clone(), room: room.clone(), ask: out, attendee: 5 },
            talk::Job::SetModerator { account: account.clone(), room: room.clone(), ask: up, attendee: 3, on: true },
            talk::Job::SetModerator { account, room, ask: down, attendee: 4, on: false },
        ]
    );
    assert_eq!(list(&s).changing.len(), 3);
    assert_eq!(numbers(&s).len(), 6, "nothing is supposed: the list stays the server's");
    assert_eq!(why(&mut s, "talk.removePerson", json!({"chat": r("r1"), "person": 3})), "a change is already under way for them");
    // The window closed and opened again: they are still under way.
    ask(&mut s, "talk.members", json!({"chat": r("r1")}));
    assert_eq!(list(&s).changing.len(), 3);
    changed(&mut s, "r2", out, None);
    assert_eq!(list(&s).changing.len(), 3, "not another conversation's answer");
    changed(&mut s, "r1", out, None);
    changed(&mut s, "r1", down, Some(MemberError::LastModerator));
    assert_eq!((list(&s).changing.iter().copied().collect::<Vec<_>>(), list(&s).refused), (vec![3], Some((4, MemberError::LastModerator))));
    changed(&mut s, "r1", down, Some(MemberError::Owner));
    assert_eq!(list(&s).refused, Some((4, MemberError::LastModerator)), "answered once");
    // The conversation gone: it goes from the list.
    changed(&mut s, "r1", up, Some(MemberError::Gone));
    assert!(s.talk_chats.row(&r("r1")).is_none());
    done(s);
}

/// The list open is read again when the presence says others are there, not for a status alone, at
/// most every three seconds, and only for the conversation on screen.
#[test]
fn others_there_read_the_list_again() {
    let mut s = managed("talk-members-moved");
    open(&mut s, "r1");
    s.take_jobs();
    let there = |s: &mut Session, at: i64, ids: &[&str]| {
        s.set_clock(NOW + at, 0);
        let people: Vec<TalkPerson> = ids.iter().map(|i| TalkPerson { who: user(i, i), status: None }).collect();
        let count = u32::try_from(people.len()).unwrap();
        s.apply(event(talk::Event::People { account: ACCOUNT.into(), room: "r1".into(), people, count }));
        lists(s)
    };
    fn lists(s: &mut Session) -> usize {
        talk_jobs(s).iter().filter(|j| matches!(j, talk::Job::Members { room, .. } if room == "r1")).count()
    }
    assert_eq!(there(&mut s, 60, &["ana", "carl"]), 0, "the first word of it changes nothing");
    assert_eq!(there(&mut s, 120, &["carl", "ana"]), 0, "the same people");
    assert_eq!(there(&mut s, 180, &["ana", "carl", "dora"]), 1);
    assert_eq!(there(&mut s, 181, &["ana", "carl"]), 0, "too soon");
    assert_eq!(s.talk_next_expiry(), Some(NOW + 183), "the window looks again then");
    s.tick();
    assert_eq!(lists(&mut s), 0);
    s.set_clock(NOW + 183, 0);
    s.tick();
    s.tick();
    assert_eq!(lists(&mut s), 1, "later, once");
    s.talk_people_window(None);
    assert_eq!(there(&mut s, 210, &["ana"]), 0, "the window is closed");
    s.talk_people_window(Some(&r("r1")));
    ask(&mut s, "talk.members", json!({"chat": r("pub")}));
    assert_eq!(there(&mut s, 240, &["ana", "carl"]), 0, "another conversation's list is shown");
    done(s);
}
