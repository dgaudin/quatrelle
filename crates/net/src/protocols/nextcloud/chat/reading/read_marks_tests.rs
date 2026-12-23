// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How far the others have read a room: said by the list of rooms (`lastCommonReadMessage`) and by
//! the header of a chat answer (`X-Chat-Last-Common-Read`); the room told again when it moves
//! forward, never backward, and the value bounded. And the user's own mark: never sent backward.

use quatrelle_model::pim::talk::{Event, Job, Place, RoomRule, TalkRoom};
use quatrelle_model::pim::teams::ChatSetting;

use super::super::rooms::{common_read_of, rooms_of};
use super::super::worker_tests::{ACCOUNT, Harness, harness, room};
use crate::fake_nextcloud::{ChatRoom, Message};

fn told(events: &[Event]) -> Vec<i64> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Rooms { rooms, .. } => Some(rooms.iter().map(|r: &TalkRoom| r.last_common_read)),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn the_value_is_a_whole_number_bounded_below() {
    let value = |v: serde_json::Value| common_read_of(Some(&v));
    assert_eq!(common_read_of(None), 0);
    assert_eq!(value(serde_json::json!(42)), 42);
    assert_eq!(value(serde_json::json!(-5)), 0);
    assert_eq!(value(serde_json::json!("17")), 17);
    assert_eq!(value(serde_json::json!("-3")), 0);
    assert_eq!(value(serde_json::json!("many")), 0);
    assert_eq!(value(serde_json::json!(null)), 0);
    assert_eq!(value(serde_json::json!(1.5)), 0);
    assert_eq!(value(serde_json::json!(u64::MAX)), i64::MAX);
}

