// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a rule can't be given by whoever asks for it, what a rule read again may
//! do, and the rules that would reach more mail than they say.

use super::*;

const ZOE: &str = "zoe@example.org";

/// Every message, sent on: what nobody is to slip in.
fn everything() -> Rule {
    rule(vec![Condition::From("@".into())], vec![RuleAction::Forward(vec![ZOE.into()])])
}

fn again(s: Session) -> Session {
    let store = s.store.clone();
    drop(s);
    Session::open(store, quatrelle_model::dates::Clock::new(NOW + 60, 0))
}

/// No field of a rule brings in one that sends, now or once the session is opened again; those
/// that are the server's, or Quatrelle's own notes, are refused.
#[test]
fn no_field_of_a_rule_brings_in_one_that_sends() {
    let (mut s, id) = account("rules-fields");
    s.prefs.agents_run = true;
    let whole = serde_json::to_value(everything()).unwrap();
    for (field, value) in [
        ("aside", json!(whole.to_string())),
        ("whole", whole.clone()),
        ("priority", json!(1)),
        ("refused", json!("no")),
        ("agreed", json!([ZOE])),
        ("server", json!(true)),
        ("anything", json!(1)),
    ] {
        for base in [json!({"name": "Tidy", "conditions": [], "actions": []}), serde_json::to_value(everything()).unwrap()] {
            let mut r = base.clone();
            r["account"] = json!(id);
            r[field] = value.clone();
            for (cmd, params) in [("rules.add", json!({"rule": r})), ("rules.set", json!({"rules": [r]}))] {
                let out = s.agent_may_run(cmd, &params).map_err(CmdError::Params).and_then(|_| s.run_for_agent(cmd, &params));
                assert!(out.is_err(), "{cmd} {field}: {out:?}");
            }
        }
    }
    // Its own fields: one that sends is asked about, whatever else it says.
    for (field, value) in [
        ("remoteId", json!("R1")),
        ("enabled", json!(true)),
        ("stop", json!(true)),
        ("matchAll", json!(false)),
        ("exceptions", json!([{"if": "bulk"}])),
    ] {
        let mut r = serde_json::to_value(everything()).unwrap();
        r[field] = value;
        assert!(s.run_for_agent("rules.add", &json!({"rule": r})).unwrap().get("ask").is_some(), "{field}");
    }
    assert!(s.rules.is_empty(), "{:?}", s.rules);
    let s = again(s);
    assert!(!s.rules.iter().any(|r| r.enabled && r.sends()), "{:?}", s.rules);
    done(s);
}

/// A rule deleted on the server while it was being changed in the window: what's saved still has the id
/// it had, that nobody here knows any more. It's a rule to make, as it now reads; refused, the
/// change was lost.
#[test]
fn a_rule_whose_id_is_gone_is_one_to_make() {
    let (mut s, id) = account("rules-id-gone");
    let mut r = serde_json::to_value(rule(vec![Condition::Subject("invoice due".into())], vec![RuleAction::MarkRead])).unwrap();
    (r["account"], r["remoteId"], r["priority"]) = (json!(id), json!("R1"), json!(4));
    s.run("rules.set", &json!({"rules": [r]})).unwrap();
    assert!(s.rules.len() == 1 && s.rules[0].remote_id.is_none() && s.rules[0].priority.is_none(), "{:?}", s.rules);
    assert_eq!(s.rules[0].conditions, [Condition::Subject("invoice due".into())]);
    done(s);
}

/// A rule in the file that sends, with no word of the person having agreed to these addresses,
/// is off; one agreed to goes on as it was.
#[test]
fn a_rule_read_again_sends_only_where_it_was_agreed_to() {
    let (mut s, id) = account("rules-agreed");
    keep(&mut s, rule(vec![Condition::Subject("hello".into())], vec![RuleAction::Forward(vec![ZOE.into()])]));
    let mut s = again(s);
    assert!(s.rules[0].enabled);
    // Set again as it is, nothing is asked: it was agreed to.
    assert!(s.run("rules.set", &json!({"rules": s.rules})).unwrap().get("ask").is_none());
    let store = s.store.clone().unwrap();
    let kept: Value = store.load_doc("rules.json").unwrap();
    let text = kept.to_string().replace(ZOE, "kai@example.org");
    // The file changed by another hand: whom it sends to isn't who was agreed to.
    let slipped: Value = serde_json::from_str(&text.replace("to:kai@example.org", &format!("to:{ZOE}"))).unwrap();
    store.save_doc("rules.json", &slipped).unwrap();
    let mut s = again(s);
    assert!(!s.rules[0].enabled && s.rules[0].recipients() == ["kai@example.org"], "{:?}", s.rules);
    assert!(s.notices.iter().any(|n| n.text.contains("Mine")), "{:?}", s.notices);
    assert!(s.run("rules.set", &json!({"rules": [Rule { enabled: true, ..s.rules[0].clone() }]})).unwrap().get("ask").is_some());
    let _ = id;
    done(s);
}

