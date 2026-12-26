// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: conditional formatting in the list: drawn in the cards and in the table, said to a
//! screen reader, looked at once for a row, and its dialogs.

use super::columns::choosing::{picture, rows_said};
use super::*;
use crate::dialogs::Dialog;

const SIZE: egui::Vec2 = egui::vec2(1600.0, 900.0);

fn laid(name: &str, layout: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.readingPane", json!({"value": "bottom"}));
    a.run("view.listLayout", json!({"value": layout}));
    (a, dir, ctx)
}

fn rules(a: &mut MailApp, rules: serde_json::Value) {
    a.session.run("view.formatting", &json!({"rules": rules})).unwrap();
}

/// The first text drawn that is `words`: its font, its colour and whether it's in italics.
fn drawn(ctx: &egui::Context, a: &mut MailApp, words: &str) -> (egui::FontId, egui::Color32, bool) {
    frame_sized(ctx, a, vec![], SIZE);
    let shapes = frame_shapes(ctx, a, vec![], SIZE);
    let found = shapes.iter().find_map(|s| match s {
        egui::Shape::Text(t) if t.galley.text() == words => {
            let f = &t.galley.job.sections[0].format;
            Some((f.font_id.clone(), f.color, f.italics))
        }
        _ => None,
    });
    found.unwrap_or_else(|| panic!("{words} drawn"))
}

