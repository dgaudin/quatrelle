// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: who counts as a guest to tell. An Exchange appointment the user made, with no
//! one invited, can come back from the server with the user as its one attendee (Exchange lists
//! the organizer): marked as a meeting to announce, each edit asked the server to send an update
//! to no one, which it refused, and the change stayed unsent, tried again at every sync (03/11).

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::{CalendarInfo, StoredEvent};

use super::*;

mod mail_words;
mod many;
mod own_accounts;

const ME: &str = "zoe@contoso.example";

fn person(email: &str, partstat: &str) -> Attendee {
    Attendee { email: email.into(), name: "Zoe".into(), partstat: partstat.into(), ..Default::default() }
}

/// An Exchange account and, in its calendar as last read, an appointment the user organizes
/// with these attendees.
fn exchange_with(name: &str, attendees: Vec<Attendee>) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id =
        s.run("account.add", &json!({"email": ME, "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"})).unwrap()["account"]
            .as_str()
            .unwrap()
            .to_string();
    s.take_jobs();
    let p = s.pim_mut(&id);
    p.calendars = vec![CalendarInfo { id: "ews:calendar".into(), name: "Calendar".into(), ..Default::default() }];
    p.events.push(StoredEvent {
        calendar: "ews:calendar".into(),
        href: "I1".into(),
        etag: "ck".into(),
        event: CalEvent {
            uid: "test-1".into(),
            summary: "test".into(),
            start: NOW + 3600,
            end: NOW + 7200,
            organizer: Some(person(ME, "")),
            attendees,
            ..Default::default()
        },
        ..Default::default()
    });
    (s, id)
}

fn stored(s: &Session, id: &str) -> StoredEvent {
    s.pim[id].events.iter().find(|e| e.event.uid == "test-1").cloned().unwrap()
}

/// The user alone (as Exchange's `Organizer` answer reads), or someone with no address to
/// write to: nobody to tell. An edit is saved and sent without asking the server to send
/// anything; the calendar doesn't offer to send an update either.
#[test]
fn an_appointment_with_only_the_user_has_no_guests_to_tell() {
    for (name, attendees) in [
        ("ews-only-me", vec![person(ME, "ACCEPTED")]),
        ("ews-only-me-caps", vec![person("Zoe@Contoso.example", "ACCEPTED")]),
        ("ews-no-address", vec![person(ME, "ACCEPTED"), person("Ana Exemple", "NEEDS-ACTION")]),
    ] {
        let (mut s, id) = exchange_with(name, attendees);
        s.run("event.update", &json!({"uid": "test-1", "summary": "x"})).unwrap();
        let e = stored(&s, &id);
        assert!(e.dirty && !e.notify, "{name}: saved, but no one to tell: {e:?}");
        assert_eq!(s.tell_guests(&id, "test-1", None, true, true).unwrap(), "none", "{name}");
        assert!(!stored(&s, &id).notify, "{name}");
        let shown = s.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.uid == "test-1").unwrap();
        assert!(!shown.organized && shown.movable, "{name}: no update to offer");
        assert!(!s.organizes(&e.event), "{name}");
        done(s);
    }
}

/// A real guest: the server is asked to tell them, as before.
#[test]
fn a_meeting_with_a_guest_is_still_announced() {
    let (mut s, id) = exchange_with("ews-real-guest", vec![person(ME, "ACCEPTED"), person("ana@contoso.example", "NEEDS-ACTION")]);
    s.run("event.update", &json!({"uid": "test-1", "summary": "x"})).unwrap();
    let e = stored(&s, &id);
    assert!(e.dirty && e.notify, "{e:?}");
    let shown = s.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.uid == "test-1").unwrap();
    assert!(shown.organized);
    done(s);
}

