// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the table's headings (#345, #358): the columns chosen by a right-click, the list
//! sorted by a click with an arrow saying which way, each heading named to a screen reader, the
//! columns moved by a drag or the menu, the checkboxes' column.

use egui::accesskit::Role;

use super::*;

pub(super) mod choosing;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The sample in the table, the reading pane at the bottom (the table as wide as the window).
fn table(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.readingPane", json!({"value": "bottom"}));
    a.run("view.listLayout", json!({"value": "table"}));
    (a, dir, ctx)
}

/// A right-click at `at`, and the frame after.
fn right_click(ctx: &egui::Context, a: &mut MailApp, at: egui::Pos2) -> Vec<egui::Shape> {
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame_sized(ctx, a, vec![Event::PointerMoved(at)], SIZE);
    frame_sized(ctx, a, vec![press(true)], SIZE);
    frame_sized(ctx, a, vec![press(false)], SIZE);
    frame_shapes(ctx, a, vec![], SIZE)
}

/// A right-click on a heading gives the columns: each shown or left out, as View › Add columns
/// has them, then Reset column widths, greyed until one is dragged and then putting them all
/// back.
#[test]
fn a_right_click_on_the_header_chooses_the_columns() {
    let (mut a, dir, ctx) = table("columns-menu");
    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("the Subject heading");
    let shapes = right_click(&ctx, &mut a, subject);
    for name in ["Importance", "Message icon", "Attachments", "Size", "Categories", "Flag status", "Reset column widths"] {
        assert!(text_at(&shapes, name).is_some(), "{name} in the menu");
    }
    let size = text_at(&shapes, "Size").expect("Size in the menu");
    click_at(&ctx, &mut a, size, 1, SIZE);
    assert!(a.session.prefs.hidden_columns.contains("size"), "left out");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);

    a.run("view.columnWidth", json!({"name": "from", "width": 320}));
    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("the Subject heading");
    let shapes = right_click(&ctx, &mut a, subject);
    let reset = text_at(&shapes, "Reset column widths").expect("Reset column widths");
    click_at(&ctx, &mut a, reset, 1, SIZE);
    assert!(a.session.list_look().widths.is_empty(), "every width put back");
    let _ = std::fs::remove_dir_all(dir);
}

/// A click on a heading arranges the list by it, again the other way, with an arrow saying
/// which way: down for the newest or the biggest first, up for names from A to Z; a screen
/// reader hears it with the heading's name.
#[test]
fn a_heading_sorts_with_an_arrow_saying_which_way() {
    let (mut a, dir, ctx) = table("columns-sort");
    ctx.enable_accesskit();
    let arrows = |shapes: &[egui::Shape]| (text_at(shapes, "▲").is_some(), text_at(shapes, "▼").is_some());
    let said = |ctx: &egui::Context, a: &mut MailApp| -> Vec<String> {
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
        tree.nodes.iter().filter(|(_, n)| n.role() == Role::Button).filter_map(|(_, n)| n.label().map(str::to_string)).collect()
    };
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    assert_eq!(arrows(&frame_shapes(&ctx, &mut a, vec![], SIZE)), (false, true), "by date, the newest first");
    assert!(said(&ctx, &mut a).iter().any(|l| l == "Received, sorted descending"));

    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("the Subject heading");
    click_at(&ctx, &mut a, subject, 1, SIZE);
    assert_eq!((a.session.prefs.arrange, a.session.prefs.reverse_sort), (quatrelle_engine::Arrange::Subject, false));
    assert_eq!(arrows(&frame_shapes(&ctx, &mut a, vec![], SIZE)), (true, false), "A to Z");
    assert!(said(&ctx, &mut a).iter().any(|l| l == "Subject, sorted ascending"));
    assert!(said(&ctx, &mut a).iter().any(|l| l == "Received"), "a heading the list isn't sorted by: its name");

    click_at(&ctx, &mut a, subject, 1, SIZE);
    assert!(a.session.prefs.reverse_sort, "again: the other way");
    assert_eq!(arrows(&frame_shapes(&ctx, &mut a, vec![], SIZE)), (false, true), "Z to A");
    assert!(said(&ctx, &mut a).iter().any(|l| l == "Subject, sorted descending"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The list's By Date menu has the table's Columns, for the keyboard; the cards have none.
#[test]
fn the_arrange_menu_has_the_tables_columns() {
    let (mut a, dir, ctx) = table("columns-arrange-menu");
    let by = settled_text_at(&ctx, &mut a, "By Date ⏷", SIZE).expect("the arrange button");
    click_at(&ctx, &mut a, by, 1, SIZE);
    let columns = settled_text_at(&ctx, &mut a, "Columns", SIZE).expect("Columns in the table's menu");
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(columns)], SIZE);
    assert!(settled_text_at(&ctx, &mut a, "Message icon", SIZE).is_some(), "its columns");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);

    a.run("view.listLayout", json!({"value": "cards"}));
    let by = settled_text_at(&ctx, &mut a, "By Date ⏷", SIZE).expect("the arrange button");
    click_at(&ctx, &mut a, by, 1, SIZE);
    assert!(settled_text_at(&ctx, &mut a, "Reverse sort", SIZE).is_some(), "the menu is open");
    assert!(text_at(&frame_shapes(&ctx, &mut a, vec![], SIZE), "Columns").is_none(), "no columns in the cards");
    let _ = std::fs::remove_dir_all(dir);
}

