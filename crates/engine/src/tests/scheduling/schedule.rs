// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the calendar's Schedule view. A mode of its own, kept for next time and known to
//! the saved views; its rows (the calendars shown, or a calendar group's members); a colleague's
//! free/busy asked of an Exchange server for a row whose appointments aren't here, once a window,
//! a hostile answer kept within the window, a late one said late; the bounds.

use quatrelle_model::pim::{CalendarInfo, StoredEvent, shared_calendar_id};
use quatrelle_model::scheduling::{Availability, BusyKind, BusySlot, MAX_SLOTS};

use super::*;
use crate::{AgendaItem, CalMode, Prefs};

/// The day of `NOW` (2026-10-14), from midnight UTC (the tests' clock has no offset).
const DAY: i64 = NOW - NOW % 86_400;

fn rows(r: &Value) -> &Vec<Value> {
    r["rows"].as_array().unwrap()
}

fn row<'a>(r: &'a Value, calendar: &str) -> &'a Value {
    rows(r).iter().find(|x| x["calendar"] == calendar).unwrap_or_else(|| panic!("no row for {calendar}: {r}"))
}

/// Schedule view is a mode of the calendar: a day shown, a step a day, kept in the settings (and
/// read back as it was), and one of Quatrelle's calendar views.
#[test]
fn the_schedule_view_is_a_mode_kept_for_next_time() {
    let mut s = sample_session("schedule-mode");
    s.run("calendar.view", &json!({"mode": "schedule", "date": "2026-10-14"})).unwrap();
    assert_eq!(s.cal_mode, CalMode::Schedule);
    let today = DAY / 86_400;
    assert_eq!(s.cal_days(), (today, today + 1), "one day across");
    s.run("calendar.goto", &json!({"step": 1})).unwrap();
    assert_eq!(s.cal_days().0, today + 1, "a step is a day");
    assert_eq!(s.prefs.calendar_look.mode, "schedule");
    let (back, unread) = Prefs::from_saved(&s.prefs.to_saved()).unwrap();
    assert!(unread.is_empty(), "{unread:?}");
    assert_eq!(back.calendar_look.mode(), CalMode::Schedule, "read back as it was");
    // The other modes are kept too.
    s.run("calendar.view", &json!({"mode": "month"})).unwrap();
    assert_eq!(s.prefs.calendar_look.mode(), CalMode::Month);
    // A saved view knows it, and puts it back.
    let views = s.run("view.views", &json!({"module": "calendar"})).unwrap();
    assert!(views.to_string().contains("\"schedule\""), "{views}");
    s.run("view.apply", &json!({"module": "calendar", "view": "schedule"})).unwrap();
    assert_eq!((s.cal_mode, s.prefs.calendar_look.mode()), (CalMode::Schedule, CalMode::Schedule));
    s.run("calendar.timeScale", &json!({"minutes": 15})).unwrap();
    s.run("view.saveAs", &json!({"module": "calendar", "name": "Team day"})).unwrap();
    s.run("view.apply", &json!({"module": "calendar", "view": "week"})).unwrap();
    assert_eq!((s.cal_mode, s.prefs.calendar_look.scale()), (CalMode::Week, 30));
    s.run("view.apply", &json!({"module": "calendar", "name": "Team day"})).unwrap();
    assert_eq!((s.cal_mode, s.prefs.calendar_look.scale()), (CalMode::Schedule, 15));
    done(s);
}

