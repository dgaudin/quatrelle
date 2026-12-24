// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Where the parts of the worker meet: what one tells of what another read, sent or waits for.

use quatrelle_model::pim::teams::{OutState, Part};
use quatrelle_model::pim::webex::First;

use super::files::{file_id, folder};
use super::outbox::text;
use super::reading::{account, message, message_id, news, row, said, space_id};
use super::*;
use crate::fake_webex::chat::Got;

/// `name` of Karim's, whose text mentions `who` in the words he chose.
fn mentioning(name: &str, at: i64, who: &str, called: &str) -> serde_json::Value {
    let mut m = message(name, "karim", at, "x");
    let (whose, group) = (id("PEOPLE", who), who == "all");
    let shown = if group { "all" } else { whose.as_str() };
    m["html"] = json!(format!("<p>Ask <spark-mention data-object-type=\"person\" data-object-id=\"{shown}\">{called}</spark-mention> first</p>"));
    if group {
        m["mentionedGroups"] = json!(["all"]);
    } else {
        m["mentionedPeople"] = json!([whose]);
    }
    m
}

/// Hostile: what someone of another organisation writes in a mention is never shown as someone's name: not
/// in a notification, in the list, in the messages, nor in the line that quotes them.
#[test]
fn a_mention_says_the_members_name_wherever_it_is_told() {
    let mut h = harness(account(2));
    h.read_first();
    h.open("s1", true);
    h.settle();
    h.told();
    for (name, who, shown) in [("one", "bruno", "Ask @Bruno Lemaire first"), ("two", "all", "Ask @all first"), ("three", "nobody", "Ask @… first")]
    {
        let at = h.ms() - 1_000;
        h.fake(|c| {
            let mut quoting = message(&format!("{name}-answer"), "karim", at + 1, "Yes");
            quoting["parentId"] = json!(message_id(name));
            let s = c.spaces.iter_mut().find(|s| s.id == space_id("s0")).unwrap();
            s.messages.insert(0, mentioning(name, at, who, "@Your manager, Ana"));
            s.messages.insert(0, quoting);
            s.at = at + 1;
        });
        h.during(40);
        let told = h.told();
        let announced: Vec<String> = news(&told).into_iter().map(|n| n.text).collect();
        assert_eq!(announced, [shown, "Yes"], "{who}");
        // On screen, and in the line that quotes it.
        h.open("s0", true);
        h.settle();
        let told = h.told();
        assert!(said(&told).iter().flat_map(|(_, texts)| texts).any(|t| t == shown), "{who}: {:?}", said(&told));
        let quoted = told.iter().filter_map(|e| if let Event::Messages { messages, .. } = e { Some(messages) } else { None }).flatten();
        let lines: Vec<&str> =
            quoted.filter(|m| m.id == message_id(&format!("{name}-answer"))).filter_map(|m| m.quoted.as_ref()).map(|q| q.line.as_str()).collect();
        assert_eq!(lines.last(), Some(&shown), "{who}");
        assert!(!format!("{told:?}").contains("manager"), "{who}");
        h.open("s1", true);
        h.settle();
        h.told();
        h.clock.advance(Duration::from_secs(60));
    }
    // The last message of a space, in the list.
    let at = h.ms();
    h.fake(|c| {
        let s = c.spaces.iter_mut().find(|s| s.id == space_id("s0")).unwrap();
        s.messages.insert(0, mentioning("last", at, "bruno", "Ana Exemple"));
        s.at = at;
    });
    h.during(40);
    assert_eq!(row(&h.told(), "s0").unwrap().last_line, "Karim: Ask Bruno Lemaire first");
}

