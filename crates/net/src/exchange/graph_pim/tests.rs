// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin

use super::*;

#[test]
fn recurrences_both_ways() {
    let weekly = json!({"pattern": {"type": "weekly", "interval": 2, "daysOfWeek": ["monday", "wednesday"]}, "range": {"type": "endDate", "startDate": "2026-10-01", "endDate": "2026-12-31"}});
    assert_eq!(rrule_of(&weekly).as_deref(), Some("FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2;UNTIL=20261231T235959Z"));
    let monthly = json!({"pattern": {"type": "relativeMonthly", "interval": 1, "daysOfWeek": ["friday"], "index": "last"}, "range": {"type": "numbered", "numberOfOccurrences": 6}});
    assert_eq!(rrule_of(&monthly).as_deref(), Some("FREQ=MONTHLY;BYDAY=-1FR;COUNT=6"));
    let yearly = json!({"pattern": {"type": "absoluteYearly", "month": 3, "dayOfMonth": 14}, "range": {"type": "noEnd"}});
    assert_eq!(rrule_of(&yearly).as_deref(), Some("FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=14"));
    assert_eq!(rrule_of(&json!({"pattern": {"type": "hourly"}})), None);
    // And back.
    let start = quatrelle_jmap::utc_date("2026-10-05T09:00:00Z").unwrap();
    let r = recurrence_of("FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2;UNTIL=20261231T235959Z", start).unwrap();
    assert_eq!(r["pattern"]["daysOfWeek"], json!(["monday", "wednesday"]));
    assert_eq!((r["pattern"]["interval"].as_u64(), r["range"]["endDate"].as_str()), (Some(2), Some("2026-12-31")));
    let r = recurrence_of("FREQ=MONTHLY;BYDAY=-1FR;COUNT=6", start).unwrap();
    assert_eq!(
        (r["pattern"]["type"].as_str(), r["pattern"]["index"].as_str(), r["range"]["numberOfOccurrences"].as_u64()),
        (Some("relativeMonthly"), Some("last"), Some(6))
    );
    let r = recurrence_of("FREQ=WEEKLY", start).unwrap();
    assert_eq!(r["pattern"]["daysOfWeek"], json!(["monday"]), "the start's own day");
    assert!(recurrence_of("FREQ=SECONDLY", start).is_none() && recurrence_of("junk", start).is_none());
    // The nth of several weekdays, and the 31st or the month's last, as a data file's reader
    // writes them, are said to Exchange as they are (the last weekday went as the first, the
    // 31st as the day the series began), and read from it the same way.
    let r = recurrence_of("FREQ=MONTHLY;INTERVAL=1;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1", start).unwrap();
    assert_eq!((r["pattern"]["type"].as_str(), r["pattern"]["index"].as_str()), (Some("relativeMonthly"), Some("last")));
    assert_eq!(r["pattern"]["daysOfWeek"].as_array().map(Vec::len), Some(5));
    assert_eq!(rrule_of(&r).unwrap(), "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1");
    let r = recurrence_of("FREQ=MONTHLY;BYMONTHDAY=28,29,30,31;BYSETPOS=-1", start).unwrap();
    assert_eq!((r["pattern"]["type"].as_str(), r["pattern"]["dayOfMonth"].as_u64()), (Some("absoluteMonthly"), Some(31)));
    assert_eq!(rrule_of(&r).unwrap(), "FREQ=MONTHLY;BYMONTHDAY=28,29,30,31;BYSETPOS=-1");
    // A list of several days other than that form keeps the start's day, as before; one day
    // alone is taken.
    let r = recurrence_of("FREQ=MONTHLY;BYMONTHDAY=1,15", start).unwrap();
    assert_eq!((r["pattern"]["type"].as_str(), r["pattern"]["dayOfMonth"].as_u64()), (Some("absoluteMonthly"), Some(5)));
    let r = recurrence_of("FREQ=MONTHLY;BYMONTHDAY=15", start).unwrap();
    assert_eq!(r["pattern"]["dayOfMonth"].as_u64(), Some(15));
    // The day weeks start on goes both ways; Monday needn't be said.
    let r = recurrence_of("FREQ=WEEKLY;INTERVAL=2;BYDAY=SA,SU;WKST=SU", start).unwrap();
    assert_eq!(r["pattern"]["firstDayOfWeek"], "sunday");
    assert_eq!(rrule_of(&r).unwrap(), "FREQ=WEEKLY;BYDAY=SA,SU;WKST=SU;INTERVAL=2");
    let r = recurrence_of("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO", start).unwrap();
    assert_eq!(r["pattern"]["firstDayOfWeek"], "monday");
    assert_eq!(rrule_of(&r).unwrap(), "FREQ=WEEKLY;BYDAY=MO;INTERVAL=2");
}

