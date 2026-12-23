// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Nextcloud's notifications in Talk. A call rings (one at a time, at most 45
//! seconds, never twice for one conversation in a minute, never again once ignored), a missed call,
//! a mention, a reply and an invitation are announced once each, and the settings are kept to.

use quatrelle_model::pim::talk::{self, NoteActor, NoteKind, Noticed, TalkNote, TalkNotice, TalkRoom, row_id};
use quatrelle_model::pim::teams::{ChatKind, ChatMessage, Sender, Status};

use super::talk_chats::{event, nextcloud, started};
use super::*;
use crate::{Announced, Module, RingChange, TeamsAnnouncement};

const NOW: i64 = 1_763_200_000;

fn note(id: i64, token: &str, kind: NoteKind, what: Noticed) -> TalkNotice {
    TalkNotice {
        note: TalkNote {
            id,
            token: token.into(),
            kind,
            at: NOW,
            actor: Some(NoteActor { id: "bob".into(), name: "Bob".into(), guest: false, federated: None }),
            should_notify: true,
            room_name: String::new(),
        },
        what,
        fresh: true,
    }
}

fn ring(id: i64, token: &str) -> TalkNotice {
    note(id, token, NoteKind::Call, Noticed::Ringing)
}

fn notices(s: &mut Session, account: &str, list: Vec<TalkNotice>, first: bool) {
    s.apply(event(talk::Event::Notices { account: account.into(), notices: list, first }));
}

fn announced(s: &mut Session) -> Vec<TeamsAnnouncement> {
    s.take_talk_announcements()
}

fn at(s: &mut Session, secs: i64) {
    s.set_clock(NOW + secs, 0);
}

fn starts(changes: &[RingChange]) -> usize {
    changes.iter().filter(|c| matches!(c, RingChange::Start(_))).count()
}

#[test]
fn a_ringing_note_rings_and_stops_when_it_goes() {
    let mut s = started("talk-notes-1");
    notices(&mut s, "sample", vec![ring(7, "r1")], false);
    let changes = s.take_talk_ring_changes();
    let [RingChange::Start(r)] = changes.as_slice() else { panic!("{changes:?}") };
    assert_eq!((r.chat.as_str(), r.account.as_str(), r.note, r.caller.as_str()), (row_id("sample", "r1").as_str(), "sample", 7, "Bob"));
    assert_eq!((r.guest, r.chat_name.as_deref(), r.since, r.sound), (false, Some("Agenda"), NOW, true));
    assert_eq!(s.talk_ringing(), Some(r));
    at(&mut s, 10);
    notices(&mut s, "sample", vec![], false);
    assert_eq!(s.take_talk_ring_changes(), [RingChange::Stop { chat: row_id("sample", "r1") }]);
    assert!(s.talk_ringing().is_none());
    assert!(announced(&mut s).is_empty());
    done(s);
}

#[test]
fn a_ring_unanswered_for_45_seconds_is_a_missed_call() {
    let mut s = started("talk-notes-2");
    notices(&mut s, "sample", vec![ring(7, "r1")], false);
    s.take_talk_ring_changes();
    assert_eq!(s.talk_next_ring_check(), Some(NOW + 45));
    at(&mut s, 44);
    assert!(s.take_talk_ring_changes().is_empty());
    at(&mut s, 45);
    assert_eq!(s.take_talk_ring_changes(), [RingChange::Stop { chat: row_id("sample", "r1") }]);
    let a = announced(&mut s);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].kind, a[0].sender.as_str(), a[0].chat.as_str()), (Announced::MissedCall, "Bob", row_id("sample", "r1").as_str()));
    // The notification read again as a missed call says nothing more.
    notices(&mut s, "sample", vec![note(7, "r1", NoteKind::Call, Noticed::MissedCall)], false);
    at(&mut s, 60);
    assert!(announced(&mut s).is_empty());
    done(s);
}

