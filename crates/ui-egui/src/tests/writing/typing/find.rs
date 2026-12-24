// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Find and Replace in the message being written — the ribbon's Editing group, the
//! keys that open the box (and Ctrl+F still Forward while reading), the box taking what's
//! selected, the selection following each find into view and round from the end, Replace and
//! Replace All each one step for Ctrl+Z, the subject, and the original under a reply.

use std::ops::Range;

use egui::text::CCursor;

use super::*;
use crate::reading::{FindSaid, find_text_id, find_with_id, subject_id};

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// A message being written in the reading pane, its text `body`, the keyboard in its text.
fn writing(name: &str, body: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    a.session.prefs.new_mail_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@contoso.example", "subject": "Plan for the launch", "body": body}));
    frame(&ctx, &mut a, vec![]);
    let id = crate::rich_edit::body_id(a.session.compose.as_ref().unwrap());
    ctx.memory_mut(|m| m.request_focus(id));
    frames(&ctx, &mut a, vec![]);
    (a, dir, ctx)
}

/// A frame with `events`, then a few for what they started.
fn frames(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) {
    frame(ctx, a, events);
    for _ in 0..4 {
        frame(ctx, a, vec![]);
    }
}

fn id(a: &MailApp) -> u64 {
    a.session.compose.as_ref().unwrap().id
}

fn body(a: &MailApp) -> String {
    a.session.compose.as_ref().unwrap().body.clone()
}

fn body_id(a: &MailApp) -> egui::Id {
    crate::rich_edit::body_id(a.session.compose.as_ref().unwrap())
}

/// What's selected in the message's text.
fn body_sel(a: &MailApp) -> Range<usize> {
    a.ui.editor.as_ref().unwrap().sel.clone()
}

/// The box: open, on its Replace part, what it looks for, what it says.
fn boxed(a: &MailApp) -> (bool, bool, String, Option<FindSaid>) {
    a.ui.compose_find.of(id(a)).map_or((false, false, String::new(), None), |b| (b.open, b.replacing, b.text.clone(), b.said))
}

/// The keyboard in the message's text with `r` selected.
fn select_body(ctx: &egui::Context, a: &mut MailApp, r: Range<usize>) {
    let bid = body_id(a);
    ctx.memory_mut(|m| m.request_focus(bid));
    crate::rich_edit::set_caret(ctx, bid, r.start, r.end);
    frames(ctx, a, vec![]);
}

/// What the box's text box looks for, as typed (its words were selected: typing replaces them).
fn type_in(ctx: &egui::Context, a: &mut MailApp, field: egui::Id, text: &str) {
    ctx.memory_mut(|m| m.request_focus(field));
    crate::rich_edit::set_caret(ctx, field, 0, 1000);
    frames(ctx, a, vec![Event::Text(text.into())]);
}

fn enter(shift: bool) -> Vec<Event> {
    vec![key(Key::Enter, if shift { Modifiers::SHIFT } else { Modifiers::NONE })]
}

/// Clicks the last thing drawn that reads `label` (a button of the box, drawn after its tabs).
fn click(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    let at = text_at(&frame_shapes(ctx, a, vec![], SIZE), label).unwrap_or_else(|| panic!("{label} drawn"));
    click_at(ctx, a, at, 1, SIZE);
    frames(ctx, a, vec![]);
}

