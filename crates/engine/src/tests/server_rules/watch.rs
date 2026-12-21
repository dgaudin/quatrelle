// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the rule watch — the audit of the rules the account's server keeps, the
//! baseline only `security.rules.accept` moves, one notice per finding, an error never read
//! as « no rules ».

use super::*;
use quatrelle_model::organize::rulewatch::{Action, Condition, Rule};

pub(super) fn session_with_account(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    (s, id)
}

fn forward_rule(id: &str, name: &str, target: &str) -> Rule {
    Rule {
        id: id.into(),
        name: name.into(),
        enabled: true,
        unsupported: false,
        conditions: vec![Condition::SubjectContains(vec!["facture".into()])],
        actions: vec![Action::Forward(vec![target.into()]), Action::Delete],
    }
}

/// How many notices the rule watch itself emitted.
fn watch_notices(s: &Session) -> usize {
    s.notices.iter().filter(|n| n.template.contains("this account")).count()
}

fn server_rules(s: &mut Session, account: &str, watch: Vec<Rule>, error: Option<String>) {
    s.apply(quatrelle_model::Event::ServerRules {
        account: account.into(),
        ids: Vec::new(),
        others: Vec::new(),
        cleared: Vec::new(),
        error,
        watch,
        read: true,
        change: None,
        now: None,
    });
}

/// The full cycle: first audit, rule added, modified to an outside target, unchanged, removed,
/// accepted, then a read that fails.
#[test]
fn the_watch_audits_and_only_accept_moves_the_baseline() {
    let (mut s, account) = session_with_account("rulewatch-cycle");

    // The command queues a fresh read and answers with the last audit.
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["state"], "neverRun");
    assert!(s.take_jobs().iter().any(|j| matches!(j, quatrelle_model::Job::AuditRules { .. })), "the audit queues a read");

    // First read: the dangerous rule was already there — Existing, Critical, one notice.
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "x@evil.test")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["state"], "complete");
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["severity"], "critical");
    assert_eq!(findings[0]["change"], "existing");
    assert_eq!(watch_notices(&s), 1, "one notice for the finding");

    // The same read again: still reported (the baseline didn't move), but not notified twice.
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "x@evil.test")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["findings"].as_array().unwrap().len(), 1);
    assert_eq!(watch_notices(&s), 1, "the same finding is notified once");

    // The rule is modified to another outside target: the baseline hasn't moved (only accept
    // does), so it's still Existing — but a new fingerprint, so a new notice.
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "y@evil.test")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["findings"][0]["change"], "existing");
    assert_eq!(watch_notices(&s), 2);

    // Accepted: the baseline moves, the findings go.
    let accepted = s.run("security.rules.accept", &json!({"account": account})).unwrap();
    assert_eq!(accepted["accepted"], 1);
    assert_eq!(accepted["findings"], 0);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert!(report["findings"].as_array().unwrap().is_empty(), "accepted rules aren't reported");

    // A new rule appears, forwarding outside: Added, Critical, notified.
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "y@evil.test"), forward_rule("R2", "News", "z@evil.test")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    let findings = report["findings"].as_array().unwrap();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0]["ruleId"], "R2");
    assert_eq!(findings[0]["change"], "added");
    assert_eq!(watch_notices(&s), 3);

    // The rule is gone: not reported.
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "y@evil.test")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert!(report["findings"].as_array().unwrap().is_empty());

    // A read that fails (EWS disabled): the state says unavailable, the baseline and the
    // findings of the last good read stay, nothing is notified.
    server_rules(&mut s, &account, Vec::new(), Some("ErrorAccessDenied: EWS is disabled for this account".into()));
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["state"], "unavailable");
    assert_eq!(report["lastError"], "ErrorAccessDenied: EWS is disabled for this account");
    assert_eq!(watch_notices(&s), 3, "an error is never notified as a finding");
    // The baseline survived: the accepted rule is still not reported afterwards.
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "y@evil.test")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["state"], "complete");
    assert!(report["findings"].as_array().unwrap().is_empty(), "the error didn't wipe the baseline");
}

/// An account's own rules are watched too (the split for the dialog drops them, the watch
/// must not), and a rule the server won't describe makes the watch partial.
#[test]
fn the_watch_sees_our_own_rules_and_says_partial_when_it_cant_read_all() {
    let (mut s, account) = session_with_account("rulewatch-partial");
    let mut ours = forward_rule("R-OURS", "Mine", "colleague@contoso.example");
    ours.actions = vec![Action::Forward(vec!["colleague@contoso.example".into()])];
    ours.conditions = vec![Condition::SubjectContains(vec!["newsletter".into()])];
    let odd = Rule {
        id: "R-ODD".into(),
        name: "Odd".into(),
        enabled: true,
        unsupported: true,
        conditions: vec![Condition::SubjectContains(vec!["newsletter".into()])],
        actions: vec![Action::MarkRead],
    };
    server_rules(&mut s, &account, vec![ours, odd], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["state"], "partial", "an unsupported rule makes the watch partial, never 'all is well'");
    assert_eq!(report["rules"], 2, "every rule the server listed, ours included");
    // The internal forward isn't reported; the unsupported one has no external target either.
    assert!(report["findings"].as_array().unwrap().is_empty());
}

