// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: writing a mention in Talk. A search for people is asked of the worker and its
//! answer kept (an old search's dropped), and a mention is sent as Talk writes it.

use quatrelle_model::pim::talk::{self, TalkSuggestion, row_id};

use super::talk_chats::{event, started, talk_jobs};
use super::*;

fn open(s: &mut Session) {
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    s.take_jobs();
}

fn person(id: &str, name: &str, source: &str) -> TalkSuggestion {
    TalkSuggestion { id: id.into(), name: name.into(), source: source.into() }
}

fn answer(s: &mut Session, ask: u64, list: Vec<TalkSuggestion>) {
    s.apply(event(talk::Event::Mentions { account: "sample".into(), ask, list }));
}

#[test]
fn a_mention_is_sent_as_talk_writes_it() {
    let mut s = started("talk-mentions-1");
    open(&mut s);
    s.run("talk.send", &json!({"text": "Alice hi", "mentions": [[0, 5, "alice"]]})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Send { text, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
    assert_eq!(text, "@\"alice\" hi");
    // Several, out of order, around multi-byte letters.
    s.run("talk.send", &json!({"text": "Zoë and Ève!", "mentions": [[9, 13, "eve"], [0, 4, "federated_user/zoe@far.example"]]})).unwrap();
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Send { text, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
    assert_eq!(text, "@\"federated_user/zoe@far.example\" and @\"eve\"!");
    // No mentions, null: the text as it is.
    s.run("talk.send", &json!({"text": "plain", "mentions": null})).unwrap();
    s.run("talk.send", &json!({"text": "plain", "mentions": []})).unwrap();
    let texts: Vec<String> =
        talk_jobs(&mut s).into_iter().filter_map(|j| if let talk::Job::Send { text, .. } = j { Some(text) } else { None }).collect();
    assert_eq!(texts, ["plain", "plain"]);
    done(s);
}

#[test]
fn a_mention_out_of_the_text_is_refused() {
    let mut s = started("talk-mentions-2");
    open(&mut s);
    let refused = [
        json!([[0, 50, "alice"]]),
        json!([[3, 2, "alice"]]),
        json!([[1, 1, "alice"]]),
        json!([[0, 5, "alice"], [3, 7, "bob"]]),
        json!([[0, 5, "a\"b"]]),
        json!([[0, 5, ""]]),
        json!([[0, 5, "a\nb"]]),
        json!([[0, 5]]),
        json!([["0", 5, "alice"]]),
        json!("alice"),
    ];
    for m in refused {
        assert!(s.run("talk.send", &json!({"text": "Alice hi", "mentions": m})).is_err(), "{m}");
    }
    // Off a character's boundary: "é" takes two bytes.
    assert!(s.run("talk.send", &json!({"text": "é hi", "mentions": [[0, 1, "alice"]]})).is_err());
    assert!(s.run("talk.send", &json!({"text": "é hi", "mentions": [[1, 3, "alice"]]})).is_err());
    let many: Vec<_> = (0..51).map(|i| json!([i, i + 1, "a"])).collect();
    assert!(s.run("talk.send", &json!({"text": "x".repeat(60), "mentions": many})).is_err());
    assert!(talk_jobs(&mut s).is_empty(), "nothing is sent");
    done(s);
}

#[test]
fn suggestions_of_an_old_search_are_dropped() {
    let mut s = started("talk-mentions-3");
    assert!(s.run("talk.mentionsFor", &json!({"search": "al"})).is_err(), "no room open");
    open(&mut s);
    assert!(s.talk_suggestions().is_none());
    let first = s.run("talk.mentionsFor", &json!({"search": "a"})).unwrap()["ask"].as_u64().unwrap();
    let second = s.run("talk.mentionsFor", &json!({"search": "al"})).unwrap()["ask"].as_u64().unwrap();
    let jobs = talk_jobs(&mut s);
    assert_eq!(jobs.len(), 2);
    assert!(matches!(&jobs[1], talk::Job::Mentions { room, ask, search, .. } if room == "r1" && *ask == second && search == "al"));
    // The first search's answer comes late: dropped.
    answer(&mut s, first, vec![person("bob", "Bob", "users")]);
    assert!(s.talk_suggestions().is_none());
    answer(&mut s, second, vec![person("alice", "Alice", "users")]);
    let (search, list) = s.talk_suggestions().unwrap();
    assert_eq!((search, list), ("al", [person("alice", "Alice", "users")].as_slice()));
    // Another room: nothing is left of it.
    s.run("talk.open", &json!({"chat": row_id("sample", "r2")})).unwrap();
    assert!(s.talk_suggestions().is_none());
    done(s);
}

#[test]
fn hostile_suggestions_are_bounded() {
    let mut s = started("talk-mentions-4");
    open(&mut s);
    let ask = s.run("talk.mentionsFor", &json!({"search": ""})).unwrap()["ask"].as_u64().unwrap();
    let mut list: Vec<TalkSuggestion> = (0..40).map(|i| person(&format!("u{i}"), "Name\nwith\u{7}lines", "users")).collect();
    list.insert(0, person("a\"b", "Quote", "users"));
    list.insert(1, person("g", "Group", "groups"));
    list.insert(2, person("long", &"n".repeat(500), "users"));
    answer(&mut s, ask, list);
    let (_, got) = s.talk_suggestions().unwrap();
    assert_eq!(got.len(), 20);
    assert!(got.iter().all(|p| !p.id.contains('"') && p.source == "users"));
    assert!(got.iter().all(|p| p.name.chars().count() <= 100 && !p.name.chars().any(char::is_control)));
    // A search with a line break, or too long, isn't asked.
    assert!(s.run("talk.mentionsFor", &json!({"search": "a\nb"})).is_err());
    assert!(s.run("talk.mentionsFor", &json!({"search": "a".repeat(101)})).is_err());
    assert!(s.run("talk.mentionsFor", &json!({"search": 4})).is_err());
    done(s);
}

#[test]
fn a_pending_mention_shows_the_name() {
    use quatrelle_model::pim::teams::{Block, ChatText, OutKind, OutState, Outgoing, Run};
    let mut s = started("talk-mentions-5");
    open(&mut s);
    let sent = s.run("talk.send", &json!({"text": "Alice hi", "mentions": [[0, 5, "alice"]]})).unwrap();
    let local = sent["local"].as_str().unwrap().to_string();
    // What the worker keeps and says back is the text as it goes to the server.
    let words = |t: &str| ChatText { blocks: vec![Block { runs: vec![Run { text: t.into(), ..Run::default() }], ..Block::default() }] };
    let out = |local: &str, t: &str| Outgoing {
        seq: 1,
        local: local.into(),
        chat: row_id("sample", "r1"),
        body: words(t),
        mentions: vec![],
        what: OutKind::Send,
        parts: vec![],
        state: OutState::Waiting,
        thread: None,
        title: None,
        ..Default::default()
    };
    s.apply(event(talk::Event::Outbox { account: "sample".into(), outgoing: vec![out(&local, "@alice hi"), out("other", "@bob yo")] }));
    let shown: Vec<String> = s.talk_chats.outgoing.iter().map(|o| o.body.plain()).collect();
    assert_eq!(shown, ["Alice hi", "@bob yo"], "the one written here keeps the name; the other is as the worker said");
    let jobs = talk_jobs(&mut s);
    let [talk::Job::Send { text, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
    assert_eq!(text, "@\"alice\" hi", "the server still gets Talk's form");
    // Reopening the room keeps the name too.
    s.run("talk.open", &json!({"chat": row_id("sample", "r1")})).unwrap();
    assert_eq!(s.talk_chats.outgoing[0].body.plain(), "Alice hi");
    done(s);
}
