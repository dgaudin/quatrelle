// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the folder pane, the message list, and the reading pane beside it.

use super::*;

mod by_keys;
mod columns;
mod deleting;
mod elsewhere;
pub(in crate::tests) mod follow_up;
mod formatting;
mod kinds;
mod list_big;
mod look;
mod mentions;
mod own_keys;
mod replied;
mod row_gestures;
mod search_big;
mod searching;
mod selecting;

/// A folder's name too long for the folder pane stays on one line, ending in "…" (its whole name
/// under the pointer): "All Inboxes" in French went on two lines, out of its row.
#[test]
fn a_long_folder_name_stays_on_one_line() {
    let (mut a, dir) = app("long-folder-name");
    let long = "Correspondence with the suppliers of the new building, every quote and every invoice";
    a.run("folder.create", json!({"account": "sample", "name": long}));
    assert!(a.session.folder("sample", long).is_some());
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let drawn = |name: &str| {
        shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == name => Some(t.galley.clone()),
            _ => None,
        })
    };
    let g = drawn(long).expect("the folder is in the pane");
    assert_eq!(g.rows.len(), 1, "one line");
    assert!(g.elided, "cut, with its \"…\"");
    assert!(g.rect.height() < 26.0, "inside its row: {:?}", g.rect);
    let inbox = drawn("Inbox").expect("the Inbox is in the pane");
    assert!(!inbox.elided, "a name that fits is whole");
    let _ = std::fs::remove_dir_all(dir);
}

