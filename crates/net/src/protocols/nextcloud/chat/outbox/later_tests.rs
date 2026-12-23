// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Messages sent later, on the fake server.

use quatrelle_model::pim::talk::{Event, Job, LATERS_MAX, LaterError, NewLater, Place, RoomRule, TalkLater};
use quatrelle_model::pim::teams::QUOTE_CHARS;
use serde_json::{Value, json};

use super::super::worker_tests::{ACCOUNT, Harness, harness, room};
use super::laters_of;
use crate::fake_nextcloud::{ChatRoom, FakeLater, Scheduling};

/// The test's clock at its start, and a time ahead of it.
const NOW: i64 = 1_793_000_000;
const AT: i64 = NOW + 3_600;
const ROOM: &str = "abc123";

fn settled(rooms: Vec<ChatRoom>) -> Harness {
    let mut h = harness(rooms);
    h.settle();
    h.take();
    h
}

fn with(laters: Vec<FakeLater>) -> Harness {
    settled(vec![ChatRoom { laters, ..room(ROOM, 1..=3) }])
}

fn later(text: &str, at: i64) -> NewLater {
    NewLater { text: text.into(), at, ..NewLater::default() }
}

fn scheduling(h: &Harness, set: impl FnOnce(&mut Scheduling)) {
    set(&mut h.server().data.lock().unwrap().chat.scheduling);
}

/// What the server keeps to send in the room.
fn kept(h: &Harness) -> Vec<FakeLater> {
    h.server().data.lock().unwrap().chat.rooms[0].laters.clone()
}

fn texts(list: &[TalkLater]) -> Vec<&str> {
    list.iter().map(|l| l.text.as_str()).collect()
}

/// The writes asked of the server about scheduled messages.
fn writes(h: &Harness) -> usize {
    h.server().routes().iter().filter(|r| r.contains("/schedule") && !r.starts_with("GET")).count()
}

/// How the write `ask` went and the list told after it.
fn told(h: &Harness, ask: u64) -> (Option<LaterError>, Result<Vec<TalkLater>, LaterError>) {
    let events = h.take();
    let done = events.iter().position(|e| matches!(e, Event::LaterDone { ask: a, .. } if *a == ask));
    let read = events.iter().position(|e| matches!(e, Event::LatersRead { ask: a, .. } if *a == ask));
    assert!(done.is_some() && done < read, "{events:?}");
    let error = events.iter().find_map(|e| match e {
        Event::LaterDone { ask: a, error, .. } if *a == ask => Some(*error),
        _ => None,
    });
    let list = events.into_iter().find_map(|e| match e {
        Event::LatersRead { ask: a, result, .. } if a == ask => Some(result),
        _ => None,
    });
    (error.unwrap(), list.unwrap())
}

fn make(h: &mut Harness, ask: u64, later: NewLater) -> (Option<LaterError>, Result<Vec<TalkLater>, LaterError>) {
    h.job(Job::MakeLater { account: ACCOUNT.into(), room: ROOM.into(), ask, later });
    told(h, ask)
}

fn change(h: &mut Harness, ask: u64, id: &str, later: NewLater) -> (Option<LaterError>, Result<Vec<TalkLater>, LaterError>) {
    h.job(Job::ChangeLater { account: ACCOUNT.into(), room: ROOM.into(), ask, id: id.into(), later });
    told(h, ask)
}

fn drop_it(h: &mut Harness, ask: u64, id: &str) -> (Option<LaterError>, Result<Vec<TalkLater>, LaterError>) {
    h.job(Job::DropLater { account: ACCOUNT.into(), room: ROOM.into(), ask, id: id.into() });
    told(h, ask)
}

fn read(h: &mut Harness, ask: u64) -> Result<Vec<TalkLater>, LaterError> {
    h.job(Job::Laters { account: ACCOUNT.into(), room: ROOM.into(), ask });
    let said = h.take().into_iter().find_map(|e| match e {
        Event::LatersRead { ask: a, result, .. } if a == ask => Some(result),
        _ => None,
    });
    said.unwrap()
}