/// F4 and Ctrl+F open Find, Ctrl+H Replace (it took a letter out before), from the message's
/// text, the keyboard in the box; the box leaves the message to be written in; Escape closes it
/// and gives the keyboard back. Reading a message, Ctrl+F is still Forward, as in Outlook.
#[test]
fn the_keys_open_the_box_from_the_message() {
    let (mut a, dir, ctx) = writing("find-keys", "Ship it Monday.");
    a.session.prefs.reply_window = false;
    select_body(&ctx, &mut a, 4..4);
    frames(&ctx, &mut a, vec![key(Key::F4, Modifiers::NONE)]);
    assert!(matches!(boxed(&a), (true, false, _, None)), "F4 opens Find");
    assert!(ctx.memory(|m| m.has_focus(find_text_id(id(&a)))), "the keyboard in its box");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(!boxed(&a).0, "Escape closes it");
    assert!(ctx.memory(|m| m.has_focus(body_id(&a))), "the keyboard back in the text");
    frames(&ctx, &mut a, vec![key(Key::H, Modifiers::COMMAND)]);
    assert!(matches!(boxed(&a), (true, true, _, _)), "Ctrl+H opens Replace");
    assert_eq!(body(&a), "Ship it Monday.", "Ctrl+H no longer takes a letter out");
    frames(&ctx, &mut a, vec![key(Key::F, Modifiers::COMMAND)]);
    assert!(matches!(boxed(&a), (true, false, _, _)), "Ctrl+F: Find");
    // Not in the way: the text is written in with the box open.
    select_body(&ctx, &mut a, 0..0);
    frames(&ctx, &mut a, vec![Event::Text("So ".into())]);
    assert!(body(&a).starts_with("So Ship") && boxed(&a).0, "{}", body(&a));
    // Read, not written: Ctrl+F forwards the message read.
    a.run("compose.discard", json!({}));
    let k = a.session.list.first().map(|m| m.key.to_id()).unwrap();
    a.run("list.open", json!({"key": k}));
    frames(&ctx, &mut a, vec![]);
    ctx.memory_mut(|m| m.surrender_focus(m.focused().unwrap_or(egui::Id::NULL)));
    frames(&ctx, &mut a, vec![key(Key::F, Modifiers::COMMAND)]);
    let c = a.session.compose.as_ref().expect("a forward");
    assert_eq!(c.mode, Some(quatrelle_engine::mime::ReplyMode::Forward));
    assert!(!boxed(&a).0, "no box for it");
    let _ = std::fs::remove_dir_all(dir);
}

