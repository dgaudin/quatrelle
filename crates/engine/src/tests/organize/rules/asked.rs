// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: nothing leaves by a rule the person wasn't shown the addresses of.

use quatrelle_model::organize::{ForeignRule, RulePart, RuleSummary};

use super::*;

const ZOE: &str = "zoe@example.org";

fn forwards(to: &str) -> Rule {
    rule(vec![Condition::Subject("hello".into())], vec![RuleAction::Forward(vec![to.into()])])
}

#[test]
fn a_rule_that_sends_is_asked_about() {
    let (mut s, id) = account("rules-ask");
    let out = s.run("rules.add", &json!({"rule": forwards(ZOE)})).unwrap();
    assert_eq!((out["ask"][0]["to"][0].as_str(), s.rules.len()), (Some(ZOE), 0), "{out}");
    s.run("rules.add", &json!({"rule": forwards(ZOE), "confirmed": true})).unwrap();
    // Changed otherwise, not asked about again; to someone else too, it is; and turned on.
    let mut r = s.rules[0].clone();
    r.name = "Hers".into();
    assert!(s.run("rules.set", &json!({"rules": [r]})).unwrap().get("ask").is_none());
    r.actions = vec![RuleAction::Forward(vec![ZOE.into(), "kai@example.org".into()])];
    assert!(s.run("rules.set", &json!({"rules": [r]})).unwrap().get("ask").is_some());
    s.run("rules.set", &json!({"rules": [Rule { enabled: false, ..r.clone() }]})).unwrap();
    assert!(s.run("rules.set", &json!({"rules": [r]})).unwrap().get("ask").is_some());
    // Not an address, or the account's own, or nobody.
    for bad in ["zoe", ME, "a@example.org, b@example.org", ""] {
        assert!(s.run("rules.add", &json!({"rule": forwards(bad), "confirmed": true})).is_err(), "{bad}");
    }
    let nobody = rule(vec![Condition::ToMe], vec![RuleAction::Redirect(vec![])]);
    assert!(s.run("rules.add", &json!({"rule": nobody, "confirmed": true})).is_err());
    let _ = id;
    done(s);
}

#[test]
fn an_agent_cant_say_it_was_seen() {
    let (mut s, id) = account("rules-agent");
    s.prefs.agents_run = true;
    let asks = json!({"rule": forwards(ZOE)});
    assert!(s.agent_may_run("rules.add", &asks).is_ok());
    assert_eq!(s.agent_writes_to("rules.add", &asks), [ZOE]);
    for id in ["rules.add", "rules.set", "rules.run", "rules.server.save", "rules.server.run", "rules.server.enabled"] {
        assert!(s.agent_may_run(id, &json!({"confirmed": true})).is_err(), "{id}");
    }
    // Run for it, it's still asked of the person.
    assert!(s.run_for_agent("rules.add", &asks).unwrap().get("ask").is_some() && s.rules.is_empty());
    keep(&mut s, forwards(ZOE));
    assert_eq!(s.agent_writes_to("rules.run", &json!({"index": 0})), [ZOE]);
    assert!(s.agent_writes_to("rules.set", &json!({"rules": s.rules})).is_empty(), "as it was");
    let there = ForeignRule {
        account: id.clone(),
        id: "R1".into(),
        name: "There".into(),
        enabled: false,
        runnable: false,
        rule: None,
        summary: RuleSummary { then: vec![RulePart::Does(RuleAction::Redirect(vec![ZOE.into()]))], ..Default::default() },
    };
    s.foreign_rules.push(there);
    let on = json!({"account": id, "id": "R1", "enabled": true});
    assert_eq!(s.agent_writes_to("rules.server.enabled", &on), [ZOE]);
    s.take_jobs();
    assert!(s.run("rules.server.enabled", &on).unwrap().get("ask").is_some() && s.take_jobs().is_empty());
    done(s);
}

