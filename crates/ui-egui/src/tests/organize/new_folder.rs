// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! *New folder…* in the *Move to folder* and *Copy to folder* window: made in the account and
//! under the folder picked, then picked itself for the mail to go to.

use super::across::beside;
use super::*;

const PLACE: &str = "Inside Projects (me@home.example)";

fn open(a: &mut MailApp, ctx: &egui::Context, chosen: Option<(&str, &str)>, copy: bool) {
    a.act(crate::Action::Dialog(if copy { Dialog::copy_to() } else { Dialog::move_to() }));
    if let (Some(Dialog::MoveTo { chosen: c, .. }), Some((account, folder))) = (a.ui.dialog.as_mut(), chosen) {
        *c = Some((account.into(), folder.into()));
    }
    click(ctx, a, "New folder…");
}

fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("no {label} drawn"));
    click_at(ctx, a, at, 1, SIZE);
    frame_sized(ctx, a, vec![], SIZE);
}

fn type_name(ctx: &egui::Context, a: &mut MailApp, name: &str) {
    frame_sized(ctx, a, vec![], SIZE);
    frame_sized(ctx, a, vec![Event::Text(name.into())], SIZE);
}

fn enter(ctx: &egui::Context, a: &mut MailApp) {
    let key = |pressed| Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    frame_sized(ctx, a, vec![key(true)], SIZE);
    frame_sized(ctx, a, vec![key(false)], SIZE);
}

fn picked(a: &MailApp) -> Option<(String, String)> {
    match &a.ui.dialog {
        Some(Dialog::MoveTo { chosen, .. }) => chosen.clone(),
        _ => panic!("the window is closed"),
    }
}

fn has(a: &MailApp, account: &str, folder: &str) -> bool {
    a.session.folder(account, folder).is_some()
}

#[test]
fn a_folder_made_in_the_window_is_the_one_the_mail_goes_to() {
    for copy in [false, true] {
        let (mut a, dir, ctx) = beside(&format!("new-folder-{copy}"), false);
        let key = a.session.selection[0].clone();
        open(&mut a, &ctx, Some(("b2", "Projects")), copy);
        assert!(settled_text_at(&ctx, &mut a, PLACE, SIZE).is_some(), "where it will be is said");
        type_name(&ctx, &mut a, "Clients");
        enter(&ctx, &mut a);
        assert!(has(&a, "b2", "Projects/Clients") && !has(&a, "sample", "Projects/Clients"));
        assert_eq!(picked(&a), Some(("b2".into(), "Projects/Clients".into())), "Enter makes the folder and moves nothing yet");
        assert!(a.session.list.iter().any(|m| m.key == key));
        enter(&ctx, &mut a);
        assert!(a.ui.dialog.is_none());
        let (lots, _) = a.session.store.as_ref().unwrap().transfer_lots("sample").unwrap();
        assert_eq!(lots.iter().map(|l| (l.to_folder.as_str(), l.copy)).collect::<Vec<_>>(), [("Projects/Clients", copy)]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Nothing picked: at the top of the account the mail is in. A folder picked: the top of its
/// account can be had too.
#[test]
fn a_folder_can_be_made_at_the_top_of_an_account() {
    for (chosen, account) in [(None, "sample"), (Some(("b2", "Projects")), "b2")] {
        let (mut a, dir, ctx) = beside(&format!("new-folder-top-{account}"), false);
        open(&mut a, &ctx, chosen, false);
        let name = a.session.account(account).unwrap().shown_name().to_string();
        click(&ctx, &mut a, &format!("At the top of {name}"));
        type_name(&ctx, &mut a, "Clients");
        click(&ctx, &mut a, "Create");
        assert!(has(&a, account, "Clients"), "{account}");
        assert_eq!(picked(&a), Some((account.into(), "Clients".into())));
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// A name that can't be had is said in the window, which stays as it was.
#[test]
fn a_name_taken_already_is_said_and_nothing_is_made() {
    let (mut a, dir, ctx) = beside("new-folder-taken", false);
    open(&mut a, &ctx, None, false);
    type_name(&ctx, &mut a, "Projects");
    enter(&ctx, &mut a);
    assert!(settled_text_at(&ctx, &mut a, "there is already a folder called Projects", SIZE).is_some());
    let made = |a: &mut MailApp| a.session.take_jobs().into_iter().any(|j| matches!(j, quatrelle_engine::model::Job::Apply { .. }));
    assert!(!made(&mut a) && picked(&a).is_none());
    // Cancelled, the window is back to its folders, with nothing made.
    click(&ctx, &mut a, "Cancel");
    assert!(settled_text_at(&ctx, &mut a, "New folder…", SIZE).is_some());
    let _ = std::fs::remove_dir_all(dir);
}
