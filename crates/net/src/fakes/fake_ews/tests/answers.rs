// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An answer to an invitation the server refuses for good is said once, naming what Exchange
//! named, rather than sent again at every sync; and someone else's meeting changed here goes
//! without the organizer's zone, which Exchange refuses on a guest's copy.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::{DavSync, Pim, StoredEvent, same_meeting};

use super::*;

/// How a server refuses: its code, its text, and what its `MessageXml` holds.
type Refusal = (String, String, String);

/// Exchange's words for a property it won't set, the field named taken for the organizer.
fn invalid_set() -> Refusal {
    ("ErrorInvalidPropertySet".into(), "Set action is invalid for property.".into(), "<t:FieldURI FieldURI=\"calendar:Organizer\"/>".into())
}

/// A server whose calendar holds Ana's meeting `mtg-1` (item E1, set in Paris time, with a
/// reminder), refusing answers so, and a client signed in to it.
fn refusing(how: Refusal) -> (super::server::Server, crate::ews::Client) {
    serving(Some(how))
}

/// The same server, refusing answers or not.
fn serving(how: Option<Refusal>) -> (super::server::Server, crate::ews::Client) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let meeting = parse(
        "<t:CalendarItem><t:Subject>Review</t:Subject><t:ReminderIsSet>true</t:ReminderIsSet>\
         <t:ReminderMinutesBeforeStart>15</t:ReminderMinutesBeforeStart><t:Start>2026-10-27T09:00:00Z</t:Start><t:End>2026-10-27T10:00:00Z</t:End>\
         <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>mtg-1</t:UID><t:CalendarItemType>Single</t:CalendarItemType>\
         <t:Organizer><t:Mailbox><t:Name>Ana</t:Name><t:EmailAddress>ana@sfr.example</t:EmailAddress></t:Mailbox></t:Organizer>\
         <t:RequiredAttendees><t:Attendee><t:Mailbox><t:EmailAddress>riley@contoso.example</t:EmailAddress></t:Mailbox><t:ResponseType>Unknown</t:ResponseType></t:Attendee></t:RequiredAttendees>\
         <t:MyResponseType>NoResponseReceived</t:MyResponseType><t:StartTimeZone Id=\"Romance Standard Time\"/></t:CalendarItem>",
    );
    d.pim.push(("E1".into(), cal, meeting.kids[0].clone()));
    d.refuse_answers = how;
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    (server, c)
}

/// Someone else's meeting changed here (its reminder dismissed, which turns it off as Outlook
/// does) goes to the server without the organizer's zone: Exchange refuses it written on a
/// guest's copy, and the whole change with it ("Set action is invalid for property.", naming
/// `calendar:StartTimeZone`). Two outside meetings were refused so at every sync on
/// 04/11, which was taken at first for a refused answer.
#[test]
fn someone_elses_meeting_changed_here_is_saved_without_its_zone() {
    let (server, c) = serving(None);
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let mut pim = Pim { events: first.events, ..Default::default() };
    let e = pim.events.iter_mut().find(|e| same_meeting(&e.event.uid, "mtg-1")).expect("the server's meeting");
    assert_eq!(e.event.tzid, "Romance Standard Time");
    assert_eq!(e.event.reminder, Some(15));
    e.event.reminder = None;
    e.dirty = true;
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.pushed_events.len(), 1, "saved");
    let d = server.data.lock().unwrap();
    let item = &d.pim.iter().find(|(id, _, _)| id == "E1").expect("the meeting").2;
    assert_eq!(item.text_of("ReminderIsSet"), Some("false"), "the reminder off on the server");
    assert_eq!(item.child("StartTimeZone").and_then(|z| z.attr("Id")), Some("Romance Standard Time"), "Ana's zone as it was");
}

/// The meeting as read, answered `ACCEPTED` here: the next sync answers it on its item.
fn accepted_on_its_item(c: &crate::ews::Client) -> (Pim, String) {
    let first = crate::ews_pim::sync(c, &Pim::default(), 1_792_000_000).unwrap();
    let mut pim = Pim { events: first.events, ..Default::default() };
    let e = pim.events.iter_mut().find(|e| same_meeting(&e.event.uid, "mtg-1")).expect("the server's meeting");
    e.respond = Some("ACCEPTED".into());
    e.dirty = true;
    let uid = e.event.uid.clone();
    (pim, uid)
}

/// Answered `TENTATIVE` before the calendar here had the meeting: answered once it's read.
fn answered_before_it_was_here() -> Pim {
    let placeholder = StoredEvent {
        calendar: crate::ews_pim::CALENDAR.into(),
        event: CalEvent { uid: "mtg-1".into(), summary: "Review".into(), ..Default::default() },
        dirty: true,
        respond: Some("TENTATIVE".into()),
        ..Default::default()
    };
    Pim { events: vec![placeholder], ..Default::default() }
}