/// Whatever is asked of a scheduled message gets its answer, then the list's: the window never waits
/// for nothing.
#[test]
fn what_is_asked_of_scheduled_messages_is_always_answered() {
    let mut h = with(vec![FakeLater::new("7", "Hello", AT)]);
    assert_eq!(texts(&read(&mut h, 1).unwrap()), ["Hello"]);
    let before = writes(&h);
    // What can't be asked is refused here: a time past or too far, no words, an id that isn't one.
    for (ask, wrong, why) in [
        (2, later("Hello", NOW), LaterError::Time),
        (3, later("Hello", NOW + 400 * 86_400), LaterError::Time),
        (4, later(" \n", AT), LaterError::Refused { status: 0 }),
        (5, NewLater { place: Place::answering(Some(-1)), ..later("Hello", AT) }, LaterError::Refused { status: 0 }),
        (6, later(&"a".repeat(40_000), AT), LaterError::TooLong),
    ] {
        assert_eq!(make(&mut h, ask, wrong).0, Some(why), "{ask}");
    }
    for (ask, id) in ["../7", "", "7/8", "7?x=1", "-7", "123456789012345678901"].into_iter().enumerate() {
        let ask = 10 + 2 * u64::try_from(ask).unwrap();
        assert_eq!(change(&mut h, ask, id, later("Hello", AT)).0, Some(LaterError::Gone), "{id:?}");
        let (error, list) = drop_it(&mut h, ask + 1, id);
        assert_eq!((error, texts(&list.unwrap())), (Some(LaterError::Gone), vec!["Hello"]), "{id:?}");
    }
    assert_eq!(writes(&h), before, "{:?}", h.server().routes());
    // A room that isn't one.
    h.job(Job::DropLater { account: ACCOUNT.into(), room: "../x".into(), ask: 90, id: "7".into() });
    assert_eq!(told(&h, 90), (Some(LaterError::Gone), Err(LaterError::Gone)));
}

#[test]
fn a_message_is_scheduled_changed_and_deleted() {
    let mut h = with(Vec::new());
    let place = Place { reply_to: Some(2), silent: true, ..Place::default() };
    let (error, list) = make(&mut h, 1, NewLater { place, ..later("Hello @\"bruno\"", AT) });
    let list = list.unwrap();
    assert_eq!((error, list.len()), (None, 1));
    let one = &list[0];
    assert_eq!((one.text.as_str(), one.at, one.silent, one.failed, one.thread), ("Hello @\"bruno\"", AT, true, false, None));
    assert_eq!(one.answers.as_deref(), Some("m2"));
    assert_eq!(one.id, "7277186123456789001", "whole: longer than a number a double holds");
    // Changed: its words, its time and whether it notifies; what it answers stays.
    let id = one.id.clone();
    let (error, list) = change(&mut h, 2, &id, later("Good morning", AT + 60));
    let list = list.unwrap();
    assert_eq!(error, None);
    assert_eq!((list[0].text.as_str(), list[0].at, list[0].silent, list[0].answers.as_deref()), ("Good morning", AT + 60, false, Some("m2")));
    // Another one, sooner, comes first; in a thread, or beginning one.
    let place = Place { thread: Some(5), ..Place::default() };
    assert_eq!(texts(&make(&mut h, 3, NewLater { place, ..later("Sooner", AT) }).1.unwrap()), ["Sooner", "Good morning"]);
    let place = Place { title: Some("Roof".into()), ..Place::default() };
    assert_eq!(make(&mut h, 4, NewLater { place, ..later("Roof first", AT) }).0, None);
    let on_server = kept(&h);
    assert_eq!((on_server[1].thread, on_server[1].title.as_str(), on_server[2].thread, on_server[2].title.as_str()), (5, "", 0, "Roof"));
    let (error, list) = drop_it(&mut h, 5, &id);
    assert_eq!((error, texts(&list.unwrap())), (None, vec!["Sooner", "Roof first"]));
    assert_eq!(drop_it(&mut h, 6, &id).0, Some(LaterError::Gone), "it is no longer there");
    assert_eq!(change(&mut h, 7, &id, later("Again", AT)).0, Some(LaterError::Gone));
}