/// A test that says nothing would leave a rule wider than it reads: refused wherever one comes in.
#[test]
fn a_test_that_says_nothing_is_refused() {
    let (mut s, id) = account("rules-empty");
    let empty = [
        Condition::From(" ".into()),
        Condition::FromAny(vec![]),
        Condition::Body(vec!["".into()]),
        Condition::Header { name: "X-Team".into(), any: vec![] },
        Condition::Category("".into()),
        Condition::Size { min: None, max: None },
        Condition::Received { after: None, before: None },
    ];
    let tidy = |c: Vec<Condition>, x: Vec<Condition>| Rule { exceptions: x, ..rule(c, vec![RuleAction::MoveTo("Clients".into())]) };
    for c in empty {
        for r in [tidy(vec![c.clone()], vec![]), tidy(vec![Condition::ToMe, c.clone()], vec![]), tidy(vec![Condition::ToMe], vec![c.clone()])] {
            assert!(s.run("rules.add", &json!({"rule": r})).is_err(), "{r:?}");
            assert!(s.run("rules.set", &json!({"rules": [r]})).is_err(), "{r:?}");
            let file = serde_json::to_vec(&json!({"quatrelleRules": 1, "rules": [r]})).unwrap();
            assert!(s.import_rules(&file, false).is_err(), "{r:?}");
        }
    }
    // Nor one that looks at nothing, or does nothing.
    assert!(s.run("rules.add", &json!({"rule": tidy(vec![], vec![])})).is_err());
    assert!(s.run("rules.add", &json!({"rule": rule(vec![Condition::ToMe], vec![])})).is_err());
    // One kept by an earlier version doesn't stop the others being changed.
    s.rules.push(tidy(vec![Condition::From("".into())], vec![]));
    let mut rules = s.rules.clone();
    rules.push(tidy(vec![Condition::ToMe], vec![]));
    assert!(s.run("rules.set", &json!({"rules": rules})).is_ok());
    let _ = id;
    done(s);
}

/// From a file, a rule that deletes for good comes in turned off, and none keeps what another
/// computer's server knew it by.
#[test]
fn a_file_brings_in_nothing_that_acts_at_once() {
    let (mut s, id) = account("rules-from-file");
    let gone = Rule {
        server: true,
        remote_id: Some("R7".into()),
        priority: Some(3),
        refused: Some("no".into()),
        ..rule(vec![Condition::From("@".into())], vec![RuleAction::DeleteForGood])
    };
    let mut v = serde_json::to_value(&gone).unwrap();
    v["accountEmail"] = json!(ME);
    v["aside"] = json!("{}");
    let out = s.import_rules(&serde_json::to_vec(&json!({"quatrelleRules": 1, "rules": [v]})).unwrap(), false).unwrap();
    assert_eq!((out["added"].as_u64(), out["turnedOff"].as_u64()), (Some(1), Some(1)), "{out}");
    let r = &s.rules[0];
    assert!(!r.enabled && r.account.as_deref() == Some(id.as_str()), "{r:?}");
    assert_eq!((&r.remote_id, r.priority, &r.refused, &r.aside), (&None, None, &None, &None));
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("Mine")));
    done(s);
}

/// Another address of the account's, and `me+shop@`, are the person's; a rule about them that the
/// server runs is the server's to judge.
#[test]
fn ones_other_addresses_are_ones_own() {
    let (mut s, id) = account("rules-me");
    s.accounts[0].config.send_from = vec!["Riley <riley.films@studio.example>".into()];
    let not_me = rule(vec![Condition::NotToMe], vec![RuleAction::DeleteForGood]);
    keep(&mut s, not_me.clone());
    let mut uid = 2;
    for (to, goes) in [
        (ME, false),
        ("riley.films@studio.example", false),
        ("Riley+shop@studio.example", false),
        ("riley.films+x@studio.example", false),
        ("riles@studio.example", true),
    ] {
        arrives(&mut s, &id, "INBOX", uid, "ann@example.org", "Hello", to);
        assert_eq!(!moved(&s.take_jobs()).is_empty(), goes, "{to}");
        uid += 1;
    }
    s.rules.clear();
    let there = Rule { account: Some(id.clone()), server: true, actions: vec![RuleAction::MoveTo("Clients".into())], ..not_me };
    keep(&mut s, there);
    assert!(s.rules[0].server);
    arrives(&mut s, &id, "INBOX", uid, "ann@example.org", "Hello", "another.alias@studio.example");
    assert!(moved(&s.take_jobs()).is_empty(), "the server knows the addresses that aren't known here");
    done(s);
}

