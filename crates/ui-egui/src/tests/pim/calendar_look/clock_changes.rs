// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: on the two days a year the clocks change, an appointment is drawn, moved and added at
//! its own hour, in the Day view and in the Schedule view.

use super::super::calendar_clicks::chip_rect;
use super::super::calendar_hours::settle;
use super::*;
use crate::calendar::{Pick, new_event, schedule_lane_id};

const TALL: egui::Vec2 = egui::vec2(1500.0, 1600.0);

/// The clocks here go on an hour, then back: Paris in 2026.
const DAYS: [&str; 2] = ["2026-03-29", "2026-10-25"];

/// The calendar in Paris on `date`, as `mode` shows it, with an appointment from nine to ten.
fn paris(name: &str, mode: &str, date: &str) -> (MailApp, std::path::PathBuf, egui::Context, AgendaItem) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.session.clock.zone = quatrelle_engine::model::zone::Zone::named("Europe/Paris");
    a.session.prefs.calendar_look.working_hours_only = mode == "schedule";
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": mode, "date": date}));
    a.run("event.create", json!({"summary": "At nine", "start": format!("{date}T09:00"), "end": format!("{date}T10:00")}));
    settle(&ctx, &mut a, TALL);
    let item = at_nine(&a);
    (a, dir, ctx, item)
}

fn at_nine(a: &MailApp) -> AgendaItem {
    let (d0, d1) = a.session.cal_days();
    let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
    items.iter().find(|i| i.summary == "At nine").cloned().expect("there")
}

/// What the clocks show at `t`, hours and minutes.
fn hm(a: &MailApp, t: i64) -> (i64, i64) {
    let secs = a.session.clock.local(t).rem_euclid(86_400);
    (secs / 3600, secs % 3600 / 60)
}

#[test]
fn in_the_day_view() {
    for date in DAYS {
        let (mut a, dir, ctx, item) = paris(&format!("clocks-day-{date}"), "day", date);
        let texts = clipped_texts(&ctx, &mut a, TALL);
        let nine = texts.iter().filter(|t| t.text == "09:00").map(|t| t.rect.center()).min_by(|p, q| p.x.total_cmp(&q.x)).expect("the hour's line");
        let chip = chip_rect(&ctx, &item);
        assert!((chip.min.y - nine.y).abs() < 3.0, "{date}: drawn at {} for a line at {}", chip.min.y, nine.y);
        let day = a.session.cal_days().0;
        a.ui.cal_pick = Some(Pick::Slot { day, half: 18, last: 19, pane: 0 });
        let crate::Action::Dialog(Dialog::Event(f)) = new_event(&a.session, a.ui.cal_pick.as_ref()) else { panic!("a form") };
        assert_eq!((f.start.as_str(), f.end.as_str()), ("09:00", "10:00"), "{date}: added over the line at nine");
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn in_the_schedule_view() {
    for date in DAYS {
        let (mut a, dir, ctx, item) = paris(&format!("clocks-schedule-{date}"), "schedule", date);
        let row = ctx.read_response(schedule_lane_id(&item.account, &item.calendar)).map(|r| r.rect).expect("its row");
        let hour = row.width() / 9.0;
        let x = |h: f32| row.min.x + (h - 8.0) * hour;
        let chip = ctx.read_response(chip_id(&item).with("schedule")).map(|r| r.rect).expect("drawn");
        assert!((chip.min.x - x(9.0)).abs() < 2.0 && (chip.max.x - x(10.0)).abs() < 2.0, "{date}: {chip:?} for nine at {}", x(9.0));
        // Free time picked at eleven, and what's added over it.
        let day = a.session.cal_days().0;
        a.ui.cal_pick = Some(Pick::Lane { day, first: 22, last: 23, account: item.account.clone(), calendar: item.calendar.clone() });
        let crate::Action::Dialog(Dialog::Event(f)) = new_event(&a.session, a.ui.cal_pick.as_ref()) else { panic!("a form") };
        assert_eq!((f.start.as_str(), f.end.as_str()), ("11:00", "12:00"), "{date}");
        a.ui.cal_pick = None;
        // Dragged two hours on along the row: at eleven, as long.
        let (from, to) = (egui::pos2(x(9.5), chip.center().y), egui::pos2(x(11.5), chip.center().y));
        let press = |at, pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [
            vec![Event::PointerMoved(from)],
            vec![press(from, true)],
            vec![Event::PointerMoved(from + (to - from) * 0.1)],
            vec![Event::PointerMoved(to)],
            vec![],
            vec![press(to, false)],
            vec![],
        ] {
            frame_sized(&ctx, &mut a, events, TALL);
        }
        let moved = at_nine(&a);
        assert_eq!((hm(&a, moved.start), hm(&a, moved.end)), ((11, 0), (12, 0)), "{date}: moved");
        let _ = std::fs::remove_dir_all(dir);
    }
}
