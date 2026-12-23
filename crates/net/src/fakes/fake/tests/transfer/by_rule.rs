// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A rule that moves mail between two accounts, the session and the network layer playing
//! together: it gets there once, whatever the two servers are, and a rule there that would send
//! it back leaves it.

use super::session::Played;
use super::*;

fn rule(from: &str, to: &str) -> serde_json::Value {
    serde_json::json!({"name": from, "enabled": true, "account": from, "conditions": [{"if": "subject", "value": "one"}],
        "actions": [{"do": "moveToAccount", "value": {"account": to, "folder": "INBOX"}}]})
}

fn sent_and_left_there(from: Kind, to: Kind) {
    let what = format!("{from:?} to {to:?}");
    let store = store(&format!("by-rule-{from:?}-{to:?}"));
    let (from, to) = (Peer::new(from, "a1"), Peer::new(to, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "one"), false);
    from.deliver(&store, "INBOX", &mail("two", "two"), false);
    let mut p = Played::open(&store, &[&from, &to]);
    p.session.run("rules.set", &serde_json::json!({"rules": [rule("a1", "a2"), rule("a2", "a1")]})).unwrap();
    p.session.run("rules.run", &serde_json::json!({"account": "a1", "folder": "INBOX"})).unwrap();
    p.until(&format!("{what}: gone there"), |_, _| to.held(&store, "INBOX").len() == 1 && from.held(&store, "INBOX").len() == 1);
    p.session.run("mail.sync", &serde_json::json!({})).unwrap();
    p.until(&format!("{what}: seen there"), |_, _| keys(&store, "a2", "INBOX").len() == 1);
    // Long enough for the rule there to have taken it, and for it to be back.
    let end = Instant::now() + Duration::from_secs(1);
    p.until("a while", |_, _| Instant::now() > end);
    assert_eq!(subjects(&to.held(&store, "INBOX")), ["one"], "{what}");
    assert_eq!(subjects(&from.held(&store, "INBOX")), ["two"], "{what}");
    assert!(store.transfer_lots("a2").unwrap().0.is_empty(), "{what}: nothing sent back");
    assert!(p.session.undo.is_empty(), "{what}: not the user's doing");
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn a_rule_takes_mail_from_imap_to_jmap_once() {
    sent_and_left_there(Kind::Imap, Kind::Jmap);
}

#[test]
fn a_rule_takes_mail_from_exchange_to_imap_once() {
    sent_and_left_there(Kind::Ews, Kind::Imap);
}

#[test]
fn a_rule_takes_mail_from_jmap_to_microsoft_365_once() {
    sent_and_left_there(Kind::Jmap, Kind::Graph);
}

#[test]
fn a_rule_takes_mail_from_microsoft_365_to_exchange_once() {
    sent_and_left_there(Kind::Graph, Kind::Ews);
}

/// The same message written to both of the user's addresses: the one the other account gets by itself is
/// new mail there, come before the copy the rule brings (`first`) or after; the copy is not, whatever
/// numbers its server gives.
fn the_same_come_by_itself_is_new(to: Kind, first: bool) {
    let what = format!("to {to:?}, first: {first}");
    let store = store(&format!("by-rule-both-{to:?}-{first}"));
    let (from, to) = (Peer::new(Kind::Imap, "a1"), Peer::new(to, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "same"), false);
    let mut p = Played::open(&store, &[&from, &to]);
    p.session.run("rules.set", &serde_json::json!({"rules": [rule("a1", "a2")]})).unwrap();
    p.hold = true;
    p.session.run("rules.run", &serde_json::json!({"account": "a1", "folder": "INBOX"})).unwrap();
    p.until(&format!("{what}: about to be filed"), |p, _| !p.held.is_empty());
    let by_itself = mail("by itself", "same");
    if first {
        to.deliver(&store, "INBOX", &by_itself, false);
    }
    p.hold = false;
    let mut new = Vec::new();
    p.until(&format!("{what}: gone from here"), |p, _| {
        new.extend(p.session.take_new_mail());
        from.held(&store, "INBOX").is_empty()
    });
    if !first {
        to.deliver(&store, "INBOX", &by_itself, false);
    }
    p.session.run("mail.sync", &serde_json::json!({})).unwrap();
    p.until(&format!("{what}: both there"), |p, _| {
        new.extend(p.session.take_new_mail());
        !new.is_empty() && keys(&store, "a2", "INBOX").len() == 2
    });
    assert_eq!(new.iter().map(|m| (m.key.account.as_str(), m.subject.as_str())).collect::<Vec<_>>(), [("a2", "by itself")], "{what}");
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn the_same_message_come_by_itself_to_exchange_is_new() {
    the_same_come_by_itself_is_new(Kind::Ews, true);
    the_same_come_by_itself_is_new(Kind::Ews, false);
}

#[test]
fn the_same_message_come_by_itself_to_microsoft_365_is_new() {
    the_same_come_by_itself_is_new(Kind::Graph, true);
    the_same_come_by_itself_is_new(Kind::Graph, false);
}

#[test]
fn the_same_message_come_by_itself_to_jmap_is_new() {
    the_same_come_by_itself_is_new(Kind::Jmap, true);
    the_same_come_by_itself_is_new(Kind::Jmap, false);
}

#[test]
fn the_same_message_come_by_itself_to_imap_is_new() {
    the_same_come_by_itself_is_new(Kind::Imap, true);
    the_same_come_by_itself_is_new(Kind::Imap, false);
}
