// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the folders a rule or a Quick Step moves to, named as the folder pane names them.

use super::*;
use crate::dialogs::QuickStepForm;
use crate::i18n::Lang;

/// The texts drawn with the dialog open, in the order they're drawn (the dialog over the window,
/// a list dropped down over the dialog).
fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let mut shapes = Vec::new();
    for _ in 0..4 {
        shapes = frame_shapes(ctx, a, vec![], egui::vec2(1280.0, 800.0));
    }
    shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect()
}

/// Those drawn after the last `text`.
fn after<'a>(texts: &'a [String], text: &str) -> &'a [String] {
    let at = texts.iter().rposition(|t| t == text).unwrap_or_else(|| panic!("{text} not drawn: {texts:?}"));
    &texts[at + 1..]
}

fn speak(a: &mut MailApp, code: &str) {
    a.ui.language = code.into();
    crate::i18n::set_current(Lang::all().find(|l| l.code() == code).expect("a language of the interface"));
}

/// The Archive folder a rule or a Quick Step moves to is named as the folder pane names it, in
/// every language: it took the Archive command's word, a verb in most of them (German's
/// "Archivieren" for "Archiv").
#[test]
fn the_archive_moved_to_is_the_folder_not_the_command() {
    use quatrelle_engine::model::FolderRole;
    let (mut a, dir) = app("step-archive");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let mut apart = 0;
    let codes: Vec<&str> = Lang::all().map(|l| l.code()).collect();
    for code in codes {
        speak(&mut a, code);
        for role in [FolderRole::Archive, FolderRole::Trash, FolderRole::Junk] {
            let pane = a.session.accounts[0].folders.iter().find(|f| f.role == role).map(crate::i18n::folder).expect("the sample's");
            let rule = Rule { actions: vec![RuleAction::MoveToRole(role)], ..saved(vec![Condition::HasAttachment]) };
            let said = crate::dialogs::describe(&a.session, &rule);
            assert!(said.contains(&tf!("move to {folder}", folder = pane)), "{code}: {said:?} for {pane:?}");
        }
        apart += usize::from(crate::i18n::tc("folder", "Archive") != crate::i18n::t("Archive"));
    }
    assert!(apart >= 5, "{apart} languages tell the folder from the command");
    // As the dialog draws it: a new step moves to the Archive.
    speak(&mut a, "de");
    a.ui.dialog = Some(Dialog::QuickStep(Box::new(QuickStepForm::new(&a.session))));
    let drawn = texts(&ctx, &mut a);
    crate::i18n::set_current(Lang::EN);
    assert_eq!(after(&drawn, "Dann verschieben nach").first().map(String::as_str), Some("Archiv"));
    let _ = std::fs::remove_dir_all(dir);
}
