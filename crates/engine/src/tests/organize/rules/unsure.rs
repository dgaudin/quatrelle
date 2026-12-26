// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what an agent widens is asked again, what a file brings in stays here, a source
//! that never comes back from being read holds nothing up, and what isn't known to be the
//! person's isn't deleted for good.

use super::*;

const ZOE: &str = "zoe@example.org";

fn forwards(conditions: Vec<Condition>) -> Rule {
    rule(conditions, vec![RuleAction::Forward(vec![ZOE.into()])])
}

fn exchange(s: &mut Session) {
    s.accounts[0].config.ews = Some("https://mail.studio.example/EWS/Exchange.asmx".into());
}

/// An address the person agreed to for some mail isn't one an agent may have all of it sent to.
#[test]
fn an_agent_that_widens_a_rule_is_asked_again() {
    let (mut s, id) = account("rules-widened");
    s.prefs.agents_run = true;
    let narrow = Rule { account: Some(id), ..forwards(vec![Condition::Subject("invoice".into()), Condition::From("ann@".into())]) };
    keep(&mut s, narrow.clone());
    for wide in [
        Rule { conditions: vec![Condition::From("@".into())], ..narrow.clone() },
        Rule { match_all: false, ..narrow.clone() },
        Rule { conditions: vec![Condition::From("@".into())], actions: vec![RuleAction::Redirect(vec![ZOE.into()])], ..narrow.clone() },
    ] {
        let out = s.run_for_agent("rules.set", &json!({"rules": [wide]})).unwrap();
        assert!(out.get("ask").is_some(), "{wide:?}: {out}");
        let out = s.run_for_agent("rules.add", &json!({"rule": wide})).unwrap();
        assert!(out.get("ask").is_some() && s.rules.len() == 1, "{wide:?}: {out}");
    }
    // Its name alone changed, or another rule: nothing more is sent.
    let named = Rule { name: "Bills".into(), ..narrow };
    let tidy = rule(vec![Condition::Subject("news".into())], vec![RuleAction::MarkRead]);
    let out = s.run_for_agent("rules.set", &json!({"rules": [named, tidy]})).unwrap();
    assert!(out.get("ask").is_none() && s.rules.iter().all(|r| r.enabled) && s.rules.len() == 2, "{out} {:?}", s.rules);
    done(s);
}

/// A rule from a file runs here until the person puts it on their server; one only a server can
/// do comes in turned off. In place of all, one the server runs already goes on there.
#[test]
fn a_file_puts_no_rule_on_the_server() {
    let (mut s, id) = account("rules-file-server");
    exchange(&mut s);
    let filed = Rule { server: true, account: Some(id), ..rule(vec![Condition::Subject("news".into())], vec![RuleAction::MarkRead]) };
    let marks = Rule { name: "Low".into(), actions: vec![RuleAction::SetImportance(-1)], ..filed.clone() };
    s.rules = vec![filed.clone(), marks];
    let file = s.rules_file().unwrap();
    s.rules.clear();
    let out = s.import_rules(&file, false).unwrap();
    assert_eq!((out["added"].as_u64(), out["turnedOff"].as_u64()), (Some(2), Some(1)), "{out}");
    assert!(s.rules.iter().all(|r| !r.server), "{:?}", s.rules);
    assert_eq!(s.rules.iter().map(|r| r.enabled).collect::<Vec<_>>(), [true, false]);
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::SetServerRules { .. })));
    assert_eq!(s.import_rules(&file, false).unwrap()["added"].as_u64(), Some(0), "here already");
    s.rules = vec![Rule { remote_id: Some("R1".into()), ..filed }];
    s.import_rules(&file, true).unwrap();
    assert_eq!((s.rules.len(), s.rules[0].server, s.rules[0].remote_id.as_deref()), (2, true, Some("R1")), "{:?}", s.rules);
    done(s);
}

/// A source whose reading never ends keeps no other from being read: past a while what it says
/// isn't known, and that's said. A computer that slept meanwhile hasn't waited.
#[test]
fn a_source_that_never_comes_back_holds_nothing_up() {
    let (mut s, id) = account("rules-lane-stuck");
    keep(&mut s, rule(vec![body("invoice")], vec![RuleAction::MoveTo("Clients".into())]));
    s.defer_bodies(true);
    let comes = |s: &mut Session, uid: u32| {
        let key = arrives(s, &id, "INBOX", uid, "ann@example.org", "Hello", "");
        s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "Your invoice") });
        s.take_jobs();
        s.take_rules_work()
    };
    let stuck = comes(&mut s, 2).expect("to read elsewhere");
    s.clock.now += 86_400;
    s.tick();
    assert!(comes(&mut s, 3).is_none(), "still waited for");
    for _ in 0..4 {
        s.clock.now += 60;
        s.tick();
    }
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("too long to read (1)")), "{:?}", s.notices);
    let next = s.take_rules_work().expect("the next one");
    s.finish_rules_read(stuck.run());
    assert!(moved(&s.take_jobs()).is_empty(), "too late");
    s.finish_rules_read(next.run());
    assert_eq!(moved(&s.take_jobs()), ["Clients"]);
    done(s);
}

