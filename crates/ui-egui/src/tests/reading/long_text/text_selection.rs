// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A message's text selected as one text (adapted from upstream 0eeb5d6a and eb02aee6): Ctrl+A
//! takes all of it, Shift with the arrows goes from line to line, and a drag past the view's edge
//! scrolls on (in the reading pane and in a message's own window). Here, under the long text's
//! tests, for their `click` and `copied`. The fork's: what's drawn is read from the frame's
//! shapes, not from the selection's own state, and a message whose text came first selects too.

use super::*;

/// Formatted mail of every kind of block: paragraphs, bold words, a quote, a table's cells side
/// by side, a right-to-left line and a link.
fn mixed() -> Vec<u8> {
    let html = "<html><body><p>First paragraph with <b>bold words</b> in it.</p>\
        <blockquote>Quoted line one<br>Quoted line two</blockquote>\
        <table><tr><td>Left cell</td><td>Right cell</td></tr></table>\
        <p dir=rtl>\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}</p>\
        <p>Last paragraph, <a href=\"https://example.com/x\">a link</a> at its end.</p></body></html>";
    html_message(html)
}

fn html_message(html: &str) -> Vec<u8> {
    format!("From: Sam <sam@studio.example>\r\nSubject: Words\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n").into_bytes()
}

/// `n` lines, each a block of its own.
fn lines(n: usize) -> Vec<u8> {
    let body: String = (0..n).map(|i| format!("<div>Line {i:03} of the message.</div>")).collect();
    html_message(&format!("<html><body>{body}</body></html>"))
}

/// `raw` as the first message's, opened in the reading pane.
fn open(a: &mut MailApp, ctx: &egui::Context, raw: Vec<u8>) {
    frame(ctx, a, vec![]);
    let key = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.session.open_message(&key);
    a.session.apply(MailEvent::Body { key, raw });
    for _ in 0..30 {
        frame(ctx, a, vec![]);
    }
}

/// A frame with `events`, and the text it drew, the last drawn last (on top): each piece's text,
/// where it is, and the view it's clipped to.
fn texts(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<(String, egui::Rect, egui::Rect)> {
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    out.shapes
        .into_iter()
        .filter_map(|c| match c.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()), c.clip_rect)),
            _ => None,
        })
        .collect()
}

/// Where the piece of text that starts with `starts` is drawn (the one on top), and the view
/// it's in.
fn drawn(ctx: &egui::Context, a: &mut MailApp, starts: &str) -> (egui::Rect, egui::Rect) {
    let all = texts(ctx, a, vec![]);
    let found = all.iter().rev().find(|(t, _, _)| t.starts_with(starts)).map(|(_, r, c)| (*r, *c));
    found.unwrap_or_else(|| panic!("{starts:?} not drawn: {:?}", all.iter().map(|(t, _, _)| t).collect::<Vec<_>>()))
}

/// The first of the numbered lines (`Line 007 …`) in view right of `left` (the message's text,
/// not the list's previews).
fn first_shown(ctx: &egui::Context, a: &mut MailApp, left: f32) -> usize {
    let all = texts(ctx, a, vec![]);
    let number = |t: &str| t.strip_prefix("Line ").and_then(|t| t.get(..3)).and_then(|n| n.parse::<usize>().ok());
    all.iter().filter(|(_, r, c)| r.left() >= left - 1.0 && r.intersects(*c)).filter_map(|(t, _, _)| number(t)).min().expect("a line in view")
}

/// The positions of `what` in `text`, which must all be there.
fn order_of(text: &str, what: &[&str]) -> Vec<usize> {
    what.iter().map(|w| text.find(w).unwrap_or_else(|| panic!("{w:?} not in {text:?}"))).collect()
}

fn button(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn wheel_lines(lines: f32) -> Event {
    Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, lines),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
    }
}

