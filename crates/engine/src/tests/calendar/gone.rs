// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an appointment changed here and deleted on the server meanwhile. Its change was
//! refused at every sync ("not on the server any more"), the appointment kept here for good
//! (a "test" appointment, 03/11). The server wins: it goes here too, said once.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{CalendarInfo, DavSync, StoredEvent};

use super::*;

const MINE: &str = "ews:calendar";

#[test]
fn an_appointment_deleted_on_the_server_goes_here_too_said_once() {
    let mut s = Session::open(Some(temp("gone-on-server")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let start = 1_792_400_400;
    let event = |href: &str, uid: &str, summary: &str| StoredEvent {
        calendar: MINE.into(),
        href: href.into(),
        etag: "ck".into(),
        event: CalEvent { uid: uid.into(), summary: summary.into(), start, end: start + 1800, ..Default::default() },
        ..Default::default()
    };
    let kept = event("KEPT1", "kept-1", "Lunch");
    {
        let p = s.pim_mut(&id);
        p.calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }];
        // "test", moved here; a series and one of its occurrences changed here; one left alone.
        let mut test = event("GONE1", "test-1", "test");
        test.dirty = true;
        let series = StoredEvent {
            event: CalEvent { rrule: Some("FREQ=WEEKLY".into()), ..event("SERIES1", "standup-1", "Stand-up").event },
            ..event("SERIES1", "standup-1", "Stand-up")
        };
        let occurrence = StoredEvent {
            href: String::new(),
            etag: String::new(),
            event: CalEvent {
                recurrence_id: Some(start + 7 * 86_400),
                start: start + 7 * 86_400 + 3600,
                end: start + 7 * 86_400 + 5400,
                ..series.event.clone()
            },
            dirty: true,
            ..series.clone()
        };
        p.events = vec![test, series, occurrence, kept.clone()];
    }
    let server = |gone: &[&str]| DavSync {
        calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![MINE.into()],
        events: vec![kept.clone()],
        gone_events: gone.iter().map(|g| (*g).to_string()).collect(),
        ..Default::default()
    };
    s.apply_dav(&id, &server(&["GONE1", "SERIES1"]));
    let uids: Vec<&str> = s.pim[&id].events.iter().map(|e| e.event.uid.as_str()).collect();
    assert_eq!(uids, ["kept-1"], "gone here too, the series with its occurrence");
    let said =
        |s: &Session| s.notices.iter().filter(|n| n.text.contains("deleted on the server meanwhile")).map(|n| n.text.clone()).collect::<Vec<_>>();
    assert_eq!(said(&s).len(), 2, "one message per appointment: {:?}", said(&s));
    assert!(said(&s).iter().any(|t| t.starts_with("test: ")), "{:?}", said(&s));
    assert!(!s.notices.iter().any(|n| n.text.contains("its series is no longer on the server")), "the occurrence went with its series, unsaid");
    // The next sync: nothing comes back, nothing is said again.
    s.apply_dav(&id, &server(&[]));
    assert_eq!(s.pim[&id].events.len(), 1);
    assert_eq!(said(&s).len(), 2, "said once");
    done(s);
}

/// Issue #312: a change the server refuses for good (Exchange keeping a field of the item for
/// itself) is given up: not sent again, the series as the server has it comes back, and a
/// changed occurrence made here whose change was refused too, that the server never stored,
/// goes (it stayed, as if stored, for good).
#[test]
fn a_change_the_server_refused_for_good_is_given_up() {
    let mut s = Session::open(Some(temp("refused-change")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let start = 1_792_400_400;
    let series = StoredEvent {
        calendar: MINE.into(),
        href: "SERIES1".into(),
        etag: "ck".into(),
        event: CalEvent {
            uid: "standup-1".into(),
            summary: "Stand-up".into(),
            start,
            end: start + 1800,
            rrule: Some("FREQ=WEEKLY".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let occurrence = StoredEvent {
        href: String::new(),
        etag: String::new(),
        event: CalEvent { recurrence_id: Some(start + 7 * 86_400), summary: "Stand-up, that week".into(), rrule: None, ..series.event.clone() },
        dirty: true,
        ..series.clone()
    };
    let mut changed = series.clone();
    changed.event.location = "Room 2".into();
    changed.dirty = true;
    s.pim_mut(&id).calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }];
    s.pim_mut(&id).events = vec![changed, occurrence];
    let refused = DavSync {
        calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![MINE.into()],
        events: vec![series.clone()],
        refused_changes: vec![
            quatrelle_model::pim::RefusedChange { uid: "standup-1".into(), recurrence_id: None, calendar: MINE.into() },
            quatrelle_model::pim::RefusedChange { uid: "standup-1".into(), recurrence_id: Some(start + 7 * 86_400), calendar: MINE.into() },
        ],
        errors: vec![
            "Stand-up: Set action is invalid for property. (ErrorInvalidPropertySet: calendar:Recurrence); the server's copy is kept".into(),
            "Stand-up, that week: Set action is invalid for property. (ErrorInvalidPropertySet: calendar:Location); the server's copy is kept".into(),
        ],
        ..Default::default()
    };
    s.apply_dav(&id, &refused);
    let parts: Vec<(Option<i64>, bool, &str)> =
        s.pim[&id].events.iter().map(|e| (e.event.recurrence_id, e.dirty, e.event.location.as_str())).collect();
    assert_eq!(parts, [(None, false, "")], "the series as the server has it, nothing left to send");
    done(s);
}

/// Found in review: a change refused for good was given up by its UID alone, which a series and
/// all its changed occurrences share. Two occurrences changed here before a sync, the first
/// refused for good, the second failing otherwise (the network): the second, to be sent again at
/// the next sync, went with the first, and was never sent. Only what was refused is given up.
#[test]
fn a_change_refused_for_good_leaves_the_seriess_other_changes() {
    let mut s = Session::open(Some(temp("refused-one-of-two")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let start = 1_792_400_400;
    let series = StoredEvent {
        calendar: MINE.into(),
        href: "SERIES1".into(),
        etag: "ck".into(),
        event: CalEvent {
            uid: "standup-1".into(),
            summary: "Stand-up".into(),
            start,
            end: start + 1800,
            rrule: Some("FREQ=WEEKLY".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let week = |n: i64| StoredEvent {
        href: String::new(),
        etag: String::new(),
        event: CalEvent { recurrence_id: Some(start + n * 7 * 86_400), summary: format!("Stand-up, week {n}"), rrule: None, ..series.event.clone() },
        dirty: true,
        ..series.clone()
    };
    s.pim_mut(&id).calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }];
    s.pim_mut(&id).events = vec![series.clone(), week(1), week(2)];
    let sync = DavSync {
        calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
        synced_calendars: vec![MINE.into()],
        events: vec![series.clone()],
        refused_changes: vec![quatrelle_model::pim::RefusedChange {
            uid: "standup-1".into(),
            recurrence_id: Some(start + 7 * 86_400),
            calendar: MINE.into(),
        }],
        errors: vec![
            "Stand-up, week 1: Set action is invalid for property. (ErrorInvalidPropertySet: calendar:Location); the server's copy is kept".into(),
            "Stand-up, week 2: the connection was lost".into(),
        ],
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    let parts: Vec<(Option<i64>, bool)> = s.pim[&id].events.iter().map(|e| (e.event.recurrence_id, e.dirty)).collect();
    assert_eq!(parts, [(None, false), (Some(start + 14 * 86_400), true)], "week 2 is still to send, week 1 given up");
    done(s);
}
