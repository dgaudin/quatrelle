// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests of the EWS calendar and contact items, both ways.

use super::events::{recurrence_json, recurrence_xml};
use super::*;
use crate::ews::parse;

#[test]
fn recurrences_both_ways() {
    let start = quatrelle_jmap::utc_date("2026-10-05T09:00:00Z").unwrap_or(0);
    for rule in [
        "FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2;UNTIL=20261231T235959Z",
        "FREQ=MONTHLY;BYDAY=-1FR;COUNT=6",
        "FREQ=YEARLY;BYMONTH=3;BYMONTHDAY=14",
        "FREQ=DAILY",
    ] {
        let xml = recurrence_xml(rule, start).unwrap();
        let el = parse(&xml);
        let back = el.find("Recurrence").and_then(recurrence_json).as_ref().and_then(rrule_of).unwrap();
        assert_eq!(back, rule, "{xml}");
    }
    assert!(recurrence_xml("FREQ=HOURLY", start).is_none());
    let junk = parse("<t:Recurrence><t:WeeklyRecurrence><t:Interval>x</t:Interval></t:WeeklyRecurrence></t:Recurrence>");
    assert!(junk.find("Recurrence").and_then(recurrence_json).is_some(), "a bad number falls back");
}

/// A relative pattern whose `DaysOfWeek` EWS names by one word (`Day`, `Weekday`, `WeekendDay` —
/// there it is a single value, not a list) is read as the set of days it stands for, and written
/// back as that word; and a relative pattern with no day at all keeps at least its first
/// occurrence (it was read as `BYDAY=;BYSETPOS=2`, which matches nothing, and the series
/// disappeared).
#[test]
fn a_relative_pattern_ews_names_as_one_word_is_a_set_of_days() {
    let at = |s: &str| quatrelle_jmap::utc_date(s).unwrap();
    let item = |days: &str, index: &str| {
        format!(
            "<t:CalendarItem><t:ItemId Id=\"S1\"/><t:Subject>Pay</t:Subject>\
             <t:Start>2026-11-03T09:00:00Z</t:Start><t:End>2026-11-03T10:00:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>\
             <t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:UID>pay</t:UID>\
             <t:Recurrence><t:RelativeMonthlyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>{days}</t:DaysOfWeek><t:DayOfWeekIndex>{index}</t:DayOfWeekIndex></t:RelativeMonthlyRecurrence>\
             <t:NoEndRecurrence><t:StartDate>2026-11-03</t:StartDate></t:NoEndRecurrence></t:Recurrence></t:CalendarItem>"
        )
    };
    let read = |days: &str, index: &str| event_of(parse(&item(days, index)).find("CalendarItem").unwrap()).unwrap();
    // "Weekday", the second: BYDAY=MO,TU,WE,TH,FR;BYSETPOS=2, and from Tuesday 3/11/2026 9 h the
    // 3/11, the 2/12 and the 4/1/2027.
    let e = read("Weekday", "Second");
    assert_eq!(e.rrule.as_deref(), Some("FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=2"), "{:?}", e.rrule);
    assert_eq!(
        quatrelle_model::ical::starts(&e, at("2027-02-01T00:00:00Z")).into_iter().take(3).collect::<Vec<_>>(),
        [at("2026-11-03T09:00:00Z"), at("2026-12-02T09:00:00Z"), at("2027-01-04T09:00:00Z")]
    );
    // No day at all: the series keeps at least its first occurrence.
    let e = read("", "Second");
    assert!(!quatrelle_model::ical::starts(&e, at("2027-02-01T00:00:00Z")).is_empty(), "{:?}", e.rrule);
    // Each set is written back as EWS's one word, and reads back as the same rule.
    for (word, rule) in [
        ("Day", "FREQ=MONTHLY;BYDAY=SU,MO,TU,WE,TH,FR,SA;BYSETPOS=2"),
        ("Weekday", "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=2"),
        ("WeekendDay", "FREQ=MONTHLY;BYDAY=SA,SU;BYSETPOS=2"),
    ] {
        let e = read(word, "Second");
        assert_eq!(e.rrule.as_deref(), Some(rule), "{word}");
        let xml = recurrence_xml(e.rrule.as_deref().unwrap(), at("2026-11-03T09:00:00Z")).unwrap();
        assert!(xml.contains(&format!("<t:DaysOfWeek>{word}</t:DaysOfWeek>")), "{word}: {xml}");
        let back = parse(&xml).find("Recurrence").and_then(recurrence_json).as_ref().and_then(rrule_of).unwrap();
        assert_eq!(back, rule, "{word}: {xml}");
    }
}

/// A rule from a calendar file, with an end that is no date: no end is sent, and nothing of the
/// rule's own text reaches the request.
#[test]
fn a_rule_whose_end_is_no_date_is_sent_without_one() {
    let start = quatrelle_jmap::utc_date("2026-10-05T09:00:00Z").unwrap_or(0);
    for until in ["€€€", "2026é231", "<t:x/>2", "2026-12-31"] {
        let xml = recurrence_xml(&format!("FREQ=DAILY;UNTIL={until}"), start).unwrap();
        assert!(xml.contains("<t:NoEndRecurrence>") && !xml.contains("EndDate"), "{until}: {xml}");
    }
}

proptest::proptest! {
    /// Any rule at all is read without a panic, and an end date sent is a date.
    #[test]
    fn any_rule_is_read(rule in "\\PC{0,60}", until in "\\PC{0,12}", start in -4_000_000_000i64..8_000_000_000i64) {
        for rule in [rule.clone(), format!("FREQ=WEEKLY;UNTIL={until}"), format!("FREQ=MONTHLY;BYDAY={until};UNTIL={rule}")] {
            if let Some(r) = recurrence_of(&rule, start)
                && let Some(end) = r["range"]["endDate"].as_str()
            {
                proptest::prop_assert!(end.len() == 10 && end.bytes().all(|b| b.is_ascii_digit() || b == b'-'), "{end}");
            }
            let _ = recurrence_xml(&rule, start);
        }
    }
}