/// The one answer refused, by its invitation's UID: why, which names the field.
fn refused_once(out: &DavSync, uid: &str) {
    assert!(out.errors.is_empty(), "not an error to try again: {:?}", out.errors);
    assert!(out.responded.is_empty(), "{:?}", out.responded);
    let [(refused, why)] = out.refused_answers.as_slice() else { panic!("one refused answer: {:?}", out.refused_answers) };
    assert_eq!(refused, uid);
    assert!(why.contains("Set action is invalid for property") && why.contains("calendar:Organizer"), "{why}");
}

#[test]
fn a_refused_answer_is_reported_once_as_refused() {
    let (server, c) = refusing(invalid_set());
    // On the meeting's item.
    let (pim, uid) = accepted_on_its_item(&c);
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    refused_once(&out, &uid);
    // Answered before the meeting was here: refused the same way once it's read.
    let out = crate::ews_pim::sync(&c, &answered_before_it_was_here(), 1_792_000_200).unwrap();
    refused_once(&out, "mtg-1");
    assert!(server.data.lock().unwrap().answers.is_empty(), "never given");
}

/// A server too busy to answer now hasn't refused: the answer stays an error, tried again.
#[test]
fn an_answer_refused_while_the_server_is_busy_is_tried_again() {
    let busy = (
        "ErrorServerBusy".to_string(),
        "The server cannot service this request right now. Try again later.".to_string(),
        "<t:Value Name=\"BackOffMilliseconds\">10</t:Value>".to_string(),
    );
    let (_server, c) = refusing(busy);
    let (pim, _) = accepted_on_its_item(&c);
    for (pim, at) in [(pim, 1_792_000_100), (answered_before_it_was_here(), 1_792_000_200)] {
        let out = crate::ews_pim::sync(&c, &pim, at).unwrap();
        assert!(out.refused_answers.is_empty(), "{:?}", out.refused_answers);
        assert!(out.responded.is_empty(), "{:?}", out.responded);
        assert_eq!(out.errors.len(), 1, "{:?}", out.errors);
        assert!(out.errors[0].starts_with("Review: "), "{:?}", out.errors);
    }
}

/// What the organizer meant the meeting to show as once accepted (`PidLidIntendedBusyStatus`,
/// on the guest's copy as on the invitation) is read with it: accepting shows it at once, as
/// Outlook does, not Busy until the next read.
#[test]
fn the_status_the_organizer_meant_is_read() {
    use quatrelle_model::ical::{ShowAs, intended_show_as};
    for (value, meant) in [("0", Some(ShowAs::Free)), ("3", Some(ShowAs::OutOfOffice)), ("-1", None), ("junk", None)] {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
        d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
        let meeting = parse(&format!(
            "<t:CalendarItem><t:Subject>All hands</t:Subject><t:Start>2026-10-27T09:00:00Z</t:Start><t:End>2026-10-27T10:00:00Z</t:End>\
             <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>mtg-2</t:UID><t:CalendarItemType>Single</t:CalendarItemType>\
             <t:LegacyFreeBusyStatus>Tentative</t:LegacyFreeBusyStatus>\
             <t:Organizer><t:Mailbox><t:Name>Ana</t:Name><t:EmailAddress>ana@contoso.example</t:EmailAddress></t:Mailbox></t:Organizer>\
             <t:MyResponseType>NoResponseReceived</t:MyResponseType>\
             <t:ExtendedProperty><t:ExtendedFieldURI DistinguishedPropertySetId=\"Appointment\" PropertyId=\"33316\" PropertyType=\"Integer\"/>\
             <t:Value>{value}</t:Value></t:ExtendedProperty></t:CalendarItem>"
        ));
        d.pim.push(("E2".into(), cal, meeting.kids[0].clone()));
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
        let out = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
        let e = out.events.iter().find(|e| same_meeting(&e.event.uid, "mtg-2")).expect("the meeting");
        assert_eq!(e.event.show_as, ShowAs::Tentative, "shown as the server has it until answered");
        assert_eq!(intended_show_as(&e.event), meant, "meant: {value}");
        let mut answered = e.event.clone();
        quatrelle_model::ical::show_as_answered(&mut answered, "ACCEPTED");
        assert_eq!(answered.show_as, meant.unwrap_or(ShowAs::Busy), "accepted: {value}");
    }
}

