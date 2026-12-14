// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What is done to a message elsewhere (a reaction, an edit, a deletion) reaches the copy and the
//! window as a change of a message they already have: never as a line, never as a new message.

use quatrelle_model::pim::talk::Event;
use quatrelle_model::pim::teams::ChatMessage;

use super::super::store::{Copy, Identity};
use super::super::worker_tests::{Harness, harness, ids, news_in, room};

fn copy_of(h: &Harness) -> Vec<ChatMessage> {
    let (copy, _) = Copy::open(h.store.clone(), &Identity { base: h.server().base.clone(), user: "ana".into() }).unwrap();
    let rec = copy.room("abc123").unwrap();
    copy.before(&rec, i64::MAX, 10_000)
}

fn changes(events: &[Event]) -> Vec<ChatMessage> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Changed { room, messages, .. } if room == "abc123" => Some(messages.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn lines(events: &[Event]) -> Vec<ChatMessage> {
    events
        .iter()
        .flat_map(|e| match e {
            Event::News { messages, .. } | Event::Messages { messages, .. } => messages.clone(),
            _ => Vec::new(),
        })
        .collect()
}

fn opened(count: i64) -> Harness {
    let mut h = harness(vec![room("abc123", 1..=count)]);
    h.settle();
    h.open("abc123", true);
    h.settle();
    h.take();
    h
}

#[test]
fn a_reaction_elsewhere_updates_the_copy_without_a_line() {
    let mut h = opened(6);
    h.server().data.lock().unwrap().chat.react_elsewhere("abc123", 5, "\u{1F44D}");
    h.advance(2);
    h.settle();
    let events = h.take();
    assert!(news_in(&events, "abc123").is_empty(), "{events:?}");
    assert!(lines(&events).iter().all(|m| m.id != "1001"), "{events:?}");
    let told = changes(&events);
    assert_eq!(told.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["5"], "{events:?}");
    assert_eq!((told[0].reactions[0].emoji.as_str(), told[0].reactions[0].count), ("\u{1F44D}", 1));
    // The copy has the same six messages, the fifth reacted to.
    let copy = copy_of(&h);
    assert_eq!(ids(&copy), [1, 2, 3, 4, 5, 6]);
    assert_eq!(copy[4].reactions.len(), 1);
    assert_eq!(copy[4].reactions[0].count, 1);
    assert!(copy[3].reactions.is_empty());
}

#[test]
fn a_message_deleted_elsewhere_leaves_the_copy() {
    let mut h = opened(6);
    h.server().data.lock().unwrap().chat.delete_elsewhere("abc123", 6);
    h.advance(2);
    h.settle();
    let events = h.take();
    assert!(news_in(&events, "abc123").is_empty(), "{events:?}");
    let told = changes(&events);
    assert_eq!(told.len(), 1, "{events:?}");
    assert!(told[0].deleted.is_some() && told[0].body.plain().is_empty() && told[0].attachments.is_empty());
    let copy = copy_of(&h);
    assert_eq!(ids(&copy), [1, 2, 3, 4, 5, 6]);
    let six = &copy[5];
    assert!(six.deleted.is_some() && six.body.plain().is_empty() && six.attachments.is_empty());
}

#[test]
fn an_edit_elsewhere_changes_the_text_in_the_copy() {
    let mut h = opened(6);
    h.server().data.lock().unwrap().chat.edit_elsewhere("abc123", 3, "m3 corrected");
    h.advance(2);
    h.settle();
    let events = h.take();
    assert_eq!(changes(&events).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["3"], "{events:?}");
    let copy = copy_of(&h);
    assert_eq!((ids(&copy), copy[2].body.plain().as_str()), (vec![1, 2, 3, 4, 5, 6], "m3 corrected"));
}

#[test]
fn a_change_of_a_message_not_kept_is_dropped() {
    // The copy begins at the 151st: the 2nd is on the server only.
    let mut h = opened(250);
    let before = copy_of(&h);
    assert_eq!(ids(&before).first(), Some(&151));
    h.server().data.lock().unwrap().chat.react_elsewhere("abc123", 2, "\u{1F44D}");
    h.server().data.lock().unwrap().chat.edit_elsewhere("abc123", 2, "never seen");
    h.advance(2);
    h.settle();
    let events = h.take();
    assert!(changes(&events).is_empty() && news_in(&events, "abc123").is_empty(), "{events:?}");
    assert_eq!(copy_of(&h), before, "the copy is as it was");
}

#[test]
fn a_change_read_in_a_catch_up_changes_the_copy_too() {
    // A room not open: its changes are read in the catch-up, and change the copy all the same.
    let mut h = opened(6);
    h.job(quatrelle_model::pim::talk::Job::Open { account: "acc-1".into(), room: None, focused: true });
    h.server().data.lock().unwrap().chat.react_elsewhere("abc123", 4, "\u{2764}");
    h.advance(31);
    h.settle();
    let events = h.take();
    assert!(news_in(&events, "abc123").is_empty(), "{events:?}");
    let copy = copy_of(&h);
    assert_eq!(ids(&copy), [1, 2, 3, 4, 5, 6]);
    assert_eq!(copy[3].reactions.len(), 1);
}
