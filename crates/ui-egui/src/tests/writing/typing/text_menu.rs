// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Cut, Copy, Paste and Select all on a right-click in any text box (the search box,
//! a dialog's field, the subject), as the message's own text menu writes them.

use super::*;

/// The text boxes drawn in the last pass: their ids and rects.
fn text_boxes(ctx: &egui::Context) -> Vec<(egui::Id, egui::Rect)> {
    // The ids and rects first (the state is read outside: `viewport` holds the context's lock).
    let drawn: Vec<(egui::Id, egui::Rect)> = ctx.viewport(|v| {
        let mut out = Vec::new();
        for (_, rects) in v.prev_pass.widgets.layers() {
            for w in rects {
                if w.enabled {
                    out.push((w.id, w.interact_rect));
                }
            }
        }
        out
    });
    drawn.into_iter().filter(|(id, _)| egui::text_edit::TextEditState::load(ctx, *id).is_some()).collect()
}

/// A frame of the app, and its output.
fn run(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> egui::FullOutput {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out
}

/// The clickable controls a frame drew, as a screen reader names them: label, greyed out or not,
/// and where.
fn clickables(out: &egui::FullOutput) -> Vec<(String, bool, egui::Rect)> {
    use egui::accesskit::{Action, Role};
    let Some(tree) = &out.platform_output.accesskit_update else { return Vec::new() };
    tree.nodes
        .iter()
        .filter(|(_, n)| n.supports_action(Action::Click) && n.role() == Role::Button)
        .filter_map(|(_, n)| {
            let label = n.label().filter(|l| !l.trim().is_empty()).map(str::to_string).or_else(|| n.value().map(str::to_string))?;
            let b = n.bounds()?;
            let rect = egui::Rect::from_min_size(egui::Pos2::new(b.x0 as f32, b.y0 as f32), egui::vec2((b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32));
            Some((label, n.is_disabled(), rect))
        })
        .collect()
}

/// A right-click on the search box offers Cut, Copy, Paste and Select all, with their keys; Copy
/// asks the window for it, and the box keeps its text.
#[test]
fn a_right_click_on_the_search_box_offers_the_edit_items() {
    let (mut a, dir) = app("text-box-menu");
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    a.ui.search_text = "budget".into();
    run(&ctx, &mut a, vec![]);
    run(&ctx, &mut a, vec![]);
    let boxes = text_boxes(&ctx);
    assert!(!boxes.is_empty(), "a text box is drawn");
    let (search, rect) = boxes[0];
    // Focus the box and select its text, as clicks and keys would.
    ctx.memory_mut(|m| m.request_focus(search));
    run(&ctx, &mut a, vec![]);
    {
        let mut state = egui::text_edit::TextEditState::load(&ctx, search).unwrap();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str("budget")));
        state.store(&ctx, search);
    }
    run(&ctx, &mut a, vec![]);
    // Right-click in the box; the menu shows from the next frame.
    let right = |pressed| Event::PointerButton { pos: rect.center(), button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    run(&ctx, &mut a, vec![Event::PointerMoved(rect.center())]);
    run(&ctx, &mut a, vec![right(true), right(false)]);
    let out = run(&ctx, &mut a, vec![]);
    let items = clickables(&out);
    for item in ["Cut Ctrl+X", "Copy Ctrl+C", "Paste Ctrl+V", "Select all Ctrl+A"] {
        assert!(items.iter().any(|(l, _, _)| l == item), "{item} in {items:?}");
    }
    // Copy from the menu: the box gets the keyboard back, the menu closes, its text stays.
    let copy = items.iter().find(|(l, _, _)| l == "Copy Ctrl+C").unwrap().2.center();
    let click = |pressed| Event::PointerButton { pos: copy, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(&ctx, &mut a, vec![Event::PointerMoved(copy)]);
    run(&ctx, &mut a, vec![click(true), click(false)]);
    let out = run(&ctx, &mut a, vec![]);
    assert_eq!(ctx.memory(|m| m.focused()), Some(search), "the box gets the keyboard back");
    assert!(!clickables(&out).iter().any(|(l, _, _)| l == "Copy Ctrl+C"), "the menu closed");
    assert_eq!(a.ui.search_text, "budget", "the selection was kept for the copy");
    let _ = std::fs::remove_dir_all(dir);
}

/// A password field's menu offers Paste and Select all, never Cut or Copy, its text selected or
/// not; a field beside it offers them for what's selected.
#[test]
fn a_password_is_never_cut_or_copied() {
    // Each field in its own context, so the first field's menu is closed before the second's.
    for (password, copies) in [(false, true), (true, false)] {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let (mut text, mut secret) = ("hello world".to_string(), "hunter2".to_string());
        let (text_id, secret_id) = (egui::Id::unique("text"), egui::Id::unique("secret"));
        let id = if password { secret_id } else { text_id };
        let mut run = |events: Vec<Event>| -> Vec<(String, bool)> {
            let input =
                RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                ui.add(egui::TextEdit::singleline(&mut text).id(text_id));
                ui.add(egui::TextEdit::singleline(&mut secret).id(secret_id).password(password));
                crate::app::text_box_menu(ui.ctx());
            });
            out.textures_delta.clear();
            clickables(&out).into_iter().map(|(l, d, _)| (l, d)).collect()
        };
        run(vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        run(vec![]);
        let mut state = egui::text_edit::TextEditState::load(&ctx, id).unwrap();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(5))));
        state.store(&ctx, id);
        run(vec![]);
        let rect = ctx.read_response(id).unwrap().rect;
        let right =
            |pressed| Event::PointerButton { pos: rect.center(), button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        run(vec![Event::PointerMoved(rect.center())]);
        run(vec![right(true), right(false)]);
        let items = run(vec![]);
        let cut = items.iter().find(|(l, _)| l.starts_with("Cut"));
        let copy = items.iter().find(|(l, _)| l.starts_with("Copy"));
        let paste = items.iter().find(|(l, _)| l.starts_with("Paste"));
        let all = items.iter().find(|(l, _)| l.starts_with("Select all"));
        assert!(paste.is_some() && all.is_some(), "{items:?}");
        match copies {
            true => {
                assert!(cut.is_some_and(|(_, d)| !d) && copy.is_some_and(|(_, d)| !d), "{items:?}");
            }
            false => {
                assert!(cut.is_some_and(|(_, d)| *d) && copy.is_some_and(|(_, d)| *d), "greyed out: {items:?}");
            }
        }
    }
}

