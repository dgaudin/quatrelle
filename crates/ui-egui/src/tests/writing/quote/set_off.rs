// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the original under a reply drawn as it was chosen to be set off (File › Options ›
//! Mail), its header with it, and still changed where it stands.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 1400.0);

/// The reply to the sample newsletter, its original as `how`: where its first block of text (the
/// header, when it's set off) and its main one are drawn, and the message.
fn drawn(how: &str) -> ([egui::Rect; 2], quatrelle_engine::Compose, Vec<egui::Shape>) {
    let (mut a, dir) = app(&format!("quote-set-off-{how}"));
    a.session.prefs.reply_window = false;
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let open = a.session.list.iter().find(|m| m.subject == "Open call: winter group show").map(|m| m.key.to_id()).unwrap();
    a.run("options.original", json!({"reply": how}));
    a.run("list.open", json!({"key": open}));
    a.run("mail.reply", json!({}));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let c = a.session.compose.clone().unwrap();
    let rect = |n: usize| ctx.read_response(crate::reading::cell_box(c.id, n)).map(|r| r.rect).unwrap_or_else(|| panic!("block {n} is drawn"));
    let blocks = [rect(0), rect(cell_with(&a, "Dear artists"))];
    // Typed into its header, that changes where it stands; the text doesn't.
    if how != "include" {
        ctx.memory_mut(|m| m.request_focus(crate::reading::cell_box(c.id, 0)));
        frame_sized(&ctx, &mut a, vec![], SIZE);
        frame_sized(&ctx, &mut a, vec![Event::Text("Seen. ".into())], SIZE);
        frame_sized(&ctx, &mut a, vec![], SIZE);
        let now = a.session.compose.as_ref().unwrap();
        assert!(now.quote.as_ref().is_some_and(|q| q.cell(0).is_some_and(|(t, _)| t.contains("Seen."))), "{how}");
        assert_eq!(now.body, c.body, "{how}");
    }
    let _ = std::fs::remove_dir_all(dir);
    (blocks, c, shapes)
}

#[test]
fn an_original_set_off_is_drawn_so() {
    let ([_, plain], c, _) = drawn("include");
    assert!(c.body.contains("Subject: "));
    let ([_, indented], c, _) = drawn("indent");
    assert!(!c.body.contains("Subject: ") && c.quote.unwrap().cell(0).unwrap().0.contains("Subject: "));
    assert!((indented.min.x - plain.min.x - 40.0).abs() < 1.0, "{plain:?} {indented:?}");
    let ([header, lined], _, shapes) = drawn("prefix");
    assert!(lined.min.x > plain.min.x && lined.min.x < indented.min.x);
    // The line down its side, from its header to its end.
    let line = shapes.iter().filter_map(|s| if let egui::Shape::Rect(r) = s { Some(r.rect) } else { None });
    let line =
        line.filter(|r| r.width() == 2.0 && r.min.x < header.min.x && r.min.y <= header.min.y).max_by(|a, b| a.height().total_cmp(&b.height()));
    let line = line.expect("the line is drawn");
    assert!(line.max.y >= lined.max.y, "{line:?} {lined:?}");
}
