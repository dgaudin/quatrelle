// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A work time as a CalDAV server keeps it (RFC 7953): a server's week read; anything Quatrelle
//! can't hold as one, or would lose by writing it back, left as it is with its reason; each cap
//! held; a week written read back as itself.

use proptest::prelude::*;

use super::*;
use crate::ical::availability::{LINE_MAX, PARTS_MAX, UID_MAX};
use crate::pim::work_hours::{WorkHours, WorkPeriod, WorkZone};
use crate::zone::Zone;

/// 2026-12-10, 00:00 UTC.
const NOW: i64 = 1_796_860_800;

/// As Nextcloud 31's Availability settings write it: Monday to Friday, 08:00 to 17:00 in Berlin,
/// with the zone's definition; no version, no stamp, its start on a day out of its rule (the day
/// it was saved, a Sunday).
const NEXTCLOUD: &str = "BEGIN:VCALENDAR\r\nPRODID:Nextcloud DAV app\r\nBEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\n\
BEGIN:DAYLIGHT\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\nTZNAME:CEST\r\nDTSTART:19700329T020000\r\n\
RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\nEND:DAYLIGHT\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0200\r\nTZOFFSETTO:+0100\r\n\
TZNAME:CET\r\nDTSTART:19701025T030000\r\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\n\
BEGIN:VAVAILABILITY\r\nBEGIN:AVAILABLE\r\nDTSTART;TZID=Europe/Berlin:20261213T080000\r\n\
DTEND;TZID=Europe/Berlin:20261213T170000\r\nUID:3b0d4c1e-7f6a-4d0b-9a59-2f1c8e6d5a40\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\r\nEND:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";

/// As Stalwart keeps one: its UIDs and stamps, the time outside said unavailable, a day of its
/// own hours, a time's length, times in UTC.
const STALWART: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VAVAILABILITY\r\nUID:working-hours-2\r\n\
DTSTAMP:20240101T000000Z\r\nBUSYTYPE:BUSY-UNAVAILABLE\r\nBEGIN:AVAILABLE\r\nUID:working-hours-2-0\r\n\
DTSTAMP:20240101T000000Z\r\nDTSTART:20240101T090000Z\r\nDURATION:PT8H\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH\r\n\
END:AVAILABLE\r\nBEGIN:AVAILABLE\r\nDTSTART:20240105T080000Z\r\nDTEND:20240105T130000Z\r\nRRULE:FREQ=WEEKLY\r\n\
END:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";

/// Each period as (days, start hour, end hour).
fn hours(w: &WorkHours) -> Vec<(u8, u16, u16)> {
    w.periods.iter().map(|p| (p.days, p.start / 60, p.end / 60)).collect()
}

fn read(text: &str) -> Result<Option<WorkHours>, String> {
    read_availability(text, NOW)
}

/// The week a value gives.
fn week(text: &str) -> WorkHours {
    match read(text) {
        Ok(Some(w)) => w,
        other => panic!("{other:?} for {text}"),
    }
}

/// Why a value is left as it is.
fn refused(text: &str) -> String {
    match read(text) {
        Err(why) => why,
        other => panic!("{other:?} for {text}"),
    }
}

/// A calendar holding an availability, its lines `inside`, and `outside` before it.
fn cal(inside: &str, outside: &str) -> String {
    format!("BEGIN:VCALENDAR\r\n{outside}BEGIN:VAVAILABILITY\r\n{inside}END:VAVAILABILITY\r\nEND:VCALENDAR\r\n")
}

/// A time of these lines.
fn time(lines: &str) -> String {
    format!("BEGIN:AVAILABLE\r\n{lines}END:AVAILABLE\r\n")
}

/// Monday 09:00 to 17:00 UTC, repeating by `rule` (its lines, `RRULE` included).
fn monday(rule: &str) -> String {
    time(&format!("DTSTART:20240101T090000Z\r\nDTEND:20240101T170000Z\r\n{rule}"))
}

