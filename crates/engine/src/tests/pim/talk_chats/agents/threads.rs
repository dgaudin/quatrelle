// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what an agent's user is asked of threads: one begun, renamed or told how to tell of
//! its replies, and which one what is written goes in; one that isn't known can't be allowed, and one
//! that changed since is asked about again.

use quatrelle_model::pim::teams::{NotifyLevel, ThreadMark, ThreadSummary};

use super::super::settings::r;
use super::*;
use crate::{AgentTalk, OpenThread};

fn asked(s: &Session, id: &str, v: &serde_json::Value) -> AgentTalk {
    s.agent_talk(id, v).unwrap_or_else(|| panic!("{id} has no words"))
}

fn says(a: &AgentTalk, what: &Said) -> bool {
    a.said.contains(what)
}

fn told(s: &mut Session, title: &str, replies: u32) {
    let threads = vec![ThreadSummary { root: "812".into(), title: Some(title.into()), replies, ..Default::default() }];
    s.apply(event(talk::Event::Threads { account: ACCOUNT.into(), room: "r1".into(), threads, up_to: 900 }));
}

/// `r1` open, its thread 812, "Delivery", open beside it on the reply 820.
fn beside(name: &str) -> Session {
    let mut s = started(name);
    s.talk_chats.threads.apart = true;
    let caps = Some(NextcloudCaps { threads: true, ..caps(true) });
    s.apply(Event::NextcloudChecked { account: ACCOUNT.into(), caps, error: None, token_user: None });
    open(&mut s, "r1");
    told(&mut s, "Delivery", 4);
    let thread = Some(ThreadMark { root: "812".into(), ..Default::default() });
    let mut t = OpenThread::default();
    t.root = 812;
    t.summary.root = "812".into();
    t.window.push_back(ChatMessage { thread, replyable: true, ..message("r1", 820, user("bob", "Bob")) });
    s.talk_chats.thread = Some(t);
    told(&mut s, "Delivery", 4);
    s
}

const DELIVERY: fn() -> Said = || Said::Thread { title: "Delivery".into(), id: "812".into() };

#[test]
fn a_thread_begun_is_said_with_its_title_and_every_word_that_goes() {
    let s = beside("talk-asked-begin");
    let words = format!("Where is it, Bob? {}", "é".repeat(5_000));
    let v = json!({"chat": r("r1"), "title": "Ro\u{202E}of\n", "text": words, "mentions": [[13, 16, "bob"]]});
    let a = asked(&s, "talk.startThread", &v);
    assert!(a.named() && a.accounts == [ACCOUNT] && says(&a, &Said::NewThread("Roof".into())), "{a:?}");
    assert!(says(&a, &Said::Text(words.replacen("Bob", "@\"bob\"", 1))), "whole, a mention by its id");
    for k in v.as_object().unwrap().keys() {
        assert!(a.params.contains(&k.as_str()), "{k} is said");
    }
    for bad in [
        json!({"chat": r("r1"), "text": "Hello"}),
        json!({"chat": r("r1"), "title": " ", "text": "Hello"}),
        json!({"chat": r("r1"), "title": "é".repeat(201), "text": "Hello"}),
        json!({"chat": r("r1"), "title": "Roof"}),
        json!({"chat": r("r2"), "title": "Roof", "text": "Hello"}),
    ] {
        assert!(!asked(&s, "talk.startThread", &bad).named(), "{bad}");
    }
    let file = asked(&s, "talk.attach", &json!({"chat": r("r1"), "path": "/home/ana/a.pdf", "title": "Roof"}));
    assert!(file.named() && says(&file, &Said::NewThread("Roof".into())) && file.params.contains(&"title"));
    done(s);
}

#[test]
fn a_change_of_a_thread_names_it_and_is_asked_again_once_it_changed() {
    let mut s = beside("talk-asked-rename");
    let v = json!({"chat": r("r1"), "thread": "812", "title": "March delivery"});
    let before = asked(&s, "talk.renameThread", &v);
    assert!(before.named() && says(&before, &DELIVERY()) && says(&before, &Said::Does(Does::RenamesThread)));
    assert!(says(&before, &Said::Field(Field::ThreadTitle, "March delivery".into())));
    for (level, does) in [("all", NotifyLevel::All), ("default", NotifyLevel::Default), ("never", NotifyLevel::Never)] {
        let a = asked(&s, "talk.notifyThread", &json!({"chat": r("r1"), "thread": "812", "level": level}));
        assert!(a.named() && says(&a, &DELIVERY()) && says(&a, &Said::Does(Does::NotifyThread(does))), "{level}: {a:?}");
    }
    // A reply more, then another title: each time it is asked again, though it reads the same at first.
    told(&mut s, "Delivery", 5);
    let more = asked(&s, "talk.renameThread", &v);
    assert!(more.said == before.said && more.stamp != before.stamp);
    told(&mut s, "Deliveries", 5);
    assert!(asked(&s, "talk.renameThread", &v).said != before.said);
    for (id, bad) in [
        ("talk.renameThread", json!({"chat": r("r1"), "thread": "813", "title": "Tiles"})),
        ("talk.renameThread", json!({"chat": r("r2"), "thread": "812", "title": "Tiles"})),
        ("talk.renameThread", json!({"chat": r("r1"), "thread": 812, "title": "Tiles"})),
        ("talk.renameThread", json!({"chat": r("r1"), "thread": "812"})),
        ("talk.notifyThread", json!({"chat": r("r1"), "thread": "812", "level": "loud"})),
        ("talk.notifyThread", json!({"thread": "812", "level": "all"})),
    ] {
        assert!(!asked(&s, id, &bad).named(), "{id} {bad}");
    }
    done(s);
}