/// The room says how many there are as soon as the list does: the server's list of rooms may say
/// it minutes later, or only that there are some.
#[test]
fn the_room_says_how_many_wait() {
    let mut h = with(Vec::new());
    let said = |h: &Harness| {
        h.take().into_iter().rev().find_map(|e| match e {
            Event::Rooms { rooms, .. } => rooms.iter().find(|r| r.token == ROOM).map(|r| r.scheduled),
            _ => None,
        })
    };
    h.job(Job::MakeLater { account: ACCOUNT.into(), room: ROOM.into(), ask: 1, later: later("Hello", AT) });
    assert_eq!(said(&h), Some(1));
    h.job(Job::Laters { account: ACCOUNT.into(), room: ROOM.into(), ask: 2 });
    assert_eq!(said(&h), None, "nothing new to say");
    let id = kept(&h)[0].id.clone();
    h.job(Job::DropLater { account: ACCOUNT.into(), room: ROOM.into(), ask: 3, id });
    assert_eq!(said(&h), Some(0));
}

/// The answer to a making is lost, the message made: the list tells, and it isn't made again.
#[test]
fn a_making_whose_answer_was_lost_is_found_in_the_list() {
    // One of the same words at the same time was there already: it is not the one just asked for.
    let mut h = with(vec![FakeLater::new("7", "Hello", AT)]);
    scheduling(&h, |s| s.lose_next = true);
    let (error, list) = make(&mut h, 1, later("Hello ", AT));
    assert_eq!((error, list.unwrap().len()), (None, 2));
    // A proxy's page in place of the answer is no answer either.
    for status in [500, 502, 503, 504] {
        scheduling(&h, |s| s.done_but_says = Some(status));
        assert_eq!(make(&mut h, u64::from(status), later(&format!("Done {status}"), AT)).0, None);
    }
    assert_eq!((kept(&h).len(), writes(&h)), (6, 5));
}

/// The answer is lost and the message isn't in the list: it is said, never asked again on its own.
#[test]
fn a_making_nobody_can_tell_of_is_said_and_not_made_again() {
    let mut h = with(vec![FakeLater::new("7", "Hello", AT)]);
    scheduling(&h, |s| s.drop_next = true);
    let (error, list) = make(&mut h, 1, later("Hello", AT));
    assert_eq!((error, list.unwrap().len()), (Some(LaterError::MaybeMade), 1), "the one of before doesn't stand for it");
    h.pass_time(400);
    h.settle();
    assert_eq!((kept(&h).len(), writes(&h)), (1, 1));
    // Asked again by the user, it is made: the server never had it.
    assert_eq!(make(&mut h, 2, later("Hello", AT)).0, None);
    assert_eq!(kept(&h).len(), 2);
    // That ends it: the same asked for once more is another message.
    assert_eq!(make(&mut h, 3, later("Hello", AT)).0, None);
    assert_eq!(kept(&h).len(), 3);
}

/// The answer lost, and in the list a message that wasn't there, of that time and of other words: a
/// server that writes them its own way, or one made elsewhere. It is said that it may be it, and asked
/// for again it isn't made before that was said with the list in hand.
#[test]
fn a_message_in_other_words_may_be_the_one_asked_for() {
    let mut h = with(vec![FakeLater::new("7", "Bye", AT)]);
    scheduling(&h, |s| (s.lose_next, s.rewrites) = (true, true));
    for ask in [1, 2] {
        let (error, list) = make(&mut h, ask, later("Hello", AT));
        assert_eq!((error, texts(&list.unwrap())), (Some(LaterError::MaybeMade), vec!["Bye", "HELLO"]), "{ask}");
        assert_eq!(writes(&h), 1, "{ask}");
    }
    // Asked for once more all the same, it is.
    assert_eq!(make(&mut h, 3, later("Hello", AT)).0, None);
    assert_eq!((kept(&h).len(), writes(&h)), (3, 2));
}

