// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change to Quatrelle's rules that its server did in part: what waits stays to be sent, two
//! rules of one name stay two, and a refusal is about the rules it names alone.

use quatrelle_model::organize::{Condition, Rule, RuleAction};

use super::elsewhere::{exchange, last, rules_event, sets};
use super::unsent::{named, offline, online, row, sent, shown, there, with_rules};
use super::*;

/// The names of the rules the change queued writes.
fn names(s: &mut Session) -> Vec<String> {
    sent(s).into_iter().flat_map(|(w, _)| w).map(|(n, _)| n).collect()
}

/// A rule changed whose folder isn't on the server is left by the work: it isn't taken for sent.
/// It goes with the next change, and at the next connection, and the list says so meanwhile.
#[test]
fn a_rule_the_work_leaves_is_still_to_be_sent() {
    let (mut s, account) = with_rules("rules-left-waiting", &[("Invoices", "invoice"), ("Orders", "order")]);
    let due = named(&account, "Invoices", "invoice due", Some("R1"));
    s.run("rules.set", &json!({ "rules": [&due, &s.rules[1]] })).unwrap();
    assert_eq!(names(&mut s), ["Invoices"]);
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "")], &[], None, n));
    assert_eq!(shown(&s)[0], row("Invoices", "invoice due", Some("R1")));
    assert!(s.rule_waits(&s.rules[0]) && !s.rule_waits(&s.rules[1]));
    s.run("rules.set", &json!({ "rules": [&s.rules[0], &named(&account, "Orders", "order due", Some("R2"))] })).unwrap();
    assert_eq!(names(&mut s), ["Invoices", "Orders"], "with the next change");
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", ""), ("Orders", "R2")], &[], None, n));
    offline(&mut s, &account);
    online(&mut s, &account);
    assert_eq!(names(&mut s), ["Invoices"], "at the next connection");
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R1")], &[], None, n));
    assert!(!s.rule_waits(&s.rules[0]));
    offline(&mut s, &account);
    online(&mut s, &account);
    assert!(names(&mut s).is_empty());
    done(s);
}

/// What goes to Exchange says where each rule is among the account's own, those not sent too.
#[test]
fn a_change_says_the_order_of_the_rules() {
    let (mut s, account) = with_rules("rules-order", &[("Invoices", "invoice"), ("Orders", "order"), ("News", "news")]);
    let new = named(&account, "Letters", "letter", None);
    s.run("rules.set", &json!({ "rules": [&s.rules[1], &s.rules[0], &new, &s.rules[2]] })).unwrap();
    let order = s.take_jobs().into_iter().find_map(|j| if let Job::SetServerRules { order, .. } = j { Some(order) } else { None }).unwrap();
    let said: Vec<_> = order.iter().map(|o| (o.id.as_deref(), o.sent, o.moved)).collect();
    assert_eq!(said, [(Some("R2"), Some(0), true), (Some("R1"), Some(1), true), (None, Some(2), false), (Some("R3"), None, false)]);
    done(s);
}

/// Two new rules of one name: the id that comes is that of the one that was made. A rule that has
/// an id never takes the one made for another of its name, removed here meanwhile.
#[test]
fn two_rules_of_one_name_keep_their_own_ids() {
    let (mut s, account) = with_rules("rules-one-name", &[("News", "news")]);
    let new = [named(&account, "News", "paper", None), named(&account, "News", "letter", None)];
    s.run("rules.set", &json!({ "rules": [&s.rules[0], &new[0], &new[1]] })).unwrap();
    let n = last(&s);
    s.apply(rules_event(&account, &[("News", ""), ("News", "R5")], &[], None, n));
    assert_eq!(shown(&s), [row("News", "news", Some("R1")), row("News", "paper", None), row("News", "letter", Some("R5"))]);
    let more = named(&account, "News", "gazette", None);
    s.rules.remove(1);
    s.run("rules.set", &json!({ "rules": [&s.rules[0], &s.rules[1], &more] })).unwrap();
    let n = last(&s);
    s.rules.truncate(1);
    s.apply(rules_event(&account, &[("News", "R6")], &[], None, n));
    assert_eq!(shown(&s), [row("News", "news", Some("R1"))]);
    done(s);
}

