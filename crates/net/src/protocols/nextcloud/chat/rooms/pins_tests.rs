// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the pinned messages, the reminders and the reply in private, over the fake server.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::job::Secret;
use quatrelle_model::pim::talk::{Event, Job, MAX_TEXT, NoteKind};
use quatrelle_model::pim::teams::{ChatSetting, MAX_AHEAD, MAX_PINNED, Outcome, PinnedMessage, SetReminder};
use quatrelle_store::Store;
use serde_json::json;

use super::super::Nextcloud;
use super::super::notes::notes_of;
use super::super::store::{Copy, Identity};
use super::super::worker::{Clock, Connect};
use super::super::worker_tests::{ACCOUNT, Harness, Moved, connecting, harness, harness_with, room, serving};
use super::pinned_of;
use crate::fake_nextcloud::{APP_PASSWORD, ChatRoom, LOGIN, Message};

/// A room the user moderates, messages 1 to `last`, those of `pinned` pinned in that order.
fn pinning(last: i64, pinned: Vec<i64>) -> ChatRoom {
    ChatRoom { participant_type: 1, pinned, ..room("abc123", 1..=last) }
}

fn set(h: &mut Harness, setting: ChatSetting) {
    h.job(Job::Setting { account: ACCOUNT.into(), room: "abc123".into(), setting });
}

fn privately(h: &mut Harness, user: &str, local: &str, text: &str) {
    h.job(Job::SendPrivately { account: ACCOUNT.into(), user: user.into(), local: local.into(), text: text.into() });
}

/// The pinned lists told, by room.
fn pinned(events: &[Event]) -> Vec<(String, Vec<PinnedMessage>)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Pinned { room, messages, .. } => Some((room.clone(), messages.clone())),
            _ => None,
        })
        .collect()
}

fn pinned_ids(messages: &[PinnedMessage]) -> Vec<&str> {
    messages.iter().map(|m| m.id.as_str()).collect()
}

fn privates(events: &[Event]) -> Vec<(String, Option<String>, Outcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::PrivateDone { local, room, outcome, .. } => Some((local.clone(), room.clone(), *outcome)),
            _ => None,
        })
        .collect()
}

fn settings_done(events: &[Event]) -> Vec<(ChatSetting, Outcome)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::SettingDone { setting, outcome, .. } => Some((setting.clone(), *outcome)),
            _ => None,
        })
        .collect()
}

/// The last list of reminders told: set here, and due.
fn reminders(events: &[Event]) -> Option<(Vec<SetReminder>, Vec<SetReminder>)> {
    events.iter().rev().find_map(|e| match e {
        Event::Reminders { set_here, due, .. } => Some((set_here.clone(), due.clone())),
        _ => None,
    })
}

fn reminder(message: &str, at: i64) -> SetReminder {
    SetReminder { room: "abc123".into(), message: message.into(), at }
}

fn rooms_made(h: &Harness) -> u32 {
    h.server().data.lock().unwrap().chat.rooms_made
}

fn writes_to(h: &Harness, what: &str) -> usize {
    h.server().data.lock().unwrap().chat.writes().iter().filter(|(_, path)| path.contains(what)).count()
}

