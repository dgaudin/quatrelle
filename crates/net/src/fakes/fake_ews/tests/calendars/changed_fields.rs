// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A change made here to an appointment goes as what changed alone: every field went, its rule and
//! times too, which Exchange keeps for itself on some items ("Set action is invalid for
//! property."), and the change was refused at every sync (issue #312).

use quatrelle_model::pim::Pim;

use super::*;

/// A calendar and an empty mailbox around it.
fn calendar() -> (Data, String) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let cal = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    (d, cal)
}

/// A change made here to a meeting someone else organizes goes as what changed alone. One the
/// server still won't take is said once, naming the field, and given up: the server's copy is
/// read again in its place.
#[test]
fn a_change_goes_as_what_changed_and_one_refused_is_settled() {
    let (mut d, cal) = calendar();
    let series = parse(
        "<t:CalendarItem><t:ItemId Id=\"S3\"/><t:Subject>1-2-1</t:Subject><t:UID>one-1</t:UID>\
         <t:Start>2026-10-05T09:00:00Z</t:Start><t:End>2026-10-05T09:30:00Z</t:End>\
         <t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:MyResponseType>Accept</t:MyResponseType>\
         <t:LegacyFreeBusyStatus>Busy</t:LegacyFreeBusyStatus>\
         <t:Organizer><t:Mailbox><t:EmailAddress>ana@contoso.example</t:EmailAddress></t:Mailbox></t:Organizer>\
         <t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>Monday</t:DaysOfWeek></t:WeeklyRecurrence>\
         <t:NoEndRecurrence><t:StartDate>2026-10-05Z</t:StartDate></t:NoEndRecurrence></t:Recurrence></t:CalendarItem>",
    );
    d.pim.push(("S3".into(), cal, series.kids[0].clone()));
    // As Exchange may on a meeting organized by someone else: its rule and time are theirs.
    d.unsettable = vec!["calendar:Recurrence".into(), "calendar:Start".into()];
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let read = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let mut pim = Pim { events: read.events.clone(), ..Default::default() };
    let one = pim.events.iter_mut().find(|e| e.event.uid.starts_with("one-1")).expect("the series");
    quatrelle_model::ical::set_reminder(&mut one.event, Some(10));
    one.dirty = true;

    // A reminder set here: the reminder goes, and nothing else.
    let sync = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_events.len(), 1);
    assert_eq!(server.data.lock().unwrap().appointment_changes, [["item:ReminderIsSet", "item:ReminderMinutesBeforeStart"]]);

    // Moved here, where the server won't move it: said once, naming the field; given up.
    let one = pim.events.iter_mut().find(|e| e.event.uid.starts_with("one-1")).expect("the series");
    let uid = one.event.uid.clone();
    one.event.start += 3600;
    one.event.end += 3600;
    let refused = quatrelle_model::pim::RefusedChange::of(one);
    let sync = crate::ews_pim::sync(&c, &pim, 1_792_000_200).unwrap();
    assert_eq!(sync.refused_changes, [refused]);
    assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
    let said = &sync.errors[0];
    assert!(said.starts_with("1-2-1: ") && said.contains("calendar:Start") && said.ends_with("the server's copy is kept"), "{said}");
    assert!(sync.pushed_events.is_empty());
    let theirs = sync.events.iter().find(|e| e.event.uid == uid).expect("the server's copy, read again");
    assert_eq!(theirs.event.start, quatrelle_jmap::utc_date("2026-10-05T09:00:00Z").unwrap());
}

/// A changed occurrence of a series that came with the series' rule (an invitation for one
/// occurrence may carry it) is changed without it: the server refuses a rule set on an
/// occurrence (grommunio says so), and the change was refused at every sync.
#[test]
fn a_changed_occurrence_is_changed_without_a_rule() {
    let (mut d, cal) = calendar();
    let moved = parse(
        "<t:CalendarItem><t:ItemId Id=\"X1\"/><t:Subject>Weekly review, Tuesday</t:Subject><t:UID>weekly-1</t:UID>\
         <t:Start>2026-10-13T14:00:00Z</t:Start><t:End>2026-10-13T15:00:00Z</t:End>\
         <t:OriginalStart>2026-10-12T09:00:00Z</t:OriginalStart><t:CalendarItemType>Exception</t:CalendarItemType></t:CalendarItem>",
    );
    d.pim.push(("X1".into(), cal, moved.kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let t = |s: &str| quatrelle_jmap::utc_date(s).unwrap();
    let event = quatrelle_model::ical::CalEvent {
        uid: "weekly-1".into(),
        summary: "Weekly review, Tuesday afternoon".into(),
        start: t("2026-10-13T14:00:00Z"),
        end: t("2026-10-13T15:00:00Z"),
        recurrence_id: Some(t("2026-10-12T09:00:00Z")),
        rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
        ..Default::default()
    };
    let part =
        quatrelle_model::pim::StoredEvent { calendar: crate::ews_pim::CALENDAR.into(), href: "X1".into(), event, dirty: true, ..Default::default() };
    let sync = crate::ews_pim::sync(&c, &Pim { events: vec![part], ..Default::default() }, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_events.len(), 1);
    let changes = server.data.lock().unwrap().appointment_changes.clone();
    assert!(!changes.iter().flatten().any(|f| f == "calendar:Recurrence"), "{changes:?}");
}