#[test]
fn contacts_both_ways() {
    let card = Card {
        uid: "x".into(),
        name: "Ana Exemple".into(),
        given: "Ana".into(),
        family: "Lima".into(),
        emails: vec![Typed { value: "ana@contoso.example".into(), kind: String::new() }],
        // Issue #1: each number keeps what it is, two of a kind too.
        phones: vec![
            Typed { value: "+1 555 0101".into(), kind: "work".into() },
            Typed { value: "+1 555 0102".into(), kind: "work".into() },
            Typed { value: "+1 555 0103".into(), kind: "home".into() },
            Typed { value: "+1 555 0100".into(), kind: "cell".into() },
            Typed { value: "+1 555 0104".into(), kind: "fax".into() },
        ],
        org: "Contoso & Co".into(),
        title: "Producer".into(),
        note: "Met at the fair".into(),
        addresses: vec![
            PostalAddress {
                kind: "work".into(),
                street: "An street 1".into(),
                city: "Brussel".into(),
                postcode: "1000".into(),
                country: "Belgium".into(),
                ..Default::default()
            },
            PostalAddress { kind: "home".into(), street: "Rue Haute 9".into(), city: "Gent".into(), ..Default::default() },
        ],
        birthday: "1990-07-12".into(),
        ..Card::default()
    };
    let xml = contact_xml(&card).replace("<t:Contact>", "<t:Contact><t:ItemId Id=\"C1\" ChangeKey=\"k\"/>");
    // In the schema's order: addresses between emails and phones, the birthday after phones.
    let at = |s: &str| xml.find(s).unwrap();
    assert!(at("<t:EmailAddresses>") < at("<t:PhysicalAddresses>") && at("<t:PhysicalAddresses>") < at("<t:PhoneNumbers>"));
    assert!(at("<t:PhoneNumbers>") < at("<t:Birthday>") && at("<t:Birthday>") < at("<t:JobTitle>"));
    assert!(xml.contains("<t:Entry Key=\"BusinessPhone2\">+1 555 0102</t:Entry>"));
    let back = card_of(parse(&xml).find("Contact").unwrap()).unwrap();
    assert_eq!(
        (back.name.as_str(), back.org.as_str(), back.note.as_str(), back.uid.as_str()),
        ("Ana Exemple", "Contoso & Co", "Met at the fair", "C1")
    );
    assert_eq!(back.phones, card.phones);
    assert_eq!(back.emails, card.emails);
    assert_eq!(back.addresses, card.addresses);
    assert_eq!(back.birthday, "1990-07-12");
    // Exchange's own: a birthday kept as the start of that day in Brussels, in UTC.
    let theirs = "<t:Contact><t:ItemId Id=\"C2\"/><t:Birthday>1990-07-11T22:00:00Z</t:Birthday></t:Contact>";
    assert_eq!(card_of(parse(theirs).find("Contact").unwrap()).unwrap().birthday, "1990-07-12");
}

/// A contact's whole name goes to Exchange: its middle name and suffix in their fields, its
/// prefix as the property Outlook keeps it in (EWS has no field to set it), and comes back: the
/// prefix from the complete name Exchange makes.
#[test]
fn a_contacts_whole_name_goes_to_exchange_and_comes_back() {
    let mut card = Card { uid: "x".into(), name: "Dr. Zoe Marie Park Jr.".into(), given: "Zoe".into(), family: "Park".into(), ..Card::default() };
    card.set_name_extras("Marie", "Dr.", "Jr.");
    let xml = contact_xml(&card);
    assert!(xml.contains("<t:MiddleName>Marie</t:MiddleName>") && xml.contains("<t:Generation>Jr.</t:Generation>"), "{xml}");
    assert!(xml.contains("PropertyTag=\"0x3A45\"") && xml.contains("<t:Value>Dr.</t:Value>"), "{xml}");
    assert!(xml.find("<t:ExtendedProperty>") < xml.find("<t:DisplayName>"), "after the body, before the name's fields");
    // What the server gives back for it.
    let theirs = xml
        .replace("<t:Contact>", "<t:Contact><t:ItemId Id=\"C1\" ChangeKey=\"k\"/>")
        .replace("</t:Contact>", "<t:CompleteName><t:Title>Dr.</t:Title><t:FirstName>Zoe</t:FirstName></t:CompleteName></t:Contact>");
    let back = card_of(parse(&theirs).find("Contact").unwrap()).unwrap();
    assert_eq!((back.given.as_str(), back.family.as_str(), back.name_rest.as_str()), ("Zoe", "Park", "Marie;Dr.;Jr."));
    // A contact with a plain name writes nothing more.
    let plain = contact_xml(&Card { name: "Ana Exemple".into(), given: "Ana".into(), family: "Lima".into(), ..Card::default() });
    assert!(!plain.contains("MiddleName") && !plain.contains("Generation") && !plain.contains("ExtendedProperty"), "{plain}");
}

/// Appointments Exchange keeps as separate items under one series' UID (seen on an Exchange
/// 2016 server, a series expanded into single items): each one is its own event, so a whole
/// set of meetings isn't lost to a shared UID.
#[test]
fn single_items_sharing_a_uid_are_each_their_own() {
    let item = |id: &str, start: &str| {
        event_of(
            parse(&format!(
                "<t:CalendarItem><t:ItemId Id=\"{id}\"/><t:Subject>Comité de sécurité</t:Subject>\
                 <t:Start>{start}</t:Start><t:End>2026-10-23T10:00:00Z</t:End>\
                 <t:CalendarItemType>Single</t:CalendarItemType><t:UID>040000008200E00074C5</t:UID></t:CalendarItem>"
            ))
            .find("CalendarItem")
            .unwrap(),
        )
        .unwrap()
    };
    let a = item("I1", "2026-10-23T08:00:00Z");
    let b = item("I2", "2026-10-30T08:00:00Z");
    assert_ne!(a.uid, b.uid, "two appointments, two identities");
    assert_eq!(a.uid, item("I1", "2026-10-23T08:00:00Z").uid, "and the same one twice is the same");
    // A recurring master keeps the series' UID (its occurrences are worked out from it).
    let master = "<t:CalendarItem><t:ItemId Id=\"M1\"/><t:Subject>Weekly</t:Subject><t:Start>2026-10-02T08:00:00Z</t:Start>\
                  <t:End>2026-10-02T09:00:00Z</t:End><t:CalendarItemType>RecurringMaster</t:CalendarItemType>\
                  <t:UID>040000008200E00074C6</t:UID><t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval>\
                  <t:DaysOfWeek>Friday</t:DaysOfWeek></t:WeeklyRecurrence><t:NoEndRecurrence><t:StartDate>2026-10-02</t:StartDate>\
                  </t:NoEndRecurrence></t:Recurrence></t:CalendarItem>";
    assert_eq!(event_of(parse(master).find("CalendarItem").unwrap()).unwrap().uid, "040000008200E00074C6");
}