#[test]
fn a_servers_week_is_read() {
    let h = week(NEXTCLOUD);
    assert_eq!(hours(&h), [(0b001_1111, 8, 17)], "Monday to Friday, whatever day it starts on");
    assert_eq!(h.zone.name.as_deref(), Some("Europe/Berlin"));
    assert_eq!(h.zone.offset_at(NOW), 3600, "December: winter");
    assert_eq!(h.zone.offset_at(NOW - 150 * 86_400), 7200, "July: summer");
    // Monday 2026-12-14, 08:00 to 17:00 in Berlin: 07:00 to 16:00 UTC.
    let monday = NOW + 4 * 86_400;
    assert_eq!(h.spans(monday, monday + 86_400), [(monday + 7 * 3600, monday + 16 * 3600)]);
    let h = week(STALWART);
    assert_eq!(hours(&h), [(0b000_1111, 9, 17), (0b001_0000, 8, 13)], "Friday from its start's day");
    assert_eq!(h.zone.offset_at(NOW), 0);
    assert_eq!(availability_uid(STALWART).as_deref(), Some("working-hours-2"), "its own, not a time's");
    assert_eq!(availability_uid(NEXTCLOUD), None);
}

/// Only an empty value, or a calendar holding nothing but a zone's definition, is "none":
/// anything else Quatrelle can't hold as a work week is said, naming the case, and the server's
/// (a holiday blocked out, say) is left as it is, never written over.
#[test]
fn what_isnt_a_week_is_left_as_it_is() {
    assert_eq!(read(""), Ok(None));
    assert_eq!(read(" \r\n"), Ok(None));
    assert_eq!(read("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"), Ok(None), "a calendar with none");
    let weekly = "RRULE:FREQ=WEEKLY\r\n";
    let two_parts = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\nPRIORITY:1\r\n{0}END:VAVAILABILITY\r\nBEGIN:VAVAILABILITY\r\nPRIORITY:2\r\n{0}\
END:VAVAILABILITY\r\nEND:VCALENDAR\r\n",
        monday(weekly)
    );
    let cases: Vec<(&str, String, &str)> = vec![
        ("unavailable all week", cal("", ""), "no working hours"),
        ("a holiday", cal(&time("DTSTART:20261224T000000Z\r\nDTEND:20261227T000000Z\r\n"), ""), "one day only"),
        ("every other week", cal(&monday("RRULE:FREQ=WEEKLY;INTERVAL=2\r\n"), ""), "every other week"),
        ("until a date", cal(&monday("RRULE:FREQ=WEEKLY;UNTIL=20250101T000000Z\r\n"), ""), "a rule that ends"),
        ("so many times", cal(&monday("RRULE:FREQ=WEEKLY;COUNT=3\r\n"), ""), "a rule that ends"),
        ("a numbered weekday", cal(&monday("RRULE:FREQ=WEEKLY;BYDAY=1MO\r\n"), ""), "a numbered weekday"),
        ("another rule part", cal(&monday("RRULE:FREQ=WEEKLY;BYHOUR=9\r\n"), ""), "BYHOUR"),
        ("each day", cal(&monday("RRULE:FREQ=DAILY\r\n"), ""), "another frequency"),
        ("exceptions", cal(&monday("RRULE:FREQ=WEEKLY\r\nEXDATE:20240108T090000Z\r\n"), ""), "exceptions"),
        ("dates added", cal(&monday("RRULE:FREQ=WEEKLY\r\nRDATE:20240109T090000Z\r\n"), ""), "dates added"),
        ("two rules", cal(&monday("RRULE:FREQ=WEEKLY\r\nRRULE:FREQ=WEEKLY;BYDAY=TU\r\n"), ""), "more than one rule"),
        (
            "a lunch break",
            cal(
                &format!(
                    "{}{}",
                    time("DTSTART:20240101T090000Z\r\nDTEND:20240101T120000Z\r\nRRULE:FREQ=WEEKLY\r\n"),
                    time("DTSTART:20240101T130000Z\r\nDTEND:20240101T170000Z\r\nRRULE:FREQ=WEEKLY\r\n")
                ),
                "",
            ),
            "two times on one day",
        ),
        ("past midnight", cal(&time("DTSTART:20240101T220000Z\r\nDURATION:PT4H\r\nRRULE:FREQ=WEEKLY\r\n"), ""), "past midnight"),
        ("bounded in time", cal(&format!("DTSTART:20270101T000000Z\r\n{}", monday(weekly)), ""), "from or until a date"),
        ("in several parts", two_parts, "several parts"),
        ("tentative outside", cal(&format!("BUSYTYPE:BUSY-TENTATIVE\r\n{}", monday(weekly)), ""), "busy-tentative"),
        ("in no zone", cal(&time("DTSTART:20240101T090000\r\nDTEND:20240101T170000\r\nRRULE:FREQ=WEEKLY\r\n"), ""), "no time zone"),
        (
            "in a zone not known",
            cal(&time("DTSTART;TZID=Mars/Olympus:20240101T090000\r\nDTEND;TZID=Mars/Olympus:20240101T170000\r\nRRULE:FREQ=WEEKLY\r\n"), ""),
            "Mars/Olympus",
        ),
        ("an event beside", cal(&monday(weekly), "BEGIN:VEVENT\r\nUID:e\r\nDTSTART:20240101T090000Z\r\nEND:VEVENT\r\n"), "VEVENT"),
        ("the calendar's method", cal(&monday(weekly), "METHOD:PUBLISH\r\n"), "METHOD"),
        ("a time's summary", cal(&monday("RRULE:FREQ=WEEKLY\r\nSUMMARY:Office\r\n"), ""), "SUMMARY"),
        ("a time's place", cal(&monday("RRULE:FREQ=WEEKLY\r\nLOCATION:Head office\r\n"), ""), "LOCATION"),
        ("a server's own", cal(&format!("X-SERVER-OWN:1\r\n{}", monday(weekly)), ""), "X-SERVER-OWN"),
        ("not a calendar", "not a calendar".to_string(), "isn't a calendar"),
        ("too long", format!("{}{}", cal(&monday(weekly), ""), "\r\n".repeat(AVAILABILITY_MAX)), "too long"),
        ("cut short", format!("BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\n{}", monday(weekly)), "cut short"),
    ];
    for (case, text, says) in cases {
        let why = refused(&text);
        assert!(why.contains(says), "{case}: {why}");
    }
    // The cases' own times, every week, are a week.
    assert_eq!(hours(&week(&cal(&monday(weekly), ""))), [(1, 9, 17)]);
    assert_eq!(hours(&week(&cal(&monday("RRULE:FREQ=WEEKLY;INTERVAL=1;WKST=SU;BYDAY=MO,WE\r\n"), ""))), [(0b101, 9, 17)]);
}