/// An `UNTIL` that isn't a date (a calendar file's own text) ends nothing, and stops nothing.
#[test]
fn an_until_that_is_no_date_is_left_out() {
    let start = quatrelle_jmap::utc_date("2026-10-05T09:00:00Z").unwrap();
    for until in ["€€€", "2026123é", "2026é231", "ééééé", "2026-12-31", "<b>12345"] {
        let r = recurrence_of(&format!("FREQ=DAILY;UNTIL={until}"), start).unwrap();
        assert_eq!(r["range"]["type"], json!("noEnd"), "{until}");
    }
    for until in ["20261231", "20261231T235959Z", "20261231é"] {
        let r = recurrence_of(&format!("FREQ=DAILY;UNTIL={until}"), start).unwrap();
        assert_eq!(r["range"]["endDate"], json!("2026-12-31"), "{until}");
    }
}

fn v_start() -> Value {
    json!({"dateTime": "2026-10-16T14:00:00.0000000", "timeZone": "UTC"})
}

#[test]
fn events_and_contacts_both_ways() {
    let v = json!({
        "id": "E1", "iCalUId": "uid-1", "subject": "Mix review", "changeKey": "ck1",
        "body": {"contentType": "html", "content": "<p>Bring the <b>stems</b></p>"},
        "start": {"dateTime": "2026-10-16T14:00:00.0000000", "timeZone": "UTC"},
        "end": {"dateTime": "2026-10-16T15:00:00.0000000", "timeZone": "UTC"},
        "location": {"displayName": "Lab"}, "categories": ["Clients", " ", "Mix"],
        "organizer": {"emailAddress": {"name": "Ana", "address": "ana@contoso.example"}},
        "attendees": [{"type": "required", "status": {"response": "tentativelyAccepted"}, "emailAddress": {"name": "Me", "address": "me@contoso.example"}}],
    });
    let e = event_of(&v).unwrap();
    assert_eq!((e.uid.as_str(), e.summary.as_str(), e.location.as_str()), ("uid-1", "Mix review", "Lab"));
    assert_eq!(e.end - e.start, 3600);
    assert!(e.description.contains("stems"));
    assert_eq!(e.attendees[0].partstat, "TENTATIVE");
    assert_eq!(e.organizer.as_ref().unwrap().email, "ana@contoso.example");
    assert_eq!(e.categories, ["Clients", "Mix"]);
    let back = event_json(&e);
    assert_eq!(back["start"]["dateTime"], "2026-10-16T14:00:00");
    assert_eq!(back["categories"], json!(["Clients", "Mix"]));
    assert_eq!(back["subject"], "Mix review");
    assert!(back.get("singleValueExtendedProperties").is_none(), "no id, nothing written");
    let with_id = CalEvent { webex_id: Some("abc_123".into()), ..e.clone() };
    let mut sent = event_json(&with_id);
    assert_eq!(
        sent["singleValueExtendedProperties"],
        json!([{"id": "String {5b7a1c3e-8f44-4f0e-9c1d-3e2a7d6b4c11} Name WebexId", "value": "abc_123"}])
    );
    sent["id"] = json!("E1");
    assert_eq!(event_of(&sent).and_then(|x| x.webex_id).as_deref(), Some("abc_123"), "read back");
    // The name's case is Graph's to change; an id that isn't one is none.
    let theirs = |id: &str, v: &str| json!({"id": "E2", "start": v_start(), "singleValueExtendedProperties": [{"id": id, "value": v}]});
    let upper = "string {5B7A1C3E-8F44-4F0E-9C1D-3E2A7D6B4C11} name webexid";
    assert_eq!(event_of(&theirs(upper, "z9")).and_then(|x| x.webex_id).as_deref(), Some("z9"));
    assert_eq!(event_of(&theirs(upper, "a b")).and_then(|x| x.webex_id), None);
    assert_eq!(event_of(&theirs("String {other} Name WebexId", "z9")).and_then(|x| x.webex_id), None);
    // The Talk link: a string property in the same set, beside the Webex id.
    let link = "https://cloud.contoso.example/index.php/call/abc12345";
    let with_link = CalEvent { talk_link: Some(link.into()), ..e.clone() };
    let mut sent = event_json(&with_link);
    assert_eq!(sent["singleValueExtendedProperties"], json!([{"id": "String {5b7a1c3e-8f44-4f0e-9c1d-3e2a7d6b4c11} Name TalkLink", "value": link}]));
    sent["id"] = json!("E3");
    assert_eq!(event_of(&sent).and_then(|x| x.talk_link).as_deref(), Some(link), "read back");
    let both = CalEvent { webex_id: Some("abc_123".into()), ..with_link };
    let mut sent = event_json(&both);
    assert_eq!(sent["singleValueExtendedProperties"].as_array().map(Vec::len), Some(2));
    sent["id"] = json!("E4");
    let x = event_of(&sent).unwrap();
    assert_eq!((x.webex_id.as_deref(), x.talk_link.as_deref()), (Some("abc_123"), Some(link)));
    let upper = "string {5B7A1C3E-8F44-4F0E-9C1D-3E2A7D6B4C11} name talklink";
    assert_eq!(event_of(&theirs(upper, link)).and_then(|x| x.talk_link).as_deref(), Some(link));
    assert_eq!(event_of(&theirs(upper, "javascript:alert(1)")).and_then(|x| x.talk_link), None);
    assert_eq!(event_of(&theirs(upper, "http://cloud.contoso.example/call/abc12345")).and_then(|x| x.talk_link), None);
    assert_eq!(event_of(&theirs("String {other} Name TalkLink", link)).and_then(|x| x.talk_link), None);
    assert_eq!(event_of(&theirs("String {5b7a1c3e-8f44-4f0e-9c1d-3e2a7d6b4c11} Name WebexId", link)).and_then(|x| x.talk_link), None);
    let all_day = CalEvent { all_day: true, start: e.start - 14 * 3600, end: e.start - 14 * 3600 + 86_400, ..e.clone() };
    assert_eq!(event_json(&all_day)["end"]["dateTime"], "2026-10-17T00:00:00");
    assert!(event_of(&json!({"id": "x"})).is_none(), "no start, no event");

    let c = json!({"id": "C1", "displayName": "Ana Exemple", "givenName": "Ana", "surname": "Lima",
        "emailAddresses": [{"name": "Ana", "address": "ana@contoso.example"}], "businessPhones": ["+1 555 0100"],
        "mobilePhone": "+1 555 0101", "companyName": "Sound Lab", "jobTitle": "Mixer"});
    let card = card_of(&c).unwrap();
    assert_eq!(
        (card.display(), card.emails[0].value.as_str(), card.phones.len(), card.org.as_str()),
        ("Ana Exemple".to_string(), "ana@contoso.example", 2, "Sound Lab")
    );
    let back = card_json(&card);
    assert_eq!((back["mobilePhone"].as_str(), back["businessPhones"][0].as_str()), (Some("+1 555 0101"), Some("+1 555 0100")));
    // The whole name: Graph's middle name, title (the prefix) and generation (the suffix).
    let named = card_of(&json!({"id": "C2", "displayName": "Dr. Zoe Marie Park Jr.", "givenName": "Zoe", "middleName": "Marie", "surname": "Park",
        "title": "Dr.", "generation": "Jr."}))
    .unwrap();
    assert_eq!(named.name_rest, "Marie;Dr.;Jr.");
    let sent = card_json(&named);
    assert_eq!((sent["middleName"].as_str(), sent["title"].as_str(), sent["generation"].as_str()), (Some("Marie"), Some("Dr."), Some("Jr.")));
    assert_eq!((sent["givenName"].as_str(), sent["surname"].as_str()), (Some("Zoe"), Some("Park")));
    // Its categories, both ways, a stranger's list bounded.
    let many: Vec<String> = (0..300).map(|i| format!("c{i}")).collect();
    let tagged = card_of(&json!({"id": "C3", "displayName": "Ana", "categories": ["Golf", "golf", " ", "x".repeat(900), many]})).unwrap();
    assert_eq!(tagged.categories.first().map(String::as_str), Some("Golf"));
    assert_eq!(tagged.categories.get(1).map(|c| c.chars().count()), Some(quatrelle_model::vcard::MAX_CATEGORY_CHARS));
    let tagged = card_of(&json!({"id": "C4", "displayName": "Ana", "categories": many})).unwrap();
    assert_eq!(tagged.categories.len(), quatrelle_model::vcard::MAX_CARD_CATEGORIES);
    assert_eq!(card_json(&tagged)["categories"].as_array().map(Vec::len), Some(quatrelle_model::vcard::MAX_CARD_CATEGORIES));
}

