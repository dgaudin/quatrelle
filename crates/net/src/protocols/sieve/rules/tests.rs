// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
use super::*;

fn rule(conditions: Vec<Condition>, exceptions: Vec<Condition>, actions: Vec<RuleAction>) -> Rule {
    Rule { name: "R".into(), server: true, conditions, exceptions, actions, ..Default::default() }
}

fn said(r: &Rule, me: &[String]) -> String {
    script(&Settings { rules: vec![r.clone()], ..Default::default() }, None, me).replace("\r\n", "\n")
}

/// The exceptions go in the test: any one of them keeps the rule from running.
#[test]
fn exceptions_are_written_with_the_conditions() {
    let r = rule(vec![Condition::From("a@example.org".into())], vec![Condition::Subject("keep".into())], vec![RuleAction::DeleteForGood]);
    let s = said(&r, &[]);
    assert!(s.contains("if allof(header :contains \"from\" \"a@example.org\", not header :contains \"subject\" \"keep\") {\n    discard;\n}"), "{s}");
    assert_eq!(read_rules(&s), std::slice::from_ref(&r), "read back whole");
    let two = Rule { conditions: vec![], exceptions: vec![Condition::Subject("a".into()), Condition::Size { min: None, max: Some(1) }], ..r };
    let s = said(&two, &[]);
    assert!(s.contains("if allof(true, not anyof(header :contains \"subject\" \"a\", not size :over 1024)) {"), "{s}");
}

/// A part the server can't do makes the rule one it doesn't run at all: without its exception,
/// or one of its conditions, it would act on other mail.
#[test]
fn a_rule_the_server_cannot_say_whole_is_not_written() {
    let from = || vec![Condition::From("a@example.org".into())];
    let body = || vec![Condition::Body(vec!["keep".into()])];
    for r in [
        rule(from(), body(), vec![RuleAction::DeleteForGood]),
        rule([from(), body()].concat(), vec![], vec![RuleAction::DeleteForGood]),
        rule([from(), vec![Condition::Subject(" ".into())]].concat(), vec![], vec![RuleAction::DeleteForGood]),
        rule(from(), vec![], vec![RuleAction::MarkRead, RuleAction::Notify("x".into())]),
        // One's own address isn't known: whether the exception holds can't be told.
        rule(from(), vec![Condition::ToMe], vec![RuleAction::DeleteForGood]),
        Rule { sent: true, ..rule(from(), vec![], vec![RuleAction::MarkRead]) },
    ] {
        let s = said(&r, &[]);
        assert!(!s.contains("if "), "{s}");
    }
}

/// What someone types in a rule stays inside its string.
#[test]
fn a_rule_adds_no_statement_of_its_own() {
    let evil = "x\"; discard; #\\".to_string();
    let r = rule(vec![Condition::Header { name: "X-A".into(), any: vec![evil.clone()] }], vec![], vec![RuleAction::Redirect(vec![evil])]);
    let s = said(&r, &[]);
    assert!(s.contains(r#"header :contains "X-A" ["x\"; discard; #\\"]"#) && s.contains(r#"redirect :copy "x\"; discard; #\\";"#), "{s}");
    let named = rule(vec![Condition::Header { name: "X\" discard".into(), any: vec!["a".into()] }], vec![], vec![RuleAction::MarkRead]);
    assert!(!said(&named, &[]).contains("if "), "not a header's name");
}

#[test]
fn conditions_and_actions_as_sieve() {
    let me = ["me@example.org".to_string(), "alias@example.org".to_string()];
    let says = |c: Condition| said(&rule(vec![c], vec![], vec![RuleAction::MarkRead]), &me);
    for (c, test) in [
        (
            Condition::ToMe,
            r#"if anyof(address :is "to" ["me@example.org", "alias@example.org"], address :matches "to" ["me+*@example.org", "alias+*@example.org"]) {"#,
        ),
        (Condition::NotToMe, r#"if not anyof(address :is "to" ["me@example.org", "#),
        (Condition::Sensitivity(Sensitivity::Confidential), r#"if header :is "sensitivity" "Company-Confidential" {"#),
        (Condition::Sensitivity(Sensitivity::Normal), r#"if not header :is "sensitivity" ["Personal", "Private", "Company-Confidential"] {"#),
        (Condition::Size { min: Some(2), max: Some(3) }, "if allof(not size :under 2048, not size :over 3072) {"),
        (Condition::Header { name: "X-Spam:".into(), any: vec!["yes".into()] }, r#"if header :contains "X-Spam" ["yes"] {"#),
    ] {
        let s = says(c);
        assert!(s.contains(test), "{test}\n{s}");
    }
    let odd = said(&rule(vec![Condition::ToMe], vec![], vec![RuleAction::MarkRead]), &["a*b?@example.org".into()]);
    assert!(odd.contains(r#"address :matches "to" ["a\\*b\\?+*@example.org"]"#), "{odd}");
    let s = says(Condition::Received { after: Some(0), before: Some(86_399) });
    assert!(s.contains(r#"require ["imap4flags", "date", "relational"];"#), "{s}");
    assert!(s.contains(r#""gt" "date" "1970-01-01""#) && s.contains(r#""lt" "date" "1970-01-02""#), "up to the last second of the day: {s}");
    let to = vec!["b@example.org".to_string(), "c@example.org".to_string()];
    let s = said(&rule(vec![Condition::ToMe], vec![], vec![RuleAction::CopyTo("Kept".into()), RuleAction::Redirect(to)]), &me);
    assert!(s.contains(r#"require ["fileinto", "copy"];"#), "{s}");
    assert!(s.contains("fileinto :copy \"Kept\";\n    redirect :copy \"b@example.org\";\n    redirect :copy \"c@example.org\";"), "{s}");
}

/// Numbers from a damaged file stay numbers a server takes.
#[test]
fn a_size_stays_within_what_a_server_takes() {
    let s = said(&rule(vec![Condition::Size { min: Some(u32::MAX), max: None }], vec![], vec![RuleAction::MarkRead]), &[]);
    assert!(s.contains("size :under 2147483647"), "{s}");
}
