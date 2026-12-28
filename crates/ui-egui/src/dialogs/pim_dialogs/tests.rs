// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the forms' rows: a label longer than its column wraps inside it.

use super::*;

/// A label too long for its column (French's "Téléphone professionnel", "Anniversaire de
/// mariage") goes on two lines inside it, the row as tall as that: the field after it never runs
/// over its end.
#[test]
fn a_long_label_wraps_inside_its_column() {
    let ctx = egui::Context::default();
    let t = theme::Tokens::light();
    let mut row = None;
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let top = ui.cursor().top();
        let left = ui.cursor().left();
        form_row(ui, &t, false, None, "Wedding anniversary of the person", |ui| {
            ui.add(egui::TextEdit::singleline(&mut String::new()).desired_width(200.0));
        });
        row = Some((left, ui.cursor().top() - top));
    });
    out.textures_delta.clear();
    let (left, height) = row.expect("drawn");
    let label = out
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(s) if s.galley.text().starts_with("Wedding") => Some((s.galley.rect.translate(s.pos.to_vec2()), s.galley.rows.len())),
            _ => None,
        })
        .expect("the label drawn");
    assert!(label.1 >= 2, "on two lines: {label:?}");
    assert!(label.0.max.x <= left + LABEL_W, "inside its column: {label:?}");
    assert!(height >= label.0.height(), "the row as tall as the label: {height} {label:?}");
}

/// The list of times has each on one line, opens on the one written, and gives the one clicked.
#[test]
fn the_times_are_each_on_one_line() {
    let ctx = egui::Context::default();
    let t = theme::Tokens::light();
    let mut text = String::from("14:20");
    let frame = |events: Vec<egui::Event>, text: &mut String| {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 500.0));
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
            pickers::time(ui, &t, text);
        });
        out.textures_delta.clear();
        let drawn = out.shapes.into_iter().filter_map(|c| match c.shape {
            egui::Shape::Text(s) if c.clip_rect.intersects(s.visual_bounding_rect()) => {
                Some((s.galley.text().to_string(), s.galley.rows.len(), s.visual_bounding_rect()))
            }
            // A box drawn, by its size (the list's own is the tallest).
            egui::Shape::Rect(r) => Some((String::new(), r.rect.height() as usize, r.rect)),
            _ => None,
        });
        drawn.collect::<Vec<_>>()
    };
    let field = frame(vec![], &mut text).into_iter().find(|(s, ..)| s == "14:20").expect("the field").2;
    // The arrow beside it.
    let arrow = egui::pos2(field.min.x + 58.0 + 14.0, field.center().y);
    let click = |at: egui::Pos2| {
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
        [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)]]
    };
    for events in click(arrow) {
        frame(events, &mut text);
    }
    (0..20).for_each(|_| drop(frame(vec![], &mut text)));
    let drawn = frame(vec![], &mut text);
    let list = drawn.iter().filter(|(s, ..)| s.is_empty()).max_by_key(|(_, height, _)| *height).expect("the list's box").2;
    let times: Vec<_> = drawn.into_iter().filter(|(s, ..)| s.ends_with(":00") || s.ends_with(":30")).collect();
    assert!(times.len() > 4 && times.iter().all(|(_, rows, ..)| *rows == 1), "{times:?}");
    assert!(list.height() > 200.0 && list.width() < 110.0, "as narrow as they need: {list:?}");
    let near = times.iter().find(|(s, ..)| s == "14:00").unwrap_or_else(|| panic!("on the time written: {times:?}")).2;
    for events in click(near.center()) {
        frame(events, &mut text);
    }
    assert_eq!(text, "14:00");
}
