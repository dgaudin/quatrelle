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
/// copies, kept by the invitation's UID; a lone one EWS keeps as `UID#start` isn't looked at.)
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
