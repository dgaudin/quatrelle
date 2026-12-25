// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Graph: every test, exception and action of a rule written then read back; a rule changed here
//! sends what changed and nothing else.

use quatrelle_model::Sensitivity;

use super::*;
use crate::graph::{listed_rule_read, rule_changes};

#[test]
fn every_part_of_a_rule_is_written_and_read_back() {
    let r = Rule {
        conditions: vec![
            Condition::Body(vec!["text".into()]),
            Condition::SubjectOrBody(vec!["either".into()]),
            Condition::Header { name: String::new(), any: vec!["X-Team: blue".into()] },
            Condition::Importance(-1),
            Condition::Sensitivity(Sensitivity::Private),
            Condition::Category("Work".into()),
            Condition::Size { min: None, max: Some(300) },
            Condition::OnlyToMe,
        ],
        exceptions: vec![Condition::CcMe, Condition::MeetingRequest, Condition::Subject("no".into())],
        actions: vec![
            RuleAction::Forward(vec!["ann@example.org".into()]),
            RuleAction::Redirect(vec!["zoe@example.org".into()]),
            RuleAction::DeleteForGood,
            RuleAction::SetImportance(1),
        ],
        ..news("Whole", "x")
    };
    let mut sent = rule_changes(&r, None, &json!({}));
    sent["id"] = json!("R1");
    let back = listed_rule_read(&sent).and_then(|f| f.rule).unwrap_or_else(|| panic!("{sent}"));
    let said = |v: Vec<String>| v.into_iter().collect::<std::collections::BTreeSet<_>>();
    assert_eq!(said(back.conditions.iter().map(|c| format!("{c:?}")).collect()), said(r.conditions.iter().map(|c| format!("{c:?}")).collect()));
    assert_eq!(said(back.exceptions.iter().map(|c| format!("{c:?}")).collect()), said(r.exceptions.iter().map(|c| format!("{c:?}")).collect()));
    assert_eq!(said(back.actions.iter().map(|c| format!("{c:?}")).collect()), said(r.actions.iter().map(|c| format!("{c:?}")).collect()));
}

/// Renamed here, a rule keeps on the server the parts not named in the request (Graph leaves
/// those as they are); an exception taken off is said to be none.
#[test]
fn a_rule_changed_here_sends_what_changed() {
    let was = json!({
        "id": "R1", "displayName": "Urgent", "sequence": 4, "isEnabled": true,
        "conditions": { "bodyContains": ["urgent"] },
        "exceptions": { "fromAddresses": [{ "emailAddress": { "name": "Ben Chan", "address": "ben@example.org" } }] },
        "actions": { "forwardTo": [{ "emailAddress": { "name": "Ann Lee", "address": "ann@example.org" } }] },
    });
    let rule = listed_rule_read(&was).and_then(|f| f.rule).unwrap();
    let sent = rule_changes(&Rule { name: "Very urgent".into(), ..rule.clone() }, None, &was);
    assert_eq!(sent["displayName"], "Very urgent");
    assert!(sent.get("conditions").is_none() && sent.get("exceptions").is_none() && sent.get("actions").is_none(), "{sent}");
    let sent = rule_changes(&Rule { exceptions: vec![], ..rule }, None, &was);
    assert!(sent["exceptions"].is_null() || sent["exceptions"]["fromAddresses"].is_null(), "{sent}");
    assert!(sent.get("exceptions").is_some() && sent.get("actions").is_none(), "{sent}");
}
