// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the weeks' numbers in the month grids, and the day the weeks start on.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 800.0);

/// The calendar's Month view for October 2026, settled.
fn month_view(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "month"}));
    for _ in 0..4 {
        clipped_texts(&ctx, &mut a, SIZE);
    }
    (a, dir, ctx)
}

/// How many times each of the weeks 40 to 43 is drawn (October 2026's first rows, Monday first: the
/// side pane shows November's under, whose own start the last two share).
fn drawn_weeks(ctx: &egui::Context, a: &mut MailApp) -> Vec<usize> {
    for _ in 0..3 {
        clipped_texts(ctx, a, SIZE);
    }
    let texts = clipped_texts(ctx, a, SIZE);
    (40..=43).map(|w| texts.iter().filter(|t| t.text == w.to_string()).count()).collect()
}

/// The Month view carries the weeks' ISO numbers in a gutter before its days, beside the line of
/// their numbers; none at first.
#[test]
fn month_view_shows_week_numbers_when_asked() {
    let (mut a, dir, ctx) = month_view("month-week-numbers");
    // Weeks from Monday (the window's English starts them on Sunday): the number of the Monday's
    // row is its own.
    a.run("calendar.firstDay", json!({"day": 0}));
    assert_eq!(drawn_weeks(&ctx, &mut a), [0; 4], "no numbers at first");
    a.run("calendar.weekNumbers", json!({"on": true}));
    // The navigator at the side and the Month view each draw them.
    assert_eq!(drawn_weeks(&ctx, &mut a), [2; 4]);
    // In the Month view, week 41 is at the left of Monday the 5th, on its day numbers' line.
    let texts = clipped_texts(&ctx, &mut a, SIZE);
    let week = texts.iter().filter(|t| t.text == "41").max_by(|x, y| x.rect.left().total_cmp(&y.rect.left())).expect("week 41 in the Month view");
    let monday = texts
        .iter()
        .filter(|t| t.text == "5" && t.rect.left() > week.rect.right() && t.rect.left() < week.rect.right() + 60.0)
        .min_by(|x, y| (x.rect.center().y - week.rect.center().y).abs().total_cmp(&(y.rect.center().y - week.rect.center().y).abs()))
        .expect("Monday the 5th beside it");
    assert!((monday.rect.center().y - week.rect.center().y).abs() < 1.0, "week {:?}, day {:?}", week.rect, monday.rect);
    a.run("calendar.weekNumbers", json!({"on": false}));
    assert_eq!(drawn_weeks(&ctx, &mut a), [0; 4], "and gone again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The small months at the side carry them too, the same ones.
#[test]
fn mini_month_shows_week_numbers() {
    let (mut a, dir, ctx) = month_view("mini-week-numbers");
    a.run("calendar.view", json!({"mode": "day"}));
    assert_eq!(drawn_weeks(&ctx, &mut a), [0; 4]);
    a.run("calendar.weekNumbers", json!({"on": true}));
    assert_eq!(drawn_weeks(&ctx, &mut a), [1; 4], "the navigator's rows");
    let _ = std::fs::remove_dir_all(dir);
}

/// The letters over the first small month's days, in the order they are drawn.
fn header_letters(ctx: &egui::Context, a: &mut MailApp) -> String {
    for _ in 0..3 {
        clipped_texts(ctx, a, SIZE);
    }
    let texts = clipped_texts(ctx, a, SIZE);
    // The pane at the left: its single letters, the topmost line of them.
    let letters: Vec<&Clipped> =
        texts.iter().filter(|t| t.text.chars().count() == 1 && t.text.chars().all(char::is_alphabetic) && t.rect.left() < 300.0).collect();
    let top = letters.iter().map(|t| t.rect.center().y).fold(f32::MAX, f32::min);
    let mut line: Vec<&Clipped> = letters.into_iter().filter(|t| (t.rect.center().y - top).abs() < 2.0).collect();
    line.sort_by(|x, y| x.rect.left().total_cmp(&y.rect.left()));
    line.iter().map(|t| t.text.as_str()).collect()
}

/// The small months start on the calendar's first day, and so do the date boxes' (they are told
/// it each frame).
#[test]
fn mini_month_and_date_box_start_on_the_first_day() {
    let (mut a, dir, ctx) = month_view("mini-first-day");
    a.run("calendar.view", json!({"mode": "day"}));
    // The sample's window is in English: Sunday first, as Outlook has it.
    assert_eq!(header_letters(&ctx, &mut a), "SMTWTFS");
    assert_eq!(crate::pim_dialogs::pickers::first_day(&ctx), 6);
    a.run("calendar.firstDay", json!({"day": 0}));
    assert_eq!(header_letters(&ctx, &mut a), "MTWTFSS");
    assert_eq!(crate::pim_dialogs::pickers::first_day(&ctx), 0);
    a.run("calendar.firstDay", json!({"day": 5}));
    assert_eq!(header_letters(&ctx, &mut a), "SSMTWTF", "from Saturday");
    a.run("calendar.firstDay", json!({"day": null}));
    assert_eq!(header_letters(&ctx, &mut a), "SMTWTFS", "the language's again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Month view's rows follow the first day: with weeks from Sunday a row's number is its
/// Monday's week (the one most of its days are in).
#[test]
fn month_view_starts_on_the_first_day_with_the_weeks_numbers_of_its_rows() {
    let (mut a, dir, ctx) = month_view("month-first-day");
    a.run("calendar.weekNumbers", json!({"on": true}));
    a.run("calendar.firstDay", json!({"day": 0}));
    assert_eq!(drawn_weeks(&ctx, &mut a), [2; 4], "from Monday: weeks 40 to 43 as ever");
    // From Sunday the rows are those of the Sundays 27 September to 1 November: the same weeks.
    a.run("calendar.firstDay", json!({"day": 6}));
    assert_eq!(drawn_weeks(&ctx, &mut a), [2; 4], "a Sunday's row is its Monday's week");
    assert_eq!(a.session.cal_days().0, quatrelle_engine::model::dates::days_from_civil(2026, 9, 27));
    let _ = std::fs::remove_dir_all(dir);
}

/// File › Options › Calendar names the first day, the language's until one is chosen, and lists
/// the work days from it.
#[test]
fn options_first_day_row_names_the_language_default() {
    use crate::backstage::Page;
    use crate::tests::tour::open_at;
    let (mut a, dir) = app("options-first-day");
    let ctx = egui::Context::default();
    open_at(&mut a, Page::Options, "calendar");
    let size = egui::vec2(1280.0, 3000.0);
    let drawn = |ctx: &egui::Context, a: &mut MailApp| -> Vec<String> {
        for _ in 0..4 {
            frame_shapes(ctx, a, vec![], size);
        }
        crate::tests::pim::calendar_menu::texts(&frame_shapes(ctx, a, vec![], size))
    };
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "First day of week"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "Sunday (as the interface language)"), "English starts its weeks on Sunday: {texts:?}");
    let x = |ctx: &egui::Context, a: &mut MailApp, name: &str| crate::tests::settled_text_at(ctx, a, name, size).map(|p| p.x).unwrap_or(f32::NAN);
    let (sunday, monday) = (x(&ctx, &mut a, "Sunday"), x(&ctx, &mut a, "Monday"));
    // The row is laid out from the right edge, its first day the rightmost.
    assert!(sunday > monday, "the work days from Sunday: {sunday} {monday}");
    a.run("calendar.firstDay", json!({"day": 0}));
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Monday"), "{texts:?}");
    assert!(!texts.iter().any(|t| t.contains("(as the interface language)")), "{texts:?}");
    let (saturday, sunday) = (x(&ctx, &mut a, "Saturday"), x(&ctx, &mut a, "Sunday"));
    assert!(saturday > sunday, "the work days from Monday end on Sunday: {saturday} {sunday}");
    let _ = std::fs::remove_dir_all(dir);
}