/// Unread and expired mail look as they always did with no rule; turned off, unread mail is as
/// read mail is; a rule gives its colour, its italics and its ground, in the cards and in the table.
#[test]
fn rules_change_the_rows_in_both_layouts() {
    for layout in ["cards", "table"] {
        let (mut a, dir, ctx) = laid(&format!("formatting-{layout}"), layout);
        let subject = a.session.list[0].subject.clone();
        let t = a.ui.tokens;
        let (font, color, italic) = drawn(&ctx, &mut a, &subject);
        assert_eq!((font, color, italic), (crate::theme::bold(13.0), a.ui.tokens.accent, false), "{layout}: unread");
        a.run("view.formatting", json!({"unread": false}));
        let (font, color, _) = drawn(&ctx, &mut a, &subject);
        assert_eq!((font, color), (crate::theme::regular(13.0), a.ui.tokens.text), "{layout}: turned off");
        rules(&mut a, json!([{"name": "Late", "states": ["unread"], "look": {"color": 4, "fill": 5, "italic": true, "bold": true}}]));
        let (font, color, italic) = drawn(&ctx, &mut a, &subject);
        assert!(italic && font == crate::theme::bold(13.0) && color != t.text && color != t.accent, "{layout}: {color:?}");
        let wash = crate::theme::category_wash(&a.ui.tokens, crate::theme::category_color(5, a.ui.tokens.dark));
        let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
        assert!(shapes.iter().any(|s| matches!(s, egui::Shape::Rect(r) if r.fill == wash)), "{layout}: its ground");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The rules are looked at once for a row: not again for the frames after, whatever moves, but
/// again when the list or the rules change, or the minute.
#[test]
fn rules_are_looked_at_once_for_a_row() {
    let (mut a, dir, ctx) = laid("formatting-once", "table");
    frame_sized(&ctx, &mut a, vec![], SIZE);
    assert_eq!(a.ui.row_styles.worked_out, 0, "none without a rule");
    rules(&mut a, json!([{"name": "Late", "states": ["unread"], "look": {"bold": true}}]));
    for _ in 0..3 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let once = a.ui.row_styles.worked_out;
    assert!(once > 0 && once <= a.session.list.len(), "{once}");
    for i in 0..30 {
        frame_sized(&ctx, &mut a, vec![Event::PointerMoved(egui::pos2(500.0, 300.0 + i as f32))], SIZE);
    }
    assert_eq!(a.ui.row_styles.worked_out, once, "thirty frames later");
    let key = a.session.list[0].key.to_id();
    a.session.run("list.rowAction", &json!({"key": key, "action": "flag"})).unwrap();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    let changed = a.ui.row_styles.worked_out;
    assert!(changed > once, "the list changed");
    let (now, offset) = (a.session.clock.now, a.session.clock.offset);
    a.session.set_clock(now + 60, offset);
    // The window's own frames set the clock: the rows are asked for as a frame does.
    let (s, m) = (&a.session, a.session.list[0].clone());
    a.ui.row_styles.begin(s);
    a.ui.row_styles.of(s, &m, true);
    assert_eq!(a.ui.row_styles.worked_out, changed + 1, "a minute later");
    a.ui.row_styles.begin(s);
    a.ui.row_styles.of(s, &m, true);
    assert_eq!(a.ui.row_styles.worked_out, changed + 1, "and only then");
    let _ = std::fs::remove_dir_all(dir);
}

/// A screen reader hears the names of the rules that hold for a row, in both layouts.
#[test]
fn a_screen_reader_hears_the_rules() {
    for layout in ["cards", "table"] {
        let (mut a, dir, ctx) = laid(&format!("formatting-heard-{layout}"), layout);
        let from = a.session.list[0].from.email.clone();
        rules(&mut a, json!([{"name": "Ana's mail", "conditions": [{"if": "from", "value": from}], "look": {"color": 0}}]));
        let subject = a.session.list[0].subject.clone();
        let said = rows_said(&ctx, &mut a);
        assert!(said.iter().any(|r| r.contains(&subject) && r.ends_with("Ana's mail")), "{layout}: {said:?}");
        assert!(said.iter().any(|r| !r.contains("Ana's mail")), "{layout}: only those it holds for");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The dialogs: a new rule needs a name, something to look at and a look, says what it lacks, and
/// once saved the list of rules is back with it.
#[test]
fn a_rule_is_written_in_its_form() {
    let (mut a, dir, ctx) = laid("formatting-form", "table");
    a.ui.dialog = Some(Dialog::Formatting);
    let new = settled_text_at(&ctx, &mut a, "New rule…", SIZE).expect("New rule…");
    click_at(&ctx, &mut a, new, 1, SIZE);
    let save = settled_text_at(&ctx, &mut a, "Save", SIZE).expect("Save");
    click_at(&ctx, &mut a, save, 1, SIZE);
    assert!(settled_text_at(&ctx, &mut a, "Give the rule a name", SIZE).is_some());
    let Some(Dialog::EditFormat(f)) = &mut a.ui.dialog else { panic!("the form") };
    f.name = "Late".into();
    for (tick, lacks) in [("Overdue", "Add what the rule looks at"), ("Bold", "Choose how these messages look")] {
        let save = settled_text_at(&ctx, &mut a, "Save", SIZE).expect("Save");
        click_at(&ctx, &mut a, save, 1, SIZE);
        assert!(settled_text_at(&ctx, &mut a, lacks, SIZE).is_some(), "{lacks}");
        let at = settled_text_at(&ctx, &mut a, tick, SIZE).expect(tick);
        click_at(&ctx, &mut a, at, 1, SIZE);
    }
    let save = settled_text_at(&ctx, &mut a, "Save", SIZE).expect("Save");
    click_at(&ctx, &mut a, save, 1, SIZE);
    let kept = &a.session.prefs.formatting;
    assert!(kept.len() == 1 && kept[0].name == "Late" && kept[0].look.bold && kept[0].enabled, "{kept:?}");
    assert!(settled_text_at(&ctx, &mut a, "Late", SIZE).is_some(), "the list again");
    assert!(matches!(a.ui.dialog, Some(Dialog::Formatting)));
    let _ = std::fs::remove_dir_all(dir);
}

/// The list with rules, the dialogs, light and dark, as the screen shows them: written to
/// `MC_PICTURES` as PNGs, to be looked at (as `the_columns_in_pixels`).
#[test]
#[ignore]
fn the_formatting_in_pixels() {
    let to = std::path::PathBuf::from(std::env::var("MC_PICTURES").expect("MC_PICTURES: a folder"));
    for (name, dark, lang, layout, dialog) in [
        ("formatting-table", false, "en", "table", 0),
        ("formatting-table-dark", true, "en", "table", 0),
        ("formatting-cards", false, "fr", "cards", 0),
        ("formatting-cards-dark", true, "fr", "cards", 0),
        ("formatting-list", false, "fr", "table", 1),
        ("formatting-form", true, "fr", "table", 2),
        ("formatting-list-he", false, "he", "table", 1),
    ] {
        let (mut a, dir, _) = laid(name, layout);
        a.run("view.readingPane", json!({"value": if layout == "cards" { "right" } else { "off" }}));
        let of = |i: usize| a.session.list[i].from.email.clone();
        let from: Vec<String> = (0..5).map(of).collect();
        let one =
            |i: usize, name: &str, look: serde_json::Value| json!({"name": name, "conditions": [{"if": "from", "value": from[i]}], "look": look});
        let all = json!([
            one(0, "Sam's mail", json!({"color": 5, "italic": true})),
            one(1, "Zoe's mail", json!({"color": 0, "fill": 5})),
            one(2, "The printer's", json!({"color": 3, "bold": true, "fill": 3})),
            one(3, "Done with", json!({"strike": true})),
            one(4, "Pale", json!({"color": 7, "fill": 2})),
        ]);
        rules(&mut a, all);
        a.ui.dark = Some(dark);
        a.ui.language = lang.into();
        a.ui.dialog = match dialog {
            0 => None,
            1 => Some(Dialog::Formatting),
            _ => Some(Dialog::EditFormat(Box::new(crate::dialogs::FormatForm::of(1, &a.session.prefs.formatting[1])))),
        };
        picture(&mut a, egui::vec2(1200.0, 800.0), &to.join(format!("{name}.png")));
        let _ = std::fs::remove_dir_all(dir);
    }
}
