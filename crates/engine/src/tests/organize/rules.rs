// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the rules run here on mail as it arrives, whose text they may have to wait
//! for; what they send by themselves, and what keeps them from sending; what is asked first.

use quatrelle_model::organize::{Condition, Rule, RuleAction};
use quatrelle_model::{Folder, ListChange};

use super::*;

mod asked;
mod guarded;
mod sending;
mod unsure;

const ME: &str = "riley@studio.example";

/// An IMAP account with its folders.
fn account(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": ME, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    folders(&mut s, &id);
    // One that was there already: what comes after is new.
    arrives(&mut s, &id, "INBOX", 1, "older@example.org", "Older", "");
    s.take_jobs();
    (s, id)
}

/// The account's folders, as its server lists them (the network layer keeps them, not the engine).
fn folders(s: &mut Session, id: &str) {
    let list = [
        ("INBOX", FolderRole::Inbox),
        ("Sent", FolderRole::Sent),
        ("Trash", FolderRole::Trash),
        ("Clients", FolderRole::Other),
        ("Copies", FolderRole::Other),
    ];
    let f = |(p, role): (&str, FolderRole)| Folder { account: id.to_string(), path: p.into(), role, selectable: true, ..Default::default() };
    s.apply(Event::Folders { account: id.to_string(), folders: list.into_iter().map(f).collect() });
}

fn source(from: &str, subject: &str, head: &str, body: &str) -> Vec<u8> {
    format!("From: {from}\r\nTo: {ME}\r\nSubject: {subject}\r\nMessage-ID: <m@example.org>\r\n{head}\r\n{body}\r\n").into_bytes()
}

/// A sync brings a message into `folder`: its key.
fn arrives(s: &mut Session, id: &str, folder: &str, uid: u32, from: &str, subject: &str, to: &str) -> MessageKey {
    arrives_as(s, id, folder, uid, from, subject, to, |_| {})
}

/// The same, the summary changed first.
#[allow(clippy::too_many_arguments)]
fn arrives_as(s: &mut Session, id: &str, folder: &str, uid: u32, from: &str, subject: &str, to: &str, so: impl Fn(&mut Summary)) -> MessageKey {
    let key = MessageKey { account: id.into(), folder: folder.into(), validity: 7, uid };
    let mut m = Summary {
        key: key.clone(),
        message_id: format!("m{uid}@example.org"),
        from: EmailAddress::new("", from),
        to: vec![EmailAddress::new("", if to.is_empty() { ME } else { to })],
        subject: subject.into(),
        date: NOW,
        size: 900,
        ..Default::default()
    };
    so(&mut m);
    let store = s.store.clone().unwrap();
    let mut st = store.load_folder(id, folder).unwrap_or_default();
    st.validity = 7;
    st.messages.retain(|x| x.key.uid != uid);
    st.messages.insert(0, m.clone());
    store.save_folder(id, folder, &st).unwrap();
    let (count, print) = (st.messages.len(), ListChange::print(st.messages.iter().map(|m| m.key.uid)));
    let change = ListChange { validity: 7, upserts: vec![m], removed: Vec::new(), count, print };
    s.apply(Event::FolderSynced { account: id.into(), folder: folder.into(), change: Box::new(change) });
    key
}

/// The rule the person made, having been shown whom it sends to.
fn keep(s: &mut Session, r: Rule) {
    let mut rules = s.rules.clone();
    rules.push(r);
    let out = s.run("rules.set", &json!({"rules": rules, "confirmed": true})).unwrap();
    assert!(out.get("ask").is_none(), "{out}");
    s.take_jobs();
}

fn rule(conditions: Vec<Condition>, actions: Vec<RuleAction>) -> Rule {
    Rule { name: "Mine".into(), conditions, actions, ..Default::default() }
}

fn body(word: &str) -> Condition {
    Condition::Body(vec![word.into()])
}

