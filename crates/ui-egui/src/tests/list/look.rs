// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: how the message list looks: every other message shaded, the categories by name, a
//! tagged message tinted.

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

/// The sample's second message in Work and Personal, its third Important; none selected, the
/// reading pane at the bottom.
fn tagged(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    a.ui.dark = Some(false);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    // The reading pane at the bottom: the table as wide as the window, with its Categories column.
    a.run("view.readingPane", json!({"value": "bottom"}));
    for (i, categories) in [(1, &["Work", "Personal"][..]), (2, &["Important"][..])] {
        let k = a.session.list[i].key.clone();
        a.run("list.select", json!({"key": k.to_id()}));
        for c in categories {
            a.run("mail.categorize", json!({"category": c}));
        }
    }
    a.session.selection.clear();
    (a, dir, ctx)
}

/// The list's shapes once settled, in a window tall enough for every row.
fn list_shapes(ctx: &egui::Context, a: &mut MailApp) -> Vec<egui::Shape> {
    let tall = egui::vec2(1280.0, 4000.0);
    for _ in 0..3 {
        frame_sized(ctx, a, vec![], tall);
    }
    frame_shapes(ctx, a, vec![], tall)
}

fn filled(shapes: &[egui::Shape], fill: egui::Color32) -> usize {
    shapes.iter().filter(|s| matches!(s, egui::Shape::Rect(r) if r.fill == fill)).count()
}

/// Show category names in the list: each category a label of its colour with its name, in a
/// card and in the table's column (#356); off, dots as before. A screen reader hears them by
/// name either way.
#[test]
fn categories_are_shown_by_name_when_asked() {
    let (mut a, dir, ctx) = tagged("category-names");
    let t = crate::theme::Tokens::light();
    let work = crate::theme::category_label_fill(&t, crate::theme::category_color(1, false));
    let important = crate::theme::category_label_fill(&t, crate::theme::category_color(0, false));
    let named = |shapes: &[egui::Shape], name: &str| shapes.iter().any(|s| matches!(s, egui::Shape::Text(x) if x.galley.text() == name));
    let shapes = list_shapes(&ctx, &mut a);
    assert_eq!(filled(&shapes, work), 0, "dots at first");
    for layout in ["cards", "table"] {
        a.run("view.listLayout", json!({"value": layout}));
        a.run("view.categoryNames", json!({"on": true}));
        let shapes = list_shapes(&ctx, &mut a);
        assert_eq!((filled(&shapes, work), filled(&shapes, important)), (1, 1), "{layout}: a label each");
        for name in ["Work", "Personal", "Important"] {
            assert!(named(&shapes, name), "{layout}: {name} by name");
        }
        a.run("view.categoryNames", json!({"on": false}));
    }
    ctx.enable_accesskit();
    frame(&ctx, &mut a, vec![]);
    let rows = super::selecting::list_rows(&ctx, &mut a);
    assert!(rows.iter().any(|(said, _)| said.ends_with(", Work, Personal") || said.ends_with(", Personal, Work")), "{rows:?}");
    assert!(rows.iter().any(|(said, _)| said.ends_with(", Important")), "{rows:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Tint messages in their category's colour: a tagged message's row on a wash of its first
/// category's colour, in the cards and the table, in place of a striped list's shade (#356).
#[test]
fn a_tagged_message_is_tinted_when_asked() {
    let (mut a, dir, ctx) = tagged("category-tint");
    let t = crate::theme::Tokens::light();
    let wash = |i: u8| crate::theme::category_wash(&t, crate::theme::category_color(i, false));
    let first = a.session.categories_of(&a.session.list[1]).first().map(|c| c.color).unwrap();
    for layout in ["cards", "table"] {
        a.run("view.listLayout", json!({"value": layout}));
        a.run("view.categoryTint", json!({"on": false}));
        let shapes = list_shapes(&ctx, &mut a);
        assert_eq!(filled(&shapes, wash(first)) + filled(&shapes, wash(0)), 0, "{layout}: none at first");
        a.run("view.categoryTint", json!({"on": true}));
        a.run("view.stripedList", json!({"on": true}));
        let shapes = list_shapes(&ctx, &mut a);
        assert_eq!((filled(&shapes, wash(first)), filled(&shapes, wash(0))), (1, 1), "{layout}: each tagged row");
        a.run("view.stripedList", json!({"on": false}));
    }
    let _ = std::fs::remove_dir_all(dir);
}
