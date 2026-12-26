// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Changes to Quatrelle's rules that a server did in part, that crossed another, or that never
//! got there: the list shows what the server has, and what wasn't sent goes at the next
//! connection.

use quatrelle_model::organize::{Condition, ForeignRule, Rule, RuleSummary};

use super::elsewhere::{exchange, invoices, last, rules_event, sets};
use super::*;

const REFUSED: &str = "the server refused: HTTP 400 One of the parameters is invalid.";

/// A rule of the account's called `name`, testing the subject for `word`.
fn named(account: &str, name: &str, word: &str, id: Option<&str>) -> Rule {
    Rule { name: name.into(), ..invoices(account, word, id) }
}

/// `rule` as the server lists it, read whole.
fn there(rule: Rule) -> ForeignRule {
    let id = rule.remote_id.clone().unwrap_or_default();
    ForeignRule {
        account: String::new(),
        id,
        name: rule.name.clone(),
        enabled: rule.enabled,
        runnable: true,
        rule: Some(rule),
        summary: RuleSummary::default(),
    }
}

/// The server refused `change`, its rules read again after that.
fn refused(account: &str, change: Option<u64>, has: Vec<ForeignRule>) -> Event {
    let mut e = rules_event(account, &[], &[], Some(REFUSED), change);
    if let Event::ServerRules { now, .. } = &mut e {
        *now = Some(has);
    }
    e
}

/// The rules named with the word each looks for and its id, as they're shown.
fn shown(s: &Session) -> Vec<(String, String, Option<String>)> {
    let word = |r: &Rule| match r.conditions.first() {
        Some(Condition::Subject(w)) => w.clone(),
        _ => String::new(),
    };
    s.rules.iter().map(|r| (r.name.clone(), word(r), r.remote_id.clone())).collect()
}

fn row(name: &str, word: &str, id: Option<&str>) -> (String, String, Option<String>) {
    (name.into(), word.into(), id.map(str::to_string))
}

/// An Exchange account's session whose server has the rules `have` (name, word), as R1, R2….
fn with_rules(name: &str, have: &[(&str, &str)]) -> (Session, String) {
    let (mut s, account) = exchange(name);
    let rules: Vec<Rule> = have.iter().map(|(n, w)| named(&account, n, w, None)).collect();
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    let ids: Vec<String> = (1..=have.len()).map(|i| format!("R{i}")).collect();
    let ids: Vec<(&str, &str)> = have.iter().zip(&ids).map(|((n, _), id)| (*n, id.as_str())).collect();
    let n = last(&s);
    s.apply(rules_event(&account, &ids, &[], None, n));
    s.take_jobs();
    (s, account)
}

fn online(s: &mut Session, account: &str) {
    s.apply(Event::Status { account: account.to_string(), status: SyncStatus::Online { at: NOW } });
}

fn offline(s: &mut Session, account: &str) {
    s.apply(Event::Status { account: account.to_string(), status: SyncStatus::Offline });
}

/// The changes to Quatrelle's rules queued: what each writes (name, word) and removes.
fn sent(s: &mut Session) -> Vec<(Vec<(String, String)>, Vec<String>)> {
    written(s.take_jobs())
}

fn written(jobs: Vec<Job>) -> Vec<(Vec<(String, String)>, Vec<String>)> {
    jobs.into_iter()
        .filter_map(|j| match j {
            Job::SetServerRules { rules, delete, .. } => {
                let word = |r: &Rule| r.conditions.iter().map(|c| if let Condition::Subject(w) = c { w.clone() } else { String::new() }).collect();
                Some((rules.iter().map(|r| (r.name.clone(), word(r))).collect(), delete))
            }
            _ => None,
        })
        .collect()
}

/// Graph writes rule by rule: refused at the third, the first is changed there and the second
/// made. The list shows what the server has, read again: put back as it was before the change,
/// it said the server ran what it no longer did.
#[test]
fn a_change_refused_in_the_middle_shows_what_the_server_has() {
    let (mut s, account) = with_rules("rules-refused-midway", &[("Invoices", "invoice"), ("Orders", "order"), ("Old", "old")]);
    let rules = [
        named(&account, "Invoices", "invoice due", Some("R1")),
        named(&account, "Receipts", "receipt", None),
        named(&account, "Orders", "order due", Some("R2")),
        named(&account, "Letters", "letter", None),
    ];
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    let n = last(&s);
    let mut made = named(&account, "Receipts", "RECEIPT", Some("R4"));
    made.priority = Some(2);
    // One of the same name as the last, made in Outlook, that looks for something else.
    let theirs = named(&account, "Letters", "newsletter", Some("R9"));
    let has = [
        named(&account, "Invoices", "invoice due", Some("R1")),
        made,
        named(&account, "Orders", "order", Some("R2")),
        named(&account, "Old", "old", Some("R3")),
        theirs,
    ];
    s.apply(refused(&account, n, has.into_iter().map(there).collect()));
    let mut now = shown(&s);
    now.sort();
    let mut want = [
        row("Invoices", "invoice due", Some("R1")),
        row("Letters", "letter", None),
        row("Old", "old", Some("R3")),
        row("Orders", "order", Some("R2")),
        row("Receipts", "receipt", Some("R4")),
    ];
    want.sort();
    assert_eq!(now, want);
    s.take_jobs();
    let refused_ones: Vec<&str> = s.rules.iter().filter(|r| r.refused.is_some()).map(|r| r.name.as_str()).collect();
    assert_eq!(refused_ones, ["Letters"], "only what the server doesn't have");
    offline(&mut s, &account);
    online(&mut s, &account);
    assert!(sets(&mut s).is_empty(), "answered for good: nothing to send again");
}

