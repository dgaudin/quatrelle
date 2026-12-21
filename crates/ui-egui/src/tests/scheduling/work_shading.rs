// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the hours off work shaded. The Day and Week views by the user's own work time (a
//! day off whole), the work week by its days alone and each day's own hours, a calendar shared by
//! someone else in its pane by its owner's hours, in their zone (asked of the account's server
//! once); a colleague's row of the Schedule view by their hours, in their zone (asked for a
//! shared calendar's owner too); the Scheduling Assistant's rows by each person's, and its row of
//! everyone where not all of them work.

use std::cell::RefCell;
use std::rc::Rc;

use quatrelle_engine::model::Job;
use quatrelle_engine::model::pim::work_hours::{MONDAY_TO_FRIDAY, WorkHours, WorkPeriod, WorkZone};
use quatrelle_engine::model::pim::{CalendarInfo, shared_calendar_id};
use quatrelle_engine::model::scheduling::Availability;

use super::*;
use crate::calendar::{off_color, schedule_lane_id};

const SIZE: egui::Vec2 = egui::vec2(1500.0, 900.0);

/// What's drawn once the frames have settled.
fn settled(ctx: &egui::Context, a: &mut MailApp, size: egui::Vec2) -> Vec<egui::Shape> {
    for _ in 0..8 {
        frame_sized(ctx, a, vec![], size);
    }
    frame_shapes(ctx, a, vec![], size)
}

/// Whether `c` is `want` as drawn, whatever a window still fading in takes off it (the colours
/// are premultiplied: each channel scaled alike).
fn like(c: egui::Color32, want: egui::Color32) -> bool {
    let k = f32::from(c.a()) / f32::from(want.a().max(1));
    (0.8..=1.0).contains(&k) && c.to_array().iter().zip(want.to_array()).all(|(x, w)| (f32::from(*x) - f32::from(w) * k).abs() <= 2.0)
}

/// The rectangles filled with `fill`.
fn filled(shapes: &[egui::Shape], fill: egui::Color32) -> Vec<egui::Rect> {
    shapes
        .iter()
        .filter_map(|s| match s {
            egui::Shape::Rect(r) if like(r.fill, fill) => Some(r.rect),
            _ => None,
        })
        .collect()
}

/// The shaded rectangles, a list a column (left to right), each from the top.
fn by_column(rects: &[egui::Rect]) -> Vec<Vec<egui::Rect>> {
    let mut columns: Vec<Vec<egui::Rect>> = Vec::new();
    let mut sorted = rects.to_vec();
    sorted.sort_by(|a, b| a.min.x.total_cmp(&b.min.x).then(a.min.y.total_cmp(&b.min.y)));
    for r in sorted {
        match columns.last_mut() {
            Some(c) if c.first().is_some_and(|f| (f.min.x - r.min.x).abs() < 0.5) => c.push(r),
            _ => columns.push(vec![r]),
        }
    }
    columns
}

/// Someone working in Tokyo, 09:00 to 18:00 there on weekdays (00:00 to 09:00 UTC).
fn in_tokyo() -> WorkHours {
    WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: 540, end: 1080 }], zone: WorkZone { bias: -540, ..Default::default() } }
}

