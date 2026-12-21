// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the user's meeting moved (its start, end, all day or repetition) asks its guests to
//! answer again, in the copy and in the update sent; a change of place keeps their answers; a
//! guest's own copy asks no one.

use quatrelle_model::pim::LOCAL;

use super::*;

const ZOE_MAIL: &str = "zoe@studio.example";

/// Zoe's row in the meeting `uid` (its occurrence at `at`, else the series): answer and RSVP.
fn zoe_in(s: &Session, uid: &str, at: Option<i64>) -> (String, bool) {
    let e = s.pim["sample"].events.iter().find(|e| e.event.uid == uid && e.event.recurrence_id == at).map(|e| &e.event).unwrap();
    e.attendees.iter().find(|a| a.email == ZOE_MAIL).map(|a| (a.partstat.clone(), a.rsvp)).unwrap()
}

/// Zoe has accepted every copy of the meeting `uid`.
fn zoe_accepts(s: &mut Session, uid: &str) {
    for e in s.pim_mut("sample").events.iter_mut().filter(|e| e.event.uid == uid) {
        for a in e.event.attendees.iter_mut().filter(|a| a.email == ZOE_MAIL) {
            a.partstat = "ACCEPTED".into();
            a.rsvp = false;
        }
    }
}

/// A weekly meeting of the user's with Zoe, who accepted; its UID.
fn weekly(s: &mut Session, repeat: bool) -> String {
    let mut p = json!({"summary": "Weekly", "start": NOW + 86_400, "end": NOW + 90_000, "attendees": format!("Zoe Park <{ZOE_MAIL}>")});
    if repeat {
        p["repeat"] = json!("weekly");
        p["count"] = json!(4);
    }
    let uid = s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    zoe_accepts(s, &uid);
    uid
}

/// The calendar of the newest message in Sent: Zoe's answer in the update, and the organizer's.
fn update_sent(s: &Session) -> Vec<(String, String, bool)> {
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    let m = st.messages.iter().max_by_key(|m| m.key.uid).expect("an update sent");
    let cal = s.message_calendar(&m.key).expect("a calendar in it");
    let e = cal.events.iter().find(|e| e.recurrence_id.is_none()).unwrap();
    e.attendees.iter().map(|a| (a.email.clone(), a.partstat.clone(), a.rsvp)).collect()
}

/// The meeting's parts in the newest message in Sent.
fn parts_sent(s: &Session) -> Vec<CalEvent> {
    let st = s.store.as_ref().unwrap().load_folder("sample", "Sent").unwrap();
    let m = st.messages.iter().max_by_key(|m| m.key.uid).expect("an update sent");
    s.message_calendar(&m.key).expect("a calendar in it").events
}

#[test]
fn guests_answer_again_when_their_meeting_moves() {
    let mut s = sample_session("moving-asks");
    let uid = weekly(&mut s, false);
    assert_eq!(zoe_in(&s, &uid, None).0, "ACCEPTED");
    let own = s.pim["sample"].events.iter().find(|e| e.event.uid == uid).unwrap().event.organizer.clone().unwrap().email;
    s.run("event.update", &json!({"uid": uid, "start": NOW + 86_400 + 1800, "end": NOW + 90_000 + 1800})).unwrap();
    assert_eq!(zoe_in(&s, &uid, None), ("NEEDS-ACTION".to_string(), true));
    let sent = update_sent(&s);
    let zoe = sent.iter().find(|a| a.0 == ZOE_MAIL).unwrap();
    assert_eq!((zoe.1.as_str(), zoe.2), ("NEEDS-ACTION", true), "the update asks her: {sent:?}");
    // The user's own line never changes.
    for a in sent.iter().filter(|a| a.0.eq_ignore_ascii_case(&own)) {
        assert_eq!((a.1.as_str(), a.2), ("ACCEPTED", false), "{sent:?}");
    }
    // A move of the end alone, and a rule changed, ask again too.
    zoe_accepts(&mut s, &uid);
    s.run("event.update", &json!({"uid": uid, "end": NOW + 93_600})).unwrap();
    assert_eq!(zoe_in(&s, &uid, None).0, "NEEDS-ACTION", "the end moved");
    zoe_accepts(&mut s, &uid);
    s.run("event.update", &json!({"uid": uid, "repeat": "daily", "count": 3})).unwrap();
    assert_eq!(zoe_in(&s, &uid, None).0, "NEEDS-ACTION", "the rule changed");
    // Moved by the calendar's drag and drop (`event.move`) too.
    zoe_accepts(&mut s, &uid);
    s.run("event.move", &json!({"uid": uid, "start": NOW + 3 * 86_400})).unwrap();
    assert_eq!(zoe_in(&s, &uid, None).0, "NEEDS-ACTION", "event.move");
    done(s);
}

