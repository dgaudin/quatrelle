// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the Schedule view's times in whole words, a plain block where not even the first
//! word fits; its hours across the pane with Only work hours; the day's heading with a capital
//! (upstream issue #206).

use quatrelle_engine::model::pim::{CalendarInfo, shared_calendar_id};
use quatrelle_engine::model::scheduling::{Availability, BusyKind, BusySlot};

use super::*;
use crate::calendar::schedule_lane_id;

const SIZE: egui::Vec2 = egui::vec2(1500.0, 900.0);

/// The texts a frame drew, with where.
fn texts(ctx: &egui::Context, a: &mut MailApp, events: Vec<Event>) -> Vec<(String, egui::Rect)> {
    frame_shapes(ctx, a, events, SIZE)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
            _ => None,
        })
        .collect()
}

fn at(drawn: &[(String, egui::Rect)], text: &str) -> egui::Rect {
    drawn.iter().rev().find(|(t, _)| t == text).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {text}"))
}

/// A colleague's group in the Schedule view, Only work hours on: their three times of a day,
/// "Budget" with room for it, "Занят" in a box a little narrower than the word, a long title in
/// an hour. Each is drawn whole, in whole words with "…" after them, or not at all (a box cut to
/// "За…" said nothing); the plain one says its title and time on hover. The nine hours fill the
/// pane, each wider than the time scale's 72 points.
#[test]
fn a_colleagues_times_show_whole_words_or_a_plain_block() {
    let (mut a, dir) = app("schedule-words");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@team.example", "ews": "mail.team.example", "username": "riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let ana = shared_calendar_id("ana@team.example");
    let p = a.session.pim_mut(&id);
    p.calendar_groups = vec!["Team".into()];
    p.calendars.push(CalendarInfo { id: ana.clone(), name: "Ana".into(), read_only: true, group: "Team".into(), ..Default::default() });
    a.session.prefs.hidden_calendars.insert(quatrelle_engine::Session::calendar_key(&id, &ana));
    a.session.prefs.calendar_look.working_hours_only = true;
    a.run("view.module", json!({"name": "calendar"}));
    a.session.open_schedule_group(Some((Some(&id), "Team"))).unwrap();
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    for _ in 0..4 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let hour = at(&drawn, "10:00").min.x - at(&drawn, "09:00").min.x;
    assert!(hour > 72.0, "the hours across the pane: {hour}");
    let lane = ctx.read_response(schedule_lane_id(&id, &ana)).map(|r| r.rect).expect("Ana's row");
    assert!((lane.width() - 9.0 * hour).abs() < 2.0, "the nine hours seen whole: {} for {hour}", lane.width());
    // "Занят" in a box 4 points wider than the word: its text would have 4 points less.
    let font = crate::theme::regular(12.0);
    let word = ctx.fonts_mut(|f| f.layout_no_wrap("Занят".into(), font, egui::Color32::WHITE).size().x);
    let plain = ((word + 4.0) / hour * 3600.0) as i64;
    assert!(word + 4.0 >= 30.0, "wide enough for a few letters: {word}");
    let day = a.session.local_midnight(a.session.cal_days().0);
    let block = |from: i64, to: i64, subject: &str| BusySlot { start: day + from, end: day + to, kind: BusyKind::Busy, subject: subject.into() };
    let titles = ["Budget", "Занят", "Обучение персонала по новой системе"];
    let slots = vec![block(8 * 3600, 9 * 3600, titles[0]), block(10 * 3600, 10 * 3600 + plain, titles[1]), block(11 * 3600, 12 * 3600, titles[2])];
    a.session.apply(quatrelle_engine::model::job::Event::Availability {
        account: id.clone(),
        from: day,
        to: day + 86_400,
        people: vec![Availability { email: "ana@team.example".into(), slots, error: None, ..Default::default() }],
        error: None,
    });
    for _ in 0..3 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let on_her_row: Vec<&String> =
        drawn.iter().filter(|(_, r)| r.center().y > lane.min.y && r.center().y < lane.max.y && r.min.x >= lane.min.x).map(|(t, _)| t).collect();
    assert!(on_her_row.iter().all(|t| !t.starts_with("За")), "a plain block: {on_her_row:?}");
    assert!(on_her_row.iter().any(|t| *t == "Budget"), "{on_her_row:?}");
    let long: Vec<&&String> = on_her_row.iter().filter(|t| t.starts_with("Обуч")).collect();
    assert_eq!(long.len(), 1, "{on_her_row:?}");
    let words = long[0].strip_suffix('…').unwrap_or(long[0]);
    assert!(titles[2] == long[0].as_str() || titles[2].strip_prefix(words).is_some_and(|rest| rest.starts_with(' ')), "whole words: {long:?}");
    // Its title and time on hover.
    let p = egui::pos2(lane.min.x + hour * 2.0 + 4.0, lane.center().y + 4.0);
    texts(&ctx, &mut a, vec![Event::PointerMoved(p)]);
    let mut tip = Vec::new();
    for _ in 0..40 {
        tip = texts(&ctx, &mut a, vec![]);
    }
    let said = format!("Занят · Busy\n10:00 – 10:{:02}", plain / 60);
    assert!(tip.iter().any(|(t, _)| *t == said), "{said:?} in {:?}", tip.iter().map(|(t, _)| t).collect::<Vec<_>>());
    let _ = std::fs::remove_dir_all(dir);
}