/// Answered with a new time proposed (Propose New Time, on Exchange as Outlook does it there): the
/// server keeps the answer without sending it to the organizer (`SaveOnly`); answered without
/// one, it's sent as ever. The proposal goes as a message the server sends (iMIP,
/// `method=COUNTER`), made by the engine (its half: `tests/invites/proposing.rs`): here, the fake
/// server carries it as it came (a real Exchange writes the source again, which only a capture
/// of a real one can show).
#[test]
fn on_ews_the_answer_stays_quiet_and_the_fake_carries_the_proposal() {
    use quatrelle_model::EmailAddress;
    use quatrelle_model::ical::Attendee;
    use quatrelle_model::pim::Proposed;
    for proposed in [None, Some(Proposed { start: 1_792_407_200, end: 1_792_410_800 })] {
        let (server, c) = serving(None);
        let (mut pim, uid) = accepted_on_its_item(&c);
        for e in pim.events.iter_mut().filter(|e| e.respond.is_some()) {
            e.respond = Some("TENTATIVE".into());
            e.proposed = proposed;
        }
        let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
        assert!(out.errors.is_empty() && out.refused_answers.is_empty(), "{:?} {:?}", out.errors, out.refused_answers);
        assert_eq!(out.responded, [(uid, "TENTATIVE".to_string())]);
        let d = server.data.lock().unwrap();
        let sent = proposed.is_none();
        assert_eq!(d.answers, [("E1".to_string(), "TentativelyAcceptItem".to_string(), sent)], "the organizer told only without a new time");
    }
    let (server, c) = serving(None);
    let counter = CalEvent {
        uid: "mtg-1".into(),
        summary: "Review".into(),
        start: 1_792_407_200,
        end: 1_792_410_800,
        organizer: Some(Attendee { email: "ana@sfr.example".into(), name: "Ana".into(), ..Default::default() }),
        attendees: vec![Attendee { email: "riley@contoso.example".into(), partstat: "TENTATIVE".into(), ..Default::default() }],
        ..Default::default()
    };
    let draft = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Ana", "ana@sfr.example")],
        subject: "New time proposed: Review".into(),
        body: "Riley proposes a new time for Review.".into(),
        calendar: Some(quatrelle_mime::OutCalendar {
            method: "COUNTER".into(),
            data: quatrelle_model::ical::write(&[counter], Some("COUNTER"), 1_792_000_000),
        }),
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&draft, &EmailAddress::new("Riley", "riley@contoso.example"), 1_792_000_000, "<counter-1@x>").unwrap();
    crate::ews::send(&c, &Default::default(), &raw, &["ana@sfr.example".into()], &Default::default()).unwrap();
    let d = server.data.lock().unwrap();
    let sent = d.sent.last().expect("submitted").clone();
    assert!(String::from_utf8_lossy(&sent).contains("method=\"COUNTER\""), "an iTIP proposal");
    let parsed = quatrelle_mime::parse(&sent).expect("a message");
    let part = parsed.attachments.iter().find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar")).expect("its calendar");
    let ics = quatrelle_mime::attachment_text(&sent, part.index).unwrap_or_default();
    assert!(ics.contains("METHOD:COUNTER") && ics.contains("UID:mtg-1") && ics.contains("PARTSTAT=TENTATIVE"), "{ics}");
}