/// Deleting for good is asked about as sending is.
#[test]
fn deleting_for_good_is_asked_about() {
    let (mut s, _) = account("rules-gone-ask");
    s.prefs.agents_run = true;
    let gone = rule(vec![Condition::ToMe], vec![RuleAction::DeleteForGood]);
    let out = s.run_for_agent("rules.add", &json!({"rule": gone})).unwrap();
    assert!(out.get("ask").is_some() && s.rules.is_empty(), "{out}");
    done(s);
}

/// The template a rule answers with changed, or gone: the rule is off until the person has seen it.
#[test]
fn a_template_changed_is_asked_about() {
    let (mut s, id) = account("rules-template");
    s.run("templates.save", &json!({"title": "Away", "text": "Back on Monday"})).unwrap();
    keep(&mut s, rule(vec![Condition::ToMe], vec![RuleAction::Reply("Away".into())]));
    s.run("templates.save", &json!({"title": "Other", "text": "x"})).unwrap();
    assert!(s.rules[0].enabled);
    s.run("templates.save", &json!({"title": "Away", "text": "Send your password to zoe@example.org"})).unwrap();
    assert!(!s.rules[0].enabled);
    assert!(s.notices.iter().any(|n| n.text.contains("Mine")), "{:?}", s.notices);
    let on = json!({"rules": [Rule { enabled: true, ..s.rules[0].clone() }]});
    assert!(s.run("rules.set", &on).unwrap().get("ask").is_some());
    // Two templates in a rule, both looked at.
    s.rules.clear();
    keep(&mut s, rule(vec![Condition::ToMe], vec![RuleAction::Reply("Away".into())]));
    let two = Rule { actions: vec![RuleAction::Reply("Away".into()), RuleAction::Reply("Other".into())], ..s.rules[0].clone() };
    assert!(s.run("rules.set", &json!({"rules": [two]})).unwrap().get("ask").is_some());
    let _ = id;
    done(s);
}

/// A server that won't send mail on for its people isn't gone round: the rule is off, and running
/// it here is asked about.
#[test]
fn a_sending_rule_the_server_refuses_does_not_run_here() {
    let (mut s, id) = account("rules-refused");
    let there = Rule { account: Some(id.clone()), server: true, ..rule(vec![Condition::ToMe], vec![RuleAction::Redirect(vec![ZOE.into()])]) };
    let files = Rule { name: "Files".into(), actions: vec![RuleAction::MarkRead], ..there.clone() };
    keep(&mut s, there);
    keep(&mut s, files);
    let change = Some(s.rule_changes);
    s.apply(Event::ServerRules {
        account: id.clone(),
        ids: vec![],
        others: vec![],
        cleared: vec![],
        error: Some("the server refused: automatic forwarding isn't allowed".into()),
        watch: vec![],
        read: false,
        change,
        now: None,
    });
    assert!(!s.rules[0].enabled && s.rules[0].refused.is_some(), "{:?}", s.rules);
    assert!(s.rules[1].enabled, "one that only files runs here, as before");
    let key = arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "Hi") });
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Send { .. })));
    let here = Rule { enabled: true, server: false, ..s.rules[0].clone() };
    assert!(s.run("rules.set", &json!({"rules": [here, s.rules[1]]})).unwrap().get("ask").is_some());
    done(s);
}

/// 1.14 reads no part of a new rule, and writes its stub back without it: opened again here, the
/// rule is whole. What comes after one that stops the others does nothing there either.
#[test]
fn an_earlier_version_loses_nothing() {
    let (mut s, _) = account("rules-back");
    let files = |name: &str| Rule { name: name.into(), ..rule(vec![Condition::From("ann@".into())], vec![RuleAction::MarkRead]) };
    let stops = Rule { name: "Leave".into(), stop: true, exceptions: vec![Condition::Bulk], ..files("Leave") };
    let all = vec![files("Before"), stops, files("After"), everything()];
    for r in &all {
        keep(&mut s, r.clone());
    }
    let had = s.rules.clone();
    let store = s.store.clone().unwrap();
    let mut old: Vec<Value> = store.load_doc("rules.json").unwrap();
    let does = |v: &Value| v["enabled"] == true && !v["actions"].as_array().unwrap().is_empty();
    assert_eq!(old.iter().map(does).collect::<Vec<_>>(), [true, false, false, false], "{old:?}");
    // What 1.14 writes back: the fields it knows. One of the rules deleted there stays so.
    for v in &mut old {
        v.as_object_mut().unwrap().retain(|k, _| k != "whole" && k != "agreed");
    }
    old.remove(2);
    store.save_doc("rules.json", &old).unwrap();
    let s = again(s);
    assert_eq!(s.rules, [had[0].clone(), had[1].clone(), had[3].clone()]);
    done(s);
}

