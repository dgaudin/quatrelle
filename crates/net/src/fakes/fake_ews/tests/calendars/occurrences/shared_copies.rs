// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting in the user's calendar and in a colleague's opened here, under one UID: an
//! occurrence changed in the user's calendar goes to the user's series, never asked of the
//! colleague's (which the server refuses, `ErrorAccessDenied`, at every sync). A change the server
//! refuses for want of rights is said once and given up: the server's copy is read again in its
//! place.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{DavSync, Pim, StoredEvent, shared_calendar_id};

use super::*;

const ANA: &str = "ana@contoso.example";

/// The stand-up in the user's calendar (`E1`) and in Ana's (`S1`, which the user may only read).
fn both_calendars() -> (Server, crate::ews::Client, DavSync, Pim) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.pim.push(("E1".into(), cal, standup()));
    d.pim.push(("S1".into(), format!("mailbox:{ANA}"), standup()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let pim = Pim { shared: vec![ANA.into()], ..Default::default() };
    let first = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(first.events.iter().any(|e| e.calendar == shared_calendar_id(ANA) && e.event.uid == "standup-2"), "Ana's copy read");
    let pim = Pim { events: first.events.clone(), calendars: first.calendars.clone().unwrap_or_default(), ..pim };
    (server, c, first, pim)
}

/// The third Monday moved an hour later in the user's calendar: the occurrence of the user's
/// series changes on the server, Ana's isn't asked for.
#[test]
fn an_occurrence_changed_here_goes_to_ones_own_series() {
    let (server, c, _, mut pim) = both_calendars();
    let third = quatrelle_jmap::utc_date("2026-10-19T09:00:00Z").unwrap();
    let series = pim.events.iter().find(|e| e.calendar == crate::ews_pim::CALENDAR && e.event.uid == "standup-2").cloned().unwrap();
    pim.events.push(StoredEvent {
        calendar: crate::ews_pim::CALENDAR.into(),
        event: CalEvent { recurrence_id: Some(third), rrule: None, start: third + 3600, end: third + 4500, ..series.event },
        dirty: true,
        ..Default::default()
    });
    let second = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let d = server.data.lock().unwrap();
    let start = |id: &str| d.pim.iter().find(|(i, _, _)| i == id).and_then(|(_, _, e)| e.text_of("Start").map(str::to_string));
    assert_eq!(start("E1:occ3").as_deref(), Some("2026-10-19T10:00:00Z"), "the user's occurrence moved");
    assert_eq!(start("S1:occ3"), None, "Ana's never asked for");
    assert!(second.pushed_events.iter().any(|e| e.calendar == crate::ews_pim::CALENDAR && e.event.recurrence_id == Some(third)));
}

/// A change to Ana's appointment (the server refuses it, the user may only read her calendar):
/// said once, given up, and her appointment read again as the server has it.
#[test]
fn a_change_refused_for_want_of_rights_is_given_up_and_read_again() {
    let (_server, c, first, mut pim) = both_calendars();
    let ana = shared_calendar_id(ANA);
    for e in pim.events.iter_mut().filter(|e| e.calendar == ana && e.event.uid == "standup-2") {
        e.event.location = "Room 9".into();
        e.dirty = true;
    }
    // Ana's calendar read by its changes, as the next sync reads it: nothing changed there.
    assert!(first.calendars.iter().flatten().any(|k| k.id == ana && !k.ctag.is_empty()), "read by its changes");
    let second = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    let refused = quatrelle_model::pim::RefusedChange { uid: "standup-2".into(), recurrence_id: None, calendar: ana.clone() };
    assert_eq!(second.refused_changes, [refused], "given up, Ana's copy alone");
    assert_eq!(second.errors.len(), 1, "said once: {:?}", second.errors);
    assert!(second.errors[0].contains("ErrorAccessDenied") && second.errors[0].contains("the server's copy is kept"), "{:?}", second.errors);
    let hers = second.events.iter().find(|e| e.calendar == ana && e.event.uid == "standup-2");
    assert_eq!(hers.map(|e| e.event.location.as_str()), Some(""), "her appointment read again as the server has it");
}
