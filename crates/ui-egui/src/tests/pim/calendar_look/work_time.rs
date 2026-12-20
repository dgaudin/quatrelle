// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: File › Options › Calendar: the days worked, each day's own hours, and the time zone
//! they're in.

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

/// The Time zone row says the offset of the zone the work hours are in; only a mailbox's kept
/// there (its hours would run past midnight here) has the button, after the offset as they read,
/// and a click on it puts the hours back in this computer's zone.
#[test]
fn options_time_zone_row_shows_the_offset_and_a_button() {
    let (mut a, dir, ctx, size) = calendar_options("work-zone-row");
    settle(&ctx, &mut a, size);
    let button = "Use this computer's time zone";
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(drawn.iter().any(|t| t == "Time zone") && drawn.iter().any(|t| t == "This computer's"), "the row: {drawn:?}");
    assert!(drawn.iter().any(|t| t == "UTC"), "this computer's offset: {drawn:?}");
    assert!(!drawn.iter().any(|t| t == button), "no button in this computer's zone");
    a.session.prefs.calendar_look.work_zone = Some(quatrelle_engine::model::pim::work_hours::WorkZone { bias: 600, ..Default::default() });
    settle(&ctx, &mut a, size);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], size));
    assert!(drawn.iter().any(|t| t == "Your mailbox's: the hours run past midnight in this computer's"), "{drawn:?}");
    let (Some(offset), Some(at)) = (settled_text_at(&ctx, &mut a, "UTC−10:00", size), settled_text_at(&ctx, &mut a, button, size)) else {
        panic!("the offset and the button: {drawn:?}")
    };
    assert!(offset.x < at.x, "the offset before the button: {offset:?} {at:?}");
    click_at(&ctx, &mut a, at, 1, size);
    assert_eq!((a.session.prefs.calendar_look.work_zone.clone(), a.session.prefs.calendar_look.work_set), (None, true));
    settle(&ctx, &mut a, size);
    assert!(!texts(&frame_shapes(&ctx, &mut a, vec![], size)).iter().any(|t| t == button), "back here: no button");
    let _ = std::fs::remove_dir_all(dir);
}
