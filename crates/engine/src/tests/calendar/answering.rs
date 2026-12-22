// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: on Exchange (on premises, and Microsoft 365 through Graph), a Show As or a Private chosen around an answer to an invitation,
//! before the next sync. The server gives the answer (AcceptItem…), and only the answer went: the
//! choice was let go with it, and the next read brought the meeting back as the server keeps it.

use quatrelle_model::ical::{Attendee, CalEvent, ShowAs};
use quatrelle_model::pim::{CalendarInfo, DavSync, StoredEvent};

use super::*;

const MINE: &str = "ews:calendar";

/// An Exchange account (`graph`: a Microsoft 365 one, through Graph) whose calendar holds Ana's
/// meeting, unanswered, as the server keeps it.
fn invited(graph: bool) -> (Session, String, StoredEvent) {
    // A folder of its own each time: the tests run side by side, and one sharing another's found
    // its account already there (on Windows, a folder whose files are open isn't removed).
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut s = Session::open(Some(temp(&format!("answering-then-choosing-{n}"))), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    if graph && let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.ews = None;
        a.config.graph = Some(quatrelle_model::GRAPH_URL.into());
    }
    let person = |email: &str, partstat: &str| Attendee {
        email: email.into(),
        name: email.into(),
        partstat: partstat.into(),
        rsvp: true,
        ..Default::default()
    };
    let server = StoredEvent {
        calendar: MINE.into(),
        href: "E1".into(),
        etag: "ck".into(),
        event: CalEvent {
            uid: "mtg-1".into(),
            summary: "Planning".into(),
            start: NOW + 86_400,
            end: NOW + 90_000,
            organizer: Some(person("ana@contoso.example", "ACCEPTED")),
            attendees: vec![person("zoe@contoso.example", "NEEDS-ACTION")],
            my_answer: "NEEDS-ACTION".into(),
            show_as: ShowAs::Tentative,
            ..Default::default()
        },
        ..Default::default()
    };
    s.apply_dav(
        &id,
        &DavSync {
            calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
            synced_calendars: vec![MINE.into()],
            events: vec![server.clone()],
            ..Default::default()
        },
    );
    s.take_jobs();
    (s, id, server)
}

/// Answered, then made private and free (or the other way round): once the server has given the
/// answer, the choice is still to go, and goes; the server's copy read meanwhile doesn't take its
/// place.
#[test]
fn a_choice_made_around_an_answer_goes_after_it() {
    for (answer_first, graph) in [(true, false), (false, false), (true, true), (false, true)] {
        let (mut s, id, server) = invited(graph);
        let choose = |s: &mut Session| s.run("event.update", &json!({"uid": "mtg-1", "private": true, "showAs": "free", "send": false})).unwrap();
        if answer_first {
            s.run("event.respond", &json!({"uid": "mtg-1", "answer": "accepted"})).unwrap();
            choose(&mut s);
        } else {
            choose(&mut s);
            s.run("event.respond", &json!({"uid": "mtg-1", "answer": "accepted"})).unwrap();
        }
        s.take_jobs();
        // The sync gives the answer; the server's copy is read: accepted, Busy, public.
        let accepted = StoredEvent {
            event: CalEvent { my_answer: "ACCEPTED".into(), show_as: ShowAs::Busy, ..server.event.clone() },
            etag: "ck2".into(),
            ..server.clone()
        };
        let sync = DavSync {
            calendars: Some(vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), ..Default::default() }]),
            synced_calendars: vec![MINE.into()],
            events: vec![accepted.clone()],
            responded: vec![("mtg-1".into(), "ACCEPTED".into())],
            ..Default::default()
        };
        s.apply_dav(&id, &sync);
        let e = s.pim[&id].events.iter().find(|e| e.event.uid == "mtg-1").cloned().unwrap();
        assert!(e.respond.is_none(), "the answer given");
        assert!(e.event.private && e.event.show_as == ShowAs::Free, "the choice kept (answer first: {answer_first}, graph: {graph}): {e:?}");
        assert!(e.dirty, "and still to go (answer first: {answer_first}, graph: {graph})");
        assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "sent at once");
        // The next sync reads the server's copy again before this one goes: it stays as chosen.
        s.apply_dav(&id, &DavSync { responded: Vec::new(), ..sync });
        let e = s.pim[&id].events.iter().find(|e| e.event.uid == "mtg-1").cloned().unwrap();
        assert!(e.event.private && e.event.show_as == ShowAs::Free && e.dirty, "{e:?}");
        done(s);
    }
}

