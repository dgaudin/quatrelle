// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Issue #243: another program made its Sieve script the one that runs, and Quatrelle's rules
//! on the server stopped. The engine keeps what the server said, and makes them run again only
//! when asked.

use super::*;

#[test]
fn rules_another_program_stopped_run_again_only_when_asked() {
    use quatrelle_model::organize::{Condition, Rule, RuleAction};
    let mut s = sample_session("sieve-not-running");
    let account = s.accounts[0].config.id.clone();
    let not_running = |on: bool| quatrelle_model::Event::RulesNotRunning { account: account.clone(), not_running: on };
    // Nothing of Quatrelle's on the server: nothing stopped, nothing to run again.
    s.apply(not_running(true));
    assert!(s.rules_not_running.is_empty());
    assert!(matches!(s.run("rules.server.resume", &json!({ "account": account })), Err(CmdError::Disabled(_))));
    let rule = Rule {
        name: "Shop".into(),
        enabled: true,
        account: Some(account.clone()),
        conditions: vec![Condition::From("orders@shop.example".into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: Some("sieve:Shop".into()),
        priority: None,
        refused: None,
        ..Default::default()
    };
    // As it's kept once the server has it: no command gives it that id.
    s.rules = vec![rule];
    // The server said they don't run: kept, and nothing sent on its own.
    s.apply(not_running(true));
    assert!(s.rules_not_running.contains(&account));
    assert!(s.take_jobs().is_empty(), "never run again without being asked");
    // Asked: Quatrelle's rules are written again, the other program's left to the server.
    s.run("rules.server.resume", &json!({ "account": account })).unwrap();
    let sent: Vec<(String, Vec<Rule>, Vec<String>)> = s
        .take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            quatrelle_model::Job::SetServerRules { account, rules, delete, .. } => Some((account, rules, delete)),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].0.as_str(), sent[0].1.len(), sent[0].2.len()), (account.as_str(), 1, 0));
    // The server's next read says they run: nothing more to do.
    s.apply(not_running(false));
    assert!(s.rules_not_running.is_empty());
    assert!(matches!(s.run("rules.server.resume", &json!({ "account": account })), Err(CmdError::Disabled(_))));
    assert!(matches!(s.run("rules.server.resume", &json!({})), Err(CmdError::Params(_))));
}
