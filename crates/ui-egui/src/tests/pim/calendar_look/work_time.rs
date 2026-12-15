// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: File › Options › Calendar: the days worked and each day's own hours.

use super::*;
use crate::backstage::Page;
use crate::tests::pim::calendar_hours::settle;
use crate::tests::pim::calendar_menu::texts;
use crate::tests::tour::open_at;

/// The Options page at Calendar, drawn tall enough for every row.
fn calendar_options(name: &str) -> (MailApp, std::path::PathBuf, egui::Context, egui::Vec2) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    open_at(&mut a, Page::Options, "calendar");
    (a, dir, ctx, egui::vec2(1280.0, 3000.0))
}

/// The Work days row has a box for each day of the week; a click on one asks for the days with
/// it flipped, and the last day worked can't be unticked.
#[test]
fn work_days_row_toggles_a_day() {
    let (mut a, dir, ctx, size) = calendar_options("work-days-row");
    settle(&ctx, &mut a, size);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(drawn.iter().any(|t| t == "Work days"), "the row: {drawn:?}");
    for day in ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"] {
        assert!(drawn.iter().any(|t| t == day), "{day}'s box");
    }
    let at = settled_text_at(&ctx, &mut a, "Wednesday", size).unwrap();
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!(a.session.work_time().days, 0b001_1011, "Monday, Tuesday, Thursday, Friday");
    let at = settled_text_at(&ctx, &mut a, "Sunday", size).unwrap();
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!(a.session.work_time().days, 0b101_1011, "and Sunday");
    // One day left: it stays.
    a.run("calendar.workHours", json!({"days": [2]}));
    let at = settled_text_at(&ctx, &mut a, "Wednesday", size).unwrap();
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!(a.session.work_time().days, 0b000_0100);
    let _ = std::fs::remove_dir_all(dir);
}

/// The switch turns the one Working hours row into a row for each day worked.
#[test]
fn each_day_switch_shows_a_row_per_day_worked() {
    let (mut a, dir, ctx, size) = calendar_options("each-day-row");
    a.run("calendar.workHours", json!({"days": [0, 2, 4]}));
    settle(&ctx, &mut a, size);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(drawn.iter().any(|t| t == "Working hours"), "one row for all");
    assert!(drawn.iter().any(|t| t == "Different hours each day"));
    a.run("calendar.workHours", json!({"eachDay": true}));
    settle(&ctx, &mut a, size);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(!drawn.iter().any(|t| t == "Working hours"), "the one row is gone");
    let rows = |day: &str| drawn.iter().filter(|t| *t == day).count();
    // Each day worked has its row (the days' boxes above have their names too).
    assert_eq!((rows("Monday"), rows("Wednesday"), rows("Friday")), (2, 2, 2), "{drawn:?}");
    assert_eq!((rows("Tuesday"), rows("Thursday")), (1, 1), "a day off has its box only");
    a.run("calendar.workHours", json!({"day": 4, "end": "13:00"}));
    settle(&ctx, &mut a, size);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(drawn.iter().any(|t| t == "13:00"), "Friday's own end");
    let _ = std::fs::remove_dir_all(dir);
}