/// An appointment's categories come in, and go out between its body and its start (the
/// schema's order); none at all aren't written.
#[test]
fn categories_both_ways() {
    let xml = "<t:CalendarItem><t:ItemId Id=\"E1\"/><t:Subject>Pitch</t:Subject><t:Categories><t:String>Clients</t:String><t:String> </t:String><t:String>Red category</t:String></t:Categories>\
               <t:Start>2026-10-16T10:00:00Z</t:Start><t:End>2026-10-16T11:00:00Z</t:End></t:CalendarItem>";
    let e = event_of(parse(xml).find("CalendarItem").unwrap()).unwrap();
    assert_eq!(e.categories, ["Clients", "Red category"]);
    // Each field carries the URI its property is declared on (`item:` for the item's own,
    // `calendar:` for the appointment's): Exchange refuses the request when one is wrong.
    let names: Vec<&str> = event_fields(&e, "riley@contoso.example").iter().map(|(uri, _)| *uri).collect();
    assert_eq!(
        names.get(..6),
        Some(&["item:Subject", "item:Sensitivity", "item:Body", "item:Categories", "item:ReminderIsSet", "calendar:Start"][..])
    );
    assert!(event_fields(&e, "riley@contoso.example").iter().any(|(_, x)| x.contains("<t:String>Red category</t:String>")));
    let plain = CalEvent { categories: Vec::new(), ..e };
    assert!(event_fields(&plain, "riley@contoso.example").iter().all(|(uri, _)| *uri != "item:Categories"));
}

/// A series set in Paris, read from Exchange, keeps its zone: its 10:00 stays 10:00 once the
/// clocks go back (08:00 UTC in summer, 09:00 in winter; it moved to 09:00 local when series
/// repeated in UTC), and it goes back out with its zone, by the Windows name Exchange knows.
#[test]
fn a_series_keeps_its_zone_across_the_winter_change() {
    let item = |zone: &str| {
        format!(
            "<t:CalendarItem><t:ItemId Id=\"S1\"/><t:Subject>Weekly point</t:Subject>\
             <t:Start>2026-10-19T08:00:00Z</t:Start><t:End>2026-10-19T09:00:00Z</t:End><t:IsAllDayEvent>false</t:IsAllDayEvent>\
             <t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:UID>weekly</t:UID>\
             <t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>Monday</t:DaysOfWeek></t:WeeklyRecurrence>\
             <t:NumberedRecurrence><t:StartDate>2026-10-19</t:StartDate><t:NumberOfOccurrences>3</t:NumberOfOccurrences></t:NumberedRecurrence></t:Recurrence>\
             {zone}</t:CalendarItem>"
        )
    };
    let read = |zone: &str| event_of(parse(&item(zone)).find("CalendarItem").unwrap()).unwrap();
    let e = read("<t:StartTimeZone Id=\"Romance Standard Time\" Name=\"(UTC+01:00) Brussels, Copenhagen, Madrid, Paris\"/>");
    assert_eq!(e.tzid, "Romance Standard Time");
    let at = |s: &str| quatrelle_jmap::utc_date(s).unwrap();
    assert_eq!(
        quatrelle_model::ical::starts(&e, at("2026-11-03T00:00:00Z")),
        [at("2026-10-19T08:00:00Z"), at("2026-10-26T09:00:00Z"), at("2026-11-02T09:00:00Z")],
        "10:00 in Paris each Monday"
    );
    let fields = event_fields(&e, "riley@contoso.example");
    let place = |uri: &str| fields.iter().position(|(u, _)| *u == uri);
    assert!(place("calendar:Recurrence") < place("calendar:StartTimeZone"), "the zone after the pattern, as the schema has it");
    assert!(fields.iter().any(|(_, x)| x == "<t:StartTimeZone Id=\"Romance Standard Time\"/>"));
    // One known by its IANA name (made here) goes out by its Windows one.
    let made_here = CalEvent { tzid: "Europe/Paris".into(), ..e.clone() };
    assert!(event_fields(&made_here, "riley@contoso.example").iter().any(|(_, x)| x == "<t:EndTimeZone Id=\"Romance Standard Time\"/>"));
    // One without a Windows name of its own (Amsterdam) goes out by one keeping its time: without
    // one, the series moved an hour at every change of time. Read back, it repeats at 10:00 there.
    let amsterdam = CalEvent { tzid: "Europe/Amsterdam".into(), ..e.clone() };
    let sent = event_fields(&amsterdam, "riley@contoso.example");
    let zone = sent.iter().find(|(u, _)| *u == "calendar:StartTimeZone").map(|(_, x)| x.clone());
    let zone = zone.unwrap_or_else(|| panic!("no zone went out: {sent:?}"));
    assert_eq!(
        quatrelle_model::ical::starts(&read(&zone), at("2026-11-03T00:00:00Z")),
        [at("2026-10-19T08:00:00Z"), at("2026-10-26T09:00:00Z"), at("2026-11-02T09:00:00Z")],
        "{zone}"
    );
    // No zone, a zone nobody knows, or an all-day event: none goes out, and none is read.
    assert_eq!(read("").tzid, "");
    assert_eq!(read("<t:StartTimeZone Id=\"Nowhere Standard Time\"/>").tzid, "");
    for e in [CalEvent { tzid: String::new(), ..e.clone() }, CalEvent { all_day: true, ..e.clone() }] {
        assert!(event_fields(&e, "riley@contoso.example").iter().all(|(u, _)| !u.ends_with("TimeZone")), "{}", e.tzid);
    }
}