/// What a write wouldn't keep leaves the value as it is: another part of the calendar (beside the
/// availability or instead of it), a part of a time, a time's summary or place, the
/// availability's own description or a server's own property. What a write gives again, or
/// starts again (its UIDs, stamps and count of changes), is no reason.
#[test]
fn what_a_write_would_lose_is_left_as_it_is() {
    let day = monday("RRULE:FREQ=WEEKLY;BYDAY=MO,TU\r\n");
    assert_eq!(hours(&week(&cal(&day, ""))), [(0b11, 9, 17)]);
    let event = "BEGIN:VEVENT\r\nUID:e\r\nDTSTART:20240101T090000Z\r\nEND:VEVENT\r\n";
    assert!(refused(&cal(&day, event)).contains("VEVENT"));
    assert!(refused(&format!("BEGIN:VCALENDAR\r\n{event}END:VCALENDAR\r\n")).contains("VEVENT"), "instead of it");
    assert!(refused(&cal(&day, "BEGIN:VTODO\r\nUID:t\r\nEND:VTODO\r\n")).contains("VTODO"));
    let zone_alone = "BEGIN:VCALENDAR\r\nBEGIN:VTIMEZONE\r\nTZID:UTC\r\nBEGIN:STANDARD\r\nTZOFFSETFROM:+0000\r\nTZOFFSETTO:+0000\r\n\
DTSTART:19700101T000000\r\nEND:STANDARD\r\nEND:VTIMEZONE\r\nEND:VCALENDAR\r\n";
    assert_eq!(read(zone_alone), Ok(None), "nothing but a zone's definition");
    // A part where it doesn't go: an alarm in a time, a zone in the availability.
    let alarm = monday("RRULE:FREQ=WEEKLY\r\nBEGIN:VALARM\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\n");
    assert!(refused(&cal(&alarm, "")).contains("VALARM"));
    let zone_inside = cal(&format!("BEGIN:VTIMEZONE\r\nTZID:UTC\r\nEND:VTIMEZONE\r\n{day}"), "");
    assert!(refused(&zone_inside).contains("VTIMEZONE"));
    for extra in ["SUMMARY:Office\r\n", "LOCATION:Head office\r\n", "DESCRIPTION:Hours\r\n", "X-SERVER-OWN:1\r\n"] {
        let why = refused(&cal(&monday(&format!("RRULE:FREQ=WEEKLY\r\n{extra}")), ""));
        assert!(why.contains("wouldn't keep"), "{extra}: {why}");
    }
    for own in ["SUMMARY:Office hours\r\n", "ORGANIZER:mailto:zoe@studio.example\r\n", "PRIORITY:1\r\n"] {
        let why = refused(&cal(&format!("{own}{day}"), ""));
        assert!(why.contains("wouldn't keep"), "{own}: {why}");
    }
    let kept = "UID:u\r\nDTSTAMP:20240101T000000Z\r\nCREATED:20240101T000000Z\r\nLAST-MODIFIED:20240101T000000Z\r\nSEQUENCE:2\r\n";
    assert!(read(&cal(&format!("{kept}{day}"), "")).is_ok_and(|w| w.is_some()));
    assert!(read(&cal(&monday(&format!("RRULE:FREQ=WEEKLY\r\n{kept}")), "")).is_ok_and(|w| w.is_some()));
}

