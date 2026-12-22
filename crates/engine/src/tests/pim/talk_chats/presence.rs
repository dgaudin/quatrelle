// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: who is there in Talk. A one-to-one room has its other person's status (a group's
//! is never kept, whatever the server says), the open room has its participants (the others'
//! are dropped, a guest never has a presence), a message past its time isn't shown, the other
//! person is never the user (whose id the server said, not the login), and what a hostile server
//! sends is bounded and on one line.

use quatrelle_model::pim::talk::{MAX_NAME, MAX_PEOPLE, STATUS_ICON, STATUS_TEXT, StatusKind, TalkPerson, TalkStatus};

use super::*;

fn status(kind: StatusKind, message: &str) -> TalkStatus {
    TalkStatus { kind, icon: String::new(), message: message.into(), clear_at: 0 }
}

/// A one-to-one room whose other person has `status`.
fn pair(token: &str, name: &str, at: i64, status: Option<TalkStatus>) -> TalkRoom {
    TalkRoom { kind: ChatKind::OneOnOne, status, ..room(token, name, at) }
}

fn person(id: &str, name: &str, status: Option<TalkStatus>) -> TalkPerson {
    TalkPerson { who: user(id, name), status }
}

fn people(s: &mut Session, token: &str, people: Vec<TalkPerson>) {
    let count = u32::try_from(people.len()).unwrap();
    s.apply(event(talk::Event::People { account: "sample".into(), room: token.into(), people, count }));
}

fn status_of(s: &Session, token: &str) -> Option<TalkStatus> {
    s.talk_chats.status_of(&row_id("sample", token)).cloned()
}

#[test]
fn a_one_to_one_room_shows_its_status() {
    let mut s = started("talk-presence-1");
    let away = status(StatusKind::Away, "Back at two");
    rooms(&mut s, "sample", vec![pair("p1", "Bo", 300, Some(away.clone())), pair("p2", "Cy", 250, None), room("r1", "Agenda", 100)]);
    assert_eq!(status_of(&s, "p1"), Some(away));
    assert_eq!(status_of(&s, "p2"), None, "no status known: no dot, never an invented offline");
    assert_eq!(status_of(&s, "nope"), None);
    // A newer listing replaces it; the open room's participants aren't needed for the row.
    rooms(&mut s, "sample", vec![pair("p1", "Bo", 300, Some(status(StatusKind::Online, "")))]);
    assert_eq!(status_of(&s, "p1").map(|s| s.kind), Some(StatusKind::Online));
    done(s);
}

#[test]
fn a_group_room_has_no_status_whatever_the_server_says() {
    let mut s = started("talk-presence-2");
    let said = Some(status(StatusKind::Dnd, "Not here"));
    let public = TalkRoom { kind: ChatKind::Public, status: said.clone(), ..room("r3", "Lounge", 90) };
    let group = TalkRoom { status: said.clone(), ..room("r1", "Agenda", 100) };
    let note = TalkRoom { kind: ChatKind::NoteToSelf, status: said, ..room("r4", "Notes", 80) };
    rooms(&mut s, "sample", vec![group, public, note]);
    for t in ["r1", "r3", "r4"] {
        assert_eq!(status_of(&s, t), None, "{t}");
        assert!(s.talk_chats.room(&row_id("sample", t)).is_some_and(|r| r.status.is_none()), "{t}: not even kept");
    }
    done(s);
}

#[test]
fn participants_are_kept_for_the_open_room_only() {
    let mut s = started("talk-presence-3");
    let team = vec![person("bo", "Bo", Some(status(StatusKind::Online, ""))), person("cy", "Cy", None)];
    people(&mut s, "r1", team.clone());
    assert!(s.talk_chats.people.is_none(), "no room open: nothing kept");
    open(&mut s, "r1");
    people(&mut s, "r2", team.clone());
    assert!(s.talk_chats.people.is_none(), "another room's: dropped");
    people(&mut s, "r1", team.clone());
    assert_eq!(s.talk_chats.people_of_open(), team.as_slice());
    assert_eq!(s.talk_chats.people.as_ref().map(|(r, _)| r.as_str()), Some(row_id("sample", "r1").as_str()));
    // A newer list replaces the older one; another room opening drops it.
    people(&mut s, "r1", vec![person("bo", "Bo", None)]);
    assert_eq!(s.talk_chats.people_of_open().len(), 1);
    open(&mut s, "r2");
    assert!(s.talk_chats.people.is_none() && s.talk_chats.people_of_open().is_empty());
    assert_eq!(s.talk_chats.people_count, 0);
    s.run("talk.open", &json!({"chat": null})).unwrap();
    people(&mut s, "r2", team);
    assert!(s.talk_chats.people.is_none(), "a room closed isn't open");
    done(s);
}