#[test]
fn ignore_stops_the_ring_and_says_nothing_more() {
    let mut s = started("talk-notes-3");
    notices(&mut s, "sample", vec![ring(7, "r1")], false);
    s.take_talk_ring_changes();
    let chat = row_id("sample", "r1");
    s.run("talk.ignoreRinging", &json!({"chat": chat})).unwrap();
    assert_eq!(s.take_talk_ring_changes(), [RingChange::Stop { chat }]);
    at(&mut s, 50);
    assert!(s.take_talk_ring_changes().is_empty());
    assert!(announced(&mut s).is_empty());
    // The same note read again doesn't ring, nor does it become a missed call.
    notices(&mut s, "sample", vec![ring(7, "r1")], false);
    assert!(s.take_talk_ring_changes().is_empty() && s.talk_ringing().is_none());
    notices(&mut s, "sample", vec![note(7, "r1", NoteKind::Call, Noticed::MissedCall)], false);
    assert!(announced(&mut s).is_empty());
    assert!(s.run("talk.ignoreRinging", &json!({"chat": row_id("sample", "r1")})).is_err());
    done(s);
}

#[test]
fn join_gives_the_call_link_of_the_token() {
    let mut s = started("talk-notes-4");
    let mut n = ring(7, "r1");
    // What the notification links to is never read: the address is built from the token.
    n.note.room_name = "https://evil.example/phish".into();
    notices(&mut s, "sample", vec![n], false);
    s.take_talk_ring_changes();
    let chat = row_id("sample", "r1");
    let out = s.run("talk.joinRinging", &json!({"chat": chat})).unwrap();
    assert_eq!(out["url"], talk::call_link("https://cloud.example.org", "r1"));
    assert_eq!(s.open_urls.last().map(String::as_str), Some("https://cloud.example.org/call/r1"));
    assert_eq!(s.take_talk_ring_changes(), [RingChange::Stop { chat }]);
    assert!(announced(&mut s).is_empty());
    at(&mut s, 50);
    assert!(s.take_talk_ring_changes().is_empty() && announced(&mut s).is_empty());
    assert!(s.run("talk.joinRinging", &json!({"chat": "nope"})).is_err());
    done(s);
}

#[test]
fn one_ring_at_a_time_across_accounts() {
    let mut s = started("talk-notes-5");
    let b = s.run("account.add", &json!({"email": "b@example.org", "local": true})).unwrap()["account"].as_str().unwrap().to_string();
    nextcloud(&mut s, &b, true);
    s.take_jobs();
    s.apply(event(talk::Event::Rooms {
        account: b.clone(),
        rooms: vec![TalkRoom { token: "q1".into(), name: "Other".into(), kind: ChatKind::Group, ..Default::default() }],
        invitations: vec![],
        full: true,
    }));
    notices(&mut s, "sample", vec![ring(1, "r1")], false);
    notices(&mut s, &b, vec![ring(2, "q1")], false);
    let changes = s.take_talk_ring_changes();
    assert_eq!(starts(&changes), 1, "{changes:?}");
    assert_eq!(s.talk_ringing().map(|r| r.note), Some(1));
    // The first goes: the second takes its place.
    at(&mut s, 5);
    notices(&mut s, "sample", vec![], false);
    let changes = s.take_talk_ring_changes();
    assert!(matches!(changes.as_slice(), [RingChange::Stop { .. }, RingChange::Start(r)] if r.note == 2), "{changes:?}");
    assert_eq!(s.talk_ringing().map(|r| r.account.clone()), Some(b));
    done(s);
}

#[test]
fn a_second_call_while_one_rings_is_told_without_sound() {
    let mut s = started("talk-notes-5b");
    notices(&mut s, "sample", vec![ring(1, "r1"), ring(2, "r2")], false);
    let changes = s.take_talk_ring_changes();
    let [RingChange::Start(first), RingChange::Waiting(second)] = changes.as_slice() else { panic!("{changes:?}") };
    assert_eq!((first.note, second.note), (1, 2));
    assert_eq!(s.talk_ringing().map(|r| r.note), Some(1));
    done(s);
}

