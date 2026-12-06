// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: My templates (upstream issue #327) in the window: picked from the message's ribbon
//! (Include, beside Signature), one goes in at the cursor with its look, and Undo takes it out;
//! a new one is made from what's selected, in a dialog over the message.

use super::*;

/// Wide, for the reading pane's ribbon to draw every group in full.
const SIZE: egui::Vec2 = egui::vec2(2600.0, 1200.0);

/// A message being written in the reading pane, two templates kept, the ribbon drawn.
fn writing(name: &str) -> (MailApp, egui::Context, std::path::PathBuf) {
    let (mut a, dir) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    a.run("templates.save", json!({"title": "Bank details", "text": "IBAN on request"}));
    a.run("templates.save", json!({"title": "Directions", "text": "Take the second left.", "html": "<p>Take the <b>second</b> left.</p>"}));
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ana@soundlab.example", "subject": "Visit", "body": "Hello,\n\nSee you."}));
    if let Some(c) = a.session.compose.as_mut() {
        c.signature.clear();
    }
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    (a, ctx, dir)
}

/// The cursor (or the selection) put at `sel` in the message's text, as a click would.
fn select(ctx: &egui::Context, a: &mut MailApp, sel: std::ops::Range<usize>) {
    if let Some(ed) = a.ui.editor.as_mut() {
        ed.refocus = Some(sel);
    }
    for _ in 0..2 {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

/// Click the text `label` once it's drawn (the one on top).
fn click_text(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = settled_text_at(ctx, a, label, SIZE).unwrap_or_else(|| panic!("no {label} drawn"));
    click_at(ctx, a, at, 1, SIZE);
}

/// Every text drawn in a frame, and where.
fn drawn_at(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    frame_shapes(ctx, a, vec![], SIZE)
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        })
        .collect()
}

/// Every text drawn in a frame.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    drawn_at(ctx, a).into_iter().map(|(text, _)| text).collect()
}

#[test]
fn a_template_goes_in_at_the_cursor_with_its_look_and_undo_takes_it_out() {
    let (mut a, ctx, dir) = writing("templates-insert");
    select(&ctx, &mut a, 7..7);
    click_text(&ctx, &mut a, "My templates");
    click_text(&ctx, &mut a, "Directions");
    let c = a.session.compose.clone().unwrap();
    assert_eq!(c.body, "Hello,\nTake the second left.\nSee you.");
    let second = c.body.find("second").map(|b| c.body[..b].chars().count()).unwrap();
    assert!(c.styles.style(second).bold, "its look kept");
    assert!(!c.styles.style(second.saturating_sub(2)).bold, "and only its own");
    // The text has the keyboard again: Ctrl+Z takes it out in one step.
    for _ in 0..2 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    frame_sized(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)], SIZE);
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("Hello,\n\nSee you."));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_template_starts_from_what_is_selected_in_a_dialog_over_the_message() {
    let (mut a, ctx, dir) = writing("templates-new");
    select(&ctx, &mut a, 0..6);
    click_text(&ctx, &mut a, "My templates");
    assert!(drawn(&ctx, &mut a).iter().any(|s| s == "Bank details"), "the templates are listed");
    click_text(&ctx, &mut a, "New template from the selection…");
    let Some(crate::Dialog::Templates(f)) = a.ui.dialog.as_mut() else { panic!("the templates' dialog: {:?}", a.ui.dialog.is_some()) };
    assert_eq!((f.editing.as_deref(), f.compose.body.as_str()), (None, "Hello,"), "a new one, the selection's text");
    assert!(a.ui.dialog.as_ref().is_some_and(crate::Dialog::for_compose), "over the message");
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|s| s == "My templates") && texts.iter().any(|s| s == "Template title"), "{texts:?}");
    // No title yet is no mistake (upstream 4f9f8aaf): nothing said, and Save does nothing until
    // there is one.
    assert!(!texts.iter().any(|s| s.starts_with("A template needs") || s.starts_with("Another template")), "{texts:?}");
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_some() && a.session.templates().len() == 2, "Save off without a title");
    if let Some(crate::Dialog::Templates(f)) = a.ui.dialog.as_mut() {
        f.title = "Greeting".into();
    }
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_none(), "saved and closed");
    assert_eq!(a.session.template("greeting").map(|t| t.text), Some("Hello,".to_string()));
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("Hello,\n\nSee you."), "the message is as it was");
    // Another one's title is said, and Save can't be clicked.
    a.act(crate::Action::Templates { new: true, text: None });
    if let Some(crate::Dialog::Templates(f)) = a.ui.dialog.as_mut() {
        (f.title, f.compose.body) = ("bank details".into(), "Again".into());
    }
    // Said under the title's box, between it and the text's label.
    let shown = drawn_at(&ctx, &mut a);
    let at = |text: &str| shown.iter().rev().find(|(d, _)| d == text).map(|(_, r)| *r).unwrap_or_else(|| panic!("{text} drawn"));
    let (title, error, text) = (at("Template title"), at("Another template has that title."), at("Text"));
    assert!(title.max.y < error.min.y && error.max.y < text.min.y, "the title {title:?}, the error {error:?}, Text {text:?}");
    click_text(&ctx, &mut a, "Save");
    assert!(a.ui.dialog.is_some(), "not saved");
    assert_eq!(a.session.template("Bank details").map(|t| t.text), Some("IBAN on request".to_string()));
    // Cancel puts back what this dialog changed: a template saved on switching goes again.
    if let Some(crate::Dialog::Templates(f)) = a.ui.dialog.as_mut() {
        f.title = "Parking".into();
    }
    click_text(&ctx, &mut a, "New");
    assert!(a.session.template("Parking").is_some(), "saved on switching to a new one");
    click_text(&ctx, &mut a, "Cancel");
    assert!(a.ui.dialog.is_none());
    assert!(a.session.template("Parking").is_none(), "Cancel took it back");
    assert_eq!(a.session.templates().len(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

/// With no template yet, the menu says so and Edit templates is off; nothing breaks.
#[test]
fn with_no_templates_the_menu_says_so() {
    let (mut a, dir) = app("templates-none");
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    a.run("mail.new", json!({}));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    click_text(&ctx, &mut a, "My templates");
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|s| s == "No templates yet") && texts.iter().any(|s| s == "New template…"), "{texts:?}");
    click_text(&ctx, &mut a, "Edit templates…");
    assert!(a.ui.dialog.is_none(), "nothing to edit");
    let _ = std::fs::remove_dir_all(dir);
}