/// Day view of a Saturday: its column shaded whole. The week: the five days worked shaded
/// before 08:00 and after 17:00, the two days off whole, all as tall.
#[test]
fn day_view_shades_the_hours_off() {
    let (mut a, dir) = app("shades-day");
    let ctx = egui::Context::default();
    let off = off_color(&a.ui.tokens);
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "day", "date": "2026-10-17"}));
    let saturday = filled(&settled(&ctx, &mut a, SIZE), off);
    assert_eq!(saturday.len(), 1, "{saturday:?}");
    a.run("calendar.view", json!({"mode": "week", "date": "2026-10-14"}));
    let columns = by_column(&filled(&settled(&ctx, &mut a, SIZE), off));
    assert_eq!(columns.len(), 7, "{columns:?}");
    assert_eq!(columns.iter().filter(|c| c.len() == 2).count(), 5, "{columns:?}");
    let whole: Vec<&egui::Rect> = columns.iter().filter(|c| c.len() == 1).flatten().collect();
    assert_eq!(whole.len(), 2);
    assert!(whole.iter().all(|r| (r.height() - saturday[0].height()).abs() < 0.5), "{whole:?}");
    // A worked day: 8 hours above, 7 below.
    for c in columns.iter().filter(|c| c.len() == 2) {
        let (above, below) = (c[0], c[1]);
        assert!((above.height() / below.height() - 8.0 / 7.0).abs() < 0.01, "{c:?}");
        assert!((above.height() + below.height() + 9.0 * above.height() / 8.0 - saturday[0].height()).abs() < 1.0, "{c:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A work week of Monday, Wednesday and Friday: those three days alone, a column each, and
/// Friday, worked until 13:00, shaded from then on.
#[test]
fn work_week_view_shades_each_days_own_hours() {
    let (mut a, dir) = app("shades-work-week");
    let ctx = egui::Context::default();
    let off = off_color(&a.ui.tokens);
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.workHours", json!({"days": [0, 2, 4]}));
    a.run("calendar.workHours", json!({"eachDay": true}));
    a.run("calendar.workHours", json!({"day": 4, "end": "13:00"}));
    a.run("calendar.view", json!({"mode": "workWeek", "date": "2026-10-14"}));
    assert_eq!(a.session.cal_day_list().len(), 3);
    let columns = by_column(&filled(&settled(&ctx, &mut a, SIZE), off));
    assert_eq!(columns.len(), 3, "a column for each day worked: {columns:?}");
    assert!(columns.iter().all(|c| c.len() == 2), "{columns:?}");
    let hour = columns[0][0].height() / 8.0;
    let (monday, friday) = (columns[0][1], columns[2][1]);
    assert!((monday.min.y - friday.min.y - 4.0 * hour).abs() < 0.5, "Friday's ends four hours sooner: {monday:?} {friday:?}");
    assert!((columns[1][1].min.y - monday.min.y).abs() < 0.5, "Wednesday's as Monday's");
    let _ = std::fs::remove_dir_all(dir);
}

/// A colleague's row in the Schedule view: lighter where they work, in Tokyo (00:00 to 09:00
/// here), the user's own row from 08:00 to 17:00.
#[test]
fn schedule_row_uses_the_colleagues_hours() {
    let (mut a, dir) = app("shades-schedule");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@example.com", "ews": "mail.example.com", "username": "riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let ana = shared_calendar_id("ana@example.com");
    let p = a.session.pim_mut(&id);
    p.calendar_groups = vec!["Team".into()];
    for (cal, name) in [("calendar", "Calendar"), (ana.as_str(), "Ana")] {
        p.calendars.push(CalendarInfo { id: cal.into(), name: name.into(), group: "Team".into(), ..Default::default() });
    }
    a.session.prefs.hidden_calendars.insert(quatrelle_engine::Session::calendar_key(&id, &ana));
    a.run("view.module", json!({"name": "calendar"}));
    a.session.open_schedule_group(Some((Some(&id), "Team"))).unwrap();
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    settled(&ctx, &mut a, SIZE);
    let day = a.session.local_midnight(a.session.cal_days().0);
    let people = vec![Availability { email: "ana@example.com".into(), work: Some(in_tokyo()), ..Default::default() }];
    a.session.apply(quatrelle_engine::model::job::Event::Availability { account: id.clone(), from: day, to: day + 86_400, people, error: None });
    let shapes = settled(&ctx, &mut a, SIZE);
    // Each row's lane (drawn whole in the hours off's colour), and the stretch lighter in it.
    let t = a.ui.tokens;
    let lanes = filled(&shapes, t.hover_row);
    let worked = |calendar: &str| {
        let row = ctx.read_response(schedule_lane_id(&id, calendar)).map(|r| r.rect).unwrap_or_else(|| panic!("{calendar}'s row"));
        let lane = lanes.iter().find(|l| l.intersects(row) && (l.center().y - row.center().y).abs() < 2.0).copied();
        let lane = lane.unwrap_or_else(|| panic!("{calendar}: no lane by {row:?} in {lanes:?}"));
        let on: Vec<egui::Rect> = filled(&shapes, t.surface)
            .into_iter()
            .filter(|r| (r.min.y - lane.min.y).abs() < 0.5 && (r.max.y - lane.max.y).abs() < 0.5 && lane.contains_rect(*r))
            .collect();
        assert_eq!(on.len(), 1, "{calendar}: {on:?} in {lane:?}");
        on[0]
    };
    let (mine, hers) = (worked("calendar"), worked(&ana));
    let hour = mine.width() / 9.0;
    assert!((hers.width() - mine.width()).abs() < 0.5, "nine hours each: {mine:?} {hers:?}");
    assert!((mine.min.x - hers.min.x - 8.0 * hour).abs() < 0.5, "hers start eight hours before mine: {mine:?} {hers:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Scheduling Assistant: the organizer's row shaded outside 08:00 to 17:00, Ana's (in
/// Tokyo) after 09:00, and the row of everyone outside the hour they both work.
#[test]
fn assistant_shades_where_not_everyone_works() {
    let (mut a, dir) = app("shades-assistant");
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 900.0);
    let off = off_color(&a.ui.tokens);
    frame_sized(&ctx, &mut a, vec![], size);
    let start = NOW + 2 * 3600;
    let mut d = Dialog::new_event(&a.session, Some(start));
    if let Dialog::Event(f) = &mut d {
        f.guests = "Ana <ana@example.com>".into();
        f.scheduling = true;
    }
    a.ui.dialog = Some(d);
    settled(&ctx, &mut a, size);
    let day_from = NOW - NOW.rem_euclid(86_400);
    let people = vec![Availability { email: "ana@example.com".into(), work: Some(in_tokyo()), ..Default::default() }];
    a.session.apply(quatrelle_engine::model::job::Event::Availability {
        account: "sample".into(),
        from: day_from,
        to: day_from + 86_400,
        people,
        error: None,
    });
    let shapes = settled(&ctx, &mut a, size);
    let w = a.ui.event_windows.first().map_or(0, |(w, _)| *w);
    let timeline = ctx.read_response(crate::pim_dialogs::scheduling::timeline_id(w)).map(|r| r.rect).expect("the timeline is drawn");
    let (h0, h1) = crate::pim_dialogs::scheduling::hours_shown(start, start + 3600, day_from);
    let hour_at = |x: f32| ((h0 as f32 + (x - timeline.min.x) / timeline.width() * (h1 - h0) as f32) * 100.0).round() / 100.0;
    let row_h = timeline.height() / 3.0;
    let row = |k: f32| {
        let (top, bottom) = (timeline.min.y + row_h * k, timeline.min.y + row_h * (k + 1.0));
        let mut spans: Vec<(f32, f32)> = filled(&shapes, off)
            .into_iter()
            .filter(|r| r.center().y > top && r.center().y < bottom)
            .map(|r| (hour_at(r.min.x), hour_at(r.max.x)))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        spans
    };
    let h1 = h1 as f32;
    assert_eq!(row(0.0), [(7.0, 8.0), (9.0, h1)], "everyone: only 08:00 to 09:00 is worked by all");
    assert_eq!(row(1.0), [(7.0, 8.0), (17.0, h1)], "the organizer");
    assert_eq!(row(2.0), [(9.0, h1)], "Ana, in Tokyo");
    let _ = std::fs::remove_dir_all(dir);
}

/// A backend that keeps the jobs it is given.
struct Recorder(Rc<RefCell<Vec<Job>>>);

impl crate::Backend for Recorder {
    fn submit(&mut self, job: Job) {
        self.0.borrow_mut().push(job);
    }
    fn poll(&mut self) -> Vec<quatrelle_engine::model::job::Event> {
        Vec::new()
    }
}

/// An Exchange account whose calendar and Ana's, which she shares, are in the group Team, both
/// shown; the jobs the app sends from then on, kept.
fn with_anas_calendar(a: &mut MailApp) -> (String, String, Rc<RefCell<Vec<Job>>>) {
    let id = a
        .session
        .run("account.add", &json!({"email": "riley@example.com", "ews": "mail.example.com", "username": "riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let ana = shared_calendar_id("ana@example.com");
    let p = a.session.pim_mut(&id);
    p.calendar_groups = vec!["Team".into()];
    for (cal, name) in [("calendar", "Calendar"), (ana.as_str(), "Ana")] {
        p.calendars.push(CalendarInfo { id: cal.into(), name: name.into(), group: "Team".into(), ..Default::default() });
    }
    let jobs = Rc::new(RefCell::new(Vec::new()));
    a.backend = Box::new(Recorder(jobs.clone()));
    (id, ana, jobs)
}

/// The free/busy asked of the account's server: (account, whose, from, to).
fn availability_asked(jobs: &RefCell<Vec<Job>>) -> Vec<(String, Vec<String>, i64, i64)> {
    jobs.borrow()
        .iter()
        .filter_map(|j| match j {
            Job::GetAvailability { account, emails, from, to } => Some((account.clone(), emails.clone(), *from, *to)),
            _ => None,
        })
        .collect()
}

/// Ana's calendar beside the user's, in a pane of its own: shaded by her hours as her server gives
/// them with her free/busy time (asked once, on display), in her zone: 08:00 to 17:00 in Sydney
/// (UTC+11 in October) is 21:00 to 06:00 here, the hours between shaded, in one stretch.
#[test]
fn a_shared_calendar_is_shaded_in_its_owners_zone() {
    let (mut a, dir) = app("shades-shared-zone");
    let ctx = egui::Context::default();
    let off = off_color(&a.ui.tokens);
    let (id, _, jobs) = with_anas_calendar(&mut a);
    a.session.prefs.calendars_side_by_side = true;
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "day", "date": "2026-10-14"}));
    let columns = by_column(&filled(&settled(&ctx, &mut a, SIZE), off));
    assert!(columns.len() >= 2 && columns.iter().all(|c| c.len() == 2), "the user's own hours everywhere, till hers are known: {columns:?}");
    let day = a.session.local_midnight(a.session.cal_day());
    assert_eq!(availability_asked(&jobs), [(id.clone(), vec!["ana@example.com".to_string()], day, day + 86_400)], "her hours asked once");
    let sydney = WorkZone::of_zone(&quatrelle_engine::model::zone::Zone::named("Australia/Sydney").unwrap(), 2026);
    let work = WorkHours { periods: vec![WorkPeriod { days: MONDAY_TO_FRIDAY, start: 480, end: 1020 }], zone: sydney };
    let people = vec![Availability { email: "ana@example.com".into(), work: Some(work), ..Default::default() }];
    a.session.apply(quatrelle_engine::model::job::Event::Availability { account: id, from: day, to: day + 86_400, people, error: None });
    let columns = by_column(&filled(&settled(&ctx, &mut a, SIZE), off));
    let mine = columns.iter().find(|c| c.len() == 2).unwrap_or_else(|| panic!("the user's pane: {columns:?}"));
    let hers: Vec<&Vec<egui::Rect>> = columns.iter().filter(|c| c.len() == 1).collect();
    assert_eq!(hers.len(), 1, "her pane alone: {columns:?}");
    let (hers, above) = (hers[0][0], mine[0]);
    let hour = above.height() / 8.0;
    assert!((hers.min.y - above.min.y - 6.0 * hour).abs() < 0.5, "shaded from 06:00: {hers:?} {above:?}");
    assert!((hers.height() - 15.0 * hour).abs() < 0.5, "to 21:00: {hers:?}");
    assert_eq!(availability_asked(&jobs).len(), 1, "not asked again");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Schedule view of a group with Ana's shared calendar: her appointments are here, but her
/// work hours come with her free/busy time, asked of the account's server once, on display; the
/// user's own calendar's owner isn't asked.
#[test]
fn schedule_asks_the_owners_of_shared_rows() {
    let (mut a, dir) = app("shades-shared-schedule");
    let ctx = egui::Context::default();
    let (id, ana, jobs) = with_anas_calendar(&mut a);
    a.run("view.module", json!({"name": "calendar"}));
    a.session.open_schedule_group(Some((Some(&id), "Team"))).unwrap();
    a.run("calendar.view", json!({"mode": "schedule", "date": "today"}));
    settled(&ctx, &mut a, SIZE);
    let (rows, _) = a.session.schedule_rows();
    let row = rows.iter().find(|r| r.calendar == ana).unwrap_or_else(|| panic!("her row"));
    assert_eq!((row.source, row.own), (quatrelle_engine::RowSource::Events, false), "her appointments are here");
    let day = a.session.local_midnight(a.session.cal_days().0);
    assert_eq!(availability_asked(&jobs), [(id.clone(), vec!["ana@example.com".to_string()], day, day + 86_400)]);
    settled(&ctx, &mut a, SIZE);
    assert_eq!(availability_asked(&jobs).len(), 1, "once");
    let _ = std::fs::remove_dir_all(dir);
}

/// A shared calendar whose owner has no address free/busy can be asked about, beside the user's:
/// shaded by the user's own hours, and nothing asked (asked anyway, the refusal came back at
/// every frame), as the Schedule view does.
#[test]
fn a_shared_calendar_without_an_address_asks_nothing() {
    let (mut a, dir) = app("shades-shared-no-address");
    let ctx = egui::Context::default();
    let off = off_color(&a.ui.tokens);
    let (id, _, jobs) = with_anas_calendar(&mut a);
    let p = a.session.pim_mut(&id);
    p.calendars.retain(|c| c.name != "Ana");
    let room = shared_calendar_id("studio-b");
    p.calendars.push(CalendarInfo { id: room, name: "Studio B".into(), group: "Team".into(), ..Default::default() });
    a.session.prefs.calendars_side_by_side = true;
    a.run("view.module", json!({"name": "calendar"}));
    a.run("calendar.view", json!({"mode": "day", "date": "2026-10-14"}));
    let notices = a.session.notices.len();
    let columns = by_column(&filled(&settled(&ctx, &mut a, SIZE), off));
    assert!(columns.len() >= 2 && columns.iter().all(|c| c.len() == 2), "the user's own hours everywhere: {columns:?}");
    assert!(availability_asked(&jobs).is_empty(), "nothing asked");
    let said: Vec<&str> = a.session.notices.iter().skip(notices).map(|n| n.text.as_str()).collect();
    assert!(said.is_empty(), "nothing refused: {said:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The Scheduling Assistant's row of everyone says there's no information where a guest's time
/// isn't known (here Ana's: her calendar isn't on this computer), as their own row does; once it
/// comes, it shows only the busy times.
#[test]
fn assistant_everyone_row_says_what_isnt_known() {
    let (mut a, dir) = app("assistant-everyone-unknown");
    let ctx = egui::Context::default();
    let size = egui::vec2(1280.0, 900.0);
    let (no_data, _) = crate::pim_dialogs::scheduling::colors(quatrelle_engine::model::scheduling::BusyKind::NoData, &a.ui.tokens);
    frame_sized(&ctx, &mut a, vec![], size);
    let start = NOW + 2 * 3600;
    let mut d = Dialog::new_event(&a.session, Some(start));
    if let Dialog::Event(f) = &mut d {
        f.guests = "Ana <ana@example.com>".into();
        f.scheduling = true;
    }
    a.ui.dialog = Some(d);
    let everyone = |ctx: &egui::Context, a: &mut MailApp| {
        let shapes = settled(ctx, a, size);
        let w = a.ui.event_windows.first().map_or(0, |(w, _)| *w);
        let timeline = ctx.read_response(crate::pim_dialogs::scheduling::timeline_id(w)).map(|r| r.rect).expect("the timeline is drawn");
        let row_h = timeline.height() / 3.0;
        filled(&shapes, no_data).into_iter().filter(|r| r.center().y > timeline.min.y && r.center().y < timeline.min.y + row_h).count()
    };
    assert!(everyone(&ctx, &mut a) > 0, "no information on everyone's row while Ana's isn't known");
    let day_from = NOW - NOW.rem_euclid(86_400);
    let people = vec![Availability { email: "ana@example.com".into(), ..Default::default() }];
    a.session.apply(quatrelle_engine::model::job::Event::Availability {
        account: "sample".into(),
        from: day_from,
        to: day_from + 86_400,
        people,
        error: None,
    });
    assert_eq!(everyone(&ctx, &mut a), 0, "known: only the busy times");
    let _ = std::fs::remove_dir_all(dir);
}