/// A value cut short (a time opened and never closed, the calendar never ended) isn't read as
/// the times before the cut: that would write over the rest. Cut at each byte, a server's value
/// is the same week or an error, never another week or "none".
#[test]
fn a_value_cut_short_is_left_as_it_is() {
    for whole in [NEXTCLOUD, STALWART] {
        let all = week(whole);
        for at in 0..=whole.len() {
            let Some(cut) = whole.get(..at) else { continue };
            match read(cut) {
                Ok(None) => assert!(cut.trim().is_empty(), "{cut}"),
                Ok(Some(w)) => assert!(w.same(&all) && w.periods == all.periods, "{cut}"),
                Err(why) => assert!(!why.is_empty()),
            }
        }
    }
    let monday = monday("RRULE:FREQ=WEEKLY;BYDAY=MO\r\n");
    let open = "BEGIN:AVAILABLE\r\nDTSTART:20240102T090000Z\r\nDTEND:20240102T170000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=TU\r\n";
    let head = "BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\n";
    assert!(read(&format!("{head}{monday}END:VAVAILABILITY\r\nEND:VCALENDAR\r\n")).is_ok_and(|w| w.is_some()));
    for cut in [
        format!("{head}{monday}{open}"),
        format!("{head}{monday}{open}END:VAVAILABILITY\r\nEND:VCALENDAR\r\n"),
        format!("{head}{monday}{open}END:VCALENDAR\r\n"),
        format!("{head}{monday}{open}{monday}END:VAVAILABILITY\r\nEND:VCALENDAR\r\n"),
        format!("{head}{monday}"),
        format!("{head}{monday}END:VAVAILABILITY\r\n"),
        format!("{head}{monday}END:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n"),
    ] {
        assert!(refused(&cut).contains("cut short"), "{cut}");
    }
}

/// Time outside the hours marked other than unavailable (tentative, say) would be dropped by a
/// write: the value is left as it is.
#[test]
fn time_outside_marked_otherwise_is_left_as_it_is() {
    let with = |busy: &str| cal(&format!("{busy}{}", monday("RRULE:FREQ=WEEKLY\r\n")), "");
    assert!(read(&with("")).is_ok_and(|w| w.is_some()), "unavailable, as RFC 7953 has it");
    assert!(read(&with("BUSYTYPE:BUSY-UNAVAILABLE\r\n")).is_ok_and(|w| w.is_some()));
    assert!(read(&with("BUSYTYPE:busy-unavailable\r\n")).is_ok_and(|w| w.is_some()), "in any case");
    assert!(refused(&with("BUSYTYPE:BUSY-TENTATIVE\r\n")).contains("busy-tentative"));
    let why = refused(&with("BUSYTYPE:BUSY\r\n"));
    assert!(why.contains("busy") && why.contains("marks the time outside"), "{why}");
}

/// The calendar's own properties (a method, a calendar's name, a server's own, another calendar
/// system) aren't dropped by a write: the value is left as it is. Its version, maker and the
/// Gregorian calendar are given again.
#[test]
fn the_calendars_own_properties_are_left_as_they_are() {
    let with = |props: &str| cal(&monday("RRULE:FREQ=WEEKLY\r\n"), props);
    assert!(read(&with("VERSION:2.0\r\nPRODID:-//x//EN\r\nCALSCALE:GREGORIAN\r\n")).is_ok_and(|w| w.is_some()));
    for prop in ["METHOD:PUBLISH\r\n", "X-WR-CALNAME:Work\r\n", "X-SERVER-OWN:1\r\n", "CALSCALE:CHINESE\r\n"] {
        let why = refused(&with(prop));
        assert!(why.contains("wouldn't keep"), "{prop}: {why}");
    }
    // After the availability, too.
    let after = with("").replace("END:VAVAILABILITY\r\n", "END:VAVAILABILITY\r\nX-WR-CALNAME:Work\r\n");
    assert!(refused(&after).contains("X-WR-CALNAME"));
    // Nor is a second calendar after the first, or a line before it.
    assert!(refused(&format!("{}{}", with(""), with(""))).contains("isn't a calendar"));
    assert!(refused(&format!("X-BEFORE:1\r\n{}", with(""))).contains("isn't a calendar"));
}

