// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An occurrence of a series deleted here goes to the server: the series' day taken out was sent
//! with the series' other fields, which say nothing of it, and the occurrence came back at the
//! next read.

use quatrelle_model::pim::Pim;

use super::*;

/// A weekly stand-up the user organizes, with a guest, from 5 October 2026.
fn standup() -> El {
    parse(
        "<t:CalendarItem><t:Subject>Stand-up</t:Subject><t:Start>2026-10-05T09:00:00Z</t:Start><t:End>2026-10-05T09:15:00Z</t:End>\
         <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>standup-2</t:UID><t:CalendarItemType>RecurringMaster</t:CalendarItemType>\
         <t:Organizer><t:Mailbox><t:Name>Riley</t:Name><t:EmailAddress>riley@contoso.example</t:EmailAddress></t:Mailbox></t:Organizer>\
         <t:RequiredAttendees><t:Attendee><t:Mailbox><t:Name>Ana Lima</t:Name><t:EmailAddress>ana@contoso.example</t:EmailAddress></t:Mailbox></t:Attendee></t:RequiredAttendees>\
         <t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>Monday</t:DaysOfWeek></t:WeeklyRecurrence>\
         <t:NoEndRecurrence><t:StartDate>2026-10-05Z</t:StartDate></t:NoEndRecurrence></t:Recurrence></t:CalendarItem>",
    )
    .kids[0]
        .clone()
}

