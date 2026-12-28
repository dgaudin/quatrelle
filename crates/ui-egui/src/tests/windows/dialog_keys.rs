// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a dialog's keys, as in Outlook's. Enter presses its default button from a field of
//! one line, starts a new line in a field of several; Escape closes it without doing anything; a
//! question whose yes can't be taken back answers no to Enter.

use super::*;

/// Automatic replies, on, their text written: Save is the default button.
fn replies(a: &mut MailApp) {
    let off = quatrelle_engine::model::job::Vacation { enabled: true, text: "Je suis absent cette semaine.".into(), ..Default::default() };
    a.ui.dialog = Some(Dialog::vacation("sample", &off, false, false, &Default::default()));
}

fn form(a: &MailApp) -> Option<&crate::dialogs::VacationForm> {
    match &a.ui.dialog {
        Some(Dialog::Vacation(f)) => Some(f),
        _ => None,
    }
}

/// Clicks the text `text` of the dialog, then sends `events` a frame each, then lets it settle.
fn into(ctx: &egui::Context, a: &mut MailApp, text: &str, events: Vec<Event>) {
    let at = settled_text_at(ctx, a, text, egui::vec2(1280.0, 800.0)).unwrap_or_else(|| panic!("{text} drawn"));
    click_at(ctx, a, at, 1, egui::vec2(1280.0, 800.0));
    for e in events {
        frame(ctx, a, vec![e]);
    }
    for _ in 0..3 {
        frame(ctx, a, vec![]);
    }
}

/// Enter in a field of one line presses the default button (Save: the replies go to the server,
/// or the dialog says why they can't); in the field of several lines it starts a new line there,
/// the dialog left open and nothing saved.
#[test]
fn enter_presses_the_default_button_but_in_a_field_of_lines() {
    let (mut a, dir) = app("dialog-enter");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    replies(&mut a);
    into(&ctx, &mut a, "Je suis absent cette semaine.", vec![key(Key::Enter, Modifiers::NONE)]);
    let f = form(&a).expect("still open");
    assert!(f.text.contains('\n'), "a new line in the text: {:?}", f.text);
    assert!(f.error.is_none(), "nothing saved");
    into(&ctx, &mut a, "Subject (optional)", vec![Event::Text("Absent".into()), key(Key::Enter, Modifiers::NONE)]);
    assert!(form(&a).is_none_or(|f| f.error.is_some()), "Save pressed: {:?}", form(&a).map(|f| (&f.subject, &f.error)));
    let _ = std::fs::remove_dir_all(dir);
}

/// The Enter that opened a dialog, still held down, isn't its answer, nor does it take the
/// keyboard from the dialog's field: an Enter pressed anew is, and goes on starting lines in a field of
/// several while it is held.
#[test]
fn an_enter_held_down_answers_nothing() {
    let (mut a, dir) = app("dialog-enter-held");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let enter = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    let empty = |a: &mut MailApp| {
        a.ui.dialog =
            Some(Dialog::ConfirmEmpty { account: "sample".into(), folder: "INBOX".into(), name: "Inbox".into(), for_good: false, exchange: false });
    };
    // Down before the dialog is there.
    frame(&ctx, &mut a, vec![enter(true)]);
    empty(&mut a);
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![enter(true)]);
    }
    assert!(a.ui.dialog.is_some(), "not answered");
    frame(&ctx, &mut a, vec![enter(false)]);
    frame(&ctx, &mut a, vec![enter(true)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "answered");
    // A field of one line keeps the keyboard, what is typed after goes in it.
    let projects = a.session.folder("sample", "Projects").cloned().unwrap();
    frame(&ctx, &mut a, vec![enter(true)]);
    a.ui.dialog = Some(Dialog::rename_folder(&projects));
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![enter(true)]);
    }
    frame(&ctx, &mut a, vec![enter(false)]);
    frame(&ctx, &mut a, vec![Event::Text("Plans".into())]);
    match &a.ui.dialog {
        Some(Dialog::FolderName { name, error, .. }) => assert!(name.contains("Plans") && error.is_none(), "{name:?} {error:?}"),
        _ => panic!("still open"),
    }
    a.ui.dialog = None;
    frame(&ctx, &mut a, vec![]);
    // Held in a field of several, a line each time.
    replies(&mut a);
    into(&ctx, &mut a, "Je suis absent cette semaine.", vec![enter(true), enter(true), enter(true), enter(false)]);
    assert_eq!(form(&a).map(|f| f.text.matches('\n').count()), Some(3));
    let _ = std::fs::remove_dir_all(dir);
}

/// Escape closes the dialog and does nothing, what was typed in it left.
#[test]
fn escape_closes_a_dialog_doing_nothing() {
    let (mut a, dir) = app("dialog-escape");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    replies(&mut a);
    into(&ctx, &mut a, "Subject (optional)", vec![Event::Text("Absent".into()), key(Key::Escape, Modifiers::NONE)]);
    assert!(a.ui.dialog.is_none(), "closed");
    assert!(a.session.notices.is_empty(), "nothing done: {:?}", a.session.notices);
    let _ = std::fs::remove_dir_all(dir);
}

/// A question whose yes can't be taken back (here, deleting everything in the Inbox) has Cancel
/// for default button: Enter closes it, nothing deleted.
#[test]
fn a_question_that_cant_be_taken_back_answers_no_to_enter() {
    let (mut a, dir) = app("dialog-danger");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let count = |a: &MailApp| a.session.store.as_ref().and_then(|s| s.load_folder("sample", "INBOX").ok()).map_or(0, |f| f.messages.len());
    let before = count(&a);
    assert!(before > 0, "the sample's Inbox has mail");
    a.ui.dialog =
        Some(Dialog::ConfirmEmpty { account: "sample".into(), folder: "INBOX".into(), name: "Inbox".into(), for_good: false, exchange: false });
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.ui.dialog.is_none(), "Enter answered the question");
    assert_eq!(count(&a), before, "nothing deleted");
    let _ = std::fs::remove_dir_all(dir);
}

/// A click beside a dialog with things to fill in leaves it open (a click there closed it, a rule
/// half written lost); Escape and its buttons close it. A dialog only to look at (an attachment's
/// preview) still closes on a click beside it.
#[test]
fn a_click_beside_a_form_leaves_it_open() {
    let (mut a, dir) = app("click-beside");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let size = egui::vec2(1280.0, 800.0);
    let beside = egui::pos2(8.0, 790.0);
    a.ui.dialog = Some(Dialog::rule_from("zoe@studio.example", None, false, None));
    frame(&ctx, &mut a, vec![]);
    click_at(&ctx, &mut a, beside, 1, size);
    frame(&ctx, &mut a, vec![]);
    assert!(matches!(a.ui.dialog, Some(Dialog::EditRule(_))), "still open, the rule kept: {:?}", a.ui.dialog.is_some());
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "Escape closes it");
    a.ui.dialog = Some(Dialog::Preview { title: "notes.txt".into(), header: vec![], text: "Hello".into(), warning: None });
    frame(&ctx, &mut a, vec![]);
    click_at(&ctx, &mut a, beside, 1, size);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.dialog.is_none(), "a preview closes on a click beside it");
    let _ = std::fs::remove_dir_all(dir);
}