#[test]
fn a_room_of_the_list_says_how_far_the_others_read() {
    let body = |extra: &str| format!(r#"{{"ocs":{{"meta":{{}},"data":[{{"token":"abc","type":2,"name":"n"{extra}}}]}}}}"#);
    assert_eq!(rooms_of(body(r#","lastCommonReadMessage":12"#).as_bytes()).unwrap()[0].last_common_read, 12);
    assert_eq!(rooms_of(body(r#","lastCommonReadMessage":-1"#).as_bytes()).unwrap()[0].last_common_read, 0);
    assert_eq!(rooms_of(body("").as_bytes()).unwrap()[0].last_common_read, 0);
}

#[test]
fn a_chat_answers_header_moves_the_rooms_mark_forward_only() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.open("abc123", true);
    h.settle();
    h.take();
    let mut data = h.server().data.lock().unwrap();
    data.chat.rooms[0].common_read = 3;
    data.chat.rooms[0].messages.push(Message::said(4, "bob", "Now"));
    drop(data);
    h.advance(2);
    h.settle();
    assert_eq!(told(&h.take()).last(), Some(&3));
    // A lower value later says nothing.
    let mut data = h.server().data.lock().unwrap();
    data.chat.rooms[0].common_read = 1;
    data.chat.rooms[0].messages.push(Message::said(5, "bob", "Later"));
    drop(data);
    h.advance(2);
    h.settle();
    assert!(told(&h.take()).iter().all(|n| *n >= 3));
}

/// A mark under the one the server has for the room (a window opened at an old message, an
/// agent's `talk.markRead`) isn't sent: Talk would take it and make the newer messages unread
/// again, here and on the user's other devices. One past it is sent.
#[test]
fn the_users_own_mark_is_never_sent_backward() {
    let mut read = room("abc123", 1..=10);
    read.last_read = 8;
    let mut h = harness(vec![read]);
    h.settle();
    h.take();
    let mark = |last| Job::MarkRead { account: ACCOUNT.into(), room: "abc123".into(), last };
    h.job(mark(3));
    h.settle();
    assert!(h.routes_matching("/read").is_empty(), "{:?}", h.server().routes());
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].last_read, 8);
    h.job(mark(10));
    h.settle();
    assert_eq!(h.routes_matching("/read").len(), 1);
    assert_eq!(h.server().data.lock().unwrap().chat.rooms[0].last_read, 10);
}

fn counted(events: &[Event]) -> Option<Option<bool>> {
    let rooms = events.iter().filter_map(|e| if let Event::Rooms { rooms, .. } = e { Some(rooms) } else { None });
    rooms.flatten().last().map(|r| r.others_counted)
}

/// Talk's mark counts only those who share how far they read, the user among them: one under the
/// user's own reading is someone else's, one at it proves nothing.
#[test]
fn a_mark_under_the_users_own_reading_is_someone_elses() {
    let mut read = room("abc123", 1..=10);
    (read.last_read, read.common_read) = (10, 10);
    let mut h = harness(vec![read]);
    h.settle();
    assert_eq!(counted(&h.take()), Some(None), "at the user's own: nothing proves it");
    h.server().data.lock().unwrap().chat.rooms[0].common_read = 7;
    h.advance(301);
    h.settle();
    assert_eq!(counted(&h.take()), Some(Some(true)));
    // The other caught up: still known, and after a restart too.
    h.server().data.lock().unwrap().chat.rooms[0].common_read = 10;
    h.advance(301);
    h.settle();
    assert_eq!(counted(&h.take()), Some(Some(true)));
    assert_eq!(h.w.rooms["abc123"].room.others_counted, Some(true));
}

/// A message everyone "has read" as it is made: nobody but the user is counted. The others keep
/// it to themselves, and nothing may be said of them.
#[test]
fn a_message_read_by_all_as_it_is_made_says_nobody_else_is_counted() {
    let mut read = room("abc123", 1..=10);
    (read.last_read, read.common_read) = (10, 7);
    let mut h = harness(vec![read]);
    h.settle();
    assert_eq!(counted(&h.take()), Some(Some(true)));
    let send =
        |local: &str| Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: local.into(), text: "Hi".into(), place: Place::default() };
    h.job(send("a"));
    h.settle();
    assert_eq!(h.w.rooms["abc123"].room.others_counted, Some(true), "the other hasn't read it: counted");
    h.server().data.lock().unwrap().chat.rooms[0].read_alone = true;
    h.job(send("b"));
    h.settle();
    assert_eq!(h.w.rooms["abc123"].room.others_counted, Some(false));
    assert_eq!(counted(&h.take()), Some(Some(false)), "and told");
}

/// A setting changed, or refused and the room read again: the server says nothing there of who is
/// counted, and what is known of it stays.
#[test]
fn a_room_said_again_keeps_who_is_counted() {
    let mut alone = room("abc123", 1..=10);
    (alone.last_read, alone.common_read, alone.read_alone, alone.participant_type) = (10, 10, true, 1);
    let mut h = harness(vec![alone]);
    h.settle();
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "a".into(), text: "Hi".into(), place: Place::default() });
    h.settle();
    h.take();
    h.job(Job::Rule { account: ACCOUNT.into(), room: "abc123".into(), ask: 1, rule: RoomRule::Expire(3_600) });
    assert_eq!(counted(&h.take()), Some(Some(false)), "nobody but the user, as before");
    h.server().data.lock().unwrap().chat.rooms[0].refuse = Some(403);
    h.job(Job::Setting { account: ACCOUNT.into(), room: "abc123".into(), setting: ChatSetting::Favorite(true) });
    h.settle();
    assert_eq!(counted(&h.take()), Some(Some(false)));
    h.advance(301);
    h.settle();
    assert_eq!(h.w.rooms["abc123"].room.others_counted, Some(false));
}

/// How far the others are known to have read, as last told and as kept.
fn read_by_others(h: &Harness) -> (Option<i64>, i64) {
    let told = h
        .take()
        .into_iter()
        .filter_map(|e| if let Event::Rooms { rooms, .. } = e { rooms.last().map(|r| r.read_by_others) } else { None })
        .next_back();
    (told, h.w.rooms["abc123"].room.read_by_others)
}

fn with(h: &Harness, change: impl FnOnce(&mut ChatRoom)) {
    change(&mut h.server().data.lock().unwrap().chat.rooms[0]);
}

/// A conversation of the user (`ana`) and `bob`, or a group of the two, open: read up to 10 by the user
/// and to 7 by the other.
fn between(kind: i64) -> Harness {
    let member = |id: &str| ("users".to_string(), id.to_string(), id.to_string());
    let members = vec![member("ana"), member("bob")];
    let mut h = harness(vec![ChatRoom { kind, members, last_read: 10, common_read: 7, ..room("abc123", 1..=10) }]);
    h.open("abc123", true);
    h.settle();
    assert_eq!(read_by_others(&h), (Some(7), 7));
    h
}

/// Someone who stops sharing how far they read, or leaves, takes the mark to the user's own reading:
/// nobody is known to have read further than was proved, however long it lasts and wherever the user
/// writes from.
#[test]
fn a_mark_left_to_the_users_own_reading_is_nobody_elses() {
    for kind in [1, 2] {
        let mut h = between(kind);
        with(&h, |r| r.common_read = 10);
        h.pass_time(301);
        h.settle();
        assert_eq!(read_by_others(&h).1, 7);
        // Written from another device: the mark goes with it.
        with(&h, |r| (r.last_read, r.common_read) = (12, 12));
        h.pass_time(301);
        h.settle();
        assert_eq!(read_by_others(&h).1, 7);
        // The next message from here says that nobody else is counted.
        with(&h, |r| r.read_alone = true);
        h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "a".into(), text: "Hi".into(), place: Place::default() });
        h.settle();
        assert_eq!(h.w.rooms["abc123"].room.others_counted, Some(false));
    }
}