/// The X.500 name comes out of an address book entry id; anything else (too short, another
/// provider, not a name, no end) gives nothing or what's there, never a crash.
#[test]
fn address_book_entry_ids_give_their_x500_name() {
    let mut eid = vec![0u8; 4];
    eid.extend([0xDC, 0xA7, 0x40, 0xC8, 0xC0, 0x42, 0x10, 0x1A, 0xB4, 0xB9, 0x08, 0x00, 0x2B, 0x2F, 0xE1, 0x82]);
    eid.extend([1, 0, 0, 0, 0, 0, 0, 0]);
    let dn = "/o=Contoso/ou=Exchange Administrative Group (FYDIBOHF23SPDLT)/cn=Recipients/cn=ana";
    let mut full = eid.clone();
    full.extend(dn.as_bytes());
    full.push(0);
    full.extend(b"trailing");
    assert_eq!(address_book_dn(&full).as_deref(), Some(dn));
    // No final zero: the name still reads.
    let mut open = eid.clone();
    open.extend(dn.as_bytes());
    assert_eq!(address_book_dn(&open).as_deref(), Some(dn));
    let mut other = full.clone();
    if let Some(b) = other.get_mut(5) {
        *b = 0;
    }
    assert_eq!(address_book_dn(&other), None);
    let mut junk = eid.clone();
    junk.extend([0xFF, 0xFE, 0]);
    assert_eq!(address_book_dn(&junk), None);
    for n in 0..full.len() {
        let _ = address_book_dn(full.get(..n).unwrap_or_default());
    }
    assert_eq!(address_book_dn(&[]), None);
}

/// An on-premises Exchange names the organizer of one's own meeting by an internal (`EX`)
/// address, not read as an address: the meeting is the calendar owner's when their answer is
/// "Organizer" (so dragging it offers the update to its guests), and someone else's otherwise.
#[test]
fn ones_own_meeting_is_known_by_the_answer_organizer() {
    let item = |answer: &str| {
        format!(
            "<t:CalendarItem><t:ItemId Id=\"m1\" ChangeKey=\"c\"/><t:Subject>Weekly</t:Subject><t:UID>u-1</t:UID>\
             <t:Start>2026-10-21T08:00:00Z</t:Start><t:End>2026-10-21T09:00:00Z</t:End><t:CalendarItemType>Single</t:CalendarItemType>\
             <t:Organizer><t:Mailbox><t:Name>Riley Moreno</t:Name><t:EmailAddress>/O=CONTOSO/OU=EXCHANGE ADMINISTRATIVE GROUP/CN=RECIPIENTS/CN=RMORENO</t:EmailAddress>\
             <t:RoutingType>EX</t:RoutingType></t:Mailbox></t:Organizer>\
             <t:RequiredAttendees><t:Attendee><t:Mailbox><t:Name>Ana</t:Name><t:EmailAddress>ana@x.example</t:EmailAddress></t:Mailbox>\
             <t:ResponseType>Unknown</t:ResponseType></t:Attendee></t:RequiredAttendees><t:MyResponseType>{answer}</t:MyResponseType></t:CalendarItem>"
        )
    };
    let doc = parse(&item("Organizer"));
    let it = doc.find("CalendarItem").unwrap();
    let mut e = event_of(it).unwrap();
    assert!(e.organizer.is_none(), "an EX address isn't read as one");
    assert!(e.my_answer.is_empty(), "the owner's own meeting has no answer of theirs");
    own_organizer(&mut e, it, "Riley@Contoso.example");
    let o = e.organizer.unwrap();
    assert_eq!((o.email.as_str(), o.name.as_str()), ("riley@contoso.example", "Riley Moreno"));
    let doc = parse(&item("Accept"));
    let it = doc.find("CalendarItem").unwrap();
    let mut e = event_of(it).unwrap();
    own_organizer(&mut e, it, "riley@contoso.example");
    assert!(e.organizer.is_none(), "someone else's: not made the owner's");
    assert_eq!(e.my_answer, "ACCEPTED", "and it carries the owner's answer");
}

/// Issue #144: a meeting the user organized, with them on its guest list (as Outlook lists the
/// organizer) and that place given no answer (grommunio gives none; `Unknown`), comes accepted for
/// them: it read "No answer yet". Named by an internal (`EX`) address, the owner's place is
/// accepted once they are known as the organizer. The other guests' answers stay.
#[test]
fn the_organizers_own_place_among_the_guests_is_accepted() {
    let xml = |organizer: &str, response: &str| {
        format!(
            "<t:CalendarItem><t:ItemId Id=\"E1\"/><t:Subject>1-2-1</t:Subject><t:UID>one-1</t:UID>\
             <t:Start>2026-10-16T10:00:00Z</t:Start><t:End>2026-10-16T10:30:00Z</t:End>\
             <t:CalendarItemType>RecurringMaster</t:CalendarItemType><t:MyResponseType>Organizer</t:MyResponseType>\
             <t:Organizer><t:Mailbox><t:Name>Riley</t:Name><t:EmailAddress>{organizer}</t:EmailAddress></t:Mailbox></t:Organizer>\
             <t:RequiredAttendees>\
             <t:Attendee><t:Mailbox><t:EmailAddress>Riley@Contoso.example</t:EmailAddress></t:Mailbox>{response}</t:Attendee>\
             <t:Attendee><t:Mailbox><t:EmailAddress>ana@contoso.example</t:EmailAddress></t:Mailbox>{response}</t:Attendee>\
             </t:RequiredAttendees></t:CalendarItem>"
        )
    };
    let answers = |e: &CalEvent| e.attendees.iter().map(|a| a.partstat.clone()).collect::<Vec<_>>();
    for response in ["", "<t:ResponseType>Unknown</t:ResponseType>", "<t:ResponseType>NoResponseReceived</t:ResponseType>"] {
        let doc = parse(&xml("riley@contoso.example", response));
        let e = event_of(doc.find("CalendarItem").unwrap()).unwrap();
        assert_eq!(answers(&e), ["ACCEPTED", "NEEDS-ACTION"], "{response}");
        // By an internal address: known as the organizer by their answer.
        let doc = parse(&xml("/O=CONTOSO/CN=RILEY", response));
        let it = doc.find("CalendarItem").unwrap();
        let mut e = event_of(it).unwrap();
        assert_eq!(answers(&e), ["NEEDS-ACTION", "NEEDS-ACTION"], "{response}: not known yet");
        own_organizer(&mut e, it, "riley@contoso.example");
        assert_eq!(answers(&e), ["ACCEPTED", "NEEDS-ACTION"], "{response}");
    }
}

