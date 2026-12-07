// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A rule sent again without its id on the server (the id of the rule made there never came
//! back: Quatrelle, or the CLI, closed first): the server's own rule of the same name and
//! conditions is taken as it, written over, not made a second time.

use quatrelle_model::organize::{Condition, Rule, RuleAction};

use super::*;

/// A rule Quatrelle sends to the server.
fn rule(name: &str, subject: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        account: None,
        conditions: vec![Condition::Subject(subject.into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: None,
        priority: None,
        refused: None,
    }
}

#[test]
fn a_rule_sent_again_without_its_id_is_the_servers_not_a_second() {
    for grommunio in [false, true] {
        let server = served(grommunio, |d| {
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        });
        let c = signed_in(&server);
        let first = c.set_inbox_rules(&[(rule("Newsletters", "newsletter"), None)], &[]).unwrap();
        let [(_, id)] = &first[..] else { panic!("grommunio {grommunio}: {first:?}") };
        // Sent again as if its id never came back, beside one of the same name that looks at
        // something else: that one is made.
        let again = c.set_inbox_rules(&[(rule("Newsletters", "newsletter"), None), (rule("Newsletters", "offers"), None)], &[]).unwrap();
        let kept = server.data.lock().unwrap().rules.clone();
        assert_eq!(kept.len(), 2, "grommunio {grommunio}: {kept:?}");
        assert_eq!(again.first().map(|(_, i)| i), Some(id), "grommunio {grommunio}: taken as the server's own");
        assert!(again.get(1).is_some_and(|(_, i)| i != id), "grommunio {grommunio}: {again:?}");
        let sent = server.data.lock().unwrap().rule_updates.last().cloned().unwrap_or_default();
        assert_eq!(sent.matches("<t:SetRuleOperation>").count(), 1, "grommunio {grommunio}: {sent}");
    }
}