#[test]
fn exchange_gets_no_conference() {
    let plain = CalEvent {
        uid: "u".into(),
        summary: "Call".into(),
        location: "Lab".into(),
        description: "Notes".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        ..Default::default()
    };
    let with = CalEvent { conference: quatrelle_model::ical::Conference::new("https://acme.webex.com/meet/ana", "Webex"), ..plain.clone() };
    assert!(with.conference.is_some());
    assert_eq!(event_json(&plain), event_json(&with));
}

fn teams_graph_event(extra: Value) -> Value {
    let mut v = json!({"id": "T1", "subject": "Sync", "start": v_start(), "end": v_start()});
    for (k, x) in extra.as_object().cloned().unwrap_or_default() {
        v[k.as_str()] = x;
    }
    v
}

#[test]
fn a_teams_event_is_asked_for_and_read() {
    assert!(EVENT_FIELDS.contains("isOnlineMeeting") && EVENT_FIELDS.contains("onlineMeetingProvider"));
    assert!(events_query().contains("isOnlineMeeting,onlineMeetingProvider"));
    let link = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0";
    let e = event_of(&teams_graph_event(json!({
        "isOnlineMeeting": true, "onlineMeetingProvider": "teamsForBusiness", "onlineMeeting": {"joinUrl": link}
    })))
    .unwrap();
    assert!(e.teams_online);
    assert_eq!(e.join_url, link);
}