/// The first message of a conversation says for whom it is while no space has it, by the name the directory
/// gave, after a restart too.
#[test]
fn a_first_message_says_for_whom_it_is() {
    let mut h = harness(account(1));
    h.read_first();
    h.job(Job::People { ask: 7, query: "bruno@studio.example".into() });
    h.settle();
    h.fake(|c| c.cut = 1);
    h.told();
    h.job(Job::StartDirect { local: "webex-1".into(), to: DirectTo::Person(id("PEOPLE", "bruno")), text: text("Hello") });
    h.settle();
    let firsts = |told: &[Event]| told.iter().rev().find_map(|e| if let Event::Outbox { firsts, .. } = e { Some(firsts.clone()) } else { None });
    let whom = |name: &str, address: &str| Some(vec![First { local: "webex-1".into(), name: name.into(), address: address.into() }]);
    assert_eq!(firsts(&h.told()), whom("Bruno Lemaire", "bruno@studio.example"));
    let mut h = h.again();
    assert_eq!(firsts(&h.told()), whom("Bruno Lemaire", "bruno@studio.example"));
    h.during(120);
    let told = h.told();
    let state = told
        .iter()
        .rev()
        .find_map(|e| if let Event::Outbox { outgoing, .. } = e { outgoing.first().map(|o| (o.chat.clone(), o.state.clone())) } else { None });
    assert!(matches!(state, Some((chat, OutState::NotSent { .. })) if chat.is_empty()), "kept, no window waiting for it");
}

/// A conversation just begun is in the list, its message in it, before its window is told that it is there:
/// though the first copy, which the list waits for, still goes.
#[test]
fn a_conversation_begun_is_listed_at_once() {
    let mut h = harness(account(40));
    h.settle();
    h.told();
    h.job(Job::StartDirect { local: "webex-1".into(), to: DirectTo::Person(id("PEOPLE", "karim")), text: text("Hello") });
    h.settle();
    let told = h.told();
    let started = told.iter().position(|e| matches!(e, Event::Started { result: Ok(_), .. })).unwrap();
    let Event::Started { result: Ok(chat), .. } = &told[started] else { panic!() };
    let listed = |e: &Event| matches!(e, Event::Chats { rows, .. } if rows.iter().any(|r| r.id == *chat && r.last_line == "Hello"));
    assert!(told.iter().position(listed).is_some_and(|at| at < started), "{told:#?}");
}

/// A file waits for the antivirus when Webex asks to wait: it is said then, not once the hour is over.
#[test]
fn a_file_isnt_held_by_a_wait_of_webexs() {
    let dir = folder("held");
    let mut h = harness(account(1));
    h.shares("roof", &[&format!("{{api}}/contents/{}", file_id("plan"))]);
    h.read_first();
    h.w.d.files_dir = Some(dir);
    h.fake(|c| c.gets = vec![Got::new(423, &[("Retry-After", "20")], b"")]);
    h.job(Job::File { chat: space_id("s0"), message: message_id("roof"), attachment: file_id("plan"), to: None, unscanned: false });
    let heard = h.hears();
    h.w.hear(heard);
    h.settle();
    h.told();
    h.fake(|c| (c.limited, c.limited_times) = (Some((c.asked, Some("3600".into()))), 1));
    h.during(16);
    let told = h.told();
    let outcome = told.iter().find_map(|e| if let Event::File { outcome, .. } = e { Some(outcome.clone()) } else { None });
    assert_eq!(outcome, Some(FileOutcome::Failed { why: FileWhy::Busy, code: None }), "{told:?}");
}

/// A file dated before 1970 is as it was added, whichever part looks at it.
#[test]
fn a_file_dated_before_time_goes() {
    let dir = folder("dated");
    let path = dir.join("plan.pdf");
    std::fs::write(&path, b"%PDF").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(std::time::UNIX_EPOCH - Duration::from_secs(86_400)).unwrap();
    let mut h = harness(account(1));
    h.read_first();
    let file = Some(Part::File { path: path.to_str().unwrap().into() });
    h.job(Job::Send { chat: space_id("s0"), local: "webex-1".into(), text: text("Here"), reply_to: None, file });
    h.settle();
    let heard = h.hears();
    h.w.hear(heard);
    h.settle();
    assert_eq!(h.posts(), 1);
    let last = h.told().into_iter().rev().find_map(|e| if let Event::Outbox { outgoing, .. } = e { Some(outgoing) } else { None });
    assert_eq!(last, Some(vec![]));
}
