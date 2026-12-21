// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Inbox rules Graph runs, over the fake Graph server.

use quatrelle_model::organize::{Condition, Rule, RuleAction};
use serde_json::json;

use crate::fakes::fake_graph::{self, Data, TOKEN};

/// A mailbox with its Inbox, as the client connects to.
fn mailbox() -> Data {
    let mut data = Data::default();
    data.folder("Inbox", None, Some("inbox"));
    data
}

/// A rule Quatrelle sends to the server: news from `from` marked read.
fn news(name: &str, from: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::From(from.into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
    }
}

/// A rule sent once already, whose answer was lost (Quatrelle closed, the connection cut before
/// the id was kept): the server has it, by the same name and the same conditions. Sent again,
/// it's written over and its id kept, not made a second time. Before, Graph ran two.
#[test]
fn a_rule_the_server_has_already_is_written_over_not_made_again() {
    let mut data = mailbox();
    data.message_rules = vec![json!({
        "id": "rule-kept",
        "displayName": "News",
        "sequence": 1,
        "isEnabled": true,
        "conditions": { "senderContains": ["news@example.org"] },
        "actions": { "markAsRead": true },
    })];
    let server = fake_graph::serve(data);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let ids = c.set_message_rules(&[(news("News", "news@example.org"), None)], &[]).unwrap();
    assert_eq!(ids, vec![("News".to_string(), "rule-kept".to_string())]);
    let d = server.data.lock().unwrap();
    assert_eq!(d.message_rules.len(), 1, "{:?}", d.message_rules);
    assert!(d.calls.iter().any(|c| c.starts_with("PATCH /me/mailFolders/inbox/messageRules/rule-kept")), "{:?}", d.calls);
}

/// One of the same name that tests something else is someone else's (made in Outlook): left as it
/// is, and Quatrelle's made beside it. So is one that a rule already sent claims.
#[test]
fn a_rule_of_the_same_name_that_tests_otherwise_is_left_alone() {
    let mut data = mailbox();
    let theirs = json!({
        "id": "rule-theirs",
        "displayName": "News",
        "isEnabled": true,
        "conditions": { "senderContains": ["letters@example.com"] },
        "actions": { "delete": true },
    });
    data.message_rules = vec![theirs.clone()];
    let server = fake_graph::serve(data);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let ids = c.set_message_rules(&[(news("News", "news@example.org"), None)], &[]).unwrap();
    assert_eq!(ids.len(), 1);
    assert_ne!(ids[0].1, "rule-theirs");
    let d = server.data.lock().unwrap();
    assert_eq!(d.message_rules.len(), 2);
    assert_eq!(d.message_rules[0], theirs);
}

/// Two rules wanted, one server rule like both: only the first takes it, the second is made.
#[test]
fn a_server_rule_is_taken_by_one_rule_only() {
    let mut data = mailbox();
    data.message_rules = vec![json!({
        "id": "rule-kept",
        "displayName": "News",
        "conditions": { "senderContains": ["news@example.org"] },
        "actions": { "markAsRead": true },
    })];
    let server = fake_graph::serve(data);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let wanted = [(news("News", "news@example.org"), None), (news("News", "news@example.org"), None)];
    c.set_message_rules(&wanted, &[]).unwrap();
    assert_eq!(server.data.lock().unwrap().message_rules.len(), 2);
}

/// The rule taken as the server's own is the one the change was about: the id it had here, to be
/// deleted, isn't deleted after it's written over (the rule was lost), nor twice.
#[test]
fn a_rule_taken_as_the_servers_own_is_not_deleted_after() {
    let mut data = mailbox();
    data.message_rules = vec![json!({
        "id": "rule-kept",
        "displayName": "News",
        "conditions": { "senderContains": ["news@example.org"] },
        "actions": { "markAsRead": true },
    })];
    let server = fake_graph::serve(data);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let gone = ["rule-kept".to_string(), "rule-kept".to_string()];
    let ids = c.set_message_rules(&[(news("News", "news@example.org"), None)], &gone).unwrap();
    assert_eq!(ids, vec![("News".to_string(), "rule-kept".to_string())]);
    let d = server.data.lock().unwrap();
    assert_eq!(d.message_rules.len(), 1, "{:?}", d.message_rules);
    assert!(!d.calls.iter().any(|c| c.starts_with("DELETE")), "{:?}", d.calls);
}
