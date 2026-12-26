// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the columns added to the message table: shown with what each message has in them,
//! said to a screen reader, chosen in their window, given widths by dragging, and the widths an
//! earlier version kept carried over.

use super::*;
use crate::dialogs::Dialog;
use crate::tests::pictures::raster::Screen;

const SIZE: egui::Vec2 = egui::vec2(1600.0, 900.0);

fn table(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.readingPane", json!({"value": "bottom"}));
    a.run("view.listLayout", json!({"value": "table"}));
    (a, dir, ctx)
}

/// What each row says to a screen reader.
pub(in crate::tests::list) fn rows_said(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    ctx.enable_accesskit();
    frame_sized(ctx, a, vec![], SIZE);
    let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SIZE)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| a.ui(ui));
    out.textures_delta.clear();
    let tree = out.platform_output.accesskit_update.expect("AccessKit is on");
    tree.nodes.iter().filter(|(_, n)| n.role() == egui::accesskit::Role::ListItem).filter_map(|(_, n)| n.label().map(str::to_string)).collect()
}

/// Each column added is drawn with its heading and its words, and heard on the row; none before.
#[test]
fn added_columns_are_drawn_and_heard() {
    let (mut a, dir, ctx) = table("choosing-added");
    let first = a.session.list[0].clone();
    {
        let m = std::sync::Arc::make_mut(&mut a.session.list[0]);
        m.cc = vec![quatrelle_engine::model::EmailAddress::new("Bo Carbon", "bo@studio.example")];
        m.sensitivity = quatrelle_engine::model::Sensitivity::Private;
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    assert!(text_at(&shapes, "Bo Carbon").is_none() && text_at(&shapes, "Cc").is_none(), "off at first");
    assert!(rows_said(&ctx, &mut a).iter().all(|r| !r.contains("Bo Carbon")));
    for name in ["cc", "folder", "sensitivity"] {
        a.session.run("view.column", &json!({"name": name, "on": true})).unwrap();
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    for words in ["Cc", "In folder", "Sensitivity", "Bo Carbon", "Private"] {
        assert!(text_at(&shapes, words).is_some(), "{words} drawn");
    }
    let said = rows_said(&ctx, &mut a);
    let row = said.iter().find(|r| r.contains(&first.subject)).expect("the first row");
    assert!(row.contains("Cc: Bo Carbon") && row.contains("Sensitivity: Private") && row.contains("In folder: Inbox"), "{row}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Choose columns: a tick shows a column, an arrow moves it, both at once; the folder's own and
/// everyone's; Escape closes it.
#[test]
fn the_columns_are_chosen_in_their_window() {
    let (mut a, dir, ctx) = table("choosing-window");
    a.ui.dialog = Some(Dialog::ListColumns);
    let cc = settled_text_at(&ctx, &mut a, "Cc", SIZE).expect("Cc in the window");
    click_at(&ctx, &mut a, cc, 1, SIZE);
    assert!(a.session.list_look().shows("cc"), "shown at once");
    let own = settled_text_at(&ctx, &mut a, "Only for this folder, with its sort order", SIZE).expect("the folder's own");
    click_at(&ctx, &mut a, own, 1, SIZE);
    assert!(a.session.has_own_list());
    let all = settled_text_at(&ctx, &mut a, "Apply to every folder", SIZE).expect("given to all");
    click_at(&ctx, &mut a, all, 1, SIZE);
    assert!(!a.session.has_own_list() && a.session.list_look().shows("cc"), "every folder's now");
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], SIZE);
    assert!(a.ui.dialog.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// The edge of a heading dragged makes its column wider, kept once let go.
#[test]
fn a_column_dragged_wider_is_kept() {
    let (mut a, dir, ctx) = table("choosing-wider");
    let from = settled_text_at(&ctx, &mut a, "From", SIZE).expect("From");
    let subject = settled_text_at(&ctx, &mut a, "Subject", SIZE).expect("Subject");
    // The names start six points after their column's edge.
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let left = |name: &str| {
        shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == name => Some(t.pos.x - 6.0),
            _ => None,
        })
    };
    let edge = egui::pos2(left("Subject").expect("its left edge"), subject.y);
    assert!(edge.x > from.x);
    let press = |at, pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let to = edge + egui::vec2(60.0, 0.0);
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(edge)], SIZE);
    frame_sized(&ctx, &mut a, vec![press(edge, true)], SIZE);
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(edge + egui::vec2(30.0, 0.0))], SIZE);
    frame_sized(&ctx, &mut a, vec![Event::PointerMoved(to)], SIZE);
    assert!(a.session.list_look().widths.is_empty(), "not kept before it's let go");
    frame_sized(&ctx, &mut a, vec![press(to, false)], SIZE);
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert!(a.session.list_look().widths.contains_key("from"), "{:?}", a.session.list_look().widths);
    let _ = std::fs::remove_dir_all(dir);
}

