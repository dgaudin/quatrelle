// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail moved and copied between accounts on screen: the window with every account's folders, a
//! drop on another account's folder, and the progress window's line.

use quatrelle_engine::model::job::transfer;

use super::*;

/// [`archiving_app`] with a second IMAP account, `a3` ("Home"), its Inbox and a folder Recipes,
/// and one of an online archive.
fn two_servers(name: &str) -> (MailApp, std::path::PathBuf, Handed) {
    let (a, dir, handed) = archiving_app(name);
    let store = a.session.store.clone().unwrap();
    drop(a);
    let mut accounts = store.load_accounts().unwrap();
    let home = AccountConfig { id: "a3".into(), name: "Home".into(), email: "me@home.example".into(), ..accounts[0].clone() };
    accounts.push(home);
    store.save_accounts(&accounts).unwrap();
    let old = Folder { archive: true, ..folder("a3", "Decades", FolderRole::Other) };
    store.save_folders("a3", &[folder("a3", "INBOX", FolderRole::Inbox), folder("a3", "Recipes", FolderRole::Other), old]).unwrap();
    let mut a = MailApp::new(Session::open(Some(store), Clock::new(NOW, 0)), Box::new(Recorder(handed.clone())), Box::new(NullServices(NOW)));
    a.session.take_jobs();
    a.session.run("folder.open", &json!({"account": "a1", "folder": "INBOX"})).unwrap();
    handed.borrow_mut().clear();
    (a, dir, handed)
}

/// The carnets asked for: where from, where to, and whether the mail is copied.
fn sent(a: &MailApp) -> Vec<(String, String, String, bool)> {
    let store = a.session.store.clone().unwrap();
    let ids: Vec<String> = a.session.accounts.iter().map(|x| x.config.id.clone()).collect();
    let lots = ids.iter().flat_map(|id| store.transfer_lots(id).unwrap().0);
    lots.map(|l| (l.source, l.to_account, l.to_folder, l.copy)).collect()
}

fn into_recipes(copy: bool) -> Vec<(String, String, String, bool)> {
    vec![("a1".into(), "a3".into(), "Recipes".into(), copy)]
}

fn all_texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    let mut shapes = Vec::new();
    for _ in 0..3 {
        shapes = frame_shapes(ctx, a, vec![], SIZE);
    }
    let text = |s: &egui::Shape| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None };
    shapes.iter().filter_map(text).collect()
}

#[test]
fn the_move_window_lists_every_account() {
    let (mut a, dir, handed) = two_servers("move-every-account");
    let ctx = egui::Context::default();
    select(&mut a, "Plans");
    a.ui.dialog = Some(Dialog::move_to());
    let shown = all_texts(&ctx, &mut a);
    // The pane shows the names once; the window, above each account's folders, again.
    for name in ["Archives", "Recipes", "Projects"] {
        assert!(shown.iter().filter(|t| t.trim() == name).count() >= 2, "{name}: {shown:?}");
    }
    // The search looks in all of them; Enter moves to the only one left.
    a.ui.dialog = Some(Dialog::MoveTo { filter: "recip".into(), chosen: None, copy: false, new_folder: None });
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key_press(egui::Key::Enter)]);
    assert_eq!(sent(&a), into_recipes(false));
    assert!(a.ui.dialog.is_none() && handed.borrow().iter().any(|j| matches!(j, Job::Transfer { .. })));
    let _ = std::fs::remove_dir_all(dir);
}

