// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the meeting a forward or a proposal goes by is one account's alone, and one
//! occurrence of its series is made as it's sent.

use super::*;

const CAL: &str = "https://dav.example.org/cal/work/";
const UID: &str = "found@soundlab.example";

fn meeting(summary: &str, rrule: Option<&str>) -> CalEvent {
    CalEvent {
        uid: UID.into(),
        summary: summary.into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        rrule: rrule.map(String::from),
        organizer: Some(Attendee { email: ANA.1.into(), name: ANA.0.into(), ..Default::default() }),
        attendees: vec![me("ACCEPTED")],
        ..Default::default()
    }
}

fn keep(s: &mut Session, account: &str, event: CalEvent) {
    s.pim_mut(account).events.push(StoredEvent { calendar: CAL.into(), event, ..Default::default() });
}

/// The sample session, with a second account `other` beside it.
fn with_other(name: &str) -> Session {
    let mut s = sample_session(name);
    let mut other = s.accounts[0].clone();
    other.config.id = "other".into();
    other.config.email = "Pat@Studio.Example".into();
    other.config.username = "pat".into();
    s.accounts.push(other);
    s
}

#[test]
fn addresses_in_holds_the_email_and_a_mail_like_username() {
    let mut s = with_other("finding-addresses");
    assert_eq!(s.addresses_in("other"), ["pat@studio.example"], "a user name that isn't an address is left out");
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "other") {
        a.config.username = " PAT@work.example ".into();
    }
    assert_eq!(s.addresses_in("other"), ["pat@studio.example", "pat@work.example"]);
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == "other") {
        a.config.username = "pat@studio.example".into();
    }
    assert_eq!(s.addresses_in("other"), ["pat@studio.example"], "no address twice");
    assert!(s.addresses_in("nobody").is_empty());
    done(s);
}

#[test]
fn event_account_finds_the_calendar_holding_it() {
    let mut s = with_other("finding-account");
    assert_eq!(s.event_account(UID), None);
    keep(&mut s, "other", meeting("Mix review", None));
    assert_eq!(s.event_account(UID).as_deref(), Some("other"));
    // The same meeting kept as an Exchange single appointment.
    assert_eq!(s.event_account(&format!("{UID}#1234")).as_deref(), Some("other"));
    assert_eq!(s.event_account("else@soundlab.example"), None);
    // The account of the open message first, when both have it.
    keep(&mut s, "sample", meeting("Mix review", None));
    deliver(&mut s, 1, ANA, "REQUEST", &[meeting("Mix review", None)], NOW);
    assert_eq!(s.event_account(UID).as_deref(), Some("sample"));
    done(s);
}

#[test]
fn newest_meeting_in_reads_only_that_account() {
    let mut s = with_other("finding-newest");
    keep(&mut s, "sample", meeting("Mine", None));
    keep(&mut s, "other", meeting("Theirs", None));
    assert_eq!(s.newest_meeting_in("sample", UID).map(|e| e.summary).as_deref(), Some("Mine"));
    assert_eq!(s.newest_meeting_in("other", UID).map(|e| e.summary).as_deref(), Some("Theirs"));
    assert!(s.newest_meeting_in("nobody", UID).is_none());
    assert!(s.newest_meeting_in("sample", "else@soundlab.example").is_none());
    done(s);
}

#[test]
fn occurrence_event_in_builds_one_from_the_series() {
    let mut s = sample_session("finding-occurrence");
    let series = meeting("Mix review", Some("FREQ=WEEKLY;COUNT=8"));
    keep(&mut s, "sample", series.clone());
    let at = series.start + 2 * WEEK;
    let one = s.occurrence_event_in("sample", UID, at).unwrap();
    assert_eq!((one.start, one.end, one.recurrence_id), (at, at + 3600, Some(at)));
    assert!(one.rrule.is_none() && one.rdates.is_empty() && one.exdates.is_empty());
    assert_eq!(one.summary, "Mix review");
    done(s);
}

#[test]
fn occurrence_event_in_prefers_the_exception() {
    let mut s = sample_session("finding-exception");
    let series = meeting("Mix review", Some("FREQ=WEEKLY;COUNT=8"));
    let at = series.start + WEEK;
    let moved = CalEvent { recurrence_id: Some(at), start: at + 7200, end: at + 10_800, rrule: None, summary: "Moved".into(), ..series.clone() };
    keep(&mut s, "sample", series);
    keep(&mut s, "sample", moved);
    let one = s.occurrence_event_in("sample", UID, at).unwrap();
    assert_eq!((one.start, one.summary.as_str()), (at + 7200, "Moved"));
    done(s);
}

#[test]
fn occurrence_event_in_refuses_a_date_off_the_series() {
    let mut s = sample_session("finding-off-series");
    let mut series = meeting("Mix review", Some("FREQ=WEEKLY;COUNT=8"));
    series.exdates = vec![series.start + 3 * WEEK];
    keep(&mut s, "sample", series.clone());
    assert!(s.occurrence_event_in("sample", UID, series.start + 3 * WEEK).is_none(), "taken out");
    assert!(s.occurrence_event_in("sample", UID, series.start + 3600).is_none(), "between two");
    assert!(s.occurrence_event_in("sample", UID, series.start + 8 * WEEK).is_none(), "after the last");
    assert!(s.occurrence_event_in("sample", UID, series.start - WEEK).is_none(), "before the first");
    assert!(s.occurrence_event_in("other", UID, series.start).is_none(), "not that account's");
    assert!(s.occurrence_event_in("sample", UID, series.start).is_some());
    done(s);
}
