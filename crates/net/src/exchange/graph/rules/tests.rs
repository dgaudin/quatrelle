// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Inbox rules Graph runs, over the fake Graph server.

use quatrelle_model::organize::{Condition, Rule, RuleAction, RuleOrder};
use serde_json::json;

use crate::fakes::fake_graph::{self, Data, TOKEN};

mod whole;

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
        ..Default::default()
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

/// A rule of Quatrelle's deleted elsewhere, then changed here: the server no longer has its id,
/// so it's made anew with what it says now, as Exchange's. Written over the id that isn't there,
/// Graph answered 404 and the change stopped; deleting one already gone asks nothing.
#[test]
fn a_rule_gone_from_the_server_is_made_anew_with_what_it_says_now() {
    let server = fake_graph::serve(mailbox());
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let mut changed = news("News", "letters@example.org");
    changed.remote_id = Some("rule-gone".into());
    let ids = c.set_message_rules(&[(changed, None)], &["rule-old-gone".to_string()]).unwrap();
    let d = server.data.lock().unwrap();
    assert_eq!(d.message_rules.len(), 1, "{:?}", d.message_rules);
    assert_eq!(ids, vec![("News".to_string(), d.message_rules[0]["id"].as_str().unwrap_or_default().to_string())]);
    assert_eq!(d.message_rules[0]["conditions"]["senderContains"], json!(["letters@example.org"]), "what it says now");
    assert!(!d.calls.iter().any(|c| c.starts_with("PATCH") || c.starts_with("DELETE")), "{:?}", d.calls);
}