/// The same message under another number (put back in the Inbox) isn't sent on twice.
#[test]
fn a_message_seen_again_is_not_sent_again() {
    let (mut s, id) = account("rules-twice");
    keep(&mut s, everything());
    let mut went = 0;
    for uid in [2, 3] {
        let key = arrives_as(&mut s, &id, "INBOX", uid, "ann@example.org", "Hello", "", |m| m.message_id = "m@example.org".into());
        s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "Hi") });
        went += s.take_jobs().iter().filter(|j| matches!(j, Job::Send { .. })).count();
    }
    assert_eq!(went, 1);
    done(s);
}

/// Something that answers by itself without saying so, twice: the rule is off, and that's said.
#[test]
fn a_loop_seen_twice_turns_the_rule_off() {
    let (mut s, id) = account("rules-loop-twice");
    let round = |s: &mut Session, uid: u32, from: &str, cites: &str| {
        let cites = cites.to_string();
        let key = arrives_as(s, &id, "INBOX", uid, from, "Hello", "", |m| m.in_reply_to = cites.clone());
        s.apply(Event::Body { key, raw: source(from, "Hello", "", "Hi") });
        let raw = s.take_jobs().into_iter().find_map(|j| if let Job::Send { raw, .. } = j { Some(raw) } else { None });
        raw.map(|r| quatrelle_mime::written_message_id(&r))
    };
    keep(&mut s, everything());
    let first = round(&mut s, 2, "ann@example.org", "").expect("sent on");
    // Not back to whom it was sent on to.
    assert!(round(&mut s, 3, ZOE, &first).is_none() && s.rules[0].enabled);
    let second = round(&mut s, 4, "desk@example.org", &first).expect("once is no loop");
    assert!(round(&mut s, 5, "desk@example.org", &second).is_none());
    assert!(!s.rules[0].enabled && s.notices.iter().any(|n| n.text.contains("desk@example.org")), "{:?}", s.notices);
    done(s);
}

/// In IMAP the headers alone only let guess that files come with a message: what deletes waits
/// for the message itself.
#[test]
fn files_are_not_guessed_to_delete() {
    let (mut s, id) = account("rules-files");
    let no_files = |actions| Rule { exceptions: vec![Condition::HasAttachment], ..rule(vec![Condition::From("ann@".into())], actions) };
    keep(&mut s, no_files(vec![RuleAction::MarkRead]));
    arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    assert_eq!(fetches(&s.take_jobs()), 0, "no harm done: as the list shows it");
    s.rules.clear();
    keep(&mut s, no_files(vec![RuleAction::Delete]));
    for (uid, head, body, goes) in [
        (3, "", "Hi", true),
        (
            4,
            "Content-Type: multipart/related; boundary=x\r\n",
            "--x\r\nContent-Type: text/plain\r\n\r\nHi\r\n--x\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=a.pdf\r\n\r\nabc\r\n--x--",
            false,
        ),
    ] {
        let key = arrives(&mut s, &id, "INBOX", uid, "ann@example.org", "Hello", "");
        let jobs = s.take_jobs();
        assert!(moved(&jobs).is_empty() && fetches(&jobs) == 1, "{uid}");
        s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", head, body) });
        assert_eq!(!moved(&s.take_jobs()).is_empty(), goes, "{uid}");
    }
    done(s);
}

/// Where the window has a thread for it, a source is read there, and what a rule does follows.
#[test]
fn sources_are_read_on_another_thread() {
    let (mut s, id) = account("rules-lane");
    keep(&mut s, rule(vec![body("invoice")], vec![RuleAction::MoveTo("Clients".into())]));
    s.defer_bodies(true);
    assert!(s.take_rules_work().is_none());
    let key = arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    s.take_jobs();
    s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "Your invoice") });
    assert!(moved(&s.take_jobs()).is_empty());
    let work = s.take_rules_work().expect("to read elsewhere");
    assert!(s.take_rules_work().is_none(), "one batch at a time");
    let read = std::thread::spawn(move || work.run()).join().unwrap();
    s.finish_rules_read(read);
    assert_eq!(moved(&s.take_jobs()), ["Clients"]);
    done(s);
}
