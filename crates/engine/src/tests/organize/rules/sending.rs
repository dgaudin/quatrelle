// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what a rule sends by itself, and the loops it doesn't start.

use super::*;

const ZOE: &str = "zoe@example.org";

fn forwards() -> Rule {
    rule(vec![Condition::Subject("hello".into())], vec![RuleAction::Forward(vec![ZOE.into()])])
}

/// The messages the jobs send: whom to, and their source.
fn sent(jobs: &[Job]) -> Vec<(Vec<String>, String)> {
    jobs.iter()
        .filter_map(|j| match j {
            Job::Send { raw, recipients, from, .. } => {
                assert_eq!(from, ME);
                Some((recipients.clone(), String::from_utf8_lossy(raw).into_owned()))
            }
            _ => None,
        })
        .collect()
}

/// `raw` comes as message `uid`: what is sent for it.
fn comes(s: &mut Session, id: &str, uid: u32, from: &str, head: &str) -> Vec<(Vec<String>, String)> {
    let key = arrives(s, id, "INBOX", uid, from, "Hello", "");
    s.apply(Event::Body { key, raw: source(from, "Hello", head, "How are you?") });
    sent(&s.take_jobs())
}

#[test]
fn a_rule_forwards_redirects_and_answers() {
    let (mut s, id) = account("rules-forward");
    keep(&mut s, forwards());
    let out = comes(&mut s, &id, 2, "ann@example.org", "");
    let [(to, raw)] = out.as_slice() else { panic!("{out:?}") };
    assert_eq!(to, &[ZOE]);
    assert!(raw.starts_with(&format!("Auto-Submitted: auto-generated\r\nX-Loop: {ME}\r\n")) && raw.contains("How are you?"), "{raw}");
    assert!(raw.contains(&format!("<{ME}>")) && raw.to_lowercase().contains("subject: fw"), "{raw}");
    assert!(s.folder_state(&id, "INBOX").messages.iter().any(|m| m.key.uid == 2 && m.flags.forwarded));

    s.rules.clear();
    keep(&mut s, rule(vec![Condition::Subject("hello".into())], vec![RuleAction::Redirect(vec![ZOE.into()])]));
    let out = comes(&mut s, &id, 3, "ann@example.org", "Bcc: kai@example.org\r\n");
    assert!(out[0].1.contains("\r\nFrom: ann@example.org\r\n") && out[0].1.contains("Resent-To: zoe@example.org\r\n"), "{}", out[0].1);
    assert!(!out[0].1.contains("kai@"), "whom she hid stays hidden: {}", out[0].1);

    s.rules.clear();
    keep(&mut s, rule(vec![Condition::Subject("hello".into())], vec![RuleAction::ForwardAsAttachment(vec![ZOE.into()])]));
    let out = comes(&mut s, &id, 4, "ann@example.org", "");
    assert!(out[0].1.contains("message/rfc822"), "{}", out[0].1);

    s.rules.clear();
    s.run("templates.save", &json!({"title": "Away", "text": "Back on Monday"})).unwrap();
    keep(&mut s, rule(vec![Condition::Subject("hello".into())], vec![RuleAction::Reply("away".into())]));
    let out = comes(&mut s, &id, 5, "ann@example.org", "Return-Path: <ann-back@example.org>\r\n");
    assert_eq!(out[0].0, ["ann-back@example.org"], "where an automatic answer goes");
    assert!(out[0].1.starts_with("Auto-Submitted: auto-replied\r\n") && out[0].1.contains("Back on Monday"), "{}", out[0].1);
    assert!(out[0].1.contains("In-Reply-To: <m@example.org>"), "{}", out[0].1);
    assert!(comes(&mut s, &id, 6, "ann@example.org", "Return-Path: <ann-back@example.org>\r\n").is_empty(), "once a week");
    done(s);
}