/// Ctrl+A in the text of a message selects all of it, every block it's drawn as (it took the
/// paragraph under the selection), and a copy has it in order; the message list's selection is
/// left alone.
#[test]
fn ctrl_a_selects_the_whole_message_and_copies_it_in_order() {
    let (mut a, dir) = app("select-all-blocks");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, mixed());
    let (first, _) = drawn(&ctx, &mut a, "First paragraph");
    click(&ctx, &mut a, first.left_top() + egui::vec2(4.0, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    assert_eq!(a.session.selection.len(), 1, "the list's selection is as it was");
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    let at = order_of(
        &got,
        &[
            "First paragraph with bold words in it.",
            "Quoted line one",
            "Quoted line two",
            "Left cell",
            "Right cell",
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}",
            "Last paragraph, a link at its end.",
        ],
    );
    assert!(at.windows(2).all(|w| w[0] < w[1]), "in reading order: {got:?}");
    assert!(got.contains("in it.\n"), "a line break between blocks: {got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A table copied goes into a spreadsheet as it was (#393): a cell to a tab and a row to a line,
/// as a browser copies one, an empty cell keeping its column. Each cell was a line of its own,
/// pasted into Excel one under another.
#[test]
fn a_table_is_copied_a_row_to_a_line_and_a_cell_to_a_tab() {
    let (mut a, dir) = app("select-table-copy");
    let ctx = egui::Context::default();
    let html = "<html><body><p>Our figures:</p><table border=1><tr><td>a</td><td>b</td><td>c</td></tr>\
        <tr><td>1</td><td></td><td>3</td></tr><tr><td>5</td><td>6</td><td>7</td></tr></table><p>Thanks</p></body></html>";
    open(&mut a, &ctx, html_message(html));
    let (area, _) = drawn(&ctx, &mut a, "Our figures:");
    click(&ctx, &mut a, area.left_top() + egui::vec2(4.0, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.contains("Our figures:\na\tb\tc\n1\t\t3\n5\t6\t7\nThanks"), "{got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The tabs a table's empty cells keep stay in the table: what follows a table whose last cell
/// is empty starts a line, not a column beside it. A table in a cell keeps the outer table's
/// columns: one tab before the next cell whatever the inner one's ended with, and one before
/// what the inner table starts with.
#[test]
fn a_tables_empty_last_cell_leaves_no_tab_after_it() {
    let (mut a, dir) = app("select-table-tabs");
    let ctx = egui::Context::default();
    let html = "<html><body><p>Our figures:</p><table border=1><tr><td>Apple</td><td></td></tr></table><p>Banana after</p>\
        <table border=1><tr><td><table border=1><tr><td>inner</td><td></td></tr></table></td><td>outer</td></tr></table>\
        <table border=1><tr><td>left</td><td><table border=1><tr><td>nested</td></tr></table></td></tr></table><p>Thanks</p></body></html>";
    open(&mut a, &ctx, html_message(html));
    let (area, _) = drawn(&ctx, &mut a, "Our figures:");
    click(&ctx, &mut a, area.left_top() + egui::vec2(4.0, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    let between = |from: &str, to: &str| got.split_once(from).and_then(|(_, rest)| rest.split_once(to)).map(|(gap, _)| gap.to_string());
    assert_eq!(between("Apple", "Banana after").as_deref(), Some("\n"), "a line after the table: {got:?}");
    assert_eq!(between("inner", "outer").as_deref(), Some("\t"), "one tab to the outer table's next cell: {got:?}");
    assert_eq!(between("left", "nested").as_deref(), Some("\t"), "the cell's tab, the inner table in it: {got:?}");
    assert_eq!(between("nested", "Thanks").as_deref(), Some("\n"), "{got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// With the message list clicked after the text, Ctrl+A is the list's again: every message.
#[test]
fn ctrl_a_in_the_message_list_still_selects_its_messages() {
    let (mut a, dir) = app("select-all-list");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, mixed());
    let (first, _) = drawn(&ctx, &mut a, "First paragraph");
    click(&ctx, &mut a, first.left_top() + egui::vec2(4.0, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    assert_eq!(a.session.selection.len(), 1);
    // A press on the list's empty end (below its rows) gives it the keyboard back.
    let list = egui::pos2(first.left() - 150.0, 760.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(list), button(list, true)]);
    frame(&ctx, &mut a, vec![button(list, false)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]);
    assert!(got.as_deref().is_none_or(|t| !t.contains("Last paragraph")), "the text lets go: {got:?}");
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.selection.len() > 1, "{} selected", a.session.selection.len());
    let _ = std::fs::remove_dir_all(dir);
}

/// Shift with the arrows, End and Ctrl+End goes on across lines (each a block of its own, where
/// it stopped at the block's edge), and the message list doesn't move.
#[test]
fn shift_and_the_arrows_select_across_lines() {
    let (mut a, dir) = app("select-shift-arrows");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(40));
    let open_key = a.session.reading.as_ref().map(|r| r.key.clone());
    let (first, _) = drawn(&ctx, &mut a, "Line 000");
    click(&ctx, &mut a, first.left_top() + egui::vec2(0.5, 8.0), Modifiers::NONE);
    let shift = |k| key(k, Modifiers::SHIFT);
    frame(&ctx, &mut a, vec![shift(Key::ArrowDown), shift(Key::ArrowDown), shift(Key::End)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "Line 000 of the message.\nLine 001 of the message.\nLine 002 of the message.");
    // On over the line's end: into the next line.
    frame(&ctx, &mut a, vec![shift(Key::ArrowRight), shift(Key::ArrowRight)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.ends_with("message.\nL"), "{got:?}");
    // Back with Shift+Left, a word at a time with Ctrl, past the line's start.
    let word = Modifiers { shift: true, ctrl: true, command: true, ..Modifiers::NONE };
    frame(&ctx, &mut a, vec![shift(Key::ArrowLeft), shift(Key::ArrowLeft), key(Key::ArrowLeft, word)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.ends_with("Line 002 of the "), "{got:?}");
    // Ctrl+Shift+End: to the end of the message.
    frame(&ctx, &mut a, vec![key(Key::End, word)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.starts_with("Line 000") && got.ends_with("Line 039 of the message."), "{got:?}");
    assert_eq!(a.session.selection.len(), 1, "the list's selection is as it was");
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), open_key, "the same message is open");
    let _ = std::fs::remove_dir_all(dir);
}

/// Shift+Up from below goes back a line, and Shift+click moves the end to the line clicked.
#[test]
fn shift_up_and_shift_click_move_the_end() {
    let (mut a, dir) = app("select-shift-up");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(20));
    let (fourth, _) = drawn(&ctx, &mut a, "Line 003");
    let (seventh, _) = drawn(&ctx, &mut a, "Line 006");
    // At the start of the fourth line, then Shift+Up twice: the second and third lines.
    click(&ctx, &mut a, fourth.left_top() + egui::vec2(0.5, 6.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::ArrowUp, Modifiers::SHIFT), key(Key::ArrowUp, Modifiers::SHIFT)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "Line 001 of the message.\nLine 002 of the message.\n");
    click(&ctx, &mut a, seventh.left_top() + egui::vec2(0.5, 6.0), Modifiers::SHIFT);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "Line 003 of the message.\nLine 004 of the message.\nLine 005 of the message.\n");
    let _ = std::fs::remove_dir_all(dir);
}

/// A drag held below the reading pane scrolls the message on, and the selection grows with it
/// to lines that weren't in view (it stopped at the view's edge).
#[test]
fn a_drag_past_the_bottom_scrolls_and_keeps_selecting() {
    let (mut a, dir) = app("select-drag-scroll");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(200));
    let (first, _) = drawn(&ctx, &mut a, "Line 000");
    let start = first.left_top() + egui::vec2(0.5, 8.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(start)]);
    frame(&ctx, &mut a, vec![button(start, true)]);
    let below = egui::pos2(start.x + 40.0, 860.0);
    for _ in 0..40 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(below)]);
    }
    let moved = first_shown(&ctx, &mut a, first.left());
    assert!(moved > 20, "scrolled: line {moved} first in view");
    let held = copied(&ctx, &mut a, vec![Event::PointerMoved(below), Event::Copy]).expect("copied");
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(below)]);
    }
    let more = copied(&ctx, &mut a, vec![Event::PointerMoved(below), Event::Copy]).expect("copied");
    assert!(more.len() > held.len(), "the pointer still, it grows: {} then {}", held.len(), more.len());
    frame(&ctx, &mut a, vec![button(below, false)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.starts_with("Line 000") && got.contains("Line 060"), "{} lines", got.lines().count());
    // From a line in view up past the window's top: it scrolls back, selecting lines above.
    let moved = first_shown(&ctx, &mut a, first.left());
    let mid = egui::pos2(start.x + 40.0, 500.0);
    let above = egui::pos2(start.x + 40.0, -60.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(mid), button(mid, true)]);
    for _ in 0..40 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(above)]);
    }
    let back = first_shown(&ctx, &mut a, first.left());
    assert!(back + 20 < moved, "scrolled back: line {back} first in view, from {moved}");
    frame(&ctx, &mut a, vec![button(above, false)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.lines().count() > 30, "{got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The message `lines(12)` popped out into its own window (drawn inside the main one here, over
/// it, without a native backend).
fn pop_out(a: &mut MailApp, ctx: &egui::Context) {
    open(a, ctx, lines(12));
    let k = a.session.reading.as_ref().map(|r| r.key.clone()).unwrap();
    let parsed = a.session.reading.as_ref().and_then(|r| r.parsed.clone());
    a.run("message.popOut", json!({"key": k.to_id()}));
    // The window shows the message as the reading pane has it (the store has the sample's).
    a.session.windows.iter_mut().for_each(|w| w.parsed = parsed.clone());
    for _ in 0..10 {
        frame(ctx, a, vec![]);
    }
}

/// In a message's own window: Shift with the arrows and Ctrl+A select its text as in the reading
/// pane, and the copy is its text.
#[test]
fn a_message_window_selects_its_text_the_same_way() {
    let (mut a, dir) = app("select-window");
    let ctx = egui::Context::default();
    pop_out(&mut a, &ctx);
    // The window's, drawn over the reading pane's.
    let (first, _) = drawn(&ctx, &mut a, "Line 000");
    click(&ctx, &mut a, first.left_top() + egui::vec2(0.5, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::SHIFT), key(Key::End, Modifiers::SHIFT)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "Line 000 of the message.\nLine 001 of the message.");
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.starts_with("Line 000") && got.ends_with("Line 011 of the message."), "{got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A plain message, and one in Hebrew: Ctrl+A copies the text as written, every line.
#[test]
fn ctrl_a_takes_a_plain_message_whole_in_either_direction() {
    for (body, starts) in [
        ("Dear Riley,\n\nThe cut is ready.\nSee you Tuesday.\n", "Dear Riley"),
        ("\u{5e9}\u{5dc}\u{5d5}\u{5dd},\n\n\u{5d4}\u{5d2}\u{5e8}\u{5e1}\u{5d4} \u{5de}\u{5d5}\u{5db}\u{5e0}\u{5d4}.\n", "\u{5e9}"),
    ] {
        let (mut a, dir) = app("select-plain");
        let ctx = egui::Context::default();
        let d = quatrelle_engine::mime::Draft { subject: "Plain".into(), body: body.into(), ..Default::default() };
        let from = quatrelle_engine::model::EmailAddress::new("Sam", "sam@studio.example");
        open(&mut a, &ctx, quatrelle_engine::mime::build(&d, &from, NOW, "<plain@x>").unwrap());
        let text = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.text.clone()).unwrap();
        let (area, _) = drawn(&ctx, &mut a, starts);
        click(&ctx, &mut a, area.center_top() + egui::vec2(0.0, 6.0), Modifiers::NONE);
        frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
        assert_eq!(a.session.selection.len(), 1, "the list's selection is as it was");
        let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
        assert_eq!(got, text);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Right-to-left mail is selected with the pointer as it reads (gaps n° 24): dragged from its
/// start, against the right edge, to its end on the left, it copies as written.
#[test]
fn a_hebrew_line_is_selected_with_the_pointer() {
    let (mut a, dir) = app("select-hebrew");
    let ctx = egui::Context::default();
    let line = "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5e2}\u{5d5}\u{5dc}\u{5dd}";
    let d = quatrelle_engine::mime::Draft { subject: "Plain".into(), body: format!("{line}\n"), ..Default::default() };
    let from = quatrelle_engine::model::EmailAddress::new("Sam", "sam@studio.example");
    open(&mut a, &ctx, quatrelle_engine::mime::build(&d, &from, NOW, "<hebrew@x>").unwrap());
    let (r, _) = drawn(&ctx, &mut a, "\u{5e9}");
    let (start, end) = (egui::pos2(r.right() - 0.5, r.top() + 8.0), egui::pos2(r.left() + 0.5, r.top() + 8.0));
    frame(&ctx, &mut a, vec![Event::PointerMoved(start)]);
    frame(&ctx, &mut a, vec![button(start, true)]);
    for k in 1..=4 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(start + (end - start) * (k as f32 / 4.0))]);
    }
    frame(&ctx, &mut a, vec![button(end, false)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got.trim_end(), line);
    let _ = std::fs::remove_dir_all(dir);
}

/// A message whose text came first (Exchange's, ahead of its attachments): its text selects as
/// any message's does.
#[test]
fn a_message_whose_text_came_first_selects_whole() {
    let (mut a, dir) = app("select-text-first");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    let key0 = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.session.store.as_ref().unwrap().remove_body(&key0);
    a.session.open_message(&key0);
    let d = quatrelle_engine::mime::Draft { subject: "Rushes".into(), body: "Here's the reel.\nThe cut is next.\n".into(), ..Default::default() };
    let from = quatrelle_engine::model::EmailAddress::new("Sam", "sam@studio.example");
    let file = quatrelle_engine::mime::PendingFile { name: "reel.mov".into(), mime: "video/quicktime".into(), size: 12 << 20, ..Default::default() };
    let raw = quatrelle_engine::mime::text_first(&d, &from, NOW, "<r@x>", &[file]).unwrap();
    a.session.apply(MailEvent::TextFirst { key: key0, raw });
    for _ in 0..30 {
        frame(&ctx, &mut a, vec![]);
    }
    assert!(a.session.reading.as_ref().is_some_and(|r| r.text_first), "only its text is here");
    let text = a.session.reading.as_ref().and_then(|r| r.parsed.as_ref()).map(|p| p.text.clone()).unwrap();
    let (area, _) = drawn(&ctx, &mut a, "Here's the reel");
    click(&ctx, &mut a, area.left_top() + egui::vec2(2.0, 6.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, text);
    // Shift+Down from the start: its first line, and on into the second.
    click(&ctx, &mut a, area.left_top() + egui::vec2(0.5, 6.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::SHIFT), key(Key::End, Modifiers::SHIFT)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "Here's the reel.\nThe cut is next.");
    assert_eq!(a.session.selection.len(), 1, "the list's selection is as it was");
    let _ = std::fs::remove_dir_all(dir);
}

/// The wheel turned while a selection is dragged scrolls the message, and the selection follows
/// the text that comes under the pointer.
#[test]
fn the_wheel_scrolls_while_a_selection_is_dragged() {
    let (mut a, dir) = app("select-drag-wheel");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(200));
    let (first, _) = drawn(&ctx, &mut a, "Line 000");
    let start = first.left_top() + egui::vec2(0.5, 8.0);
    let mid = egui::pos2(start.x + 40.0, 400.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(start)]);
    frame(&ctx, &mut a, vec![button(start, true)]);
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(mid)]);
    }
    let before = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    for _ in 0..20 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(mid), wheel_lines(-3.0)]);
    }
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(mid)]);
    }
    let moved = first_shown(&ctx, &mut a, first.left());
    assert!(moved > 8, "scrolled: line {moved} first in view");
    frame(&ctx, &mut a, vec![button(mid, false)]);
    let after = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(after.starts_with("Line 000") && after.lines().count() > before.lines().count() + 10, "{before:?} then {after:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The scroll bar beside the text drags the view, not a selection, and what was selected stays
/// selected (a press there let go of it).
#[test]
fn the_scroll_bar_scrolls_and_leaves_the_selection() {
    let (mut a, dir) = app("select-scroll-bar");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(200));
    let (first, view) = drawn(&ctx, &mut a, "Line 000");
    click(&ctx, &mut a, first.left_top() + egui::vec2(0.5, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::SHIFT), key(Key::End, Modifiers::SHIFT)]);
    let selected = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    // In a strip of its own right of the text, as the other panes' bars are.
    let solid = egui::style::ScrollStyle::solid();
    let bar = egui::pos2(view.right() + solid.bar_inner_margin + solid.bar_width / 2.0, view.top() + 40.0);
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(bar)]);
    }
    frame(&ctx, &mut a, vec![button(bar, true)]);
    for y in 1..=10 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(bar + egui::vec2(0.0, y as f32 * 20.0))]);
    }
    frame(&ctx, &mut a, vec![button(bar + egui::vec2(0.0, 200.0), false)]);
    let moved = first_shown(&ctx, &mut a, first.left());
    assert!(moved > 8, "the bar scrolled the message: line {moved} first in view");
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, selected);
    let _ = std::fs::remove_dir_all(dir);
}

