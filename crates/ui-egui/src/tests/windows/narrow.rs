// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the File page in a narrow window.

use super::*;

/// The cards of its Options and of Open & Export are as wide as the room there is: their controls go
/// under their words, none past the window's edge.
#[test]
fn a_narrow_window_cuts_no_setting_off() {
    let (mut a, dir) = app("file-page-narrow");
    a.ui.language = "de".into();
    a.run("view.animations", json!({"on": false}));
    let ctx = egui::Context::default();
    let size = egui::vec2(940.0, 3000.0);
    frame_sized(&ctx, &mut a, vec![], size);
    for (page, section) in
        [(crate::backstage::Page::Options, "general"), (crate::backstage::Page::Options, "mail"), (crate::backstage::Page::Open, "")]
    {
        crate::tests::tour::open_at(&mut a, page, section);
        for _ in 0..4 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let past: Vec<String> = frame_shapes(&ctx, &mut a, vec![], size)
            .iter()
            .filter_map(|s| {
                if let egui::Shape::Text(t) = s { Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))) } else { None }
            })
            // Between the title bar and the status bar.
            .filter(|(_, r)| r.max.x > size.x - 20.0 && r.min.y > 60.0 && r.max.y < size.y - 30.0)
            .map(|(text, _)| text)
            .collect();
        assert!(past.is_empty(), "{section}: {past:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
