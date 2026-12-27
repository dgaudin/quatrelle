// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Deleted Items emptied as Quatrelle quits (File › Options › General): asked at each real
//! quit, never when the window is only put away, nor deleted without the click that says so.

use super::*;

/// Two of the sample's messages in Deleted Items, and the setting on; `hosted`: the desktop has a
/// notification area.
fn with_deleted(name: &str, hosted: bool) -> (MailApp, std::path::PathBuf, egui::Context, Rc<RefCell<Area>>) {
    let (mut a, dir) = app(name);
    let area = hosting(&mut a, hosted);
    let two: Vec<String> = a.session.list.iter().take(2).map(|m| m.key.to_id()).collect();
    a.run("mail.delete", json!({"keys": two}));
    a.run("options.emptyDeletedOnQuit", json!({"on": true}));
    let ctx = egui::Context::default();
    start(&ctx, &mut a);
    (a, dir, ctx, area)
}

fn deleted(a: &mut MailApp) -> usize {
    a.session.folder_state("sample", "Trash").messages.len()
}

/// Quit asked for, up to the question or the close: what the main window was told last.
fn quit(ctx: &egui::Context, a: &mut MailApp) -> Vec<ViewportCommand> {
    a.act(Action::Quit);
    let told = pass(ctx, a, false);
    assert!(told.contains(&ViewportCommand::Close), "{told:?}");
    pass(ctx, a, true)
}

fn asked(a: &MailApp) -> bool {
    matches!(a.ui.dialog, Some(Dialog::EmptyOnClose(_)))
}

