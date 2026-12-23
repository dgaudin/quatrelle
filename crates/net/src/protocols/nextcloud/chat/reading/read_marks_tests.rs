// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How far the others have read a room: said by the list of rooms (`lastCommonReadMessage`) and by
//! the header of a chat answer (`X-Chat-Last-Common-Read`); the room told again when it moves
//! forward, never backward, and the value bounded. And the user's own mark: never sent backward.

use quatrelle_model::pim::talk::{Event, Job, Place, TalkRoom};

use super::super::rooms::{common_read_of, rooms_of};
use super::super::worker_tests::{ACCOUNT, harness, room};
use crate::fake_nextcloud::Message;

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
