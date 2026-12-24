// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the second time zone's hours in the Day and Week views, and each appointment drawn at
//! its own hour on the days the clocks change.

use super::super::calendar_clicks::chip_rect;
use super::super::calendar_hours::settle;
use super::*;

const TALL: egui::Vec2 = egui::vec2(1280.0, 1600.0);

/// The calendar in Paris, on `date`, as `mode` shows it.
fn paris(name: &str, mode: &str, date: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    a.session.clock.zone = quatrelle_engine::model::zone::Zone::named("Europe/Paris");
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": mode}));
    a.run("calendar.goto", json!({"date": date}));
    (a, dir, ctx)
}

/// The hours down the left: each time drawn there, with where its middle is, left to right.
fn hours_at_left(texts: &[Clipped], right: f32) -> Vec<(String, egui::Pos2)> {
    let time = |t: &str| t.len() == 5 && t.as_bytes()[2] == b':';
    let mut out: Vec<_> = texts.iter().filter(|t| time(&t.text) && t.rect.max.x < right).map(|t| (t.text.clone(), t.rect.center())).collect();
    out.sort_by(|a, b| a.1.y.total_cmp(&b.1.y).then(a.1.x.total_cmp(&b.1.x)));
    out
}

/// What the other column says beside `hour` in the one here (`hour` drawn twice: the right one is
/// here's).
fn beside(texts: &[Clipped], right: f32, hour: &str) -> Option<String> {
    let all = hours_at_left(texts, right);
    let here = all.iter().filter(|(t, _)| t == hour).max_by(|a, b| a.1.x.total_cmp(&b.1.x))?;
    all.iter().find(|(_, p)| (p.y - here.1.y).abs() < 1.0 && p.x < here.1.x - 10.0).map(|(t, _)| t.clone())
}

/// Off, nothing of it is drawn; on, its hours stand beside those here, under both names, half hours
/// and all, in the Day and the Week views.
#[test]
fn its_hours_stand_beside_those_here() {
    for mode in ["day", "week"] {
        let (mut a, dir, ctx) = paris(&format!("second-zone-{mode}"), mode, "2026-11-11");
        settle(&ctx, &mut a, TALL);
        let left = chip_free_left(&ctx, &mut a);
        let texts = clipped_texts(&ctx, &mut a, TALL);
        assert_eq!(beside(&texts, left, "09:00"), None, "{mode}: off");
        a.run("calendar.secondZone", json!({"zone": "Asia/Kolkata", "label": "Pune office"}));
        settle(&ctx, &mut a, TALL);
        let left = chip_free_left(&ctx, &mut a);
        let texts = clipped_texts(&ctx, &mut a, TALL);
        assert_eq!(beside(&texts, left, "09:00").as_deref(), Some("13:30"), "{mode}");
        assert!(texts.iter().any(|t| t.text == "Paris"), "{mode}: which is which");
        assert!(texts.iter().any(|t| t.text.starts_with("Pune")), "{mode}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Where the days start, across: the first weekday heading's left.
fn chip_free_left(ctx: &egui::Context, a: &mut MailApp) -> f32 {
    let days = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    let texts = clipped_texts(ctx, a, TALL);
    texts.iter().filter(|t| days.contains(&t.text.as_str())).map(|t| t.rect.min.x).fold(f32::MAX, f32::min)
}

/// The week between Paris's clocks going back (25 October 2026) and New York's (1 November): its
/// hours are those of the days that are alike, and the heading of the Sunday that isn't says so,
/// the one that starts the week or the one that ends it.
#[test]
fn a_day_the_zones_are_not_as_far_apart_says_so() {
    for first in [0, 6] {
        let (mut a, dir, ctx) = paris(&format!("second-zone-week-{first}"), "week", "2026-10-28");
        a.run("calendar.firstDay", json!({"day": first}));
        a.run("calendar.secondZone", json!({"zone": "America/New_York"}));
        settle(&ctx, &mut a, TALL);
        let left = chip_free_left(&ctx, &mut a);
        let texts = clipped_texts(&ctx, &mut a, TALL);
        assert_eq!(beside(&texts, left, "09:00").as_deref(), Some("04:00"), "{first}");
        let notes: Vec<&Clipped> = texts.iter().filter(|t| t.text == "−1 h · New York").collect();
        let sunday = texts.iter().find(|t| t.text == "Sunday").unwrap();
        assert_eq!(notes.len(), 1, "{first}: that Sunday alone");
        assert!((notes[0].rect.min.x - sunday.rect.min.x).abs() < 200.0, "{first}: in its heading");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// On the days the clocks change, an appointment is drawn at its hour, the line now at now's, and
/// one added over a line starts when the line says.
#[test]
fn appointments_are_at_their_hour_when_the_clocks_change() {
    for (date, other) in [("2026-03-29", "09:00"), ("2026-10-25", "08:00")] {
        let (mut a, dir, ctx) = paris(&format!("clocks-{date}"), "day", date);
        a.run("calendar.secondZone", json!({"zone": "UTC"}));
        a.run("event.create", json!({"summary": "At nine", "start": format!("{date}T09:00"), "end": format!("{date}T10:00")}));
        settle(&ctx, &mut a, TALL);
        let left = chip_free_left(&ctx, &mut a);
        let texts = clipped_texts(&ctx, &mut a, TALL);
        let nine = hours_at_left(&texts, left).into_iter().filter(|(t, _)| t == "09:00").map(|(_, p)| p).max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        let (d0, d1) = a.session.cal_days();
        let items = a.session.agenda(a.session.local_midnight(d0), a.session.local_midnight(d1));
        let item = items.iter().find(|i| i.summary == "At nine").unwrap();
        let chip = chip_rect(&ctx, item);
        assert!((chip.min.y - nine.y).abs() < 3.0, "{date}: drawn at {} for a line at {}", chip.min.y, nine.y);
        // Its hour in the other zone: seven in summer time, eight in winter's.
        let there = if other == "09:00" { "07:00" } else { "08:00" };
        assert_eq!(beside(&texts, left, "09:00").as_deref(), Some(there), "{date}");
        // A line picked there, and what's added over it.
        a.ui.cal_pick = Some(crate::calendar::Pick::Slot { day: d0, half: 18, last: 19, pane: 0 });
        let crate::Action::Dialog(Dialog::Event(f)) = crate::calendar::new_event(&a.session, a.ui.cal_pick.as_ref()) else { panic!() };
        assert_eq!((f.start.as_str(), f.end.as_str()), ("09:00", "10:00"), "{date}");
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// File › Options › Calendar has the zone's rows once it's shown.
#[test]
fn the_options_name_the_zone() {
    let (mut a, dir) = app("second-zone-options");
    let ctx = egui::Context::default();
    frame(&ctx, &mut a, vec![]);
    crate::tests::tour::open_at(&mut a, crate::backstage::Page::Options, "calendar");
    let page = |a: &mut MailApp| {
        clipped_texts(&ctx, a, TALL);
        clipped_texts(&ctx, a, TALL).into_iter().map(|t| t.text).collect::<Vec<_>>().join("\n")
    };
    let off = page(&mut a);
    assert!(off.contains("Show a second time zone") && !off.contains("Name shown over its hours"), "{off}");
    assert!(off.contains("Reminder for new all-day events") && off.contains("18 hours before"), "{off}");
    a.run("calendar.secondZone", json!({"zone": "Asia/Kathmandu"}));
    let on = page(&mut a);
    assert!(on.contains("Kathmandu — Asia (UTC+05:45)") && on.contains("Name shown over its hours"), "{on}");
    let _ = std::fs::remove_dir_all(dir);
}