/// The rows: each calendar shown, in the side pane's order, or each member of the calendar
/// group opened (kept for next time); all drawn from their appointments on an account with no
/// server to ask. What's wrong in the parameters changes nothing.
#[test]
fn rows_are_the_calendars_shown_or_a_groups_members() {
    let mut s = sample_session("schedule-rows");
    // Shown: other people's appointments are brought back from where they're set aside.
    s.run("view.calendar", &json!({})).unwrap();
    s.take_jobs();
    let shown: Vec<String> = s.shown_calendars().into_iter().map(|(_, c, _, _)| c).collect();
    let r = s.run("calendar.schedule", &json!({"date": "2026-10-14"})).unwrap();
    assert_eq!(rows(&r).iter().map(|x| x["calendar"].as_str().unwrap().to_string()).collect::<Vec<_>>(), shown);
    assert!(rows(&r).iter().all(|x| x["source"] == "events" && x["state"] == "ready"), "{r}");
    assert_eq!((r["from"].as_i64(), r["to"].as_i64(), r["group"].is_null()), (Some(DAY), Some(DAY + 86_400), true));
    assert!(s.take_jobs().is_empty(), "nothing asked of a server");
    // A group: its members, shown or not.
    let r = s.run("calendar.schedule", &json!({"group": "studio TEAM", "date": "2026-10-14"})).unwrap();
    assert_eq!(r["group"]["name"], "Studio team");
    let zoe = shared_calendar_id("zoe@studio.example");
    assert_eq!(rows(&r).len(), 2);
    let z = row(&r, &zoe);
    assert_eq!((z["email"].as_str(), z["own"].as_bool(), z["source"].as_str()), (Some("zoe@studio.example"), Some(false), Some("events")));
    let kinds: Vec<(&str, &str)> =
        z["busy"].as_array().unwrap().iter().map(|b| (b["subject"].as_str().unwrap(), b["kind"].as_str().unwrap())).collect();
    assert_eq!(kinds, [("Producers' call", "busy"), ("Casting session", "tentative")]);
    assert_eq!(s.prefs.calendar_look.schedule_group, "Studio team", "kept for next time");
    // The groups the view opens, and not the headings that only gather calendars on screen.
    assert!(s.schedule_group_known("sample", "studio team") && !s.schedule_group_known("other", "Studio team"));
    assert!(!s.schedule_group_known("sample", "My calendars") && !s.schedule_group_known("sample", "Shared calendars"));
    assert!(s.run("calendar.schedule", &json!({"account": "sample", "group": "Shared calendars"})).is_err(), "refused, as the menu knows");
    // Wrong parameters: refused, the group as it was.
    for bad in [
        json!({"group": "Nobody's group"}),
        json!({"group": 5}),
        json!({"group": null, "days": 0}),
        json!({"group": null, "days": 32}),
        json!({"group": null, "days": "two"}),
        json!({"group": null, "date": "the 14th"}),
        json!({"group": "Studio team", "account": "nobody"}),
        json!({"group": "x".repeat(100_000)}),
    ] {
        assert!(matches!(s.run("calendar.schedule", &bad), Err(CmdError::Params(_))), "{bad}");
        assert_eq!(s.schedule_group(), Some(("sample", "Studio team")), "{bad}");
    }
    // The rooms group: a room's row books the room.
    let r = s.run("calendar.schedule", &json!({"group": "Rooms"})).unwrap();
    assert!(rows(&r).iter().all(|x| x["room"] == true), "{r}");
    // Back to the calendars shown; a group gone shows them too.
    s.run("calendar.schedule", &json!({"group": null})).unwrap();
    assert_eq!(s.schedule_group(), None);
    s.prefs.calendar_look.schedule_group = "Gone".into();
    s.prefs.calendar_look.schedule_account = "sample".into();
    assert_eq!(s.schedule_rows().0.len(), shown.len(), "a group that's gone: the calendars shown");
    done(s);
}

