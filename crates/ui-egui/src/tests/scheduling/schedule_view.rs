// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the calendar's Schedule view. A row a calendar (a group's members), the
//! appointments in them, a double click on free time preparing a meeting with whose row it is
//! (nothing sent), a double click on an appointment opening it; a colleague's free/busy asked by
//! the view itself, drawn once it comes, said late when it doesn't, and why there's none; the
//! arrangement brought back at start; a group opened from its menu in the side pane.

use quatrelle_engine::model::pim::{CalendarInfo, shared_calendar_id};
use quatrelle_engine::model::scheduling::{Availability, BusyKind, BusySlot};
use quatrelle_engine::{CalMode, Fetched};

use super::*;
use crate::calendar::{Pick, schedule_lane_id};

const SIZE: egui::Vec2 = egui::vec2(1500.0, 900.0);

/// The text drawn, once the frames have settled.
fn drawn(ctx: &egui::Context, a: &mut MailApp) -> Vec<String> {
    for _ in 0..4 {
        frame_sized(ctx, a, vec![], SIZE);
    }
    frame_shapes(ctx, a, vec![], SIZE)
        .into_iter()
        .filter_map(|s| match s {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// The event form opened: as a dialog, or in a window of its own.
fn opened_form(a: &mut MailApp) -> Option<Box<crate::pim_dialogs::EventForm>> {
    match a.ui.dialog.take() {
        Some(Dialog::Event(f)) => Some(f),
        _ => a.ui.event_windows.pop().map(|(_, f)| f),
    }
}

/// The free time of a calendar's row, as drawn (the part seen).
fn lane(ctx: &egui::Context, account: &str, calendar: &str) -> egui::Rect {
    ctx.read_response(schedule_lane_id(account, calendar)).map(|r| r.rect).unwrap_or_else(|| panic!("the row of {calendar} is drawn"))
}

/// The sample's Studio team group in the Schedule view: its two calendars a row each, their
/// appointments in them. A double click on free time in Zoe's row prepares a meeting there with
/// her invited (nothing sent); in the user's own row, Ctrl+N's appointment goes in that calendar;
/// a room's row books the room; a double click on Zoe's appointment opens it.
#[test]
fn the_schedule_view_draws_a_row_a_calendar_and_prepares_a_meeting() {
    let (mut a, dir) = app("schedule-view");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.timeScale", json!({"minutes": 15}));
    a.run("calendar.schedule", json!({"group": "Studio team"}));
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    let texts = drawn(&ctx, &mut a);
    for shown in ["Studio", "Zoe Park", "Producers' call", "Studio team"] {
        assert!(texts.iter().any(|t| t == shown), "{shown} is drawn: {texts:?}");
    }
    let zoe = shared_calendar_id("zoe@studio.example");
    // A double click on free time on Zoe's row (the start of the hours seen, before her day).
    let r = lane(&ctx, "sample", &zoe);
    click_at(&ctx, &mut a, egui::pos2(r.min.x + 6.0, r.center().y), 2, SIZE);
    let Some(Pick::Lane { first, last, calendar, .. }) = a.ui.cal_pick.clone() else { panic!("free time selected: {:?}", a.ui.cal_pick) };
    assert_eq!((first, last, calendar.as_str()), (first, first, zoe.as_str()));
    let f = opened_form(&mut a).expect("a meeting prepared");
    assert!(f.inviting && f.uid.is_none());
    assert!(f.guests.contains("zoe@studio.example"), "{}", f.guests);
    let start = a.session.local_midnight(a.session.cal_days().0) + first * 15 * 60;
    assert_eq!(f.start, crate::calendar::hm(start, &a.session), "at the time clicked");
    assert!(a.session.compose.is_none(), "nothing written, nothing sent");
    // Ctrl+N over it: an appointment, inviting no one.
    match crate::calendar::new_event(&a.session, a.ui.cal_pick.as_ref()) {
        crate::Action::Dialog(Dialog::Event(f)) => assert!(!f.inviting && f.guests.is_empty()),
        _ => panic!("not an event form"),
    }
    // The user's own row: Ctrl+N's appointment in that calendar; Enter's meeting invites nobody.
    a.ui.cal_pick = Some(Pick::Lane {
        day: a.session.cal_days().0,
        first: 36,
        last: 37,
        account: "sample".into(),
        calendar: quatrelle_engine::sample::STUDIO_CALENDAR.into(),
    });
    match crate::calendar::new_event(&a.session, a.ui.cal_pick.as_ref()) {
        crate::Action::Dialog(Dialog::Event(f)) => {
            assert!(!f.inviting && f.start == "09:00" && f.end == "09:30", "{} – {}", f.start, f.end);
            assert_eq!(f.calendars.get(f.calendar).map(|c| c.1.as_str()), Some(quatrelle_engine::sample::STUDIO_CALENDAR));
        }
        _ => panic!("not an event form"),
    }
    match crate::calendar::new_meeting(&a.session, a.ui.cal_pick.as_ref()) {
        Some(crate::Action::Dialog(Dialog::Event(f))) => assert!(f.inviting && f.guests.is_empty()),
        _ => panic!("not an event form"),
    }
    // A room's row books the room.
    a.run("calendar.schedule", json!({"group": "Rooms"}));
    let room = a.session.schedule_rows().0.first().cloned().expect("a room's row");
    a.ui.cal_pick = Some(Pick::Lane { day: a.session.cal_days().0, first: 40, last: 40, account: "sample".into(), calendar: room.calendar.clone() });
    match crate::calendar::new_meeting(&a.session, a.ui.cal_pick.as_ref()) {
        Some(crate::Action::Dialog(Dialog::Event(f))) => {
            assert!(f.rooms.iter().any(|(_, e)| *e == room.email) && f.guests.is_empty(), "{:?} {}", f.rooms, f.guests);
        }
        _ => panic!("not an event form"),
    }
    // A double click on Zoe's appointment opens it.
    a.run("calendar.schedule", json!({"group": "Studio team"}));
    drawn(&ctx, &mut a);
    let (from, to) = (a.session.local_midnight(a.session.cal_days().0), a.session.local_midnight(a.session.cal_days().1));
    let item =
        a.session.schedule_agenda(&a.session.schedule_rows().0, from, to).into_iter().find(|i| i.summary == "Producers' call").expect("Zoe's call");
    let block = ctx.read_response(crate::calendar::chip_id(&item).with("schedule")).map(|r| r.rect).expect("her call is drawn");
    click_at(&ctx, &mut a, block.center(), 2, SIZE);
    let f = opened_form(&mut a).expect("her appointment opened");
    assert_eq!(f.summary, "Producers' call");
    assert!(f.uid.is_some());
    // Private, it says only that she's busy, and doesn't open.
    let p = a.session.pim_mut("sample");
    p.events.iter_mut().filter(|e| e.event.summary == "Producers' call").for_each(|e| e.event.private = true);
    let texts = drawn(&ctx, &mut a);
    assert!(!texts.iter().any(|t| t.starts_with("Producers")) && texts.iter().any(|t| t == "Busy"), "{texts:?}");
    a.ui.cal_pick = None;
    click_at(&ctx, &mut a, block.center(), 2, SIZE);
    assert!(opened_form(&mut a).is_none(), "a colleague's private appointment doesn't open");
    assert!(!matches!(a.ui.cal_pick, Some(Pick::Item { .. })), "nor is it selected");
    let _ = std::fs::remove_dir_all(dir);
}

/// An Exchange account's group: a colleague whose calendar isn't here is asked of the server by
/// the view itself (once), drawn once the answer comes; on the next day, an answer that doesn't
/// come is said late after a minute, and a refusal says there's no information; a public
/// folder's calendar says whose it is can't be told.
#[test]
fn a_colleagues_row_shows_their_free_busy_or_why_not() {
    let (mut a, dir) = app("schedule-free-busy");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let ana = shared_calendar_id("ana@contoso.example");
    let p = a.session.pim_mut(&id);
    p.calendar_groups = vec!["Team".into()];
    for (cal, name) in [(ana.as_str(), "Ana"), ("public:desk", "Front desk")] {
        p.calendars.push(CalendarInfo { id: cal.into(), name: name.into(), read_only: true, group: "Team".into(), ..Default::default() });
    }
    for cal in [ana.as_str(), "public:desk"] {
        a.session.prefs.hidden_calendars.insert(quatrelle_engine::Session::calendar_key(&id, cal));
    }
    a.run("view.module", json!({"name": "calendar"}));
    a.session.open_schedule_group(Some((Some(&id), "Team"))).unwrap();
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    let texts = drawn(&ctx, &mut a);
    let day = a.session.local_midnight(a.session.cal_days().0);
    assert!(matches!(a.session.availability_now(&id, "ana@contoso.example", day, day + 86_400), Some(Fetched::Loading)), "asked by the view");
    for shown in ["Ana", "Front desk", "Loading availability…", "Whose calendar this is can't be told"] {
        assert!(texts.iter().any(|t| t == shown), "{shown}: {texts:?}");
    }
    let busy = BusySlot { start: day + 9 * 3600, end: day + 11 * 3600, kind: BusyKind::Busy, subject: "Quarterly review".into() };
    a.session.apply(quatrelle_engine::model::job::Event::Availability {
        account: id.clone(),
        from: day,
        to: day + 86_400,
        people: vec![Availability { email: "ana@contoso.example".into(), slots: vec![busy], error: None, ..Default::default() }],
        error: None,
    });
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "Quarterly review"), "{texts:?}");
    assert!(!texts.iter().any(|t| t == "Loading availability…"));
    // The next day: asked; a minute without an answer: late.
    a.run("calendar.goto", json!({"step": 1}));
    drawn(&ctx, &mut a);
    a.services = Box::new(NullServices(NOW + quatrelle_engine::SCHEDULE_WAIT + 5));
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "No answer from the server yet"), "{texts:?}");
    a.session.apply(quatrelle_engine::model::job::Event::Availability {
        account: id.clone(),
        from: day + 86_400,
        to: day + 2 * 86_400,
        people: vec![Availability { email: "ana@contoso.example".into(), slots: Vec::new(), error: Some("no rights".into()), ..Default::default() }],
        error: None,
    });
    let texts = drawn(&ctx, &mut a);
    assert!(texts.iter().any(|t| t == "No information"), "{texts:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The arrangement is kept with the settings: the Schedule view comes back at start; a group's
/// menu in the side pane opens it in the Schedule view.
#[test]
fn the_schedule_view_comes_back_and_opens_from_a_groups_menu() {
    let (mut a, dir) = app("schedule-kept");
    let ctx = egui::Context::default();
    let mut saved = a.session.prefs.clone();
    saved.calendar_look.mode = "schedule".into();
    a.restore_state(&json!({"prefs": saved.to_saved()}));
    assert_eq!(a.session.cal_mode, CalMode::Schedule, "brought back at start");
    a.run("calendar.view", json!({"mode": "week"}));
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.ribbon_collapsed = true;
    let at = settled_text_at(&ctx, &mut a, "Studio team", SIZE).expect("the group's header");
    let right = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
    frame_sized(&ctx, &mut a, vec![egui::Event::PointerMoved(at)], SIZE);
    frame_sized(&ctx, &mut a, vec![right(true)], SIZE);
    frame_sized(&ctx, &mut a, vec![right(false)], SIZE);
    let entry = settled_text_at(&ctx, &mut a, "Schedule view", SIZE).expect("the group's menu offers it");
    click_at(&ctx, &mut a, entry, 1, SIZE);
    assert_eq!(a.session.cal_mode, CalMode::Schedule);
    assert_eq!(a.session.schedule_group(), Some(("sample", "Studio team")));
    let _ = std::fs::remove_dir_all(dir);
}

/// The view in the tour of the interface's states: the calendars shown, a group, a colleague
/// being asked about, answered, refused, and someone whose calendar can't be told.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    a.run("calendar.view", json!({"mode": "schedule"}));
    frame(ctx, a, vec![]);
    a.run("calendar.schedule", json!({"group": "Studio team"}));
    frame(ctx, a, vec![]);
    let added =
        a.session.run("account.add", &json!({"email": "tour@contoso.example", "ews": "mail.contoso.example", "username": "tour", "password": "pw"}));
    let id = added.ok().and_then(|v| v["account"].as_str().map(str::to_string)).unwrap_or_default();
    let p = a.session.pim_mut(&id);
    p.calendar_groups = vec!["Tour".into()];
    let tour = [("shared:ana@contoso.example", "Ana"), ("shared:ben@contoso.example", "Ben"), ("public:desk", "Front desk")];
    for (cal, name) in tour {
        p.calendars.push(CalendarInfo { id: cal.into(), name: name.into(), group: "Tour".into(), ..Default::default() });
    }
    for (cal, _) in tour {
        a.session.prefs.hidden_calendars.insert(quatrelle_engine::Session::calendar_key(&id, cal));
    }
    let _ = a.session.open_schedule_group(Some((Some(&id), "Tour")));
    frame(ctx, a, vec![]);
    let day = a.session.local_midnight(a.session.cal_days().0);
    let slot = BusySlot { start: day + 9 * 3600, end: day + 10 * 3600, kind: BusyKind::Tentative, subject: String::new() };
    let people = vec![
        Availability { email: "ana@contoso.example".into(), slots: vec![slot], error: None, ..Default::default() },
        Availability { email: "ben@contoso.example".into(), slots: Vec::new(), error: Some("no rights".into()), ..Default::default() },
    ];
    a.session.apply(quatrelle_engine::model::job::Event::Availability { account: id.clone(), from: day, to: day + 86_400, people, error: None });
    frame(ctx, a, vec![]);
    let _ = a.session.open_schedule_group(None);
    a.session.accounts.retain(|x| x.config.id != id);
    a.session.pim.remove(&id);
    a.session.take_jobs();
    a.run("calendar.view", json!({"mode": "week"}));
}

