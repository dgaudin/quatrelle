// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Exchange's rules changed elsewhere or refused: a rule of Quatrelle's deleted in another
//! program is deleted here too (as in Outlook), never sent back with its old content; a change
//! the server refuses leaves the list as the server has it.

use quatrelle_model::organize::{Condition, Rule, RuleAction};

use super::*;

/// A session whose account is on Exchange, and its id.
pub(super) fn exchange(name: &str) -> (Session, String) {
    let mut s = sample_session(name);
    s.accounts[0].config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    let account = s.accounts[0].config.id.clone();
    (s, account)
}

/// A rule of the account's the server runs, testing the subject for `word`.
pub(super) fn invoices(account: &str, word: &str, id: Option<&str>) -> Rule {
    Rule {
        name: "Invoices".into(),
        enabled: true,
        account: Some(account.to_string()),
        conditions: vec![Condition::Subject(word.into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: id.map(str::to_string),
        priority: None,
        refused: None,
        ..Default::default()
    }
}

/// The server's answer to the change `change`, or a read of its rules (`None`).
pub(super) fn rules_event(account: &str, ids: &[(&str, &str)], cleared: &[&str], error: Option<&str>, change: Option<u64>) -> Event {
    Event::ServerRules {
        account: account.to_string(),
        ids: ids.iter().map(|(n, i)| (n.to_string(), i.to_string())).collect(),
        others: Vec::new(),
        cleared: cleared.iter().map(|c| c.to_string()).collect(),
        error: error.map(str::to_string),
        watch: Vec::new(),
        read: change.is_none(),
        change,
        now: None,
    }
}

/// The number of the last change to the rules sent.
pub(super) fn last(s: &Session) -> Option<u64> {
    Some(s.rule_changes)
}

pub(super) fn sets(s: &mut Session) -> Vec<Vec<Rule>> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::SetServerRules { rules, .. } => Some(rules),
            _ => None,
        })
        .collect()
}

/// A rule of Quatrelle's the server no longer has, with no change of it on its way there, was
/// deleted elsewhere: it goes here too, and isn't sent again (made anew, it came back with its
/// old content). One changed here whose change is on its way when the read says it's gone is
/// kept: the change makes it anew, and its new id comes back.
#[test]
fn a_rule_deleted_elsewhere_is_deleted_here_too() {
    let (mut s, account) = exchange("rules-deleted-elsewhere");
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice", None)] })).unwrap();
    assert_eq!(sets(&mut s).len(), 1);
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R1")], &[], None, n));
    assert_eq!(s.rules[0].remote_id.as_deref(), Some("R1"));
    // Read on connecting: gone from the server.
    s.apply(rules_event(&account, &[], &["R1"], None, None));
    assert!(s.rules.is_empty(), "deleted here too: {:?}", s.rules);
    s.apply(Event::Status { account: account.clone(), status: SyncStatus::Syncing { folder: "INBOX".into() } });
    s.apply(Event::Status { account: account.clone(), status: SyncStatus::Online { at: NOW } });
    assert!(sets(&mut s).is_empty(), "not sent back");

    // Made again, then changed here; the read that says it's gone comes before the change's
    // answer: kept, and the change's answer gives it its new id.
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice", None)] })).unwrap();
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R2")], &[], None, n));
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice due", Some("R2"))] })).unwrap();
    assert_eq!(sets(&mut s).len(), 2);
    s.apply(rules_event(&account, &[], &["R2"], None, None));
    assert_eq!(s.rules.len(), 1, "its change on its way: kept");
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R3")], &[], None, n));
    assert_eq!(s.rules[0].remote_id.as_deref(), Some("R3"));
    assert_eq!(s.rules[0].conditions, vec![Condition::Subject("invoice due".into())]);
}