/// A meeting two of the user's accounts each have a copy of (one organizes it, the other is
/// invited to): what's done to a copy is done to that one, named by its account, and the one
/// meant when none is named is always the first account's, not whichever a map gave first.
#[test]
fn each_accounts_copy_of_a_meeting_is_its_own() {
    let mut s = sample_session("two-copies");
    let desk = s.run("account.add", &json!({"email": "desk@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let made = s
        .run("event.create", &json!({"account": "sample", "summary": "Mix", "start": "2026-10-20T10:00", "end": "2026-10-20T11:00", "attendees": "ana@studio.example"}))
        .unwrap();
    s.take_jobs();
    let uid = made["uid"].as_str().unwrap().to_string();
    let me = s.account("sample").unwrap().config.email.clone();
    // The sample account's copy a guest's: the organizer is the desk account.
    for e in s.pim.get_mut("sample").unwrap().events.iter_mut().filter(|e| e.event.uid == uid) {
        e.event.organizer = Some(Attendee { email: "desk@studio.example".into(), ..Default::default() });
        e.event.attendees.push(Attendee { email: me.clone(), partstat: "ACCEPTED".into(), ..Default::default() });
        e.event.sequence = 2;
    }
    let mut theirs = s.find_event(&uid).unwrap().1.clone();
    theirs.calendar = s.pim.get(&desk).and_then(|p| p.default_calendar()).map(|c| c.id.clone()).unwrap_or_default();
    s.pim_mut(&desk).events.push(theirs);
    for _ in 0..20 {
        assert_eq!(s.find_event(&uid).map(|(a, _)| a), Some("sample"), "the first account's, every time");
    }
    assert_eq!(s.find_event_in(Some(&desk), &uid).map(|(a, _)| a), Some(desk.as_str()));
    assert_eq!(s.find_event_in(Some("nowhere"), &uid).map(|(a, _)| a), Some("sample"), "one it isn't in: the first");
    // The organizer's copy changed (its title: the same version, RFC 5546 §2.1.4), the guest's
    // copy as it was.
    s.run("event.update", &json!({"account": desk, "uid": uid, "summary": "Mix, longer"})).unwrap();
    let copy = |s: &Session, a: &str| s.find_event_in(Some(a), &uid).map(|(_, e)| (e.event.summary.clone(), e.event.sequence)).unwrap();
    assert_eq!(copy(&s, &desk), ("Mix, longer".to_string(), 2));
    assert_eq!(copy(&s, "sample"), ("Mix".to_string(), 2));
    // The guest's copy: its own privacy, its version kept.
    s.run("event.update", &json!({"account": "sample", "uid": uid, "private": true})).unwrap();
    let private = |s: &Session, a: &str| s.find_event_in(Some(a), &uid).map(|(_, e)| e.event.private).unwrap();
    assert!(private(&s, "sample") && !private(&s, &desk));
    assert_eq!(copy(&s, "sample"), ("Mix".to_string(), 2), "its own change, its own copy");
    // Deleted from the guest's account alone; the organizer's copy stays.
    s.run("event.delete", &json!({"account": "sample", "uid": uid, "notify": false})).unwrap();
    assert!(s.find_event_in(Some(&desk), &uid).is_some());
    assert!(s.pim.get("sample").is_some_and(|p| !p.events.iter().any(|e| e.event.uid == uid)));
    done(s);
}

/// A copy named by its account that isn't there (deleted already, a second click, an agent
/// trying again, a calendar not read yet): nothing is found, and another account's copy of the
/// same meeting, the organizer's, is neither changed, nor deleted, nor cancelled for its guests.
/// The named account's copy in a calendar shared with it comes before another account's own.
#[test]
fn a_copy_named_by_its_account_is_never_another_accounts() {
    let mut s = sample_session("copy-named");
    let desk = s.run("account.add", &json!({"email": "desk@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let made = s
        .run(
            "event.create",
            &json!({"account": desk, "summary": "Mix", "start": "2026-10-20T10:00", "end": "2026-10-20T11:00", "attendees": "ana@studio.example"}),
        )
        .unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let me = s.account("sample").unwrap().config.email.clone();
    // The sample account's copy: a guest's, the organizer the desk account.
    let mut guests = s.find_event_in(Some(&desk), &uid).unwrap().1.clone();
    guests.calendar = s.pim.get("sample").and_then(|p| p.default_calendar()).map(|c| c.id.clone()).unwrap_or_default();
    guests.event.attendees.push(Attendee { email: me, partstat: "ACCEPTED".into(), ..Default::default() });
    s.pim_mut("sample").events.push(guests.clone());
    s.take_jobs();
    s.run("event.delete", &json!({"account": "sample", "uid": uid, "notify": false})).unwrap();
    assert!(s.pim.get("sample").is_some_and(|p| !p.events.iter().any(|e| e.event.uid == uid)));
    s.take_jobs();
    let organizers = |s: &Session| s.find_event_in(Some(&desk), &uid).map(|(_, e)| (e.event.summary.clone(), e.event.start));
    let before = organizers(&s);
    for (id, params) in [
        ("event.delete", json!({"account": "sample", "uid": uid})),
        ("event.update", json!({"account": "sample", "uid": uid, "summary": "Mix, cancelled"})),
        ("event.move", json!({"account": "sample", "uid": uid, "start": "2026-10-21T10:00"})),
        ("event.respond", json!({"account": "sample", "uid": uid, "answer": "declined"})),
    ] {
        let r = s.run(id, &params);
        assert!(r.is_err(), "{id} acted on another account's copy: {r:?}");
        assert_eq!(organizers(&s), before, "{id} changed the organizer's copy");
        let jobs = s.take_jobs();
        assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. })), "{id} told the guests: {jobs:?}");
    }
    // The named account's copy in a calendar shared with it, ahead of another account's own.
    let shared = quatrelle_model::pim::others::shared_calendar_id("ana@studio.example");
    s.pim_mut("sample").events.push(StoredEvent { calendar: shared.clone(), ..guests });
    assert_eq!(s.find_event_in(Some("sample"), &uid).map(|(a, e)| (a, e.calendar.clone())), Some(("sample", shared)));
    done(s);
}