/// Opened with a line of text selected, the box looks for it, its words selected to be typed
/// over, from there; Enter goes on to the next and round from the end, saying so, Shift+Enter
/// back. Several lines selected, or too many letters, aren't taken: the box keeps what it looked
/// for last, selected too. In the subject, it looks there.
#[test]
fn what_is_selected_is_looked_for_from_there() {
    let (mut a, dir, ctx) = writing("find-selected", "Ship it Monday. Monday is fine.\nAnd monday?");
    let me = id(&a);
    select_body(&ctx, &mut a, 8..14);
    frames(&ctx, &mut a, vec![key(Key::F, Modifiers::COMMAND)]);
    assert_eq!(boxed(&a).2, "Monday");
    assert_eq!(crate::rich_edit::caret(&ctx, find_text_id(me)), Some((0, 6)), "its words selected");
    frames(&ctx, &mut a, enter(false));
    assert_eq!(body_sel(&a), 16..22, "the next one, from the selection");
    frames(&ctx, &mut a, enter(false));
    assert_eq!(body_sel(&a), 36..42, "capitals aside");
    assert_eq!(boxed(&a).3, None);
    frames(&ctx, &mut a, enter(false));
    assert_eq!((body_sel(&a), boxed(&a).3), (8..14, Some(FindSaid::FromStart)), "round from the start, said");
    frames(&ctx, &mut a, enter(true));
    assert_eq!((body_sel(&a), boxed(&a).3), (36..42, Some(FindSaid::FromEnd)), "Shift+Enter: back, round from the end");
    // Match case leaves the small one out.
    a.ui.compose_find.boxes_mut(me).match_case = true;
    frames(&ctx, &mut a, enter(false));
    assert_eq!(body_sel(&a), 8..14);
    a.ui.compose_find.boxes_mut(me).match_case = false;
    type_in(&ctx, &mut a, find_text_id(me), "nowhere");
    frames(&ctx, &mut a, enter(false));
    assert_eq!(boxed(&a).3, Some(FindSaid::NotFound), "not found, said in the box");
    assert!(boxed(&a).0, "and it stays open");
    type_in(&ctx, &mut a, find_text_id(me), "fine");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    // Two lines selected: not taken.
    select_body(&ctx, &mut a, 26..36);
    frames(&ctx, &mut a, vec![key(Key::F4, Modifiers::NONE)]);
    assert_eq!(boxed(&a).2, "fine", "several lines aren't looked for");
    assert_eq!(crate::rich_edit::caret(&ctx, find_text_id(me)), Some((0, 4)), "what it looked for, selected");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    // Nothing selected: what it looked for last.
    select_body(&ctx, &mut a, 3..3);
    frames(&ctx, &mut a, vec![key(Key::F4, Modifiers::NONE)]);
    assert_eq!(boxed(&a).2, "fine");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    // Too long to look for: not taken.
    let long = "word ".repeat(60);
    a.run("compose.update", json!({"body": long}));
    select_body(&ctx, &mut a, 0..300);
    frames(&ctx, &mut a, vec![key(Key::F4, Modifiers::NONE)]);
    assert_eq!(boxed(&a).2, "fine", "past 255 characters, not taken");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    // In the subject: what's selected there, looked for there.
    let sid = subject_id(me);
    ctx.memory_mut(|m| m.request_focus(sid));
    crate::rich_edit::set_caret(&ctx, sid, 0, 4);
    frames(&ctx, &mut a, vec![]);
    frames(&ctx, &mut a, vec![key(Key::F, Modifiers::COMMAND)]);
    assert_eq!(boxed(&a).2, "Plan");
    assert_eq!(a.ui.compose_find.of(me).map(|b| b.within), Some(quatrelle_engine::FindIn::Subject));
    frames(&ctx, &mut a, enter(false));
    assert_eq!(boxed(&a).3, Some(FindSaid::FromStart), "the subject's only one");
    assert_eq!(a.ui.compose_find.subject_lit(&ctx, me), Some(0..4), "selected in the subject, lit there while the box has the keyboard");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(ctx.memory(|m| m.has_focus(sid)), "the keyboard back in the subject");
    assert_eq!(crate::rich_edit::caret(&ctx, sid), Some((0, 4)), "the find selected there");
    let _ = std::fs::remove_dir_all(dir);
}