/// A click in My templates' menu on none of its items (between its two parts) leaves it open:
/// it closed on any click inside it, its scroll bar's included (upstream b7019596).
#[test]
fn a_click_inside_my_templates_choosing_nothing_keeps_it_open() {
    let (mut a, ctx, dir) = writing("templates-stay-open");
    click_text(&ctx, &mut a, "My templates");
    let shown = drawn_at(&ctx, &mut a);
    let at = |text: &str| shown.iter().rev().find(|(d, _)| d == text).map(|(_, r)| *r).unwrap_or_else(|| panic!("{text} drawn"));
    let (last, next) = (at("Directions"), at("New template…"));
    click_at(&ctx, &mut a, egui::pos2(last.center().x, (last.bottom() + next.top()) / 2.0), 1, SIZE);
    assert!(drawn(&ctx, &mut a).iter().any(|s| s == "Directions"), "still open");
    assert_eq!(a.session.compose.as_ref().map(|c| c.body.as_str()), Some("Hello,\n\nSee you."), "nothing put in");
    // A template chosen closes it.
    click_text(&ctx, &mut a, "Bank details");
    assert!(!drawn(&ctx, &mut a).iter().any(|s| s == "Directions"), "closed by a choice");
    let _ = std::fs::remove_dir_all(dir);
}

/// What's typed in the templates' dialog, as the person would.
fn typed(a: &mut MailApp, title: &str, text: &str) {
    if let Some(crate::Dialog::Templates(f)) = a.ui.dialog.as_mut() {
        (f.title, f.compose.body) = (title.into(), text.into());
    }
}

/// The dialog's title and text, as they are.
fn written(a: &MailApp) -> Option<(String, String)> {
    match a.ui.dialog.as_ref() {
        Some(crate::Dialog::Templates(f)) => Some((f.title.clone(), f.compose.body.clone())),
        _ => None,
    }
}

/// Review 1.8, Z5-2: a template the engine won't keep (as many as it keeps already) leaves the
/// dialog open on what was written, saying why: on Save, and on switching to another one.
#[test]
fn a_template_refused_stays_written_and_says_why() {
    let (mut a, ctx, dir) = writing("templates-refused");
    for n in 2..quatrelle_engine::TEMPLATES_MAX {
        a.run("templates.save", json!({"title": format!("Kept {n}"), "text": "x"}));
    }
    assert_eq!(a.session.templates().len(), quatrelle_engine::TEMPLATES_MAX);
    a.act(crate::Action::Templates { new: true, text: None });
    typed(&mut a, "Overflow", "Twenty lines of it");
    let want = Some(("Overflow".to_string(), "Twenty lines of it".to_string()));
    click_text(&ctx, &mut a, "Save");
    assert_eq!(written(&a), want, "the dialog stays open on what was written");
    assert!(drawn(&ctx, &mut a).iter().any(|s| s.contains("delete one first")), "why, said in it");
    click_text(&ctx, &mut a, "New");
    assert_eq!(written(&a), want, "not lost on switching either");
    assert!(a.session.template("Overflow").is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Review 1.8, Z5-2: Escape closes the templates' dialog as Cancel does, putting back what it
/// changed (a template saved on switching).
#[test]
fn escape_puts_the_templates_back_as_cancel_does() {
    let (mut a, ctx, dir) = writing("templates-escape");
    a.act(crate::Action::Templates { new: true, text: None });
    frame_sized(&ctx, &mut a, vec![], SIZE);
    typed(&mut a, "Parking", "Behind the building.");
    click_text(&ctx, &mut a, "New");
    assert!(a.session.template("Parking").is_some(), "saved on switching to a new one");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(a.ui.dialog.is_none(), "closed");
    assert!(a.session.template("Parking").is_none(), "Escape took it back");
    assert_eq!(a.session.templates().len(), 2);
    let _ = std::fs::remove_dir_all(dir);
}