/// Upstream #382: one's own meeting whose box is too narrow for its first word shows as much of
/// that word as fits, with "…", three letters at least (it was a plain block, and a Russian day's
/// meetings were mostly blank); a ten-minute one, with no room for three letters, stays a plain
/// block, as a colleague's time taken does.
#[test]
fn ones_own_meeting_shows_its_first_word_cut_short() {
    let (mut a, dir) = app("schedule-cut-word");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    let date = quatrelle_engine::model::dates::day_string(NOW.div_euclid(86_400));
    for (summary, start, end) in [("Синхронизация команды", "T10:00", "T11:00"), ("Обучение", "T12:00", "T12:10")] {
        a.run("event.create", json!({"summary": summary, "start": format!("{date}{start}"), "end": format!("{date}{end}")}));
    }
    for _ in 0..4 {
        texts(&ctx, &mut a, vec![]);
    }
    let drawn = texts(&ctx, &mut a, vec![]);
    let x = |h: &str| at(&drawn, h).min.x;
    let in_hour = |r: &egui::Rect, from: &str, to: &str| r.min.x > x(from) && r.max.x < x(to);
    // The hour-long meeting's title, cut: at least three letters of its first word, with "…".
    let cut: Vec<&String> = drawn
        .iter()
        .filter(|(t, r)| in_hour(r, "10:00", "11:00") && t.ends_with('…') && "Синхронизация".starts_with(t.strip_suffix('…').unwrap_or(t)))
        .map(|(t, _)| t)
        .collect();
    let [shown] = cut.as_slice() else { panic!("one cut title at 10:00: {:?}", drawn.iter().map(|(t, _)| t).collect::<Vec<_>>()) };
    assert!(shown.strip_suffix('…').unwrap_or_default().chars().count() >= 3, "{shown}");
    // Ten minutes: no room for three letters, a plain block.
    let twelve: Vec<&String> = drawn.iter().filter(|(t, r)| in_hour(r, "12:00", "13:00") && t.starts_with("Об")).map(|(t, _)| t).collect();
    assert!(twelve.is_empty(), "a plain block at 12:00: {twelve:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Day and Schedule views' heading starts with a capital where the language writes a
/// weekday small (Russian's read "понедельник, 30 ноября 2026"); the week's as it was.
#[test]
fn the_days_heading_starts_with_a_capital() {
    let (mut a, dir) = app("schedule-heading");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.goto", json!({"date": "2026-11-30"}));
    let before = std::mem::replace(&mut a.ui.language, "ru".into());
    let mut shown = Vec::new();
    for mode in ["schedule", "day", "week"] {
        a.run("calendar.view", json!({"mode": mode}));
        texts(&ctx, &mut a, vec![]);
        let drawn = texts(&ctx, &mut a, vec![]);
        let heading = crate::calendar::heading(&a.session);
        let seen = drawn.iter().any(|(t, _)| *t == heading);
        shown.push((heading, seen));
    }
    a.ui.language = before;
    frame(&ctx, &mut a, vec![]);
    assert!(shown.iter().all(|(_, seen)| *seen), "{shown:?}");
    assert!(shown[0].0.starts_with("Понедельник, 30 ") && shown[0].0 == shown[1].0, "{shown:?}");
    assert!(shown[2].0.starts_with("30 "), "{shown:?}");
    let _ = std::fs::remove_dir_all(dir);
}
