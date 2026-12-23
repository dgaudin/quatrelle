// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message that expires (Talk's `expirationTimestamp`) goes when its time is past
//! by the session's clock, without a word and without the worker: the server may be out of reach.

use quatrelle_model::pim::talk::TalkHit;
use quatrelle_model::pim::teams::{PinnedMessage, Quote};

use super::*;

/// Message `id` of `r1`, gone `secs` seconds from now.
fn lasting(id: i64, secs: i64) -> ChatMessage {
    ChatMessage { expires: Some((NOW + secs) * 1000), ..message("r1", id, user("bob", "Bob")) }
}

/// `r1` open with these messages.
fn showing(name: &str, messages: Vec<ChatMessage>) -> Session {
    let mut s = started(name);
    open(&mut s, "r1");
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages, older: false, more_before: false }));
    s.take_jobs();
    s
}

/// The window wakes `secs` seconds from the start.
fn wake(s: &mut Session, secs: i64) {
    s.set_clock(NOW + secs, 0);
    s.tick();
}

#[test]
fn a_message_goes_from_the_window_when_its_time_comes_without_a_word() {
    let mut s = showing("talk-expire-window", vec![message("r1", 1, user("bob", "Bob")), lasting(2, 60), lasting(3, 90)]);
    s.talk_chats.focus = Some("2".into());
    wake(&mut s, 59);
    assert_eq!(window_ids(&s), ["1", "2", "3"], "not a second early");
    wake(&mut s, 60);
    assert_eq!(window_ids(&s), ["1", "3"]);
    assert_eq!(s.talk_next_expiry(), Some(NOW + 90), "the window looks again then");
    assert_eq!(s.talk_chats.focus, None, "nothing to go to any more");
    wake(&mut s, 10_000);
    assert_eq!((window_ids(&s), s.talk_next_expiry()), (vec!["1".to_string()], None));
    assert!(s.notices.is_empty() && announced(&mut s).is_empty());
    done(s);
}

#[test]
fn the_lists_last_line_goes_with_its_message() {
    let mut s = started("talk-expire-list");
    let preview = Preview { sender: user("bob", "Bob"), text: "a secret".into(), at: NOW * 1000, expires: Some((NOW + 60) * 1000), thread: false };
    let room = TalkRoom { preview: Some(preview), ..room("r1", "Agenda", 100) };
    rooms(&mut s, "sample", vec![room.clone()]);
    assert_eq!(s.talk_chats.rows[0].last_line, "a secret");
    wake(&mut s, 60);
    assert_eq!(s.talk_chats.rows[0].last_line, "");
    // A server late by a listing still says it.
    rooms(&mut s, "sample", vec![room]);
    assert_eq!(s.talk_chats.rows[0].last_line, "");
    done(s);
}

#[test]
fn what_repeats_an_expired_message_goes_too() {
    let quote = Quote { id: "1".into(), line: "a secret".into(), expires: Some((NOW + 60) * 1000), ..Default::default() };
    let answer = ChatMessage { quoted: Some(quote), ..message("r1", 5, user("bob", "Bob")) };
    let mut s = showing("talk-expire-quote", vec![answer]);
    let pin = |id: &str, expires| PinnedMessage { id: id.into(), author: "Bob".into(), excerpt: "a secret".into(), at: NOW * 1000, expires };
    let pins = vec![pin("1", Some((NOW + 60) * 1000)), pin("5", None)];
    s.apply(event(talk::Event::Pinned { account: "sample".into(), room: "r1".into(), messages: pins }));
    let ask = s.run("talk.search", &json!({"query": "secret"})).unwrap()["ask"].as_u64().unwrap();
    let hit = |message, expires| TalkHit { token: "r1".into(), message, line: "a secret".into(), expires, ..Default::default() };
    let hits = vec![hit(1, Some((NOW + 60) * 1000)), hit(5, None)];
    s.apply(event(talk::Event::Found { account: "sample".into(), ask, hits, cursor: None, error: None }));
    let shown = |s: &Session| {
        let q = s.talk_chats.window[0].quoted.clone().unwrap();
        let pinned: Vec<String> = s.talk_chats.pinned.clone().unwrap().1.into_iter().map(|p| p.id).collect();
        let hits: Vec<i64> = s.talk_chats.search.as_ref().unwrap().groups[0].hits.iter().map(|h| h.message).collect();
        ((q.line, q.deleted), pinned, hits)
    };
    assert_eq!(shown(&s), (("a secret".into(), false), vec!["1".into(), "5".into()], vec![1, 5]));
    wake(&mut s, 60);
    assert_eq!(shown(&s), ((String::new(), true), vec!["5".into()], vec![5]));
    done(s);
}

