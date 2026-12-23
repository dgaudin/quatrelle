// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an agent asks to undo. The question says what comes back, and a yes is for that
//! change alone: another made meanwhile is asked about again.

use super::sending::agents_in;
use super::*;

/// What the question `t` says.
fn about(a: &MailApp, t: u64) -> Vec<String> {
    a.ui.agents.asks.iter().find(|x| x.ticket == t).map(|x| x.about.clone()).unwrap_or_default()
}

#[test]
fn an_undo_allowed_is_the_one_asked_about() {
    let (mut a, _ctx) = agents_in("agents-undo");
    let keys: Vec<_> = a.session.list.iter().take(3).map(|m| m.key.to_id()).collect();
    a.run("mail.delete", json!({"keys": keys[..1]}));
    let AgentAnswer::Asking(t) = a.agent_request("engine.execute", &json!({"command": "edit.undo", "params": {}})) else { panic!("asked") };
    let said = about(&a, t);
    assert!(said.iter().any(|l| l.starts_with("Messages going back: 1,") && l.contains("Inbox") && l.contains("Deleted Items")), "{said:?}");
    // The user deletes two more while the question waits.
    a.run("mail.delete", json!({"keys": keys[1..]}));
    let (undos, listed) = (a.session.undo.len(), a.session.list.len());
    a.agent_decide(t, true, false);
    assert!(a.agent_decisions().is_empty(), "nothing undone");
    assert_eq!((a.session.undo.len(), a.session.list.len()), (undos, listed), "the user's own change stays");
    let said = about(&a, t);
    assert!(said.iter().any(|l| l.starts_with("Messages going back: 2,")), "asked again about what would come back: {said:?}");
    a.agent_decide(t, true, false);
    assert!(matches!(a.agent_decisions().as_slice(), [(x, Ok(_))] if *x == t));
    assert_eq!(a.session.list.len(), listed + 2);
}
