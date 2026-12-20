// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The work hours document: read, changed in place, made again; a hostile one refused.

use quatrelle_model::pim::work_hours::{ClockChange, PERIODS_MAX, WorkZone};

use super::*;

/// A work hours document as Outlook writes it (MS-OXOCFG): Paris time (60 minutes east, an hour
/// more from the last Sunday of March, back on the last Sunday of October), 08:00 to 17:00,
/// Monday to Friday; with an element nobody here knows. Its weekdays run from Sunday (0).
const PARIS: &str = "<?xml version=\"1.0\"?><Root xmlns=\"WorkingHours.xsd\"><WorkHoursVersion1><TimeZone><Bias>-60</Bias>\
<Standard><Bias>0</Bias><ChangeDate><Time>03:00:00</Time><Date>0000/10/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></Standard>\
<DaylightSavings><Bias>-60</Bias><ChangeDate><Time>02:00:00</Time><Date>0000/03/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></DaylightSavings>\
<Name>Romance Standard Time</Name><Extra kind=\"x\">kept</Extra></TimeZone><TimeSlot><Start>08:00:00</Start><End>17:00:00</End></TimeSlot>\
<WorkDays>Monday Tuesday Wednesday Thursday Friday</WorkDays></WorkHoursVersion1></Root>";

const MONDAY_TO_FRIDAY: u8 = 0b001_1111;

#[test]
fn a_work_hours_document_is_read() {
    let h = from_xml(PARIS).unwrap();
    assert_eq!(h.periods, [WorkPeriod { days: MONDAY_TO_FRIDAY, start: 8 * 60, end: 17 * 60 }]);
    assert_eq!((h.zone.bias, h.zone.name.as_deref()), (-60, Some("Romance Standard Time")));
    // Sunday (0 in the document) is 6 from Monday; the last of the month is the fifth.
    assert_eq!(h.zone.daylight, Some(ClockChange { bias: -60, month: 3, order: 5, weekday: 6, minute: 120 }));
    assert_eq!(h.zone.standard, Some(ClockChange { bias: 0, month: 10, order: 5, weekday: 6, minute: 180 }));
    // Without its name, its rules: 1 July 2026 is summer (UTC+2), 1 January winter (UTC+1).
    let unnamed = WorkZone { name: None, ..h.zone.clone() };
    assert_eq!((unnamed.offset_at(1_782_864_000), unnamed.offset_at(1_767_225_600)), (2 * 3600, 3600));
    // Written by .NET (a byte-order mark first), or with the names of EWS's own zones: the same.
    assert_eq!(from_xml(&format!("\u{feff}{PARIS}")), Some(h.clone()));
    let ews_names = PARIS.replace("Standard>", "StandardTime>").replace("DaylightSavings>", "DaylightTime>");
    assert_eq!(from_xml(&ews_names), Some(h.clone()));
    // Days it doesn't know are passed over; a zone with no name is kept by its bias; one whose
    // clocks never change (month 0, as Windows writes it) has no changes.
    let odd = from_xml(&PARIS.replace("Friday", "Caturday")).unwrap();
    assert_eq!(odd.periods.first().map(|p| p.days), Some(0b000_1111));
    let tokyo = "<Root><WorkHoursVersion1><TimeZone><Bias>-540</Bias><Standard><Bias>0</Bias><ChangeDate><Time>00:00:00</Time>\
        <Date>0000/00/00</Date><DayOfWeek>0</DayOfWeek></ChangeDate></Standard><DaylightSavings><Bias>0</Bias><ChangeDate>\
        <Time>00:00:00</Time><Date>0000/00/00</Date><DayOfWeek>0</DayOfWeek></ChangeDate></DaylightSavings></TimeZone>\
        <TimeSlot><Start>09:00:00</Start><End>18:00:00</End></TimeSlot><WorkDays>Monday</WorkDays></WorkHoursVersion1></Root>";
    let tokyo = from_xml(tokyo).unwrap();
    assert_eq!((tokyo.zone.bias, tokyo.zone.standard, tokyo.zone.daylight, tokyo.zone.offset_at(0)), (-540, None, None, 9 * 3600));
}

#[test]
fn a_document_is_changed_in_place_and_keeps_what_it_does_not_understand() {
    let p = WorkPeriod { days: 0b100_0001, start: 7 * 60, end: 15 * 60 + 30 };
    let doc = with_work(PARIS, p).unwrap();
    // Its hours and days; its zone, and what isn't understood, as they were.
    assert!(doc.contains("<TimeSlot><Start>07:00:00</Start><End>15:30:00</End></TimeSlot>"), "{doc}");
    assert!(doc.contains("<WorkDays>Monday Sunday</WorkDays>"), "{doc}");
    assert!(doc.contains("<Extra kind=\"x\">kept</Extra>") && doc.contains("<Time>03:00:00</Time><Date>0000/10/05</Date>"), "{doc}");
    assert_eq!(
        doc.replace("07:00:00", "08:00:00").replace("15:30:00", "17:00:00").replace("Monday Sunday", "Monday Tuesday Wednesday Thursday Friday"),
        PARIS
    );
    let back = from_xml(&doc).unwrap();
    assert_eq!((back.periods, back.zone), (vec![p], from_xml(PARIS).unwrap().zone));
    // No time slot, no days, or a time slot that isn't the one read (in a comment before it):
    // not changed in place, so made again.
    assert_eq!(with_work(&PARIS.replace("<WorkDays>Monday Tuesday Wednesday Thursday Friday</WorkDays>", "<WorkDays/>"), p), None);
    assert_eq!(with_work("<Root><WorkHoursVersion1/></Root>", p), None);
    let hidden = PARIS.replace("<WorkHoursVersion1>", "<!-- <TimeSlot><Start>01:00:00</Start><End>02:00:00</End></TimeSlot> --><WorkHoursVersion1>");
    assert!(from_xml(&hidden).is_some());
    assert_eq!(with_work(&hidden, p), None);
    // A period that can't be worked isn't written.
    assert_eq!(with_work(PARIS, WorkPeriod { days: 0, ..p }), None);
}