fn server_time(s: &mut Session, ahead: i64) {
    s.apply(event(talk::Event::ServerTime { account: "sample".into(), ahead }));
}

/// The server dated the end: an hour ahead, the clock here takes nothing away an hour early, in the
/// window, the list, the pinned nor what comes; and the window looks again at the right time.
#[test]
fn an_end_is_by_the_servers_clock() {
    let mut s = started("talk-expire-clock");
    server_time(&mut s, -3_600);
    let end = 60 - 3_600;
    let preview = Preview { sender: user("bob", "Bob"), text: "a secret".into(), at: NOW * 1000, expires: Some((NOW + end) * 1000), thread: false };
    rooms(&mut s, "sample", vec![TalkRoom { preview: Some(preview), ..room("r1", "Agenda", 100) }]);
    open(&mut s, "r1");
    let messages = vec![message("r1", 1, user("bob", "Bob")), lasting(2, end)];
    s.apply(event(talk::Event::Messages { account: "sample".into(), room: "r1".into(), messages, older: false, more_before: false }));
    news(&mut s, "r1", lasting(3, end));
    let pin = PinnedMessage { id: "2".into(), author: "Bob".into(), excerpt: "a secret".into(), at: 0, expires: Some((NOW + end) * 1000) };
    s.apply(event(talk::Event::Pinned { account: "sample".into(), room: "r1".into(), messages: vec![pin] }));
    let shown = |s: &Session| (window_ids(s), s.talk_chats.rows[0].last_line.clone(), s.talk_chats.pinned.as_ref().map_or(0, |(_, l)| l.len()));
    let all = (vec!["1".to_string(), "2".into(), "3".into()], "a secret".to_string(), 1);
    assert_eq!((shown(&s), s.talk_next_expiry()), (all.clone(), Some(NOW + 60)));
    wake(&mut s, 59);
    assert_eq!(shown(&s), all);
    wake(&mut s, 60);
    assert_eq!((shown(&s), s.talk_next_expiry()), ((vec!["1".to_string()], String::new(), 0), None));
    done(s);
}

/// A worker's word is bounded here too.
#[test]
fn a_servers_clock_is_never_taken_more_than_a_day_away() {
    let mut s = showing("talk-expire-far", vec![lasting(1, 86_401), lasting(2, 86_399)]);
    server_time(&mut s, i64::MAX);
    assert_eq!(window_ids(&s), ["1"]);
    server_time(&mut s, i64::MIN);
    assert_eq!(s.talk_next_expiry(), Some(NOW + 86_401 + 86_400));
    done(s);
}

#[test]
fn a_message_that_comes_after_its_time_is_neither_announced_nor_shown() {
    let mut s = started("talk-expire-news");
    news(&mut s, "r1", lasting(4, 0));
    s.set_clock(NOW + 10, 0);
    assert!(announced(&mut s).is_empty());
    let mut s2 = showing("talk-expire-late", vec![lasting(1, -5), message("r1", 2, user("bob", "Bob"))]);
    assert_eq!(window_ids(&s2), ["2"]);
    news(&mut s2, "r1", lasting(3, 0));
    changed(&mut s2, "r1", vec![lasting(2, -1)]);
    assert!(window_ids(&s2).is_empty(), "a change that says it is over");
    // A result opened on a message gone in between: the conversation stays as it is.
    s2.run("talk.openAt", &json!({"chat": row_id("sample", "r1"), "message": "9"})).unwrap();
    let around = talk::Event::Around { account: "sample".into(), room: "r1".into(), messages: vec![lasting(9, 0)], at: "9".into(), found: true };
    s2.apply(event(around));
    assert!(window_ids(&s2).is_empty() && s2.talk_chats.focus.is_none() && s2.talk_chats.note.is_some());
    done(s);
    done(s2);
}
