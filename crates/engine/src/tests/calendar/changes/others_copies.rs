// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a colleague's calendar Microsoft 365 lists among the account's own, under an
//! ordinary id (`not_own`), which the user may change. A meeting there is the colleague's to
//! answer, and one the user organizes is a guest's copy there: changed or deleted as such, the
//! meeting's guests told nothing, the user's own copy left alone. What came of an answer settles
//! on the copy answered alone.

use quatrelle_model::ical::{Attendee, CalEvent};
use quatrelle_model::pim::{CalendarInfo, DavSync, StoredEvent};

use super::super::deleting::{Server, asked, session};
use super::*;

const MAIN: &str = "AAMkMain=";
const ANAS: &str = "AAMkAna=";
const ANA: &str = "ana@contoso.example";
const ZOE: &str = "zoe@contoso.example";
const BOB: &str = "bob@contoso.example";
const UID: &str = "040000008200E00074C5B7101A82E008";
const START: i64 = NOW + 7200;

fn guest(email: &str, partstat: &str) -> Attendee {
    Attendee { email: email.into(), partstat: partstat.into(), ..Default::default() }
}

/// The meeting `organizer` invited Zoe (the user), Ana and Bob to, as `calendar` keeps it.
fn copy(calendar: &str, organizer: &str) -> StoredEvent {
    let mine = if organizer == ZOE && calendar == MAIN { "" } else { "NEEDS-ACTION" };
    StoredEvent {
        calendar: calendar.into(),
        href: format!("{calendar}item"),
        etag: "ck".into(),
        event: CalEvent {
            uid: UID.into(),
            summary: "Board".into(),
            start: START,
            end: START + 3600,
            sequence: 2,
            organizer: Some(guest(organizer, "ACCEPTED")),
            attendees: [ZOE, ANA, BOB].into_iter().filter(|g| *g != organizer).map(|g| guest(g, "NEEDS-ACTION")).collect(),
            my_answer: mine.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Zoe's Microsoft 365 account with Ana's calendar listed among its own, `events` in them.
fn with_anas(name: &str, events: Vec<StoredEvent>) -> (Session, String) {
    let (mut s, id) = session(name, Server::Graph);
    let p = s.pim_mut(&id);
    p.calendars.push(CalendarInfo { id: ANAS.into(), name: "Ana".into(), not_own: true, ..Default::default() });
    p.events = events;
    (s, id)
}

fn kept<'a>(s: &'a Session, id: &str, calendar: &str) -> Option<&'a StoredEvent> {
    s.pim[id].events.iter().find(|e| e.calendar == calendar && e.event.uid == UID && e.event.recurrence_id.is_none())
}

fn shown(s: &Session, calendar: &str) -> crate::AgendaItem {
    s.agenda(NOW, NOW + 86_400).into_iter().find(|i| i.calendar == calendar).expect("shown")
}

/// Bob's meeting in Ana's calendar awaits her answer, not the user's: none is asked for there,
/// and none is given in her place, her calendar named or hers the only copy.
#[test]
fn a_meeting_in_a_colleagues_listed_calendar_isnt_the_users_to_answer() {
    let (mut s, id) = with_anas("others-answer", vec![copy(MAIN, BOB), copy(ANAS, BOB)]);
    let (mine, hers) = (shown(&s, MAIN), shown(&s, ANAS));
    assert_eq!((mine.needs_reply, mine.answer.as_deref()), (true, Some("NEEDS-ACTION")), "the user's own copy");
    assert_eq!((hers.needs_reply, hers.answer.as_deref()), (false, None), "Ana's");
    let listed = s.run("calendar.events", &json!({"from": NOW.to_string(), "to": (NOW + 86_400).to_string()})).unwrap();
    let hers = listed.as_array().unwrap().iter().find(|e| e["calendar"] == ANAS).cloned().unwrap_or_default();
    assert_eq!(hers["needsReply"], json!(false), "{hers}");
    let before = s.pim[&id].events.clone();
    let r = s.run("event.respond", &json!({"uid": UID, "calendar": ANAS, "answer": "accepted"}));
    assert!(r.as_ref().is_err_and(|e| e.to_string().contains("Ana")), "{r:?}");
    assert_eq!(s.pim[&id].events, before, "nothing changed");
    done(s);
    // Hers the only copy.
    let (mut s, id) = with_anas("others-answer-only", vec![copy(ANAS, BOB)]);
    let r = s.run("event.respond", &json!({"uid": UID, "answer": "declined"}));
    assert!(r.is_err(), "{r:?}");
    assert_eq!(kept(&s, &id, ANAS), Some(&copy(ANAS, BOB)), "nothing changed");
    assert_eq!(asked(&mut s, &id).0, 0, "nothing to send");
    done(s);
}

/// The user's meeting acted on from Ana's calendar is her copy of it: not the organizer's to
/// move, changed or deleted alone, no guest told, its version left as the organizer set it. Its
/// guests are changed on the user's own copy, and there alone. The Webex meeting it holds stays.
#[test]
fn ones_own_meeting_in_a_guests_calendar_is_the_guests_copy() {
    let webex = |mut e: StoredEvent| {
        e.event.webex_id = Some("w1".into());
        e
    };
    let (mut s, id) = with_anas("others-organized", vec![webex(copy(MAIN, ZOE)), webex(copy(ANAS, ZOE))]);
    let (mine, hers) = (shown(&s, MAIN), shown(&s, ANAS));
    assert_eq!((mine.organized, mine.movable), (true, true), "the user's own copy");
    assert_eq!((hers.organized, hers.movable), (false, false), "Ana's");
    let own = kept(&s, &id, MAIN).cloned();
    let is_hers_alone = |s: &Session, what: &str| {
        let e = kept(s, &id, ANAS).cloned().unwrap_or_else(|| panic!("{what}: her copy"));
        assert_eq!((e.dirty, e.notify, e.event.sequence), (true, false, 2), "{what}: hers alone, no one told");
        assert!(e.event.attendees.iter().all(|a| a.partstat == "NEEDS-ACTION"), "{what}: no one asked again");
        assert_eq!(kept(s, &id, MAIN).cloned(), own, "{what}: the user's own as it was");
    };
    s.run("event.update", &json!({"uid": UID, "calendar": ANAS, "location": "Room 4"})).unwrap();
    is_hers_alone(&s, "changed");
    let r = s.run("event.move", &json!({"uid": UID, "calendar": ANAS, "start": START + 1800})).unwrap();
    assert_eq!(r["told"], "none", "{r}");
    is_hers_alone(&s, "moved");
    let before = s.pim[&id].events.clone();
    let r = s.run("event.update", &json!({"uid": UID, "calendar": ANAS, "attendees": "carl@contoso.example"}));
    assert!(r.is_err(), "its guests aren't changed on a guest's copy: {r:?}");
    assert_eq!(s.pim[&id].events, before);
    asked(&mut s, &id);
    s.run("event.delete", &json!({"uid": UID, "calendar": ANAS})).unwrap();
    let gone: Vec<(String, bool)> = s.pim[&id].deleted.iter().map(|t| (t.href.clone(), t.notify)).collect();
    assert_eq!(gone, [(format!("{ANAS}item"), false)], "hers alone, the meeting not called off");
    assert_eq!(kept(&s, &id, MAIN).cloned(), own, "the user's own stays");
    let jobs = s.take_jobs();
    assert!(!jobs.iter().any(|j| matches!(j, Job::Send { .. } | Job::WebexDelete { .. } | Job::WebexUpdate { .. })), "{jobs:?}");
    // On the user's own copy, the guests are told, as ever.
    s.run("event.move", &json!({"uid": UID, "start": START + 3600})).unwrap();
    assert_eq!(kept(&s, &id, MAIN).map(|e| (e.notify, e.event.sequence)), Some((true, 3)));
    done(s);
}

/// A meeting made here in Ana's calendar isn't a guest's copy: its guests are invited.
#[test]
fn a_meeting_made_in_a_colleagues_calendar_invites_its_guests() {
    let (mut s, id) = with_anas("others-made", Vec::new());
    s.run("event.create", &json!({"summary": "Budget", "calendar": ANAS, "start": "2026-10-21T15:00", "attendees": BOB, "account": id})).unwrap();
    let e = s.pim[&id].events.iter().find(|e| e.event.summary == "Budget").expect("made");
    assert_eq!((e.calendar.as_str(), e.notify), (ANAS, true));
    done(s);
}

/// The answer the server took settles on the copy answered: a declined meeting leaves the user's
/// calendar, not Ana's; an accepted one leaves what was changed on hers waiting to go.
#[test]
fn an_answer_settles_on_the_copy_answered_alone() {
    for (answer, stat) in [("declined", "DECLINED"), ("accepted", "ACCEPTED")] {
        let (mut s, id) = with_anas(&format!("others-settle-{answer}"), vec![copy(MAIN, BOB), copy(ANAS, BOB)]);
        s.run("event.respond", &json!({"uid": UID, "calendar": MAIN, "answer": answer})).unwrap();
        // Changed on hers while the answer goes.
        s.run("event.update", &json!({"uid": UID, "calendar": ANAS, "private": true})).unwrap();
        let hers = kept(&s, &id, ANAS).cloned().unwrap();
        s.apply_dav(&id, &DavSync { responded: vec![(UID.into(), stat.into())], partial: true, ..Default::default() });
        assert_eq!(kept(&s, &id, ANAS), Some(&hers), "{answer}: hers as it was, her change still to go");
        let mine = kept(&s, &id, MAIN).map(|e| (e.respond.clone(), e.dirty, e.event.my_answer.clone()));
        assert_eq!(mine, (stat != "DECLINED").then(|| (None, false, stat.to_string())), "{answer}: the user's settled");
        done(s);
    }
}

/// The same for one the server refused for good: what was changed on Ana's copy still goes.
#[test]
fn an_answer_refused_is_let_go_on_the_copy_answered_alone() {
    let (mut s, id) = with_anas("others-refused", vec![copy(MAIN, BOB), copy(ANAS, BOB)]);
    s.run("event.respond", &json!({"uid": UID, "calendar": MAIN, "answer": "accepted"})).unwrap();
    s.run("event.update", &json!({"uid": UID, "calendar": ANAS, "private": true})).unwrap();
    let hers = kept(&s, &id, ANAS).cloned().unwrap();
    for _ in 0..2 {
        s.apply_dav(&id, &DavSync { refused_answers: vec![(UID.into(), "no".into())], partial: true, ..Default::default() });
    }
    assert_eq!(kept(&s, &id, MAIN).map(|e| e.respond.clone()), Some(None), "let go");
    assert_eq!(kept(&s, &id, ANAS), Some(&hers), "hers as it was");
    done(s);
}