/// The server refused one rule by its name, and its rules couldn't be read again: that one is
/// shown as it was, the others as asked, and they go again, as it isn't known that they went.
#[test]
fn a_refusal_not_read_again_puts_back_the_rule_it_names_alone() {
    let (mut s, account) = with_rules("rules-refused-unread", &[("Invoices", "invoice"), ("Orders", "order"), ("Old", "old")]);
    let rules = [
        named(&account, "Invoices", "invoice due", Some("R1")),
        named(&account, "Orders", "order due", Some("R2")),
        named(&account, "Letters", "letter", None),
    ];
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    s.take_jobs();
    let n = last(&s);
    s.apply(rules_event(&account, &[], &[], Some("the server refused: the rule “Orders” was changed elsewhere"), n));
    let as_shown = [row("Invoices", "invoice due", Some("R1")), row("Orders", "order", Some("R2")), row("Letters", "letter", None)];
    assert_eq!(shown(&s), as_shown);
    assert!(s.rules.iter().all(|r| r.refused.is_none()), "{:?}", s.rules);
    offline(&mut s, &account);
    online(&mut s, &account);
    let went = [("Invoices", "invoice due"), ("Letters", "letter")].map(|(n, w)| (n.to_string(), w.to_string()));
    assert_eq!(sent(&mut s), [(went.to_vec(), vec!["R3".to_string()])]);
    // Read again, what it did isn't sent again.
    let n = last(&s);
    let has = [named(&account, "Invoices", "invoice due", Some("R1")), named(&account, "Orders", "order", Some("R2"))];
    let mut e = rules_event(&account, &[], &[], Some("the server refused: the rule “Letters”: no"), n);
    if let Event::ServerRules { now, .. } = &mut e {
        *now = Some(has.into_iter().map(there).collect());
    }
    s.apply(e);
    assert_eq!(shown(&s), as_shown);
    assert!(s.rules[2].refused.is_some());
    offline(&mut s, &account);
    online(&mut s, &account);
    assert!(sent(&mut s).is_empty());
    done(s);
}

/// A rule turned off as Quatrelle opens is still to be turned off on its server when Quatrelle was
/// closed again before it connected.
#[test]
fn a_rule_turned_off_at_the_start_goes_to_the_server_later() {
    let (mut s, account) = exchange("rules-off-unsent");
    let losing = Rule { conditions: vec![Condition::NotToMe], actions: vec![RuleAction::DeleteForGood], ..named(&account, "Strangers", "x", None) };
    s.run("rules.set", &json!({ "rules": [losing], "confirmed": true })).unwrap();
    let n = last(&s);
    s.apply(rules_event(&account, &[("Strangers", "sieve:Strangers")], &[], None, n));
    let root = s.store.clone().unwrap().root().to_path_buf();
    drop(s);
    // The account is on IMAP in its file: its server runs a script.
    let open = || Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    let first = open();
    assert!(!first.rules[0].enabled);
    drop(first);
    let mut s = open();
    s.take_jobs();
    online(&mut s, &account);
    let went = sets(&mut s);
    assert_eq!(went.iter().flatten().map(|r| (r.name.as_str(), r.enabled)).collect::<Vec<_>>(), [("Strangers", false)]);
    done(s);
}

/// An agent gives back the rules the server has, and no new one under the name of one of them.
#[test]
fn an_agent_puts_no_new_rule_on_the_server_by_a_name() {
    let (mut s, account) = with_rules("rules-agent-name", &[("Invoices", "invoice"), ("Orders", "order")]);
    s.prefs.agents_run = true;
    let new = named(&account, "Invoices", "@", None);
    assert!(s.agent_may_run("rules.add", &json!({ "rule": new })).is_err());
    assert!(s.agent_may_run("rules.set", &json!({ "rules": [&s.rules[0], &s.rules[1], &new] })).is_err());
    assert!(s.agent_may_run("rules.set", &json!({ "rules": [&s.rules[1], &s.rules[0]] })).is_ok());
    // One still on its way there has no id: given back by its name.
    s.rules[0].remote_id = None;
    assert!(s.agent_may_run("rules.set", &json!({ "rules": s.rules })).is_ok());
    done(s);
}