/// Mail a program, a list, a bounce or the account itself wrote, or that went through already,
/// starts nothing; and the message a rule couldn't send isn't deleted by it.
#[test]
fn a_rule_starts_no_loop() {
    let (mut s, id) = account("rules-loop");
    let both =
        Rule { actions: vec![RuleAction::Forward(vec![ZOE.into()]), RuleAction::Reply("Away".into()), RuleAction::DeleteForGood], ..forwards() };
    s.run("templates.save", &json!({"title": "Away", "text": "Back on Monday"})).unwrap();
    keep(&mut s, both);
    let mut uid = 2;
    for (from, head) in [
        ("ann@example.org", "Auto-Submitted: auto-replied\r\n"),
        ("ann@example.org", "List-Id: <news.example.org>\r\n"),
        ("ann@example.org", "Precedence: bulk\r\n"),
        ("ann@example.org", "Return-Path: <>\r\n"),
        ("ann@example.org", &format!("X-Loop: {ME}\r\n")),
        ("ann@example.org", "Content-Type: multipart/report; report-type=delivery-status; boundary=x\r\n"),
        (ME, ""),
        ("", ""),
    ] {
        let key = arrives(&mut s, &id, "INBOX", uid, from, "Hello", "");
        s.apply(Event::Body { key, raw: source(from, "Hello", head, "How are you?") });
        let jobs = s.take_jobs();
        assert!(sent(&jobs).is_empty() && moved(&jobs).is_empty(), "{from} {head}: {jobs:?}");
        uid += 1;
    }
    // Nobody reads the answers there: sent on, not answered, and so not deleted.
    let key = arrives(&mut s, &id, "INBOX", uid, "no-reply@example.org", "Hello", "");
    s.apply(Event::Body { key, raw: source("no-reply@example.org", "Hello", "", "Your code") });
    let jobs = s.take_jobs();
    assert_eq!((sent(&jobs).len(), moved(&jobs).len()), (1, 0));
    // Sent on: deleted where it can still be found, should it come back refused.
    let key = arrives(&mut s, &id, "INBOX", uid + 1, "ann@example.org", "Hello", "");
    s.apply(Event::Body { key, raw: source("ann@example.org", "Hello", "", "Hi") });
    let jobs = s.take_jobs();
    assert_eq!((sent(&jobs).len(), moved(&jobs)), (2, vec!["Trash".to_string()]));
    // What one's own rule sent, come back, starts nothing.
    let back = sent(&jobs)[0].1.clone();
    let key = arrives(&mut s, &id, "INBOX", uid + 2, ZOE, "Hello", "");
    s.apply(Event::Body { key, raw: back.into_bytes() });
    assert!(sent(&s.take_jobs()).is_empty());
    done(s);
}

/// So many an hour, said once when reached, and again the hour after; the count outlives the
/// session.
#[test]
fn a_storm_of_mail_is_not_sent_on() {
    let (mut s, id) = account("rules-hour");
    keep(&mut s, forwards());
    let n: usize = (0..70).map(|i| comes(&mut s, &id, 2 + i, &format!("a{i}@example.org"), "").len()).sum();
    assert_eq!(n, 60);
    let said = |s: &Session| s.notices.iter().filter(|n| n.text.contains("in an hour")).count();
    assert_eq!(said(&s), 1);
    let store = s.store.clone();
    drop(s);
    let mut s = Session::open(store, quatrelle_model::dates::Clock::new(NOW + 60, 0));
    folders(&mut s, &id);
    arrives(&mut s, &id, "INBOX", 99, "bob@example.org", "Lunch", "");
    assert!(comes(&mut s, &id, 100, "ann@example.org", "").is_empty(), "still that hour");
    s.clock.now = NOW + 3700;
    assert_eq!(comes(&mut s, &id, 101, "ann@example.org", "").len(), 1);
    done(s);
}

/// An answer lost on the way never sends again; what went or didn't is said by the rule's name.
#[test]
fn a_message_sent_by_a_rule_is_said_by_its_name() {
    let (mut s, id) = account("rules-said");
    keep(&mut s, forwards());
    let key = arrives(&mut s, &id, "INBOX", 2, "ann@example.org", "Hello", "");
    let raw = source("ann@example.org", "Hello", "", "Hi");
    s.apply(Event::Body { key: key.clone(), raw: raw.clone() });
    let jobs = s.take_jobs();
    let Some(Job::Send { id: went, .. }) = jobs.iter().find(|j| matches!(j, Job::Send { .. })) else { panic!("{jobs:?}") };
    s.apply(Event::SendFailed { account: id.clone(), id: *went, error: "the connection was lost".into(), unconfirmed: true });
    assert!(s.notices.last().unwrap().text.contains("Mine"), "{:?}", s.notices);
    // Its source comes again, the account syncs again: nothing goes again.
    s.apply(Event::Body { key, raw });
    s.tick();
    assert!(sent(&s.take_jobs()).is_empty());
    done(s);
}
