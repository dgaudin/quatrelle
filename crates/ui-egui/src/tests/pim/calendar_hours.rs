// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the hours of the Day and Week views as Calendar › View draws them: a finer time
//! scale makes an hour taller and a line shorter, only the working hours drawn (an appointment
//! outside them kept at their edge), the tasks due listed under the days, and Next 7 days; and
//! appointments dragged to another time in them.

use super::calendar_clicks::chip_rect;
use super::calendar_menu::{SIZE, day_view, shown, texts};
use super::*;
use crate::Action;
use crate::calendar::{HOUR, Pick};

/// A taller window, for the whole day's hours to be laid out.
const TALL: egui::Vec2 = egui::vec2(1280.0, 1600.0);

/// For the tour: the hours drawn the other ways (the finest scale, only the working hours, the
/// tasks due under the days), then the calendar's dialogs (Email calendar, Copy calendar, a
/// calendar's properties, the calendars shown saved as a group), each drawn once; back as before.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    a.run("calendar.view", json!({"mode": "week"}));
    a.run("calendar.timeScale", json!({"minutes": 5}));
    a.run("calendar.workHours", json!({"only": true}));
    a.run("calendar.dailyTasks", json!({"on": true}));
    frame(ctx, a, vec![]);
    a.run("calendar.timeScale", json!({"minutes": 30}));
    a.run("calendar.workHours", json!({"only": false}));
    a.run("calendar.dailyTasks", json!({"on": false}));
    let first = a.session.pim.get("sample").and_then(|p| p.calendars.first()).cloned();
    let mut dialogs = vec![Dialog::send_calendar(&a.session), Dialog::save_calendar_group("sample")];
    if let Some(c) = first {
        dialogs.push(Dialog::copy_calendar(&a.session, "sample", &c));
        dialogs.push(Dialog::CalendarProperties { account: "sample".into(), calendar: c.id.clone() });
    }
    for d in dialogs {
        a.ui.dialog = Some(d);
        frame(ctx, a, vec![]);
    }
    a.ui.dialog = None;
    crate::tests::scheduling::schedule_view::tour(a, ctx);
}

pub(super) fn settle(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) {
    for _ in 0..12 {
        frame_sized(ctx, a, vec![], size);
    }
}

/// At a quarter hour a line, an hour is twice as tall as at the half hour; a click on an empty
/// line selects a quarter hour, and a new appointment over it lasts a quarter hour.
#[test]
fn a_finer_time_scale_draws_taller_hours_and_shorter_lines() {
    let (mut a, dir, ctx) = day_view("time-scale", 0);
    settle(&ctx, &mut a, TALL);
    let lunch = shown(&a, "Lunch with Jun");
    let at_half = chip_rect(&ctx, &lunch).height();
    assert!((at_half - (HOUR - 2.0)).abs() < 1.0, "an hour's lunch, at the half hour: {at_half}");
    a.run("calendar.timeScale", json!({"minutes": 15}));
    settle(&ctx, &mut a, TALL);
    let chip = chip_rect(&ctx, &lunch);
    assert!((chip.height() - (2.0 * HOUR - 2.0)).abs() < 1.0, "twice as tall at a quarter hour: {}", chip.height());
    // The line just under the lunch's end (13:30 to 13:45), clicked.
    let below = egui::pos2(chip.center().x, chip.max.y + 1.0 + HOUR / 4.0);
    click_at(&ctx, &mut a, below, 1, TALL);
    match &a.ui.cal_pick {
        Some(Pick::Slot { half, last, .. }) => assert_eq!((*half, *last), (13 * 4 + 2, 13 * 4 + 2), "13:30, a quarter hour"),
        other => panic!("a line selected: {other:?}"),
    }
    match crate::calendar::new_event(&a.session, a.ui.cal_pick.as_ref()) {
        Action::Dialog(Dialog::Event(f)) => assert_eq!((f.start.as_str(), f.end.as_str()), ("13:30", "13:45")),
        _ => panic!("an appointment over it"),
    }
    // Another scale drops the selection: its lines aren't the same.
    a.run("calendar.timeScale", json!({"minutes": 60}));
    settle(&ctx, &mut a, TALL);
    assert!(a.ui.cal_pick.is_none(), "the quarter hour selected goes with the scale");
    let chip = chip_rect(&ctx, &lunch);
    assert!(chip.height() < HOUR / 2.0 + 1.0, "an hour a line: the lunch is a line tall: {}", chip.height());
    let _ = std::fs::remove_dir_all(dir);
}