/// A worker whose network can be cut: requests then go where nothing answers.
fn cuttable(rooms: Vec<ChatRoom>) -> (Harness, Arc<AtomicBool>) {
    let server = serving(rooms);
    let (down, cut) = (Arc::new(AtomicBool::new(false)), server.base.clone());
    let flag = down.clone();
    let connect: Connect = Arc::new(move || {
        let to = if flag.load(Ordering::SeqCst) { "http://127.0.0.1:1" } else { cut.as_str() };
        Some(Nextcloud::on(to).with_app_password(LOGIN, Secret(APP_PASSWORD.into())))
    });
    let base = server.base.clone();
    (harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana"), down)
}

#[test]
fn pinned_are_read_with_the_room() {
    let mut h = harness(vec![pinning(3, vec![2, 3]), room("def456", 1..=2)]);
    h.settle();
    h.take();
    // Opened: read and told, the most recently pinned first, with who wrote it.
    h.open("abc123", true);
    h.settle();
    let told = pinned(&h.take());
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].0, "abc123");
    assert_eq!(pinned_ids(&told[0].1), ["3", "2"]);
    assert_eq!((told[0].1[0].author.as_str(), told[0].1[0].excerpt.as_str()), ("bob", "m3"));
    assert_eq!(told[0].1[0].at, 1_793_600_001_000, "when it was pinned, in milliseconds");
    // A pin set from here: done, and the list read again.
    set(&mut h, ChatSetting::Pin { message: "1".into(), on: true });
    h.settle();
    let events = h.take();
    assert_eq!(settings_done(&events), [(ChatSetting::Pin { message: "1".into(), on: true }, Outcome::Done)]);
    assert_eq!(pinned(&events).iter().map(|(_, m)| pinned_ids(m)).collect::<Vec<_>>(), [["1", "3", "2"]]);
    // Unpinned.
    set(&mut h, ChatSetting::Pin { message: "3".into(), on: false });
    h.settle();
    assert_eq!(pinned(&h.take()).iter().map(|(_, m)| pinned_ids(m)).collect::<Vec<_>>(), [["1", "2"]]);
    // A message the server doesn't have: a refusal that stands, the room not taken for gone.
    set(&mut h, ChatSetting::Pin { message: "99".into(), on: true });
    h.settle();
    let events = h.take();
    assert_eq!(settings_done(&events), [(ChatSetting::Pin { message: "99".into(), on: true }, Outcome::Refused { code: 404 })]);
    assert!(!events.iter().any(|e| matches!(e, Event::Gone { .. })), "{events:?}");
    // Pinned elsewhere, as the next full listing says: the room open is read again.
    h.server().data.lock().unwrap().chat.rooms[0].pinned.push(3);
    h.pass_time(301);
    h.settle();
    assert_eq!(pinned(&h.take()).iter().map(|(_, m)| pinned_ids(m)).collect::<Vec<_>>(), [["3", "1", "2"]]);
    // Asked for a room not open that has none: told so, nothing asked.
    h.job(Job::Pinned { account: ACCOUNT.into(), room: "def456".into() });
    h.settle();
    assert_eq!(pinned(&h.take()), [("def456".to_string(), Vec::new())]);
    assert!(h.routes_matching("def456/share").is_empty());
    let shares: Vec<String> = h.server().calls().into_iter().map(|c| c.target).filter(|t| t.contains("/share")).collect();
    assert!(!shares.is_empty() && shares.iter().all(|t| t.contains("noStatusUpdate=1")), "{shares:?}");

    // A server without pinning: nothing is asked, none told.
    let server = serving(vec![pinning(3, vec![2])]);
    server.data.lock().unwrap().chat.features_off = vec!["pinned-messages"];
    let connect = connecting(&server);
    let base = server.base.clone();
    let mut h = harness_with(Store::memory(), Some(server), connect, Moved::new(), &base, "ana");
    h.settle();
    h.open("abc123", true);
    h.settle();
    assert_eq!(pinned(&h.take()), [("abc123".to_string(), Vec::new())]);
    assert!(h.routes_matching("/share").is_empty(), "{:?}", h.routes_matching("/share"));
}

