// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a message larger than its new folder takes is refused at the gesture, with the
//! size allowed, before anything is asked of a server.

use quatrelle_model::job::transfer::target_server;

use super::*;

const MB: u32 = 1 << 20;

fn says(most: &str) -> String {
    format!("it is too large for its new folder, largest message allowed: {most}")
}

/// Plans (30 MB) and Budget (1 MB) in `a1`; `a2`'s server said `limits`.
fn limited(name: &str, limits: &Value) -> Session {
    let s = three_accounts(name, &["Plans", "Budget"]);
    let store = s.store.clone().unwrap();
    drop(s);
    let mut inbox = store.load_folder("a1", "INBOX").unwrap();
    for m in &mut inbox.messages {
        m.size = if m.subject == "Plans" { 30 * MB } else { MB };
    }
    store.save_folder("a1", "INBOX", &inbox).unwrap();
    store.save_account_doc("a2", "limits.json", limits).unwrap();
    open(store)
}

fn server() -> String {
    target_server(&imap("a2", "Home", "me@home.example"))
}

fn choose(s: &mut Session, subject: &str) {
    let key = s.list.iter().find(|m| m.subject == subject).unwrap().key.clone();
    s.run("list.select", &json!({"key": key.to_id()})).unwrap();
    s.take_jobs();
}

/// On its own, the command is refused; with others, they go and it stays.
#[test]
fn a_message_over_the_servers_limit_is_refused_at_once() {
    let mut s = limited("limits-all", &json!({"server": server(), "all": 25 * MB}));
    for command in ["mail.move", "mail.copy"] {
        choose(&mut s, "Plans");
        let e = s.run(command, &json!({"account": "a2", "folder": "Work"})).unwrap_err();
        assert!(e.to_string().ends_with(&says("25 MB")), "{e}");
        assert!(steps(&s.take_jobs()).is_empty());
    }
    let jobs = send_all(&mut s, "mail.move");
    assert_eq!(steps(&jobs), ["read 1"]);
    assert_eq!(lot(&s, 1).unwrap().entries.len(), 1);
    assert_eq!(s.list.iter().map(|m| m.subject.as_str()).collect::<Vec<_>>(), ["Plans"]);
    assert_eq!(said(&s), [format!("1 messages stay where they were: {}", says("25 MB"))]);
    done(s);
}

#[test]
fn a_folders_own_limit_is_the_one_that_counts() {
    let mut s = limited("limits-folder", &json!({"server": server(), "all": 25 * MB, "folders": {"Work": 512 * 1024, "INBOX": null}}));
    choose(&mut s, "Budget");
    let e = s.run("mail.move", &json!({"account": "a2", "folder": "Work"})).unwrap_err();
    assert!(e.to_string().ends_with(&says("512 KB")), "{e}");
    choose(&mut s, "Plans");
    s.run("mail.move", &json!({"account": "a2", "folder": "INBOX"})).unwrap();
    assert_eq!(steps(&s.take_jobs()), ["read 1"], "no limit there, the server said");
    done(s);
}

/// What another server said of itself, before the account's settings changed, counts for nothing;
/// nor does a file that can't be read.
#[test]
fn another_servers_limit_counts_for_nothing() {
    for (name, doc) in [("limits-other", json!({"server": "imap old.example:993 me", "all": 10})), ("limits-junk", json!([1, "x"]))] {
        let mut s = limited(name, &doc);
        choose(&mut s, "Plans");
        s.run("mail.move", &json!({"account": "a2", "folder": "Work"})).unwrap();
        assert_eq!(steps(&s.take_jobs()), ["read 1"], "{name}");
        done(s);
    }
}

/// Microsoft 365 says no limit: what is larger than one of its requests goes too.
#[test]
fn microsoft_365_is_asked_for_what_is_large() {
    let s = limited("limits-graph", &json!({}));
    let store = s.store.clone().unwrap();
    drop(s);
    let mut accounts = store.load_accounts().unwrap();
    accounts[1].graph = Some("https://graph.example/v1.0".into());
    store.save_accounts(&accounts).unwrap();
    let mut s = open(store);
    choose(&mut s, "Plans");
    s.run("mail.move", &json!({"account": "a2", "folder": "Work"})).unwrap();
    assert_eq!(steps(&s.take_jobs()), ["read 1"]);
    done(s);
}

/// A rule's mail too: it stays, once said, and nothing is asked for.
#[test]
fn a_rule_leaves_what_is_too_large() {
    let mut s = limited("limits-rule", &json!({"server": server(), "all": 25 * MB}));
    let rules = ["Plans", "Budget"].map(|subject| {
        json!({"name": subject, "enabled": true, "account": "a1", "conditions": [{"if": "subject", "value": subject}],
            "actions": [{"do": "moveToAccount", "value": {"account": "a2", "folder": "Work"}}]})
    });
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    s.take_jobs();
    s.run("rules.run", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    assert_eq!(steps(&s.take_jobs()), ["read 1"]);
    assert_eq!(lot(&s, 1).unwrap().entries.len(), 1);
    assert!(s.notices.iter().any(|n| n.error && n.text.ends_with(&says("25 MB"))), "{:?}", s.notices);
    done(s);
}
