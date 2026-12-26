// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Rules the server keeps: a Sieve script's, shown as managed there, and a foreign rule's hover
//! said in the interface's language.

use super::*;

/// A rule in an IMAP account's Sieve script is shown as managed on the server: no switch, no
/// Delete or Edit for it, and the dialog says where it is changed — while a rule the server
/// runs but Quatrelle made itself keeps its switch.
#[test]
fn a_sieve_rule_is_shown_as_managed_on_the_server() {
    let (mut a, dir) = app("sieve-rules");
    let ctx = egui::Context::default();
    let rule = Rule {
        name: "filters #0".into(),
        enabled: true,
        account: Some("sample".into()),
        conditions: vec![Condition::Subject("invoice".into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: Some("sieve:filters#0".into()),
        priority: None,
        refused: None,
        ..Default::default()
    };
    a.session.foreign_rules.push(quatrelle_engine::model::organize::ForeignRule {
        account: "sample".into(),
        id: "sieve:filters#0".into(),
        name: "filters #0".into(),
        enabled: true,
        runnable: true,
        rule: Some(rule),
        summary: RuleSummary::default(),
    });
    a.session.foreign_rules.push(quatrelle_engine::model::organize::ForeignRule {
        account: "sample".into(),
        id: "R3".into(),
        name: "Outlook rule".into(),
        enabled: true,
        runnable: true,
        rule: Some(Rule { remote_id: Some("R3".into()), ..a.session.foreign_rules[0].rule.clone().unwrap() }),
        summary: RuleSummary {
            when: RulePart::Field { field: HeaderField::Subject, values: vec!["x".into()], list: false },
            then: vec![RulePart::MarkRead],
            stop: false,
        },
    });
    open(&ctx, &mut a, Dialog::Rules);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let texts: Vec<String> = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "Managed on the server"), "the Sieve rule says so: {texts:?}");
    // Only the Sieve rules are managed on the server, so the dialog keeps its own sentence.
    assert!(texts.iter().any(|t| t.starts_with("These rules run on the server")), "{texts:?}");
    // The non-Sieve rule still has its switch drawn (a small square widget, not a label).
    assert!(texts.iter().any(|t| t == "Outlook rule"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "filters #0"), "{texts:?}");
    // Only Sieve rules: the dialog says they are changed where they were made.
    a.session.foreign_rules.truncate(1);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let texts: Vec<String> = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "These rules are managed on the server; change them where they were made."), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A foreign rule Quatrelle can't run shows its hover in the interface's language, from the
/// parts the parser kept (issue: a French window got the script's English words): subject "x"
/// with discard reads in French as « l’objet » and « supprimer ».
#[test]
fn a_foreign_rules_hover_is_in_the_interfaces_language() {
    let (mut a, dir) = app("foreign-rule-hover-fr");
    let ctx = egui::Context::default();
    a.ui.language = "fr".into();
    frame(&ctx, &mut a, vec![]);
    a.session.foreign_rules.push(quatrelle_engine::model::organize::ForeignRule {
        account: "sample".into(),
        id: "sieve:filters#0".into(),
        name: "filters #0".into(),
        enabled: true,
        runnable: false,
        rule: None,
        summary: RuleSummary {
            when: RulePart::Field { field: HeaderField::Subject, values: vec!["x".into()], list: false },
            then: vec![RulePart::Delete],
            stop: false,
        },
    });
    a.ui.dialog = Some(Dialog::Rules);
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let at = settled_text_at(&ctx, &mut a, "filters #0", size).expect("the rule's name");
    frame_shapes(&ctx, &mut a, vec![Event::PointerMoved(at)], size);
    let texts = |a: &mut MailApp| -> Vec<String> {
        frame_shapes(&ctx, a, vec![], size)
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                _ => None,
            })
            .collect()
    };
    let hovered = (0..60).any(|_| {
        let ts = texts(&mut a);
        ts.iter().any(|t| t.contains("objet") && t.contains("supprimer"))
    });
    crate::i18n::set_current(crate::i18n::Lang::EN);
    assert!(hovered, "the hover says it in French");
    let _ = std::fs::remove_dir_all(dir);
}

type Handed = std::rc::Rc<std::cell::RefCell<Vec<quatrelle_engine::model::Job>>>;

/// The jobs the app hands to the network, kept.
struct Recorder(Handed);

impl crate::Backend for Recorder {
    fn submit(&mut self, job: quatrelle_engine::model::Job) {
        self.0.borrow_mut().push(job);
    }

    fn poll(&mut self) -> Vec<MailEvent> {
        Vec::new()
    }
}