/// The server refused a change for a rule it names: that one stays, marked refused; the other
/// stays as asked, still to be sent, as what the server did of it isn't known. A refusal that names
/// none puts the rules back as they were, with their ids: one deleted is back. A refusal that may pass (the network) leaves
/// the change as asked, to go again.
#[test]
fn a_refused_change_leaves_the_rules_as_the_server_has_them() {
    let (mut s, account) = exchange("rules-refused-put-back");
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice", None)] })).unwrap();
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R1")], &[], None, n));
    s.take_jobs();
    let mut receipts = invoices(&account, "receipt", None);
    receipts.name = "Receipts".into();
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice due", Some("R1")), receipts] })).unwrap();
    assert_eq!(sets(&mut s).len(), 1);
    let why = "the server refused: The rule operations aren't valid. (ErrorInboxRulesValidationError): \"Receipts\": Conditions InvalidValue";
    let n = last(&s);
    s.apply(rules_event(&account, &[], &[], Some(why), n));
    let names: Vec<&str> = s.rules.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, ["Invoices", "Receipts"]);
    assert_eq!(s.rules[0], invoices(&account, "invoice due", Some("R1")), "it wasn't refused");
    assert!(s.rule_waits(&s.rules[0]) && !s.rule_waits(&s.rules[1]));
    assert!(s.rules[1].remote_id.is_none() && s.rules[1].refused.as_deref() == Some(why), "{:?}", s.rules[1]);
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("Conditions InvalidValue")), "{:?}", s.notices);
    // Kept so: a restart finds it still to be sent.
    let again = Session::open(Some(Store::open(s.store.clone().unwrap().root()).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(again.rule_waits(&again.rules[0]));

    // Deleted here, refused: back.
    s.run("rules.set", &json!({ "rules": [] })).unwrap();
    assert!(s.rules.is_empty());
    let n = last(&s);
    s.apply(rules_event(&account, &[], &[], Some("the server refused: access denied"), n));
    assert_eq!(s.rules.first().map(|r| r.remote_id.as_deref()), Some(Some("R1")), "{:?}", s.rules);
    assert_eq!(s.rules[0].conditions, vec![Condition::Subject("invoice".into())], "as the server runs it");

    // The network: the change stays as asked.
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice due", Some("R1"))] })).unwrap();
    let n = last(&s);
    s.apply(rules_event(&account, &[], &[], Some("network: unreachable"), n));
    assert_eq!(s.rules[0].conditions, vec![Condition::Subject("invoice due".into())]);
}

/// An answer is its own change's, by its number: a rule made in Outlook turned off there, whose
/// list couldn't be read back, answers that change alone. The one after it done, then the last
/// refused, the rules shown are those of the one done. (Answers were taken in turn, each for the
/// change before its own, and what the server had was never shown again.)
#[test]
fn a_refusal_is_its_own_changes_not_the_one_before() {
    let (mut s, account) = exchange("rules-refused-its-own");
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice", None)] })).unwrap();
    let made = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R1")], &[], None, made));
    s.foreign_rules.push(quatrelle_model::organize::ForeignRule {
        account: account.clone(),
        id: "R8".into(),
        name: "Made in Outlook".into(),
        enabled: true,
        runnable: false,
        rule: None,
        summary: quatrelle_model::organize::RuleSummary::default(),
    });
    s.set_server_rule_enabled(&account, "R8", false, false).unwrap();
    let off = last(&s);
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice due", Some("R1"))] })).unwrap();
    let due = last(&s);
    s.run("rules.set", &json!({ "rules": [invoices(&account, "invoice final", Some("R1"))] })).unwrap();
    let last = last(&s);
    let mut unread = rules_event(&account, &[], &[], Some("network: reset"), off);
    if let Event::ServerRules { read, .. } = &mut unread {
        *read = true;
    }
    s.apply(unread);
    s.apply(rules_event(&account, &[("Invoices", "R1")], &[], None, due));
    s.apply(rules_event(&account, &[], &[], Some("the server refused: Conditions InvalidValue"), last));
    assert_eq!(s.rules, vec![invoices(&account, "invoice due", Some("R1"))], "what the change before it made");
}