/// Paste from the right-click menu asks the window for the clipboard, and what it reads lands in
/// the box, replacing the selection (end to end).
#[test]
fn a_paste_from_the_menu_inserts_what_the_clipboard_reads() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut text = "hello".to_string();
    let id = egui::Id::unique("text");
    fn run(ctx: &egui::Context, text: &mut String, id: egui::Id, events: Vec<Event>) -> egui::FullOutput {
        let input =
            RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0))), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            ui.add(egui::TextEdit::singleline(text).id(id));
            crate::app::text_box_menu(ui.ctx());
        });
        out.textures_delta.clear();
        out
    }
    run(&ctx, &mut text, id, vec![]);
    ctx.memory_mut(|m| m.request_focus(id));
    run(&ctx, &mut text, id, vec![]);
    {
        let mut state = egui::text_edit::TextEditState::load(&ctx, id).unwrap();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::select_all_str("hello")));
        state.store(&ctx, id);
    }
    run(&ctx, &mut text, id, vec![]);
    let rect = ctx.read_response(id).unwrap().rect;
    let right = |pressed| Event::PointerButton { pos: rect.center(), button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    run(&ctx, &mut text, id, vec![Event::PointerMoved(rect.center())]);
    run(&ctx, &mut text, id, vec![right(true), right(false)]);
    let out = run(&ctx, &mut text, id, vec![]);
    let paste = clickables(&out).into_iter().find(|(l, _, _)| l.starts_with("Paste")).expect("Paste in the menu").2.center();
    let click = |pressed| Event::PointerButton { pos: paste, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    run(&ctx, &mut text, id, vec![Event::PointerMoved(paste)]);
    run(&ctx, &mut text, id, vec![click(true), click(false)]);
    assert_eq!(ctx.memory(|m| m.focused()), Some(id), "the box gets the keyboard back for the paste");
    // The window reads the clipboard (RequestPaste, as Ctrl+V) and answers with a Paste event;
    // the box inserts it where its cursor is, replacing the selection.
    run(&ctx, &mut text, id, vec![egui::Event::Paste("pasted text".to_string())]);
    assert_eq!(text, "pasted text");
}
