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