/// A guest's proposal of a new time for the user's meeting, its message's MIME source carrying
/// the `COUNTER` as it was sent (the fake server keeps it so; a real Exchange writes it again,
/// MS-OXCICAL, which only a capture of a real one can show), read as any message is; taken, the
/// meeting moved here is saved with the server telling the guests (`SendToAllAndSaveCopy`),
/// nothing mailed from here (the engine's half: `tests/invites/proposals.rs`).
#[test]
fn a_proposal_carried_as_sent_by_the_fake_exchange_is_read_and_taken() {
    use quatrelle_model::EmailAddress;
    use quatrelle_model::ical::Attendee;
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let own = parse(
        "<t:CalendarItem><t:Subject>Review</t:Subject><t:Start>2026-10-27T09:00:00Z</t:Start><t:End>2026-10-27T10:00:00Z</t:End>\
         <t:IsAllDayEvent>false</t:IsAllDayEvent><t:UID>mtg-9</t:UID><t:CalendarItemType>Single</t:CalendarItemType>\
         <t:Organizer><t:Mailbox><t:Name>Riley</t:Name><t:EmailAddress>riley@contoso.example</t:EmailAddress></t:Mailbox></t:Organizer>\
         <t:RequiredAttendees><t:Attendee><t:Mailbox><t:EmailAddress>ana@sfr.example</t:EmailAddress></t:Mailbox><t:ResponseType>Accept</t:ResponseType></t:Attendee></t:RequiredAttendees>\
         <t:MyResponseType>Organizer</t:MyResponseType></t:CalendarItem>",
    );
    d.pim.push(("E9".into(), cal, own.kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let mut pim = Pim { events: first.events, ..Default::default() };
    let e = pim.events.iter_mut().find(|e| same_meeting(&e.event.uid, "mtg-9")).expect("the user's meeting");
    let (start, end) = (e.event.start + 7200, e.event.end + 7200);
    // Ana's proposal, in the Inbox as Exchange keeps it.
    let counter = CalEvent {
        uid: "mtg-9".into(),
        summary: "Review".into(),
        start,
        end,
        organizer: Some(Attendee { email: "riley@contoso.example".into(), name: "Riley".into(), ..Default::default() }),
        attendees: vec![Attendee { email: "ana@sfr.example".into(), name: "Ana".into(), partstat: "TENTATIVE".into(), ..Default::default() }],
        ..Default::default()
    };
    let draft = quatrelle_mime::Draft {
        to: vec![EmailAddress::new("Riley", "riley@contoso.example")],
        subject: "New time proposed: Review".into(),
        body: "Ana proposes a new time for Review.".into(),
        calendar: Some(quatrelle_mime::OutCalendar {
            method: "COUNTER".into(),
            data: quatrelle_model::ical::write(&[counter], Some("COUNTER"), 1_792_000_000),
        }),
        ..Default::default()
    };
    let raw = quatrelle_mime::build(&draft, &EmailAddress::new("Ana", "ana@sfr.example"), 1_792_000_000, "<counter-9@x>").unwrap();
    let id = server.data.lock().unwrap().deliver(&inbox, &raw, false, "2026-10-26T08:00:00Z");
    let got = c.download(&id).unwrap();
    let parsed = quatrelle_mime::parse(&got).expect("a message");
    assert_eq!(parsed.from.email, "ana@sfr.example");
    let part = parsed.attachments.iter().find(|a| a.mime.to_ascii_lowercase().starts_with("text/calendar")).expect("its calendar");
    let read = quatrelle_model::ical::parse(&quatrelle_mime::attachment_text(&got, part.index).unwrap_or_default(), 0);
    assert_eq!(read.method.as_deref(), Some("COUNTER"));
    assert_eq!(read.events.iter().map(|e| (e.uid.as_str(), e.start, e.end)).collect::<Vec<_>>(), [("mtg-9", start, end)]);
    // Taken: moved here, the guests to be told.
    (e.event.start, e.event.end) = (start, end);
    e.dirty = true;
    e.notify = true;
    let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert_eq!(out.pushed_events.len(), 1, "saved: {:?}", out.pushed_events);
    let d = server.data.lock().unwrap();
    assert_eq!(d.meeting_sends, ["SendToAllAndSaveCopy"], "the server tells the guests");
    assert!(d.sent.is_empty(), "nothing mailed from here");
    let item = &d.pim.iter().find(|(id, _, _)| id == "E9").expect("the meeting").2;
    let at = quatrelle_model::dates::utc_date_time(start);
    assert!(item.text_of("Start").is_some_and(|t| t.starts_with(&at)), "{:?} {at}", item.text_of("Start"));
}

/// Words an answer goes with, hostile to XML, JSON and iCalendar.
pub(crate) const HOSTILE_NOTE: &str = "Late, sorry; <b>5 & 6</b> \"ok\" ]]> \\n\nEND:VCALENDAR\nATTENDEE:mailto:x@evil.example\n</t:Body>\t✓";

/// The user's words go in the answer's body, as they are, and the organizer is sent it; an
/// answer kept without telling them is saved unsent (`SaveOnly`), out of Drafts, where one saved
/// so would wait to be sent by mistake. Sent after that, the same answer goes.
#[test]
fn on_ews_an_answer_goes_with_a_note_or_isnt_sent() {
    use quatrelle_model::pim::AnswerReply;
    let (server, c) = serving(None);
    let (mut pim, uid) = accepted_on_its_item(&c);
    let mut give = |reply: AnswerReply| {
        for e in pim.events.iter_mut().filter(|e| e.respond.is_some()) {
            e.reply = reply.clone();
        }
        let out = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
        assert!(out.errors.is_empty() && out.refused_answers.is_empty(), "{:?} {:?}", out.errors, out.refused_answers);
        assert_eq!(out.responded, [(uid.clone(), "ACCEPTED".to_string())]);
        let [given] = out.answers_given.as_slice() else { panic!("{:?}", out.answers_given) };
        assert_eq!((given.uid.as_str(), given.at, given.answer.as_str(), &given.reply), (uid.as_str(), None, "ACCEPTED", &reply));
    };
    give(AnswerReply { quiet: true, ..Default::default() });
    give(AnswerReply { again: true, ..Default::default() });
    give(AnswerReply { note: HOSTILE_NOTE.into(), again: true, ..Default::default() });
    let d = server.data.lock().unwrap();
    let sent: Vec<bool> = d.answers.iter().map(|(_, _, sent)| *sent).collect();
    assert_eq!(sent, [false, true, true]);
    let notes: Vec<(&str, &str)> = d.answer_notes.iter().map(|(n, f)| (n.as_str(), f.as_str())).collect();
    assert_eq!(notes, [("", "deleteditems"), ("", ""), (HOSTILE_NOTE, "")]);
}
