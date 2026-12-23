// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in a room, on the fake server, and its lists read as hostile.

use quatrelle_model::pim::talk::{Event, Job, SHARED_FIRST, SHARED_PAGE, SHARED_READ, SharedAnswer, SharedKind, TALK_AWAY};
use quatrelle_model::pim::teams::{Attachment, MessageKind};
use serde_json::{Value, json};

use super::super::worker_tests::{ACCOUNT, Harness, harness, ids, room};
use super::shared::{overview_of, shared_of};
use crate::fake_nextcloud::{ChatRoom, Message};

/// A message that shares the object `object`.
fn sharing(id: i64, object: Value) -> Message {
    Message { parameters: json!({ "object": object }), ..Message::said(id, "ana", "{object}") }
}

fn file(id: i64, name: &str, mime: &str) -> Message {
    sharing(id, json!({"type": "file", "id": id.to_string(), "name": name, "path": format!("Talk/{name}"), "size": "2048", "mimetype": mime}))
}

/// What the worker answers to `ask`, its only answer.
fn asked(h: &mut Harness, kind: Option<SharedKind>, before: Option<i64>) -> Result<SharedAnswer, String> {
    h.take();
    h.job(Job::Shared { account: ACCOUNT.into(), room: "abc123".into(), ask: 9, kind, before });
    let mut came = h.take().into_iter().filter_map(|e| match e {
        Event::SharedCame { room, ask: 9, kind: k, result, .. } if room == "abc123" && k == kind => Some(result),
        _ => None,
    });
    let first = came.next().expect("an answer");
    assert!(came.next().is_none(), "one answer");
    first
}

fn settled(room: ChatRoom) -> Harness {
    let mut h = harness(vec![room]);
    h.settle();
    h
}

fn body(data: &Value) -> Vec<u8> {
    json!({"ocs": {"meta": {}, "data": data}}).to_string().into_bytes()
}

fn said(id: i64) -> Value {
    json!({"id": id, "actorType": "users", "actorId": "ana", "actorDisplayName": "Ana Exemple", "timestamp": 1_793_520_000, "message": "x",
        "messageParameters": [], "systemMessage": "", "messageType": "comment"})
}

/// Whatever is asked of what is shared gets its answer: the window never waits for nothing.
#[test]
fn what_is_shared_is_always_answered() {
    let mut h = harness(vec![room("abc123", 1..=3)]);
    h.settle();
    h.take();
    for (ask, room, kind, before) in
        [(1, "abc123", None, None), (2, "abc123", Some(SharedKind::File), Some(-1)), (3, "../x", None, None), (4, "none1234", None, None)]
    {
        h.job(Job::Shared { account: ACCOUNT.into(), room: room.into(), ask, kind, before });
        assert!(h.take().iter().any(|e| matches!(e, Event::SharedCame { ask: a, kind: k, .. } if (*a, *k) == (ask, kind))), "{ask}");
    }
    assert!(h.routes_matching("none1234").is_empty() && h.routes_matching("..").is_empty(), "nothing asked of a room that isn't ours");
}

/// The first look sorts what was shared, the newest first; what shares nothing isn't there, nor
/// what was deleted or has expired.
#[test]
fn the_first_look_has_each_kind_the_newest_first() {
    let shares = vec![
        Message::said(1, "bob", "Hello"),
        file(2, "roof.jpg", "image/jpeg"),
        file(3, "wall.png", "image/png"),
        file(4, "quote.pdf", "application/pdf"),
        file(5, "song.mp3", "audio/mpeg"),
        Message { voice: true, ..file(6, "said.wav", "audio/wav") },
        Message::said(7, "bob", "https://studio.example/plan"),
        sharing(8, json!({"type": "geo-location", "id": "geo:1,2", "name": "The site"})),
        sharing(9, json!({"type": "deck-card", "id": "3", "name": "Order tiles"})),
        sharing(10, json!({"type": "talk-poll", "id": "12", "name": "Which day?"})),
        Message { deleted: true, ..file(11, "gone.pdf", "application/pdf") },
        Message { expires: 1_793_520_013, ..file(12, "old.pdf", "application/pdf") },
        Message { system: "object_shared".into(), ..sharing(13, json!({"type": "calendar-event", "id": "e", "name": "Visit"})) },
    ];
    let mut h = settled(ChatRoom { messages: shares, ..room("abc123", 1..=1) });
    let first = asked(&mut h, None, None).unwrap();
    let got: Vec<_> = first.kinds.iter().map(|(k, m)| (*k, ids(m))).collect();
    use SharedKind::*;
    let want = [
        (Media, vec![3, 2]),
        (File, vec![4]),
        (Link, vec![7]),
        (Voice, vec![6]),
        (Audio, vec![5]),
        (Location, vec![8]),
        (Card, vec![9]),
        (Poll, vec![10]),
        (Other, vec![13]),
    ];
    assert_eq!(got, want);
    assert_eq!(first.next, None);
    assert_eq!(first.of(Other)[0].kind, MessageKind::Message, "an object put in the room is someone's message");
    assert!(matches!(first.of(Voice)[0].attachments[..], [Attachment::Shared { voice: true, .. }]));
}