/// A rule gone from the server by the time it refuses is gone from the list; one with a part
/// Quatrelle doesn't know keeps what it said, with the server's name and whether it's on; a rule
/// that runs on this computer alone, changed meanwhile, stays as the user left it.
#[test]
fn what_the_server_has_after_a_refusal_leaves_the_rest_alone() {
    let (mut s, account) = with_rules("rules-refused-rest", &[("Invoices", "invoice"), ("Orders", "order")]);
    let home = |word: &str| Rule { server: false, ..named(&account, "Home", word, None) };
    let rules = |word: &str| [named(&account, "Invoices", "invoice due", Some("R1")), named(&account, "Orders", "order due", Some("R2")), home(word)];
    s.run("rules.set", &json!({ "rules": rules("home") })).unwrap();
    let n = last(&s);
    s.run("rules.set", &json!({ "rules": rules("home again") })).unwrap();
    assert_eq!(last(&s), n, "nothing to tell the server");
    let mut unknown = there(named(&account, "Invoices (2)", "", Some("R1")));
    (unknown.rule, unknown.enabled) = (None, false);
    s.apply(refused(&account, n, vec![unknown]));
    assert_eq!(shown(&s), [row("Invoices (2)", "invoice", Some("R1")), row("Home", "home again", None)]);
    assert!(!s.rules[0].enabled);
}

/// Two changes on their way, the first refused: the rules stay as the second asks, unmarked,
/// until its own answer. Done, they're as it asked; refused too, as the server had them before
/// both.
#[test]
fn the_first_of_two_changes_refused_leaves_the_second_to_its_answer() {
    for done in [true, false] {
        let (mut s, account) = with_rules(&format!("rules-two-out-{done}"), &[("Invoices", "invoice")]);
        s.run(
            "rules.set",
            &json!({ "rules": [named(&account, "Invoices", "invoice due", Some("R1")), named(&account, "Receipts", "receipt", None)] }),
        )
        .unwrap();
        let first = last(&s);
        let second = [named(&account, "Invoices", "invoice final", Some("R1")), named(&account, "Receipts", "receipt", None)];
        s.run("rules.set", &json!({ "rules": second })).unwrap();
        let last = last(&s);
        assert_ne!(first, last);
        s.apply(rules_event(&account, &[], &[], Some(REFUSED), first));
        assert_eq!(shown(&s), [row("Invoices", "invoice final", Some("R1")), row("Receipts", "receipt", None)], "as the second asks");
        assert!(s.rules.iter().all(|r| r.refused.is_none()), "{:?}", s.rules);
        if done {
            s.apply(rules_event(&account, &[("Invoices", "R1"), ("Receipts", "R2")], &[], None, last));
            assert_eq!(shown(&s), [row("Invoices", "invoice final", Some("R1")), row("Receipts", "receipt", Some("R2"))]);
        } else {
            s.apply(rules_event(&account, &[], &[], Some(REFUSED), last));
            assert_eq!(shown(&s), [row("Invoices", "invoice", Some("R1")), row("Receipts", "receipt", None)], "as before both");
            assert!(s.rules[1].refused.is_some(), "{:?}", s.rules);
        }
    }
}

