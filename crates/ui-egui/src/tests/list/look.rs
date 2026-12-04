// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: how the message list looks, every other message shaded.

use super::*;

/// The rows the list shades when every other message is: the second, fourth… message under each
/// heading.
fn shaded_rows(a: &MailApp) -> usize {
    let mut place = 0usize;
    let mut shaded = 0;
    for r in a.session.rows() {
        if matches!(r, quatrelle_engine::Row::Message { .. }) {
            place += 1;
            shaded += usize::from(place.is_multiple_of(2));
        } else {
            place = 0;
        }
    }
    shaded
}

/// The rows drawn on the striped shade.
fn drawn_shaded(ctx: &egui::Context, a: &mut MailApp) -> usize {
    let tall = egui::vec2(1280.0, 4000.0);
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], tall);
    }
    let shade = crate::theme::striped_row(&crate::theme::Tokens::light());
    frame_shapes(ctx, a, vec![], tall).iter().filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == shade)).count()
}

/// Off at first: no row is shaded. Switched on, every other message is, in the cards and in the
/// table alike, counted again under each heading (#352).
#[test]
fn every_other_message_is_shaded_when_asked() {
    let (mut a, dir) = app("striped-list");
    a.ui.dark = Some(false);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.session.selection.clear();
    let expected = shaded_rows(&a);
    assert!(expected > 1, "the sample has messages to shade");
    for layout in ["cards", "table"] {
        a.run("view.listLayout", json!({"value": layout}));
        a.run("view.stripedList", json!({"on": false}));
        assert_eq!(drawn_shaded(&ctx, &mut a), 0, "{layout}: nothing shaded at first");
        a.run("view.stripedList", json!({"on": true}));
        assert_eq!(drawn_shaded(&ctx, &mut a), expected, "{layout}: every other message");
    }
    let _ = std::fs::remove_dir_all(dir);
}
