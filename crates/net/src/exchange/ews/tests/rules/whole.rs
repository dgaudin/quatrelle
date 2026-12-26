// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: every test, exception and action of a rule, written then read back the same; and a rule
//! made in Outlook with words of the text, an exception and a forward, changed here.

use quatrelle_model::Sensitivity;

use super::*;

/// What Exchange can say of a rule, each part once.
fn whole() -> Rule {
    let word = |w: &str| vec![w.to_string(), format!("{w} & more")];
    Rule {
        name: "Whole".into(),
        server: true,
        stop: true,
        priority: Some(3),
        conditions: vec![
            Condition::Body(word("text")),
            Condition::SubjectOrBody(word("either")),
            Condition::Header { name: String::new(), any: word("X-Team: blue") },
            Condition::Importance(1),
            Condition::Sensitivity(Sensitivity::Confidential),
            Condition::Category("Work".into()),
            Condition::Size { min: Some(10), max: None },
            Condition::Received { after: Some(1_767_225_600), before: Some(1_798_761_599) },
            Condition::ToMe,
            Condition::MeetingRequest,
        ],
        exceptions: vec![
            Condition::OnlyToMe,
            Condition::CcMe,
            Condition::NotToMe,
            Condition::ToOrCcMe,
            Condition::Importance(-1),
            Condition::HasAttachment,
        ],
        actions: vec![
            RuleAction::Forward(vec!["ann@example.org".into(), "zoe@example.org".into()]),
            RuleAction::ForwardAsAttachment(vec!["ann@example.org".into()]),
            RuleAction::Redirect(vec!["zoe@example.org".into()]),
            RuleAction::DeleteForGood,
            RuleAction::CopyTo("id:F2".into()),
            RuleAction::SetImportance(0),
        ],
        ..Default::default()
    }
}

fn alike(a: &Rule, b: &Rule) {
    let set = |v: &[Condition]| v.iter().map(|c| format!("{c:?}")).collect::<std::collections::BTreeSet<_>>();
    let does = |v: &[RuleAction]| v.iter().map(|c| format!("{c:?}")).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(set(&a.conditions), set(&b.conditions));
    assert_eq!(set(&a.exceptions), set(&b.exceptions));
    assert_eq!(does(&a.actions), does(&b.actions));
    assert_eq!((&a.name, a.stop, a.enabled), (&b.name, b.stop, b.enabled));
}

#[test]
fn every_part_of_a_rule_is_written_and_read_back() {
    let r = whole();
    assert!(r.server_blockers().is_empty(), "{:?}", r.server_blockers());
    let mut written = r.clone();
    // (The worker writes the folder's own id.)
    written.actions.iter_mut().for_each(|a| {
        if let RuleAction::CopyTo(f) = a {
            *f = "id:F2".into();
        }
    });
    let xml = inbox_rule_xml(&written, None, 3, Some("R1")).unwrap();
    let back = read_back(&xml).into_iter().next().and_then(|f| f.rule).unwrap_or_else(|| panic!("{xml}"));
    alike(&back, &r);
    // In the schema's order ([MS-OXWSRULES] 2.2.4.4, 2.2.4.1): Exchange refuses any other.
    let order = |names: &[&str]| {
        let at: Vec<usize> = names.iter().map(|n| xml.find(&format!("<t:{n}>")).unwrap_or_else(|| panic!("{n}: {xml}"))).collect();
        assert!(at.is_sorted(), "{names:?}: {xml}");
    };
    order(&[
        "Categories",
        "ContainsBodyStrings",
        "ContainsHeaderStrings",
        "ContainsSubjectOrBodyStrings",
        "Importance",
        "IsMeetingRequest",
        "SentToMe",
        "Sensitivity",
        "WithinDateRange",
        "WithinSizeRange",
        "Exceptions",
        "Actions",
        "CopyToFolder",
        "ForwardAsAttachmentToRecipients",
        "ForwardToRecipients",
        "MarkImportance",
        "PermanentDelete",
        "RedirectToRecipients",
        "StopProcessingRules",
    ]);
}

