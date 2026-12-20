// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the next time a meeting's guests, its rooms and the user are all free
//! (upstream issue #277).

use super::*;
use crate::NEXT_FREE_DAYS;

/// The Unix time of a local `YYYY-MM-DDTHH:MM` (the tests' clock is at UTC).
fn at(text: &str) -> i64 {
    crate::parse_local(text, &quatrelle_model::dates::Clock::new(0, 0)).unwrap().0
}

/// On an Exchange account, the guests' and rooms' times are asked once, for six weeks from the
/// day looked from, everyone at once: never per time tried. Busy, tentative and out of office
/// take their time, working elsewhere doesn't; the meeting is put on the half hour, in the
/// working hours (8:00 to 17:00) of a working day; someone whose times couldn't be had, or
/// haven't come in a minute, counts as free; the guests asked about are capped; lengths out of
/// bounds are refused.
#[test]
fn the_next_free_time_reads_the_guests_times_asked_once() {
    let mut s = Session::open(Some(temp("next-free-ews")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "riley@studio.example", "ews": "mail.studio.example", "username": "riley", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let guests = ["ana@studio.example", "Riley@studio.example", "room.seine@studio.example"];
    let ask =
        |s: &mut Session, start: &str| s.run("event.nextFree", &json!({"account": id, "emails": guests, "start": start, "minutes": 60})).unwrap();
    // Monday 19 October, from 9:00: their times are asked for once, the user's own address left
    // out (their calendar counts instead).
    assert_eq!(ask(&mut s, "2026-10-19T09:00")["state"], "loading");
    let (from, to) = (at("2026-10-19T00:00"), at("2026-10-19T00:00") + NEXT_FREE_DAYS * 86_400);
    let jobs = s.take_jobs();
    assert!(
        matches!(jobs.as_slice(), [Job::GetAvailability { emails, from: f, to: t, .. }]
            if emails == &["ana@studio.example".to_string(), "room.seine@studio.example".to_string()] && *f == from && *t == to),
        "{jobs:?}"
    );
    assert_eq!(ask(&mut s, "2026-10-19T09:00")["state"], "loading");
    assert!(s.take_jobs().is_empty(), "asked once");
    let slot = |start: &str, end: &str, kind: BusyKind| BusySlot { start: at(start), end: at(end), kind, subject: String::new() };
    s.apply(Event::Availability {
        account: id.clone(),
        from,
        to,
        people: vec![
            Availability {
                email: "ana@studio.example".into(),
                slots: vec![
                    slot("2026-10-19T09:00", "2026-10-19T10:30", BusyKind::Busy),
                    slot("2026-10-19T12:00", "2026-10-19T17:00", BusyKind::WorkingElsewhere),
                ],
                error: None,
                ..Default::default()
            },
            Availability {
                email: "room.seine@studio.example".into(),
                slots: vec![slot("2026-10-19T11:00", "2026-10-19T12:00", BusyKind::Tentative)],
                error: None,
                ..Default::default()
            },
        ],
        error: None,
    });
    // Ana busy until 10:30, the room held from 11:00 to 12:00: noon, working elsewhere being free.
    let r = ask(&mut s, "2026-10-19T09:00");
    assert_eq!((r["state"].as_str(), r["found"].as_bool()), (Some("ready"), Some(true)), "{r}");
    assert_eq!((r["start"].as_i64(), r["end"].as_i64()), (Some(at("2026-10-19T12:00")), Some(at("2026-10-19T13:00"))));
    // An hour from 16:30 would end past the working day: the next day's first.
    let r = ask(&mut s, "2026-10-19T16:30");
    assert_eq!(r["start"].as_i64(), Some(at("2026-10-20T08:00")), "{r}");
    assert!(s.take_jobs().is_empty(), "the same window, read again");
    // On the half hour from an odd time.
    assert_eq!(ask(&mut s, "2026-10-19T10:40")["start"].as_i64(), Some(at("2026-10-19T12:00")));
    let r = s.run("event.nextFree", &json!({"account": id, "emails": guests, "start": "2026-10-19T08:10", "minutes": 30})).unwrap();
    assert_eq!(r["start"].as_i64(), Some(at("2026-10-19T08:30")), "{r}");
    // From Friday 16:30, another window: asked; the server failing, everyone counts as free,
    // and the weekend is passed over.
    assert_eq!(ask(&mut s, "2026-10-23T16:30")["state"], "loading");
    let jobs = s.take_jobs();
    let Some(Job::GetAvailability { from, to, .. }) = jobs.first() else { panic!("{jobs:?}") };
    let (from, to) = (*from, *to);
    s.apply(Event::Availability { account: id.clone(), from, to, people: Vec::new(), error: Some("no connection".into()) });
    assert_eq!(ask(&mut s, "2026-10-23T16:30")["start"].as_i64(), Some(at("2026-10-26T08:00")));
    // From the past: from now on (Wednesday 14 October, noon). No guests: nothing asked.
    let r = s.run("event.nextFree", &json!({"account": id, "attendees": "", "start": "2026-10-01T09:00", "minutes": 30})).unwrap();
    assert_eq!(r["start"].as_i64(), Some(NOW), "{r}");
    assert!(s.take_jobs().is_empty());
    // A meeting longer than the working day: any time.
    let r = s.run("event.nextFree", &json!({"account": id, "emails": "", "start": "2026-10-17T09:00", "minutes": 600})).unwrap();
    assert_eq!(r["start"].as_i64(), Some(at("2026-10-17T09:00")), "{r}");
    // Lengths out of bounds, no start: refused.
    for bad in [
        json!({"emails": [], "start": "2026-10-19T09:00", "minutes": 0}),
        json!({"emails": [], "start": "2026-10-19T09:00", "minutes": 2000}),
        json!({"emails": [], "minutes": 60}),
    ] {
        assert!(s.run("event.nextFree", &bad).is_err(), "{bad}");
    }
    // Hundreds of guests: the first hundred asked about.
    let many: Vec<String> = (0..300).map(|i| format!("guest{i}@studio.example")).collect();
    s.run("event.nextFree", &json!({"account": id, "emails": many, "start": "2026-11-02T09:00", "minutes": 30})).unwrap();
    let jobs = s.take_jobs();
    assert!(
        matches!(jobs.as_slice(), [Job::GetAvailability { emails, .. }] if emails.len() == quatrelle_model::scheduling::MAX_PEOPLE && emails[99] == "guest99@studio.example"),
        "{jobs:?}"
    );
    let r = s.run("event.nextFree", &json!({"account": id, "emails": many, "start": "2026-11-02T09:00", "minutes": 30})).unwrap();
    assert_eq!(r["state"], "loading", "{r}");
    // Their server never answering, after a minute: no information, which is free.
    s.clock.now += crate::SCHEDULE_WAIT;
    let r = s.run("event.nextFree", &json!({"account": id, "emails": many, "start": "2026-11-02T09:00", "minutes": 30})).unwrap();
    assert_eq!(r["start"].as_i64(), Some(at("2026-11-02T09:00")), "{r}");
    assert!(s.take_jobs().is_empty(), "not asked again");
    done(s);
}

/// The user's own calendar counts: an event takes its time, a series' occurrences too, but not
/// the meeting being moved, nor a time shown as free.
#[test]
fn the_next_free_time_passes_the_users_own_events() {
    let mut s = sample_session("next-free-own");
    let make = |s: &mut Session, summary: &str, start: &str, end: &str, extra: Value| {
        let mut v = json!({"summary": summary, "start": start, "end": end});
        if let (Some(v), Some(extra)) = (v.as_object_mut(), extra.as_object()) {
            v.extend(extra.clone());
        }
        s.run("event.create", &v).unwrap()["uid"].as_str().unwrap().to_string()
    };
    let review = make(&mut s, "Review", "2026-11-16T08:00", "2026-11-16T09:30", json!({}));
    make(&mut s, "Lunch", "2026-11-16T12:00", "2026-11-16T13:00", json!({"showAs": "free"}));
    s.take_jobs();
    let next = |s: &mut Session, uid: Option<&str>| {
        let mut v = json!({"emails": [], "start": "2026-11-16T08:00", "minutes": 60});
        if let Some(uid) = uid {
            v["uid"] = json!(uid);
        }
        s.run("event.nextFree", &v).unwrap()["start"].as_i64()
    };
    // The review until 9:30, the sample's stand-up from 9:30 to 9:45: the half hour after it.
    assert_eq!(next(&mut s, None), Some(at("2026-11-16T10:00")));
    assert_eq!(next(&mut s, Some(&review)), Some(at("2026-11-16T08:00")), "the meeting being moved");
    // The free lunch hour can take it.
    make(&mut s, "Focus", "2026-11-16T09:30", "2026-11-16T12:00", json!({}));
    assert_eq!(next(&mut s, None), Some(at("2026-11-16T12:00")));
    done(s);
}