#[test]
fn at_most_50_pinned_are_kept() {
    // The server gives 80: the 50 pinned last are kept, the newest first.
    let mut h = harness(vec![pinning(80, (1..=80).collect())]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    let told = pinned(&h.take());
    assert_eq!(told.len(), 1);
    let ids = pinned_ids(&told[0].1);
    assert_eq!(ids.len(), MAX_PINNED);
    assert_eq!((ids[0], ids[MAX_PINNED - 1]), ("80", "31"));

    // Read as hostile: an array or an object, each message once, none but comments of this room,
    // on one line and cut, at most 50 out of what may be many more.
    let mut many: serde_json::Map<String, serde_json::Value> = (1..=300_i64)
        .map(|i| {
            let m = json!({"id": i, "token": "abc123", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob\nthe\tbuilder",
                "timestamp": 1_793_000_000 + i, "message": format!("line one\nline two {i}"), "messageParameters": [], "systemMessage": "",
                "metaData": {"pinnedAt": 1_793_500_000 + i}});
            (i.to_string(), m)
        })
        .collect();
    many.insert("x".into(), json!({"id": 5, "message": "again", "timestamp": 1, "metaData": {"pinnedAt": 1_793_999_999}}));
    many.insert("y".into(), json!({"id": 7, "systemMessage": "message_pinned", "message": "x", "metaData": {"pinnedAt": 1_793_999_999}}));
    many.insert("z".into(), json!("not a message"));
    let body = serde_json::to_vec(&json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": many}})).unwrap();
    let kept = pinned_of(&body, "abc123").unwrap();
    assert!(kept.len() <= MAX_PINNED, "{}", kept.len());
    let mut ids: Vec<&str> = pinned_ids(&kept);
    ids.dedup();
    assert_eq!(ids.len(), kept.len(), "each once");
    assert!(kept.windows(2).all(|w| w[0].at >= w[1].at), "the newest first");
    assert!(kept.iter().all(|m| !m.excerpt.contains('\n') && !m.author.contains('\n') && m.excerpt.chars().count() <= 200));
    assert!(!ids.contains(&"7"), "a system message is never pinned");
    let body =
        serde_json::to_vec(&json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": [{"id": 4, "message": "hi", "timestamp": 2}]}}))
            .unwrap();
    assert_eq!(pinned_ids(&pinned_of(&body, "abc123").unwrap()), ["4"]);
    assert!(pinned_of(&body, "../x").unwrap().is_empty(), "a token that isn't one");
}

#[test]
fn a_private_reply_makes_no_room_before_send() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    assert_eq!(rooms_made(&h), 0);
    // Refused here, before anything is asked: no text, one too long, nobody, oneself, a user who
    // can't be, no local id.
    let long = "x".repeat(MAX_TEXT + 1);
    for (user, local, text) in
        [("bob", "p-1", ""), ("bob", "p-2", long.as_str()), ("", "p-3", "Hi"), (LOGIN, "p-4", "Hi"), ("bo/b", "p-5", "Hi"), ("bob", "", "Hi")]
    {
        privately(&mut h, user, local, text);
    }
    h.settle();
    assert_eq!(rooms_made(&h), 0, "nothing made before a text that goes");
    assert_eq!(writes_to(&h, "v4/room"), 0);
    let events = h.take();
    let done = privates(&events);
    assert_eq!(done.len(), 6, "{events:?}");
    assert!(done.iter().all(|(_, room, outcome)| room.is_none() && *outcome == Outcome::Refused { code: 0 }), "{done:?}");
    // Sent: the conversation of two is made now, and the text goes there.
    privately(&mut h, "bob", "p-6", "Hello in private");
    assert_eq!(rooms_made(&h), 1);
    h.settle();
    let done = privates(&h.take());
    assert_eq!(done.len(), 1);
    let (local, made, outcome) = done[0].clone();
    assert_eq!((local.as_str(), outcome), ("p-6", Outcome::Done));
    let made = made.unwrap();
    {
        let data = h.server().data.lock().unwrap();
        let dm = data.chat.rooms.iter().find(|r| r.token == made).unwrap();
        assert_eq!(dm.kind, 1);
        assert!(dm.messages.iter().any(|m| m.text == "Hello in private"), "{:?}", dm.messages.iter().map(|m| &m.text).collect::<Vec<_>>());
    }
    // Again: the same conversation, none made.
    privately(&mut h, "bob", "p-7", "Again");
    h.settle();
    assert_eq!(rooms_made(&h), 1);
    assert_eq!(privates(&h.take()), [("p-7".to_string(), Some(made), Outcome::Done)]);
}

#[test]
fn a_private_reply_goes_only_to_the_conversation_of_two_asked_for() {
    // The server answers with a conversation that isn't with the user asked for.
    let other = ChatRoom { peer: "bob".into(), ..ChatRoom::new("dm999999", "carol", 1) };
    let mut h = harness(vec![room("abc123", 1..=3), other]);
    h.settle();
    h.take();
    privately(&mut h, "bob", "p-1", "Only for Bob");
    h.settle();
    assert_eq!(privates(&h.take()), [("p-1".to_string(), None, Outcome::Refused { code: 0 })]);
    assert!(h.w.outbox.is_empty());
    assert!(h.server().data.lock().unwrap().chat.rooms.iter().all(|r| r.messages.iter().all(|m| m.text != "Only for Bob")));
}

#[test]
fn a_private_reply_offline_makes_nothing() {
    let (mut h, down) = cuttable(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    // Working offline: answered at once, nothing made, nothing kept to send.
    h.w.set_offline(true);
    privately(&mut h, "bob", "p-1", "Hello");
    assert_eq!(privates(&h.take()), [("p-1".to_string(), None, Outcome::Offline)]);
    h.w.set_offline(false);
    h.settle();
    assert_eq!(rooms_made(&h), 0);
    assert!(h.w.outbox.is_empty());
    // The network cut: the same.
    down.store(true, Ordering::SeqCst);
    privately(&mut h, "bob", "p-2", "Hello");
    assert_eq!(privates(&h.take()), [("p-2".to_string(), None, Outcome::Offline)]);
    down.store(false, Ordering::SeqCst);
    h.pass_time(600);
    h.settle();
    assert_eq!(rooms_made(&h), 0);
    assert!(h.w.outbox.is_empty());
}

#[test]
fn a_reminder_notice_is_due_and_set_here_is_kept() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let now = h.clock.unix();
    set(&mut h, ChatSetting::Remind { message: "1".into(), at: now + 3_600 });
    set(&mut h, ChatSetting::Remind { message: "2".into(), at: now + 7_200 });
    h.settle();
    let events = h.take();
    assert_eq!(settings_done(&events).iter().filter(|(_, o)| *o == Outcome::Done).count(), 2, "{events:?}");
    assert_eq!(reminders(&events), Some((vec![reminder("1", now + 3_600), reminder("2", now + 7_200)], Vec::new())));
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].reminders.len(), 2);
    // The second comes due: the server forgets it and says it; here it is due, no longer set.
    h.server().data.lock().unwrap().remind_now("abc123", 2);
    h.pass_time(300);
    h.settle();
    assert_eq!(reminders(&h.take()), Some((vec![reminder("1", now + 3_600)], vec![reminder("2", now + 7_200)])));
    // A new worker over the same copy: what was set here is told at once, the due once read.
    let (store, server, clock) = (h.store.clone(), h.server.clone(), h.clock.clone());
    drop(h);
    let connect = connecting(server.as_ref().unwrap());
    let base = server.as_ref().unwrap().base.clone();
    let mut h = harness_with(store, server, connect, clock, &base, "ana");
    assert_eq!(reminders(&h.take()), Some((vec![reminder("1", now + 3_600)], Vec::new())));
    h.settle();
    assert_eq!(reminders(&h.take()), Some((vec![reminder("1", now + 3_600)], vec![reminder("2", now + 7_200)])));
    // Set again for later: no longer due, set here again.
    let later = h.clock.unix() + 86_400;
    set(&mut h, ChatSetting::Remind { message: "2".into(), at: later });
    h.settle();
    assert_eq!(reminders(&h.take()), Some((vec![reminder("1", now + 3_600), reminder("2", later)], Vec::new())));
    // Taken off: no longer set, nor on the server.
    set(&mut h, ChatSetting::Remind { message: "1".into(), at: 0 });
    h.settle();
    assert_eq!(reminders(&h.take()).map(|(set, _)| set), Some(vec![reminder("2", later)]));
    assert!(h.server().data.lock().unwrap().chat.rooms[0].reminders.iter().all(|(m, _)| *m != 1));
}