#[test]
fn another_providers_meeting_is_not_teams() {
    let link = "https://join.skype.com/abc";
    let e = event_of(&teams_graph_event(json!({
        "isOnlineMeeting": true, "onlineMeetingProvider": "skypeForBusiness", "onlineMeeting": {"joinUrl": link}
    })))
    .unwrap();
    assert!(!e.teams_online);
    assert_eq!(e.join_url, link);
    for v in [json!({}), json!({"isOnlineMeeting": false, "onlineMeetingProvider": "teamsForBusiness"}), json!({"isOnlineMeeting": true})] {
        assert!(!event_of(&teams_graph_event(v)).unwrap().teams_online);
    }
}

#[test]
fn a_join_link_that_cannot_be_opened_is_dropped() {
    let long = format!("https://teams.microsoft.com/l/meetup-join/{}", "a".repeat(8 * 1024));
    for bad in ["javascript:alert(1)", "https://x.example/a b", long.as_str(), "", "file:///etc/passwd"] {
        let e = event_of(&teams_graph_event(json!({"onlineMeeting": {"joinUrl": bad}}))).unwrap();
        assert_eq!(e.join_url, "", "{bad:.40}");
    }
    assert_eq!(event_of(&teams_graph_event(json!({"onlineMeeting": {"joinUrl": 7}}))).unwrap().join_url, "");
    assert_eq!(event_of(&teams_graph_event(json!({"onlineMeeting": "x"}))).unwrap().join_url, "");
}

#[test]
fn an_event_marked_is_written_as_a_teams_meeting() {
    let e = CalEvent { teams_online: true, start: 1_792_000_000, end: 1_792_003_600, ..Default::default() };
    let v = event_json(&e);
    assert_eq!(v["isOnlineMeeting"], json!(true));
    assert_eq!(v["onlineMeetingProvider"], json!("teamsForBusiness"));
}