/// An appointment's version (its sequence number) is read; absent or unreadable is 0.
#[test]
fn an_appointment_carries_its_version() {
    let item = |seq: &str| {
        format!(
            "<t:CalendarItem><t:ItemId Id=\"m1\" ChangeKey=\"c\"/><t:Subject>Weekly</t:Subject><t:UID>u-1</t:UID>\
             <t:Start>2026-10-21T08:00:00Z</t:Start><t:End>2026-10-21T09:00:00Z</t:End><t:CalendarItemType>Single</t:CalendarItemType>{seq}</t:CalendarItem>"
        )
    };
    for (seq, want) in [
        ("<t:AppointmentSequenceNumber> 3 </t:AppointmentSequenceNumber>", 3),
        ("", 0),
        ("<t:AppointmentSequenceNumber>x</t:AppointmentSequenceNumber>", 0),
    ] {
        let doc = parse(&item(seq));
        assert_eq!(event_of(doc.find("CalendarItem").unwrap()).unwrap().sequence, want, "{seq}");
    }
    assert!(APPOINTMENT_FIELDS.contains(&"calendar:AppointmentSequenceNumber"));
}

/// An occurrence listed by its series (one the server didn't give) doesn't take the series'
/// version: an invitation to that occurrence alone, lower than the series, isn't out of date.
#[test]
fn an_occurrence_listed_by_its_series_has_no_version() {
    let doc = parse(
        "<t:CalendarItem><t:ItemId Id=\"m1\" ChangeKey=\"c\"/><t:Subject>Weekly</t:Subject><t:UID>u-1</t:UID>\
         <t:Start>2026-10-21T08:00:00Z</t:Start><t:End>2026-10-21T09:00:00Z</t:End><t:CalendarItemType>RecurringMaster</t:CalendarItemType>\
         <t:AppointmentSequenceNumber>5</t:AppointmentSequenceNumber></t:CalendarItem>",
    );
    let master = event_of(doc.find("CalendarItem").unwrap()).unwrap();
    assert_eq!(master.sequence, 5);
    let o = parse(
        "<t:Occurrence><t:ItemId Id=\"o1\" ChangeKey=\"c\"/><t:Start>2026-10-29T10:00:00Z</t:Start>\
         <t:End>2026-10-29T11:00:00Z</t:End><t:OriginalStart>2026-10-28T08:00:00Z</t:OriginalStart></t:Occurrence>",
    );
    let e = listed_exception(&master, o.find("Occurrence").unwrap()).unwrap();
    assert!(e.recurrence_id.is_some());
    assert_eq!(e.sequence, 0, "the series' version isn't the occurrence's");
}

/// Many items are asked in batches alike, as many as give each connection the same share; the
/// log says what each did.
#[test]
fn batches_share_the_connections_alike() {
    let ids = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<String>>();
    for (n, count) in [(0, 0), (1, 1), (50, 1), (51, 4), (241, 8), (869, 20), (5000, 100)] {
        let ids = ids(n);
        let b = batches(&ids);
        assert_eq!(b.len(), count, "{n} items");
        assert_eq!(b.concat(), ids, "{n} items, whole and in order");
        assert!(b.iter().all(|x| x.len() <= BATCH), "{n} items, at most {BATCH} a batch");
        let (big, small) = (b.iter().map(|x| x.len()).max().unwrap_or(0), b.iter().map(|x| x.len()).min().unwrap_or(0));
        assert!(big - small <= big.div_ceil(2), "{n} items, alike: {big} and {small}");
    }
    let s = |t: f32| Duration::from_secs_f32(t);
    let said = lanes_said(&[vec![s(1.0), s(2.0)], vec![s(10.5)], vec![]], 1);
    assert_eq!(said, "each done in 3.0 s (2), 10.5 s (1), 0.0 s (0) (batches in brackets), the slowest batch in 10.5 s; 1 asked again on the first");
}

/// The Webex id goes in an extended property of Quatrelle's own, right before the appointment's
/// own fields (EWS keeps the schema's order); an event with none writes nothing of it.
#[test]
fn the_webex_id_comes_before_the_appointments_own_fields() {
    let e = CalEvent {
        uid: "w".into(),
        summary: "Review".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        reminder: Some(15),
        webex_id: Some("abc123".into()),
        ..Default::default()
    };
    let fields = event_fields(&e, "riley@contoso.example");
    let names: Vec<&str> = fields.iter().map(|(uri, _)| *uri).collect();
    let at = names.iter().position(|u| *u == events::WEBEX_ID).unwrap();
    assert_eq!(names.get(at.wrapping_sub(1)), Some(&"item:ReminderMinutesBeforeStart"));
    assert_eq!(names.get(at + 1), Some(&"calendar:Start"));
    assert_eq!(fields[at].1, format!("<t:ExtendedProperty>{}<t:Value>abc123</t:Value></t:ExtendedProperty>", events::WEBEX_ID));
    let none = CalEvent { webex_id: None, ..e };
    assert!(event_fields(&none, "riley@contoso.example").iter().all(|(uri, _)| *uri != events::WEBEX_ID));
}