#[test]
fn a_made_again_document_reads_back_as_written() {
    let p = WorkPeriod { days: MONDAY_TO_FRIDAY, start: 9 * 60, end: 18 * 60 + 15 };
    let zone = from_xml(PARIS).unwrap().zone;
    let doc = new_xml(p, &zone);
    assert_eq!(from_xml(&doc), Some(WorkHours { periods: vec![p], zone }));
    // Sunday written as the document counts it (0).
    assert!(doc.contains("<Date>0000/03/05</Date><DayOfWeek>0</DayOfWeek>"), "{doc}");
    // A zone with no summer time: month 0, no change.
    let plain = from_xml(&new_xml(p, &WorkZone { bias: -540, ..WorkZone::default() })).unwrap();
    assert_eq!((plain.zone.bias, plain.zone.standard, plain.zone.daylight), (-540, None, None));
    // A zone of the database, as Exchange writes one.
    let berlin = WorkZone::of_zone(&quatrelle_model::zone::Zone::named("Europe/Berlin").unwrap(), 2026);
    assert_eq!(from_xml(&new_xml(p, &berlin)).map(|h| h.zone), Some(berlin));
}

#[test]
fn midnight_is_written_as_its_last_second() {
    let p = WorkPeriod { days: MONDAY_TO_FRIDAY, start: 18 * 60, end: 24 * 60 };
    let doc = new_xml(p, &WorkZone::default());
    assert!(doc.contains("<End>23:59:59</End>"), "{doc}");
    assert_eq!(from_xml(&doc).map(|h| h.periods), Some(vec![p]));
    let changed = with_work(PARIS, p).unwrap();
    assert!(changed.contains("<End>23:59:59</End>"), "{changed}");
    assert_eq!(from_xml(&changed).map(|h| h.periods), Some(vec![p]));
    // As some write it, with a fraction, or `24:00:00`: the day's end too; never a start.
    for end in ["23:59:59.9999999", "24:00:00"] {
        assert_eq!(
            from_xml(&PARIS.replace("17:00:00", end)).map(|h| h.periods),
            Some(vec![WorkPeriod { end: 24 * 60, ..from_xml(PARIS).unwrap().periods[0] }])
        );
    }
    assert_eq!(from_xml(&PARIS.replace("08:00:00", "24:00:00")), None);
}

#[test]
fn a_hostile_document_is_refused() {
    let long = PARIS.replace("kept", &"x".repeat(XML_MAX));
    let cut = PARIS.get(..PARIS.len() - 30).unwrap();
    let days = "Monday ".repeat(PERIODS_MAX + 1);
    let fortnight = "Monday ".repeat(PERIODS_MAX);
    for (why, bad) in [
        ("over 64 KB", long.as_str()),
        ("cut short", cut),
        ("cut in a tag", PARIS.get(..PARIS.len() - 3).unwrap()),
        ("ends that don't match", &PARIS.replace("</Extra>", "</Other>")),
        ("no time slot", &PARIS.replace("<TimeSlot><Start>08:00:00</Start><End>17:00:00</End></TimeSlot>", "")),
        ("no start", &PARIS.replace("<Start>08:00:00</Start>", "")),
        ("more names of days than a fortnight has", &PARIS.replace("Monday Tuesday Wednesday Thursday Friday", &days)),
        ("a bias past a day", &PARIS.replace("<Bias>-60</Bias><Standard>", "<Bias>1441</Bias><Standard>")),
        ("a bias past 32 bits", &PARIS.replace("<Bias>-60</Bias><Standard>", "<Bias>2147483648</Bias><Standard>")),
        ("a bias that isn't a number", &PARIS.replace("<Bias>-60</Bias><Standard>", "<Bias>x</Bias><Standard>")),
        ("a summer bias past a day", &PARIS.replace("<Bias>-60</Bias><ChangeDate>", "<Bias>-99999</Bias><ChangeDate>")),
        ("a zone not known here", &PARIS.replace("Romance Standard Time", "Mars Standard Time")),
        ("a zone's name too long", &PARIS.replace("Romance Standard Time", &format!("{}/Europe/Paris", "x".repeat(90)))),
        ("an end before the start", &PARIS.replace("17:00:00", "07:00:00")),
        ("no days", &PARIS.replace("Monday Tuesday Wednesday Thursday Friday", "")),
        ("an hour that isn't one", &PARIS.replace("08:00:00", "25:00:00")),
        ("a time that isn't one", &PARIS.replace("08:00:00", "8")),
        ("nothing", ""),
        ("not XML", "\u{0}\u{1}<<>>&&"),
    ] {
        assert_eq!(from_xml(bad), None, "{why}");
        assert_eq!(with_work(bad, WorkPeriod::default()), None, "{why}");
    }
    // As many names of days as a fortnight has are read.
    assert!(from_xml(&PARIS.replace("Monday Tuesday Wednesday Thursday Friday", &fortnight)).is_some());
}