#[test]
fn an_event_not_marked_says_nothing_of_it() {
    let e = CalEvent {
        teams_online: false,
        join_url: "https://teams.microsoft.com/l/meetup-join/x".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        ..Default::default()
    };
    let v = event_json(&e);
    assert!(v.get("isOnlineMeeting").is_none() && v.get("onlineMeetingProvider").is_none() && v.get("onlineMeeting").is_none());
    assert!(!v.to_string().contains("isOnlineMeeting\":false"));
}

#[test]
fn join_takes_the_servers_link_first() {
    let server = "https://teams.microsoft.com/l/meetup-join/server";
    let e = event_of(&teams_graph_event(json!({
        "body": {"contentType": "text", "content": "Also https://zoom.us/j/123456789"},
        "onlineMeeting": {"joinUrl": server}
    })))
    .unwrap();
    assert_eq!(e.join_link().as_deref(), Some(server));
}

/// Issue #365: an event's zone, as Graph names it (`originalStartTimeZone`), is the event's, so
/// that its series repeats at its time of day there; and one written goes in its zone, its rule
/// counted from its day there.
#[test]
fn an_events_zone_both_ways() {
    let read = |zone: &str| {
        let v = json!({
            "iCalUId": "z1", "subject": "Stand-up", "isAllDay": false, "originalStartTimeZone": zone,
            "start": {"dateTime": "2026-10-19T07:00:00.0000000", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-19T07:15:00.0000000", "timeZone": "UTC"}
        });
        event_of(&v).unwrap().tzid
    };
    assert_eq!(read("W. Europe Standard Time"), "Europe/Berlin");
    assert_eq!(read("Europe/Paris"), "Europe/Paris");
    assert_eq!(read("tzone://Microsoft/Utc"), "UTC");
    assert_eq!(read("tzone://Microsoft/Custom"), "", "not one Quatrelle knows");

    // Mondays at 00:30 in Berlin: Sunday evenings in UTC.
    let start = quatrelle_jmap::utc_date("2026-10-18T22:30:00Z").unwrap();
    let e = CalEvent {
        summary: "Night run".into(),
        start,
        end: start + 1800,
        tzid: "Europe/Berlin".into(),
        rrule: Some("FREQ=WEEKLY".into()),
        ..Default::default()
    };
    let v = event_json(&e);
    assert_eq!(v["start"]["timeZone"], "W. Europe Standard Time", "{v}");
    assert!(v["start"]["dateTime"].as_str().unwrap().starts_with("2026-10-19T00:30:00"), "{v}");
    assert!(v["end"]["dateTime"].as_str().unwrap().starts_with("2026-10-19T01:00:00"), "{v}");
    assert_eq!(v["recurrence"]["pattern"]["daysOfWeek"], json!(["monday"]), "{v}");
    assert_eq!(v["recurrence"]["range"]["startDate"], "2026-10-19", "{v}");
    // A zone CLDR gives no Windows name goes by one keeping its time (Amsterdam's, Berlin's).
    let v = event_json(&CalEvent { tzid: "Europe/Amsterdam".into(), ..e.clone() });
    let named = v["start"]["timeZone"].as_str().and_then(Zone::named).unwrap();
    assert_eq!(named.offset_at(start), Zone::named("Europe/Berlin").unwrap().offset_at(start), "{v}");
    assert!(v["start"]["dateTime"].as_str().unwrap().starts_with("2026-10-19T00:30:00"), "{v}");
    // In no zone, or without its zone (a guest's copy): UTC, as before.
    for v in [event_json(&CalEvent { tzid: String::new(), ..e.clone() }), event_json(&without_zone(&e))] {
        assert_eq!(v["start"]["timeZone"], "UTC", "{v}");
        assert!(v["start"]["dateTime"].as_str().unwrap().starts_with("2026-10-18T22:30:00"), "{v}");
        assert_eq!(v["recurrence"]["pattern"]["daysOfWeek"], json!(["sunday"]), "{v}");
    }
}

/// A zone name from the server is the server's to say: one Quatrelle doesn't know, however long
/// or odd, leaves the event in UTC, as before, and nothing fails.
#[test]
fn a_zone_name_that_is_no_zone_leaves_the_event_in_utc() {
    let long = "Europe/".repeat(5000);
    let slashes = "a/".repeat(90) + "Berlin";
    for zone in [
        json!(long),
        json!(slashes),
        json!("Mars/Olympus_Mons"),
        json!("tzone://Microsoft/../../etc/passwd"),
        json!("\u{0}\u{202e}"),
        json!(42),
        json!(null),
    ] {
        let v = json!({
            "iCalUId": "z1", "subject": "Stand-up", "originalStartTimeZone": zone,
            "start": {"dateTime": "2026-10-19T07:00:00.0000000", "timeZone": "UTC"},
            "end": {"dateTime": "2026-10-19T07:15:00.0000000", "timeZone": "UTC"}
        });
        let e = event_of(&v).unwrap();
        assert_eq!(e.tzid, "", "{zone}");
        assert_eq!(event_json(&e)["start"]["timeZone"], "UTC", "{zone}");
    }
    // An all-day event has no zone, whatever the server names.
    let v = json!({"iCalUId": "z2", "subject": "Away", "isAllDay": true, "originalStartTimeZone": "W. Europe Standard Time",
        "start": {"dateTime": "2026-10-19T00:00:00.0000000"}, "end": {"dateTime": "2026-10-20T00:00:00.0000000"}});
    assert_eq!(event_of(&v).unwrap().tzid, "");
}

/// The Talk meeting taken out of the user's appointment: the change writes the property empty,
/// which reads back as no link, so the next sync doesn't bring the meeting back.
#[test]
fn removing_the_talk_meeting_empties_the_property() {
    use crate::fakes::fake_graph::{Data, TOKEN, serve};
    let link = "https://cloud.contoso.example/index.php/call/abc12345";
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let event = CalEvent {
        uid: "t-1".into(),
        summary: "Review".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        talk_link: Some(link.into()),
        ..Default::default()
    };
    let pim = Pim { events: vec![StoredEvent { calendar: LOCAL.into(), event, dirty: true, ..Default::default() }], ..Default::default() };
    let first = sync(&c, &pim, 1_792_000_000).unwrap();
    let made = first.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(made.event.talk_link.as_deref(), Some(link));
    let mut cleared = made.clone();
    cleared.change_to(CalEvent { talk_link: None, ..made.event.clone() }, true);
    assert!(cleared.talk_link_taken_off && cleared.dirty);
    let second = sync(&c, &Pim { events: vec![cleared], ..Default::default() }, 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let third = sync(&c, &Pim { events: second.events.clone(), ..Default::default() }, 1_792_000_200).unwrap();
    assert_eq!(third.events.iter().find(|e| e.event.summary == "Review").unwrap().event.talk_link, None, "not read back");
    let d = server.data.lock().unwrap();
    assert!(
        d.event_patches.iter().any(|(_, b)| b.to_string().contains("TalkLink") && b.to_string().contains("\"value\":\"\"")),
        "the removal writes it empty"
    );
    assert!(!second.events.iter().any(|e| e.talk_link_taken_off), "the mark is cleared once sent");
}

/// An appointment that never had a Talk link is changed without a word of it: the property isn't
/// written empty on every edit (a mailbox that doesn't use Nextcloud never sees it).
#[test]
fn an_appointment_that_never_had_a_talk_link_is_sent_none() {
    use crate::fakes::fake_graph::{Data, TOKEN, serve};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let event = CalEvent { uid: "t-2".into(), summary: "Plain".into(), start: 1_792_000_000, end: 1_792_003_600, ..Default::default() };
    let pim = Pim { events: vec![StoredEvent { calendar: LOCAL.into(), event, dirty: true, ..Default::default() }], ..Default::default() };
    let first = sync(&c, &pim, 1_792_000_000).unwrap();
    let mut made = first.events.iter().find(|e| e.event.summary == "Plain").unwrap().clone();
    made.change_to(CalEvent { summary: "Plain 2".into(), ..made.event.clone() }, true);
    assert!(!made.talk_link_taken_off);
    let second = sync(&c, &Pim { events: vec![made], ..Default::default() }, 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let d = server.data.lock().unwrap();
    assert!(!d.event_patches.is_empty(), "the change was sent");
    assert!(d.event_patches.iter().all(|(_, b)| !b.to_string().contains("TalkLink")), "{:?}", d.event_patches);
}
