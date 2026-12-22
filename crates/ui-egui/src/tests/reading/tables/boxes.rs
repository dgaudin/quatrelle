// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a message's boxes as the reading pane draws them. The room a box keeps beside it
//! stays outside its line (upstream #445).

use super::*;
use egui::{Color32, Rect, Shape};

const WIDE: egui::Vec2 = egui::vec2(2000.0, 1000.0);

/// `html` opened in the reading pane of a window of `size`, once settled: what's drawn.
fn drawn(name: &str, html: &str, size: egui::Vec2) -> Vec<Shape> {
    let subject = format!("Boxes {name}");
    let (mut a, dir) = app_with_html(name, &subject, html);
    let ctx = egui::Context::default();
    frame_shapes(&ctx, &mut a, vec![], size);
    let k = a.session.list.iter().find(|m| m.subject == subject).map(|m| m.key.clone()).unwrap();
    a.run("list.open", json!({"key": k.to_id()}));
    let mut shown = Vec::new();
    for _ in 0..20 {
        shown = frame_shapes(&ctx, &mut a, vec![], size);
    }
    let _ = std::fs::remove_dir_all(dir);
    shown
}

/// Every place `text` is drawn, from the top.
fn places(shapes: &[Shape], text: &str) -> Vec<Rect> {
    let mut found: Vec<Rect> = shapes
        .iter()
        .filter_map(|s| match s {
            Shape::Text(t) if t.galley.text().trim() == text => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        })
        .collect();
    found.sort_by(|a, b| a.top().total_cmp(&b.top()));
    found
}

fn at(shapes: &[Shape], text: &str) -> Rect {
    let texts =
        || -> Vec<String> { shapes.iter().filter_map(|s| if let Shape::Text(t) = s { Some(t.galley.text().into()) } else { None }).collect() };
    places(shapes, text).first().copied().unwrap_or_else(|| panic!("{text:?} not drawn: {:?}", texts()))
}

/// The boxes filled with `c`, from the left.
fn fills(shapes: &[Shape], c: [u8; 3]) -> Vec<Rect> {
    let c = Color32::from_rgb(c[0], c[1], c[2]);
    let mut found: Vec<Rect> = shapes.iter().filter_map(|s| if let Shape::Rect(r) = s { (r.fill == c).then_some(r.rect) } else { None }).collect();
    found.sort_by(|a, b| a.left().total_cmp(&b.left()));
    found
}

/// Upstream #445's signature: phone numbers in a box with a line on its right, 20 of room inside
/// the line and 20 outside it. The line is drawn, and what's beside it starts 20 past it.
#[test]
fn whats_beside_a_box_stands_off_by_its_margin() {
    let shown = drawn(
        "margin-beside",
        r#"<table cellpadding="0" cellspacing="0"><tr><td><div style="border-right: 2px solid #c81e5a; margin-right: 20px; padding-right: 20px">Phone 0100</div></td><td>Logo here</td></tr></table>"#,
        WIDE,
    );
    let (phone, logo) = (at(&shown, "Phone 0100"), at(&shown, "Logo here"));
    let lines = fills(&shown, [0xc8, 0x1e, 0x5a]);
    let [line] = lines.as_slice() else { panic!("the box's one line: {lines:?}") };
    assert!((line.width() - 2.0).abs() < 0.1, "{line:?}");
    assert!(line.left() - phone.right() >= 19.0, "room inside the line: {phone:?} {line:?}");
    assert!((logo.left() - line.right() - 20.0).abs() < 1.5, "room outside it: {line:?} {logo:?}");
}