/// Issue #214: while Outlook keeps its own copy of an Exchange mailbox's rules (their list said
/// so), a rule made elsewhere is changed after one question, the copy replaced first; nothing is
/// sent before the answer, and without the copy the change goes at once. A delete asks once,
/// saying both. The rules Outlook keeps to itself are said not to be listed.
#[test]
fn a_rule_made_in_outlook_is_changed_after_one_question() {
    use crate::dialogs::{RuleChange, server_rule_change};
    use quatrelle_engine::model::Job;
    let (mut a, dir) = app("outlook-rules-copy");
    let handed = Handed::default();
    a.backend = Box::new(Recorder(handed.clone()));
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.foreign_rules.push(quatrelle_engine::model::organize::ForeignRule {
        account: id.clone(),
        id: "R3".into(),
        name: "From Ben".into(),
        enabled: true,
        runnable: false,
        rule: None,
        summary: RuleSummary::default(),
    });
    let off = || RuleChange::Run("rules.server.enabled", json!({"account": id, "id": "R3", "enabled": false}));
    assert!(matches!(server_rule_change(&a.session, &id, off(), true), crate::Action::Run("rules.server.enabled", _)), "no copy: at once");
    a.session.apply(MailEvent::OutlookRulesCopy { account: id.clone(), kept: true });
    open(&ctx, &mut a, Dialog::Rules);
    let note = "Outlook keeps the rules turned off there, or run only on its computer, in its own copy of the rules: they aren't listed here.";
    assert!(settled_text_at(&ctx, &mut a, note, SIZE).is_some(), "the rules not listed are said");

    // Turned off: asked first, nothing sent; Replace sends the copy's replacement, then the change.
    let crate::Action::Dialog(asked) = server_rule_change(&a.session, &id, off(), true) else { panic!("asked first") };
    assert!(matches!(&asked, Dialog::ReplaceOutlookRules { then: Some(RuleChange::Run(..)), back: true, .. }));
    open(&ctx, &mut a, asked);
    handed.borrow_mut().clear();
    assert!(settled_text_at(&ctx, &mut a, "Exchange makes this change only once Outlook's own copy of the rules is replaced.", SIZE).is_some());
    let replace = settled_text_at(&ctx, &mut a, "Replace", SIZE).expect("its Replace");
    let rules_jobs = |h: &Handed| {
        h.borrow()
            .iter()
            .filter(|j| matches!(j, Job::ReplaceOutlookRules { .. } | Job::SetServerRuleEnabled { .. } | Job::DeleteServerRule { .. }))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert!(rules_jobs(&handed).is_empty(), "nothing sent before the answer");
    click_at(&ctx, &mut a, replace, 1, SIZE);
    let jobs = rules_jobs(&handed);
    assert!(
        matches!(jobs.as_slice(), [Job::ReplaceOutlookRules { .. }, Job::SetServerRuleEnabled { enabled: false, .. }]),
        "the copy first, then the change: {jobs:?}"
    );
    assert!(matches!(a.ui.dialog, Some(Dialog::Rules)), "the Rules dialog back");
    assert!(matches!(server_rule_change(&a.session, &id, off(), true), crate::Action::Run(..)), "not asked again");

    // Deleted: one question, saying the copy goes too.
    a.session.apply(MailEvent::OutlookRulesCopy { account: id.clone(), kept: true });
    let replace_copy = a.session.outlook_rules_copy_kept(&id);
    open(&ctx, &mut a, Dialog::ConfirmDeleteServerRule { account: id.clone(), id: "R3".into(), name: "From Ben".into(), back: true, replace_copy });
    let also = "Outlook's own copy of this mailbox's rules is replaced first: the rules Outlook keeps turned off, or runs only while it's open on a computer, will be lost with it.";
    assert!(settled_text_at(&ctx, &mut a, also, SIZE).is_some(), "said in the one question");
    let delete = settled_text_at(&ctx, &mut a, "Delete", SIZE).expect("its Delete");
    handed.borrow_mut().clear();
    click_at(&ctx, &mut a, delete, 1, SIZE);
    let jobs = rules_jobs(&handed);
    assert!(matches!(jobs.as_slice(), [Job::ReplaceOutlookRules { .. }, Job::DeleteServerRule { .. }]), "the copy first: {jobs:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The texts drawn in one frame once the window settles.
fn drawn_texts(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<String> {
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], size);
    }
    frame_shapes(ctx, a, vec![], size)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// Issue #243, as met on Mailcow: SOGo's filters run in place of Quatrelle's. Rules and File ›
/// Info say so, with a button that runs Quatrelle's again (asked of the server, nothing on its
/// own); Info lists the rules by name, the server's beside Quatrelle's; SOGo's automatic reply
/// is shown as SOGo's, not as off, and isn't changed from here.
#[test]
fn rules_another_programs_filters_stopped_are_said_and_run_again() {
    use quatrelle_engine::model::Job;
    let (mut a, dir) = app("rules-not-running");
    let ctx = egui::Context::default();
    let handed = Handed::default();
    a.backend = Box::new(Recorder(handed.clone()));
    let id =
        a.session.run("account.add", &json!({"email": "ann@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let rule = Rule {
        name: "Archive invoices".into(),
        enabled: true,
        account: Some(id.clone()),
        conditions: vec![Condition::Subject("invoice".into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        stop: false,
        server: true,
        remote_id: Some("sieve:Archive invoices".into()),
        priority: None,
        refused: None,
        ..Default::default()
    };
    // As it's kept once the server has it: no command gives it that id.
    a.session.rules = vec![rule];
    a.session.foreign_rules.push(quatrelle_engine::model::organize::ForeignRule {
        account: id.clone(),
        id: "sieve:sogo#0".into(),
        name: "Trips".into(),
        enabled: false,
        runnable: false,
        rule: None,
        summary: RuleSummary::default(),
    });
    a.session.apply(MailEvent::RulesNotRunning { account: id.clone(), not_running: true });
    // Rules: said, and run again when asked (never on its own).
    open(&ctx, &mut a, Dialog::Rules);
    let at = settled_text_at(&ctx, &mut a, "Run my rules again", SIZE).expect("Run my rules again is drawn");
    let resumed = |h: &Handed| h.borrow().iter().filter(|j| matches!(j, Job::SetServerRules { account, .. } if *account == id)).count();
    handed.borrow_mut().clear();
    frames(&ctx, &mut a, 3);
    assert_eq!(resumed(&handed), 0, "nothing sent before asked");
    click_at(&ctx, &mut a, at, 1, SIZE);
    assert_eq!(resumed(&handed), 1, "asked of the server once");

    // File › Info: the rules by name, the server's, the warning, and SOGo's reply as SOGo's.
    a.ui.dialog = None;
    let sogo = quatrelle_engine::model::job::Vacation {
        enabled: true,
        subject: "Away".into(),
        text: "Back on Monday.".into(),
        sent_by: Some("sogo".into()),
        instead: Some("sogo".into()),
        ..Default::default()
    };
    for (section, wants) in [
        ("replies", &["On, sent by your other filters on the server (“sogo”)"][..]),
        ("rules", &["Archive invoices", "On the server: ann@studio.example", "Trips", "Off", "Run my rules again"][..]),
    ] {
        crate::tests::open_at(&mut a, crate::backstage::Page::Info, section);
        if let Some(b) = a.ui.backstage.as_mut() {
            b.account = Some(id.clone());
        }
        // Info asks the server once open: its answer, SOGo's reply.
        frame_sized(&ctx, &mut a, vec![], SIZE);
        a.session.apply(MailEvent::Vacation { account: id.clone(), vacation: Some(sogo.clone()), error: None });
        let texts = drawn_texts(&ctx, &mut a, egui::vec2(1280.0, 2400.0));
        for want in wants {
            assert!(texts.iter().any(|t| t == want), "{section}: {want}: {texts:?}");
        }
    }
    // Run again: nothing to say any more.
    a.session.apply(MailEvent::RulesNotRunning { account: id.clone(), not_running: false });
    let texts = drawn_texts(&ctx, &mut a, egui::vec2(1280.0, 2400.0));
    assert!(!texts.iter().any(|t| t == "Run my rules again"), "{texts:?}");

    // The replies' dialog: said whose they are, and not saved from here.
    a.ui.backstage = None;
    let clock = a.session.clock;
    open(&ctx, &mut a, Dialog::vacation(&id, &sogo, false, false, &clock));
    let texts = drawn_texts(&ctx, &mut a, SIZE);
    assert!(texts.iter().any(|t| t.starts_with("Quatrelle's automatic replies and rules on the server aren't running")), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("These are the replies your other filters on the server (“sogo”) send")), "{texts:?}");
    let save = settled_text_at(&ctx, &mut a, "Save", SIZE).expect("Save is drawn");
    handed.borrow_mut().clear();
    click_at(&ctx, &mut a, save, 1, SIZE);
    assert!(!handed.borrow().iter().any(|j| matches!(j, Job::SetVacation { .. })), "SOGo's replies aren't saved from here");
    assert!(matches!(a.ui.dialog, Some(Dialog::Vacation(_))), "still open");
    let _ = std::fs::remove_dir_all(dir);
}

/// A rule its server doesn't have yet as it reads here says so on its row; one that is there doesn't.
#[test]
fn a_rule_not_on_its_server_yet_says_so() {
    let (mut a, dir) = app("rule-waits");
    let ctx = egui::Context::default();
    let rule = |id: Option<&str>| Rule {
        name: "Invoices".into(),
        enabled: true,
        account: Some("sample".into()),
        conditions: vec![Condition::Subject("invoice".into())],
        match_all: true,
        actions: vec![RuleAction::MarkRead],
        server: true,
        remote_id: id.map(str::to_string),
        ..Default::default()
    };
    let mut said = |rule: Rule| {
        a.session.rules = vec![rule];
        open(&ctx, &mut a, Dialog::Rules);
        let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        shapes.iter().any(|s| matches!(s, egui::Shape::Text(t) if t.galley.text() == "Not sent to the server yet"))
    };
    assert!(said(rule(None)));
    assert!(!said(rule(Some("R1"))));
    assert!(!said(Rule { server: false, ..rule(None) }), "one this computer runs");
    let _ = std::fs::remove_dir_all(dir);
}
