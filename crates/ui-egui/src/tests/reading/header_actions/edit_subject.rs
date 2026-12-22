// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's subject changed here (issue #392). In the reading pane, More actions has Edit
//! subject, which makes the subject a box holding it; in a message's own window, a pencil beside
//! the subject does. Enter keeps what's typed, Escape leaves it as it was (and the window open, a
//! search going on), Undo puts the old one back, from the window too. A message the server
//! replaced by a copy with the new subject stays in its window.

use std::cell::RefCell;
use std::rc::Rc;

use super::*;

const SCREEN: egui::Vec2 = egui::vec2(1280.0, 800.0);
const SUBJECT: &str = "Open call: winter group show";

fn subject_of(a: &MailApp, key: &MessageKey) -> String {
    a.session.summary(key).map(|m| m.subject.clone()).unwrap_or_default()
}

/// What a screen reader is told in pass `out`: each control named, where it is.
pub(in crate::tests) fn names(out: &egui::FullOutput) -> Vec<(String, egui::Pos2)> {
    let Some(tree) = out.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    tree.nodes
        .iter()
        .filter_map(|(_, n)| {
            let r = n.bounds()?;
            Some((n.label()?.to_string(), egui::pos2(((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32)))
        })
        .collect()
}

/// Where the control named `label` is (the last of that name), in what was told.
pub(in crate::tests) fn at(told: &[(String, egui::Pos2)], label: &str) -> Option<egui::Pos2> {
    told.iter().filter(|(n, _)| n == label).map(|(_, p)| *p).next_back()
}

/// The main window's pass with `events`: what it told a screen reader.
pub(in crate::tests) fn pass(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<(String, egui::Pos2)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    names(&out)
}

/// The message open in the reading pane (found by a search for `query` when there's one), its
/// subject made a box from More actions.
fn editing(name: &str, query: Option<&str>) -> (MailApp, std::path::PathBuf, egui::Context, MessageKey) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    if let Some(query) = query {
        a.run("search.run", json!({"query": query}));
        for _ in 0..200 {
            if a.session.list.iter().any(|m| m.subject == SUBJECT) {
                break;
            }
            frame(&ctx, &mut a, vec![]);
        }
    }
    let msg = a.session.list.iter().find(|m| m.subject == SUBJECT).map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": msg.to_id()}));
    for _ in 0..3 {
        frame(&ctx, &mut a, vec![]);
    }
    let told = pass(&ctx, &mut a, vec![]);
    assert!(at(&told, "Subject").is_none(), "no box before it's asked for");
    let more = at(&told, "More actions").expect("More actions beside the message");
    click_at(&ctx, &mut a, more, 1, SCREEN);
    let told = pass(&ctx, &mut a, vec![]);
    let edit = at(&told, "Edit subject").unwrap_or_else(|| panic!("Edit subject in More actions: {told:?}"));
    click_at(&ctx, &mut a, edit, 1, SCREEN);
    frame(&ctx, &mut a, vec![]);
    assert!(at(&pass(&ctx, &mut a, vec![]), "Subject").is_some(), "the subject made a box");
    (a, dir, ctx, msg)
}

#[test]
fn more_actions_edits_the_subject_and_undo_puts_it_back() {
    let (mut a, dir, ctx, msg) = editing("edit-subject-pane", None);
    // All of it selected: what's typed takes its place.
    frame(&ctx, &mut a, vec![Event::Text("Winter show: applied".into())]);
    frame(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(subject_of(&a, &msg), "Winter show: applied");
    assert!(at(&pass(&ctx, &mut a, vec![]), "Subject").is_none(), "the box gone once it's kept");
    let shapes = frame_shapes(&ctx, &mut a, vec![], SCREEN);
    assert!(text_at(&shapes, "Winter show: applied").is_some(), "the pane shows the new one");
    a.run("edit.undo", json!({}));
    frame(&ctx, &mut a, vec![]);
    assert_eq!(subject_of(&a, &msg), SUBJECT, "Undo put it back");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn escape_leaves_the_subject_as_it_was() {
    let (mut a, dir, ctx, msg) = editing("edit-subject-escape", None);
    frame(&ctx, &mut a, vec![Event::Text("Not this".into())]);
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(subject_of(&a, &msg), SUBJECT);
    assert!(at(&pass(&ctx, &mut a, vec![]), "Subject").is_none(), "the box gone");
    assert!(a.session.reading.as_ref().is_some_and(|r| r.key == msg), "the message still open");
    let _ = std::fs::remove_dir_all(dir);
}

/// Escape in the box leaves the box alone: a search going on stays (the main window's Escape
/// clears one only from outside a box of its own).
#[test]
fn escape_in_the_box_keeps_the_search() {
    let (mut a, dir, ctx, msg) = editing("edit-subject-escape-search", Some("winter"));
    assert!(a.session.search.is_some());
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![]);
    assert!(at(&pass(&ctx, &mut a, vec![]), "Subject").is_none(), "the box gone");
    assert!(a.session.search.is_some(), "the search kept");
    assert_eq!(subject_of(&a, &msg), SUBJECT);
    let _ = std::fs::remove_dir_all(dir);
}

/// The windows of their own as the desktop draws them: each in a pass of its own within the main
/// window's (on this test's thread alone). What's given is the next window pass's input; what
/// each window told a screen reader is kept, by window.
#[derive(Default)]
pub(in crate::tests) struct Desktop {
    events: Vec<Event>,
    time: Option<f64>,
    drawn: Vec<(egui::ViewportId, Vec<(String, egui::Pos2)>)>,
    /// The plain texts (labels) the last window drawn told, not to click.
    pub(in crate::tests) said: Vec<String>,
}

pub(in crate::tests) fn desktop() -> (egui::Context, Rc<RefCell<Desktop>>) {
    let shared = Rc::new(RefCell::new(Desktop::default()));
    let seen = shared.clone();
    egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
        let id = viewport.ids.this;
        let (events, time) = {
            let mut d = seen.borrow_mut();
            (std::mem::take(&mut d.events), d.time)
        };
        let input = RawInput {
            viewport_id: id,
            viewports: std::iter::once((id, egui::ViewportInfo::default())).collect(),
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(940.0, 740.0))),
            events,
            time,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
        out.textures_delta.clear();
        let nodes = out.platform_output.accesskit_update.iter().flat_map(|u| u.nodes.iter());
        seen.borrow_mut().said = nodes.filter_map(|(_, n)| n.value().map(str::to_string)).collect();
        seen.borrow_mut().drawn.push((id, names(&out)));
    });
    let ctx = egui::Context::default();
    ctx.set_embed_viewports(false);
    ctx.enable_accesskit();
    (ctx, shared)
}

