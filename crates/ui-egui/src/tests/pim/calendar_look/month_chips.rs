// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the month view's appointments show whole lines.

use super::*;

/// The month view's appointments show their titles whole: in boxes 17 points tall, the text
/// started 2 points down and its lower part was cut off at the box's edge ("Storyboard" read
/// "Storvboard", in a system font whose lines are taller).
#[test]
fn the_month_view_shows_whole_lines_in_its_appointments() {
    let (mut a, dir) = app("month-chips");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "month"}));
    let size = egui::vec2(1280.0, 800.0);
    for _ in 0..3 {
        clipped_texts(&ctx, &mut a, size);
    }
    let texts = clipped_texts(&ctx, &mut a, size);
    // The appointments' titles: each cut to its own box, a short one.
    let titles: Vec<String> =
        a.session.agenda(NOW - 40 * 86_400, NOW + 40 * 86_400).iter().map(|i| i.summary.clone()).filter(|t| !t.is_empty()).collect();
    let chips: Vec<&Clipped> =
        texts.iter().filter(|c| c.clip.height() < 40.0 && c.clip.width() < 200.0 && titles.iter().any(|t| c.text.contains(t.as_str()))).collect();
    assert!(!chips.is_empty(), "the sample's month has appointments");
    let row = ctx.fonts_mut(|f| f.row_height(&crate::theme::regular(12.0)));
    for c in chips {
        // A whole line, with room above and below it.
        assert!(c.clip.height() >= row + 2.0, "{:?}: a box {} tall for a line {row} tall", c.text, c.clip.height());
        assert!(c.rect.top() >= c.clip.top() && c.rect.top() + row <= c.clip.bottom() + 0.01, "{:?} at {:?} in {:?}", c.text, c.rect, c.clip);
    }
    let _ = std::fs::remove_dir_all(dir);
}
