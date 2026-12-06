// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the spelling dialog (F7) as it's laid out.

use super::*;

/// Review 1.8, Z5-3: the spelling dialog's actions (Change, Ignore once…) are above its Close
/// button or beside it, never under it (the first row of buttons a dialog draws takes its foot).
#[test]
fn the_spelling_actions_are_never_under_close() {
    let (mut a, dir) = app("spelling-rows");
    assert!(crate::spellcheck::load_for_test(), "the dictionaries read");
    a.run("mail.new", json!({}));
    a.run("compose.update", json!({"to": "ann@x.example", "subject": "Plan", "body": "Le servveur de la salle"}));
    let ctx = egui::Context::default();
    a.ui.dialog = Some(Dialog::spelling());
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], size);
    }
    let shapes = frame_shapes(&ctx, &mut a, vec![], size);
    let at = |text: &str| {
        shapes
            .iter()
            .rev()
            .find_map(|s| match s {
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.rect.translate(t.pos.to_vec2())),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{text} drawn"))
    };
    let (change, close) = (at("Change"), at("Close"));
    assert!(change.center().y <= close.center().y + 1.0, "Change at {change:?}, under Close at {close:?}");
    let _ = std::fs::remove_dir_all(dir);
}
