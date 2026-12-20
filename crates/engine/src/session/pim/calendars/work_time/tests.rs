// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the days worked and the hours of each day.

use serde_json::json;

use super::*;
use crate::tests::{NOW, done, sample_session};
use crate::{CmdError, NextFree};

/// 2026-10-19 was a Monday.
const MONDAY: i64 = 20_745;

fn week_of(s: &mut Session, mode: &str) {
    s.run("calendar.view", &json!({"mode": mode, "date": "2026-10-21"})).unwrap();
}

#[test]
fn the_working_week_starts_after_the_days_off() {
    assert_eq!(week_from(0b001_1111), [0, 1, 2, 3, 4], "Monday to Friday");
    assert_eq!(week_from(0b100_1111), [6, 0, 1, 2, 3], "Sunday to Thursday");
    assert_eq!(week_from(0b111_1111), [0, 1, 2, 3, 4, 5, 6], "every day: from Monday");
    assert_eq!(week_from(0b001_0101), [0, 2, 4], "Monday, Wednesday, Friday");
    assert!(week_from(0).is_empty());
}

#[test]
fn work_days_are_set_by_command() {
    let mut s = sample_session("work-days");
    let r = s.run("calendar.workHours", &json!({})).unwrap();
    assert_eq!(r["days"], json!([0, 1, 2, 3, 4]));
    assert!(r.get("eachDay").is_none(), "{r}");
    let r = s.run("calendar.workHours", &json!({"days": [6, 0, 1, 2, 3]})).unwrap();
    assert_eq!(r["days"], json!([0, 1, 2, 3, 6]), "{r}");
    assert_eq!(s.work_time().days, 0b100_1111);
    for bad in [json!({"days": []}), json!({"days": [7]}), json!({"days": "x"}), json!({"days": [-1]}), json!({"days": ["a"]})] {
        assert!(matches!(s.run("calendar.workHours", &bad), Err(CmdError::Params(_))), "{bad}");
        assert_eq!(s.work_time().days, 0b100_1111, "{bad} changed nothing");
    }
    // A refusal later in the same call changes nothing of it.
    assert!(s.run("calendar.workHours", &json!({"days": [0], "start": "19:00"})).is_err());
    assert_eq!(s.work_time().days, 0b100_1111);
    done(s);
}

#[test]
fn the_work_week_shows_the_days_worked_alone() {
    let mut s = sample_session("work-week");
    week_of(&mut s, "workWeek");
    assert_eq!(s.cal_days(), (MONDAY, MONDAY + 5));
    s.run("calendar.workHours", &json!({"days": [0, 2, 4]})).unwrap();
    assert_eq!(s.cal_day_list(), [MONDAY, MONDAY + 2, MONDAY + 4]);
    assert_eq!(s.cal_days(), (MONDAY, MONDAY + 5), "first, last + 1");
    s.run("calendar.workHours", &json!({"days": [6, 0, 1, 2, 3]})).unwrap();
    assert_eq!(s.work_week_days(), [MONDAY - 1, MONDAY, MONDAY + 1, MONDAY + 2, MONDAY + 3], "from the Sunday before");
    week_of(&mut s, "week");
    assert_eq!(s.cal_day_list(), (MONDAY..MONDAY + 7).collect::<Vec<_>>(), "the week shows all");
    done(s);
}

#[test]
fn each_day_hours_are_kept_and_summarised() {
    let mut s = sample_session("each-day");
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    assert!(s.hours_each_day());
    let r = s.run("calendar.workHours", &json!({"day": 4, "end": "13:00"})).unwrap();
    assert_eq!(r["eachDay"][4], json!({"day": 4, "start": "08:00", "end": "13:00"}), "{r}");
    assert_eq!(s.day_hours(4), (480, 780));
    assert_eq!(s.day_hours(0), (480, 1020));
    assert_eq!((s.work_summary().start, s.work_summary().end), (480, 1020));
    assert_eq!(s.work_periods().len(), 2);
    // One day's hours before the first and after the last: the summary spans them.
    s.run("calendar.workHours", &json!({"day": 1, "start": "07:00", "end": "18:00"})).unwrap();
    assert_eq!((s.work_summary().start, s.work_summary().end), (420, 1080));
    // The shading follows each day: Friday ends at 13:00.
    let monday = MONDAY * 86_400;
    let spans = s.work_spans(monday, monday + 7 * 86_400);
    assert_eq!(spans.len(), 5);
    assert_eq!(spans[4], (monday + 4 * 86_400 + 8 * 3600, monday + 4 * 86_400 + 13 * 3600));
    // One set of hours again: those most days had (Monday, Wednesday, Thursday: 08:00 to 17:00).
    s.run("calendar.workHours", &json!({"eachDay": false})).unwrap();
    assert!(!s.hours_each_day());
    assert_eq!(s.prefs.calendar_look.work_hours(), (480, 1020));
    // On a tie, the day nearest Monday's hours.
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    s.run("calendar.workHours", &json!({"days": [0, 1], "day": 0, "start": "09:00"})).unwrap();
    s.run("calendar.workHours", &json!({"day": 1, "start": "10:00"})).unwrap();
    s.run("calendar.workHours", &json!({"eachDay": false})).unwrap();
    assert_eq!(s.prefs.calendar_look.work_hours(), (540, 1020), "Monday's");
    done(s);
}