/// A page goes on from where the last one ended, down to the first thing shared.
#[test]
fn a_kind_is_read_a_page_at_a_time_to_its_end() {
    let most = i64::try_from(SHARED_PAGE).unwrap();
    let files = (1..=most + 5).map(|i| file(i, "a.pdf", "application/pdf")).collect();
    let mut h = settled(ChatRoom { messages: files, ..room("abc123", 1..=1) });
    let page = asked(&mut h, Some(SharedKind::File), None).unwrap();
    assert_eq!((page.count(), page.next), (SHARED_PAGE, Some(6)));
    let page = asked(&mut h, Some(SharedKind::File), page.next).unwrap();
    assert_eq!((ids(page.of(SharedKind::File)), page.next), (vec![5, 4, 3, 2, 1], Some(1)));
    let page = asked(&mut h, Some(SharedKind::File), page.next).unwrap();
    assert_eq!((page.count(), page.next), (0, None));
    assert_eq!(asked(&mut h, Some(SharedKind::Media), None).unwrap().count(), 0);
}

/// A waiting room, a refusal and a server that fails are told in words; without the network
/// nothing is asked.
#[test]
fn a_list_that_cannot_be_had_says_why() {
    let mut h = settled(room("abc123", 1..=3));
    h.server().data.lock().unwrap().chat.rooms[0].lobby = true;
    assert_eq!(asked(&mut h, None, None), Err("Waiting room: only moderators come in".into()));
    assert_eq!(asked(&mut h, Some(SharedKind::File), None), Err("Waiting room: only moderators come in".into()));
    h.server().data.lock().unwrap().chat.rooms[0].lobby = false;
    for (status, words) in [(404, "no longer there"), (403, "403")] {
        h.server().data.lock().unwrap().chat.shared.refuse_next = Some(status);
        assert!(asked(&mut h, None, None).unwrap_err().contains(words), "{status}");
    }
    assert!(asked(&mut h, None, None).is_ok(), "a refusal holds nothing back");
    h.server().data.lock().unwrap().chat.shared.refuse_next = Some(500);
    assert!(asked(&mut h, None, None).is_err());
    let before = h.calls();
    assert_eq!(asked(&mut h, None, None), Err(TALK_AWAY.into()));
    assert_eq!(h.calls(), before);
}

/// An object by number or a list, in any order: the same messages, the newest first, each once,
/// each of the room asked for. A kind that isn't known is left out.
#[test]
fn a_list_reads_the_same_whatever_its_form() {
    let list = json!([said(3), said(12), said(3), said(7), said(0), said(-4), "x", null, {"id": "9"}]);
    let object = json!({"3": said(3), "12": said(12), "7": said(7)});
    for data in [&list, &object] {
        assert_eq!(ids(&shared_of(&body(data), "abc123").unwrap()), [12, 7, 3]);
    }
    assert!(shared_of(&body(&list), "abc123").unwrap().iter().all(|m| m.chat == "abc123"));
    assert!(shared_of(&body(&list), "../x").unwrap().is_empty());
    let first = overview_of(&body(&json!({"file": object, "pinned": list, "spaceship": list, "voice": [], "link": 4})), "abc123").unwrap();
    assert_eq!(first.kinds.iter().map(|(k, m)| (*k, m.len())).collect::<Vec<_>>(), [(SharedKind::File, 3)]);
    assert_eq!(overview_of(&body(&json!([])), "abc123").unwrap(), SharedAnswer::default());
    assert!(overview_of(b"<html>", "abc123").is_err() && shared_of(b"{}", "abc123").is_err());
    // A line of the room's life shares nothing.
    let mut joined = said(5);
    joined["systemMessage"] = json!("user_added");
    assert!(shared_of(&body(&json!([joined])), "abc123").unwrap().is_empty());
    // Nor does what was deleted, if a server still lists it.
    let mut gone = said(6);
    gone["messageType"] = json!("comment_deleted");
    assert!(shared_of(&body(&json!([gone])), "abc123").unwrap().is_empty());
}

/// More than is asked for is not taken: the newest are.
#[test]
fn a_list_is_never_longer_than_its_bound() {
    let many: Vec<Value> = (1..=700).map(said).collect();
    let page = shared_of(&body(&json!(many)), "abc123").unwrap();
    assert_eq!((page.len(), page[0].id.as_str()), (SHARED_READ, "700"));
    let first = overview_of(&body(&json!({"file": many})), "abc123").unwrap();
    assert_eq!((first.count(), first.kinds[0].1[0].id.as_str()), (SHARED_FIRST, "700"));
}
