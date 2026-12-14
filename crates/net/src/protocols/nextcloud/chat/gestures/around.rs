// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A quote opens the conversation at the message it quotes: from the copy when it has the message,
//! else from the server's context of it (shown, never kept: the copy would have a hole), and
//! never a request for the context on a server that doesn't have it.

use quatrelle_model::pim::talk::{Event, Job};
use quatrelle_model::pim::teams::{ChatMessage, Status};

use super::super::store::{Copy, Identity};
use super::super::worker_tests::{ACCOUNT, Harness, harness, ids, room};

const CONTEXT: &str = "GET /ocs/v2.php/apps/spreed/api/v1/chat/abc123/2/context";

/// 250 messages on the server, the copy has the newest ones (from the 151st).
fn opened() -> Harness {
    let mut h = harness(vec![room("abc123", 1..=250)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    h
}

fn copy_of(h: &Harness) -> Vec<ChatMessage> {
    let (copy, _) = Copy::open(h.store.clone(), &Identity { base: h.server().base.clone(), user: "ana".into() }).unwrap();
    let rec = copy.room("abc123").unwrap();
    copy.before(&rec, i64::MAX, 10_000)
}

fn open_at(h: &mut Harness, message: i64) {
    h.job(Job::OpenAt { account: ACCOUNT.into(), room: "abc123".into(), message });
    h.settle();
}

/// What the room says it found: (at, found, ids).
fn arounds(events: &[Event]) -> Vec<(String, bool, Vec<i64>)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Around { room, at, found, messages, .. } if room == "abc123" => Some((at.clone(), *found, ids(messages))),
            _ => None,
        })
        .collect()
}

fn failed(events: &[Event]) -> bool {
    events.iter().any(|e| matches!(e, Event::Status { status: Status::Failed { .. }, .. }))
}

#[test]
fn a_quoted_message_in_the_copy_opens_from_the_copy() {
    let mut h = opened();
    let (kept, asked) = (copy_of(&h), h.server().routes().len());
    assert_eq!(ids(&kept).first(), Some(&151));
    open_at(&mut h, 200);
    let told = arounds(&h.take());
    assert_eq!(told.len(), 1, "{told:?}");
    let (at, found, got) = &told[0];
    assert_eq!((at.as_str(), *found, got.len()), ("200", true, 50));
    assert!(got.contains(&200) && got.windows(2).all(|w| w[0] < w[1]), "{got:?}");
    assert_eq!(h.server().routes().len(), asked, "no request at all");
    assert_eq!(copy_of(&h), kept);
}

#[test]
fn a_quoted_message_out_of_the_copy_is_asked_with_its_context() {
    let mut h = opened();
    let kept = copy_of(&h);
    open_at(&mut h, 2);
    let events = h.take();
    let told = arounds(&events);
    assert_eq!(told.len(), 1, "{events:?}");
    let (at, found, got) = &told[0];
    assert_eq!((at.as_str(), *found), ("2", true));
    assert!(got.contains(&2) && got.len() <= 50, "{got:?}");
    let asks: Vec<String> = h.server().routes().into_iter().filter(|r| r.contains("/context")).collect();
    assert_eq!(asks, [CONTEXT]);
    let call = h.server().calls().into_iter().find(|c| c.target.contains("/context")).unwrap();
    assert!(call.target.contains("limit=50"), "{}", call.target);
    assert_eq!(copy_of(&h), kept, "what the context gave is shown, not kept: no hole between the copy's pages");
}

#[test]
fn without_context_the_room_says_the_message_is_older() {
    let mut h = opened();
    h.server().data.lock().unwrap().chat.no_context = true;
    let kept = copy_of(&h);
    open_at(&mut h, 2);
    let events = h.take();
    assert_eq!(arounds(&events), [("2".to_string(), false, Vec::<i64>::new())], "{events:?}");
    assert!(!failed(&events), "not an error: {events:?}");
    assert!(h.server().routes().iter().all(|r| !r.contains("/context")), "no request for the context");
    assert_eq!(copy_of(&h), kept);
}

#[test]
fn a_message_the_server_doesnt_have_is_not_found_without_an_error() {
    let mut h = opened();
    open_at(&mut h, 9_999);
    let events = h.take();
    assert_eq!(arounds(&events), [("9999".to_string(), false, Vec::<i64>::new())], "{events:?}");
    assert!(!failed(&events), "{events:?}");
    // A number that is none, and a room that isn't Talk's: never a request.
    let asked = h.server().routes().len();
    for bad in [0, -5, i64::MIN] {
        open_at(&mut h, bad);
    }
    h.job(Job::OpenAt { account: ACCOUNT.into(), room: "../x".into(), message: 3 });
    h.settle();
    assert_eq!(h.server().routes().len(), asked);
    assert!(arounds(&h.take()).iter().all(|(_, found, _)| !found));
}