/// Mail whose size the server didn't give (Microsoft Graph's) has an empty Size, never "0 B".
#[test]
fn an_unknown_size_is_empty() {
    let (mut a, dir, ctx) = table("columns-no-size");
    for m in &mut a.session.list {
        std::sync::Arc::make_mut(m).size = 0;
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Size").is_some(), "the Size column is there");
    let zero = crate::widgets::human_size(0);
    assert!(text_at(&shapes, &zero).is_none(), "no {zero}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Where `name`'s column stands among the table's.
fn place(a: &MailApp, name: &str) -> Option<usize> {
    a.session.list_look().columns().iter().position(|c| *c == name)
}

/// A heading dragged moves its column (#358): a line shows where it goes while it's dragged, and
/// let go there it stands, the order kept with the settings.
#[test]
fn a_heading_dragged_moves_its_column() {
    let (mut a, dir, ctx) = table("columns-drag");
    let received = settled_text_at(&ctx, &mut a, "Received", SIZE).expect("the Received heading");
    let from = settled_text_at(&ctx, &mut a, "From", SIZE).expect("the From heading");
    let press = |at, pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(received)], SIZE);
    frame_sized(&ctx, &mut a, vec![press(received, true)], SIZE);
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(received + (from - received) * 0.5)], SIZE);
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(from)], SIZE);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let line = shapes.iter().any(
        |s| matches!(s, egui::Shape::LineSegment { points, stroke } if stroke.width == 2.0 && points[0].x == points[1].x && points[0].x < from.x),
    );
    assert!(line, "a line where it goes");
    assert!(place(&a, "received") > place(&a, "from"), "not moved before it's let go");
    frame_sized(&ctx, &mut a, vec![press(from, false)], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(place(&a, "received") < place(&a, "from"), "{:?}", a.session.list_look().columns());
    assert_eq!(place(&a, "received"), place(&a, "attachments").map(|p| p + 1), "between the paperclip and the sender");
    let r = settled_text_at(&ctx, &mut a, "Received", SIZE).expect("the Received heading");
    assert!(r.x < settled_text_at(&ctx, &mut a, "From", SIZE).expect("the From heading").x, "drawn where it stands");
    let _ = std::fs::remove_dir_all(dir);
}

