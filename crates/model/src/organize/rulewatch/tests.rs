// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin

use super::*;

fn own() -> Vec<String> {
    vec!["example.org".to_string()]
}

fn rule(id: &str, name: &str, conditions: Vec<Condition>, actions: Vec<Action>) -> Rule {
    Rule { id: id.to_string(), name: name.to_string(), enabled: true, unsupported: false, conditions, actions }
}

fn cond() -> Vec<Condition> {
    vec![Condition::FromContains(vec!["newsletter".to_string()])]
}

#[test]
fn domain_parsing() {
    assert_eq!(domain_of("Bob <bob@Evil.EXAMPLE>").as_deref(), Some("evil.example"));
    assert_eq!(domain_of("a@Sub.Example.ORG.").as_deref(), Some("sub.example.org"));
    assert_eq!(domain_of("pas-une-adresse"), None);
    assert_eq!(domain_of("a@"), None);
    assert_eq!(domain_of("a@ex ample.org"), None);
}

#[test]
fn own_domains_come_from_the_addresses_and_the_trusted_list() {
    let d = own_domains("Ana@Corp.example", "ana@corp.example", &["@billing.example.".into(), "corp.example".into()]);
    assert_eq!(d, vec!["corp.example".to_string(), "billing.example".to_string()]);
    assert!(own_domains("not-an-address", "", &[]).is_empty());
}

#[test]
fn subdomain_of_an_own_domain_is_internal() {
    let now = vec![rule("1", "Vers collègue", cond(), vec![Action::Forward(vec!["a@mail.corp.example".to_string()])])];
    assert!(audit(&own_domains("a@corp.example", "", &[]), Some(&[]), &now).is_empty());
}

#[test]
fn external_forward_added_is_critical() {
    let now = vec![rule("1", "Transfert", cond(), vec![Action::Forward(vec!["x@evil.test".to_string()])])];
    let f = audit(&own(), Some(&[]), &now);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].severity, Severity::Critical);
    assert_eq!(f[0].change, Change::Added);
}

#[test]
fn an_unreadable_target_counts_as_external() {
    let now = vec![rule("1", "X", cond(), vec![Action::Redirect(vec!["not-an-address".to_string()])])];
    let f = audit(&own(), Some(&[]), &now);
    assert_eq!(f[0].severity, Severity::Critical);
    assert!(matches!(&f[0].reasons[0], Reason::ExternalForward { targets } if targets == &["not-an-address".to_string()]));
}

#[test]
fn internal_forward_is_ignored() {
    let now = vec![rule("1", "Vers collègue", cond(), vec![Action::Forward(vec!["a@sub.example.org".to_string()])])];
    assert!(audit(&own(), Some(&[]), &now).is_empty());
}

#[test]
fn first_run_flags_existing_dangerous_rule() {
    let now = vec![rule("1", "Nettoyage", cond(), vec![Action::PermanentDelete])];
    let f = audit(&own(), None, &now);
    assert_eq!(f[0].change, Change::Existing);
    assert_eq!(f[0].severity, Severity::Critical);
}

#[test]
fn unchanged_rule_is_not_reported_twice() {
    let now = vec![rule("1", "Nettoyage", cond(), vec![Action::Delete])];
    assert!(audit(&own(), Some(&now), &now).is_empty());
}

#[test]
fn modified_target_is_reported() {
    let before = vec![rule("1", "Transfert", cond(), vec![Action::Forward(vec!["a@example.org".to_string()])])];
    let after = vec![rule("1", "Transfert", cond(), vec![Action::Forward(vec!["a@evil.test".to_string()])])];
    let f = audit(&own(), Some(&before), &after);
    assert_eq!(f[0].change, Change::Modified);
    assert_eq!(f[0].severity, Severity::Critical);
}

#[test]
fn a_reactivated_rule_is_modified_not_added() {
    let mut off = rule("1", "Nettoyage", cond(), vec![Action::Delete]);
    off.enabled = false;
    let on = rule("1", "Nettoyage", cond(), vec![Action::Delete]);
    let f = audit(&own(), Some(&[off]), &[on]);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].change, Change::Modified);
    assert_eq!(f[0].severity, Severity::Critical);
}

#[test]
fn removed_rule_is_silent() {
    let before = vec![rule("1", "X", cond(), vec![Action::Delete])];
    assert!(audit(&own(), Some(&before), &[]).is_empty());
}

#[test]
fn rss_folder_with_invoice_keyword_escalates() {
    let now = vec![rule(
        "1",
        "Rangement",
        vec![Condition::SubjectContains(vec!["Facture".to_string()])],
        vec![Action::MarkRead, Action::MoveTo("RSS Feeds".to_string())],
    )];
    let f = audit(&own(), Some(&[]), &now);
    assert_eq!(f[0].severity, Severity::Critical);
    assert!(f[0].reasons.contains(&Reason::SilentMove));
}

#[test]
fn suspicious_name_is_a_warning() {
    let now = vec![rule("1", ".", cond(), vec![Action::MarkRead])];
    let f = audit(&own(), Some(&[]), &now);
    assert_eq!(f[0].severity, Severity::Warning);
    assert!(f[0].reasons.contains(&Reason::SuspiciousName));
}

#[test]
fn disabled_rules_are_skipped() {
    let mut r = rule("1", "X", cond(), vec![Action::Delete]);
    r.enabled = false;
    assert!(audit(&own(), None, &[r]).is_empty());
}