/// Shift+End goes to the end of the line on the screen, past a bold word in it (it stopped at the
/// end of the words before the bold ones), and Shift+Home back to its start.
#[test]
fn shift_end_and_home_take_a_line_of_several_runs() {
    let (mut a, dir) = app("select-shift-end");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, mixed());
    let (first, _) = drawn(&ctx, &mut a, "First paragraph");
    let (last, _) = drawn(&ctx, &mut a, " in it.");
    click(&ctx, &mut a, first.left_top() + egui::vec2(0.5, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::End, Modifiers::SHIFT)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "First paragraph with bold words in it.");
    // From the line's end, Shift+Home: all of it again, the other way round.
    click(&ctx, &mut a, egui::pos2(last.right() - 0.5, first.top() + 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::Home, Modifiers::SHIFT)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "First paragraph with bold words in it.");
    let _ = std::fs::remove_dir_all(dir);
}

/// A press and the drag on from it arriving in one frame (a quick hand): the selection starts
/// where it was pressed, not where the pointer had got to.
#[test]
fn a_quick_drag_starts_where_it_was_pressed() {
    let (mut a, dir) = app("select-quick-drag");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(40));
    let (first, _) = drawn(&ctx, &mut a, "Line 000");
    let (third, _) = drawn(&ctx, &mut a, "Line 002");
    let start = first.left_top() + egui::vec2(0.5, 8.0);
    let to = third.left_top() + egui::vec2(0.5, 8.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(start), button(start, true), Event::PointerMoved(to)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(to), button(to, false)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert_eq!(got, "Line 000 of the message.\nLine 001 of the message.\n");
    let _ = std::fs::remove_dir_all(dir);
}