/// A work time read on 31 December and again on 1 January is the same one, though its zone's
/// changes of clocks are worked out for each year (Mexico City's summer time ended with 2022):
/// compared as its zone's name.
#[test]
fn a_work_time_read_across_new_year_is_the_same() {
    let text = "BEGIN:VCALENDAR\r\nBEGIN:VAVAILABILITY\r\nBEGIN:AVAILABLE\r\nDTSTART;TZID=America/Mexico_City:20240101T090000\r\n\
DTEND;TZID=America/Mexico_City:20240101T170000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\nEND:AVAILABLE\r\nEND:VAVAILABILITY\r\nEND:VCALENDAR\r\n";
    // 31 December 2022 and 1 January 2023, at noon UTC.
    let at = |t: i64| match read_availability(text, t) {
        Ok(Some(w)) => w,
        other => panic!("{other:?}"),
    };
    let (before, after) = (at(1_672_488_000), at(1_672_574_400));
    assert_ne!(before.zone, after.zone, "each year's clocks");
    assert!(after.same(&before) && before.same(&after));
    assert!(!after.same(&WorkHours { periods: vec![], ..before.clone() }));
    // A zone known by its offsets alone: as they are.
    let bare = |bias: i32| WorkHours { periods: before.periods.clone(), zone: WorkZone { bias, ..Default::default() } };
    assert!(bare(60).same(&bare(60)) && !bare(60).same(&bare(120)));
}

/// Hours past midnight in the zone they're kept in (Sydney's 09:00 to 17:00 kept in UTC, as
/// Stalwart may: 23:00 to 07:00) aren't cut at midnight to a Sunday hour: left as they are. Nor
/// are two times whose zones put one past midnight in the other's. Midnight ends a day.
#[test]
fn hours_past_midnight_are_left_as_they_are() {
    let sydney = time("DTSTART:20240107T230000Z\r\nDTEND:20240108T070000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=SU,MO,TU,WE,TH\r\n");
    assert!(refused(&cal(&sydney, "")).contains("past midnight"));
    let lasting = time("DTSTART:20240101T230000Z\r\nDURATION:PT5H\r\nRRULE:FREQ=WEEKLY\r\n");
    assert!(refused(&cal(&lasting, "")).contains("past midnight"));
    let two = format!(
        "{}{}",
        monday("RRULE:FREQ=WEEKLY\r\n"),
        time("DTSTART;TZID=Australia/Sydney:20240102T090000\r\nDTEND;TZID=Australia/Sydney:20240102T170000\r\nRRULE:FREQ=WEEKLY\r\n")
    );
    assert!(refused(&cal(&two, "")).contains("past midnight"));
    let to_midnight = time("DTSTART:20240101T160000Z\r\nDTEND:20240102T000000Z\r\nRRULE:FREQ=WEEKLY\r\n");
    assert_eq!(hours(&week(&cal(&to_midnight, ""))), [(1, 16, 24)]);
    let backwards = time("DTSTART:20240101T170000Z\r\nDTEND:20240101T090000Z\r\nRRULE:FREQ=WEEKLY\r\n");
    assert!(refused(&cal(&backwards, "")).contains("can't read"));
}

/// An end in UTC to a start in a zone: as long as the instants between them, not the clock
/// times' difference.
#[test]
fn an_end_in_another_zone_is_taken_as_the_instant_it_is() {
    let text = cal(&time("DTSTART;TZID=Europe/Berlin:20240101T090000\r\nDTEND:20240101T160000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\n"), "");
    assert_eq!(hours(&week(&text)), [(1, 9, 17)], "16:00 UTC is 17:00 in Berlin in January");
    // A floating end is in its start's zone.
    let text = cal(&time("DTSTART;TZID=Europe/Berlin:20240101T090000\r\nDTEND:20240101T170000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO\r\n"), "");
    assert_eq!(hours(&week(&text)), [(1, 9, 17)]);
}

