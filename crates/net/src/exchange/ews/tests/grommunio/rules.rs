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
        ..Default::default()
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

/// The rule taken as the server's own is the one the change was about: the id it had here, to be
/// deleted, isn't deleted in the same request, nor twice. A server takes one operation per rule
/// ([MS-OXWSRULES]: a second is refused, and nothing is done). Two rules claiming one id: the
/// second is made.
#[test]
fn a_rule_taken_as_the_servers_own_is_not_deleted_in_the_same_request() {
    for grommunio in [false, true] {
        let server = served(grommunio, |d| {
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        });
        let c = signed_in(&server);
        let first = c.set_inbox_rules(&[(rule("Newsletters", "newsletter"), None)], &[]).unwrap();
        let [(_, id)] = &first[..] else { panic!("grommunio {grommunio}: {first:?}") };
        let again = c
            .set_inbox_rules(&[(rule("Newsletters", "newsletter"), None)], &[id.clone(), id.clone()])
            .unwrap_or_else(|e| panic!("grommunio {grommunio}: {e}"));
        assert_eq!(again, [("Newsletters".to_string(), id.clone())], "grommunio {grommunio}");
        assert_eq!(server.data.lock().unwrap().rules.len(), 1, "grommunio {grommunio}: kept");
        let sent = server.data.lock().unwrap().rule_updates.last().cloned().unwrap_or_default();
        let ops = (sent.matches("<t:SetRuleOperation>").count(), sent.matches("<t:DeleteRuleOperation>").count());
        assert_eq!(ops, (1, 0), "grommunio {grommunio}: {sent}");
        // A copy of it that kept its id: made beside it.
        let copy = Rule { remote_id: Some(id.clone()), ..rule("Newsletters", "newsletter") };
        let both = c.set_inbox_rules(&[(copy.clone(), None), (copy, None)], &[]).unwrap_or_else(|e| panic!("grommunio {grommunio}: {e}"));
        assert_eq!(server.data.lock().unwrap().rules.len(), 2, "grommunio {grommunio}");
        assert!(both.get(1).is_some_and(|(_, i)| i != id), "grommunio {grommunio}: {both:?}");
    }
}

/// A server refuses a request with two operations on one rule, all of it ([MS-OXWSRULES]
/// `RuleOperationErrors`): what it said of each operation it refused is in the error, the rule
/// it was about named.
#[test]
fn a_refused_rule_change_says_what_the_server_said_of_each_rule() {
    for grommunio in [false, true] {
        let server = served(grommunio, |d| {
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        });
        let c = signed_in(&server);
        let first = c.set_inbox_rules(&[(rule("Newsletters", "newsletter"), None)], &[]).unwrap();
        let [(_, id)] = &first[..] else { panic!("grommunio {grommunio}: {first:?}") };
        let delete = format!("<t:DeleteRuleOperation><t:RuleId Id=\"{id}\">{id}</t:RuleId></t:DeleteRuleOperation>");
        let names = ["Newsletters".to_string(), "Newsletters".to_string()];
        let e = c.update_rules(&format!("{delete}{delete}"), &names).map(|()| "done".to_string()).unwrap_or_else(|e| e.to_string());
        assert!(e.starts_with("the server refused: "), "grommunio {grommunio}: {e}");
        for said in ["ErrorInboxRulesValidationError", "\"Newsletters\": RuleId DuplicatedOperationOnTheSameRule ("] {
            assert!(e.contains(said), "grommunio {grommunio}: {said} in {e}");
        }
        assert_eq!(server.data.lock().unwrap().rules.len(), 1, "grommunio {grommunio}: nothing done");
    }
}