/// A drag held on the last line in view of the reading pane, short of its edge: the message
/// stays, and so does the selection (it scrolled within 30 points of the edge, the selection
/// running on under a still pointer).
#[test]
fn a_drag_held_on_the_last_line_in_view_stays() {
    let (mut a, dir) = app("select-drag-last-line");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(200));
    let (first, view) = drawn(&ctx, &mut a, "Line 000");
    let start = first.left_top() + egui::vec2(0.5, 8.0);
    let last = egui::pos2(start.x + 40.0, view.bottom() - 6.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(start)]);
    frame(&ctx, &mut a, vec![button(start, true)]);
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(last)]);
    }
    let held = copied(&ctx, &mut a, vec![Event::PointerMoved(last), Event::Copy]).expect("copied");
    for _ in 0..40 {
        frame(&ctx, &mut a, vec![Event::PointerMoved(last)]);
    }
    let (now, _) = drawn(&ctx, &mut a, "Line 000");
    assert!((now.top() - first.top()).abs() < 0.5, "it stays: {} from {}", now.top(), first.top());
    let still = copied(&ctx, &mut a, vec![Event::PointerMoved(last), Event::Copy]).expect("copied");
    assert_eq!(still, held, "the selection stays too");
    frame(&ctx, &mut a, vec![button(last, false)]);
    let _ = std::fs::remove_dir_all(dir);
}