#[test]
fn a_guest_is_never_given_a_presence() {
    let mut s = started("talk-presence-4");
    open(&mut s, "r1");
    let online = Some(status(StatusKind::Online, "Here"));
    let guest = TalkPerson { who: Sender::Guest { id: "g1".into(), name: "Visitor".into() }, status: online.clone() };
    let remote =
        TalkPerson { who: Sender::Federated { id: "f1".into(), name: "Remy".into(), server: "other.example".into() }, status: online.clone() };
    let member = person("bo", "Bo", online.clone());
    people(&mut s, "r1", vec![guest, remote, member]);
    let kept = s.talk_chats.people_of_open();
    assert_eq!(kept.len(), 3);
    assert_eq!(kept.iter().map(|p| p.status.clone()).collect::<Vec<_>>(), [None, None, online], "only a user of this server has one");
    done(s);
}

#[test]
fn an_expired_status_message_is_not_shown() {
    let mut s = started("talk-presence-5");
    let mut said = status(StatusKind::Dnd, "Lunch");
    said.clear_at = NOW + 60;
    rooms(&mut s, "sample", vec![pair("p1", "Bo", 300, Some(said))]);
    let kept = status_of(&s, "p1").expect("the status");
    assert_eq!(kept.clear_at, NOW + 60, "a real time is kept as it is");
    assert_eq!(kept.shown_message(s.clock.now), Some(("", "Lunch")));
    // The server may still say it after its time: the session's clock decides.
    s.set_clock(NOW + 61, 0);
    assert_eq!(kept.shown_message(s.clock.now), None);
    assert_eq!(kept.kind, StatusKind::Dnd, "the dot stays");
    done(s);
}

#[test]
fn participants_are_bounded_and_on_one_line() {
    let mut s = started("talk-presence-6");
    open(&mut s, "r1");
    let hostile = TalkStatus {
        kind: StatusKind::Away,
        icon: format!("\u{1F600}\u{202E}{}\n", "x".repeat(40)),
        message: format!("{}\u{202E}\u{200B}\n{}", "m".repeat(10_000), "n"),
        clear_at: -5,
    };
    let crowd: Vec<TalkPerson> =
        (0..5_000).map(|i| person(&format!("u{i}"), &format!("Name\n{}\u{202E}{}", i, "z".repeat(5_000)), Some(hostile.clone()))).collect();
    people(&mut s, "r1", crowd);
    assert_eq!(s.talk_chats.people_count, 5_000, "all of them counted");
    let kept = s.talk_chats.people_of_open();
    assert_eq!(kept.len(), MAX_PEOPLE);
    for p in kept {
        let Sender::User { name, .. } = &p.who else { panic!("a user") };
        assert!(name.chars().count() <= MAX_NAME + 1 && !name.chars().any(|c| c.is_control() || c == '\u{202E}'), "{name:?}");
        let st = p.status.as_ref().expect("a status");
        assert!(st.message.chars().count() <= STATUS_TEXT && !st.message.contains(['\n', '\u{202E}', '\u{200B}']), "{:?}", st.message);
        assert!(st.icon.chars().count() <= STATUS_ICON && !st.icon.chars().any(|c| c.is_control() || c == '\u{202E}'), "{:?}", st.icon);
        assert_eq!(st.clear_at, 0, "a time before 1970 is never");
    }
    // The room list's statuses are bounded the same way.
    rooms(&mut s, "sample", vec![pair("p1", "Bo", 300, Some(hostile))]);
    let st = status_of(&s, "p1").expect("kept");
    assert!(st.message.chars().count() <= STATUS_TEXT && st.icon.chars().count() <= STATUS_ICON && st.clear_at == 0, "{st:?}");
    // The bound is also a function.
    let b = crate::bounded_status(TalkStatus { message: "a\nb".into(), icon: " \u{7}\u{1F4A4} ".into(), ..Default::default() });
    assert_eq!((b.message.as_str(), b.icon.as_str()), ("a b", "\u{1F4A4}"));
    done(s);
}