#[test]
fn a_caller_ringing_again_and_again_rings_once_a_minute() {
    let mut s = started("talk-notes-6");
    let mut all = 0;
    for i in 0..10 {
        at(&mut s, i * 5);
        notices(&mut s, "sample", (1..=i + 1).map(|id| ring(id, "r1")).collect(), false);
        all += starts(&s.take_talk_ring_changes());
    }
    assert_eq!(all, 1);
    // Far enough on, a new call rings again.
    at(&mut s, 200);
    notices(&mut s, "sample", vec![ring(99, "r1")], false);
    assert_eq!(starts(&s.take_talk_ring_changes()), 1);
    done(s);
}

#[test]
fn a_ring_is_over_after_sleep() {
    let mut s = started("talk-notes-7");
    notices(&mut s, "sample", vec![ring(7, "r1")], false);
    assert_eq!(starts(&s.take_talk_ring_changes()), 1);
    at(&mut s, 600);
    assert_eq!(s.take_talk_ring_changes(), [RingChange::Stop { chat: row_id("sample", "r1") }]);
    assert!(s.talk_ringing().is_none());
    done(s);
}

#[test]
fn a_mention_already_announced_is_not_announced_twice() {
    let mut s = started("talk-notes-8");
    let m = ChatMessage {
        id: "7".into(),
        chat: "r1".into(),
        sender: Sender::User { id: "bob".into(), name: "Bob".into(), identity_type: None, tenant_id: None },
        created: NOW * 1000,
        ..Default::default()
    };
    s.apply(event(talk::Event::News { account: "sample".into(), room: "r1".into(), messages: vec![m] }));
    notices(
        &mut s,
        "sample",
        vec![note(3, "r1", NoteKind::Chat { message: 7, thread: None }, Noticed::Mention { text: "Hello @ana".into() })],
        false,
    );
    let a = announced(&mut s);
    assert_eq!(a.len(), 1, "{a:?}");
    assert!(a[0].mentioned);
    assert_eq!(a[0].kind, Announced::Message);
    // The other way round: the notification first, the news after.
    notices(&mut s, "sample", vec![note(4, "r1", NoteKind::Chat { message: 8, thread: None }, Noticed::Reply { text: "Yes".into() })], false);
    let m = ChatMessage { id: "8".into(), chat: "r1".into(), created: NOW * 1000 + 1, ..Default::default() };
    s.apply(event(talk::Event::News { account: "sample".into(), room: "r1".into(), messages: vec![m] }));
    at(&mut s, 10);
    let a = announced(&mut s);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].kind, a[0].text.as_str()), (Announced::Reply, "Yes"));
    done(s);
}

#[test]
fn do_not_disturb_neither_sounds_nor_notifies() {
    let mut s = started("talk-notes-9");
    let mut call = ring(1, "r1");
    call.note.should_notify = false;
    let mut mention = note(2, "r2", NoteKind::Chat { message: 5, thread: None }, Noticed::Mention { text: "hi".into() });
    mention.note.should_notify = false;
    let mut missed = note(3, "r2", NoteKind::Call, Noticed::MissedCall);
    missed.note.should_notify = false;
    notices(&mut s, "sample", vec![call, mention, missed], false);
    assert_eq!(s.talk_ringing().map(|r| r.sound), Some(false));
    at(&mut s, 50);
    s.take_talk_ring_changes();
    assert!(announced(&mut s).is_empty());
    // Notifications off: the bar stays, no sound and nothing announced.
    let mut s = started("talk-notes-9b");
    s.prefs.teams.notify = false;
    notices(&mut s, "sample", vec![ring(1, "r1"), note(2, "r2", NoteKind::Room, Noticed::Invitation)], false);
    assert_eq!(s.talk_ringing().map(|r| r.sound), Some(false));
    s.prefs.teams.notify = true;
    assert!(announced(&mut s).is_empty());
    done(s);
}