/// On a touch screen, a finger dragged up over the text scrolls the message, as over egui's
/// labels there, and selects nothing (the drag selected text, and scrolled only at the edge).
#[test]
fn a_finger_dragged_over_the_text_scrolls_it() {
    let (mut a, dir) = app("select-touch");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, lines(200));
    let (first, _) = drawn(&ctx, &mut a, "Line 000");
    let start = egui::pos2(first.left() + 40.0, 600.0);
    let finger = |phase, pos| Event::Touch { device_id: egui::TouchDeviceId(1), id: egui::TouchId(1), phase, pos, force: None };
    // The screen is known to be one by touches before (egui learns it from the first).
    frame(&ctx, &mut a, vec![finger(egui::TouchPhase::Start, start), finger(egui::TouchPhase::End, start)]);
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![finger(egui::TouchPhase::Start, start), Event::PointerMoved(start), button(start, true)]);
    let mut at = start;
    for _ in 0..20 {
        at.y -= 15.0;
        frame(&ctx, &mut a, vec![finger(egui::TouchPhase::Move, at), Event::PointerMoved(at)]);
    }
    frame(&ctx, &mut a, vec![finger(egui::TouchPhase::End, at), button(at, false), Event::PointerGone]);
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    let moved = first_shown(&ctx, &mut a, first.left());
    assert!(moved > 8, "the finger scrolled it: line {moved} first in view");
    let got = copied(&ctx, &mut a, vec![Event::Copy]);
    assert!(got.as_deref().is_none_or(str::is_empty), "nothing selected: {got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Another message shown, then this one again by the keyboard (Down, Up in the list): its text
/// shows unselected and Ctrl+A is the list's (the old selection came back, keys and all).
#[test]
fn a_message_shown_again_starts_unselected() {
    let (mut a, dir) = app("select-shown-again");
    let ctx = egui::Context::default();
    open(&mut a, &ctx, mixed());
    let first = a.session.reading.as_ref().map(|r| r.key.clone()).unwrap();
    let (area, _) = drawn(&ctx, &mut a, "First paragraph");
    click(&ctx, &mut a, area.left_top() + egui::vec2(4.0, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let all = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(all.contains("Last paragraph"), "all of it selected: {all:?}");
    frame(&ctx, &mut a, vec![key(Key::ArrowDown, Modifiers::NONE)]);
    for _ in 0..5 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_ne!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(first.clone()), "the next message is shown");
    frame(&ctx, &mut a, vec![key(Key::ArrowUp, Modifiers::NONE)]);
    a.session.apply(MailEvent::Body { key: first.clone(), raw: mixed() });
    for _ in 0..10 {
        frame(&ctx, &mut a, vec![]);
    }
    assert_eq!(a.session.reading.as_ref().map(|r| r.key.clone()), Some(first), "back on the first");
    let got = copied(&ctx, &mut a, vec![Event::Copy]);
    assert!(got.as_deref().is_none_or(str::is_empty), "it shows unselected: {got:?}");
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.session.selection.len() > 1, "Ctrl+A is the list's: {} selected", a.session.selection.len());
    let _ = std::fs::remove_dir_all(dir);
}

/// A message popped out into its own window: Ctrl+A there, without a click in it first, selects
/// its whole text (its text had the keys only once clicked into).
#[test]
fn a_message_window_has_the_keys_from_the_start() {
    let (mut a, dir) = app("select-window-keys");
    let ctx = egui::Context::default();
    pop_out(&mut a, &ctx);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let got = copied(&ctx, &mut a, vec![Event::Copy]).expect("copied");
    assert!(got.starts_with("Line 000") && got.ends_with("Line 011 of the message."), "{got:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Ctrl+A over a line with bold words in it, on a screen at 125%: each run's shading meets the
/// next's edge to edge (they overlapped by a fraction of a pixel where the runs' places round to
/// pixels, a darker line down the selection, the shading being translucent).
#[test]
fn the_shading_has_no_seam_between_runs_on_a_line() {
    let (mut a, dir) = app("select-seam");
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(1.25);
    open(&mut a, &ctx, mixed());
    let (area, _) = drawn(&ctx, &mut a, "First paragraph");
    click(&ctx, &mut a, area.left_top() + egui::vec2(4.0, 8.0), Modifiers::NONE);
    frame(&ctx, &mut a, vec![key(Key::A, Modifiers::COMMAND)]);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let bg = ctx.global_style().visuals.selection.bg_fill;
    // The shading's rectangles (each two triangles of its colour, spanning it) across the first line.
    let y = area.top() + 8.0;
    let mut shades: Vec<egui::Rect> = Vec::new();
    for p in ctx.tessellate(out.shapes, out.pixels_per_point) {
        let egui::epaint::Primitive::Mesh(m) = p.primitive else { continue };
        for t in m.indices.as_chunks::<3>().0 {
            let v: Vec<_> = t.iter().filter_map(|i| m.vertices.get(*i as usize)).collect();
            if v.len() == 3 && v.iter().all(|v| v.color == bg) {
                let r = egui::Rect::from_points(&[v[0].pos, v[1].pos, v[2].pos]);
                if r.y_range().contains(y) && !shades.contains(&r) {
                    shades.push(r);
                }
            }
        }
    }
    shades.sort_by(|a, b| a.left().total_cmp(&b.left()));
    assert!(shades.len() >= 3, "the words, the bold words and the rest shaded: {shades:?}");
    for w in shades.windows(2) {
        assert!((w[1].left() - w[0].right()).abs() < 0.01, "edge to edge: {} then {}", w[0].right(), w[1].left());
    }
    let _ = std::fs::remove_dir_all(dir);
}