#[test]
fn a_reminder_past_a_year_is_never_sent() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    let now = h.clock.unix();
    let far = now + 2 * 365 * 86_400;
    for at in [far, now + MAX_AHEAD + 1, now - 10, now] {
        set(&mut h, ChatSetting::Remind { message: "1".into(), at });
    }
    h.settle();
    let done = settings_done(&h.take());
    assert_eq!(done.len(), 4);
    assert!(done.iter().all(|(_, o)| *o == Outcome::Refused { code: 0 }), "{done:?}");
    assert_eq!(writes_to(&h, "reminder"), 0);
    // Within a year: sent.
    set(&mut h, ChatSetting::Remind { message: "1".into(), at: now + MAX_AHEAD });
    h.settle();
    assert_eq!(settings_done(&h.take()), [(ChatSetting::Remind { message: "1".into(), at: now + MAX_AHEAD }, Outcome::Done)]);

    // A record of the copy for that far, as if written before: dropped, never sent.
    let (store, server) = (Store::memory(), serving(vec![room("abc123", 1..=3)]));
    let base = server.base.clone();
    let (copy, _) = Copy::open(store.clone(), &Identity { base: base.clone(), user: "ana".into() }).unwrap();
    let s = ChatSetting::Remind { message: "2".into(), at: far };
    let record = json!({ format!("abc123/{}", s.key()): {"room": "abc123", "setting": serde_json::to_value(&s).unwrap()} });
    copy.write(&[("pending-settings.json".into(), serde_json::to_vec(&record).unwrap())]).unwrap();
    drop(copy);
    let connect = connecting(&server);
    let mut h = harness_with(store, Some(server), connect, Moved::new(), &base, "ana");
    h.settle();
    assert_eq!(writes_to(&h, "reminder"), 0);
    assert_eq!(settings_done(&h.take()), [(s, Outcome::Refused { code: 0 })]);
    assert!(h.w.pending.is_empty());
}