/// A main pass in which the message's window is given `events`: the windows drawn, each with
/// what it told.
pub(in crate::tests) fn in_window(
    ctx: &egui::Context,
    a: &mut MailApp,
    d: &Rc<RefCell<Desktop>>,
    events: Vec<Event>,
) -> Vec<(egui::ViewportId, Vec<(String, egui::Pos2)>)> {
    d.borrow_mut().events = events;
    d.borrow_mut().drawn.clear();
    pass(ctx, a, vec![]);
    std::mem::take(&mut d.borrow_mut().drawn)
}

/// What window `id` told in `drawn`.
pub(in crate::tests) fn told_in(drawn: &[(egui::ViewportId, Vec<(String, egui::Pos2)>)], id: egui::ViewportId) -> Vec<(String, egui::Pos2)> {
    drawn.iter().find(|(v, _)| *v == id).map(|(_, t)| t.clone()).unwrap_or_default()
}

/// A click at `pos` in the message's window: the pointer coming, the button down, then up.
pub(in crate::tests) fn click_in(ctx: &egui::Context, a: &mut MailApp, d: &Rc<RefCell<Desktop>>, pos: egui::Pos2) {
    let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    in_window(ctx, a, d, vec![Event::PointerMoved(pos)]);
    in_window(ctx, a, d, vec![press(true)]);
    in_window(ctx, a, d, vec![press(false)]);
}