#[test]
fn hours_given_for_all_reach_every_day() {
    let mut s = sample_session("each-day-all");
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    s.run("calendar.workHours", &json!({"day": 4, "end": "13:00"})).unwrap();
    s.run("calendar.workHours", &json!({"start": "09:00"})).unwrap();
    assert_eq!(s.day_hours(4), (540, 1020), "every day's");
    assert_eq!(s.day_hours(0), (540, 1020));
    done(s);
}

#[test]
fn day_hours_without_each_day_is_refused() {
    let mut s = sample_session("each-day-refused");
    assert!(matches!(s.run("calendar.workHours", &json!({"day": 4, "end": "13:00"})), Err(CmdError::Params(_))));
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    for bad in [json!({"day": 7, "end": "13:00"}), json!({"day": "x"}), json!({"day": 4, "start": "18:00"}), json!({"eachDay": "yes"})] {
        assert!(matches!(s.run("calendar.workHours", &bad), Err(CmdError::Params(_))), "{bad}");
    }
    assert_eq!(s.day_hours(4), (480, 1020), "nothing changed");
    done(s);
}

#[test]
fn next_free_follows_the_days_and_the_hours() {
    let mut s = sample_session("next-free-days");
    // Four weeks on, past anything the sample calendar holds.
    let day = |d: i64| MONDAY + 28 + d;
    let at = |d: i64, h: i64| day(d) * 86_400 + h * 3600;
    s.run("calendar.workHours", &json!({"eachDay": true})).unwrap();
    s.run("calendar.workHours", &json!({"day": 2, "end": "13:00"})).unwrap();
    // Wednesday 12:00, two hours: that day ends at 13:00, so Thursday 08:00 (the sample's
    // stand-up on Monday, Wednesday and Friday mornings would be in the way of a Friday's).
    let found = s.next_free_time("sample", &[], at(2, 12), 7200, None);
    assert_eq!(found, NextFree::At(at(3, 8)));
    // A Sunday worked: the one offered from Saturday noon.
    s.run("calendar.workHours", &json!({"days": [0, 1, 2, 3, 4, 6]})).unwrap();
    let found = s.next_free_time("sample", &[], at(5, 12), 3600, None);
    assert_eq!(found, NextFree::At(at(6, 8)), "{found:?} (now {NOW})");
    done(s);
}

#[test]
fn odd_work_settings_read_as_the_first_ones() {
    let mut s = sample_session("odd-work");
    for days in [0, 255] {
        s.prefs.calendar_look.work_days = days;
        assert_eq!(s.work_time().days, 0b001_1111, "{days}");
        assert_eq!(s.work_week_days().len(), 5);
    }
    s.prefs.calendar_look.day_hours.insert(0, crate::DayHours { start: 900, end: 60 });
    assert!(!s.hours_each_day());
    assert_eq!(s.day_hours(0), (480, 1020));
    assert!(s.work_json().get("eachDay").is_none());
    done(s);
}

#[test]
fn week_numbers_command_toggles_and_is_kept() {
    let mut s = sample_session("week-numbers");
    assert!(!s.prefs.calendar_look.week_numbers, "off at first");
    assert_eq!(s.run("calendar.weekNumbers", &json!({"on": true})).unwrap()["on"], true);
    assert_eq!(s.run("calendar.weekNumbers", &json!({})).unwrap()["on"], false, "the other way");
    s.run("calendar.weekNumbers", &json!({"on": true})).unwrap();
    let saved = serde_json::to_value(&s.prefs).unwrap();
    assert_eq!(saved["calendarLook"]["weekNumbers"], true, "{saved}");
    let back: crate::Prefs = serde_json::from_value(saved).unwrap();
    assert!(back.calendar_look.week_numbers);
    // Off, it isn't written: the file is as it was.
    s.run("calendar.weekNumbers", &json!({"on": false})).unwrap();
    assert!(serde_json::to_value(&s.prefs).unwrap()["calendarLook"].get("weekNumbers").is_none());
}