/// A find far down a long message is brought into view.
#[test]
fn the_find_is_brought_into_view() {
    let lines: Vec<String> = (1..=150).map(|n| format!("Line {n} of the notes")).collect();
    let (mut a, dir, ctx) = writing("find-reveal", &format!("{}\nThe target is here.", lines.join("\n")));
    let me = id(&a);
    select_body(&ctx, &mut a, 0..0);
    let at = body(&a).find("target").map(|b| body(&a)[..b].chars().count()).unwrap();
    let place = |a: &MailApp| {
        let d = a.ui.editor.as_ref().and_then(|e| e.drawn.clone()).expect("drawn");
        d.galley.pos_from_cursor(CCursor::new(at)).translate(d.pos.to_vec2()).center()
    };
    assert!(place(&a).y > SIZE.y, "below the window at first: {:?}", place(&a));
    frames(&ctx, &mut a, vec![key(Key::F4, Modifiers::NONE)]);
    type_in(&ctx, &mut a, find_text_id(me), "target");
    frames(&ctx, &mut a, enter(false));
    assert_eq!(body_sel(&a), at..at + 6);
    let y = place(&a).y;
    assert!(y > 0.0 && y < SIZE.y, "in view: {y}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Replace replaces what's selected when it's a find, then selects the next; Replace All
/// replaces the rest and says how many; each is one step for Ctrl+Z, and Ctrl+Y does it again. A
/// replacement keeps the look of the text it replaces.
#[test]
fn replace_and_replace_all_are_one_step_each() {
    let (mut a, dir, ctx) = writing("find-replace", "Ship it Monday. Monday is fine.\nAnd monday?");
    let me = id(&a);
    select_body(&ctx, &mut a, 0..0);
    frames(&ctx, &mut a, vec![key(Key::H, Modifiers::COMMAND)]);
    type_in(&ctx, &mut a, find_text_id(me), "monday");
    type_in(&ctx, &mut a, find_with_id(me), "Tuesday");
    click(&ctx, &mut a, "Replace");
    assert_eq!(body(&a), "Ship it Monday. Monday is fine.\nAnd monday?", "nothing was selected: the first is found");
    assert_eq!(body_sel(&a), 8..14);
    click(&ctx, &mut a, "Replace");
    assert_eq!(body(&a), "Ship it Tuesday. Monday is fine.\nAnd monday?");
    assert_eq!(body_sel(&a), 17..23, "the next one selected");
    click(&ctx, &mut a, "Replace All");
    assert_eq!(body(&a), "Ship it Tuesday. Tuesday is fine.\nAnd Tuesday?");
    assert_eq!(boxed(&a).3, Some(FindSaid::Replaced(2, false)));
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "2 replacements made").is_some(), "said in the box");
    // Escape gives the keyboard back to the text: Ctrl+Z puts Replace All back, whole, then the
    // one replacement; Ctrl+Y does it again.
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(ctx.memory(|m| m.has_focus(body_id(&a))));
    frames(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(body(&a), "Ship it Tuesday. Monday is fine.\nAnd monday?", "Replace All, in one step");
    frames(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(body(&a), "Ship it Monday. Monday is fine.\nAnd monday?");
    frames(&ctx, &mut a, vec![key(Key::Y, Modifiers::COMMAND)]);
    assert_eq!(body(&a), "Ship it Tuesday. Monday is fine.\nAnd monday?");
    // The look of what's replaced.
    a.run("compose.update", json!({"body": "Book the **room** now.", "marks": true}));
    select_body(&ctx, &mut a, 0..0);
    frames(&ctx, &mut a, vec![key(Key::H, Modifiers::COMMAND)]);
    type_in(&ctx, &mut a, find_text_id(me), "room");
    type_in(&ctx, &mut a, find_with_id(me), "big hall");
    click(&ctx, &mut a, "Replace All");
    let c = a.session.compose.as_ref().unwrap();
    assert_eq!(c.body, "Book the big hall now.");
    assert!((9..17).all(|i| c.styles.style(i).bold) && !c.styles.style(17).bold, "bold as the word it replaced");
    let _ = std::fs::remove_dir_all(dir);
}

/// A subject changed by Replace All is put back by Ctrl+Z there.
#[test]
fn a_replacement_in_the_subject_is_undone_there() {
    let (mut a, dir, ctx) = writing("find-subject", "The plan.");
    let me = id(&a);
    let sid = subject_id(me);
    ctx.memory_mut(|m| m.request_focus(sid));
    crate::rich_edit::set_caret(&ctx, sid, 0, 4);
    frames(&ctx, &mut a, vec![]);
    frames(&ctx, &mut a, vec![key(Key::H, Modifiers::COMMAND)]);
    type_in(&ctx, &mut a, find_with_id(me), "Map");
    click(&ctx, &mut a, "Replace All");
    assert_eq!(a.session.compose.as_ref().unwrap().subject, "Map for the launch");
    assert_eq!(body(&a), "The plan.", "the text left alone");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(ctx.memory(|m| m.has_focus(sid)), "the keyboard back in the subject");
    frames(&ctx, &mut a, vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(a.session.compose.as_ref().unwrap().subject, "Plan for the launch");
    let _ = std::fs::remove_dir_all(dir);
}

/// Format Text › Editing: Find, Replace and Select; Replace opens the box on its Replace part,
/// Select › Select all selects the whole text.
#[test]
fn the_ribbon_has_an_editing_group() {
    let (mut a, dir, ctx) = writing("find-ribbon", "Ship it Monday.");
    a.ui.editor.as_mut().unwrap().tab = crate::rich_edit::ComposeTab::FormatText;
    let big = egui::vec2(1920.0, 1000.0);
    let shapes = frame_shapes(&ctx, &mut a, vec![], big);
    for label in ["Editing", "Find", "Replace", "Select"] {
        assert!(text_at(&shapes, label).is_some(), "{label} on Format Text");
    }
    let at = text_at(&shapes, "Replace").unwrap();
    click_at(&ctx, &mut a, at, 1, big);
    frames(&ctx, &mut a, vec![]);
    assert!(matches!(boxed(&a), (true, true, _, _)), "Replace opens the box on its Replace part");
    frames(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    // (Drawn narrower meanwhile: its groups unfold again.)
    frame_sized(&ctx, &mut a, vec![], big);
    let at = text_at(&frame_shapes(&ctx, &mut a, vec![], big), "Select").unwrap();
    click_at(&ctx, &mut a, at, 1, big);
    let all = settled_text_at(&ctx, &mut a, "Select all", big).expect("its menu");
    click_at(&ctx, &mut a, all, 1, big);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], big);
    }
    assert_eq!(body_sel(&a), 0..15, "the whole text selected");
    assert!(ctx.memory(|m| m.has_focus(body_id(&a))));
    let _ = std::fs::remove_dir_all(dir);
}

/// Under a reply, the original's blocks are looked in too: a find there is selected in its own
/// block (the ribbon then works on it), and Replace All changes it there.
#[test]
fn the_original_under_a_reply_is_looked_in() {
    let (mut a, dir) = app("find-quote");
    a.session.prefs.reply_window = false;
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let open = a.session.list.iter().find(|m| m.subject == "Open call: winter group show").map(|m| m.key.to_id()).expect("the sample newsletter");
    a.run("list.open", json!({"key": open}));
    frame(&ctx, &mut a, vec![]);
    a.run("mail.reply", json!({}));
    frames(&ctx, &mut a, vec![]);
    let me = id(&a);
    let c = a.session.compose.clone().unwrap();
    let q = c.quote.clone().expect("kept as it came");
    // A word of the original that the text doesn't hold.
    let lower = c.body.to_lowercase();
    let (_, word) = (0..q.cells())
        .filter_map(|n| q.cell(n).map(|(t, _)| (n, t)))
        .find_map(|(n, t)| {
            t.split(|ch: char| !ch.is_alphanumeric())
                .find(|w| w.chars().count() >= 6 && !lower.contains(&w.to_lowercase()))
                .map(|w| (n, w.to_string()))
        })
        .expect("a word of the original's own");
    ctx.memory_mut(|m| m.request_focus(crate::rich_edit::body_id(&c)));
    frames(&ctx, &mut a, vec![]);
    frames(&ctx, &mut a, vec![key(Key::F4, Modifiers::NONE)]);
    type_in(&ctx, &mut a, find_text_id(me), &word);
    frames(&ctx, &mut a, enter(false));
    let (block, cell) = a.ui.quote_focus.expect("a block of the original has it");
    assert_eq!(block, me);
    let sel = a.ui.quote_editors.get(&(me, cell)).map(|e| e.sel.clone()).expect("its editor");
    let text = q.cell(cell).unwrap().0;
    assert_eq!(text.chars().skip(sel.start).take(sel.len()).collect::<String>().to_lowercase(), word.to_lowercase());
    frames(&ctx, &mut a, vec![key(Key::H, Modifiers::COMMAND)]);
    type_in(&ctx, &mut a, find_with_id(me), "REPLACED");
    click(&ctx, &mut a, "Replace All");
    let q = a.session.compose.as_ref().and_then(|c| c.quote.clone()).unwrap();
    assert!(q.edits.values().any(|(t, _)| t.contains("REPLACED")), "changed in the original");
    let _ = std::fs::remove_dir_all(dir);
}
