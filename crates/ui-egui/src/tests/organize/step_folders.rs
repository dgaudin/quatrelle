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

/// **Then move to** names the user's own folders as people read them, as the rule dialog and the
/// folder pane do, in the order of those names: it listed them by their paths on the server, as
/// IMAP spells them (`&AMk-tudes`, `INBOX`, `Projects/Short film`).
#[test]
fn a_quick_steps_folders_are_named_as_people_read_them() {
    use crate::dialogs::StepMove;
    let (mut a, dir) = app("step-folders");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let own = a.session.accounts[0].folders.iter().find(|f| f.path == "Projects").cloned().expect("the sample's");
    for path in ["&AMk-tudes", "Zone/R&AOk-union", "archives 2025"] {
        a.session.accounts[0].folders.push(quatrelle_engine::model::Folder { path: path.into(), ..own.clone() });
    }
    speak(&mut a, "fr");
    let mut form = QuickStepForm::new(&a.session);
    form.move_to = StepMove::Folder("&AMk-tudes".into());
    a.ui.dialog = Some(Dialog::QuickStep(Box::new(form)));
    let chosen = texts(&ctx, &mut a);
    assert_eq!(after(&chosen, "Puis déplacer vers").first().map(String::as_str), Some("Études"), "the one it moves to, by its name");
    // The list, dropped down.
    let shapes = frame_shapes(&ctx, &mut a, vec![], egui::vec2(1280.0, 800.0));
    let at = text_at(&shapes, "Études").expect("the list's box");
    click_at(&ctx, &mut a, at, 1, egui::vec2(1280.0, 800.0));
    let list = texts(&ctx, &mut a);
    let stay = crate::i18n::t("Don't move").to_string();
    crate::i18n::set_current(Lang::EN);
    // In the order of the names, accents and capitals set aside.
    let own = ["archives 2025", "Boîte de réception", "Études", "Projects", "Projects › Short film"];
    let offered: Vec<&str> = after(&list, &stay).iter().map(String::as_str).skip(3).take(own.len()).collect();
    assert!(!offered.is_empty() && own.starts_with(&offered), "{offered:?}");
    let Some(Dialog::QuickStep(f)) = &a.ui.dialog else { panic!("the dialog") };
    assert_eq!(f.folders, ["archives 2025", "INBOX", "&AMk-tudes", "Projects", "Projects/Short film", "Zone/R&AOk-union"], "kept by their paths");
    // What it does is as it was: the folder by its path.
    assert_eq!(f.actions().last(), Some(&json!({"do": "moveTo", "value": "&AMk-tudes"})));
    let _ = std::fs::remove_dir_all(dir);
}
