// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an invitation a calendar service sends for its organizer, from an address of its
//! own (Google Calendar's, say), to an Exchange mailbox. Exchange put the meeting in the calendar
//! itself, as it delivered the invitation, saying no version of it: the invitation then "wasn't
//! sent by the meeting's organizer", and couldn't be answered. The invitation to that very meeting
//! (its organizer, its times, its version or none said) is answered on that copy. Only the copy
//! Exchange put there opens that door: elsewhere the organizer is checked as before (adapted from
//! upstream ece3e00a).

use super::*;

const SERVICE: (&str, &str) = ("Calendar service", "calendar-notification@example.com");

/// Ana's meeting as the service sends it, at its second version: a series, or a lone one.
fn colour_test(series: bool) -> CalEvent {
    CalEvent {
        uid: "g7@example.com".into(),
        summary: "Colour test".into(),
        sequence: 2,
        dtstamp: NOW - 60,
        rrule: series.then(|| "FREQ=WEEKLY;COUNT=4".into()),
        ..grade_review()
    }
}

/// The copy of `event` the server put in the main calendar as it delivered the invitation: its
/// subject the mail's, no version said; a lone one kept by its start on EWS.
fn put_there(event: &CalEvent, graph: bool) -> StoredEvent {
    let uid = if graph || event.rrule.is_some() { event.uid.clone() } else { format!("{}#{}", event.uid, event.start) };
    let copy = CalEvent { uid, summary: format!("Invitation: {}", event.summary), sequence: 0, dtstamp: 0, ..event.clone() };
    StoredEvent { calendar: "calendar".into(), href: "S2".into(), etag: "ck".into(), event: copy, ..Default::default() }
}

/// The invitation from the service comes in and is opened, the server's copy read first.
fn invited(name: &str, graph: bool, event: &CalEvent, copy: &StoredEvent) -> Session {
    let mut s = on_exchange(name, graph);
    s.apply_dav("sample", &read(copy));
    s.take_jobs();
    deliver(&mut s, 1, SERVICE, "REQUEST", std::slice::from_ref(event), NOW);
    s.take_jobs();
    s
}

#[test]
fn a_calendar_services_invitation_is_answered_on_exchange() {
    for series in [false, true] {
        for graph in [false, true] {
            let what = format!("series: {series}, graph: {graph}");
            let event = colour_test(series);
            let copy = put_there(&event, graph);
            let mut s = invited(&format!("service-{series}-{graph}"), graph, &event, &copy);
            assert_eq!(s.invite().and_then(|i| i.problem), None, "{what}");
            assert_eq!(s.invite().and_then(|i| i.sent_by).as_deref(), Some(SERVICE.1), "{what}: who sent it, said");
            s.run("invite.respond", &json!({"answer": "accepted"})).unwrap_or_else(|e| panic!("{what}: {e}"));
            let shown = copies(&s, &event.uid);
            let [one] = &shown[..] else { panic!("{what}: {shown:?}") };
            assert_eq!(
                (one.href.as_str(), one.respond.as_deref(), one.dirty),
                ("S2", Some("ACCEPTED"), true),
                "{what}: answered on the server's copy"
            );
            assert!(!mailed(&s.take_jobs()), "{what}: the server tells the organizer");
            done(s);
        }
    }
}

/// The door opens to that very meeting alone: the server's copy at another time (the organizer
/// moved it since), or of another version, is no reason to take a stranger's word; nor is a copy
/// in a calendar server that isn't Exchange, which doesn't place invitations itself. (Graph's
/// copies, kept by the invitation's UID; EWS's lone ones: [`a_strangers_move_of_a_lone_meeting_is_said`].)
#[test]
fn only_the_copy_exchange_put_there_opens_the_door() {
    let event = colour_test(false);
    let moved = StoredEvent {
        event: CalEvent { start: event.start + 3600, end: event.end + 3600, ..put_there(&event, true).event },
        ..put_there(&event, true)
    };
    let mut s = invited("service-moved", true, &event, &moved);
    assert_eq!(s.invite().and_then(|i| i.problem), Some(InviteProblem::NotFromOrganizer), "moved since");
    assert!(s.run("invite.respond", &json!({"answer": "accepted"})).is_err());
    done(s);
    let newer = StoredEvent { event: CalEvent { sequence: 3, ..put_there(&event, true).event }, ..put_there(&event, true) };
    let s = invited("service-newer", true, &event, &newer);
    assert_eq!(s.invite().and_then(|i| i.problem), Some(InviteProblem::NotFromOrganizer), "another version");
    done(s);
    // An IMAP account whose calendar server (CalDAV) has the meeting, no version said.
    let mut s = sample_session("service-caldav");
    let p = s.pim_mut("sample");
    p.calendars = vec![main_calendar()];
    p.events = vec![put_there(&event, true)];
    deliver(&mut s, 1, SERVICE, "REQUEST", std::slice::from_ref(&event), NOW);
    assert_eq!(s.invite().and_then(|i| i.problem), Some(InviteProblem::NotFromOrganizer), "not Exchange");
    done(s);
}

