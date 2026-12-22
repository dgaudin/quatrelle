// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft 365: an appointment changed here and on the server meanwhile is sent only what was
//! changed here; every field went, and took the place of what was changed there.

use quatrelle_model::ical::Attendee;

use super::*;

/// The appointment E1 on the server, with a guest, and it as read here.
fn read() -> (Server, crate::graph::Client, StoredEvent) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.events.push(json!({"id": "E1", "calendar": "CAL1", "iCalUId": "e1", "subject": "Mix", "changeKey": "ck1",
        "location": {"displayName": "Room 1"}, "body": {"contentType": "html", "content": "<b>Notes</b>"},
        "isReminderOn": true, "reminderMinutesBeforeStart": 15,
        "organizer": {"emailAddress": {"address": "me@contoso.example", "name": "Me"}},
        "attendees": [{"type": "required", "emailAddress": {"address": "ana@example.com", "name": "Ana"}}],
        "start": {"dateTime": "2026-11-20T09:00:00.0000000", "timeZone": "UTC"}, "end": {"dateTime": "2026-11-20T10:00:00.0000000", "timeZone": "UTC"}}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let first = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let e = stored(&first, "Mix");
    (server, c, e)
}

fn changed(e: &StoredEvent, change: impl FnOnce(&mut CalEvent)) -> Pim {
    let mut e = e.clone();
    let mut event = e.event.clone();
    change(&mut event);
    e.change_to(event, true);
    Pim { events: vec![e], version: quatrelle_model::pim::PIM_VERSION, ..Default::default() }
}

#[test]
fn only_what_was_changed_here_is_sent() {
    let (server, c, e) = read();
    let sent = |pim: &Pim| -> Option<Vec<String>> {
        let before = server.data.lock().unwrap().event_patches.len();
        let sync = crate::graph_pim::sync(&c, pim, 1_792_000_100).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        assert_eq!((sync.pushed_events.len(), sync.pushed_events[0].href.as_str()), (1, "E1"));
        let d = server.data.lock().unwrap();
        d.event_patches.get(before).map(|(_, b)| b.as_object().unwrap().keys().cloned().collect())
    };
    server.data.lock().unwrap().events[0]["location"] = json!({"displayName": "Room 9"});
    let guests = changed(&e, |e| e.attendees.push(Attendee { email: "carl@example.com".into(), ..Default::default() }));
    assert_eq!(sent(&guests), Some(vec!["attendees".to_string()]));
    assert_eq!(server.data.lock().unwrap().events[0]["location"]["displayName"], "Room 9", "the place changed there stays");
    assert_eq!(sent(&changed(&e, |e| e.attendees.clear())), Some(vec!["attendees".to_string()]), "the last guest taken off");
    assert_eq!(server.data.lock().unwrap().events[0]["attendees"], json!([]));
    // Its times go together, and so does its reminder.
    let mut keys = sent(&changed(&e, |e| e.end += 1800)).unwrap();
    keys.sort();
    assert_eq!(keys, ["end", "isAllDay", "start"]);
    let mut keys = sent(&changed(&e, |e| e.reminder = Some(30))).unwrap();
    keys.sort();
    assert_eq!(keys, ["isReminderOn", "reminderMinutesBeforeStart"]);
    // Changed and put back: nothing to write.
    assert_eq!(sent(&changed(&e, |_| ())), None);
    // Kept by a version that didn't keep the server's copy: every field, as before.
    let mut old = changed(&e, |e| e.location = "Here".into());
    old.events[0].was = None;
    assert!(sent(&old).is_some_and(|k| k.contains(&"subject".to_string()) && k.contains(&"body".to_string())));
}

/// A guest who needn't come goes as optional, a room as a resource, the others as required; one
/// made optional here is written.
#[test]
fn an_optional_guest_goes_as_optional() {
    let (server, c, e) = read();
    let optional = quatrelle_model::ical::OPTIONAL;
    let pim = changed(&e, |e| {
        e.attendees.push(Attendee { email: "carl@example.com".into(), role: optional.into(), ..Default::default() });
        e.attendees.push(Attendee { email: "room@example.com".into(), cutype: "ROOM".into(), ..Default::default() });
    });
    crate::graph_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    let types = || -> Vec<String> {
        let d = server.data.lock().unwrap();
        d.events[0]["attendees"].as_array().unwrap().iter().map(|a| a["type"].as_str().unwrap_or_default().to_string()).collect()
    };
    assert_eq!(types(), ["required", "optional", "resource"]);
    let sync = crate::graph_pim::sync(&c, &changed(&e, |e| e.attendees[0].role = optional.into()), 1_792_000_200).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(types(), ["optional"]);
}
