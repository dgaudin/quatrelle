// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A list comes back once the box opened from it is done with (upstream #492).

use super::*;
use crate::Action;

/// The name of the rules made here and asked about.
const RULE: &str = "Saved";

fn listed(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.act(Action::Dialog(Dialog::Rules));
    frame(&ctx, &mut a, vec![]);
    (a, dir, ctx)
}

/// What a button of the list or of the box does, then a few frames.
fn does(ctx: &egui::Context, a: &mut MailApp, act: Action) {
    a.act(act);
    for _ in 0..2 {
        frame(ctx, a, vec![]);
    }
}

fn esc(ctx: &egui::Context, a: &mut MailApp) {
    for e in [vec![key(Key::Escape, Modifiers::NONE)], vec![], vec![]] {
        frame(ctx, a, e);
    }
}

fn new_rule() -> Action {
    Action::Dialog(Dialog::rule_from("zoe@studio.example", None, false, None))
}

/// New rule… and Edit closed the Rules list with them: each rule took the menu again. The list is
/// back once the rule is saved, cancelled, or put away with Esc; refused, the rule's box stays.
#[test]
fn the_rules_are_back_once_a_rule_is_done_with() {
    let (mut a, dir, ctx) = listed("rules-back");
    let rule = json!({"rule": saved(vec![Condition::From("zoe@studio.example".into())])});
    for _ in 0..2 {
        does(&ctx, &mut a, new_rule());
        assert!(matches!(a.ui.dialog, Some(Dialog::EditRule(_))), "{:?}", a.ui.dialog);
        does(&ctx, &mut a, Action::Submit("rules.add", rule.clone()));
        assert!(matches!(a.ui.dialog, Some(Dialog::Rules)), "saved: {:?}", a.ui.dialog);
    }
    assert_eq!(a.session.rules.iter().filter(|r| r.name == RULE).count(), 2);
    does(&ctx, &mut a, new_rule());
    does(&ctx, &mut a, Action::Submit("rules.add", json!({"rule": 3})));
    assert!(matches!(&a.ui.dialog, Some(Dialog::EditRule(f)) if f.error.is_some()), "refused: {:?}", a.ui.dialog);
    esc(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::Rules)), "Esc: {:?}", a.ui.dialog);
    esc(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "and Esc there puts the list away: {:?}", a.ui.dialog);
    let _ = std::fs::remove_dir_all(dir);
}

/// The questions the list asks (a server's rule deleted, Outlook's copy replaced) bring it back on
/// Esc as on their Cancel.
#[test]
fn the_rules_are_back_after_esc_on_their_questions() {
    let (mut a, dir, ctx) = listed("rules-back-question");
    does(
        &ctx,
        &mut a,
        Action::Dialog(Dialog::ConfirmDeleteServerRule {
            account: "sample".into(),
            id: "r1".into(),
            name: RULE.into(),
            back: true,
            replace_copy: false,
        }),
    );
    assert!(matches!(a.ui.dialog, Some(Dialog::ConfirmDeleteServerRule { .. })));
    esc(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::Rules)), "{:?}", a.ui.dialog);
    let then = crate::dialogs::RuleChange::Run("rules.server.enabled", json!({}));
    does(
        &ctx,
        &mut a,
        Action::Dialog(Dialog::ReplaceOutlookRules { account: "sample".into(), email: "riley@studio.example".into(), then: Some(then), back: true }),
    );
    assert!(matches!(a.ui.dialog, Some(Dialog::ReplaceOutlookRules { .. })));
    esc(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::Rules)), "{:?}", a.ui.dialog);
    let _ = std::fs::remove_dir_all(dir);
}

/// Opened from elsewhere (a message's menu), a rule brings no list; and another box in its place
/// is the end of the list.
#[test]
fn a_box_from_elsewhere_brings_no_list() {
    let (mut a, dir, ctx) = listed("rules-not-back");
    does(&ctx, &mut a, new_rule());
    does(&ctx, &mut a, Action::Dialog(Dialog::EmptySubject));
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "{:?}", a.ui.dialog);
    does(&ctx, &mut a, new_rule());
    esc(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "{:?}", a.ui.dialog);
    let _ = std::fs::remove_dir_all(dir);
}

/// Folder Size…, opened from a folder's Properties, goes back to them.
#[test]
fn a_folders_properties_are_back_after_its_size() {
    let (mut a, dir) = app("properties-back");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let inbox = a.session.folder("sample", "INBOX").cloned().expect("the Inbox");
    let props = Dialog::folder_properties(&a.session, &inbox);
    does(&ctx, &mut a, Action::Dialog(props));
    let size = Dialog::folder_size(&a.session, "sample");
    does(&ctx, &mut a, Action::Dialog(size));
    esc(&ctx, &mut a);
    assert!(matches!(a.ui.dialog, Some(Dialog::FolderProperties { .. })), "{:?}", a.ui.dialog);
    let _ = std::fs::remove_dir_all(dir);
}