#[test]
fn a_change_of_place_keeps_the_answers() {
    let mut s = sample_session("moving-place");
    let uid = weekly(&mut s, false);
    s.run("event.update", &json!({"uid": uid, "summary": "Weekly sync", "location": "Room 2"})).unwrap();
    assert_eq!(zoe_in(&s, &uid, None), ("ACCEPTED".to_string(), false));
    let sent = update_sent(&s);
    let zoe = sent.iter().find(|a| a.0 == ZOE_MAIL).unwrap();
    assert_eq!(zoe.1, "ACCEPTED", "{sent:?}");
    done(s);
}

#[test]
fn a_guest_moving_their_copy_asks_no_one() {
    let mut s = sample_session("moving-guest");
    let at = |email: &str, partstat: &str| Attendee { email: email.into(), partstat: partstat.into(), ..Default::default() };
    let theirs = CalEvent {
        uid: "theirs@soundlab.example".into(),
        summary: "Review".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(at(ANA.1, "ACCEPTED")),
        attendees: vec![at(ANA.1, "ACCEPTED"), at(ZOE_MAIL, "ACCEPTED"), at("riley@studio.example", "ACCEPTED")],
        ..Default::default()
    };
    s.pim_mut("sample").events.push(StoredEvent { calendar: LOCAL.into(), event: theirs, ..Default::default() });
    s.run("event.update", &json!({"uid": "theirs@soundlab.example", "start": NOW + 2 * 86_400, "end": NOW + 2 * 86_400 + 3600})).unwrap();
    assert_eq!(zoe_in(&s, "theirs@soundlab.example", None), ("ACCEPTED".to_string(), false));
    done(s);
}

#[test]
fn one_occurrence_moved_asks_again_for_it_alone() {
    let mut s = sample_session("moving-occurrence");
    let uid = weekly(&mut s, true);
    let second = NOW + 86_400 + 7 * 86_400;
    s.run("event.move", &json!({"uid": uid, "occurrence": second, "start": second + 3600})).unwrap();
    assert_eq!(zoe_in(&s, &uid, Some(second)), ("NEEDS-ACTION".to_string(), true));
    assert_eq!(zoe_in(&s, &uid, None), ("ACCEPTED".to_string(), false), "the series keeps hers");
    // The series moved: the occurrence moved with it is asked again too.
    zoe_accepts(&mut s, &uid);
    s.run("event.move", &json!({"uid": uid, "start": NOW + 86_400 + 1800})).unwrap();
    assert_eq!(zoe_in(&s, &uid, None).0, "NEEDS-ACTION");
    let moved = NOW + 86_400 + 1800 + 7 * 86_400;
    assert_eq!(zoe_in(&s, &uid, Some(moved)).0, "NEEDS-ACTION", "moved with its series");
    done(s);
}

/// A series' update carries its occurrences changed on their own, so its guests' calendars keep
/// them; moved with the series, each is a new version of itself too.
#[test]
fn a_series_update_carries_its_changed_occurrences() {
    let mut s = sample_session("moving-exceptions");
    let uid = weekly(&mut s, true);
    let second = NOW + 86_400 + 7 * 86_400;
    s.run("event.move", &json!({"uid": uid, "occurrence": second, "start": second + 3600})).unwrap();
    s.run("event.update", &json!({"uid": uid, "summary": "Weekly sync"})).unwrap();
    let parts = parts_sent(&s);
    let changed = parts.iter().find(|e| e.recurrence_id == Some(second)).expect("the changed occurrence with it");
    assert_eq!((parts.len(), changed.start), (2, second + 3600), "{parts:?}");
    let before = changed.sequence;
    s.run("event.move", &json!({"uid": uid, "start": NOW + 86_400 + 1800})).unwrap();
    let parts = parts_sent(&s);
    let moved = parts.iter().find(|e| e.recurrence_id == Some(second + 1800)).expect("moved with its series");
    assert_eq!((parts.len(), moved.start), (2, second + 3600 + 1800), "{parts:?}");
    assert!(moved.sequence > before, "a new version of it");
    done(s);
}