/// The id of a Webex meeting made for an appointment is kept by the server with it: created,
/// read back by a first sync and by a later one, and still there once another field changes.
/// One the server holds that isn't an id reads as none.
#[test]
fn an_appointments_webex_id_round_trips() {
    use quatrelle_model::pim::StoredEvent;
    let (_server, c) = calendar_server();
    let new = StoredEvent {
        calendar: CALENDAR.into(),
        event: CalEvent {
            uid: "w-1".into(),
            summary: "Review".into(),
            start: 1_792_000_000,
            end: 1_792_003_600,
            webex_id: Some("abc_123-X".into()),
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    };
    let first = sync(&c, &Pim { events: vec![new], ..Default::default() }, 1_791_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let made = first.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(made.event.webex_id.as_deref(), Some("abc_123-X"), "read back by the first sync");
    // Another field changed: the id stays, and a later sync (the lighter read) still gives it.
    let mut changed = made.clone();
    changed.event.summary = "Review (moved)".into();
    changed.dirty = true;
    let second = sync(&c, &Pim { events: vec![changed], ..Default::default() }, 1_791_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let again = second.events.iter().find(|e| e.event.summary == "Review (moved)").unwrap();
    assert_eq!(again.event.webex_id.as_deref(), Some("abc_123-X"), "kept when another field changes");
    let third = sync(&c, &Pim { events: second.events.clone(), ..Default::default() }, 1_791_000_200).unwrap();
    assert_eq!(third.events.iter().find(|e| e.event.summary == "Review (moved)").unwrap().event.webex_id.as_deref(), Some("abc_123-X"));
    // An id that isn't one reads as none.
    let bad = |v: &str| {
        let xml = format!(
            "<t:CalendarItem><t:ItemId Id=\"B\"/><t:Subject>S</t:Subject><t:Start>2026-10-16T10:00:00Z</t:Start>\
             <t:ExtendedProperty>{}<t:Value>{v}</t:Value></t:ExtendedProperty></t:CalendarItem>",
            events::WEBEX_ID
        );
        event_of(parse(&xml).find("CalendarItem").unwrap()).unwrap().webex_id
    };
    assert_eq!(bad("a b/c"), None);
    assert_eq!(bad(""), None);
    assert_eq!(bad(" ok-1 ").as_deref(), Some("ok-1"));
}

/// The id of a Teams meeting made for an appointment is kept by the server with it, as the
/// Webex id is: created, read back by a first sync and a later one, kept when another field changes.
#[test]
fn an_appointments_teams_meeting_id_round_trips() {
    use quatrelle_model::pim::StoredEvent;
    let (_server, c) = calendar_server();
    let new = StoredEvent {
        calendar: CALENDAR.into(),
        event: CalEvent {
            uid: "t-1".into(),
            summary: "Review".into(),
            start: 1_792_000_000,
            end: 1_792_003_600,
            teams_meeting_id: Some("abc_123-X=".into()),
            ..Default::default()
        },
        dirty: true,
        ..Default::default()
    };
    let first = sync(&c, &Pim { events: vec![new], ..Default::default() }, 1_791_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let made = first.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(made.event.teams_meeting_id.as_deref(), Some("abc_123-X="), "read back by the first sync");
    let mut changed = made.clone();
    changed.event.summary = "Review (moved)".into();
    changed.dirty = true;
    let second = sync(&c, &Pim { events: vec![changed], ..Default::default() }, 1_791_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let again = second.events.iter().find(|e| e.event.summary == "Review (moved)").unwrap();
    assert_eq!(again.event.teams_meeting_id.as_deref(), Some("abc_123-X="), "kept when another field changes");
    let third = sync(&c, &Pim { events: second.events.clone(), ..Default::default() }, 1_791_000_200).unwrap();
    assert_eq!(third.events.iter().find(|e| e.event.summary == "Review (moved)").unwrap().event.teams_meeting_id.as_deref(), Some("abc_123-X="));
}

/// The fake Exchange with a mailbox's own folders, and a client signed in to it.
fn calendar_server() -> (crate::fakes::fake_ews::Server, Client) {
    use crate::fakes::fake_ews::{DOMAIN, Data, PASSWORD, USER, serve};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let server = serve(d);
    let c = Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    (server, c)
}

/// The properties of Quatrelle's own the server was asked to take off, in order.
fn taken_off(server: &crate::fakes::fake_ews::Server) -> Vec<String> {
    server.data.lock().unwrap().calls.iter().filter(|c| c.starts_with("DeleteItemField ")).cloned().collect()
}

/// F2: a change to an appointment that never had a Teams meeting takes nothing off: the server is
/// never asked to delete a property the appointment doesn't have.
#[test]
fn an_ordinary_change_takes_no_property_off() {
    use quatrelle_model::pim::StoredEvent;
    let (server, c) = calendar_server();
    let plain = CalEvent { uid: "p-1".into(), summary: "Review".into(), start: 1_792_000_000, end: 1_792_003_600, ..Default::default() };
    let new = StoredEvent { calendar: CALENDAR.into(), event: plain, dirty: true, ..Default::default() };
    let first = sync(&c, &Pim { events: vec![new], ..Default::default() }, 1_791_000_000).unwrap();
    let mut changed = first.events.iter().find(|e| e.event.summary == "Review").unwrap().clone();
    changed.event.summary = "Review (moved)".into();
    changed.dirty = true;
    let second = sync(&c, &Pim { events: vec![changed], ..Default::default() }, 1_791_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    assert!(second.events.iter().any(|e| e.event.summary == "Review (moved)"), "changed");
    assert_eq!(taken_off(&server), Vec::<String>::new());
}

/// The Teams id comes right after Webex's, before the appointment's own fields.
#[test]
fn the_teams_property_comes_right_after_webexs() {
    let e = CalEvent {
        uid: "w".into(),
        summary: "Review".into(),
        start: 1_792_000_000,
        end: 1_792_003_600,
        webex_id: Some("abc123".into()),
        teams_meeting_id: Some("tm-1".into()),
        ..Default::default()
    };
    let fields = event_fields(&e, "riley@contoso.example");
    let names: Vec<&str> = fields.iter().map(|(uri, _)| *uri).collect();
    let at = names.iter().position(|u| *u == events::TEAMS_MEETING_ID).unwrap();
    assert_eq!(names.get(at.wrapping_sub(1)), Some(&events::WEBEX_ID));
    assert_eq!(names.get(at + 1), Some(&"calendar:Start"));
    assert_eq!(fields[at].1, format!("<t:ExtendedProperty>{}<t:Value>tm-1</t:Value></t:ExtendedProperty>", events::TEAMS_MEETING_ID));
}

/// F2: the meeting taken out of an organizer's appointment that had one takes its property off,
/// on the server too, once; an appointment without one is sent no deletion of it.
#[test]
fn removing_the_teams_meeting_takes_the_property_off() {
    use quatrelle_model::pim::StoredEvent;
    let delete = format!("<t:DeleteItemField>{}</t:DeleteItemField>", events::TEAMS_MEETING_ID);
    let plain = CalEvent { uid: "t-2".into(), summary: "Review".into(), start: 1_792_000_000, end: 1_792_003_600, ..Default::default() };
    assert!(push::updates(&plain, "riley@contoso.example", true).contains(&delete));
    assert!(!push::updates(&plain, "riley@contoso.example", false).contains(&delete), "never had one");
    let with = CalEvent { teams_meeting_id: Some("tm-1".into()), ..plain.clone() };
    assert!(!push::updates(&with, "riley@contoso.example", false).contains(&delete));
    let (server, c) = calendar_server();
    let new = StoredEvent { calendar: CALENDAR.into(), event: with, dirty: true, ..Default::default() };
    let first = sync(&c, &Pim { events: vec![new], ..Default::default() }, 1_791_000_000).unwrap();
    let made = first.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(made.event.teams_meeting_id.as_deref(), Some("tm-1"));
    assert!(taken_off(&server).is_empty(), "made with it: nothing taken off");
    let mut cleared = made.clone();
    cleared.change_to(CalEvent { teams_meeting_id: None, ..made.event.clone() }, true);
    assert!(cleared.teams_meeting_taken_off && cleared.dirty);
    let second = sync(&c, &Pim { events: vec![cleared], ..Default::default() }, 1_791_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let after = second.events.iter().find(|e| e.event.summary == "Review").unwrap();
    assert_eq!(after.event.teams_meeting_id, None, "taken off");
    assert_eq!(taken_off(&server), ["DeleteItemField TeamsMeetingId"]);
    let third = sync(&c, &Pim { events: second.events.clone(), ..Default::default() }, 1_791_000_200).unwrap();
    assert_eq!(third.events.iter().find(|e| e.event.summary == "Review").unwrap().event.teams_meeting_id, None);
}

/// The user's copy of someone else's meeting keeps its properties: no set, no delete, even when
/// its id is gone from it here.
#[test]
fn a_guests_copy_keeps_its_properties_as_they_are() {
    for (id, taken_off) in [(None, false), (None, true), (Some("tm-1".to_string()), false)] {
        let e = CalEvent {
            uid: "g".into(),
            summary: "Their meeting".into(),
            start: 1_792_000_000,
            end: 1_792_003_600,
            my_answer: "ACCEPTED".into(),
            teams_meeting_id: id,
            ..Default::default()
        };
        let sent = push::updates(&e, "riley@contoso.example", taken_off);
        assert!(!sent.contains("TeamsMeetingId"), "{sent}");
    }
}

#[test]
fn an_implausible_teams_id_from_exchange_is_dropped() {
    let read = |v: &str| {
        let xml = format!(
            "<t:CalendarItem><t:ItemId Id=\"B\"/><t:Subject>S</t:Subject><t:Start>2026-10-16T10:00:00Z</t:Start>\
             <t:ExtendedProperty>{}<t:Value>{v}</t:Value></t:ExtendedProperty></t:CalendarItem>",
            events::TEAMS_MEETING_ID
        );
        event_of(parse(&xml).find("CalendarItem").unwrap()).unwrap().teams_meeting_id
    };
    assert_eq!(read("a b"), None);
    assert_eq!(read(""), None);
    assert_eq!(read(" ok-1 ").as_deref(), Some("ok-1"));
}

/// A change here (a title, say) sends the item's whole sensitivity back: Personal went as Normal
/// and Confidential as Private. Each stays what it is until the lock is taken off.
#[test]
fn an_edit_leaves_an_items_sensitivity_as_it_is() {
    let sent = |fields: Vec<(&'static str, String)>| fields.into_iter().find(|f| f.0 == "item:Sensitivity").map(|f| f.1).unwrap_or_default();
    for (word, private) in [("Normal", false), ("Personal", true), ("Private", true), ("Confidential", true)] {
        let tag = format!("<t:Sensitivity>{word}</t:Sensitivity>");
        let xml = format!(
            "<t:CalendarItem><t:ItemId Id=\"E1\"/><t:Subject>Pitch</t:Subject>{tag}<t:Start>2026-10-16T10:00:00Z</t:Start><t:End>2026-10-16T11:00:00Z</t:End></t:CalendarItem>"
        );
        let mut e = event_of(parse(&xml).find("CalendarItem").unwrap()).unwrap();
        assert_eq!(e.private, private, "{word}");
        assert_eq!(sent(event_fields(&e, "me@studio.example")), tag);
        e.private = false;
        e.private_kind = Default::default();
        assert_eq!(sent(event_fields(&e, "me@studio.example")), "<t:Sensitivity>Normal</t:Sensitivity>", "{word} unlocked");
        let xml = format!("<t:Task><t:ItemId Id=\"T1\"/><t:Subject>Budget</t:Subject>{tag}</t:Task>");
        let t = tasks::task_of(parse(&xml).find("Task").unwrap()).unwrap().task;
        assert_eq!(t.private, private, "task {word}");
        assert_eq!(sent(tasks::task_fields(&t).0), tag);
    }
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
    assert_eq!(event_fields(&plain, "riley@contoso.example"), event_fields(&with, "riley@contoso.example"));
}

/// A change to the user's copy of someone else's meeting (the server keeps the user's answer to
/// it) neither sets nor takes off the organizer's zone and pattern: Exchange refuses the zone
/// written on a guest's copy, and the whole change with it (04/11). The user's own appointments
/// keep both, and every other field goes as before.
#[test]
fn a_change_to_someone_elses_meeting_leaves_its_zone_and_pattern() {
    let start = quatrelle_jmap::utc_date("2026-10-19T08:00:00Z").unwrap_or(0);
    let own = CalEvent {
        uid: "s".into(),
        summary: "Weekly".into(),
        start,
        end: start + 3600,
        tzid: "Europe/Paris".into(),
        rrule: Some("FREQ=WEEKLY;BYDAY=MO;COUNT=3".into()),
        reminder: Some(15),
        ..Default::default()
    };
    let organizers = ["calendar:Recurrence", "calendar:StartTimeZone", "calendar:EndTimeZone"];
    let sent = push::updates(&own, "riley@contoso.example", false);
    for uri in organizers {
        assert!(sent.contains(uri), "{uri}: {sent}");
    }
    let single = CalEvent { rrule: None, ..own.clone() };
    assert!(push::updates(&single, "riley@contoso.example", false).contains("<t:DeleteItemField><t:FieldURI FieldURI=\"calendar:Recurrence\"/>"));
    for answer in ["ACCEPTED", "TENTATIVE", "DECLINED", "NEEDS-ACTION"] {
        for e in [&own, &single] {
            let theirs = CalEvent { my_answer: answer.into(), ..e.clone() };
            let sent = push::updates(&theirs, "riley@contoso.example", false);
            assert!(organizers.iter().all(|uri| !sent.contains(uri)), "{answer}: {sent}");
            for kept in ["calendar:Start\"", "calendar:End\"", "item:ReminderIsSet", "calendar:LegacyFreeBusyStatus", "item:Sensitivity"] {
                assert!(sent.contains(kept), "{answer}, {kept}: {sent}");
            }
        }
    }
}

/// A weekly pattern's `FirstDayOfWeek` is read: every other Saturday and Sunday, weeks counted
/// from Sunday, goes as `WKST=SU`.
#[test]
fn a_weekly_patterns_first_day_of_week_is_read() {
    let xml = "<t:Recurrence><t:WeeklyRecurrence><t:Interval>2</t:Interval><t:DaysOfWeek>Saturday Sunday</t:DaysOfWeek><t:FirstDayOfWeek>Sunday</t:FirstDayOfWeek></t:WeeklyRecurrence><t:NoEndRecurrence><t:StartDate>2026-10-03</t:StartDate></t:NoEndRecurrence></t:Recurrence>";
    let el = parse(xml);
    let back = el.find("Recurrence").and_then(recurrence_json).as_ref().and_then(rrule_of).unwrap();
    assert_eq!(back, "FREQ=WEEKLY;BYDAY=SA,SU;WKST=SU;INTERVAL=2", "{back}");
}

/// Issue #312: a changed occurrence is sent no rule, even one it came with (an invitation for
/// one occurrence may carry its series' RRULE): the server refuses one set on it, and the change
/// was sent again, refused again, at every sync.
#[test]
fn a_changed_occurrence_is_sent_no_rule() {
    let me = "riley@contoso.example";
    let mut e = CalEvent { summary: "1-2-1".into(), start: 1_791_900_000, end: 1_791_901_800, ..Default::default() };
    e.rrule = Some("FREQ=WEEKLY;BYDAY=MO".into());
    assert!(event_fields(&e, me).iter().any(|(n, _)| *n == "calendar:Recurrence"), "the series' own");
    e.recurrence_id = Some(1_791_900_000);
    let names: Vec<&str> = event_fields(&e, me).iter().map(|(n, _)| *n).collect();
    assert!(!names.contains(&"calendar:Recurrence") && names.contains(&"calendar:Start"), "{names:?}");
}

/// Issue #312: only what differs from the server's copy is sent, as Outlook writes only what was
/// changed: a reminder set here doesn't rewrite the series' rule and times, which the server may
/// keep for itself on that item. One that stopped repeating has its rule taken off only where
/// the server's copy has one.
#[test]
fn only_what_changed_is_sent() {
    let me = "riley@contoso.example";
    let series = CalEvent {
        summary: "1-2-1".into(),
        start: 1_791_900_000,
        end: 1_791_901_800,
        rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
        ..Default::default()
    };
    let mut here = series.clone();
    quatrelle_model::ical::set_reminder(&mut here, Some(10));
    let (updates, names) = push::changes(&here, me, false, Some(&series));
    assert_eq!(names, ["item:ReminderIsSet", "item:ReminderMinutesBeforeStart"]);
    assert!(!updates.contains("calendar:"), "{updates}");
    // The server's copy not read: everything, as before.
    let (_, all) = push::changes(&here, me, false, None);
    assert!(all.contains(&"calendar:Recurrence") && all.contains(&"calendar:Start"), "{all:?}");
    // Nothing changed: nothing to send.
    assert!(push::changes(&series, me, false, Some(&series)).1.is_empty());
    // A single appointment stays one: its rule isn't taken off a copy that has none.
    let single = CalEvent { rrule: None, ..series.clone() };
    let (updates, names) = push::changes(&single, me, false, Some(&single));
    assert!(names.is_empty() && updates.is_empty(), "{updates}");
    let (updates, names) = push::changes(&single, me, false, Some(&series));
    assert_eq!(names, ["calendar:Recurrence"]);
    assert!(updates.contains("DeleteItemField"), "{updates}");
}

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