/// A change lost with its connection (answered so by the network layer, or the account said
/// offline) is on its way no more: a rule deleted elsewhere is known as such again, and the
/// change goes at the next connection. One still on its way isn't sent twice.
#[test]
fn a_lost_change_isnt_waited_for() {
    let (mut s, account) = with_rules("rules-change-lost", &[("Invoices", "invoice"), ("Orders", "order")]);
    let rules = [named(&account, "Invoices", "invoice due", Some("R1")), named(&account, "Orders", "order", Some("R2"))];
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    let n = last(&s);
    assert_eq!(sent(&mut s).len(), 1);
    online(&mut s, &account);
    assert!(sent(&mut s).is_empty(), "on its way: not sent twice");
    let mut lost = rules_event(&account, &[], &[], Some("the account's connection stopped before the rules went to its server"), n);
    if let Event::ServerRules { read, .. } = &mut lost {
        *read = true;
    }
    s.apply(lost);
    assert!(!s.own_rules_out(&account), "not waited for");
    assert!(!s.notices.iter().any(|n| n.error), "nothing was refused: {:?}", s.notices);
    // A read then says one was deleted elsewhere.
    s.apply(rules_event(&account, &[("Invoices", "R1")], &["R2"], None, None));
    assert_eq!(shown(&s), [row("Invoices", "invoice due", Some("R1"))]);
    s.apply(Event::Status { account: account.clone(), status: SyncStatus::Error { error: "timed out".into() } });
    online(&mut s, &account);
    let again = (vec![("Invoices".to_string(), "invoice due".to_string())], Vec::new());
    assert_eq!(sent(&mut s), std::slice::from_ref(&again), "sent again");
    // The account said offline with the change on its way: the same.
    offline(&mut s, &account);
    assert!(!s.own_rules_out(&account));
    online(&mut s, &account);
    assert_eq!(sent(&mut s), [again]);
}