/// Graph writes rule by rule: the third refused, the first is changed there and the second made.
/// The answer gives the change's number back, and the rules as the server has them now, read
/// again, the folder one files mail in by its path here; one with an exception, which Quatrelle
/// can't say, without what it does.
#[test]
fn a_change_refused_in_the_middle_is_answered_with_what_the_server_has() {
    use quatrelle_model::job::Secret;
    use quatrelle_model::{AccountConfig, Event, Job, SyncStatus};
    let mut data = Data::default();
    let inbox = data.folder("Inbox", None, Some("inbox"));
    let kept = |id: &str, name: &str, from: &str| {
        json!({
            "id": id, "displayName": name, "sequence": 1, "isEnabled": true,
            "conditions": { "senderContains": [from], "subjectContains": null },
            "actions": { "moveToFolder": inbox, "markAsRead": true, "stopProcessingRules": true },
        })
    };
    data.message_rules =
        vec![kept("R1", "News", "news@example.org"), kept("R2", "Letters", "letters@example.org"), kept("R3", "Not mine", "x@example.org")];
    data.message_rules[2]["exceptions"] = json!({ "senderContains": ["ana@example.org"] });
    data.message_rule_refused = Some("Letters".into());
    let server = fake_graph::serve(data);
    let store = crate::fake::tests_store("graph-rules-refused-midway");
    let mut pool = crate::worker::Pool::new(store.clone(), std::sync::Arc::new(crate::worker::MemoryCredentials::default()));
    let until = |pool: &crate::worker::Pool, f: fn(&Event) -> bool| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while std::time::Instant::now() < end {
            if let Some(e) = pool.wait(std::time::Duration::from_millis(100)).filter(f) {
                return e;
            }
        }
        panic!("never came");
    };
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(TOKEN)) });
    until(&pool, |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let filed = |name: &str, from: &str, id: Option<&str>| Rule {
        actions: vec![RuleAction::MoveTo("INBOX".into()), RuleAction::MarkRead],
        stop: true,
        remote_id: id.map(str::to_string),
        ..news(name, from)
    };
    let rules = vec![
        filed("News", "daily@example.org", Some("R1")),
        filed("Receipts", "shop@example.org", None),
        filed("Letters", "post@example.org", Some("R2")),
    ];
    pool.submit(Job::SetServerRules { account: "a1".into(), rules, delete: Vec::new(), categories: Vec::new(), order: Vec::new(), change: 7 });
    let Event::ServerRules { error: Some(why), read: false, change: Some(7), now: Some(now), .. } =
        until(&pool, |e| matches!(e, Event::ServerRules { .. }))
    else {
        panic!("not a refusal of this change with the rules read again")
    };
    assert!(why.starts_with("the server refused"), "{why}");
    let sender = |id: &str| {
        let rule = now.iter().find(|f| f.id == id)?.rule.as_ref()?;
        assert!(rule.stop && rule.actions.contains(&RuleAction::MoveTo("INBOX".into())) && rule.actions.contains(&RuleAction::MarkRead), "{rule:?}");
        rule.conditions.first().cloned()
    };
    assert_eq!(sender("R1"), Some(Condition::From("daily@example.org".into())), "changed before the refusal");
    assert_eq!(sender("rule-1"), Some(Condition::From("shop@example.org".into())), "made before it");
    assert_eq!(sender("R2"), Some(Condition::From("letters@example.org".into())), "the one refused, as it was");
    assert!(
        now.iter().any(|f| f.id == "R3" && f.rule.as_ref().is_some_and(|r| r.exceptions == [Condition::From("ana@example.org".into())])),
        "{now:?}"
    );
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// One the server refuses is refused by its name, and those after it go.
#[test]
fn a_rule_refused_keeps_no_other_from_going() {
    let mut data = mailbox();
    data.message_rule_refused = Some("News".into());
    let server = fake_graph::serve(data);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let nothing = Rule { conditions: vec![Condition::From(String::new())], ..news("Nothing", "") };
    let why =
        c.set_message_rules(&[(news("News", "a@example.org"), None), (nothing, None), (news("Bills", "b@example.org"), None)], &[]).unwrap_err();
    let why = why.to_string();
    assert!(why.contains("“News”") && why.contains("“Nothing”") && !why.contains("Bills"), "{why}");
    let d = server.data.lock().unwrap();
    assert_eq!(d.message_rules.iter().map(|r| r["displayName"].as_str().unwrap_or_default()).collect::<Vec<_>>(), ["Bills"]);
}

/// The server's own rules, `(id, name, from)`, in their places from 1.
fn has(rules: &[(&str, &str, &str)]) -> Data {
    let mut data = mailbox();
    data.message_rules = (1..)
        .zip(rules)
        .map(|(n, (id, name, from))| {
            json!({
                "id": id, "displayName": name, "sequence": n, "isEnabled": true,
                "conditions": { "senderContains": [from] }, "actions": { "markAsRead": true },
            })
        })
        .collect();
    data
}

fn order(of: &[(Option<&str>, Option<usize>, bool)]) -> Vec<RuleOrder> {
    of.iter().map(|(id, sent, moved)| RuleOrder { id: id.map(str::to_string), sent: *sent, moved: *moved }).collect()
}

/// With a rule of Outlook's first there, a new one goes after the one it follows here, not before
/// it; those that change places take each other's.
#[test]
fn a_rule_goes_after_the_one_it_follows_here() {
    let server = fake_graph::serve(has(&[("T", "Theirs", "t@"), ("A", "One", "a@"), ("B", "Two", "b@"), ("Z", "Last", "z@")]));
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let places = || {
        let d = server.data.lock().unwrap();
        d.message_rules.iter().map(|r| (r["displayName"].as_str().unwrap().to_string(), r["sequence"].as_u64().unwrap())).collect::<Vec<_>>()
    };
    let told = |v: &[(&str, u64)]| v.iter().map(|(n, p)| (n.to_string(), *p)).collect::<Vec<_>>();
    let own = order(&[(Some("A"), None, false), (Some("B"), None, false), (Some("Z"), None, false), (None, Some(0), false), (None, Some(1), false)]);
    c.set_message_rules_among(&[(news("New", "n@"), None), (news("Newer", "m@"), None)], &[], &own).unwrap();
    assert_eq!(places(), told(&[("Theirs", 1), ("One", 2), ("Two", 3), ("Last", 4), ("New", 5), ("Newer", 6)]));
    let with = |name: &str, from: &str, id: &str| (Rule { remote_id: Some(id.into()), ..news(name, from) }, None);
    let own = order(&[(Some("B"), Some(0), true), (Some("A"), Some(1), true), (Some("Z"), Some(2), false)]);
    c.set_message_rules_among(&[with("Two", "b@", "B"), with("One", "a@", "A"), with("Last", "y@", "Z")], &[], &own).unwrap();
    assert_eq!(places()[..4], told(&[("Theirs", 1), ("One", 3), ("Two", 2), ("Last", 4)]), "one only changed stays");
}

/// A new rule of the same name and the same conditions as one of the account's not sent with it is
/// another: made, not written over it.
#[test]
fn a_rule_like_one_of_ours_is_made_beside_it() {
    let server = fake_graph::serve(has(&[("A", "News", "news@example.org")]));
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let new = Rule { actions: vec![RuleAction::Delete], ..news("News", "news@example.org") };
    let ids = c.set_message_rules_among(&[(new, None)], &[], &order(&[(Some("A"), None, false), (None, Some(0), false)])).unwrap();
    assert_eq!(ids, [("News".to_string(), "rule-1".to_string())]);
    let d = server.data.lock().unwrap();
    assert_eq!((d.message_rules.len(), &d.message_rules[0]["actions"]), (2, &json!({ "markAsRead": true })));
}
