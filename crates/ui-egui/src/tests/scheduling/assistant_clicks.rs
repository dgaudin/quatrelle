// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a click on the Scheduling Assistant's hours, for a meeting longer than the day shown, and on
//! the days the clocks change.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1280.0, 900.0);

/// The assistant for a meeting from `start` to `end`, clicked at nine o'clock: its times then.
fn clicked_at_nine(name: &str, zone: &str, start: &str, end: &str) -> (String, String) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame_sized(&ctx, &mut a, vec![], SIZE);
    a.session.clock.zone = quatrelle_engine::model::zone::Zone::named(zone);
    let mut d = Dialog::new_event(&a.session, None);
    if let Dialog::Event(f) = &mut d {
        f.summary = "Foley review".into();
        f.guests = "Zoe Park <zoe@studio.example>".into();
        ((f.date, f.start), (f.end_date, f.end)) = (split(start), split(end));
        f.scheduling = true;
    }
    a.ui.dialog = Some(d);
    for _ in 0..4 {
        frame_sized(&ctx, &mut a, vec![], SIZE);
    }
    let window = a.ui.event_windows.first().map_or(0, |(w, _)| *w);
    let rect = ctx.read_response(crate::pim_dialogs::scheduling::timeline_id(window)).map(|r| r.rect).expect("the timeline is drawn");
    // Seven to eight in the evening, to the day's end for a meeting that goes on past it.
    let whole = start[..10] != end[..10];
    let (h0, h1) = if whole { (7.0, 24.0) } else { (7.0, 20.0) };
    let at = egui::pos2(rect.min.x + rect.width() * (9.0 - h0) / (h1 - h0) + 1.0, rect.center().y);
    let press = |pressed| Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![]] {
        frame_sized(&ctx, &mut a, events, SIZE);
    }
    let f = &a.ui.event_windows.first().expect("its window").1;
    let out = (format!("{} {}", f.date, f.start), format!("{} {}", f.end_date, f.end));
    let _ = std::fs::remove_dir_all(dir);
    out
}

fn split(at: &str) -> (String, String) {
    let (date, time) = at.split_once(' ').expect("a date and a time");
    (date.into(), time.into())
}

/// Longer than the day shown, it has nowhere to go in it: it starts with the day. It panicked, the bounds the
/// wrong way round.
#[test]
fn a_meeting_longer_than_a_day_is_clicked_on() {
    let times = clicked_at_nine("assistant-long", "UTC", "2026-11-11 10:00", "2026-11-13 11:00");
    assert_eq!(times, ("2026-11-11 00:00".into(), "2026-11-13 01:00".into()));
}

#[test]
fn nine_o_clock_is_nine_the_days_the_clocks_change() {
    for date in ["2026-03-29", "2026-10-25"] {
        let times = clicked_at_nine(&format!("assistant-{date}"), "Europe/Paris", &format!("{date} 14:00"), &format!("{date} 15:00"));
        assert_eq!(times, (format!("{date} 09:00"), format!("{date} 10:00")));
    }
}