fn key_press(key: egui::Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

#[test]
fn the_copy_window_renders_and_runs_mail_copy() {
    let (mut a, dir, _handed) = two_servers("copy-window");
    let ctx = egui::Context::default();
    select(&mut a, "Plans");
    a.ui.dialog = Some(Dialog::copy_to());
    assert!(all_texts(&ctx, &mut a).iter().any(|t| t == "Copy to folder"));
    a.ui.dialog = Some(Dialog::MoveTo { filter: "recip".into(), chosen: None, copy: true, new_folder: None });
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![key_press(egui::Key::Enter)]);
    assert_eq!(sent(&a), into_recipes(true));
    assert!(a.session.list.iter().any(|m| m.subject == "Plans"), "it stays");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_online_archive_is_not_a_target() {
    let (mut a, dir, _handed) = two_servers("archive-no-target");
    let ctx = egui::Context::default();
    select(&mut a, "Plans");
    let pane = all_texts(&ctx, &mut a).iter().filter(|t| t.trim() == "Decades").count();
    for d in [Dialog::move_to(), Dialog::copy_to()] {
        a.ui.dialog = Some(d);
        assert_eq!(all_texts(&ctx, &mut a).iter().filter(|t| t.trim() == "Decades").count(), pane, "in the pane only");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Dragged onto a folder of another account it moves there, onto the account's name it goes to
/// its Inbox; while it's over a folder the drag names the account and the folder.
#[test]
fn a_drop_on_another_account_moves_the_mail() {
    let ctx = egui::Context::default();
    let (mut a, dir, _handed) = two_servers("drop-across");
    let from = {
        select(&mut a, "Plans");
        settled_text_at(&ctx, &mut a, "Plans", SIZE).unwrap()
    };
    let at = settled_text_at(&ctx, &mut a, "Recipes", SIZE).unwrap();
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![]);
    }
    frame(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut a, vec![press(from, true)]);
    for step in 1..=8 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(from + (at - from) * (step as f32 / 8.0))]);
    }
    let said = all_texts(&ctx, &mut a);
    assert!(said.iter().any(|t| t.starts_with("Move to ") && t.to_lowercase().contains("home") && t.ends_with("› Recipes")), "{said:?}");
    frame(&ctx, &mut a, vec![press(at, false)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(sent(&a), into_recipes(false));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_progress_line_reads_for_a_transfer() {
    let (mut a, dir, _handed) = two_servers("transfer-progress");
    let ctx = egui::Context::default();
    let key = select(&mut a, "Plans");
    a.run("mail.move", json!({"account": "a3", "folder": "Recipes"}));
    a.ui.progress = Some(Default::default());
    let shown = all_texts(&ctx, &mut a);
    assert!(shown.iter().any(|t| t == "Moving to Recipes: 0 of 1 messages"), "{shown:?}");
    // Kept: the line goes, and the reason is said.
    let why = transfer::TRANSFER_QUOTA.to_string();
    let event = transfer::Event::Staged { account: "a1".into(), lot: 1, staged: Vec::new(), kept: vec![(key, why.clone())], more: false, halt: None };
    a.session.store.as_ref().unwrap().update_transfer_lot("a1", 1, |l| l.entries[0].keep(&why)).unwrap();
    a.session.apply(MailEvent::Transfer { event });
    a.ui.progress = Some(Default::default());
    let shown = all_texts(&ctx, &mut a);
    assert!(!shown.iter().any(|t| t.starts_with("Moving to")), "{shown:?}");
    assert!(shown.iter().any(|t| t == "1 messages stay where they were: the target mailbox is full"), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Archiving picks the folder in Archives itself: one made there would stay empty. Copied there,
/// mail goes to the folder picked.
#[test]
fn no_folder_is_made_where_archiving_picks_it() {
    for copy in [false, true] {
        let (mut a, dir, _handed) = two_servers(&format!("new-folder-archives-{copy}"));
        let ctx = egui::Context::default();
        select(&mut a, "Plans");
        let archives = a.session.archives_id().expect("made already");
        let chosen = Some((archives, "-".to_string()));
        a.ui.dialog = Some(Dialog::MoveTo { filter: String::new(), chosen, copy, new_folder: None });
        let at = settled_text_at(&ctx, &mut a, "New folder…", SIZE).expect("the button");
        click_at(&ctx, &mut a, at, 1, SIZE);
        assert_eq!(all_texts(&ctx, &mut a).iter().any(|t| t == "At the top of Archives"), copy);
        let _ = std::fs::remove_dir_all(dir);
    }
}