#[test]
fn an_unknown_action_is_other_and_makes_the_watch_partial() {
    let now = vec![rule("1", "X", cond(), vec![Action::Other("MarkImportance".into())])];
    assert_eq!(coverage(&now), Coverage::Partial);
    // With no condition the rule matches every message: flagged, and the state says the
    // watch couldn't read everything.
    let with_cond = vec![rule("1", "Rangement", cond(), vec![Action::Other("MarkImportance".into())])];
    let f = audit(&own(), Some(&[]), &with_cond);
    assert!(f.is_empty(), "an unknown action on a tested rule isn't dangerous by itself: {f:?}");
    let no_cond = vec![rule("1", "Rangement", vec![], vec![Action::Other("MarkImportance".into())])];
    let f = audit(&own(), Some(&[]), &no_cond);
    assert!(f.iter().any(|x| x.reasons.contains(&Reason::MatchesEverything)));
}

#[test]
fn an_unsupported_rule_makes_the_watch_partial() {
    let mut r = rule("1", "X", cond(), vec![Action::Delete]);
    r.unsupported = true;
    assert_eq!(coverage(&[r]), Coverage::Partial);
}

#[test]
fn a_forward_is_flagged_even_when_quatrelle_cannot_run_the_rule() {
    // The audit has no `runnable`: a rule Quatrelle can't express still forwards mail.
    // A source whose parser can't say what it does reports Other (and a partial watch)...
    let foreign = crate::organize::ForeignRule {
        account: "a1".into(),
        id: "r1".into(),
        name: "Rangement".into(),
        enabled: true,
        runnable: false,
        rule: None,
        summary: Default::default(),
    };
    let r = from_foreign(&foreign);
    assert!(matches!(&r.actions[0], Action::Other(_)));
    assert!(r.unsupported);
    assert_eq!(coverage(std::slice::from_ref(&r)), Coverage::Partial);
    // ...while a raw parse (EWS) knows the targets and flags them critical:
    let raw = Rule {
        id: "r1".into(),
        name: "Rangement".into(),
        enabled: true,
        unsupported: false,
        conditions: vec![],
        actions: vec![Action::Forward(vec!["x@evil.test".into()])],
    };
    let f = audit(&own(), Some(&[]), &[raw]);
    assert_eq!(f[0].severity, Severity::Critical);
}

#[test]
fn from_foreign_maps_a_rule_quatrelle_knows_whole() {
    use crate::organize::{Condition as C, RuleAction as A};
    let foreign = crate::organize::ForeignRule {
        account: "a1".into(),
        id: "s1".into(),
        name: "script".into(),
        enabled: true,
        runnable: true,
        rule: Some(crate::organize::Rule {
            name: "script".into(),
            enabled: true,
            account: None,
            conditions: vec![C::Subject("facture".into())],
            match_all: true,
            actions: vec![A::MoveTo("Archive".into()), A::MarkRead, A::Delete],
            stop: false,
            server: true,
            remote_id: Some("s1".into()),
            priority: None,
            refused: None,
            ..Default::default()
        }),
        summary: Default::default(),
    };
    let r = from_foreign(&foreign);
    assert_eq!(r.conditions, vec![Condition::SubjectContains(vec!["facture".into()])]);
    assert_eq!(r.actions, vec![Action::MoveTo("Archive".into()), Action::MarkRead, Action::Delete]);
    assert!(!r.unsupported);
    assert_eq!(coverage(std::slice::from_ref(&r)), Coverage::Complete);
    let f = audit(&own(), None, &[r]);
    assert!(f[0].reasons.contains(&Reason::Deletes));
    assert!(
        matches!(&f[0].reasons.iter().find(|r| matches!(r, Reason::SensitiveKeywords { .. })), Some(Reason::SensitiveKeywords { keywords }) if keywords.contains(&"facture".to_string()))
    );
}

#[test]
fn finding_keys_are_stable_and_differ_when_the_rule_changes() {
    let now = vec![rule("1", "X", cond(), vec![Action::Delete])];
    let a = audit(&own(), Some(&[]), &now);
    let b = audit(&own(), Some(&[]), &now);
    assert_eq!(a[0].key(), b[0].key());
    let changed = vec![rule("1", "X", cond(), vec![Action::PermanentDelete])];
    let c = audit(&own(), Some(&now), &changed);
    assert_ne!(a[0].key(), c[0].key());
}

#[test]
fn the_documents_round_trip() {
    let doc = WatchDoc {
        schema_version: WATCH_SCHEMA,
        baseline: Some(vec![rule("1", "X", cond(), vec![Action::MarkRead])]),
        last_rules: vec![rule("2", "Y", vec![], vec![Action::Delete])],
        state: WatchState::Partial,
        last_error: None,
        last_audit: 1_800_000_000,
        interval_secs: DEFAULT_INTERVAL_SECS,
        trusted_domains: vec!["corp.example".into()],
        notified: vec!["k".into()],
        findings: audit(&own(), None, &[rule("2", "Y", vec![], vec![Action::Delete])]),
        ..Default::default()
    };
    let json = serde_json::to_string(&doc).unwrap();
    assert_eq!(serde_json::from_str::<WatchDoc>(&json).unwrap(), doc);
    let journal = Journal {
        schema_version: WATCH_SCHEMA,
        entries: vec![JournalEntry {
            at: 1_800_000_000,
            rule_id: "2".into(),
            rule_name: "Y".into(),
            change: Change::Existing,
            severity: Severity::Critical,
            reasons: vec![Reason::Deletes],
            coverage: Coverage::Complete,
            signal: None,
            signal_reason: None,
        }],
    };
    let json = serde_json::to_string(&journal).unwrap();
    assert_eq!(serde_json::from_str::<Journal>(&json).unwrap(), journal);
    // An empty file / an old document reads as a default one.
    assert_eq!(serde_json::from_str::<WatchDoc>("{}").unwrap(), WatchDoc::default());
}