/// Put away in the notification area, nothing is asked nor deleted; quitting asks, saying whose and
/// how many; Enter closes without emptying.
#[test]
fn quitting_asks_and_putting_away_does_not() {
    let (mut a, dir, ctx, area) = with_deleted("quit-empty-asks", true);
    pass(&ctx, &mut a, true);
    assert!(a.ui.dialog.is_none() && a.ui.put_away, "only put away");
    area.borrow_mut().next = Some(TrayAction::Open);
    pass(&ctx, &mut a, false);

    let told = quit(&ctx, &mut a);
    assert!(asked(&a) && told.contains(&ViewportCommand::CancelClose), "{:?} {told:?}", a.ui.dialog);
    let page = frame_shapes(&ctx, &mut a, vec![], egui::vec2(1280.0, 800.0));
    let said: Vec<String> = page.iter().filter_map(|s| if let egui::Shape::Text(t) = s { Some(t.galley.text().to_string()) } else { None }).collect();
    let who = a.session.account("sample").unwrap().shown_name().to_string();
    assert!(said.contains(&format!("{who}: 2")), "{said:?}");

    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(a.ui.dialog.is_none() && a.ui.closing_anyway);
    assert_eq!(deleted(&mut a), 2, "Enter deletes nothing");
    let told = pass(&ctx, &mut a, true);
    assert!(!told.contains(&ViewportCommand::CancelClose) && a.ui.dialog.is_none(), "it closes, asked once: {told:?}");
    assert!(told.contains(&ViewportCommand::Visible(false)), "its window gone while the last of it is written: {told:?}");
    assert_eq!(deleted(&mut a), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// "Empty and close" deletes what was said, and closes; Cancel does neither, and the next quit asks
/// again, with what is there then.
#[test]
fn what_was_said_goes_and_cancel_stays() {
    let (mut a, dir, ctx, _area) = with_deleted("quit-empty-goes", true);
    quit(&ctx, &mut a);
    a.ui.dialog = None;
    pass(&ctx, &mut a, false);
    assert!(!a.ui.quitting && !a.ui.closing_anyway && deleted(&mut a) == 2, "cancelled");

    let one = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("mail.delete", json!({"keys": [one]}));
    quit(&ctx, &mut a);
    let Some(Dialog::EmptyOnClose(what)) = a.ui.dialog.take() else { panic!("asked again") };
    assert_eq!(what.iter().map(|d| d.keys.len()).sum::<usize>(), 3);
    a.act(Action::DeletedOnClose(what));
    assert_eq!(deleted(&mut a), 0);
    pass(&ctx, &mut a, false);
    let told = pass(&ctx, &mut a, true);
    assert!(!told.contains(&ViewportCommand::CancelClose) && a.ui.dialog.is_none(), "{told:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// What's being written is asked about first; then this. Nothing in Deleted Items, or the setting
/// off: no question.
#[test]
fn it_is_asked_after_what_would_be_lost_and_only_when_needed() {
    let (mut a, dir, ctx, _area) = with_deleted("quit-empty-order", false);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"subject": "Half done"}));
    quit(&ctx, &mut a);
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::SaveOnClose(1))));
    a.run("compose.keepAll", json!({}));
    a.act(Action::CloseAnyway);
    assert!(asked(&a), "{:?}", a.ui.dialog);
    a.ui.dialog = None;
    pass(&ctx, &mut a, false);

    a.run("compose.discard", json!({}));
    a.run("options.emptyDeletedOnQuit", json!({"on": false}));
    let told = quit(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && !told.contains(&ViewportCommand::CancelClose), "off: {told:?}");
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir) = app("quit-empty-none");
    a.run("options.emptyDeletedOnQuit", json!({"on": true}));
    let ctx = egui::Context::default();
    start(&ctx, &mut a);
    let told = quit(&ctx, &mut a);
    assert!(a.ui.dialog.is_none() && !told.contains(&ViewportCommand::CancelClose), "nothing there: {told:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A close nobody can answer (the graphics device lost, the system ending the session with the
/// question left on screen) deletes nothing.
#[test]
fn a_close_nobody_answers_deletes_nothing() {
    let (mut a, dir, ctx, _area) = with_deleted("quit-empty-lost", true);
    a.graphics_lost(&ctx);
    let told = pass(&ctx, &mut a, true);
    assert!(a.ui.dialog.is_none() && !told.contains(&ViewportCommand::CancelClose), "{told:?}");
    assert_eq!(deleted(&mut a), 2);
    let _ = std::fs::remove_dir_all(dir);

    let (mut a, dir, ctx, _area) = with_deleted("quit-empty-ended", true);
    quit(&ctx, &mut a);
    assert!(asked(&a));
    a.save_open_notes();
    drop(a);
    let store = Store::open(&dir).unwrap();
    assert_eq!(store.load_folder("sample", "Trash").unwrap().messages.len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}

/// A draft kept as Quatrelle closes comes back unsaved while the question is on screen (its encryption failed, the
/// disk refused it): the close stops for it, so nothing is deleted, whatever is answered; the next quit asks again.
/// Come back sooner, the question isn't even asked.
#[test]
fn a_draft_that_comes_back_stops_the_close_with_nothing_deleted() {
    let (mut a, dir, ctx, _area) = with_deleted("quit-empty-draft", true);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"subject": "Half done"}));
    let back = |a: &mut MailApp| {
        let raw = b"From: a@x.example\r\nSubject: Sealed\r\nMessage-ID: <s@x>\r\n\r\nx\r\n".to_vec();
        a.session.apply(MailEvent::DraftReturned { account: "sample".into(), raw, error: "no key".into(), encrypt: true });
    };
    quit(&ctx, &mut a);
    assert!(matches!(a.ui.dialog.take(), Some(Dialog::SaveOnClose(1))));
    a.run("compose.keepAll", json!({}));
    a.act(Action::CloseAnyway);
    let Some(Dialog::EmptyOnClose(what)) = a.ui.dialog.take() else { panic!("asked") };
    back(&mut a);
    a.act(Action::DeletedOnClose(what));
    assert_eq!(deleted(&mut a), 2, "nothing deleted");
    let told = pass(&ctx, &mut a, false);
    assert!(!told.contains(&ViewportCommand::Close) && !a.ui.closing_anyway && !a.ui.close_now, "it stays open: {told:?}");
    assert!(!a.ui.quitting && !a.ui.deleted_answered, "as if cancelled");

    // Before the question.
    a.run("compose.keepAll", json!({}));
    quit(&ctx, &mut a);
    if matches!(a.ui.dialog, Some(Dialog::SaveOnClose(_))) {
        a.ui.dialog = None;
        a.act(Action::CloseAnyway);
    }
    assert!(asked(&a), "asked again: {:?}", a.ui.dialog);
    a.ui.dialog = None;
    back(&mut a);
    a.act(Action::CloseAnyway);
    assert!(!asked(&a) && !a.ui.close_now && deleted(&mut a) == 2);
    let _ = std::fs::remove_dir_all(dir);
}