/// Trusted domains: a forward within the organisation's other domain isn't external.
#[test]
fn trusted_domains_keep_an_internal_forward_quiet() {
    let (mut s, account) = session_with_account("rulewatch-trusted");
    let set = s.run("security.rules.trustedDomains", &json!({"account": account, "domains": ["Billing.Corp.Example ", "@corp.example"]})).unwrap();
    assert_eq!(set["trustedDomains"], 2);
    server_rules(&mut s, &account, vec![forward_rule("R1", "Pay", "ap@billing.corp.example")], None);
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    // Still reported: the rule deletes too. Check the forward reason is gone.
    let reasons = report["findings"][0]["reasons"].to_string();
    assert!(!reasons.contains("externalForward"), "{reasons}");
    assert!(reasons.contains("deletes"), "{reasons}");
}

/// The tick reads each account's rules again after its interval.
#[test]
fn the_tick_reads_the_rules_again_after_the_interval() {
    let (mut s, account) = session_with_account("rulewatch-tick");
    // Not before the account is connected: a tick with no server signed in asks nothing.
    s.tick();
    assert!(s.take_jobs().iter().all(|j| !matches!(j, quatrelle_model::Job::AuditRules { .. })), "nothing to ask before signing in");
    s.apply(quatrelle_model::Event::Status { account: account.clone(), status: SyncStatus::Online { at: NOW } });
    s.tick();
    assert_eq!(
        s.take_jobs().iter().filter(|j| matches!(j, quatrelle_model::Job::AuditRules { account: a, .. } if a == &account)).count(),
        1,
        "due now the first time"
    );
    s.tick();
    assert_eq!(s.take_jobs().iter().filter(|j| matches!(j, quatrelle_model::Job::AuditRules { .. })).count(), 0, "not again before the interval");
}

/// The journal keeps the findings, capped; the documents survive a reopen.
#[test]
fn the_journal_and_the_documents_survive_a_reopen() {
    let store = temp("rulewatch-reopen");
    let (mut s, account) = {
        let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
        let id = s
            .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
            .unwrap()["account"]
            .as_str()
            .unwrap()
            .to_string();
        s.take_jobs();
        (s, id)
    };
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "x@evil.test")], None);
    s.run("security.rules.accept", &json!({"account": account})).unwrap();
    drop(s);
    let mut s = Session::open(Some(Store::open(store.root()).unwrap()), quatrelle_model::dates::Clock::new(NOW + 1, 0));
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["rules"], 1, "the last list was kept");
    // The baseline survived too: the same rule isn't reported again.
    assert!(report["findings"].as_array().unwrap().is_empty());
}