/// What waits its turn for the network isn't looked for on the disk at every frame.
#[test]
fn the_disk_is_not_asked_at_every_frame() {
    let (mut s, id) = account("rules-lane-disk");
    keep(&mut s, rule(vec![body("invoice")], vec![RuleAction::MoveTo("Clients".into())]));
    s.defer_bodies(true);
    let keys: Vec<MessageKey> = (2..14).map(|uid| arrives(&mut s, &id, "INBOX", uid, "ann@example.org", "Hello", "")).collect();
    assert_eq!(fetches(&s.take_jobs()), 8);
    // One that waits its turn, put in the cache behind the session's back: seen only by asking the disk.
    let raw = source("ann@example.org", "Hello", "", "Your invoice");
    let store = s.store.clone().unwrap();
    store.write_body(&keys[11], &raw).unwrap();
    s.tick();
    assert!(s.take_rules_work().is_none(), "asked again");
    // Its turn comes with the others' answers.
    for key in &keys {
        s.apply(Event::Body { key: key.clone(), raw: raw.clone() });
        s.tick();
    }
    let read = s.take_rules_work().expect("all of them").run();
    s.finish_rules_read(read);
    assert_eq!(moved(&s.take_jobs()).len(), 12);
    done(s);
}

/// A server's rule about the person is the server's to judge: it does nothing here, so it stops
/// no rule of this computer's.
#[test]
fn a_servers_rule_about_me_stops_no_rule_here() {
    let (mut s, id) = account("rules-me-stop");
    let there = Rule { account: Some(id.clone()), server: true, stop: true, ..rule(vec![Condition::ToMe], vec![RuleAction::MarkRead]) };
    keep(&mut s, there.clone());
    keep(&mut s, rule(vec![Condition::From("ann@".into())], vec![RuleAction::MoveTo("Clients".into())]));
    arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    assert_eq!(moved(&s.take_jobs()), ["Clients"]);
    // One about the mail alone still stops them.
    s.rules[0].conditions = vec![Condition::From("ann@".into())];
    arrives(&mut s, &id, "INBOX", 3, "ann@example.org", "Hello", "");
    assert!(moved(&s.take_jobs()).is_empty());
    done(s);
}

/// Deleting for good because a message isn't the person's takes knowing all their addresses:
/// refused here and in Sieve with what to do instead, taken where Exchange runs it; one kept
/// already goes off, and that's said.
#[test]
fn nothing_is_deleted_for_good_for_not_being_mine() {
    let (mut s, id) = account("rules-not-mine");
    let gone = |c: Vec<Condition>, e: Vec<Condition>| Rule { account: Some(id.clone()), exceptions: e, ..rule(c, vec![RuleAction::DeleteForGood]) };
    let from = || vec![Condition::From("@".into())];
    let losing = [
        gone(vec![Condition::NotToMe], vec![]),
        gone(vec![Condition::OnlyToMe], vec![]),
        gone(from(), vec![Condition::ToMe]),
        gone(from(), vec![Condition::CcMe]),
        gone(from(), vec![Condition::ToOrCcMe]),
        gone(from(), vec![Condition::OnlyToMe]),
    ];
    for r in &losing {
        for r in [r.clone(), Rule { server: true, ..r.clone() }, Rule { enabled: false, ..r.clone() }] {
            let out = s.run("rules.set", &json!({"rules": [r], "confirmed": true}));
            assert!(matches!(&out, Err(CmdError::Disabled(e)) if e.contains("Delete instead")), "{r:?}: {out:?}");
        }
    }
    let trash = Rule { actions: vec![RuleAction::Delete], ..losing[0].clone() };
    let mine = gone(vec![Condition::ToMe], vec![Condition::NotToMe]);
    assert!(s.run("rules.set", &json!({"rules": [trash, mine], "confirmed": true})).is_ok());
    // Kept by the version before.
    s.rules.clear();
    s.save_rules();
    keep(&mut s, rule(vec![Condition::From("ann@".into())], vec![RuleAction::MarkRead]));
    let kept = Rule { name: "Strangers".into(), ..losing[2].clone() };
    exchange(&mut s);
    keep(&mut s, Rule { server: true, ..kept });
    s.accounts[0].config.ews = None;
    s.rules[1].server = false;
    assert!(s.rules[1].enabled && !s.rules[1].agreed.is_empty(), "{:?}", s.rules);
    s.save_rules();
    let store = s.store.clone();
    drop(s);
    let mut s = Session::open(store, quatrelle_model::dates::Clock::new(NOW + 60, 0));
    assert_eq!(s.rules.iter().map(|r| r.enabled).collect::<Vec<_>>(), [true, false]);
    assert!(s.notices.iter().any(|n| n.error && n.text.contains("Strangers") && n.text.contains("Delete instead")), "{:?}", s.notices);
    // It keeps no other from being changed.
    let mut rules = s.rules.clone();
    rules[0].name = "Read".into();
    assert!(s.run("rules.set", &json!({"rules": rules})).is_ok());
    assert!(s.run("rules.run", &json!({"index": 1, "inbox": true, "confirmed": true})).is_err());
    // On Exchange, which knows them all; refused there, it's off, never run here.
    s.rules.clear();
    exchange(&mut s);
    keep(&mut s, Rule { server: true, ..losing[0].clone() });
    assert!(s.rules[0].server && s.rules[0].enabled);
    arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "another.alias@studio.example");
    assert!(moved(&s.take_jobs()).is_empty());
    s.server_rules_refused(&id, "the server refused: no".into(), false, &[]);
    assert!(!s.rules[0].enabled && s.rules[0].refused.is_some());
    done(s);
}

/// A rule that says nothing kept from before stops no other; another like it isn't taken.
#[test]
fn a_rule_that_says_nothing_is_kept_once() {
    let (mut s, _) = account("rules-empty-once");
    let empty = rule(vec![Condition::Subject(String::new())], vec![RuleAction::MarkRead]);
    s.rules = vec![empty.clone()];
    let tidy = rule(vec![Condition::Subject("news".into())], vec![RuleAction::MarkRead]);
    assert!(s.run("rules.set", &json!({"rules": [empty, tidy]})).is_ok());
    assert!(s.run("rules.set", &json!({"rules": [empty, empty]})).is_err());
    done(s);
}