/// Who sent `event`'s invitation, read on EWS where `kept` are the meeting's copies: what's said of
/// it, and whether it can be answered.
fn said_of(name: &str, from: (&str, &str), event: &CalEvent, kept: &[StoredEvent]) -> (Option<InviteProblem>, bool) {
    let mut s = on_exchange(name, false);
    s.pim_mut("sample").events = kept.to_vec();
    s.take_jobs();
    deliver(&mut s, 1, from, "REQUEST", std::slice::from_ref(event), NOW);
    let problem = s.invite().expect("an invitation").problem;
    let answered = s.run("invite.respond", &json!({"answer": "accepted"})).is_ok();
    done(s);
    (problem, answered)
}

/// A lone meeting, which EWS keeps as `UID#start`, is checked as a series is: an update moving it
/// that its organizer didn't send is said and can't be answered, whichever of several appointments
/// under that UID it names or none; so is a stranger's word on the user's own meeting. Its
/// organizer's own update is taken, and one older than the calendar's is out of date.
#[test]
fn a_strangers_move_of_a_lone_meeting_is_said() {
    const STRANGER: (&str, &str) = ("Mallory", "mallory@example.org");
    let refused = (Some(InviteProblem::NotFromOrganizer), false);
    let event = colour_test(false);
    let copy = put_there(&event, false);
    let moved = CalEvent { start: event.start + 7200, end: event.end + 7200, sequence: 3, ..event.clone() };
    assert_eq!(said_of("lone-stranger", STRANGER, &moved, std::slice::from_ref(&copy)), refused);
    assert_eq!(said_of("lone-organizer", ANA, &moved, std::slice::from_ref(&copy)), (None, true), "Ana moves her own");
    // Several appointments under one UID, none starting then.
    let mut second = copy.clone();
    second.href = "S3".into();
    (second.event.start, second.event.end) = (event.start + 86_400, event.end + 86_400);
    second.event.uid = format!("{}#{}", event.uid, second.event.start);
    let both = [copy.clone(), second];
    assert_eq!(said_of("lone-several", STRANGER, &moved, &both), refused);
    assert_eq!(said_of("lone-several-organizer", ANA, &moved, &both), (None, true));
    // The user's own meeting.
    let mut own = copy.clone();
    own.event.organizer = Some(me(""));
    assert_eq!(said_of("lone-own", ANA, &moved, std::slice::from_ref(&own)), refused);
    // A version the calendar is past.
    let mut newer = copy.clone();
    newer.event.sequence = 5;
    assert_eq!(said_of("lone-stale", ANA, &moved, std::slice::from_ref(&newer)), (Some(InviteProblem::OutOfDate), false));
}

/// What Exchange put there for one occurrence the user alone was invited to is an appointment of
/// its own: the service's invitation to that occurrence is answered. So is a colleague's meeting
/// whose organizer the server names by no address (Exchange's own naming), at the times it has;
/// at others, no one can say who moves it.
#[test]
fn a_lone_meeting_as_exchange_put_it_there_is_answered() {
    let event = colour_test(false);
    let copy = put_there(&event, false);
    let one = CalEvent { recurrence_id: Some(event.start), ..event.clone() };
    assert_eq!(said_of("lone-occurrence", SERVICE, &one, std::slice::from_ref(&copy)), (None, true));
    let mut unnamed = copy;
    unnamed.event.organizer = None;
    assert_eq!(said_of("lone-unnamed", ANA, &event, std::slice::from_ref(&unnamed)), (None, true));
    let moved = CalEvent { start: event.start + 7200, end: event.end + 7200, ..event };
    assert_eq!(said_of("lone-unnamed-moved", ANA, &moved, std::slice::from_ref(&unnamed)), (Some(InviteProblem::NotFromOrganizer), false));
}