#[test]
fn what_is_written_in_a_thread_says_which() {
    let s = beside("talk-asked-in");
    for (id, v) in [
        ("talk.send", json!({"text": "Hello"})),
        ("talk.attach", json!({"chat": r("r1"), "path": "/home/ana/a"})),
        ("talk.sendFiles", json!({"chat": r("r1"), "paths": ["/home/ana/a"]})),
        ("talk.sendVoice", json!({"chat": r("r1"), "path": "/home/ana/a.wav"})),
        ("talk.createPoll", json!({"chat": r("r1"), "question": "When?", "options": ["Monday", "Friday"]})),
        ("talk.schedule", json!({"chat": r("r1"), "text": "Hello", "at": NOW + 60})),
    ] {
        let a = asked(&s, id, &v);
        assert!(a.named() && !says(&a, &DELIVERY()), "{id}: in the conversation, nothing more is said");
        let with = |thread: serde_json::Value| {
            let mut v = v.clone();
            v["thread"] = thread;
            asked(&s, id, &v)
        };
        let a = with(json!("812"));
        assert!(a.named() && says(&a, &DELIVERY()) && a.params.contains(&"thread"), "{id}: {a:?}");
        // Known or not, only the one open takes what is written.
        for bad in [json!("813"), json!(812), json!("x")] {
            assert!(!with(bad.clone()).named(), "{id} {bad}");
        }
    }
    let answer = asked(&s, "talk.send", &json!({"text": "Yes", "replyTo": "820"}));
    assert!(answer.named() && says(&answer, &DELIVERY()), "an answer goes where its message is: {answer:?}");
    done(s);
}

/// So does an answer to its first message, which the conversation shows too: the thread is named, and what
/// was answered asks again once it changed; it can't be allowed while that thread isn't the one open.
#[test]
fn an_answer_to_a_threads_first_message_says_which() {
    let mut s = beside("talk-asked-head");
    let first = ChatMessage { replyable: true, ..message("r1", 812, user("bob", "Bob")) };
    let messages = vec![ChatMessage { replyable: true, ..message("r1", 5, user("bob", "Bob")) }, first];
    s.apply(event(talk::Event::Messages { account: ACCOUNT.into(), room: "r1".into(), messages, older: false, more_before: false }));
    let v = json!({"text": "Yes", "replyTo": "812"});
    let a = asked(&s, "talk.send", &v);
    assert!(a.named() && says(&a, &DELIVERY()), "{a:?}");
    told(&mut s, "Delivery", 9);
    assert!(asked(&s, "talk.send", &v).stamp != a.stamp);
    let other = asked(&s, "talk.send", &json!({"text": "Yes", "replyTo": "5"}));
    assert!(other.named() && !says(&other, &DELIVERY()));
    s.run("talk.closeThread", &json!({"chat": r("r1")})).unwrap();
    assert!(!asked(&s, "talk.send", &v).named(), "closed, it takes nothing");
    done(s);
}

/// Every param these commands read is one they say they take, and the account is seen before anything
/// is asked.
#[test]
fn what_they_read_is_said_and_an_account_kept_from_agents_stays_so() {
    let mut s = beside("talk-asked-threads-kept");
    let registry = s.registry();
    for (id, read) in [
        ("talk.threads", &["chat"][..]),
        ("talk.followedThreads", &["show"]),
        ("talk.openThread", &["chat", "thread", "message"]),
        ("talk.closeThread", &["chat"]),
        ("talk.olderInThread", &["chat", "thread"]),
        ("talk.startThread", &["chat", "title", "text", "mentions"]),
        ("talk.renameThread", &["chat", "thread", "title"]),
        ("talk.notifyThread", &["chat", "thread", "level"]),
        ("talk.send", &["thread"]),
        ("talk.attach", &["thread", "title"]),
        ("talk.sendFiles", &["thread"]),
        ("talk.sendVoice", &["thread"]),
        ("talk.createPoll", &["thread"]),
        ("talk.schedule", &["thread"]),
    ] {
        let taken = registry.params_of(id);
        for k in read {
            assert!(taken.contains(k), "{id}: `{k}` isn't in {taken:?}");
        }
    }
    s.run("options.agents", &json!({"on": true})).unwrap();
    s.run("options.agentsRun", &json!({"on": true})).unwrap();
    s.run("options.agentsAccount", &json!({"account": ACCOUNT, "on": false})).unwrap();
    for (id, v) in [
        ("talk.threads", json!({"chat": r("r1")})),
        ("talk.openThread", json!({"chat": r("r1"), "thread": "812"})),
        ("talk.startThread", json!({"chat": r("r1"), "title": "Roof", "text": "Hello"})),
        ("talk.renameThread", json!({"chat": r("r1"), "thread": "812", "title": "Tiles"})),
        ("talk.notifyThread", json!({"chat": r("r1"), "thread": "812", "level": "all"})),
    ] {
        let said = s.agent_may_run(id, &v);
        assert!(matches!(&said, Err(e) if e.contains("kept from AI agents")), "{id}: {said:?}");
    }
    done(s);
}