#[test]
fn a_week_written_reads_back_as_itself() {
    let berlin = Zone::named("Europe/Berlin").unwrap();
    let work = WorkHours {
        periods: vec![
            WorkPeriod { days: 0b000_1111, start: 8 * 60, end: 17 * 60 },
            WorkPeriod { days: 0b001_0000, start: 9 * 60, end: 13 * 60 + 30 },
        ],
        zone: WorkZone { name: Some("Europe/Berlin".into()), ..WorkZone::of_zone(&berlin, 2026) },
    };
    let text = write_availability(&work, "quatrelle-work-time", NOW);
    assert!(text.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Quatrelle//Quatrelle//EN\r\n"), "{text}");
    assert!(text.contains("BEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\n"), "{text}");
    assert!(text.contains("BEGIN:VAVAILABILITY\r\nUID:quatrelle-work-time\r\nDTSTAMP:20261210T000000Z\r\nBUSYTYPE:BUSY-UNAVAILABLE\r\n"), "{text}");
    let monday_to_thursday = "DTSTART;TZID=Europe/Berlin:20240101T080000\r\nDTEND;TZID=Europe/Berlin:20240101T170000\r\n\
RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH\r\n";
    assert!(text.contains(monday_to_thursday), "{text}");
    let friday = "DTSTART;TZID=Europe/Berlin:20240105T090000\r\nDTEND;TZID=Europe/Berlin:20240105T133000\r\nRRULE:FREQ=WEEKLY;BYDAY=FR\r\n";
    assert!(text.contains(friday), "{text}");
    assert_eq!(read(&text), Ok(Some(work.clone())));
    assert_eq!(availability_uid(&text).as_deref(), Some("quatrelle-work-time"));
    // A zone by its Windows name (as Exchange's) is written by its IANA one; one known by its
    // offsets alone, as that offset; UTC as UTC, with no zone's definition.
    let windows = WorkHours { zone: WorkZone::of_zone(&berlin, 2026), ..work.clone() };
    assert!(write_availability(&windows, "u", NOW).contains("TZID=Europe/Berlin:"));
    let bare = WorkHours { zone: WorkZone { bias: -330, ..Default::default() }, ..work.clone() };
    let text = write_availability(&bare, "u", NOW);
    assert!(text.contains("DTSTART;TZID=+0530:20240101T080000"), "{text}");
    assert!(week(&text).same(&bare));
    let utc = WorkHours { zone: WorkZone::default(), ..work.clone() };
    let text = write_availability(&utc, "u", NOW);
    assert!(text.contains("DTSTART:20240101T080000Z\r\n") && !text.contains("VTIMEZONE"), "{text}");
    assert!(week(&text).same(&utc));
    // The days of the same hours in one time; a day's end at midnight.
    let split = WorkHours {
        periods: vec![WorkPeriod { days: 0b000_0011, start: 8 * 60, end: 24 * 60 }, WorkPeriod { days: 0b001_0000, start: 8 * 60, end: 24 * 60 }],
        zone: WorkZone::default(),
    };
    let text = write_availability(&split, "u", NOW);
    assert_eq!(text.matches("BEGIN:AVAILABLE").count(), 1, "{text}");
    assert!(text.contains("DTEND:20240102T000000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,FR\r\n"), "{text}");
    assert_eq!(hours(&week(&text)), [(0b001_0011, 8, 24)]);
    // A line break in the UID given isn't a line of its own.
    let text = write_availability(&utc, "u\r\nX-INJECTED:1", NOW);
    assert!(!text.contains("\r\nX-INJECTED") && read(&text).is_ok_and(|w| w.is_some()), "{text}");
}

/// Each cap of what's read is held: the value's length, a line's, the parts it holds and its
/// times. Past one, the value is left as it is; at it, it's read.
#[test]
fn a_value_longer_than_its_cap_is_left_as_it_is() {
    let whole = |len: usize| format!("{STALWART}{}", "\n".repeat(len.saturating_sub(STALWART.len())));
    assert_eq!(whole(AVAILABILITY_MAX).len(), AVAILABILITY_MAX);
    assert!(read(&whole(AVAILABILITY_MAX)).is_ok_and(|w| w.is_some()));
    assert_eq!(availability_uid(&whole(AVAILABILITY_MAX)).as_deref(), Some("working-hours-2"));
    assert!(refused(&whole(AVAILABILITY_MAX + 1)).contains("too long"));
    assert_eq!(availability_uid(&whole(AVAILABILITY_MAX + 1)), None);
}

#[test]
fn a_line_longer_than_its_cap_is_left_as_it_is() {
    let day = monday("RRULE:FREQ=WEEKLY\r\n");
    let uid = |len: usize| format!("UID:{}\r\n", "u".repeat(len - 4));
    assert!(read(&cal(&format!("{}{day}", uid(LINE_MAX)), "")).is_ok_and(|w| w.is_some()));
    assert!(refused(&cal(&format!("{}{day}", uid(LINE_MAX + 1)), "")).contains("line too long"));
    // Folded as servers fold them: the line it unfolds to.
    let folded: String =
        uid(LINE_MAX + 1).trim_end().as_bytes().chunks(70).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join("\r\n ");
    assert!(refused(&cal(&format!("{folded}\r\n{day}"), "")).contains("line too long"));
}

#[test]
fn too_many_parts_are_left_as_they_are() {
    // The calendar, a zone, its parts, the availability and a time.
    let with = |zone_parts: usize| {
        let part = "BEGIN:STANDARD\r\nTZOFFSETFROM:+0000\r\nTZOFFSETTO:+0000\r\nDTSTART:19700101T000000\r\nEND:STANDARD\r\n";
        cal(&monday("RRULE:FREQ=WEEKLY\r\n"), &format!("BEGIN:VTIMEZONE\r\nTZID:UTC\r\n{}END:VTIMEZONE\r\n", part.repeat(zone_parts)))
    };
    assert!(read(&with(PARTS_MAX - 4)).is_ok_and(|w| w.is_some()));
    assert!(refused(&with(PARTS_MAX - 3)).contains("too many parts"));
}

#[test]
fn too_many_times_are_left_as_they_are() {
    let times = |n: usize| cal(&monday("RRULE:FREQ=WEEKLY\r\n").repeat(n), "");
    assert!(refused(&times(AVAILABLE_MAX + 1)).contains("too many times"));
    let why = refused(&times(AVAILABLE_MAX));
    assert!(why.contains("two times on one day"), "at the cap, read (and Monday twice): {why}");
}

/// A reason quotes the server in a few words, on one line: a name or a value of its choosing,
/// however long, isn't said whole.
#[test]
fn a_reason_quotes_the_server_in_a_few_words() {
    let day = monday("RRULE:FREQ=WEEKLY\r\n");
    let long = format!("X-{}", "Z".repeat(500));
    for text in [
        cal(&day, &format!("{long}:1\r\n")),
        cal(&day, &format!("BEGIN:{long}\r\nEND:{long}\r\n")),
        cal(&format!("BUSYTYPE:{long}\r\n{day}"), ""),
        cal(&time(&format!("DTSTART;TZID={long}:20240101T090000\r\nDTEND:20240101T170000Z\r\nRRULE:FREQ=WEEKLY\r\n")), ""),
        cal(&monday(&format!("RRULE:FREQ=WEEKLY;{long}=1\r\n")), ""),
        cal(&monday(&format!("RRULE:FREQ=WEEKLY;BYDAY={long}\r\n")), ""),
    ] {
        let why = refused(&text);
        assert!(why.chars().count() <= 200 && why.to_ascii_uppercase().contains("ZZZ…") && !why.contains('\n'), "{why}");
    }
}

/// The availability's `UID`, to write it again under: within its cap, on one line, only the
/// availability's own (not a time's, nor another part's).
#[test]
fn the_uid_is_the_availabilitys_own_within_its_cap() {
    let day = monday("RRULE:FREQ=WEEKLY\r\n");
    let with = |uid: &str| cal(&format!("UID:{uid}\r\n{day}"), "");
    assert_eq!(availability_uid(&with("abc")).as_deref(), Some("abc"));
    assert_eq!(availability_uid(&with(&"u".repeat(UID_MAX))).map(|u| u.len()), Some(UID_MAX));
    assert_eq!(availability_uid(&with(&"u".repeat(UID_MAX + 1))), None);
    assert_eq!(availability_uid(&with("  ")), None);
    assert_eq!(availability_uid(&cal(&monday("RRULE:FREQ=WEEKLY\r\nUID:a-time\r\n"), "")), None);
    assert_eq!(availability_uid("not a calendar"), None);
}

fn zone_named(i: usize) -> (&'static str, Zone) {
    let name = ["UTC", "Europe/Paris", "Asia/Dhaka", "America/New_York"].get(i % 4).copied().unwrap_or("UTC");
    (name, Zone::named(name).unwrap_or(Zone::UTC))
}

/// A work week as Quatrelle may hold one: some days at the same hours, or each day its own
/// hours (one period a day, or the days of the same hours grouped), by quarters of an hour, in
/// a zone by its name or as Exchange gives one.
fn work_week() -> impl Strategy<Value = WorkHours> {
    let hours = (0u16..96, 1u16..=96).prop_map(|(s, l)| (s * 15, (s + l).min(96) * 15));
    let zone = (0usize..4, any::<bool>()).prop_map(|(i, by_name)| {
        let (name, zone) = zone_named(i);
        if by_name { WorkZone { name: Some(name.into()), ..Default::default() } } else { WorkZone::of_zone(&zone, 2026) }
    });
    let one = (1u8..128, hours.clone()).prop_map(|(days, (start, end))| vec![WorkPeriod { days, start, end }]);
    let each = (proptest::collection::vec(proptest::option::of(hours), 7), any::<bool>())
        .prop_filter("a day worked", |(d, _)| d.iter().any(Option::is_some))
        .prop_map(|(days, grouped)| {
            let mut periods: Vec<WorkPeriod> = Vec::new();
            for (d, h) in days.iter().enumerate() {
                let Some((start, end)) = *h else { continue };
                let bit = 1u8 << d;
                match periods.iter_mut().find(|p| grouped && p.start == start && p.end == end) {
                    Some(p) => p.days |= bit,
                    None => periods.push(WorkPeriod { days: bit, start, end }),
                }
            }
            periods
        });
    (prop_oneof![one, each], zone).prop_map(|(periods, zone)| WorkHours { periods, zone })
}

/// Pieces of a value, whole lines and odd bytes (a character's middle among them).
fn junk() -> impl Strategy<Value = Vec<u8>> {
    const LINES: &[&str] = &[
        "BEGIN:VCALENDAR\r\n",
        "END:VCALENDAR\r\n",
        "BEGIN:VAVAILABILITY\r\n",
        "END:VAVAILABILITY\r\n",
        "BEGIN:AVAILABLE\r\n",
        "END:AVAILABLE\r\n",
        "BEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\nEND:VTIMEZONE\r\n",
        "DTSTART;TZID=Europe/Berlin:20260105T080000\r\n",
        "DTEND;TZID=Asia/Dhaka:20260105T170000\r\n",
        "DTSTART;TZID=\"Etc/GMT+0\":20260105T080000\r\n",
        "DTSTART:20240101T230000Z\r\n",
        "DTEND:20240102T240000Z\r\n",
        "DTEND;VALUE=DATE:20240102\r\n",
        "DURATION:PT8H\r\n",
        "DURATION:-P99999999999W\r\n",
        "RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR\r\n",
        "RRULE:FREQ=WEEKLY;BYDAY=-1SU,,XX;INTERVAL=01\r\n",
        "BUSYTYPE:BUSY-TENTATIVE\r\n",
        "EXDATE:\r\n",
        "UID:",
        "SUMMARY:caf\u{e9} \u{20ac}\r\n",
        "\r\n ",
    ];
    let piece = prop_oneof![proptest::sample::select(LINES).prop_map(|l| l.as_bytes().to_vec()), proptest::collection::vec(any::<u8>(), 0..12)];
    proptest::collection::vec(piece, 0..40).prop_map(|v| v.concat())
}

proptest! {
    #[test]
    fn any_work_week_written_reads_back_the_same(work in work_week()) {
        let text = write_availability(&work, "u", NOW);
        let back = read_availability(&text, NOW);
        prop_assert!(matches!(&back, Ok(Some(b)) if b.same(&work)), "{:?} for {:?}\n{}", back, work, text);
    }

    #[test]
    fn junk_never_panics_and_its_reason_stays_short(bytes in junk(), cut in any::<usize>(), now in any::<i64>()) {
        let bytes = bytes.get(..cut % (bytes.len() + 1)).unwrap_or_default();
        let text = String::from_utf8_lossy(bytes);
        for at in [NOW, now] {
            match read_availability(&text, at) {
                Err(why) => prop_assert!(!why.is_empty() && why.chars().count() <= 200, "{}", why),
                Ok(Some(w)) => {
                    prop_assert!(w.clone().kept().is_some(), "{:?}", w);
                    let back = read_availability(&write_availability(&w, "u", at), at);
                    prop_assert!(matches!(&back, Ok(Some(b)) if b.same(&w) && b.periods == w.periods), "{:?} for {:?}", back, w);
                }
                Ok(None) => {}
            }
        }
        prop_assert!(availability_uid(&text).is_none_or(|u| !u.is_empty() && u.chars().count() <= UID_MAX));
    }
}