/// A heading's right-click moves its column a place left or right, for the keyboard, and
/// Reset column order puts every column back.
#[test]
fn the_menu_moves_a_column_and_puts_them_back() {
    let (mut a, dir, ctx) = table("columns-move-menu");
    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("the Subject heading");
    let shapes = right_click(&ctx, &mut a, subject);
    let left = text_at(&shapes, "Move left").expect("Move left");
    assert!(text_at(&shapes, "Move right").is_some());
    click_at(&ctx, &mut a, left, 1, SIZE);
    assert!(place(&a, "subject") < place(&a, "from"), "{:?}", a.session.list_look().columns());
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);

    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("the Subject heading");
    let shapes = right_click(&ctx, &mut a, subject);
    let reset = text_at(&shapes, "Reset column order").expect("Reset column order");
    click_at(&ctx, &mut a, reset, 1, SIZE);
    assert!(a.session.prefs.column_order.is_empty(), "every column back");
    assert_eq!(a.session.list_look().columns(), quatrelle_engine::TABLE_COLUMNS);
    let _ = std::fs::remove_dir_all(dir);
}

/// The list's checkboxes (#358), top to bottom: what each is called, whether it's ticked, and
/// where.
fn checkboxes(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, Option<egui::accesskit::Toggled>, egui::Rect)> {
    ctx.enable_accesskit();
    frame_sized(ctx, a, vec![], SIZE);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    let mut found: Vec<_> = tree
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == Role::CheckBox && matches!(n.label(), Some("Select all" | "Select this message")))
        .filter_map(|(_, n)| {
            let b = n.bounds()?;
            let at = egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32));
            Some((n.label().unwrap_or_default().to_string(), n.toggled(), at))
        })
        .collect();
    found.sort_by(|x, y| x.2.min.y.total_cmp(&y.2.min.y));
    found
}

/// The checkboxes' column (#358): none until it's chosen in the header's menu; a row's box ticks
/// its message in or out as Ctrl+click does; the heading's, half ticked while some are, selects
/// every message, then none.
#[test]
fn the_checkboxes_select_messages() {
    use egui::accesskit::Toggled;
    let (mut a, dir, ctx) = table("columns-checkboxes");
    assert!(checkboxes(&ctx, &mut a).is_empty(), "none at first");
    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("the Subject heading");
    let shapes = right_click(&ctx, &mut a, subject);
    let item = text_at(&shapes, "Checkboxes").expect("Checkboxes in the menu");
    click_at(&ctx, &mut a, item, 1, SIZE);
    assert!(a.session.prefs.checkbox_column);
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    a.run("list.selectNone", json!({}));

    let boxes = checkboxes(&ctx, &mut a);
    assert_eq!(boxes.first().map(|b| (b.0.as_str(), b.1)), Some(("Select all", Some(Toggled::False))), "{boxes:?}");
    assert!(boxes.len() > 3, "a box a row: {boxes:?}");
    let (first, second) = (boxes[1].2.center(), boxes[2].2.center());
    click_at(&ctx, &mut a, first, 1, SIZE);
    click_at(&ctx, &mut a, second, 1, SIZE);
    assert_eq!(a.session.selection.len(), 2, "both ticked in");
    let boxes = checkboxes(&ctx, &mut a);
    assert_eq!(boxes[0].1, Some(Toggled::Mixed), "the heading half ticked");
    assert_eq!((boxes[1].1, boxes[2].1, boxes[3].1), (Some(Toggled::True), Some(Toggled::True), Some(Toggled::False)));
    click_at(&ctx, &mut a, second, 1, SIZE);
    assert_eq!(a.session.selection.len(), 1, "ticked out again");

    let heading = boxes[0].2.center();
    click_at(&ctx, &mut a, heading, 1, SIZE);
    assert_eq!(a.session.selection.len(), a.session.list.len(), "every message");
    assert_eq!(checkboxes(&ctx, &mut a)[0].1, Some(Toggled::True));
    click_at(&ctx, &mut a, heading, 1, SIZE);
    assert!(a.session.selection.is_empty(), "then none");
    let _ = std::fs::remove_dir_all(dir);
}
