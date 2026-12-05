// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: an appointment dragged in the Schedule view, along its row or by an end (upstream
//! issue #318).

use quatrelle_engine::model::pim::shared_calendar_id;
use quatrelle_engine::sample::STUDIO_CALENDAR;

use super::*;
use crate::calendar::schedule_lane_id;

const SIZE: egui::Vec2 = egui::vec2(1500.0, 900.0);

fn press(at: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

/// A press at `from`, dragged to `to` (a little way first, as a pointer does), then let go;
/// `between` sent while it's held there (Esc).
fn drag_with(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, to: egui::Pos2, between: Vec<Event>) {
    frame_sized(ctx, a, vec![Event::PointerMoved(from)], SIZE);
    frame_sized(ctx, a, vec![press(from, true)], SIZE);
    frame_sized(ctx, a, vec![Event::PointerMoved(from + (to - from) * 0.1)], SIZE);
    frame_sized(ctx, a, vec![Event::PointerMoved(to)], SIZE);
    frame_sized(ctx, a, between, SIZE);
    frame_sized(ctx, a, vec![press(to, false)], SIZE);
    frame_sized(ctx, a, vec![], SIZE);
}

fn drag(ctx: &egui::Context, a: &mut MailApp, from: egui::Pos2, to: egui::Pos2) {
    drag_with(ctx, a, from, to, vec![]);
}

fn settle(ctx: &egui::Context, a: &mut MailApp) {
    for _ in 0..4 {
        frame_sized(ctx, a, vec![], SIZE);
    }
}

/// The text drawn, with where.
fn texts(ctx: &egui::Context, a: &mut MailApp) -> Vec<(String, egui::Rect)> {
    settle(ctx, a);
    frame_shapes(ctx, a, vec![], SIZE)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        })
        .collect()
}