/// The other signals: a delegate already there is a warning, one added after the baseline is
/// critical, each notified once; a refused signal says Unavailable; accept clears both rules and
/// signals.
#[test]
fn the_signals_are_audited_per_signal_and_accepted_with_the_rules() {
    use quatrelle_model::organize::rulewatch::signals::{Maybe, OofSignal, Signals};
    let (mut s, account) = session_with_account("rulewatch-signals");
    let signals = Signals {
        delegates: Maybe::ok(vec!["evil@outside.test".into()]),
        oof: Maybe::ok(OofSignal { enabled: true, outside_all: true, external_reply: true, text_hash: 9 }),
        permissions: Maybe { ok: None, error: Some("ErrorAccessDenied".to_string()) },
        ..Default::default()
    };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: signals.clone() });
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert_eq!(report["signalStates"]["delegates"], "complete");
    assert_eq!(report["signalStates"]["permissions"], "unavailable", "a refused signal is unavailable, never 'none'");
    let sf = report["signalFindings"].as_array().unwrap();
    assert!(sf.iter().any(|f| f["signal"] == "delegates" && f["severity"] == "warning"));
    assert!(sf.iter().any(|f| f["signal"] == "oof" && f["severity"] == "info"));
    let n_findings = sf.iter().filter(|f| f["severity"] != "info").count();
    assert_eq!(n_findings, 1, "the delegate: {sf:?}");
    // Already there: on the banner and the audit page, not in a notice (it wasn't "added").
    assert_eq!(watch_notices(&s), 0, "nothing changed: nothing said");
    // Again: findings stay (baseline didn't move), still nothing said.
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals });
    assert_eq!(watch_notices(&s), 0);
    // Accept clears both.
    s.run("security.rules.accept", &json!({"account": account})).unwrap();
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert!(report["signalFindings"].as_array().unwrap().is_empty());
    // The journal has the entries.
    let journal = s.run("security.rules.journal", &json!({"account": account})).unwrap();
    assert!(journal["entries"].as_array().unwrap().iter().any(|e| e["signal"] == "delegates"));
    // A delegate added after the baseline: critical, notified.
    let more = Signals {
        delegates: Maybe::ok(vec!["evil@outside.test".into(), "new@outside.test".into()]),
        oof: Maybe::ok(OofSignal { enabled: true, outside_all: true, external_reply: true, text_hash: 9 }),
        permissions: Maybe { ok: None, error: Some("ErrorAccessDenied".to_string()) },
        ..Default::default()
    };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: more });
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert!(report["signalFindings"].as_array().unwrap().iter().any(|f| f["signal"] == "delegates" && f["severity"] == "critical"));
    assert_eq!(watch_notices(&s), 1, "the delegate added is said");
    let said: Vec<_> = s.notices.iter().filter(|n| n.template.contains("this account")).collect();
    assert!(said.iter().all(|n| n.critical), "a critical finding's notice comes before the others: {said:?}");
    // The tick queues the signals read too.
    s.apply(quatrelle_model::Event::Status { account: account.clone(), status: SyncStatus::Online { at: NOW } });
    s.tick();
    assert!(s.take_jobs().iter().any(|j| matches!(j, quatrelle_model::Job::AuditSignals { .. })));
}

/// What a mailbox ordinarily has is no « critical » alarm: automatic replies on for a leave (to
/// everyone outside, Exchange's default), an assistant delegated for years, folders the server
/// hides itself. At the first audit the delegate is a warning on the banner (no notice: nothing
/// was added); the auto-reply and the hidden folder only on the audit page.
#[test]
fn an_ordinary_mailbox_raises_no_critical_alarm() {
    use quatrelle_model::organize::rulewatch::signals::{Maybe, OofSignal, Signals};
    let (mut s, account) = session_with_account("rulewatch-ordinary");
    let signals = Signals {
        oof: Maybe::ok(OofSignal { enabled: true, outside_all: true, external_reply: true, text_hash: 9 }),
        delegates: Maybe::ok(vec!["assistant@contoso.example".into()]),
        permissions: Maybe::ok(vec![]),
        hidden_folders: Maybe::ok(vec!["Quick Step Settings".into()]),
        ..Default::default()
    };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: signals.clone() });
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    let sf = report["signalFindings"].as_array().unwrap().clone();
    assert!(sf.iter().all(|f| f["severity"] != "critical"), "nothing critical: {sf:?}");
    assert!(sf.iter().any(|f| f["signal"] == "delegates" && f["severity"] == "warning"), "{sf:?}");
    assert_eq!(watch_notices(&s), 0, "the delegate already there isn't said: {:?}", s.notices.iter().map(|n| n.template).collect::<Vec<_>>());
    // Ten minutes later, the same: nothing more said, nothing more journaled.
    let journal = s.run("security.rules.journal", &json!({"account": account})).unwrap()["entries"].as_array().unwrap().len();
    assert_eq!(journal, 1, "the delegate journaled once");
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals });
    assert_eq!(watch_notices(&s), 0);
    let again = s.run("security.rules.journal", &json!({"account": account})).unwrap()["entries"].as_array().unwrap().len();
    assert_eq!(again, journal, "the journal says a finding once, not at every read");
    // Accepted; the leave ends and the next one is set here: the server's answer is the baseline.
    s.run("security.rules.accept", &json!({"account": account})).unwrap();
    let leave = quatrelle_model::job::Vacation { enabled: true, text: "Back on Monday".into(), ..Default::default() };
    s.run("account.setVacation", &json!({"account": account, "enabled": true, "text": "Back on Monday"})).unwrap();
    s.take_jobs();
    s.apply(quatrelle_model::Event::Vacation { account: account.clone(), vacation: Some(leave.clone()), error: None });
    let read = |oof: OofSignal| Signals {
        oof: Maybe::ok(oof),
        delegates: Maybe::ok(vec!["assistant@contoso.example".into()]),
        permissions: Maybe::ok(vec![]),
        hidden_folders: Maybe::ok(vec!["Quick Step Settings".into()]),
        ..Default::default()
    };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: read(OofSignal::of(&leave)) });
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    assert!(report["signalFindings"].as_array().unwrap().is_empty(), "the user's own auto-reply: {report}");
    // Changed elsewhere (another text, to everyone outside): a warning, said once.
    let elsewhere = OofSignal { text_hash: 1, ..OofSignal::of(&leave) };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: read(elsewhere.clone()) });
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: read(elsewhere) });
    let report = s.run("security.rules.audit", &json!({"account": account})).unwrap();
    let sf = report["signalFindings"].as_array().unwrap().clone();
    assert!(sf.len() == 1 && sf[0]["signal"] == "oof" && sf[0]["severity"] == "warning", "{sf:?}");
    assert_eq!(watch_notices(&s), 1, "the auto-reply changed elsewhere");
}