/// The first message in a window of its own, drawn; its window and its pencil.
fn popped_out(a: &mut MailApp, ctx: &egui::Context, d: &Rc<RefCell<Desktop>>) -> (MessageKey, egui::ViewportId, egui::Pos2) {
    let key = a.session.row_keys()[0].clone();
    a.run("message.popOut", json!({"key": key.to_id()}));
    let window = egui::ViewportId::from_hash_of(("message-window", key.to_id()));
    for _ in 0..3 {
        in_window(ctx, a, d, vec![]);
    }
    let drawn = in_window(ctx, a, d, vec![]);
    let pencil = at(&told_in(&drawn, window), "Edit subject").unwrap_or_else(|| panic!("a pencil beside the subject: {drawn:?}"));
    (key, window, pencil)
}

#[test]
fn the_subject_is_edited_in_the_messages_window() {
    let (mut a, dir) = app("window-edit-subject");
    let (ctx, d) = desktop();
    let (msg, window, pencil) = popped_out(&mut a, &ctx, &d);
    let was = subject_of(&a, &msg);
    click_in(&ctx, &mut a, &d, pencil);
    let drawn = in_window(&ctx, &mut a, &d, vec![]);
    assert!(at(&told_in(&drawn, window), "Subject").is_some(), "the subject made a box");
    let open = |a: &MailApp, k: &MessageKey| a.session.windows.iter().any(|w| w.key == *k);

    // Escape: the subject as it was, the window still open.
    in_window(&ctx, &mut a, &d, vec![Event::Text("Not this".into())]);
    in_window(&ctx, &mut a, &d, vec![key(Key::Escape, Modifiers::NONE)]);
    let drawn = in_window(&ctx, &mut a, &d, vec![]);
    assert!(open(&a, &msg), "Escape in the box closed the window");
    assert_eq!(subject_of(&a, &msg), was);
    assert!(at(&told_in(&drawn, window), "Subject").is_none(), "the box gone");

    // Typed and Enter: kept.
    click_in(&ctx, &mut a, &d, pencil);
    in_window(&ctx, &mut a, &d, vec![]);
    in_window(&ctx, &mut a, &d, vec![Event::Text("Filed: done".into())]);
    in_window(&ctx, &mut a, &d, vec![key(Key::Enter, Modifiers::NONE)]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert_eq!(subject_of(&a, &msg), "Filed: done");
    assert!(open(&a, &msg));

    // Ctrl+Z (Cmd+Z) there puts the old one back, as in the main window; the window stays.
    in_window(&ctx, &mut a, &d, vec![key(Key::Z, Modifiers::COMMAND)]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert_eq!(subject_of(&a, &msg), was, "undone in the message's window");
    assert!(open(&a, &msg));

    // Replaced on the server by a copy under another key: the same window shows it.
    let to = MessageKey { uid: msg.uid + 10_000, ..msg.clone() };
    a.session.apply(MailEvent::Replaced { from: msg.clone(), to: to.clone(), kept: None });
    let drawn = in_window(&ctx, &mut a, &d, vec![]);
    assert!(open(&a, &to), "the window's message followed");
    assert!(drawn.iter().any(|(v, _)| *v == window), "in the same window: {:?}", drawn.iter().map(|(v, _)| *v).collect::<Vec<_>>());
    let new = egui::ViewportId::from_hash_of(("message-window", to.to_id()));
    assert!(!drawn.iter().any(|(v, _)| *v == new), "not a new one");
    // Its pencil, in that window, makes the copy's subject a box.
    let pencil = at(&told_in(&drawn, window), "Edit subject").expect("the pencil, in the same window");
    click_in(&ctx, &mut a, &d, pencil);
    let drawn = in_window(&ctx, &mut a, &d, vec![]);
    assert!(at(&told_in(&drawn, window), "Subject").is_some(), "the copy's subject made a box");
    assert!(crate::reading::subject_box_holds(&ctx, true, &to));
    let _ = std::fs::remove_dir_all(dir);
}

/// Escape in the box puts the box away, not the window; Escape again closes the window. The
/// window's own keys (Delete) are the box's while it's typed in.
#[test]
fn the_windows_keys_wait_for_the_subject_box() {
    let (mut a, dir) = app("window-edit-subject-keys");
    let (ctx, d) = desktop();
    let (msg, window, pencil) = popped_out(&mut a, &ctx, &d);
    let was = subject_of(&a, &msg);
    click_in(&ctx, &mut a, &d, pencil);
    in_window(&ctx, &mut a, &d, vec![]);
    in_window(&ctx, &mut a, &d, vec![Event::Text("Half typed".into())]);
    let shown = |a: &MailApp| a.session.windows.iter().map(|w| w.key.clone()).collect::<Vec<_>>();
    in_window(&ctx, &mut a, &d, vec![key(Key::Delete, Modifiers::NONE)]);
    assert_eq!(shown(&a), std::slice::from_ref(&msg), "Delete in the box isn't the message's");
    in_window(&ctx, &mut a, &d, vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(shown(&a), std::slice::from_ref(&msg), "Escape put the box away, not the window");
    let drawn = in_window(&ctx, &mut a, &d, vec![]);
    assert!(at(&told_in(&drawn, window), "Subject").is_none(), "the box gone");
    in_window(&ctx, &mut a, &d, vec![key(Key::Escape, Modifiers::NONE)]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert!(shown(&a).is_empty(), "Escape again closed the window: {:?}", shown(&a));
    assert_eq!(a.session.summary(&msg).map(|m| m.subject.clone()), Some(was), "nothing changed");
    let _ = std::fs::remove_dir_all(dir);
}

/// A subject box drawn without the keyboard, none asked for (left behind): put away, so Escape
/// closes the window.
#[test]
fn a_subject_box_left_behind_is_put_away() {
    let (mut a, dir) = app("window-edit-subject-left");
    let (ctx, d) = desktop();
    let (msg, window, _) = popped_out(&mut a, &ctx, &d);
    ctx.data_mut(|m| m.insert_temp(crate::reading::subject_edit_id(true, &msg), ("Left".to_string(), false)));
    in_window(&ctx, &mut a, &d, vec![]);
    let drawn = in_window(&ctx, &mut a, &d, vec![]);
    assert!(at(&told_in(&drawn, window), "Subject").is_none(), "the box put away");
    in_window(&ctx, &mut a, &d, vec![key_event(Key::Escape)]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert!(a.session.windows.is_empty(), "Escape closed the window");
    let _ = std::fs::remove_dir_all(dir);
}

fn key_event(k: Key) -> Event {
    key(k, Modifiers::NONE)
}

/// Ctrl+Z in the subject box undoes what was typed there: the subject kept and Quatrelle's Undo
/// are left alone (a subject changed before stays changed).
#[test]
fn ctrl_z_in_the_subject_box_is_the_boxs() {
    let (mut a, dir) = app("window-edit-subject-undo-typing");
    let (ctx, d) = desktop();
    let msg = a.session.row_keys()[0].clone();
    // A subject changed before: Undo would put it back.
    a.run("mail.editSubject", json!({"key": msg.to_id(), "subject": "Kept"}));
    let undos = a.session.undo.len();
    d.borrow_mut().time = Some(1.0);
    let (_, _, pencil) = popped_out(&mut a, &ctx, &d);
    click_in(&ctx, &mut a, &d, pencil);
    in_window(&ctx, &mut a, &d, vec![]);
    // egui's undo in a text box groups what's typed by time.
    d.borrow_mut().time = Some(5.0);
    in_window(&ctx, &mut a, &d, vec![Event::Text("Typed".into())]);
    let typed = || ctx.data(|m| m.get_temp::<(String, bool)>(crate::reading::subject_edit_id(true, &msg))).map(|(t, _)| t);
    assert_eq!(typed().as_deref(), Some("Typed"));
    d.borrow_mut().time = Some(10.0);
    in_window(&ctx, &mut a, &d, vec![key(Key::Z, Modifiers::COMMAND)]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert_eq!(typed().as_deref(), Some("Kept"), "the typing undone in the box");
    assert_eq!(subject_of(&a, &msg), "Kept", "the subject kept");
    assert_eq!(a.session.undo.len(), undos, "Quatrelle's Undo left alone");
    let _ = std::fs::remove_dir_all(dir);
}

/// The subject box takes no more than a subject keeps (`mime::SUBJECT_MAX` characters).
#[test]
fn the_subject_box_stops_at_a_subjects_length() {
    let (mut a, dir) = app("window-edit-subject-long");
    let (ctx, d) = desktop();
    let (msg, _, pencil) = popped_out(&mut a, &ctx, &d);
    click_in(&ctx, &mut a, &d, pencil);
    in_window(&ctx, &mut a, &d, vec![]);
    let long = "y".repeat(quatrelle_engine::mime::SUBJECT_MAX + 100);
    in_window(&ctx, &mut a, &d, vec![Event::Text(long)]);
    let typed = ctx.data(|m| m.get_temp::<(String, bool)>(crate::reading::subject_edit_id(true, &msg))).map(|(t, _)| t).unwrap_or_default();
    assert_eq!(typed.chars().count(), quatrelle_engine::mime::SUBJECT_MAX);
    let _ = std::fs::remove_dir_all(dir);
}

/// Enter while an input method is composing (Japanese, Chinese, Korean…) is the input method's: it
/// ends the composition, and the box stays, with nothing changed. Enter after that keeps the
/// subject.
#[test]
fn enter_while_composing_is_the_input_methods() {
    let (mut a, dir) = app("window-edit-subject-ime");
    let (ctx, d) = desktop();
    let (msg, _, pencil) = popped_out(&mut a, &ctx, &d);
    let was = subject_of(&a, &msg);
    click_in(&ctx, &mut a, &d, pencil);
    in_window(&ctx, &mut a, &d, vec![]);
    let preedit = |text: &str| Event::Ime(egui::ImeEvent::Preedit { text: text.into(), active_range_chars: None });
    in_window(&ctx, &mut a, &d, vec![preedit("\u{304b}")]);
    in_window(&ctx, &mut a, &d, vec![preedit("\u{4fa1}")]);
    // The input method's Enter: its key, then (some integrations) the commit in the next pass.
    in_window(&ctx, &mut a, &d, vec![key_event(Key::Enter)]);
    in_window(&ctx, &mut a, &d, vec![Event::Ime(egui::ImeEvent::Commit("\u{4fa1}".into()))]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert_eq!(subject_of(&a, &msg), was, "nothing kept while composing");
    let typed = || ctx.data(|m| m.get_temp::<(String, bool)>(crate::reading::subject_edit_id(true, &msg))).map(|(t, _)| t);
    assert_eq!(typed().as_deref(), Some("\u{4fa1}"), "the box stays, with what was composed");
    in_window(&ctx, &mut a, &d, vec![key_event(Key::Enter)]);
    in_window(&ctx, &mut a, &d, vec![]);
    assert_eq!(subject_of(&a, &msg), "\u{4fa1}", "Enter then keeps it");
    let _ = std::fs::remove_dir_all(dir);
}