/// The folder a message was moved to by the jobs queued, `gone` when it was deleted for good.
fn moved(jobs: &[Job]) -> Vec<String> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::Apply { op: Op::Move { to, .. }, .. } => Some(to.clone()),
            Job::Apply { op: Op::Expunge { .. }, .. } => Some("gone".into()),
            Job::Apply { op: Op::Copy { to, .. }, .. } => Some(format!("copy {to}")),
            _ => None,
        })
        .collect()
}

fn fetches(jobs: &[Job]) -> usize {
    jobs.iter().filter(|j| matches!(j, Job::FetchBody { .. })).count()
}

/// A rule that looks at the text waits for it, and only a message its text decides on does.
#[test]
fn a_rule_on_the_text_waits_for_it() {
    let (mut s, id) = account("rules-text");
    keep(&mut s, rule(vec![Condition::From("ann@".into()), body("invoice")], vec![RuleAction::MoveTo("Clients".into())]));
    // Not from her: nothing to read.
    arrives(&mut s, &id, "INBOX", 2, "bob@example.org", "Lunch", "");
    assert_eq!(fetches(&s.take_jobs()), 0);
    let key = arrives(&mut s, &id, "INBOX", 3, "ann@example.org", "Hello", "");
    let jobs = s.take_jobs();
    assert_eq!((fetches(&jobs), moved(&jobs).len()), (1, 0), "asked for, nothing done yet: {jobs:?}");
    s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "Here is your INVOICE") });
    assert_eq!(moved(&s.take_jobs()), ["Clients"]);
    let key = arrives(&mut s, &id, "INBOX", 4, "ann@example.org", "Hello", "");
    s.take_jobs();
    s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "See you") });
    assert!(moved(&s.take_jobs()).is_empty());
    done(s);
}

/// "Except if the text says X" isn't "the text says nothing": a message whose text never comes
/// isn't deleted, and a rule after one that would have stopped there doesn't run either.
#[test]
fn what_cant_be_read_is_neither_true_nor_false() {
    let (mut s, id) = account("rules-unread");
    let kept = Rule { exceptions: vec![body("contract")], stop: true, ..rule(vec![Condition::From("ann@".into())], vec![RuleAction::DeleteForGood]) };
    keep(&mut s, kept);
    keep(&mut s, rule(vec![Condition::Subject("hello".into())], vec![RuleAction::MoveTo("Clients".into())]));
    let key = arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    assert_eq!(fetches(&s.take_jobs()), 1);
    s.apply(Event::BodyFailed { key: key.clone(), error: "offline".into() });
    s.tick();
    assert_eq!(fetches(&s.take_jobs()), 0, "not at once");
    s.clock.now += 3600;
    s.tick();
    assert_eq!(fetches(&s.take_jobs()), 1, "tried again");
    s.apply(Event::BodyFailed { key: key.clone(), error: "offline".into() });
    s.clock.now += 4 * 86_400;
    s.tick();
    assert!(moved(&s.take_jobs()).is_empty(), "given up: left as it came");
    // The text said it isn't one to delete; and one it doesn't keep is.
    for (uid, text, does) in [(3, "the Contract", vec![]), (4, "spam", vec!["gone".to_string()])] {
        let key = arrives(&mut s, &id, "INBOX", uid, "ann@example.org", "Hi", "");
        s.apply(Event::Body { key, raw: source("ann@example.org", "Hi", "", text) });
        assert_eq!(moved(&s.take_jobs()), does, "{text}");
    }
    // Encrypted, its text isn't known.
    let key = arrives(&mut s, &id, "INBOX", 5, "ann@example.org", "Hi", "");
    let sealed = source("ann@example.org", "Hi", "Content-Type: application/pkcs7-mime; smime-type=enveloped-data; name=smime.p7m\r\n", "MIIB");
    s.apply(Event::Body { key, raw: sealed });
    assert!(moved(&s.take_jobs()).is_empty());
    done(s);
}