#[test]
fn the_other_person_of_a_one_to_one_is_not_the_user() {
    let mut s = started("talk-presence-7");
    // The server says who the user is: not the name they sign in with.
    s.apply(event(talk::Event::UserId { account: "sample".into(), id: "5f3a9c".into() }));
    rooms(&mut s, "sample", vec![pair("p1", "Bo", 300, Some(status(StatusKind::Offline, ""))), room("r1", "Agenda", 100)]);
    open(&mut s, "p1");
    let me = person("5f3a9c", "Ana", Some(status(StatusKind::Dnd, "Heads down")));
    let bo = person("bo", "Bo", Some(status(StatusKind::Away, "At lunch")));
    people(&mut s, "p1", vec![me, bo]);
    assert_eq!(status_of(&s, "p1"), Some(status(StatusKind::Away, "At lunch")), "Bo's, never the user's own");
    assert_eq!(s.talk_chats.people_of_open().len(), 2);
    // Someone called as the login is somebody else.
    let namesake = person("ana", "Another Ana", Some(status(StatusKind::Online, "")));
    people(&mut s, "p1", vec![person("5f3a9c", "Ana", None), namesake]);
    assert_eq!(status_of(&s, "p1").map(|s| s.kind), Some(StatusKind::Online));
    // No other person in the list (only the user): the room keeps what its listing said.
    people(&mut s, "p1", vec![person("5f3a9c", "Ana", Some(status(StatusKind::Dnd, "")))]);
    assert_eq!(status_of(&s, "p1").map(|s| s.kind), Some(StatusKind::Online));
    // A group room's participants never give the room a status.
    open(&mut s, "r1");
    people(&mut s, "r1", vec![person("bo", "Bo", Some(status(StatusKind::Away, "")))]);
    assert_eq!(status_of(&s, "r1"), None);
    done(s);
}

#[test]
fn an_event_for_an_account_not_running_is_not_obeyed() {
    let mut s = started("talk-presence-8");
    open(&mut s, "r1");
    s.apply(event(talk::Event::People { account: "ghost".into(), room: "r1".into(), people: vec![person("bo", "Bo", None)], count: 1 }));
    assert!(s.talk_chats.people.is_none(), "an account Talk doesn't run for");
    // What the stopped worker still says isn't taken either.
    s.apply(Event::NextcloudSignedOut { account: "sample".into(), error: None });
    people(&mut s, "r1", vec![person("bo", "Bo", None)]);
    assert!(s.talk_chats.people.is_none());
    done(s);
}

#[test]
fn until_the_users_id_is_told_the_row_keeps_its_status() {
    let mut s = started("talk-presence-9");
    rooms(&mut s, "sample", vec![pair("p1", "Bo", 300, Some(status(StatusKind::Away, "Back at two")))]);
    open(&mut s, "p1");
    // The server hasn't said who the user is (the login is no stand-in): the first person of the list
    // may be the user, so the row isn't given theirs.
    people(&mut s, "p1", vec![person("5f3a9c", "Ana", Some(status(StatusKind::Dnd, "Heads down"))), person("bo", "Bo", None)]);
    assert_eq!(status_of(&s, "p1"), Some(status(StatusKind::Away, "Back at two")));
    assert_eq!(s.talk_chats.people_of_open().len(), 2, "the list itself is kept");
    // Told, the other person's is the row's.
    s.apply(event(talk::Event::UserId { account: "sample".into(), id: "5f3a9c".into() }));
    people(&mut s, "p1", vec![person("5f3a9c", "Ana", Some(status(StatusKind::Dnd, "Heads down"))), person("bo", "Bo", None)]);
    assert_eq!(status_of(&s, "p1"), None);
    done(s);
}
