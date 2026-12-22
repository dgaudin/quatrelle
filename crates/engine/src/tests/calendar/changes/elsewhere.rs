// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a change made here to an appointment on a server keeps how the server had it, so
//! that only what was changed is written there; and a meeting stored without the change to its
//! guests (the server's copy unreadable then) still has it to send, its guests told then.

use super::*;

/// The account, with one meeting of the user's on the server.
fn one_meeting(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@example.com", "password": "pw", "ews": "https://mail.example.com/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let who = |email: &str| quatrelle_model::ical::Attendee { email: email.into(), ..Default::default() };
    let event = CalEvent {
        uid: "mix@example.com".into(),
        summary: "Mix".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(who("zoe@example.com")),
        attendees: vec![who("ana@example.com")],
        ..Default::default()
    };
    let p = s.pim_mut(&id);
    p.calendars = vec![CalendarInfo { id: MINE.into(), name: "Calendar".into(), main: true, ..Default::default() }];
    p.events = vec![StoredEvent { calendar: MINE.into(), href: "M1".into(), etag: "1".into(), event, ..Default::default() }];
    (s, id)
}

fn change(s: &mut Session, p: Value) {
    let mut p = p;
    p["uid"] = json!("mix@example.com");
    s.run("event.update", &p).unwrap();
}

fn meeting<'a>(s: &'a Session, id: &str) -> &'a StoredEvent {
    &s.pim[id].events[0]
}

/// What the sync that stored `x` says.
fn stored(x: &StoredEvent, etag: &str) -> DavSync {
    let x = StoredEvent { etag: etag.into(), dirty: false, notify: false, was: None, ..x.clone() };
    DavSync { pushed_events: vec![x], checked: NOW, ..Default::default() }
}

#[test]
fn a_change_keeps_how_the_server_had_it_until_its_sent() {
    let (mut s, id) = one_meeting("was-kept");
    let before = meeting(&s, &id).event.clone();
    assert!(meeting(&s, &id).was.is_none());
    change(&mut s, json!({"location": "Room 2", "send": false}));
    let first = meeting(&s, &id).clone();
    assert_eq!(first.was.as_deref(), Some(&before));
    // Changed again, that change on its way: what the server has is still what it had.
    change(&mut s, json!({"summary": "Final mix", "send": false}));
    assert_eq!(meeting(&s, &id).was.as_deref(), Some(&before));
    s.apply_dav(&id, &stored(&first, "2"));
    let e = meeting(&s, &id);
    assert!(e.dirty, "the second change is still to go");
    assert_eq!(e.was.as_deref(), Some(&first.event), "the first is there now");
    let last = e.clone();
    s.apply_dav(&id, &stored(&last, "3"));
    assert!(!meeting(&s, &id).dirty && meeting(&s, &id).was.is_none());
    // Kept in the file, as a change waiting offline is.
    change(&mut s, json!({"location": "Room 3", "send": false}));
    let e = meeting(&s, &id);
    let back: StoredEvent = serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap();
    assert!(back.was.is_some() && back == *e);
    done(s);
}

/// An occurrence taken out, a reminder turned off: changes too, each from how the server had it.
/// An answer waiting isn't one, and a change beside it is weighed against the meeting answered.
#[test]
fn every_change_keeps_how_the_server_had_it() {
    let (mut s, id) = one_meeting("was-every");
    s.pim_mut(&id).events[0].event.rrule = Some("FREQ=DAILY;COUNT=5".into());
    let before = meeting(&s, &id).event.clone();
    s.run("event.delete", &json!({"uid": "mix@example.com", "occurrence": before.start + 86_400, "notify": false})).unwrap();
    assert_eq!(meeting(&s, &id).was.as_deref(), Some(&before));
    done(s);

    let (mut s, id) = one_meeting("was-answered");
    s.pim_mut(&id).events[0].event.organizer.as_mut().unwrap().email = "ana@example.com".into();
    s.pim_mut(&id).events[0].event.my_answer = "NEEDS-ACTION".into();
    s.run("event.respond", &json!({"uid": "mix@example.com", "answer": "tentative"})).unwrap();
    assert!(meeting(&s, &id).was.is_none(), "the server gives the answer itself");
    let answered = meeting(&s, &id).event.clone();
    change(&mut s, json!({"private": true}));
    assert_eq!(meeting(&s, &id).was.as_deref(), Some(&answered));
    done(s);
}

/// Stored without its guests: they're still to send, from what the server has now, told then.
#[test]
fn guests_the_server_couldnt_be_given_are_sent_next_time() {
    let (mut s, id) = one_meeting("guests-waiting");
    change(&mut s, json!({"summary": "Final mix", "attendees": "carl@example.com"}));
    let sent = meeting(&s, &id).clone();
    assert!(sent.notify);
    let there = CalEvent { attendees: sent.was.as_ref().unwrap().attendees.clone(), ..sent.event.clone() };
    let mut sync = stored(&sent, "2");
    sync.pushed_events[0].was = Some(Box::new(there.clone()));
    sync.guests_waiting = vec!["M1".into()];
    let waits = quatrelle_model::pim::GuestsWait { passes: 3, owed: true };
    sync.pushed_events[0].guests_wait = waits;
    sync.errors = vec!["Final mix: its guests weren't changed".into()];
    s.apply_dav(&id, &sync);
    let e = meeting(&s, &id);
    assert!(e.dirty && e.notify, "still to go, and to be told");
    assert_eq!((e.etag.as_str(), e.was.as_deref()), ("2", Some(&there)));
    assert_eq!(e.event.attendees.len(), 1);
    assert!(s.notices.iter().any(|n| n.text.contains("its guests weren't changed")), "said");
    assert_eq!(e.guests_wait, waits, "how long it's waited");
    // Changed again: what's stored is still to be told, and a wait is said anew.
    change(&mut s, json!({"summary": "Last mix"}));
    let last = meeting(&s, &id).clone();
    assert_eq!((last.guests_wait.passes, last.guests_wait.owed), (0, true));
    s.apply_dav(&id, &stored(&last, "3"));
    assert!(meeting(&s, &id).guests_wait.is_none());
    assert!(!meeting(&s, &id).dirty && !meeting(&s, &id).notify);
    done(s);
}