/// What waits is there again after a restart, and is run once.
#[test]
fn what_waits_survives_a_restart() {
    let (mut s, id) = account("rules-restart");
    keep(&mut s, rule(vec![body("invoice")], vec![RuleAction::MoveTo("Clients".into())]));
    let key = arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    let store = s.store.clone();
    drop(s);
    let mut s = Session::open(store.clone(), quatrelle_model::dates::Clock::new(NOW + 60, 0));
    folders(&mut s, &id);
    s.tick();
    assert_eq!(fetches(&s.take_jobs()), 1);
    s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "invoice") });
    assert_eq!(moved(&s.take_jobs()), ["Clients"]);
    drop(s);
    let mut s = Session::open(store, quatrelle_model::dates::Clock::new(NOW + 120, 0));
    s.tick();
    assert_eq!(fetches(&s.take_jobs()), 0);
    done(s);
}

/// Copied, then moved where the last rule says; told of in a notification of its own.
#[test]
fn a_rule_copies_moves_and_tells() {
    let (mut s, id) = account("rules-copy");
    let does = vec![RuleAction::MoveTo("Clients".into()), RuleAction::CopyTo("Copies".into()), RuleAction::Notify(" Ann wrote ".into())];
    keep(&mut s, rule(vec![Condition::ToMe], does));
    arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "team@studio.example");
    assert!(moved(&s.take_jobs()).is_empty(), "not to me");
    arrives(&mut s, &id, "INBOX", 3, "ann@example.org", "Hello", "");
    assert_eq!(moved(&s.take_jobs()), ["copy Copies", "Clients"]);
    let alerts = s.take_rule_alerts();
    assert_eq!(alerts.iter().map(|a| (a.text.as_str(), a.subject.as_str())).collect::<Vec<_>>(), [("Ann wrote", "Hello")]);
    assert!(s.take_rule_alerts().is_empty());
    done(s);
}

/// A rule the server ran already isn't run twice where twice isn't once.
#[test]
fn what_the_server_did_is_not_done_again() {
    let (mut s, id) = account("rules-there");
    let there = Rule {
        account: Some(id.clone()),
        server: true,
        ..rule(vec![Condition::From("ann@".into())], vec![RuleAction::Redirect(vec!["zoe@example.org".into()]), RuleAction::CopyTo("Copies".into())])
    };
    keep(&mut s, there);
    assert!(s.rules[0].server);
    arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    let jobs = s.take_jobs();
    assert!(moved(&jobs).is_empty() && fetches(&jobs) == 0 && !jobs.iter().any(|j| matches!(j, Job::Send { .. })), "{jobs:?}");
    done(s);
}

/// A rule for the mail sent files its copy in Sent, and leaves alone what a sync brings back.
#[test]
fn a_rule_for_sent_mail_files_what_goes() {
    let (mut s, id) = account("rules-sent");
    arrives(&mut s, &id, "Sent", 1, ME, "Before", "ann@example.org");
    keep(&mut s, Rule { sent: true, ..rule(vec![Condition::To("ann@".into())], vec![RuleAction::MoveTo("Clients".into())]) });
    assert!(moved(&s.take_jobs()).is_empty(), "not what was there");
    arrives(&mut s, &id, "Sent", 2, ME, "Hello", "ann@example.org");
    assert_eq!(moved(&s.take_jobs()), ["Clients"]);
    // Not hers, moved there by hand; nor a message that comes in.
    arrives(&mut s, &id, "Sent", 3, "bob@example.org", "Hello", "ann@example.org");
    arrives(&mut s, &id, "INBOX", 4, "bob@example.org", "Hello", "ann@example.org");
    assert!(moved(&s.take_jobs()).is_empty());
    let sends = Rule { sent: true, ..rule(vec![Condition::ToMe], vec![RuleAction::Forward(vec!["zoe@example.org".into()])]) };
    assert!(s.run("rules.add", &json!({"rule": sends, "confirmed": true})).is_err());
    done(s);
}