/// The rooms' word on how many wait (a flag, or one that isn't in the list) and the list's own don't
/// answer each other for ever: once read, the list's stands until the rooms say something else.
#[test]
fn what_the_rooms_say_and_what_the_list_has_do_not_answer_each_other() {
    let told = |h: &Harness| -> Vec<u32> {
        let rooms = h.take().into_iter().filter_map(|e| if let Event::Rooms { rooms, .. } = e { Some(rooms) } else { None }).flatten();
        rooms.filter(|r| r.token == ROOM).map(|r| r.scheduled).collect()
    };
    for (says, then, next) in [(json!(5), json!(6), 6), (json!(true), json!(false), 0)] {
        let laters = vec![FakeLater::new("7", "Hello", AT + 86_400), FakeLater::new("8", "Bye", AT + 86_400)];
        let mut h = settled(vec![ChatRoom { laters, scheduled_says: Some(says.clone()), ..room(ROOM, 1..=3) }]);
        assert_eq!(read(&mut h, 1).unwrap().len(), 2);
        for _ in 0..4 {
            h.pass_time(301);
            h.settle();
        }
        let said = told(&h);
        assert!(!said.is_empty() && said.iter().all(|n| *n == 2), "{says}: {said:?}");
        // A room read alone says the same.
        h.server().data.lock().unwrap().chat.rooms[0].participant_type = 1;
        h.job(Job::Rule { account: ACCOUNT.into(), room: ROOM.into(), ask: 2, rule: RoomRule::Expire(3_600) });
        h.pass_time(301);
        h.settle();
        h.job(Job::Rule { account: ACCOUNT.into(), room: ROOM.into(), ask: 3, rule: RoomRule::Expire(28_800) });
        let said = told(&h);
        assert!(!said.is_empty() && said.iter().all(|n| *n == 2), "{says}: {said:?}");
        // They say something else: one was scheduled, or went, elsewhere.
        h.server().data.lock().unwrap().chat.rooms[0].scheduled_says = Some(then);
        h.pass_time(301);
        h.settle();
        assert_eq!(told(&h).last(), Some(&next));
    }
}

/// Neither the answer nor the list comes: it may be there. Asked for again by the user, it is found
/// and not made a second time.
#[test]
fn asked_for_again_after_a_lost_answer_it_is_not_made_twice() {
    let mut h = with(Vec::new());
    scheduling(&h, |s| (s.lose_next, s.lists_left) = (true, Some(1)));
    assert_eq!(make(&mut h, 1, later("Hello", AT)), (Some(LaterError::MaybeMade), Err(LaterError::Offline)));
    assert_eq!(kept(&h).len(), 1);
    scheduling(&h, |s| s.lists_left = None);
    h.pass_time(60);
    h.take();
    let (error, list) = make(&mut h, 2, later("Hello", AT));
    assert_eq!((error, list.unwrap().len()), (None, 1));
    assert_eq!((kept(&h).len(), writes(&h)), (1, 1));
    // That was that one: the same asked for once more is another message.
    assert_eq!(make(&mut h, 3, later("Hello", AT)).0, None);
    assert_eq!(kept(&h).len(), 2);
}

/// What is there before can't be read: nothing is asked, or a lost answer couldn't be told.
#[test]
fn nothing_is_made_when_the_list_cannot_be_read_first() {
    let mut h = with(Vec::new());
    scheduling(&h, |s| s.lists_left = Some(0));
    assert_eq!(make(&mut h, 1, later("Hello", AT)).0, Some(LaterError::Offline));
    assert_eq!((kept(&h).len(), writes(&h)), (0, 0));
}

#[test]
fn a_change_or_a_deletion_whose_answer_was_lost_is_told_by_the_list() {
    let mut h = with(vec![FakeLater::new("7", "Hello", AT), FakeLater::new("8", "Bye", AT)]);
    read(&mut h, 1).unwrap();
    scheduling(&h, |s| s.lose_next = true);
    assert_eq!(change(&mut h, 2, "7", later("Good morning", AT + 60)).0, None);
    scheduling(&h, |s| s.drop_next = true);
    assert_eq!(change(&mut h, 3, "7", later("Good evening", AT + 90)).0, Some(LaterError::Offline));
    assert_eq!((kept(&h)[0].text.as_str(), kept(&h)[0].at), ("Good morning", AT + 60));
    scheduling(&h, |s| s.lose_next = true);
    assert_eq!(drop_it(&mut h, 4, "7").0, None);
    scheduling(&h, |s| s.drop_next = true);
    let (error, list) = drop_it(&mut h, 5, "8");
    assert_eq!((error, texts(&list.unwrap())), (Some(LaterError::Offline), vec!["Bye"]));
}