/// The third Monday deleted here (the series' day taken out, the series to send): the server
/// deletes that occurrence (asked by its place in the series, its guests not told by the server:
/// the cancellation is mailed as before), the series read back keeps the day out, and a series
/// sent again with a day the server took out already asks nothing more of it.
#[test]
fn an_occurrence_deleted_here_is_deleted_on_the_server() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.pim.push(("E1".into(), cal, standup()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let third = quatrelle_jmap::utc_date("2026-10-19T09:00:00Z").unwrap();
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let mut pim = Pim { events: first.events.clone(), ..Default::default() };
    for e in pim.events.iter_mut().filter(|e| e.event.uid == "standup-2") {
        e.event.exdates.push(third);
        e.dirty = true;
    }
    let second = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert_eq!(server.data.lock().unwrap().cancellations, [("E1:occ3".to_string(), "SendToNone".to_string())]);
    let master = |s: &quatrelle_model::pim::DavSync| s.events.iter().find(|e| e.event.uid == "standup-2").map(|e| e.event.exdates.clone());
    assert_eq!(master(&second), Some(vec![third]), "the series read back has the occurrence again");
    // Sent again (changed again here): the day out is the server's already.
    let mut pim = Pim { events: second.events.clone(), ..Default::default() };
    for e in pim.events.iter_mut().filter(|e| e.event.uid == "standup-2") {
        e.event.location = "Room 2".into();
        e.dirty = true;
    }
    let third_sync = crate::ews_pim::sync(&c, &pim, 1_792_000_200).unwrap();
    assert!(third_sync.errors.is_empty(), "{:?}", third_sync.errors);
    assert_eq!(server.data.lock().unwrap().cancellations.len(), 1, "deleted again");
    assert_eq!(master(&third_sync), Some(vec![third]));
}

/// One occurrence of a series answered here (an invitation to that Monday alone): the server
/// answers it on the occurrence's own item, asked for by its place in the series, so its
/// organizer is told about that Monday alone; the series isn't answered. One declined goes from
/// the series there, and the answer is said with the occurrence's start. The series not on the
/// server yet: nothing is tried, the answer waits.
#[test]
fn an_occurrence_answered_here_is_answered_on_its_item() {
    use quatrelle_model::ical::CalEvent;
    use quatrelle_model::pim::StoredEvent;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.pim.push(("E1".into(), cal, standup()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let third = quatrelle_jmap::utc_date("2026-10-19T09:00:00Z").unwrap();
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let waiting = |answer: &str| StoredEvent {
        calendar: crate::ews_pim::CALENDAR.into(),
        event: CalEvent {
            uid: "standup-2".into(),
            summary: "Stand-up".into(),
            recurrence_id: Some(third),
            start: third,
            end: third + 900,
            ..Default::default()
        },
        dirty: true,
        respond: Some(answer.into()),
        ..Default::default()
    };
    // Accepted: on the third Monday's item, the series' answer left alone.
    let mut pim = Pim { events: first.events.clone(), ..Default::default() };
    pim.events.push(waiting("ACCEPTED"));
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(out.errors.is_empty() && out.refused_answers.is_empty(), "{:?} {:?}", out.errors, out.refused_answers);
    assert_eq!(server.data.lock().unwrap().answers, [("E1:occ3".to_string(), "AcceptItem".to_string(), true)]);
    assert_eq!(out.responded_at, [("standup-2".to_string(), third, "ACCEPTED".to_string())]);
    assert!(out.responded.is_empty(), "the series wasn't answered: {:?}", out.responded);
    // Declined: the occurrence goes from the series there.
    let mut pim = Pim { events: first.events.clone(), ..Default::default() };
    pim.events.push(waiting("DECLINED"));
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_200).unwrap();
    assert_eq!(server.data.lock().unwrap().answers.last().map(|a| a.1.as_str()), Some("DeclineItem"));
    assert_eq!(out.responded_at, [("standup-2".to_string(), third, "DECLINED".to_string())]);
    let master = out.events.iter().find(|e| e.event.uid == "standup-2" && e.event.recurrence_id.is_none()).expect("the series");
    assert_eq!(master.event.exdates, [third], "the occurrence declined is out of the series");
    // The series isn't here yet: nothing is asked, the answer waits.
    let asked = server.data.lock().unwrap().answers.len();
    let pim = Pim { events: vec![waiting("ACCEPTED")], ..Default::default() };
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_300).unwrap();
    assert!(out.responded_at.is_empty() && out.errors.is_empty());
    assert_eq!(server.data.lock().unwrap().answers.len(), asked);
}

/// An occurrence asked for by its place in a series that changed on the server since it was read
/// (here it starts a week later than the copy read): the item at that place starts on another
/// day, and it's never taken for the one meant (answered, changed or deleted in its place).
#[test]
fn an_occurrence_at_its_place_is_checked_against_its_start() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.pim.push(("E1".into(), cal, standup()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let read = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let master = read.events.iter().find(|e| e.event.uid == "standup-2").map(|e| e.event.clone()).unwrap();
    let third = quatrelle_jmap::utc_date("2026-10-19T09:00:00Z").unwrap();
    assert_eq!(crate::ews_pim::events::occurrence_item_id(&c, "E1", &master, third).unwrap().0, "E1:occ3");
    let mut earlier = master.clone();
    earlier.start -= 7 * 86_400;
    earlier.end -= 7 * 86_400;
    // Its third Monday (12 October) is the server's second: the server's third is the 19th.
    let twelfth = quatrelle_jmap::utc_date("2026-10-12T09:00:00Z").unwrap();
    let wrong = crate::ews_pim::events::occurrence_item_id(&c, "E1", &earlier, twelfth);
    assert!(wrong.is_err(), "the 19th taken for the 12th: {wrong:?}");
}

/// Invited to one occurrence of a series alone, the user has no series: Exchange places that
/// occurrence in their calendar as an appointment of its own (`Single`, keeping the series' UID).
/// An answer given before it was read waits for a series that never comes: it's given on that
/// appointment once it's read. Before, nothing was ever sent, at any sync, and nothing said so.
#[test]
fn an_occurrence_kept_alone_is_answered_on_its_item() {
    use quatrelle_model::ical::CalEvent;
    use quatrelle_model::pim::StoredEvent;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let alone = parse(
        "<t:CalendarItem><t:Subject>Stand-up</t:Subject><t:Start>2026-10-19T09:00:00Z</t:Start><t:End>2026-10-19T09:15:00Z</t:End>\
         <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>standup-2</t:UID><t:CalendarItemType>Single</t:CalendarItemType>\
         <t:Organizer><t:Mailbox><t:Name>Ana Lima</t:Name><t:EmailAddress>ana@contoso.example</t:EmailAddress></t:Mailbox></t:Organizer>\
         <t:RequiredAttendees><t:Attendee><t:Mailbox><t:Name>Riley</t:Name><t:EmailAddress>riley@contoso.example</t:EmailAddress></t:Mailbox></t:Attendee></t:RequiredAttendees>\
         </t:CalendarItem>",
    )
    .kids[0]
        .clone();
    d.pim.push(("E1".into(), cal, alone));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let third = quatrelle_jmap::utc_date("2026-10-19T09:00:00Z").unwrap();
    let waiting = StoredEvent {
        calendar: crate::ews_pim::CALENDAR.into(),
        event: CalEvent {
            uid: "standup-2".into(),
            summary: "Stand-up".into(),
            recurrence_id: Some(third),
            start: third,
            end: third + 900,
            ..Default::default()
        },
        dirty: true,
        respond: Some("ACCEPTED".into()),
        ..Default::default()
    };
    let pim = Pim { events: vec![waiting], ..Default::default() };
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(out.errors.is_empty() && out.refused_answers.is_empty(), "{:?} {:?}", out.errors, out.refused_answers);
    assert_eq!(server.data.lock().unwrap().answers, [("E1".to_string(), "AcceptItem".to_string(), true)]);
    assert_eq!(out.responded_at, [("standup-2".to_string(), third, "ACCEPTED".to_string())]);
}

/// Gap 12: one occurrence of the user's own series cancelled with its guests told: the server
/// deletes that occurrence and sends the cancellation itself, as Outlook's Send Cancellation
/// (one mailed from here was a message with a file, which grommunio's guests' calendars never
/// took in); another day taken out without telling anyone tells no one. Refused, the occurrence
/// stays on the server, it's said, and it isn't deleted the quiet way instead: nobody hears of it
/// twice, nor without being told.
#[test]
fn an_occurrence_cancelled_here_is_cancelled_by_the_server() {
    for grommunio in [crate::fakes::fake_ews::Grommunio::default(), crate::fakes::fake_ews::Grommunio::all()] {
        for refuse in [false, true] {
            let mut d = Data { grommunio: grommunio.clone(), ..Default::default() };
            d.folder("Inbox", None, Some("inbox"), "IPF.Note");
            let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
            d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
            d.pim.push(("E1".into(), cal, standup()));
            if refuse {
                d.undeletable.push("E1:occ3".into());
            }
            let server = serve(d);
            let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
            let third = quatrelle_jmap::utc_date("2026-10-19T09:00:00Z").unwrap();
            let fourth = third + 7 * 86_400;
            let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
            let mut pim = Pim { events: first.events.clone(), cancel_occurrences: vec![("standup-2".into(), third)], ..Default::default() };
            for e in pim.events.iter_mut().filter(|e| e.event.uid == "standup-2") {
                e.event.exdates.extend([third, fourth]);
                e.dirty = true;
            }
            let second = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
            let master = second.events.iter().find(|e| e.event.uid == "standup-2").map(|e| e.event.exdates.clone()).unwrap();
            let mut sent = server.data.lock().unwrap().cancellations.clone();
            sent.sort();
            let quiet = ("E1:occ4".to_string(), "SendToNone".to_string());
            if refuse {
                assert_eq!(sent, [quiet], "{grommunio:?}: the refused one not deleted another way");
                assert_eq!(second.errors.len(), 1, "{:?}", second.errors);
                assert!(second.errors[0].contains("couldn't be cancelled on the server; it stays"), "{:?}", second.errors);
                assert_eq!(master, [fourth], "{grommunio:?}: the occurrence stays on the server");
            } else {
                assert!(second.errors.is_empty(), "{:?}", second.errors);
                assert_eq!(sent, [("E1:occ3".to_string(), "SendToAllAndSaveCopy".to_string()), quiet], "{grommunio:?}");
                let mut out = master.clone();
                out.sort_unstable();
                assert_eq!(out, [third, fourth]);
            }
        }
    }
}
