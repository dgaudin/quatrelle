// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
use super::*;
use crate::organize::Category;
use crate::{EmailAddress, MessageKey, MessageKind, Summary};

fn m(from: &str, subject: &str, bulk: bool) -> Summary {
    Summary {
        key: MessageKey { account: "a1".into(), ..Default::default() },
        from: EmailAddress::new("", from),
        to: vec![EmailAddress::new("Me", "me@x.example")],
        subject: subject.into(),
        bulk,
        ..Default::default()
    }
}

#[test]
fn a_rule_can_look_at_a_list_of_people_or_subjects() {
    let r = Rule {
        name: "Alerts".into(),
        enabled: true,
        account: None,
        conditions: vec![Condition::FromAny(vec!["nagios@".into(), "zabbix@".into()])],
        match_all: true,
        actions: vec![RuleAction::MoveTo("Alerts".into())],
        stop: false,
        server: false,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    assert!(r.matches(&m("nagios@asp.example", "disk", false)), "the first of them");
    assert!(r.matches(&m("ZABBIX@asp.example", "disk", false)), "the other, case aside");
    assert!(!r.matches(&m("someone@asp.example", "disk", false)));
    let subjects = Condition::SubjectAny(vec!["disk full".into(), "raid".into()]);
    assert!(subjects.matches(&m("x@y", "RAID degraded", false)));
    assert!(!subjects.matches(&m("x@y", "hello", false)));
    let to = Condition::ToAny(vec!["team@x.example".into()]);
    assert!(!to.matches(&m("x@y", "hello", false)), "the message goes to me@x.example, not to that list");
}

/// Issue #288: a rule can be for one mailing list, by its `List-Id`'s id or name, in any
/// case; mail from no list isn't.
#[test]
fn a_rule_can_be_for_one_mailing_list() {
    let listed = Summary { list_id: "Debian developers <debian-devel.lists.debian.org>".into(), ..m("x@y", "", true) };
    assert!(Condition::ListId("debian-devel.lists".into()).matches(&listed));
    assert!(Condition::ListId("DEBIAN DEVELOPERS".into()).matches(&listed));
    assert!(!Condition::ListId("debian-user".into()).matches(&listed));
    assert!(!Condition::ListId("debian".into()).matches(&m("x@y", "", true)));
    assert!(!Condition::ListId(" ".into()).matches(&listed), "nothing to look for");
}

/// A move into another account's folder is written apart (`moveToAccount`, the account and
/// the folder); a rule written before, moving mail within its account, reads and writes as
/// it did. No server runs one (each files mail in its own mailbox), and what it names is
/// bounded.
#[test]
fn a_move_into_another_account_is_written_apart() {
    let before = r#"{"name":"Projects","enabled":true,"account":"a1","conditions":[{"if":"from","value":"dev@"}],"matchAll":true,"actions":[{"do":"moveTo","value":"Projects"}],"stop":false,"server":true}"#;
    let old: Rule = serde_json::from_str(before).unwrap_or_else(|e| panic!("a rule written before reads: {e}"));
    assert_eq!(old.actions, [RuleAction::MoveTo("Projects".into())]);
    let again = serde_json::to_value(&old).unwrap_or_default();
    assert_eq!(again, serde_json::from_str::<serde_json::Value>(before).unwrap_or_default(), "written back as it was");
    assert!(old.server_ready() && old.sieve_ready());
    let across = RuleAction::MoveToAccount { account: "a2".into(), folder: "Kept".into() };
    let json = serde_json::to_value(&across).unwrap_or_default();
    assert_eq!(json, serde_json::json!({"do": "moveToAccount", "value": {"account": "a2", "folder": "Kept"}}));
    assert_eq!(serde_json::from_value::<RuleAction>(json).ok(), Some(across.clone()));
    let r = Rule { actions: vec![RuleAction::MarkRead, across.clone()], ..old };
    assert_eq!(r.server_blockers_for(ServerKind::Exchange), ["moving mail into another account"]);
    assert_eq!(r.server_blockers_for(ServerKind::Sieve), ["moving mail into another account"]);
    // Bounded: what a damaged file says is too long to be a folder's or an account's.
    assert!(across.within_bounds());
    assert!(RuleAction::MoveToAccount { account: String::new(), folder: String::new() }.within_bounds(), "names nothing: moves nothing");
    assert!(!RuleAction::MoveToAccount { account: "a2".into(), folder: "x".repeat(MAX_RULE_FOLDER + 1) }.within_bounds());
    assert!(!RuleAction::MoveToAccount { account: "a".repeat(MAX_RULE_ACCOUNT + 1), folder: "Kept".into() }.within_bounds());
    // Not an object, or no folder: not a rule's action.
    assert!(serde_json::from_str::<RuleAction>(r#"{"do":"moveToAccount","value":"Kept"}"#).is_err());
    assert!(serde_json::from_str::<RuleAction>(r#"{"do":"moveToAccount","value":{"account":"a2"}}"#).is_err());
}

#[test]
fn rules_match_and_stop() {
    let news = Rule {
        name: "News".into(),
        enabled: true,
        account: None,
        conditions: vec![Condition::Bulk, Condition::From("letters".into())],
        match_all: true,
        actions: vec![RuleAction::MoveTo("News".into()), RuleAction::MarkRead],
        stop: true,
        server: false,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    let flag =
        Rule { name: "Boss".into(), conditions: vec![Condition::From("boss@".into())], actions: vec![RuleAction::Flag], stop: false, ..news.clone() };
    let rules = vec![news.clone(), flag.clone()];
    assert_eq!(actions_for(&rules, &m("letters@shop.example", "Sale", true)), vec![RuleAction::MoveTo("News".into()), RuleAction::MarkRead]);
    assert!(actions_for(&rules, &m("letters@shop.example", "Hi", false)).is_empty(), "all conditions must hold");
    assert_eq!(actions_for(&rules, &m("BOSS@x.example", "Now", false)), vec![RuleAction::Flag]);
    let any = Rule { match_all: false, ..news.clone() };
    assert!(any.matches(&m("x@y.example", "Hi", true)));
    assert!(!Rule { enabled: false, ..news.clone() }.matches(&m("letters@x", "", true)));
    assert!(!Rule { account: Some("a2".into()), ..news }.matches(&m("letters@x", "", true)));
    assert!(Condition::To("me@".into()).matches(&m("a@b", "", false)));
    assert!(!Condition::Subject("  ".into()).matches(&m("a@b", "anything", false)), "an empty test matches nothing");
    // Rules round-trip through JSON (rules.json, the CLI).
    let json = serde_json::to_string(&rules).unwrap();
    assert!(json.contains("\"if\":\"bulk\""), "{json}");
    assert_eq!(serde_json::from_str::<Vec<Rule>>(&json).unwrap(), rules);
}

/// Exchange's inbox rules combine their conditions with AND and know no "any text", no
/// newsletters, no flag and no pin: a rule says what keeps it from running there.
#[test]
fn a_rule_knows_what_exchange_can_run() {
    let base = Rule {
        name: "R".into(),
        enabled: true,
        account: Some("a1".into()),
        conditions: vec![Condition::Subject("invoice".into())],
        match_all: true,
        actions: vec![RuleAction::MoveTo("Invoices".into())],
        stop: false,
        server: false,
        remote_id: None,
        priority: None,
        refused: None,
        ..Default::default()
    };
    assert!(base.server_ready(), "a subject test and a move: Exchange does that");
    for (change, why) in [
        (Rule { conditions: vec![Condition::AnyText("x".into())], ..base.clone() }, "looking in the subject"),
        (Rule { conditions: vec![Condition::Bulk], ..base.clone() }, "newsletters"),
        (Rule { match_all: false, ..base.clone() }, "any one of its conditions"),
        (Rule { actions: vec![RuleAction::Flag], ..base.clone() }, "flagging"),
        (Rule { actions: vec![RuleAction::Pin], ..base.clone() }, "pinning"),
    ] {
        let blockers = change.server_blockers();
        assert!(blockers.iter().any(|b| b.contains(why)), "{why}: {blockers:?}");
        assert!(!change.server_ready());
    }
    assert!(Rule { actions: vec![RuleAction::MoveToRole(FolderRole::Archive)], ..base.clone() }.server_ready());
    assert!(Rule { actions: vec![RuleAction::Categorize("Blue".into())], ..base }.server_ready());
}

/// Rules kept before the marker came in read as they were; one marked keeps its reason.
#[test]
fn a_rule_remembers_why_the_server_refused_it() {
    let mut r: Rule = serde_json::from_str(r#"{"name":"x","conditions":[],"actions":[]}"#).unwrap();
    assert_eq!((r.refused.as_deref(), r.enabled, r.match_all), (None, true, true));
    r.refused = Some("the server refused: no".into());
    let back: Rule = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
    assert_eq!(back.refused.as_deref(), Some("the server refused: no"));
    r.refused = None;
    assert!(!serde_json::to_string(&r).unwrap().contains("refused"), "left out when there's none");
}

fn rule(conditions: Vec<Condition>, exceptions: Vec<Condition>, actions: Vec<RuleAction>) -> Rule {
    Rule { name: "R".into(), conditions, exceptions, actions, ..Default::default() }
}

fn words(w: &str) -> Vec<String> {
    vec![w.to_string()]
}

/// What an earlier version makes of a rule: the fields it knew, the parts it knew. It must hold
/// for no mail there, never run without its exception.
#[test]
fn an_earlier_version_never_runs_a_rule_without_its_exception() {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Before {
        name: String,
        enabled: bool,
        conditions: Vec<serde_json::Value>,
        actions: Vec<serde_json::Value>,
    }
    for r in [
        rule(vec![Condition::From("a".into())], vec![Condition::Subject("keep".into())], vec![RuleAction::Delete]),
        rule(vec![Condition::Body(words("x"))], vec![], vec![RuleAction::Delete]),
        rule(vec![Condition::From("a".into())], vec![], vec![RuleAction::Forward(words("b@example.org"))]),
        Rule { sent: true, ..rule(vec![Condition::From("a".into())], vec![], vec![RuleAction::MarkRead]) },
    ] {
        let kept = stored_rules(std::slice::from_ref(&r))[0].clone();
        let before: Before = serde_json::from_value(kept.clone()).unwrap();
        assert_eq!(before.name, "R", "listed there by its name");
        assert!(!before.enabled && before.conditions.is_empty() && before.actions.is_empty(), "and does nothing: {kept}");
        assert_eq!(Rule::from_stored(kept), r, "read back whole here");
    }
    let old = rule(vec![Condition::From("a".into())], vec![], vec![RuleAction::Delete]);
    assert_eq!(stored_rules(std::slice::from_ref(&old))[0], serde_json::to_value(&old).unwrap(), "a rule of before is written as it was");
}

/// A rule a later version wrote does nothing here, and goes back as it was.
#[test]
fn a_rule_of_a_later_version_is_set_aside() {
    let kept = serde_json::json!([
        {"name": "Later", "enabled": false, "account": "a1", "conditions": [], "actions": [],
         "whole": {"name": "Later", "enabled": true, "account": "a1", "conditions": [{"if": "phaseOfTheMoon", "value": 3}], "actions": [{"do": "delete"}]}},
        {"name": "Now", "enabled": true, "account": null, "conditions": [{"if": "bulk"}], "matchAll": true, "actions": [{"do": "markRead"}], "stop": false, "server": false}
    ]);
    let rules = rules_from_stored(kept.clone()).unwrap();
    assert!(rules[0].aside.is_some() && !Rule { enabled: true, ..rules[0].clone() }.matches(&m("a@x", "", true)));
    assert!(rules[1].matches(&m("a@x", "", true)), "the others run");
    assert_eq!(stored_rules(&rules), kept, "nothing is lost");
    assert!(rules_from_stored(serde_json::json!({"no": "list"})).is_none());
}

/// Whether the text says it isn't known until it's read: neither the condition nor the exception
/// is then taken for met, nor for unmet.
#[test]
fn what_is_not_known_is_neither_true_nor_false() {
    let mail = m("a@example.org", "Report", false);
    let told = |r: &Rule, source: Option<&Source>| r.judge(&Seen { summary: &mail, source, ..Seen::of(&mail) });
    let unless = rule(vec![Condition::From("a@".into())], vec![Condition::Body(words("Keep"))], vec![RuleAction::DeleteForGood]);
    assert_eq!(told(&unless, None), None);
    let says = |t| Source::new(Some(t), &[], MessageKind::Plain);
    assert_eq!(told(&unless, Some(&says("please KEEP this"))), Some(false));
    assert_eq!(told(&unless, Some(&says("whatever"))), Some(true));
    assert_eq!(told(&unless, Some(&Source::new(None, &[], MessageKind::Plain))), None, "encrypted: still not known");
    let elsewhere = Rule { conditions: vec![Condition::From("b@".into())], ..unless.clone() };
    assert_eq!(told(&elsewhere, None), Some(false), "a no is enough");
    let either = Rule {
        match_all: false,
        conditions: vec![Condition::Body(words("x")), Condition::Subject("report".into())],
        exceptions: vec![],
        ..unless.clone()
    };
    assert_eq!(told(&either, None), Some(true), "a yes is enough when any one does");
    assert_eq!(told(&rule(vec![Condition::ToMe], vec![], vec![RuleAction::Flag]), None), None, "no address of one's own known");

    // The order of the rules counts: nothing is done before the first can be told, and when it
    // never can, one that stops keeps the later ones away.
    let later = rule(vec![Condition::From("a@".into())], vec![], vec![RuleAction::Flag]);
    let rules = [Rule { stop: true, ..unless.clone() }, later.clone()];
    let seen = Seen::of(&mail);
    assert_eq!(rules_for(&rules, &seen, false), None);
    assert_eq!(rules_for(&rules, &seen, true), Some(vec![]));
    assert_eq!(rules_for(&[unless, later.clone()], &seen, true), Some(vec![&later]));
}

#[test]
fn every_condition_says_yes_and_no() {
    let me = [String::from("Me@x.example")];
    let categories = [Category::new("Clients", 1)];
    let mut mail = m("a@example.org", "Report", false);
    mail.size = 10 * 1024;
    mail.received = 1_000;
    mail.importance = 1;
    mail.sensitivity = Sensitivity::Private;
    mail.kind = crate::MessageKind::MeetingRequest;
    mail.flags.keywords.push("clients".into());
    let source = Source::new(Some("The Text"), &[("X-Origin".into(), "Robot".into())], MessageKind::Plain);
    let header = |name: &str, v: &str| Condition::Header { name: name.into(), any: words(v) };
    let holds =
        |c: &Condition, mail: &Summary| c.judge(&Seen { summary: mail, source: Some(&source), me: &me, categories: &categories, guessed: false });
    let mut other = m("a@example.org", "Report", false);
    other.to = vec![EmailAddress::new("", "team@example.org")];
    other.cc = vec![EmailAddress::new("", "me@x.example")];
    for (c, yes, no) in [
        (Condition::Importance(1), true, false),
        (Condition::Sensitivity(Sensitivity::Private), true, false),
        (Condition::Category("clients".into()), true, false),
        (Condition::OnlyToMe, true, false),
        (Condition::ToMe, true, false),
        (Condition::CcMe, false, true),
        (Condition::ToOrCcMe, true, true),
        (Condition::NotToMe, false, true),
    ] {
        assert_eq!((holds(&c, &mail), holds(&c, &other)), (Some(yes), Some(no)), "{c:?}");
    }
    for (c, yes) in [
        (Condition::Body(vec!["zzz".into(), "the text".into()]), true),
        (Condition::Body(vec![" ".into()]), false),
        (Condition::SubjectOrBody(words("report")), true),
        (Condition::SubjectOrBody(words("text")), true),
        (header("x-origin:", "robot"), true),
        (header("X-Other", "robot"), false),
        (header("", "x-origin: ro"), true),
        (Condition::Size { min: Some(10), max: None }, true),
        (Condition::Size { min: None, max: Some(9) }, false),
        (Condition::Size { min: None, max: None }, false),
        (Condition::Received { after: Some(999), before: Some(1_000) }, true),
        (Condition::Received { after: Some(1_001), before: None }, false),
        (Condition::MeetingRequest, true),
    ] {
        assert_eq!(holds(&c, &mail), Some(yes), "{c:?}");
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(serde_json::from_value::<Condition>(json).unwrap(), c);
    }
    assert_eq!(holds(&Condition::Size { min: Some(1), max: None }, &other), None, "a size nobody said");
    assert!(rule(vec![], vec![Condition::ToMe], vec![RuleAction::Flag]).judge(&Seen { me: &me, ..Seen::of(&other) }).unwrap(), "every mail except…");
}

#[test]
fn each_server_says_what_it_cannot_run() {
    use ServerKind::*;
    let to = || words("b@example.org");
    let what = |c: Condition, k| rule(vec![], vec![c], vec![RuleAction::MarkRead]).server_ready_for(k);
    let does = |a: RuleAction, k| rule(vec![Condition::From("a".into())], vec![], vec![a]).server_ready_for(k);
    let named = |n: &str| Condition::Header { name: n.into(), any: words("x") };
    for (c, on) in [
        (Condition::Body(words("x")), [true, true, false]),
        (Condition::Received { after: Some(1), before: None }, [true, false, true]),
        (named(""), [true, true, false]),
        (named("X-Spam"), [false, false, true]),
        (Condition::Category("x".into()), [true, true, false]),
        (Condition::ToMe, [true, true, true]),
    ] {
        assert_eq!([Exchange, Graph, Sieve].map(|k| what(c.clone(), k)), on, "{c:?}");
    }
    for (a, on) in [
        (RuleAction::Forward(to()), [true, true, false]),
        (RuleAction::Redirect(to()), [true, true, true]),
        (RuleAction::Reply("T".into()), [false, false, false]),
        (RuleAction::Notify(String::new()), [false, false, false]),
        (RuleAction::DeleteForGood, [true, true, true]),
        (RuleAction::SetImportance(1), [true, true, false]),
    ] {
        assert_eq!([Exchange, Graph, Sieve].map(|k| does(a.clone(), k)), on, "{a:?}");
    }
    assert!(!Rule { sent: true, ..rule(vec![Condition::ToMe], vec![], vec![RuleAction::Flag]) }.server_ready_for(Sieve));
}

/// A damaged file, or a server, may say anything: a rule out of all proportion does nothing.
#[test]
fn a_rule_out_of_bounds_does_nothing() {
    let long = rule(vec![Condition::SubjectAny(vec!["Report".into(); MAX_RULE_VALUES + 1])], vec![], vec![RuleAction::Flag]);
    assert!(!long.matches(&m("a@x", "Report", false)));
    let many =
        rule(vec![Condition::Subject("Report".into())], vec![], vec![RuleAction::Forward(vec!["a@example.org".into(); MAX_RULE_RECIPIENTS + 1])]);
    assert!(!many.matches(&m("a@x", "Report", false)));
}

/// Exchange keeps one list for each test: two of the same would match either.
#[test]
fn a_test_twice_does_not_become_either_of_them_on_exchange() {
    let body = |w: &str| Condition::Body(words(w));
    assert!(!rule(vec![body("a"), body("b")], vec![], vec![RuleAction::MarkRead]).server_ready());
    assert!(
        rule(vec![Condition::Bulk], vec![body("a"), body("b")], vec![RuleAction::MarkRead]).server_blockers() == ["newsletters and automatic mail"],
        "any one is what an exception says"
    );
    let froms = || vec![Condition::From("a".into()), Condition::From("b".into())];
    assert!(rule(froms(), vec![], vec![RuleAction::MarkRead]).server_ready(), "as it always was");
    assert!(!rule(froms(), vec![], vec![RuleAction::Forward(words("c@example.org"))]).server_ready());
    assert!(!rule(froms(), vec![], vec![RuleAction::DeleteForGood]).server_ready());
}

/// A rule after one that stops the others, which an earlier version reads as doing nothing, is
/// kept from that version too: it would run there on the mail kept from it. What was agreed to
/// is in the rules' own file, and nowhere else.
#[test]
fn what_an_earlier_version_reads_is_never_wider() {
    let mark = |name: &str| Rule { name: name.into(), ..rule(vec![Condition::From("ann@".into())], vec![], vec![RuleAction::MarkRead]) };
    let stops = Rule { stop: true, exceptions: vec![Condition::Bulk], account: Some("a".into()), ..mark("Leave") };
    let other = Rule { account: Some("b".into()), ..mark("Other") };
    let rules = [mark("Before"), stops, mark("After"), other];
    assert_eq!(kept_whole(&rules), [false, true, true, false]);
    let kept = stored_rules(&rules);
    assert!(kept[2]["enabled"] == false && kept[3]["enabled"] == true);
    assert_eq!(rules_from_stored(kept).unwrap(), rules);
    let agreed = Rule { agreed: ["to:zoe@example.org".to_string()].into(), ..rule(vec![Condition::ToMe], vec![], vec![RuleAction::DeleteForGood]) };
    let doc = serde_json::to_value(KeptRules(vec![agreed.clone()])).unwrap();
    assert_eq!(serde_json::from_value::<KeptRules>(doc.clone()).unwrap().0, std::slice::from_ref(&agreed));
    assert!(rules_from_stored(doc).unwrap()[0].agreed.is_empty() && !stored_rules(&[agreed]).to_string().contains("zoe"));
}

/// A file can't say that a rule is set aside: only what this version can't read is.
#[test]
fn a_file_sets_nothing_aside() {
    let kept = serde_json::json!([{ "name": "x", "conditions": [], "actions": [], "aside": "{}" }]);
    assert_eq!(rules_from_stored(kept).unwrap()[0].aside, None);
}

#[test]
fn an_address_with_a_detail_is_the_same_persons() {
    for (own, a, same) in [
        ("me@example.com", "Me+shop@Example.com", true),
        ("me@example.com", " me@example.com ", true),
        ("me+a@example.com", "me@example.com", false),
        ("me@example.com", "me@example.org", false),
        ("me@example.com", "+me@example.com", false),
        ("", "", false),
    ] {
        assert_eq!(same_person(own, a), same, "{own} {a}");
    }
}