/// The lines drawn along the bottom of what they're clipped to (a row, the column headings),
/// whose part outside it doesn't show: (where, the clip, its y).
fn bottom_lines(out: &egui::FullOutput) -> Vec<(egui::Rect, f32)> {
    fn walk(clip: egui::Rect, s: &egui::Shape, found: &mut Vec<(egui::Rect, f32)>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(clip, s, found)),
            egui::Shape::LineSegment { points: [a, b], stroke } => {
                let along = (a.y - b.y).abs() < 0.01 && (b.x - a.x).abs() > clip.width() * 0.8;
                if along && stroke.width <= 1.0 && (a.y - clip.max.y).abs() <= 1.5 {
                    found.push((clip, a.y));
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for c in &out.shapes {
        walk(c.clip_rect, &c.shape, &mut found);
    }
    found
}

/// The line between two messages (Outlook draws one) lies inside the row it's clipped to, in the
/// table and in the cards: drawn on the row's bottom edge, egui put it on the pixel below, and
/// it never showed.
#[test]
fn the_line_between_two_messages_is_inside_its_row() {
    for layout in ["table", "cards"] {
        let (mut a, dir) = app(&format!("row-lines-{layout}"));
        let ctx = egui::Context::default();
        a.run("view.listLayout", json!({"value": layout}));
        frame(&ctx, &mut a, vec![]);
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let lines = bottom_lines(&out);
        let rows = a.session.list.len().min(5);
        assert!(lines.len() >= rows, "{layout}: {} lines for {rows} rows", lines.len());
        for (clip, y) in lines {
            assert!(y + 0.5 <= clip.max.y + 0.01 && y - 0.5 >= clip.min.y - 0.01, "{layout}: a line at {y} below {clip:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// What can be done with a message stays whole under its header: in a reading pane at the
/// bottom, too short for the whole header, Reply, Reply all, Forward, Print and Save were cut in
/// half by the header's scrolling.
#[test]
fn the_reading_panes_buttons_stay_whole_at_the_bottom() {
    let (mut a, dir) = app("bottom-buttons");
    let ctx = egui::Context::default();
    a.run("view.readingPane", json!({"value": "bottom"}));
    let k = a.session.list.first().map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    let size = egui::vec2(1280.0, 800.0);
    assert!(settled_text_at(&ctx, &mut a, "Reply all", size).is_some());
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    fn texts(clip: egui::Rect, s: &egui::Shape, found: &mut Vec<(egui::Rect, egui::Rect)>) {
        match s {
            egui::Shape::Vec(v) => v.iter().for_each(|s| texts(clip, s, found)),
            egui::Shape::Text(t) if t.galley.text() == "Reply all" => found.push((clip, t.galley.rect.translate(t.pos.to_vec2()))),
            _ => {}
        }
    }
    let mut found = Vec::new();
    for c in &out.shapes {
        texts(c.clip_rect, &c.shape, &mut found);
    }
    // The reading pane's (the ribbon has one too): each whole inside what it's clipped to.
    assert!(found.len() >= 2, "{found:?}");
    for (clip, text) in found {
        assert!(clip.contains_rect(text), "Reply all at {text:?}, cut by {clip:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The folder pane's scroll bar takes its own strip on the right of the pane instead of floating
/// over the rows (egui's default): with enough folders to scroll, the selected row — and the
/// unread count drawn at its right — ends before the pane's edge, leaving the bar room and the
/// count whole.
#[test]
fn the_folder_panes_scroll_bar_stays_off_the_rows() {
    let (mut a, dir) = app_big("nav-scrollbar", 60, 3);
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    let mut shapes = Vec::new();
    // Frames until the bar's strip is in (it appears when the pane starts scrolling).
    for _ in 0..30 {
        shapes = frame_shapes(&ctx, &mut a, vec![], size);
    }
    // The pane's background: the tall filled rect on the left, before the message list.
    let pane = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if r.rect.min.x < 50.0 && r.rect.height() > 600.0 && r.rect.max.x < 500.0 => Some(r.rect),
            _ => None,
        })
        .max_by(|a, b| a.max.x.partial_cmp(&b.max.x).unwrap_or(std::cmp::Ordering::Equal))
        .expect("the pane's background");
    // The selected folder row's fill, spanning the content's width (inside the pane).
    let row_right = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if r.rect.min.x < pane.max.x && r.rect.max.x <= pane.max.x + 1.0 && (20.0..=40.0).contains(&r.rect.height()) => {
                Some(r.rect.max.x)
            }
            _ => None,
        })
        .fold(0.0_f32, f32::max);
    assert!(row_right > 0.0, "a folder row is drawn");
    assert!(pane.max.x - row_right >= 9.0, "the bar's strip is left of the rows: pane right {:.0}, row right {:.0}", pane.max.x, row_right);
    let _ = std::fs::remove_dir_all(dir);
}

/// The panes' lists (calendars, contacts and their A–Z index, tasks, notes, Teams chats, the
/// message list, the To-Do bar) take their scroll bars as the folder pane does: in a strip of
/// their own, the margin from the window's edge kept.
#[test]
fn a_panes_scroll_bars_keep_their_own_strip() {
    let ctx = egui::Context::default();
    let mut outer = 0.0;
    let mut style = None;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.spacing_mut().scroll.bar_outer_margin = 7.0;
        outer = ui.spacing().scroll.bar_outer_margin;
        crate::widgets::solid_scroll_bars(ui);
        style = Some(ui.spacing().scroll);
    });
    out.textures_delta.clear();
    let scroll = style.expect("drawn");
    assert!(!scroll.floating, "the bar doesn't float over the rows: {scroll:?}");
    assert_eq!(scroll.bar_width, egui::style::ScrollStyle::solid().bar_width);
    assert_eq!(scroll.bar_outer_margin, outer, "the margin from the window's edge is kept");
}

/// A ribbon's scroll bar (and a note's, a meeting's box's) floats over what it scrolls, but looks
/// as the others do: as wide, in the same grey, not egui's floating one drawn in the text's colour
/// (a black bar over a message's ribbon); still unseen until the pointer comes over it.
#[test]
fn a_ribbons_floating_scroll_bar_looks_as_the_others_do() {
    let ctx = egui::Context::default();
    let mut outer = 0.0;
    let mut style = None;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.spacing_mut().scroll.bar_outer_margin = 7.0;
        outer = ui.spacing().scroll.bar_outer_margin;
        crate::widgets::floating_scroll_bars(ui);
        style = Some(ui.spacing().scroll);
    });
    out.textures_delta.clear();
    let scroll = style.expect("drawn");
    let solid = egui::style::ScrollStyle::solid();
    assert!(scroll.floating, "it floats over the ribbon's buttons: {scroll:?}");
    assert!(!scroll.foreground_color, "drawn in the bars' grey, not the text's colour: {scroll:?}");
    assert_eq!(scroll.bar_width, solid.bar_width, "as wide as the others");
    assert_eq!(scroll.dormant_handle_opacity, 0.0, "unseen until the pointer comes over it");
    assert_eq!(scroll.bar_outer_margin, outer, "the margin from the window's edge is kept");
}

/// The To-Do bar's parts, several ticked, each take a share of its height with a line between
/// two: dragged down, the calendar grows, and its share is kept (`view.todoBarShares`).
#[test]
fn the_todo_bars_line_between_two_parts_is_dragged() {
    let (mut a, dir) = app_big("todo-bar-drag", 10, 3);
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 800.0);
    a.run("view.readingPane", json!({"value": "off"}));
    a.run("view.todoBar", json!({"calendar": true, "people": false, "tasks": true}));
    let mut shapes = Vec::new();
    for _ in 0..5 {
        shapes = frame_shapes(&ctx, &mut a, vec![], size);
    }
    // The Tasks part's heading, in the bar at the window's right.
    let heading = shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.job.text == "Tasks" => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        })
        .filter(|r| r.min.x > 900.0)
        .max_by(|p, q| p.min.x.total_cmp(&q.min.x))
        .expect("the Tasks part's heading");
    assert!(heading.min.y > 200.0, "the calendar takes its share above it: {heading:?}");
    let at = egui::pos2(heading.center().x, heading.min.y - 13.0);
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    frame_shapes(&ctx, &mut a, vec![Event::PointerMoved(at)], size);
    frame_shapes(&ctx, &mut a, vec![press(at, true)], size);
    for step in 1..=10 {
        frame_shapes(&ctx, &mut a, vec![Event::PointerMoved(at + egui::vec2(0.0, 10.0 * step as f32))], size);
    }
    frame_shapes(&ctx, &mut a, vec![press(at + egui::vec2(0.0, 100.0), false)], size);
    frame_shapes(&ctx, &mut a, vec![], size);
    let kept = a.session.prefs.todo_bar_shares.expect("the share kept once dragged");
    assert!(kept[0] > 45, "the calendar grew: {kept:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// A task typed in the To-Do bar is made where it's typed: Mail stays on screen (it switched to
/// Tasks, as a task made from a message does), the next can be typed at once.
#[test]
fn a_task_typed_in_the_todo_bar_leaves_mail_on_screen() {
    let (mut a, dir) = app_big("todo-bar-task", 3, 1);
    a.run("view.module", json!({"name": "mail"}));
    a.act(crate::Action::Run("task.create", json!({"subject": "Call Anne back"})));
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail, "still in Mail");
    assert_eq!(a.session.tasks("Call Anne back", false).len(), 1, "made");
    assert!(a.ui.tasks.selected.is_none());
    // From a message: made, then shown in Tasks.
    a.act(crate::Action::TaskFromMessage(json!({"subject": "Reply to the gallery"})));
    assert_eq!(a.session.module, quatrelle_engine::Module::Tasks);
    assert!(a.ui.tasks.selected.is_some());
    let _ = std::fs::remove_dir_all(dir);
}