/// The sample's Studio team group in the Schedule view, Only work hours on (8:00 to 17:00,
/// the whole day seen). The studio's own "Edit session" (10:00 to 12:00) is dragged an hour on by
/// its middle, then its right end half an hour on, its left end a quarter of an hour back, its
/// right end past its start (a quarter of an hour long it stays); Esc lets go of a drag, leaving
/// it as it was. Zoe's appointment, in a calendar that can't be changed, isn't moved; a daily
/// series' occurrence asks first, Enter moving that occurrence alone.
#[test]
fn an_appointment_is_dragged_along_its_row_and_by_its_ends() {
    let (mut a, dir) = app("schedule-drag");
    let ctx = egui::Context::default();
    a.session.prefs.calendar_look.working_hours_only = true;
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.schedule", json!({"group": "Studio team"}));
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    let today = a.session.cal_days().0;
    let midnight = a.session.local_midnight(today);
    let date = quatrelle_engine::model::dates::day_string(today);
    let daily = a
        .session
        .run(
            "event.create",
            &json!({"summary": "Daily check", "calendar": STUDIO_CALENDAR, "repeat": "daily", "start": format!("{date}T14:00"), "end": format!("{date}T14:30")}),
        )
        .unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let edit = a.session.agenda(midnight, midnight + 86_400).into_iter().find(|i| i.summary == "Edit session: act two").expect("the studio's edit");
    let when = |a: &MailApp| a.session.find_event(&edit.uid).map(|(_, e)| (e.event.start, e.event.end)).unwrap();
    let h = |hours: f64| midnight + (hours * 3600.0) as i64;
    assert_eq!(when(&a), (h(10.0), h(12.0)));
    let drawn = texts(&ctx, &mut a);
    let label = |text: &str| drawn.iter().rev().find(|(t, _)| t == text).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {text}"));
    let hour = label("10:00").min.x - label("09:00").min.x;
    let row = ctx.read_response(schedule_lane_id("sample", STUDIO_CALENDAR)).map(|r| r.rect).expect("the studio's row");
    assert!((row.width() - 9.0 * hour).abs() < 2.0, "the whole day seen: {} for {hour}", row.width());
    let x = |hours: f32| row.min.x + (hours - 8.0) * hour;
    let y = row.center().y + 3.0;
    let at = |hours: f32| egui::pos2(x(hours), y);

    // By its middle, an hour on: as long as it was, moved at once (nothing to ask).
    drag(&ctx, &mut a, at(11.0), at(12.0));
    assert_eq!(when(&a), (h(11.0), h(13.0)), "an hour later, as long");
    assert!(a.ui.dialog.is_none(), "moved, nothing asked: {:?}", a.ui.dialog.is_some());
    settle(&ctx, &mut a);
    // Its right end half an hour on: it ends at 13:30.
    drag(&ctx, &mut a, egui::pos2(x(13.0) - 3.0, y), egui::pos2(x(13.5) - 3.0, y));
    assert_eq!(when(&a), (h(11.0), h(13.5)), "ends later");
    settle(&ctx, &mut a);
    // Its left end a quarter of an hour back: it starts at 10:45.
    drag(&ctx, &mut a, egui::pos2(x(11.0) + 3.0, y), egui::pos2(x(10.75) + 3.0, y));
    assert_eq!(when(&a), (h(10.75), h(13.5)), "starts sooner");
    settle(&ctx, &mut a);
    // Its right end dragged past its start: a quarter of an hour long, never ending before it starts.
    drag(&ctx, &mut a, egui::pos2(x(13.5) - 3.0, y), egui::pos2(x(9.0), y));
    assert_eq!(when(&a), (h(10.75), h(11.0)), "a quarter of an hour at least");
    settle(&ctx, &mut a);
    // Esc while dragged: as it was.
    drag_with(&ctx, &mut a, at(10.85), at(15.0), vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(when(&a), (h(10.75), h(11.0)), "Esc lets go");
    assert!(a.ui.cal_drag.is_none());

    // Zoe's appointment: her calendar can't be changed here, it stays.
    let zoe = shared_calendar_id("zoe@studio.example");
    let hers = |a: &MailApp| {
        a.session
            .agenda(midnight, midnight + 86_400)
            .into_iter()
            .filter(|i| i.calendar == zoe)
            .map(|i| (i.summary, i.start, i.end))
            .collect::<Vec<_>>()
    };
    let before = hers(&a);
    assert!(before.iter().any(|(s, ..)| s == "Producers' call"), "{before:?}");
    let her_row = ctx.read_response(schedule_lane_id("sample", &zoe)).map(|r| r.rect).expect("Zoe's row");
    let on_hers = |hours: f32| egui::pos2(x(hours), her_row.center().y + 3.0);
    drag(&ctx, &mut a, on_hers(11.5), on_hers(12.5));
    assert_eq!(hers(&a), before, "hers, as it was");
    assert!(!matches!(a.ui.dialog, Some(Dialog::MoveEvent(_))));
    a.ui.dialog = None;
    a.ui.event_windows.clear();
    settle(&ctx, &mut a);

    // A series' occurrence: asked first, this occurrence the default answer.
    drag(&ctx, &mut a, at(14.25), at(15.25));
    match &a.ui.dialog {
        Some(Dialog::MoveEvent(f)) => {
            assert!(f.recurring && f.this_occurrence.is_none(), "asked: this occurrence or the series");
            assert_eq!((f.start, f.end), (h(15.0), h(15.5)));
        }
        _ => panic!("the series' question"),
    }
    frame_sized(&ctx, &mut a, vec![], SIZE);
    frame_sized(&ctx, &mut a, vec![key(Key::Enter, Modifiers::NONE)], SIZE);
    settle(&ctx, &mut a);
    let checks =
        |from: i64| a.session.agenda(from, from + 86_400).into_iter().filter(|i| i.uid == daily).map(|i| (i.start, i.end)).collect::<Vec<_>>();
    assert_eq!(checks(midnight), [(h(15.0), h(15.5))], "today's moved");
    assert_eq!(checks(midnight + 86_400), [(h(38.0), h(38.5))], "tomorrow's where it was");
    let _ = std::fs::remove_dir_all(dir);
}