/// An invitation to one occurrence of a series, answered on Exchange: the occurrence waits, shown
/// with the answer, to be answered on its own item, and the series' own answer stays as it is.
/// Once the server has given it, the occurrence kept for the answer alone goes (the server's copy
/// is read back), a declined one included.
#[test]
fn an_occurrence_answered_waits_for_its_own_item() {
    for graph in [false, true] {
        occurrence_answered(graph);
    }
}

fn occurrence_answered(graph: bool) {
    let (mut s, id, server) = invited(graph);
    let at = NOW + 7 * 86_400;
    let series = StoredEvent { event: CalEvent { rrule: Some("FREQ=WEEKLY;COUNT=4".into()), ..server.event.clone() }, ..server.clone() };
    s.pim_mut(&id).events = vec![series];
    let occurrence = CalEvent { recurrence_id: Some(at), start: at, end: at + 3600, ..server.event.clone() };
    let out = s.answer_occurrences_by_server(&id, "mtg-1", std::slice::from_ref(&occurrence), "DECLINED", &Default::default()).unwrap();
    assert_eq!(out["byServer"], true);
    let events = &s.pim[&id].events;
    let series = events.iter().find(|e| e.event.recurrence_id.is_none()).unwrap();
    assert!(series.respond.is_none() && !series.dirty, "the series isn't answered: {series:?}");
    let waiting = events.iter().find(|e| e.event.recurrence_id == Some(at)).expect("the occurrence, shown with its answer");
    assert_eq!((waiting.respond.as_deref(), waiting.event.my_answer.as_str(), waiting.dirty), (Some("DECLINED"), "DECLINED", true));
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })), "answered at once");
    // The server gave the answer: the occurrence kept for it goes.
    let sync = DavSync { responded_at: vec![("mtg-1".into(), at, "DECLINED".into())], ..Default::default() };
    s.apply_dav(&id, &sync);
    assert!(!s.pim[&id].events.iter().any(|e| e.event.recurrence_id == Some(at)), "{:?}", s.pim[&id].events);
    done(s);
}

/// An invitation to one occurrence of a series the user isn't in: Exchange places that occurrence
/// in their calendar as an appointment of its own (`Single`, kept here as `UID#start`), with no
/// series. The answer goes on that appointment, not on a copy waiting for a series that will
/// never come (no answer was ever sent); once given, it settles that appointment alone, the
/// series' other occurrences the user was invited to apart left as they are.
#[test]
fn an_occurrence_kept_alone_takes_its_answer() {
    let (mut s, id, server) = invited(false);
    let at = NOW + 7 * 86_400;
    let alone = |at: i64, href: &str| StoredEvent {
        href: href.into(),
        event: CalEvent { uid: format!("mtg-1#{at}"), start: at, end: at + 3600, ..server.event.clone() },
        ..server.clone()
    };
    let later = at + 7 * 86_400;
    s.pim_mut(&id).events = vec![alone(at, "E1"), alone(later, "E2")];
    let occurrence = CalEvent { recurrence_id: Some(at), start: at, end: at + 3600, ..server.event.clone() };
    s.answer_occurrences_by_server(&id, "mtg-1", std::slice::from_ref(&occurrence), "DECLINED", &Default::default()).unwrap();
    let events = &s.pim[&id].events;
    assert!(events.iter().all(|e| !e.href.is_empty()), "no copy waiting for a series: {events:?}");
    let e1 = events.iter().find(|e| e.href == "E1").unwrap();
    assert_eq!((e1.respond.as_deref(), e1.event.my_answer.as_str(), e1.dirty), (Some("DECLINED"), "DECLINED", true));
    let e2 = events.iter().find(|e| e.href == "E2").unwrap();
    assert!(e2.respond.is_none() && !e2.dirty, "the other occurrence isn't answered: {e2:?}");
    // The server took it out of the calendar: that one goes, the other stays unanswered.
    let sync = DavSync { responded: vec![(format!("mtg-1#{at}"), "DECLINED".into())], ..Default::default() };
    s.apply_dav(&id, &sync);
    let events = &s.pim[&id].events;
    assert_eq!(events.iter().map(|e| e.href.as_str()).collect::<Vec<_>>(), ["E2"], "{events:?}");
    assert_eq!(events[0].event.my_answer, "NEEDS-ACTION");
    done(s);
}