/// A change to rules the server has already (one's content, another's removal) that failed for
/// the network goes again at the next connection, as Outlook sends a cached mailbox's changes,
/// after a restart too; and once done, no more. Only what changed goes, in its place.
#[test]
fn a_change_the_network_failed_goes_again_at_the_next_connection() {
    let (mut s, account) = with_rules("rules-unsent", &[("Orders", "order"), ("Invoices", "invoice"), ("Old", "old")]);
    let rules = [named(&account, "Orders", "order", Some("R1")), named(&account, "Invoices", "invoice due", Some("R2"))];
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    let n = last(&s);
    assert_eq!(sent(&mut s).len(), 1);
    s.apply(rules_event(&account, &[], &[], Some("network: unreachable"), n));
    offline(&mut s, &account);
    let again = (vec![("Invoices".to_string(), "invoice due".to_string())], vec!["R3".to_string()]);
    // Another session, on the same files.
    let mut next = Session::open(Some(Store::open(s.store.clone().unwrap().root()).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    if let Some(a) = next.accounts.iter_mut().find(|a| a.config.id == account) {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    for s in [&mut s, &mut next] {
        s.take_jobs();
        online(s, &account);
        let jobs = s.take_jobs();
        let places: Vec<Option<u32>> =
            jobs.iter().filter_map(|j| if let Job::SetServerRules { rules, .. } = j { rules.first().map(|r| r.priority) } else { None }).collect();
        assert_eq!(places, [None], "it stays where the server has it");
        assert_eq!(written(jobs), std::slice::from_ref(&again));
    }
    let n = last(&s);
    s.apply(rules_event(&account, &[("Invoices", "R2")], &["R3"], None, n));
    offline(&mut s, &account);
    online(&mut s, &account);
    assert!(sent(&mut s).is_empty(), "done: nothing to send again");
    let after = Session::open(Some(Store::open(s.store.clone().unwrap().root()).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(shown(&after).len(), 2);
}

/// The rules' file damaged (read as none) with a change still to send: no rule is removed from
/// the server for being missing here.
#[test]
fn damaged_rules_remove_nothing_from_the_server() {
    let (mut s, account) = with_rules("rules-unsent-damaged", &[("Invoices", "invoice")]);
    s.run("rules.set", &json!({ "rules": [named(&account, "Invoices", "invoice due", Some("R1"))] })).unwrap();
    let root = s.store.clone().unwrap().root().to_path_buf();
    drop(s);
    std::fs::write(root.join("rules.json"), b"{not json").unwrap();
    let mut s = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == account) {
        a.config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
    }
    s.take_jobs();
    online(&mut s, &account);
    assert!(s.rules.is_empty() && sent(&mut s).is_empty());
}

/// A change that didn't get there says nothing of the rules the watch audits: it isn't told
/// they couldn't be read.
#[test]
fn a_change_that_failed_is_no_failed_read_for_the_rule_watch() {
    let (mut s, account) = with_rules("rules-change-watch", &[("Invoices", "invoice")]);
    s.apply(rules_event(&account, &[], &[], None, None));
    s.run("rules.set", &json!({ "rules": [named(&account, "Invoices", "invoice due", Some("R1"))] })).unwrap();
    let n = last(&s);
    s.apply(rules_event(&account, &[], &[], Some("the connection was lost"), n));
    let report = s.run("security.rules.audit", &json!({ "account": account })).unwrap();
    assert_eq!(report["state"], "complete");
}

/// An answer that comes once its account is removed leaves nothing of it.
#[test]
fn an_answer_for_a_removed_account_is_dropped() {
    let (mut s, account) = with_rules("rules-account-gone", &[]);
    s.run("account.remove", &json!({ "account": account })).unwrap();
    let mut e = rules_event(&account, &[], &[], None, None);
    if let Event::ServerRules { others, .. } = &mut e {
        let mut theirs = there(named(&account, "Letters", "newsletter", Some("R9")));
        theirs.account = account.clone();
        others.push(theirs);
    }
    s.apply(e);
    assert!(s.foreign_rules.is_empty());
}

/// Exchange keeps each rule by itself: only those new, changed or moved go, and those that
/// didn't aren't then listed as made elsewhere, nor take the id of another of their name.
#[test]
fn only_what_changed_goes_to_exchange() {
    let (mut s, account) = with_rules("rules-only-changed", &[("Invoices", "invoice"), ("Orders", "order"), ("News", "news")]);
    let mut rules = s.rules.clone();
    rules.push(named(&account, "Orders", "receipt", None));
    s.run("rules.set", &json!({ "rules": rules })).unwrap();
    let went = sets(&mut s);
    assert_eq!(went.iter().flatten().map(|r| (r.name.as_str(), r.remote_id.as_deref(), r.priority)).collect::<Vec<_>>(), [("Orders", None, Some(4))]);
    let mut e = rules_event(&account, &[("Orders", "R4")], &[], None, last(&s));
    if let Event::ServerRules { others, .. } = &mut e {
        *others = vec![there(s.rules[0].clone()), there(s.rules[1].clone()), there(named(&account, "Theirs", "x", Some("R9")))];
    }
    s.apply(e);
    let ids = |s: &Session| s.rules.iter().map(|r| r.remote_id.clone().unwrap_or_default()).collect::<Vec<_>>();
    assert_eq!(ids(&s), ["R1", "R2", "R3", "R4"]);
    assert_eq!(s.foreign_rules.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["R9"]);
    // One changed goes alone, and stays where the server has it.
    s.run("rules.set", &json!({ "rules": [&s.rules[0], &named(&account, "Orders", "order due", Some("R2")), &s.rules[2], &s.rules[3]] })).unwrap();
    let went = sets(&mut s);
    assert_eq!(went.iter().flatten().map(|r| (r.remote_id.as_deref(), r.priority)).collect::<Vec<_>>(), [(Some("R2"), None)]);
    s.apply(rules_event(&account, &[("Orders", "R2")], &[], None, last(&s)));
    assert_eq!(ids(&s), ["R1", "R2", "R3", "R4"]);
    // Two that change places go, each with its new one.
    s.run("rules.set", &json!({ "rules": [&s.rules[1], &s.rules[0], &s.rules[2], &s.rules[3]] })).unwrap();
    let went = sets(&mut s);
    assert_eq!(
        went.iter().flatten().map(|r| (r.remote_id.as_deref(), r.priority)).collect::<Vec<_>>(),
        [(Some("R2"), Some(1)), (Some("R1"), Some(2))]
    );
    // One removed: its removal alone.
    s.apply(rules_event(&account, &[("Orders", "R2"), ("Invoices", "R1")], &[], None, last(&s)));
    s.run("rules.delete", &json!({ "index": 2 })).unwrap();
    assert_eq!(sent(&mut s), [(vec![], vec!["R3".to_string()])]);
    done(s);
}

/// A refusal that names a rule says nothing of the others: they go again at the next connection.
#[test]
fn a_refusal_marks_the_rule_it_names() {
    let (mut s, account) = exchange("rules-refused-by-name");
    for (i, why) in
        ["the server refused: the rule “Orders” isn't sent: no", "the server refused: not valid: \"Orders\": RuleId (no)"].iter().enumerate()
    {
        s.rules.clear();
        let rules = [named(&account, "Invoices", &format!("invoice {i}"), None), named(&account, "Orders", &format!("order {i}"), None)];
        s.run("rules.set", &json!({ "rules": rules })).unwrap();
        s.take_jobs();
        let n = last(&s);
        s.apply(rules_event(&account, &[], &[], Some(why), n));
        assert_eq!(s.rules.iter().map(|r| r.refused.is_some()).collect::<Vec<_>>(), [false, true], "{why}");
        offline(&mut s, &account);
        online(&mut s, &account);
        assert_eq!(sent(&mut s).iter().flat_map(|(w, _)| w).map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["Invoices"]);
        let n = last(&s);
        s.apply(rules_event(&account, &[("Invoices", "R1")], &[], None, n));
        // Another changed: the one refused isn't sent with it.
        let more = named(&account, "News", "news", None);
        s.run("rules.set", &json!({ "rules": [&s.rules[0], &s.rules[1], &more] })).unwrap();
        assert_eq!(sent(&mut s).iter().flat_map(|(w, _)| w).map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["News"]);
        s.apply(rules_event(&account, &[("News", "R2")], &[], None, last(&s)));
    }
    done(s);
}