/// A rule with words of the text, an exception and a forward to someone the server names by a
/// directory path: read whole, renamed, everything else goes back byte for byte.
#[test]
fn outlooks_rule_changed_here_keeps_its_exception_and_its_forward() {
    let parts = format!(
        "<t:Conditions><t:ContainsBodyStrings><t:String>urgent</t:String></t:ContainsBodyStrings></t:Conditions>\
         <t:Exceptions><t:FromAddresses>{BEN}</t:FromAddresses></t:Exceptions>\
         <t:Actions><t:ForwardToRecipients>{BEN}{ANN}</t:ForwardToRecipients></t:Actions>"
    );
    let was = element(&format!(
        "<t:RuleId Id=\"R7\"/><t:DisplayName>Urgent</t:DisplayName><t:Priority>2</t:Priority><t:IsEnabled>true</t:IsEnabled>{parts}"
    ));
    let rule = server_rule(&was).rule.unwrap();
    assert_eq!(rule.exceptions, [Condition::From("Ben Chan".into())]);
    let xml = rule_written_over(&was, &Rule { name: "Very urgent".into(), ..rule.clone() }, None).unwrap();
    assert!(xml.contains(&parts), "{xml}");
    // One more to send to: the others as the server wrote them; the exception too.
    let more =
        Rule { actions: vec![RuleAction::Forward(vec!["Ben Chan".into(), "ann@example.org".into(), "zoe@example.org".into()])], ..rule.clone() };
    let xml = rule_written_over(&was, &more, None).unwrap();
    assert!(xml.contains(&format!("<t:ForwardToRecipients>{BEN}{ANN}<t:Address><t:EmailAddress>zoe@example.org")), "{xml}");
    assert!(xml.contains(&format!("<t:Exceptions><t:FromAddresses>{BEN}</t:FromAddresses></t:Exceptions>")), "{xml}");
    // The exception taken off: none left there.
    let xml = rule_written_over(&was, &Rule { exceptions: vec![], ..rule }, None).unwrap();
    assert!(!xml.contains("Exceptions"), "{xml}");
}

/// A part the server has and Quatrelle doesn't know is never written over, whatever changed here:
/// the rule would do more than it did.
#[test]
fn a_rule_with_a_part_not_known_is_not_written_over() {
    let was = |parts: &str| {
        element(&format!(
            "<t:RuleId Id=\"R7\"/><t:DisplayName>Urgent</t:DisplayName><t:Priority>2</t:Priority><t:IsEnabled>true</t:IsEnabled>\
             <t:Conditions><t:ContainsSubjectStrings><t:String>x</t:String></t:ContainsSubjectStrings></t:Conditions>{parts}\
             <t:Actions><t:Delete>true</t:Delete></t:Actions>"
        ))
    };
    let r = Rule { name: "Renamed".into(), ..server_rule(&was("")).rule.unwrap() };
    assert!(try_over(&was(""), &r).is_ok());
    assert!(try_over(&was("<t:Exceptions><t:FlaggedForAction>FollowUp</t:FlaggedForAction></t:Exceptions>"), &r).is_err());
}

/// A test that would be left out of what is written isn't: the rule isn't sent.
#[test]
fn a_rule_is_never_written_wider_than_it_reads() {
    let gone = |conditions: Vec<Condition>, exceptions: Vec<Condition>| Rule {
        name: "Gone".into(),
        conditions,
        exceptions,
        actions: vec![RuleAction::DeleteForGood],
        ..Default::default()
    };
    assert!(writable(&gone(vec![Condition::ToMe], vec![])).is_ok());
    for c in [Condition::From("".into()), Condition::Body(vec![" ".into()]), Condition::Size { min: None, max: None }, Condition::Bulk] {
        assert!(writable(&gone(vec![Condition::ToMe, c.clone()], vec![])).is_err(), "{c:?}");
        assert!(writable(&gone(vec![Condition::ToMe], vec![c.clone()])).is_err(), "{c:?}");
    }
    assert!(writable(&gone(vec![], vec![])).is_err(), "every message");
}

fn try_over(was: &El, r: &Rule) -> std::result::Result<String, String> {
    rule_written_over(was, r, None).map_err(|e| e.to_string())
}

fn writable(r: &Rule) -> std::result::Result<String, String> {
    inbox_rule_xml(r, None, 1, None).map_err(|e| e.to_string())
}