/// A box half its room wide keeps half the whole room, its margin outside that, as a browser
/// draws it: as wide as one without the margin.
#[test]
fn a_share_of_the_room_is_of_the_whole_room() {
    let boxed = |more: &str| {
        format!(
            r#"<div style="width: 50%; border-left: 1px solid #c81e5a; background: #dde8ff{more}"><table width="100%"><tr><td width="50%">Start</td><td width="50%">Same words</td></tr></table></div>"#
        )
    };
    let html = format!(r#"<table width="100%"><tr><td>{}{}</td><td>Side</td></tr></table>"#, boxed("; margin-right: 40px"), boxed(""));
    let shown = drawn("margin-share", &html, WIDE);
    let same = places(&shown, "Same words");
    let [with, without] = same.as_slice() else { panic!("both boxes' words: {same:?}") };
    assert!((with.left() - without.left()).abs() < 1.0, "{with:?} {without:?}");
    let boxes = fills(&shown, [0xdd, 0xe8, 0xff]);
    assert_eq!(boxes.len(), 2, "both boxes' colour: {boxes:?}");
}

/// Eight boxes, each with a line and a margin, one inside another in a table's cell: the
/// deepest's words are drawn.
#[test]
fn boxes_inside_boxes_are_drawn_to_the_deepest() {
    let open = r#"<div style="border: 1px solid #c81e5a; margin-right: 1px">"#.repeat(8);
    let html = format!(r#"<table><tr><td>Beside</td><td>{open}Deepest words{}</td></tr></table>"#, "</div>".repeat(8));
    let shown = drawn("margin-deep", &html, WIDE);
    at(&shown, "Deepest words");
    assert_eq!(fills(&shown, [0xc8, 0x1e, 0x5a]).len(), 8 * 4, "each box's four lines");
}

/// Margins out of all measure, in a narrow pane: the words keep half the room at least.
#[test]
fn margins_out_of_measure_leave_room_for_the_words() {
    let html = r#"<table><tr><td><div style="border-left: 1px solid #c81e5a; margin: 0 99999px">Some words of a note</div></td></tr></table>
        <div style="display:flex"><div style="margin:0 9999px;width:100px">One box</div><div style="margin:0 9999px;width:20%">Two box</div></div>"#;
    let shown = drawn("margin-wild", html, egui::vec2(900.0, 900.0));
    for text in ["Some words of a note", "One box", "Two box"] {
        assert!(at(&shown, text).height() < 60.0, "{text}: not a letter to a line: {:?}", at(&shown, text));
    }
}

/// Boxes in a line (`display: flex`): the one with a colour and a margin is as wide as it says,
/// and what's next to it stands off by the margin, outside its colour.
#[test]
fn a_box_in_a_line_keeps_its_width_and_its_margin() {
    let shown = drawn(
        "margin-flex",
        r#"<div style="display: flex"><div style="width: 120px; padding: 0; background: #dde8ff; margin-right: 30px">Phone</div><div style="padding: 0; background: #ffe9c9">Logo here</div></div>"#,
        WIDE,
    );
    let (one, two) = (fills(&shown, [0xdd, 0xe8, 0xff]), fills(&shown, [0xff, 0xe9, 0xc9]));
    let ([one], [two]) = (one.as_slice(), two.as_slice()) else { panic!("the two boxes: {one:?} {two:?}") };
    assert!((one.width() - 120.0).abs() < 1.5, "as wide as it says: {one:?}");
    assert!((two.left() - one.right() - 30.0).abs() < 1.5, "30 beside it: {one:?} {two:?}");
}

/// A grid whose first box keeps room beside it: the boxes of its second row start where the
/// first row's do.
#[test]
fn a_grids_rows_line_up_past_the_room_beside_a_box() {
    for (n, first) in ["width: 100px; margin-right: 20px", "width: 50%; margin-right: 20px"].iter().enumerate() {
        let html = format!(
            r#"<div style="display: grid; grid-template-columns: auto auto"><div style="{first}">Aaa</div><div>Bbb</div><div>Ccc</div><div>Ddd</div></div>"#
        );
        let shown = drawn(&format!("margin-grid-{n}"), &html, WIDE);
        let (b, d) = (at(&shown, "Bbb"), at(&shown, "Ddd"));
        assert!((b.left() - d.left()).abs() < 1.0, "{first}: {b:?} {d:?}");
        assert!(d.top() > b.top(), "{first}: two rows");
    }
}
