// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Talk meeting's link on an Exchange appointment: written, read back, and taken off.

use super::*;

const TALK: &str = "https://cloud.contoso.example/index.php/call/abc12345";

/// The Talk link goes in a property of Quatrelle's own after Teams', before the appointment's
/// own fields; an event with none (or a link that isn't one) writes nothing of it.
#[test]
fn the_talk_link_comes_after_teams_property() {
    let e = CalEvent {
        uid: "w".into(),
        summary: "Review".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        teams_meeting_id: Some("tm-1".into()),
        talk_link: Some(TALK.into()),
        ..Default::default()
    };
    let fields = event_fields(&e, "riley@contoso.example");
    let names: Vec<&str> = fields.iter().map(|(uri, _)| *uri).collect();
    let at = names.iter().position(|u| *u == events::TALK_LINK).unwrap();
    assert_eq!(names.get(at.wrapping_sub(1)), Some(&events::TEAMS_MEETING_ID));
    assert_eq!(names.get(at + 1), Some(&"calendar:Start"));
    assert_eq!(fields[at].1, format!("<t:ExtendedProperty>{}<t:Value>{TALK}</t:Value></t:ExtendedProperty>", events::TALK_LINK));
    for link in [None, Some("http://x.example/call/abc".to_string()), Some("junk".to_string())] {
        let none = CalEvent { talk_link: link, ..e.clone() };
        assert!(event_fields(&none, "riley@contoso.example").iter().all(|(uri, _)| *uri != events::TALK_LINK));
    }
}

/// The link of a Talk meeting is kept by the server with the appointment: created, read back by a
/// first sync and a later one, kept when another field changes. A junk value reads as none.
#[test]
fn an_appointments_talk_link_round_trips() {
    use quatrelle_model::pim::StoredEvent;
    let (_server, c) = calendar_server();
    let new = StoredEvent {
        calendar: CALENDAR.into(),
        event: CalEvent {
            uid: "t-1".into(),
            summary: "Review".into(),
            start: 1_792_000_000,
            end: 1_792_003_600,
            talk_link: Some(TALK.into()),
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    };
    let first = sync(&c, &Pim { events: vec![new], ..Default::default() }, 1_791_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let made = first.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(made.event.talk_link.as_deref(), Some(TALK), "read back by the first sync");
    let mut changed = made.clone();
    changed.event.summary = "Review (moved)".into();
    changed.dirty = true;
    let second = sync(&c, &Pim { events: vec![changed], ..Default::default() }, 1_791_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let again = second.events.iter().find(|e| e.event.summary == "Review (moved)").unwrap();
    assert_eq!(again.event.talk_link.as_deref(), Some(TALK), "kept when another field changes");
    let third = sync(&c, &Pim { events: second.events.clone(), ..Default::default() }, 1_791_000_200).unwrap();
    assert_eq!(third.events.iter().find(|e| e.event.summary == "Review (moved)").unwrap().event.talk_link.as_deref(), Some(TALK));
    let bad = |v: &str| {
        let xml = format!(
            "<t:CalendarItem><t:ItemId Id=\"B\"/><t:Subject>S</t:Subject><t:Start>2026-10-16T10:00:00Z</t:Start>\
             <t:ExtendedProperty>{}<t:Value>{v}</t:Value></t:ExtendedProperty></t:CalendarItem>",
            events::TALK_LINK
        );
        event_of(parse(&xml).find("CalendarItem").unwrap()).unwrap().talk_link
    };
    assert_eq!(bad("javascript:alert(1)"), None);
    assert_eq!(bad("http://cloud.contoso.example/call/abc12345"), None);
    assert_eq!(bad(""), None);
    assert_eq!(bad(&format!(" {TALK} ")).as_deref(), Some(TALK));
    // An event with no link is left as it was.
    let plain = StoredEvent {
        calendar: CALENDAR.into(),
        event: CalEvent { uid: "p-1".into(), summary: "Plain".into(), start: 1_792_100_000, end: 1_792_103_600, ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let p = sync(&c, &Pim { events: vec![plain], ..Default::default() }, 1_791_000_300).unwrap();
    assert_eq!(p.events.iter().find(|e| e.event.summary == "Plain").unwrap().event.talk_link, None);
}

/// The meeting taken out of the user's appointment takes the property off the server too: read
/// back by the next sync, the appointment has no link (it came back, and was followed again).
/// Only a copy that has one is sent the deletion.
#[test]
fn removing_the_talk_meeting_takes_the_property_off() {
    use quatrelle_model::pim::StoredEvent;
    let me = "riley@contoso.example";
    let (server, c) = calendar_server();
    let with = CalEvent {
        uid: "t-3".into(),
        summary: "Review".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        talk_link: Some(TALK.into()),
        ..Default::default()
    };
    let new = StoredEvent { calendar: CALENDAR.into(), event: with, dirty: true, ..Default::default() };
    let first = sync(&c, &Pim { events: vec![new], ..Default::default() }, 1_791_000_000).unwrap();
    let made = first.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(made.event.talk_link.as_deref(), Some(TALK));
    let mut cleared = made.clone();
    cleared.event.talk_link = None;
    cleared.dirty = true;
    let second = sync(&c, &Pim { events: vec![cleared], ..Default::default() }, 1_791_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert_eq!(taken_off(&server), ["DeleteItemField TalkLink"]);
    let third = sync(&c, &Pim { events: second.events.clone(), ..Default::default() }, 1_791_000_200).unwrap();
    assert_eq!(third.events.iter().find(|e| e.event.summary == "Review").unwrap().event.talk_link, None, "not read back");
    // A copy without one is sent no deletion of it; nor is a copy that still has its link.
    let plain = CalEvent { talk_link: None, ..made.event.clone() };
    assert!(!push::changes(&plain, me, false, Some(&plain)).0.contains("DeleteItemField"));
    assert!(!push::changes(&made.event, me, false, Some(&made.event)).0.contains("DeleteItemField"));
    assert!(!push::changes(&plain, me, false, None).0.contains("TalkLink"), "the server's copy unread: nothing taken off");
}