/// A deletion without an answer, of a message whose time has come: it isn't in the list, but it may
/// have been sent. It isn't said to be deleted.
#[test]
fn a_message_that_may_have_gone_is_not_said_to_be_deleted() {
    let mut h = with(vec![FakeLater::new("7", "Hello", NOW + 30)]);
    read(&mut h, 1).unwrap();
    h.advance(31);
    scheduling(&h, |s| s.lose_next = true);
    assert_eq!(drop_it(&mut h, 2, "7"), (Some(LaterError::Gone), Ok(Vec::new())));
}

#[test]
fn a_refusal_is_said_by_what_the_server_means() {
    let mut h = with(vec![FakeLater::new("7", "Hello", AT)]);
    for (ask, status, word, why) in [
        (1, 400, "send-at", LaterError::Time),
        (2, 400, "reply-to", LaterError::Refused { status: 400 }),
        (3, 403, "", LaterError::Refused { status: 403 }),
        (4, 404, "actor", LaterError::Gone),
        (5, 413, "", LaterError::TooLong),
    ] {
        // Straight to the write: what is refused next is the first call after the list.
        h.server().data.lock().unwrap().chat.scheduling.refuse_next = Some((status, word));
        assert_eq!(change(&mut h, ask, "7", later("Changed", AT)).0, Some(why), "{status} {word}");
    }
    assert_eq!(kept(&h)[0].text, "Hello");
    // Its own limits: an answer to a message that isn't there, words longer than it takes.
    let nowhere = NewLater { place: Place::answering(Some(99)), ..later("Hello", AT) };
    assert_eq!(make(&mut h, 6, nowhere).0, Some(LaterError::Refused { status: 400 }));
    h.server().data.lock().unwrap().chat.max_length = 5;
    let before = writes(&h);
    assert_eq!(make(&mut h, 7, later("Longer", AT)).0, Some(LaterError::TooLong));
    assert_eq!(writes(&h), before, "the server says how long a message may be");
}

/// A server without them, a room of another server, no network: refused, nothing asked, nothing kept
/// for another time.
#[test]
fn nothing_is_asked_where_it_cannot_be() {
    let refused = LaterError::Refused { status: 0 };
    let mut h = with(Vec::new());
    h.server().data.lock().unwrap().chat.features_off = vec!["scheduled-messages"];
    assert_eq!(make(&mut h, 1, later("Hello", AT)).0, Some(refused));
    h.server().data.lock().unwrap().chat.features_off.clear();
    h.w.set_offline(true);
    assert_eq!(make(&mut h, 2, later("Hello", AT)), (Some(LaterError::Offline), Err(LaterError::Offline)));
    assert_eq!(change(&mut h, 3, "7", later("Hello", AT)).0, Some(LaterError::Offline));
    h.w.set_offline(false);
    h.settle();
    assert_eq!((kept(&h).len(), writes(&h)), (0, 0), "nothing waited for the network");
    let mut away = settled(vec![ChatRoom { remote: "https://cloud.example.org".into(), ..room(ROOM, 1..=3) }]);
    assert_eq!(make(&mut away, 1, later("Hello", AT)), (Some(refused), Err(refused)));
    assert!(away.routes_matching("/schedule").is_empty());
}

/// The room is left while a message is asked for: an answer, and the room isn't said again.
#[test]
fn a_room_left_meanwhile_is_an_answer() {
    let mut h = with(vec![FakeLater::new("7", "Hello", AT)]);
    h.server().data.lock().unwrap().chat.rooms[0].gone = true;
    assert_eq!(drop_it(&mut h, 1, "7"), (Some(LaterError::Gone), Err(LaterError::Gone)));
    assert_eq!(make(&mut h, 2, later("Hello", AT)).0, Some(LaterError::Gone));
}