/// From a file: turned off, and said.
#[test]
fn a_rule_from_a_file_sends_nothing() {
    let (mut s, _) = account("rules-file");
    keep(&mut s, forwards(ZOE));
    let except = Rule { exceptions: vec![Condition::Bulk], ..rule(vec![Condition::ToMe], vec![RuleAction::MoveTo("Clients".into())]) };
    keep(&mut s, except.clone());
    let file = s.rules_file().unwrap();
    s.rules.clear();
    let out = s.import_rules(&file, true).unwrap();
    assert_eq!((out["added"].as_u64(), out["turnedOff"].as_u64()), (Some(2), Some(1)), "{out}");
    assert!(!s.rules[0].enabled && s.rules[0].sends() && s.rules[1] == except, "{:?}", s.rules);
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("Mine")));
    done(s);
}

/// Run now, what would leave is said with how many and to whom, and nothing goes before.
#[test]
fn running_a_rule_now_says_what_would_leave() {
    let (mut s, id) = account("rules-now");
    arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    arrives(&mut s, &id, "INBOX", 3, "bob@example.org", "Hello again", "");
    keep(&mut s, forwards(ZOE));
    let run = json!({"index": 0, "inbox": true});
    let out = s.run("rules.run", &run).unwrap();
    assert_eq!((out["ask"]["sends"].as_u64(), out["ask"]["to"][0].as_str()), (Some(2), Some(ZOE)), "{out}");
    assert!(s.take_jobs().is_empty());
    s.run("rules.run", &json!({"index": 0, "inbox": true, "confirmed": true})).unwrap();
    let jobs = s.take_jobs();
    assert_eq!(fetches(&jobs), 2, "{jobs:?}");
    s.rules.clear();
    keep(&mut s, rule(vec![Condition::Subject("hello".into()), body("x")], vec![RuleAction::DeleteForGood]));
    let out = s.run("rules.run", &run).unwrap();
    assert_eq!((out["ask"]["deletes"].as_u64(), out["ask"]["unread"].as_u64()), (Some(2), Some(2)), "{out}");
    // One that files mail runs as it did, at once.
    s.rules.clear();
    keep(&mut s, rule(vec![Condition::Subject("hello".into())], vec![RuleAction::MoveTo("Clients".into())]));
    assert_eq!(s.run("rules.run", &run).unwrap()["matched"], 2);
    done(s);
}

/// Exchange redirects its own mail, or nobody does; and the watch sees a rule that sends from here.
#[test]
fn what_only_a_server_does_is_refused_here() {
    let mut s = Session::open(Some(temp("rules-exchange")), quatrelle_model::dates::Clock::new(NOW, 0));
    let add = json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"});
    let id = s.run("account.add", &add).unwrap()["account"].as_str().unwrap().to_string();
    let r = Rule { account: Some(id.clone()), ..rule(vec![Condition::ToMe], vec![RuleAction::Redirect(vec!["kai@example.org".into()])]) };
    assert!(s.run("rules.add", &json!({"rule": r, "confirmed": true})).is_err());
    let there = Rule { server: true, ..r.clone() };
    s.run("rules.add", &json!({"rule": there, "confirmed": true})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SetServerRules { .. })));
    // A test the server doesn't know keeps it here, where it can't be done: refused, not half done.
    let mixed = Rule { conditions: vec![Condition::Bulk], ..there };
    assert!(s.run("rules.set", &json!({"rules": [mixed], "confirmed": true})).is_err());
    let importance = Rule { account: Some(id.clone()), ..rule(vec![Condition::ToMe], vec![RuleAction::SetImportance(1)]) };
    assert!(s.run("rules.add", &json!({"rule": importance})).is_err());

    s.rules.clear();
    keep(&mut s, Rule { account: Some(id.clone()), ..forwards("kai@elsewhere.example") });
    s.rulewatch_audit(&id, Vec::new(), None);
    let found = s.watch_snapshot(&id)["findings"].to_string();
    assert!(found.contains("Mine"), "{found}");
    done(s);
}