/// Only the working hours: their times beside them and none outside; an appointment before them
/// kept at their top edge, still there to be clicked; the whole day again once it's off.
#[test]
fn only_the_working_hours_are_drawn() {
    let (mut a, dir, ctx) = day_view("work-hours", 0);
    let day = a.session.cal_days().0;
    let (y, m, d) = quatrelle_engine::model::dates::civil_from_days(day);
    a.run(
        "event.create",
        json!({"summary": "Early run", "start": format!("{y:04}-{m:02}-{d:02}T06:00"), "end": format!("{y:04}-{m:02}-{d:02}T06:30")}),
    );
    a.run("calendar.workHours", json!({"only": true, "start": "08:30", "end": "17:00"}));
    settle(&ctx, &mut a, TALL);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], TALL));
    for hour in ["09:00", "12:00", "16:00", "17:00"] {
        assert!(drawn.iter().any(|t| t == hour), "{hour} drawn: {drawn:?}");
    }
    for hour in ["06:00", "07:00", "18:00", "22:00"] {
        assert!(!drawn.iter().any(|t| t == hour), "{hour} isn't drawn");
    }
    let lunch = chip_rect(&ctx, &shown(&a, "Lunch with Jun"));
    let early = chip_rect(&ctx, &shown(&a, "Early run"));
    // The grid starts at 08:00 (the whole hour before 08:30): the lunch is 4.5 hours below it.
    let top = lunch.min.y - 1.0 - 4.5 * HOUR;
    assert!((early.min.y - 1.0 - top).abs() < 1.5, "the early run at the top edge: {early:?}, grid at {top}");
    assert!(early.height() >= 18.0);
    click_at(&ctx, &mut a, early.center(), 1, TALL);
    assert!(matches!(&a.ui.cal_pick, Some(Pick::Item { uid, .. }) if *uid == shown(&a, "Early run").uid), "still clicked");
    a.run("calendar.workHours", json!({"only": false}));
    settle(&ctx, &mut a, TALL);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], TALL));
    assert!(drawn.iter().any(|t| t == "07:00"), "the whole day again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Daily Task List: under the day, the tasks due on it and the late one, a tick that marks
/// one done; gone once it's off.
#[test]
fn the_daily_task_list_sits_under_the_days() {
    let (mut a, dir, ctx) = day_view("daily-tasks", 0);
    a.run("calendar.dailyTasks", json!({"on": true}));
    settle(&ctx, &mut a, SIZE);
    let shapes = frame_shapes(&ctx, &mut a, vec![], SIZE);
    let drawn = texts(&shapes);
    for task in ["Send the budget to Zoe", "Approve the poster proof"] {
        assert!(drawn.iter().any(|t| t == task), "{task} under today: {drawn:?}");
    }
    for not in ["Pay the print shop", "Listen to sound mix v3"] {
        assert!(!drawn.iter().any(|t| t == not), "{not}: done, or due another day");
    }
    // Its tick: at the row's left, before the subject.
    let left = shapes
        .iter()
        .rev()
        .find_map(|sh| match sh {
            egui::Shape::Text(t) if t.galley.text() == "Send the budget to Zoe" => Some(t.pos + t.galley.rect.left_center().to_vec2()),
            _ => None,
        })
        .expect("drawn");
    click_at(&ctx, &mut a, left - egui::vec2(9.0, 0.0), 1, SIZE);
    let budget = a.session.tasks("Send the budget", true).into_iter().next().expect("the budget task");
    assert!(budget.task.is_complete(), "ticked, done");
    settle(&ctx, &mut a, SIZE);
    assert!(!texts(&frame_shapes(&ctx, &mut a, vec![], SIZE)).iter().any(|t| t == "Send the budget to Zoe"), "done, it leaves the list");
    // Two days on, the sound mix.
    a.run("calendar.goto", json!({"step": 2}));
    settle(&ctx, &mut a, SIZE);
    assert!(texts(&frame_shapes(&ctx, &mut a, vec![], SIZE)).iter().any(|t| t == "Listen to sound mix v3"));
    a.run("calendar.dailyTasks", json!({"on": false}));
    settle(&ctx, &mut a, SIZE);
    assert!(!texts(&frame_shapes(&ctx, &mut a, vec![], SIZE)).iter().any(|t| t == "Listen to sound mix v3"), "off, no list");
    let _ = std::fs::remove_dir_all(dir);
}

/// Next 7 days: seven columns from today, whatever day of the week; the heading says the days.
#[test]
fn next_seven_days_starts_today() {
    let (mut a, dir, ctx) = day_view("next-seven", 0);
    a.ui.tab = crate::RibbonTab::Home;
    let at = settled_text_at(&ctx, &mut a, "Next 7 days", SIZE).expect("on Home");
    click_at(&ctx, &mut a, at, 1, SIZE);
    let today = quatrelle_engine::model::dates::today(&a.session.clock);
    assert_eq!((a.session.cal_mode, a.session.cal_days()), (quatrelle_engine::CalMode::SevenDays, (today, today + 7)));
    settle(&ctx, &mut a, SIZE);
    let drawn = texts(&frame_shapes(&ctx, &mut a, vec![], SIZE));
    let names = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    for d in today..today + 7 {
        let name = names[((d + 3).rem_euclid(7)) as usize];
        assert!(drawn.iter().any(|t| t == name), "{name}'s column");
    }
    assert!(drawn.iter().any(|t| t == &crate::calendar::heading(&a.session)), "the heading");
    let _ = std::fs::remove_dir_all(dir);
}

/// Outlook's drag and drop in the Day view: an appointment dragged an hour down moves an hour
/// later (and Undo puts it back), one dragged by its bottom edge ends later, Esc lets go, a
/// recurring one asks whether to move the occurrence or the series, and a meeting someone else
/// organizes doesn't move at all.
#[test]
fn appointments_are_dragged_to_another_time() {
    use crate::calendar::{HOUR, chip_id};
    let (mut a, dir) = app("drag-event");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "day"}));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let agenda = |a: &MailApp| a.session.agenda(NOW - 86_400, NOW + 2 * 86_400);
    let lunch = agenda(&a).into_iter().find(|i| i.summary == "Lunch with Jun").unwrap();
    assert!(lunch.movable && !lunch.organized && !lunch.recurring);
    let press = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let chip =
        |ctx: &egui::Context, item: &quatrelle_engine::AgendaItem| ctx.read_response(chip_id(item)).map(|r| r.rect).expect("the chip is drawn");
    // Once the day has scrolled to the working hours (the chips stay put).
    for _ in 0..20 {
        let before = chip(&ctx, &lunch);
        frame(&ctx, &mut a, vec![]);
        if chip(&ctx, &lunch) == before {
            break;
        }
    }
    // Taken by its middle, dragged an hour down, let go.
    let from = chip(&ctx, &lunch).center();
    let to = from + egui::vec2(0.0, HOUR);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut a, vec![press(from, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, 14.0))]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(to)]);
    let going = a.ui.cal_drag.as_ref().and_then(|d| d.to);
    assert_eq!(going, Some((lunch.start + 3600, lunch.end + 3600)), "the ghost an hour down");
    frame(&ctx, &mut a, vec![press(to, false)]);
    frame(&ctx, &mut a, vec![]);
    assert!(a.ui.cal_drag.is_none());
    let moved = a.session.find_event(&lunch.uid).unwrap().1.event.clone();
    assert_eq!((moved.start, moved.end), (lunch.start + 3600, lunch.end + 3600));
    assert!(a.session.notices.last().is_some_and(|n| n.text.contains("Moved to")), "{:?}", a.session.notices.last());
    a.run("edit.undo", json!({}));
    assert_eq!(a.session.find_event(&lunch.uid).unwrap().1.event.start, lunch.start, "Undo puts it back");
    frame(&ctx, &mut a, vec![]);
    // Its bottom edge, dragged an hour down: ends an hour later, starts when it did.
    let r = chip(&ctx, &lunch);
    let edge = egui::pos2(r.center().x, r.max.y - 3.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(edge)]);
    frame(&ctx, &mut a, vec![press(edge, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(edge + egui::vec2(0.0, 14.0))]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(edge + egui::vec2(0.0, HOUR))]);
    assert!(a.ui.cal_drag.as_ref().is_some_and(|d| d.resize), "{:?}", a.ui.cal_drag);
    frame(&ctx, &mut a, vec![press(edge + egui::vec2(0.0, HOUR), false)]);
    frame(&ctx, &mut a, vec![]);
    let longer = a.session.find_event(&lunch.uid).unwrap().1.event.clone();
    assert_eq!((longer.start, longer.end), (lunch.start, lunch.end + 3600));
    a.run("edit.undo", json!({}));
    for _ in 0..24 {
        frame(&ctx, &mut a, vec![]);
    }
    // Its top edge, dragged half an hour up: starts half an hour earlier, ends when it did.
    let r = chip(&ctx, &lunch);
    let top = egui::pos2(r.center().x, r.min.y + 2.0);
    frame(&ctx, &mut a, vec![Event::PointerMoved(top)]);
    frame(&ctx, &mut a, vec![press(top, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(top - egui::vec2(0.0, 14.0))]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(top - egui::vec2(0.0, HOUR / 2.0))]);
    assert!(a.ui.cal_drag.as_ref().is_some_and(|d| d.resize && d.top), "{:?}", a.ui.cal_drag);
    frame(&ctx, &mut a, vec![press(top - egui::vec2(0.0, HOUR / 2.0), false)]);
    frame(&ctx, &mut a, vec![]);
    let earlier = a.session.find_event(&lunch.uid).unwrap().1.event.clone();
    assert_eq!((earlier.start, earlier.end), (lunch.start - 1800, lunch.end));
    a.run("edit.undo", json!({}));
    // (A moment later: a press soon after a release is a double-click in the making, not a drag.)
    for _ in 0..24 {
        frame(&ctx, &mut a, vec![]);
    }
    // Esc lets go: nothing moves.
    let from = chip(&ctx, &lunch).center();
    frame(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut a, vec![press(from, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, 14.0))]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, HOUR))]);
    assert!(a.ui.cal_drag.is_some());
    frame(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)]);
    frame(&ctx, &mut a, vec![press(from + egui::vec2(0.0, HOUR), false)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.find_event(&lunch.uid).unwrap().1.event.start, lunch.start);
    // A recurring one asks first; "This occurrence" makes an instance of its own.
    let day = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400));
    a.run("event.create", json!({"summary": "Daily check", "start": format!("{day}T15:00"), "end": format!("{day}T15:30"), "repeat": "daily"}));
    frame(&ctx, &mut a, vec![]);
    let check = agenda(&a).into_iter().find(|i| i.summary == "Daily check" && i.start >= NOW - 86_400).unwrap();
    assert!(check.recurring);
    let from = chip(&ctx, &check).center();
    frame(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut a, vec![press(from, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, 14.0))]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, HOUR))]);
    frame(&ctx, &mut a, vec![press(from + egui::vec2(0.0, HOUR), false)]);
    frame(&ctx, &mut a, vec![]);
    let params = match a.ui.dialog.as_mut() {
        Some(Dialog::MoveEvent(f)) => {
            assert!(f.recurring && f.occurrence_allowed && !f.meeting);
            f.this_occurrence = Some(true);
            f.params(true)
        }
        other => panic!("asked nothing: {other:?}"),
    };
    frame(&ctx, &mut a, vec![]);
    a.act(crate::Action::Submit("event.move", params));
    assert!(a.ui.dialog.is_none());
    let instances =
        a.session.pim["sample"].events.iter().filter(|e| e.event.uid == check.uid && e.event.recurrence_id == Some(check.occurrence)).count();
    assert_eq!(instances, 1, "an instance of its own");
    assert!(agenda(&a).iter().any(|i| i.summary == "Daily check" && i.start == check.start + 3600));
    // Someone else's meeting can't be taken hold of.
    a.run("calendar.goto", json!({"step": 1}));
    frame(&ctx, &mut a, vec![]);
    frame(&ctx, &mut a, vec![]);
    let mix = agenda(&a).into_iter().find(|i| i.summary == "Sound mix playback").unwrap();
    assert!(!mix.movable);
    let from = chip(&ctx, &mix).center();
    frame(&ctx, &mut a, vec![Event::PointerMoved(from)]);
    frame(&ctx, &mut a, vec![press(from, true)]);
    frame(&ctx, &mut a, vec![Event::PointerMoved(from + egui::vec2(0.0, HOUR))]);
    assert!(a.ui.cal_drag.is_none());
    frame(&ctx, &mut a, vec![press(from + egui::vec2(0.0, HOUR), false)]);
    frame(&ctx, &mut a, vec![]);
    assert_eq!(a.session.find_event(&mix.uid).unwrap().1.event.start, mix.start);
    let _ = std::fs::remove_dir_all(dir);
}