/// The rules' journal says a finding once, when it's first found or changes, not at every read
/// till « This is me » (500 lines lost their history in a few days).
#[test]
fn the_rules_journal_says_a_finding_once() {
    let (mut s, account) = session_with_account("rulewatch-journal-once");
    let entries = |s: &mut Session| s.run("security.rules.journal", &json!({"account": account})).unwrap()["entries"].as_array().unwrap().len();
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "x@evil.test")], None);
    assert_eq!(entries(&mut s), 1);
    for _ in 0..3 {
        server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "x@evil.test")], None);
    }
    assert_eq!(entries(&mut s), 1, "the same rule read again isn't journaled again");
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "y@evil.test")], None);
    assert_eq!(entries(&mut s), 2, "changed: journaled");
    // A read that fails says nothing of the rules, and the next one doesn't say them again.
    server_rules(&mut s, &account, Vec::new(), Some("ErrorServerBusy".into()));
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "y@evil.test")], None);
    assert_eq!(entries(&mut s), 2);
}

/// The watch's revision moves when what it says may have (an audit, an acceptance), and only
/// then: the interface works its report out again by it.
#[test]
fn the_watch_revision_moves_with_what_it_says() {
    let (mut s, account) = session_with_account("rulewatch-revision");
    let r0 = s.watch_revision();
    assert_eq!(s.watch_revision(), r0, "reading it changes nothing");
    let _ = s.security_snapshot(&account);
    assert_eq!(s.watch_revision(), r0, "nor the report");
    server_rules(&mut s, &account, vec![forward_rule("R1", "Cleanup", "x@evil.test")], None);
    let r1 = s.watch_revision();
    assert_ne!(r1, r0, "an audit");
    s.run("security.rules.accept", &json!({"account": account})).unwrap();
    assert_ne!(s.watch_revision(), r1, "an acceptance");
}

/// A finding accepted away (« This is me ») that comes back later is said again, once, and a
/// signal's is journaled again: a rule put back after it was taken off and the acceptance, a
/// delegate added again. It was said only on the banner (its notice, and a signal's journal line,
/// skipped): what had been said of it was kept after the acceptance.
#[test]
fn a_finding_that_comes_back_after_this_is_me_is_said_again() {
    use quatrelle_model::organize::rulewatch::signals::{Maybe, Signals};
    let (mut s, account) = session_with_account("rulewatch-comes-back");
    let accept = |s: &mut Session| {
        s.run("security.rules.accept", &json!({"account": account})).unwrap();
    };
    server_rules(&mut s, &account, Vec::new(), None);
    accept(&mut s);
    let intruder = || vec![forward_rule("R2", "News", "z@evil.test")];
    server_rules(&mut s, &account, intruder(), None);
    assert_eq!(watch_notices(&s), 1, "the rule added is said");
    server_rules(&mut s, &account, Vec::new(), None);
    accept(&mut s);
    server_rules(&mut s, &account, intruder(), None);
    assert_eq!(watch_notices(&s), 2, "back after the acceptance: said again");
    server_rules(&mut s, &account, intruder(), None);
    assert_eq!(watch_notices(&s), 2, "once");

    let delegates = |who: &[&str]| Signals { delegates: Maybe::ok(who.iter().map(|w| w.to_string()).collect()), ..Default::default() };
    let lines = |s: &mut Session| {
        let journal = s.run("security.rules.journal", &json!({"account": account})).unwrap();
        journal["entries"].as_array().map_or(0, |e| e.iter().filter(|e| e["signal"] == "delegates").count())
    };
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: delegates(&[]) });
    accept(&mut s);
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: delegates(&["new@outside.test"]) });
    assert_eq!((watch_notices(&s), lines(&mut s)), (3, 1), "the delegate added is said and journaled");
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: delegates(&[]) });
    accept(&mut s);
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: delegates(&["new@outside.test"]) });
    assert_eq!((watch_notices(&s), lines(&mut s)), (4, 2), "added again after the acceptance: said and journaled again");
    s.apply(quatrelle_model::Event::SignalsFetched { account: account.clone(), signals: delegates(&["new@outside.test"]) });
    assert_eq!((watch_notices(&s), lines(&mut s)), (4, 2), "once");
}