/// The widths an earlier version kept beside the preferences are carried over once, one by one;
/// what's saved still has them for it.
#[test]
fn widths_of_an_earlier_version_are_carried_over() {
    let (mut a, dir) = app("choosing-carried");
    let mut saved = a.saved_state();
    saved["prefs"].as_object_mut().unwrap().remove("columnWidths");
    saved["listColumns"] = json!({"who": 300, "received": "wide", "size": 5000, "categories": null});
    a.restore_state(&saved);
    let widths = a.session.list_look().widths;
    assert_eq!((widths.get("from"), widths.get("received")), (Some(&300), None));
    assert_eq!(widths.get("size"), quatrelle_engine::column_bounds("size").map(|b| b.1).as_ref(), "within reason");
    let again = a.saved_state();
    assert_eq!(again["listColumns"]["who"], 300);
    a.run("view.columnWidth", json!({"reset": true}));
    let reset = a.saved_state();
    a.restore_state(&reset);
    assert!(a.session.list_look().widths.is_empty(), "put back, they stay so");
    let _ = std::fs::remove_dir_all(dir);
}

/// The table with every column added, and Choose columns, as the screen shows them: light, dark,
/// from the right, and in a narrow list; written to `MC_PICTURES` as PNGs, to be looked at.
/// `MC_FONT`: the font file drawn with.
///
/// ```text
/// MC_PICTURES=/var/tmp MC_FONT=/usr/share/fonts/…/NotoSans.ttf cargo test -p quatrelle-ui-egui --lib the_columns_in_pixels -- --ignored
/// ```
#[test]
#[ignore]
fn the_columns_in_pixels() {
    let to = std::path::PathBuf::from(std::env::var("MC_PICTURES").expect("MC_PICTURES: a folder"));
    for (name, dark, lang, size, window) in [
        ("columns-light", false, "en", SIZE, false),
        ("columns-dark", true, "fr", SIZE, false),
        ("columns-window", false, "fr", egui::vec2(1100.0, 800.0), true),
        ("columns-window-dark", true, "en", egui::vec2(1100.0, 800.0), true),
        ("columns-right-to-left", false, "he", SIZE, true),
        ("columns-narrow", false, "en", egui::vec2(800.0, 700.0), false),
    ] {
        let (mut a, dir, _) = table(name);
        for c in quatrelle_engine::ADDED_COLUMNS {
            a.session.run("view.column", &json!({"name": c, "on": true})).unwrap();
        }
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        if window {
            a.ui.dialog = Some(Dialog::ListColumns);
        }
        picture(&mut a, size, &to.join(format!("{name}.png")));
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The window as the screen shows it, saved as a PNG.
pub(in crate::tests::list) fn picture(a: &mut MailApp, size: egui::Vec2, to: &std::path::Path) {
    let ctx = egui::Context::default();
    if let Some(font) = std::env::var("MC_FONT").ok().and_then(|f| std::fs::read(f).ok()) {
        crate::theme::install_fonts(&ctx, Some(font.clone()), Some(font));
    }
    let mut screen = Screen::new(size, 1.0);
    for _ in 0..12 {
        screen.frame(&ctx, |ui| a.ui(ui));
    }
    let out = screen.frame(&ctx, |ui| a.ui(ui));
    screen.pixels(&ctx, out, egui::Rect::from_min_size(egui::Pos2::ZERO, size)).save(to).unwrap();
}