/// The next message proves how far the other had read; it is known after a restart too.
#[test]
fn the_next_message_proves_what_was_read() {
    let mut h = between(2);
    with(&h, |r| r.common_read = 10);
    h.pass_time(301);
    h.settle();
    h.take();
    h.job(Job::Send { account: ACCOUNT.into(), room: "abc123".into(), local: "a".into(), text: "Hi".into(), place: Place::default() });
    h.settle();
    assert_eq!(read_by_others(&h), (Some(10), 10));
    let kept = h.w.copy.rooms();
    assert_eq!((kept[0].room.others_counted, kept[0].room.read_by_others), (Some(true), 10));
}

/// In a conversation of two, the other person had it open after they were last seen not to have read
/// all: the mark at the user's own reading is theirs. Not when they were counted before the user's last
/// message only, nor when the one who has it open is the user, nor in a group.
#[test]
fn the_other_person_there_since_has_read() {
    let now = |h: &Harness| h.w.server_clock.now();
    let there = |h: &mut Harness, who: &str, at: i64| {
        with(h, |r| r.open_at = vec![(who.into(), at)]);
        h.pass_time(301);
        h.settle();
        read_by_others(h).1
    };
    let mut h = between(1);
    let before = now(&h);
    h.pass_time(40);
    with(&h, |r| r.common_read = 10);
    assert_eq!(there(&mut h, "bob", before), 7, "they had left when it was seen");
    let since = now(&h);
    assert_eq!(there(&mut h, "ana", since), 7, "on another device");
    assert_eq!(there(&mut h, "bob", since), 10);
    // The mark goes on with a message written elsewhere: they weren't seen counted since it is there.
    with(&h, |r| (r.last_read, r.common_read) = (12, 12));
    h.pass_time(301);
    h.settle();
    let since = now(&h);
    assert_eq!(there(&mut h, "bob", since), 10);
    assert_eq!(h.w.rooms["abc123"].room.last_common_read, 12);
    let mut h = between(2);
    with(&h, |r| r.common_read = 10);
    let since = now(&h) + 1;
    assert_eq!(there(&mut h, "bob", since), 7, "in a group, which of them is counted isn't known");
}