/// Where `text` was last drawn, and what it was drawn clipped to.
fn clipped_text(out: &egui::FullOutput, text: &str) -> Option<(egui::Rect, egui::Rect)> {
    fn find(s: &egui::Shape, text: &str) -> Option<egui::Rect> {
        match s {
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, text)),
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.rect.translate(t.pos.to_vec2())),
            _ => None,
        }
    }
    out.shapes.iter().rev().find_map(|c| find(&c.shape, text).map(|r| (c.clip_rect, r)))
}

/// The legend under the rows stays whole above the status bar (its last line went under it), on
/// one line in a wide window and wrapped in a narrow one.
#[test]
fn the_schedule_views_legend_stays_above_the_status_bar() {
    let (mut a, dir) = app("schedule-legend");
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.schedule", json!({"group": "Studio team"}));
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    for size in [egui::vec2(1320.0, 820.0), egui::vec2(1100.0, 820.0), egui::vec2(760.0, 700.0)] {
        for _ in 0..6 {
            frame_sized(&ctx, &mut a, vec![], size);
        }
        let input = RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.ui(ui));
        out.textures_delta.clear();
        let (clip, legend) = clipped_text(&out, "A double click on free time prepares a meeting with that person").expect("the legend is drawn");
        assert!(legend.bottom() <= clip.bottom() + 0.5, "{size:?}: the legend ends at {} and is cut at {}", legend.bottom(), clip.bottom());
    }
    let _ = std::fs::remove_dir_all(dir);
}