/// The server sends them late: the list is read again a while after the time of one, by itself,
/// once; what stays there as not sent is said so, though it went.
#[test]
fn the_list_is_read_again_after_a_message_was_to_go() {
    let mut h = with(vec![FakeLater::new("7", "Hello", NOW + 600), FakeLater::new("8", "Tomorrow", NOW + 86_400)]);
    read(&mut h, 1).unwrap();
    let asked = |h: &Harness| h.routes_matching("/schedule").len();
    let before = asked(&h);
    h.pass_time(700);
    h.settle();
    assert_eq!(asked(&h), before, "not yet");
    h.server().data.lock().unwrap().chat.send_laters(ROOM, NOW + 700, true);
    h.take();
    h.pass_time(120);
    h.settle();
    let lists: Vec<Vec<TalkLater>> = h
        .take()
        .into_iter()
        .filter_map(|e| match e {
            Event::LatersRead { ask: 0, result, .. } => result.ok(),
            _ => None,
        })
        .collect();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].iter().map(|l| (l.text.as_str(), l.failed)).collect::<Vec<_>>(), [("Hello", true), ("Tomorrow", false)]);
    assert!(h.server().data.lock().unwrap().chat.rooms[0].messages.iter().any(|m| m.text == "Hello"), "it went all the same");
    let once = asked(&h);
    h.pass_time(1_200);
    h.settle();
    assert_eq!(asked(&h), once, "not again before the next one");
}

/// By the server's clock: this computer's may be hours off.
#[test]
fn a_time_ahead_is_ahead_on_the_server() {
    let mut h = with(Vec::new());
    h.server().data.lock().unwrap().date = Some(NOW + 7_200);
    h.pass_time(31);
    h.settle();
    h.take();
    let before = writes(&h);
    assert_eq!(make(&mut h, 1, later("Hello", NOW + 3_600)).0, Some(LaterError::Time));
    assert_eq!(writes(&h), before);
    assert_eq!(make(&mut h, 2, later("Hello", NOW + 10_800)).0, None);
}

fn answer(list: Value) -> Vec<u8> {
    json!({"ocs": {"meta": {}, "data": list}}).to_string().into_bytes()
}

#[test]
fn the_list_is_read_as_hostile() {
    let one = |id: Value, at: Value| json!({"id": id, "message": "Hello", "sendAt": at, "originalSendAt": null});
    let list = laters_of(&answer(json!([
        one(json!("9"), json!(300)),
        one(json!(u64::MAX), json!(200)),
        one(json!("../7"), json!(1)),
        one(json!(-7), json!(1)),
        one(json!(7.5), json!(1)),
        one(json!(null), json!(1)),
        one(json!("9"), json!(100)),
        one(json!("10"), json!(-5)),
        one(json!("11"), json!(i64::MAX)),
        "a word",
        null,
        {"message": "No id", "sendAt": 5},
    ])))
    .unwrap();
    let read: Vec<(&str, i64)> = list.iter().map(|l| (l.id.as_str(), l.at)).collect();
    assert_eq!(read, [("10", 0), ("18446744073709551615", 200), ("9", 300), ("11", 253_402_300_799)]);
    // The other fields are what they can be.
    let odd = laters_of(&answer(json!({"3": {
        "id": "3", "message": ["x"], "sendAt": "soon", "silent": "yes", "threadId": -4, "originalSendAt": 12,
        "parent": {"id": 2, "message": format!("a\nb{}", "c".repeat(5_000)), "messageType": "comment"},
    }})))
    .unwrap();
    assert_eq!((odd[0].text.as_str(), odd[0].at, odd[0].silent, odd[0].thread, odd[0].failed), ("", 0, false, None, true));
    assert!(odd[0].answers.as_ref().is_some_and(|a| a.chars().count() <= QUOTE_CHARS && !a.contains('\n')));
    let many: Vec<Value> = (1..=500).rev().map(|n| one(json!(n.to_string()), json!(n))).collect();
    let many = laters_of(&answer(json!(many))).unwrap();
    assert_eq!((many.len(), many[0].id.as_str()), (LATERS_MAX, "1"), "the soonest are kept");
    for bad in [&b""[..], b"[]", b"{\"ocs\":{\"data\":7}}", b"\xff"] {
        assert!(laters_of(bad).is_err());
    }
}

/// A list too long to be read whole isn't read.
#[test]
fn a_list_too_long_is_not_read() {
    let mut h = with((1..60).map(|n| FakeLater::new(&n.to_string(), &"a".repeat(30_000), AT)).collect());
    assert!(read(&mut h, 1).is_err());
    assert!(make(&mut h, 2, later("Hello", AT)).0.is_some());
    assert_eq!(writes(&h), 0);
}