/// An Exchange account with a group: its own calendar, a colleague shown (their appointments
/// here, a private one saying only that it's busy), a colleague left unticked and a public
/// folder's calendar. Returns the account.
fn exchange_with_a_group(s: &mut Session) -> String {
    s.run("view.calendar", &json!({})).unwrap();
    let id = s
        .run("account.add", &json!({"email": "riley@contoso.example", "ews": "mail.contoso.example", "username": "CONTOSO\\riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let cal = |id: &str, name: &str| CalendarInfo { id: id.into(), name: name.into(), read_only: true, group: "Team".into(), ..Default::default() };
    let (ben, ana) = (shared_calendar_id("ben@contoso.example"), shared_calendar_id("ana@contoso.example"));
    let p = s.pim_mut(&id);
    p.calendar_groups = vec!["Team".into()];
    p.calendars.push(cal(&ben, "Ben"));
    p.calendars.push(cal(&ana, "Ana"));
    p.calendars.push(cal("public:abc", "Front desk"));
    let event = |uid: &str, summary: &str, h: i64, private: bool| StoredEvent {
        calendar: ben.clone(),
        event: quatrelle_model::ical::CalEvent {
            uid: uid.into(),
            summary: summary.into(),
            start: DAY + h * 3600,
            end: DAY + (h + 1) * 3600,
            private,
            ..Default::default()
        },
        ..Default::default()
    };
    p.events.push(event("ben-1", "Budget", 9, false));
    p.events.push(event("ben-2", "Doctor", 15, true));
    s.prefs.hidden_calendars.insert(Session::calendar_key(&id, &ana));
    s.prefs.hidden_calendars.insert(Session::calendar_key(&id, "public:abc"));
    s.prefs.hidden_calendars.remove(&Session::calendar_key(&id, &ben));
    id
}

/// Free/busy jobs taken from the queue (the calendar's own reading jobs left aside).
fn availability_jobs(s: &mut Session) -> Vec<(Vec<String>, i64, i64)> {
    s.take_jobs()
        .into_iter()
        .filter_map(|j| match j {
            Job::GetAvailability { emails, from, to, .. } => Some((emails, from, to)),
            _ => None,
        })
        .collect()
}

/// A colleague whose calendar isn't here is asked of the server, once a window; the colleague
/// shown is drawn from their appointments (their private one says only that it's busy), and asked
/// about with them, once, for their work hours alone (in their zone, which only their server
/// says); the public folder's has no one to ask about. The server's answer is hostile: stretches outside
/// the day, the wrong way round, by the thousand, and someone never asked about; what's kept is
/// within the day, capped, and the stranger is let go. An answer that doesn't come is said late;
/// a refusal says why; Refresh asks again.
#[test]
fn a_members_free_busy_is_asked_of_the_server_and_kept_within_the_day() {
    let mut s = sample_session("schedule-free-busy");
    let id = exchange_with_a_group(&mut s);
    let (ben, ana) = (shared_calendar_id("ben@contoso.example"), shared_calendar_id("ana@contoso.example"));
    s.run("calendar.view", &json!({"mode": "schedule", "date": "2026-10-14"})).unwrap();
    let r = s.run("calendar.schedule", &json!({"group": "Team", "account": id, "date": "2026-10-14"})).unwrap();
    let both = |jobs: Vec<(Vec<String>, i64, i64)>| -> Vec<(Vec<String>, i64, i64)> {
        jobs.into_iter()
            .map(|(mut e, f, t)| {
                e.sort();
                (e, f, t)
            })
            .collect()
    };
    let ana_and_ben = || vec!["ana@contoso.example".to_string(), "ben@contoso.example".to_string()];
    assert_eq!(both(availability_jobs(&mut s)), [(ana_and_ben(), DAY, DAY + 86_400)], "Ana, and Ben for his hours, the day shown");
    assert_eq!((row(&r, &ana)["source"].as_str(), row(&r, &ana)["state"].as_str()), (Some("freeBusy"), Some("loading")));
    assert_eq!(row(&r, "public:abc")["state"], "noAddress");
    let b = &row(&r, &ben)["busy"];
    assert_eq!((b[0]["subject"].as_str(), b[0]["kind"].as_str()), (Some("Budget"), Some("busy")));
    assert!(b[1].get("subject").is_none() && b[1]["kind"] == "busy", "a colleague's private appointment: only busy: {b}");
    // Asked once a window.
    s.run("calendar.schedule", &json!({"date": "2026-10-14"})).unwrap();
    assert!(availability_jobs(&mut s).is_empty());
    // The hostile answer.
    let slot = |a: i64, b: i64| BusySlot { start: DAY + a, end: DAY + b, kind: BusyKind::Busy, subject: "Standup\nroom 4".into() };
    let mut slots = vec![slot(-7200, 3600), slot(9 * 3600, 10 * 3600), slot(50_000, 40_000), slot(90_000, 99_000), slot(80_000, 200_000)];
    slots.extend((0..20_000).map(|n| BusySlot { kind: BusyKind::Tentative, ..slot(12 * 3600 + n, 12 * 3600 + n + 1) }));
    let stranger = Availability { email: "mallory@contoso.example".into(), slots: vec![slot(0, 60)], error: None, ..Default::default() };
    s.apply(Event::Availability {
        account: id.clone(),
        from: DAY,
        to: DAY + 86_400,
        people: vec![Availability { email: "ANA@contoso.example".into(), slots, error: None, ..Default::default() }, stranger],
        error: None,
    });
    let r = s.run("calendar.schedule", &json!({"date": "2026-10-14"})).unwrap();
    let a = row(&r, &ana);
    assert_eq!(a["state"], "ready");
    let busy = a["busy"].as_array().unwrap();
    assert!(busy.len() <= MAX_SLOTS);
    assert!(
        busy.iter().all(|b| b["start"].as_i64() >= Some(DAY) && b["end"].as_i64() <= Some(DAY + 86_400) && b["end"].as_i64() > b["start"].as_i64())
    );
    assert_eq!(
        (busy[0]["start"].as_i64(), busy[0]["end"].as_i64(), busy[0]["subject"].as_str()),
        (Some(DAY), Some(DAY + 3600), Some("Standup room 4"))
    );
    assert_eq!(busy.last().map(|b| (b["start"].as_i64(), b["end"].as_i64())), Some((Some(DAY + 80_000), Some(DAY + 86_400))), "cut at the day's end");
    assert!(s.availability_now(&id, "mallory@contoso.example", DAY, DAY + 86_400).is_none(), "never asked about: let go");
    // The next day: asked again; not come after a minute: late.
    s.run("calendar.goto", &json!({"step": 1})).unwrap();
    s.run("calendar.schedule", &json!({})).unwrap();
    assert_eq!(availability_jobs(&mut s).len(), 1);
    s.set_clock(NOW + crate::SCHEDULE_WAIT + 1, 0);
    let r = s.run("calendar.schedule", &json!({})).unwrap();
    assert_eq!(row(&r, &ana)["state"], "late");
    // Refused: why; Refresh asks again.
    s.apply(Event::Availability {
        account: id.clone(),
        from: DAY + 86_400,
        to: DAY + 2 * 86_400,
        people: vec![Availability {
            email: "ana@contoso.example".into(),
            slots: Vec::new(),
            error: Some("no rights\nto her free/busy".into()),
            ..Default::default()
        }],
        error: None,
    });
    let r = s.run("calendar.schedule", &json!({})).unwrap();
    assert_eq!((row(&r, &ana)["state"].as_str(), row(&r, &ana)["error"].as_str()), (Some("failed"), Some("no rights to her free/busy")));
    assert!(availability_jobs(&mut s).is_empty(), "a refusal isn't asked again by itself");
    s.run("calendar.schedule", &json!({"refresh": true})).unwrap();
    assert_eq!(availability_jobs(&mut s).len(), 1, "Refresh asks again");
    // A month at most at once: the window asked is the month's.
    s.run("calendar.schedule", &json!({"days": 31, "date": "2026-10-14"})).unwrap();
    assert_eq!(both(availability_jobs(&mut s)), [(ana_and_ben(), DAY, DAY + 31 * 86_400)]);
    done(s);
}

/// Fifty rows at most, the others counted; one request for them all.
#[test]
fn fifty_rows_at_most_and_one_request() {
    let mut s = sample_session("schedule-bounds");
    let id = exchange_with_a_group(&mut s);
    let p = s.pim_mut(&id);
    for n in 0..70 {
        p.calendars.push(CalendarInfo {
            id: shared_calendar_id(&format!("p{n}@contoso.example")),
            name: format!("P{n}"),
            group: "Big".into(),
            ..Default::default()
        });
    }
    for n in 0..70 {
        s.prefs.hidden_calendars.insert(Session::calendar_key(&id, &shared_calendar_id(&format!("p{n}@contoso.example"))));
    }
    let r = s.run("calendar.schedule", &json!({"group": "Big", "account": id})).unwrap();
    assert_eq!((rows(&r).len(), r["more"].as_u64()), (crate::SCHEDULE_ROWS_MAX, Some(20)));
    let jobs = availability_jobs(&mut s);
    assert!(matches!(jobs.as_slice(), [(emails, _, _)] if emails.len() == crate::SCHEDULE_ROWS_MAX), "{jobs:?}");
    done(s);
}

/// How an appointment takes the time: cancelled or declined, free; unanswered or tentative,
/// tentative; else as it shows.
#[test]
fn appointments_take_the_time_as_they_show() {
    let item = |show_as, status: &str, needs_reply, answer: Option<&str>| AgendaItem {
        show_as,
        status: status.into(),
        needs_reply,
        answer: answer.map(str::to_string),
        ..Default::default()
    };
    use quatrelle_model::ical::ShowAs;
    for (it, kind) in [
        (item(ShowAs::Busy, "", false, None), BusyKind::Busy),
        (item(ShowAs::Busy, "CANCELLED", false, None), BusyKind::Free),
        (item(ShowAs::Busy, "", false, Some("DECLINED")), BusyKind::Free),
        (item(ShowAs::Busy, "", true, None), BusyKind::Tentative),
        (item(ShowAs::Busy, "TENTATIVE", false, None), BusyKind::Tentative),
        (item(ShowAs::OutOfOffice, "", false, None), BusyKind::OutOfOffice),
        (item(ShowAs::WorkingElsewhere, "", false, None), BusyKind::WorkingElsewhere),
        (item(ShowAs::Free, "", false, None), BusyKind::Free),
    ] {
        assert_eq!(crate::busy_kind(&it), kind, "{it:?}");
    }
}

/// A colleague's row is shaded by the hours their server gave with their free/busy time, in their
/// zone; a row whose owner's hours aren't known, or that come with a refusal, by the user's own.
#[test]
fn a_colleagues_row_has_their_own_work_hours() {
    use quatrelle_model::pim::work_hours::{WorkHours, WorkPeriod, WorkZone};
    let mut s = sample_session("schedule-work-hours");
    let id = exchange_with_a_group(&mut s);
    let (ben, ana) = (shared_calendar_id("ben@contoso.example"), shared_calendar_id("ana@contoso.example"));
    s.run("calendar.schedule", &json!({"group": "Team", "account": id, "date": "2026-10-14"})).unwrap();
    let tokyo = WorkHours { periods: vec![WorkPeriod::default()], zone: WorkZone { name: Some("Tokyo Standard Time".into()), ..Default::default() } };
    let answer = |error: Option<&str>| Event::Availability {
        account: id.clone(),
        from: DAY,
        to: DAY + 86_400,
        people: vec![Availability {
            email: "ana@contoso.example".into(),
            error: error.map(Into::into),
            work: Some(tokyo.clone()),
            ..Default::default()
        }],
        error: None,
    };
    s.apply(answer(None));
    let work = |s: &mut Session, calendar: &str| {
        let r = s.run("calendar.schedule", &json!({"date": "2026-10-14"})).unwrap();
        let spans =
            row(&r, calendar)["work"].as_array().unwrap().iter().map(|w| (w["start"].as_i64().unwrap() - DAY, w["end"].as_i64().unwrap() - DAY));
        spans.collect::<Vec<_>>()
    };
    assert_eq!(work(&mut s, &ana), [(0, 8 * 3600), (23 * 3600, 86_400)], "08:00 to 17:00 in Tokyo: 23:00 to 08:00 UTC");
    assert_eq!(s.work_of(&id, " ANA@contoso.example"), Some(&tokyo));
    assert_eq!(work(&mut s, &ben), [(8 * 3600, 17 * 3600)], "Ben's not known: the user's own");
    assert_eq!(s.person_work_spans(&id, "nobody@contoso.example", DAY, DAY + 86_400), [(DAY + 8 * 3600, DAY + 17 * 3600)]);
    // Hours that come with a refusal aren't taken.
    s.apply(answer(Some("no rights")));
    assert_eq!(s.work_of(&id, "ana@contoso.example"), None);
    assert_eq!(work(&mut s, &ana), [(8 * 3600, 17 * 3600)]);
    done(s);
}
