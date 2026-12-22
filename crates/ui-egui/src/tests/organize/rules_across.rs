// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The rule dialog keeps whose mail a rule is for apart from the account of the folder it moves
//! mail into (a move into another account's folder, as Outlook's rules can); the Quick Step
//! dialog keeps such a move as it is.

use crate::dialogs::{QuickStepForm, RuleAct, RuleDo, RuleForm};

use super::*;

/// The sample mailbox and a second account, `b2` (me@home.example), with an Inbox and Projects.
pub(super) fn with_second_account(name: &str) -> (MailApp, std::path::PathBuf) {
    let (mut a, dir) = app(name);
    let mut b = a.session.accounts[0].clone();
    b.config.id = "b2".into();
    b.config.name = "Home".into();
    b.config.email = "me@home.example".into();
    b.folders.retain(|f| f.path == "INBOX" || f.path == "Projects");
    b.folders.iter_mut().for_each(|f| f.account = "b2".into());
    if !b.folders.iter().any(|f| f.path == "Projects") {
        let mut projects = b.folders[0].clone();
        projects.path = "Projects".into();
        projects.role = quatrelle_engine::model::FolderRole::Other;
        b.folders.push(projects);
    }
    a.session.accounts.push(b);
    (a, dir)
}

/// A rule made from one account's message into another account's folder stays that account's
/// rule, naming the other account's folder; into a folder of its own account, it's written as
/// ever; and edited again, it's the same rule.
#[test]
fn a_rule_from_one_accounts_mail_into_anothers_folder_stays_its() {
    let (a, dir) = with_second_account("rule-across-form");
    let mut f = rule_form(Dialog::rule_from("zoe@studio.example", Some("sample"), false, None));
    f.name = "Zoe".into();
    f.actions = vec![RuleAct { action: RuleDo::MoveTo, target: "Projects".into(), account: Some("b2".into()) }];
    let rule = f.to_rule().unwrap();
    assert_eq!(rule.account.as_deref(), Some("sample"), "for the mail it was made from");
    assert_eq!(rule.actions, vec![RuleAction::MoveToAccount { account: "b2".into(), folder: "Projects".into() }]);
    let again = RuleForm::from_rule(0, &rule);
    assert_eq!((again.account.as_deref(), again.actions[0].account.as_deref()), (Some("sample"), Some("b2")));
    assert_eq!(again.to_rule().unwrap(), rule, "edited again, the same rule");
    let said = crate::dialogs::describe(&a.session, &rule);
    assert!(said.contains("Projects (me@home.example)"), "{said}");
    // Into its own account's folder: the move as it was always written.
    f.actions[0] = RuleAct { action: RuleDo::MoveTo, target: "Archive".into(), account: Some("sample".into()) };
    assert_eq!(f.to_rule().unwrap().actions, vec![RuleAction::MoveTo("Archive".into())]);
    // Made every account's mail, into b2's folder: it names b2's folder.
    f.account = None;
    f.actions[0] = RuleAct { action: RuleDo::MoveTo, target: "Projects".into(), account: Some("b2".into()) };
    let every = f.to_rule().unwrap();
    assert_eq!((every.account, every.actions[0].clone()), (None, RuleAction::MoveToAccount { account: "b2".into(), folder: "Projects".into() }));
    // A rule the dialog made the folder's account's can be made the other's again.
    let mut made = rule_form(Dialog::rule_from("zoe@studio.example", Some("b2"), false, None));
    made.name = "Zoe".into();
    made.actions = vec![RuleAct { action: RuleDo::MoveTo, target: "Projects".into(), account: Some("b2".into()) }];
    assert_eq!(made.to_rule().unwrap().actions, vec![RuleAction::MoveTo("Projects".into())]);
    made.account = Some("sample".into());
    assert_eq!(made.to_rule().unwrap().actions, vec![RuleAction::MoveToAccount { account: "b2".into(), folder: "Projects".into() }]);
    let _ = std::fs::remove_dir_all(dir);
}

/// Found in review: a rule into a folder of an account its mail can't go to yet (between two
/// accounts other than IMAP and Archives) was saved, and then marked the mail and left it where
/// it was. Such folders aren't offered; a rule that names one all the same (whose mail it's for
/// changed after the folder was picked) isn't saved, and the dialog says why.
#[test]
fn a_rule_into_an_account_its_mail_cant_go_to_isnt_saved() {
    let (a, dir) = with_second_account("rule-across-refused-form");
    assert!(!a.session.rule_can_move("sample", "b2") && a.session.rule_can_move("sample", "sample"));
    let mut f = rule_form(Dialog::rule_from("zoe@studio.example", Some("sample"), false, None));
    f.name = "Zoe".into();
    f.actions = vec![RuleAct { action: RuleDo::MoveTo, target: "Projects".into(), account: Some("b2".into()) }];
    let r = f.save_actions(&a.session);
    assert!(matches!(&r, Err(e) if e.contains("can't go into")), "saved");
    // Into its own account's folder, it's saved as ever.
    f.actions[0] = RuleAct { action: RuleDo::MoveTo, target: "Archive".into(), account: Some("sample".into()) };
    assert!(f.save_actions(&a.session).is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

/// With two accounts the rule dialog says whose mail a rule is for, and the Rules dialog lists a
/// move into another account's folder, even one a damaged file names at length.
#[test]
fn the_rule_dialogs_draw_a_move_into_another_account() {
    let (mut a, dir) = with_second_account("rule-across-draw");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let rule = Rule {
        name: "Zoe".into(),
        enabled: true,
        account: Some("sample".into()),
        conditions: vec![Condition::From("zoe@studio.example".into())],
        match_all: true,
        actions: vec![RuleAction::MoveToAccount { account: "b2".into(), folder: "Projects".into() }],
        stop: false,
        server: false,
        remote_id: None,
        priority: None,
        refused: None,
    };
    let long = Rule { actions: vec![RuleAction::MoveToAccount { account: "z".repeat(5000), folder: "y".repeat(5000) }], ..rule.clone() };
    assert!(crate::dialogs::describe(&a.session, &long).chars().count() < 400, "cut to a line");
    a.session.rules = vec![rule.clone(), long];
    a.ui.dialog = Some(Dialog::Rules);
    frames(&ctx, &mut a, 3);
    a.ui.dialog = Some(Dialog::EditRule(Box::new(RuleForm::from_rule(0, &rule))));
    frames(&ctx, &mut a, 3);
    assert!(matches!(&a.ui.dialog, Some(Dialog::EditRule(f)) if f.account.as_deref() == Some("sample")), "still open, still sample's");
    let _ = std::fs::remove_dir_all(dir);
}

/// A Quick Step into another account's folder (made by a command) is kept as it is when edited.
#[test]
fn a_quick_step_into_another_accounts_folder_is_kept_when_edited() {
    let (mut a, dir) = with_second_account("quick-step-across-form");
    let into = serde_json::json!([{"do": "markRead"}, {"do": "moveToAccount", "value": {"account": "b2", "folder": "Projects"}}]);
    a.session.run("quickStep.create", &serde_json::json!({"name": "Home", "actions": into})).unwrap();
    let q = a.session.prefs.quick_steps.iter().find(|q| q.name == "Home").cloned().unwrap();
    let f = QuickStepForm::edit(&a.session, &q);
    assert_eq!(serde_json::Value::Array(f.actions()), into);
    let _ = std::fs::remove_dir_all(dir);
}