/// Found in the final review (B5): a reminder kept to send (set offline) whose time has passed
/// by the time it can go is dropped, refused, never sent: the server would ring it at once, or
/// keep a reminder for a time gone. One taken off (at 0) still goes.
#[test]
fn a_reminder_whose_time_passed_while_kept_is_never_sent() {
    let (store, server) = (Store::memory(), serving(vec![room("abc123", 1..=3)]));
    let base = server.base.clone();
    let (copy, _) = Copy::open(store.clone(), &Identity { base: base.clone(), user: "ana".into() }).unwrap();
    let clock = Moved::new();
    let now = clock.unix();
    let past = ChatSetting::Remind { message: "2".into(), at: now - 60 };
    let off = ChatSetting::Remind { message: "3".into(), at: 0 };
    let record = |s: &ChatSetting| (format!("abc123/{}", s.key()), json!({"room": "abc123", "setting": serde_json::to_value(s).unwrap()}));
    let records: serde_json::Map<String, serde_json::Value> = [record(&past), record(&off)].into_iter().collect();
    copy.write(&[("pending-settings.json".into(), serde_json::to_vec(&records).unwrap())]).unwrap();
    drop(copy);
    let connect = connecting(&server);
    let mut h = harness_with(store, Some(server), connect, clock, &base, "ana");
    h.settle();
    let done = settings_done(&h.take());
    assert!(done.contains(&(past, Outcome::Refused { code: 0 })), "{done:?}");
    assert_eq!(done.len(), 2, "{done:?}");
    assert!(h.server().data.lock().unwrap().chat.rooms[0].reminders.iter().all(|(id, _)| *id != 2), "never sent");
    assert!(h.w.pending.is_empty());
}

#[test]
fn a_reminder_notice_is_read_with_or_without_its_message() {
    let note = |object: &str| {
        let body = json!({"ocs": {"meta": {"status": "ok", "statuscode": 200}, "data": [{
            "notification_id": 7, "app": "spreed", "datetime": "2026-11-03T10:00:00+00:00", "object_type": "reminder",
            "object_id": object, "subject": "reminder", "subjectRichParameters": {}, "shouldNotify": true}]}});
        notes_of(&serde_json::to_vec(&body).unwrap()).unwrap()
    };
    let read = note("abc123/2");
    assert_eq!(read.len(), 1);
    assert_eq!((read[0].token.as_str(), read[0].kind.clone(), read[0].at), ("abc123", NoteKind::Reminder { message: 2 }, 1_793_700_000));
    // A conversation kept private names the room alone.
    assert_eq!(note("abc123").first().map(|n| n.kind.clone()), Some(NoteKind::Reminder { message: 0 }));
    for bad in ["abc123/x", "abc123/0", "abc123/-2", "../x/2", ""] {
        assert!(note(bad).is_empty(), "{bad}");
    }
}

#[test]
fn pins_reminders_and_private_replies_log_neither_name_nor_token_nor_text() {
    let tap = crate::fakes::logs::tap(|l| l.contains("zq7x9k2m") || l.contains("Zebrafish") || l.contains("dm0000") || l.contains("talk:"));
    let room = ChatRoom {
        participant_type: 1,
        pinned: vec![1],
        messages: vec![Message::said(1, "bob", "Zebrafish secrets")],
        ..ChatRoom::new("zq7x9k2m", "Zebrafish plans", 2)
    };
    let mut h = harness(vec![room]);
    h.settle();
    h.open("zq7x9k2m", true);
    h.settle();
    let now = h.clock.unix();
    h.job(Job::Setting { account: ACCOUNT.into(), room: "zq7x9k2m".into(), setting: ChatSetting::Remind { message: "1".into(), at: now + 60 } });
    h.job(Job::Setting {
        account: ACCOUNT.into(),
        room: "zq7x9k2m".into(),
        setting: ChatSetting::Remind { message: "1".into(), at: now + MAX_AHEAD * 2 },
    });
    privately(&mut h, "Zebrafish", "p-1", "Zebrafish words");
    privately(&mut h, "bob", "p-2", "Zebrafish words");
    h.settle();
    let lines = tap.lines();
    let told: Vec<&String> = lines.iter().filter(|l| l.contains("zq7x9k2m") || l.contains("Zebrafish") || l.contains("dm0000")).collect();
    assert!(told.is_empty(), "{told:?}");
}