#[test]
fn a_call_under_do_not_disturb_rings_only_in_the_window() {
    // The server says not to tell: the bar stays, the desktop is told nothing, no sound.
    let mut s = started("talk-notes-9c");
    let mut call = ring(1, "r1");
    call.note.should_notify = false;
    notices(&mut s, "sample", vec![call], false);
    assert_eq!(s.talk_ringing().map(|r| (r.desktop, r.sound)), Some((false, false)));
    // Notifications off: the same.
    let mut s = started("talk-notes-9d");
    s.prefs.teams.notify = false;
    notices(&mut s, "sample", vec![ring(1, "r1")], false);
    assert_eq!(s.talk_ringing().map(|r| (r.desktop, r.sound)), Some((false, false)));
    // Told as usual otherwise.
    let mut s = started("talk-notes-9e");
    notices(&mut s, "sample", vec![ring(1, "r1")], false);
    assert_eq!(s.talk_ringing().map(|r| (r.desktop, r.sound)), Some((true, true)));
    done(s);
}

#[test]
fn a_caller_of_another_server_is_marked_with_it() {
    let mut s = started("talk-notes-11");
    let mut call = ring(1, "r1");
    if let Some(a) = call.note.actor.as_mut() {
        a.name = "Marie Dupont (DSI)".into();
        a.federated = Some("far.example".into());
    }
    notices(&mut s, "sample", vec![call], false);
    assert_eq!(s.talk_ringing().map(|r| r.caller.clone()).as_deref(), Some("Marie Dupont (DSI) (far.example)"));
    // Missed, the announcement says it too.
    let mut gone = note(1, "r1", NoteKind::Call, Noticed::MissedCall);
    if let Some(a) = gone.note.actor.as_mut() {
        a.name = "Marie".into();
        a.federated = Some("far.example".into());
    }
    at(&mut s, 10);
    notices(&mut s, "sample", vec![gone], false);
    let said = announced(&mut s);
    assert_eq!(said.first().map(|a| a.sender.as_str()), Some("Marie Dupont (DSI) (far.example)"), "{said:?}");
    done(s);
}

#[test]
fn a_full_table_of_rings_forgets_the_oldest_not_all() {
    let mut s = started("talk-notes-12");
    for i in 0..201i64 {
        at(&mut s, i / 8);
        let token = format!("t{i}");
        notices(&mut s, "sample", vec![ring(i + 1, &token)], false);
        assert!(s.talk_ignore_ringing(&row_id("sample", &token)), "ring {i} rang");
    }
    s.take_talk_ring_changes();
    // The room that rang a few seconds ago doesn't ring again at once.
    notices(&mut s, "sample", vec![ring(900, "t199")], false);
    assert_eq!(starts(&s.take_talk_ring_changes()), 0);
    done(s);
}

#[test]
fn many_waiting_at_start_make_one_summary() {
    let mut s = started("talk-notes-10");
    let list: Vec<TalkNotice> =
        (1..=5).map(|i| note(i, "r1", NoteKind::Chat { message: 10 + i, thread: None }, Noticed::Mention { text: format!("m{i}") })).collect();
    notices(&mut s, "sample", list, true);
    let a = announced(&mut s);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!((a[0].kind, a[0].count > 1, a[0].chats > 1), (Announced::Waiting { count: 5 }, true, true));
    done(s);
}

#[test]
fn the_open_room_announces_nothing_but_rings() {
    let mut s = started("talk-notes-13");
    s.module = Module::Talk;
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    s.talk_focus(true);
    notices(
        &mut s,
        "sample",
        vec![note(1, "r1", NoteKind::Chat { message: 5, thread: None }, Noticed::Mention { text: "hi".into() }), ring(2, "r1")],
        false,
    );
    assert!(announced(&mut s).is_empty());
    assert!(s.talk_ringing().is_some());
    at(&mut s, 50);
    s.take_talk_ring_changes();
    assert!(announced(&mut s).is_empty(), "a missed call in the room looked at isn't announced either");
    // Another room does announce.
    notices(&mut s, "sample", vec![note(3, "r2", NoteKind::Room, Noticed::Invitation)], false);
    let a = announced(&mut s);
    assert_eq!((a.len(), a.first().map(|a| a.kind)), (1, Some(Announced::Invitation)));
    // Teams' announcements are still messages.
    assert_eq!(TeamsAnnouncement::default().kind, Announced::Message);
    let _ = Status::UpToDate;
    done(s);
}
