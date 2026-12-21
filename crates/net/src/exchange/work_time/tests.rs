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

/// A zone's name not known here (as an older Outlook or a Windows in another language writes it,
/// or another program): the document's bias and changes of clocks place the hours, as Microsoft
/// Graph's are; changed in place, it keeps the name it had. With no bias, the name was all it
/// had: none that can be read.
#[test]
fn a_zone_named_as_nothing_known_here_is_placed_by_its_bias() {
    let named = from_xml(PARIS).unwrap();
    for name in ["Paris, Madrid", "Mars Standard Time", &format!("{}/Europe/Paris", "x".repeat(90))] {
        let local = PARIS.replace("Romance Standard Time", name);
        let h = from_xml(&local).unwrap_or_else(|| panic!("{name}: not read"));
        assert_eq!((&h.periods, &h.zone), (&named.periods, &WorkZone { name: None, ..named.zone.clone() }), "{name}");
        // 1 July 2026 is summer there (UTC+2), 1 January winter (UTC+1).
        assert_eq!((h.zone.offset_at(1_782_864_000), h.zone.offset_at(1_767_225_600)), (2 * 3600, 3600), "{name}");
        let p = WorkPeriod { days: MONDAY_TO_FRIDAY, start: 7 * 60, end: 15 * 60 };
        let doc = with_work(&local, p).unwrap_or_else(|| panic!("{name}: not changed in place"));
        assert!(doc.contains(&format!("<Name>{name}</Name>")), "{doc}");
        assert_eq!(from_xml(&doc), Some(WorkHours { periods: vec![p], zone: h.zone }), "{name}");
    }
    let no_bias = PARIS.replace("<TimeZone><Bias>-60</Bias>", "<TimeZone>").replace("Romance Standard Time", "Paris, Madrid");
    assert_eq!(from_xml(&no_bias), None);
}

/// A change of clocks as EWS's schema writes one (`SerializableTimeZoneTime`: the time, the order,
/// the month and the weekday's name in the element itself), with a zone's name not known here:
/// the document is read, in the summer time it gives.
#[test]
fn a_zone_named_as_nothing_known_here_keeps_the_changes_of_clocks_ews_writes() {
    let named = from_xml(PARIS).unwrap();
    let ews = PARIS
        .replace("Standard>", "StandardTime>")
        .replace("DaylightSavings>", "DaylightTime>")
        .replace("Romance Standard Time", "Heure de Nulle-Part")
        .replace(
            "<ChangeDate><Time>03:00:00</Time><Date>0000/10/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate>",
            "<Time>03:00:00</Time><DayOrder>5</DayOrder><Month>10</Month><DayOfWeek>Sunday</DayOfWeek>",
        )
        .replace(
            "<ChangeDate><Time>02:00:00</Time><Date>0000/03/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate>",
            "<Time>02:00:00</Time><DayOrder>5</DayOrder><Month>3</Month><DayOfWeek>Sunday</DayOfWeek>",
        );
    assert!(!ews.contains("ChangeDate") && ews.contains("Nulle-Part"), "{ews}");
    let h = from_xml(&ews).unwrap();
    assert_eq!((&h.periods, &h.zone), (&named.periods, &WorkZone { name: None, ..named.zone.clone() }));
    assert_eq!((h.zone.offset_at(JULY), h.zone.offset_at(JANUARY)), (2 * 3600, 3600), "summer time as the document says");
    // Its hours changed in place, its zone stays as it was written.
    let p = WorkPeriod { days: MONDAY_TO_FRIDAY, start: 7 * 60, end: 15 * 60 };
    let doc = with_work(&ews, p).unwrap();
    assert!(doc.contains("<DayOrder>5</DayOrder><Month>3</Month>") && doc.contains("Nulle-Part"), "{doc}");
    assert_eq!(from_xml(&doc), Some(WorkHours { periods: vec![p], zone: h.zone.clone() }));
    // Month 0: the clocks never change.
    let fixed = ews.replace("<Month>10</Month>", "<Month>0</Month>").replace("<Month>3</Month>", "<Month>0</Month>");
    let fixed = from_xml(&fixed).unwrap();
    assert_eq!((fixed.zone.standard, fixed.zone.daylight, fixed.zone.offset_at(JULY)), (None, None, 3600));
    // Hostile: one of the two changes that isn't one is no summer time to place hours by.
    for (good, bad) in [
        ("<Month>3</Month>", "<Month>13</Month>"),
        ("<Month>3</Month>", "<Month>99999999999</Month>"),
        ("<DayOrder>5</DayOrder><Month>3</Month>", "<DayOrder>9</DayOrder><Month>3</Month>"),
        ("<Month>3</Month><DayOfWeek>Sunday</DayOfWeek>", "<Month>3</Month><DayOfWeek>Caturday</DayOfWeek>"),
        ("<Time>02:00:00</Time>", "<Time>99:99</Time>"),
        ("<Time>02:00:00</Time>", ""),
    ] {
        assert!(ews.contains(good), "{good}");
        assert_eq!(from_xml(&ews.replace(good, bad)), None, "{bad}");
    }
}

/// Made in another zone, the document keeps what it doesn't understand, in its zone and beside
/// it, and reads back as written; one whose zone can't be found is made again from nothing.
#[test]
fn a_document_in_another_zone_keeps_what_it_does_not_understand() {
    let p = WorkPeriod { days: MONDAY_TO_FRIDAY, start: 9 * 60, end: 18 * 60 };
    let sydney = WorkZone::of_zone(&quatrelle_model::zone::Zone::named("Australia/Sydney").unwrap(), 2026);
    let outlook = PARIS.replace("</WorkDays>", "</WorkDays><Later>kept too</Later>");
    let doc = with_work_in(&outlook, p, &sydney).unwrap();
    assert!(doc.contains("<Extra kind=\"x\">kept</Extra>") && doc.contains("<Later>kept too</Later>"), "{doc}");
    assert!(doc.contains("<Name>AUS Eastern Standard Time</Name>") && !doc.contains("Romance"), "{doc}");
    assert_eq!(from_xml(&doc), Some(WorkHours { periods: vec![p], zone: sydney.clone() }));
    // Its zone's elements in any order, or EWS's names for them: each written once, in its place.
    let shuffled = PARIS
        .replace("<Name>Romance Standard Time</Name>", "")
        .replace("<TimeZone><Bias>-60</Bias>", "<TimeZone><Name>Romance Standard Time</Name>")
        .replace("<Extra kind=\"x\">kept</Extra></TimeZone>", "<Extra kind=\"x\">kept</Extra><Bias>-60</Bias></TimeZone>")
        .replace("Standard>", "StandardTime>")
        .replace("DaylightSavings>", "DaylightTime>");
    assert!(from_xml(&shuffled).is_some(), "{shuffled}");
    let doc = with_work_in(&shuffled, p, &sydney).unwrap();
    assert_eq!(from_xml(&doc), Some(WorkHours { periods: vec![p], zone: sydney.clone() }));
    assert!(doc.contains("<Extra kind=\"x\">kept</Extra>") && doc.matches("<Name>").count() == 1, "{doc}");
    assert!(!doc.contains("StandardTime>") && !doc.contains("DaylightTime>"), "{doc}");
    // In a zone with no summer time: no changes of clocks left from the one before.
    let tokyo = WorkZone::of_zone(&quatrelle_model::zone::Zone::named("Asia/Tokyo").unwrap(), 2026);
    assert_eq!(with_work_in(PARIS, p, &tokyo).and_then(|d| from_xml(&d)), Some(WorkHours { periods: vec![p], zone: tokyo }));
    // No zone in it, or one that isn't read: not changed so (made again by the caller).
    let no_zone = PARIS.get(..PARIS.find("<TimeZone>").unwrap()).unwrap().to_string() + PARIS.get(PARIS.find("<TimeSlot>").unwrap()..).unwrap();
    assert!(from_xml(&no_zone).is_some());
    assert_eq!(with_work_in(&no_zone, p, &sydney), None);
    assert_eq!(with_work_in("<Root/>", p, &sydney), None);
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
        (
            "a zone not known here, with no bias",
            &PARIS.replace("<TimeZone><Bias>-60</Bias>", "<TimeZone>").replace("Romance Standard Time", "Mars Standard Time"),
        ),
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

/// Graph's `workingHours` as a Microsoft 365 mailbox gives them, `days` from `start` to `end`
/// in `zone`.
fn graph(days: serde_json::Value, start: &str, end: &str, zone: serde_json::Value) -> serde_json::Value {
    serde_json::json!({"daysOfWeek": days, "startTime": start, "endTime": end, "timeZone": zone})
}

#[test]
fn a_graph_working_hours_is_read() {
    use serde_json::json;
    let mut v = graph(json!(["monday", "Tuesday", "friday"]), "09:00:00.0000000", "18:30:00.0000000", json!({"name": "W. Europe Standard Time"}));
    v["@odata.context"] = json!("https://graph.microsoft.com/v1.0/$metadata#users('1')/mailboxSettings/workingHours");
    let h = from_graph(&v).unwrap();
    assert_eq!(h.periods, [WorkPeriod { days: 0b001_0011, start: 9 * 60, end: 18 * 60 + 30 }]);
    assert_eq!(h.zone, WorkZone { name: Some("W. Europe Standard Time".into()), ..WorkZone::default() });
    // Placed by its name: 1 July 2026 is summer there (UTC+2), 1 January winter (UTC+1).
    assert_eq!((h.zone.offset_at(1_782_864_000), h.zone.offset_at(1_767_225_600)), (2 * 3600, 3600));
    // Written: the days in lower case, the times as Graph writes them, the zone as given.
    let out = graph_hours(h.periods[0], v["timeZone"].clone());
    assert_eq!(out, graph(json!(["monday", "tuesday", "friday"]), "09:00:00.0000000", "18:30:00.0000000", v["timeZone"].clone()));
    assert_eq!(from_graph(&out), Some(h.clone()));
    // No zone to give: none written (Graph keeps the mailbox's).
    assert_eq!(graph_hours(h.periods[0], serde_json::Value::Null).get("timeZone"), None);
    // A day's end at midnight is written as its last second, read back as the day's end;
    // `24:00:00` is read as an end too, never as a start.
    let late = WorkPeriod { days: 1 << 6, start: 18 * 60, end: 24 * 60 };
    let out = graph_hours(late, json!({"name": "UTC"}));
    assert_eq!((out["daysOfWeek"].clone(), out["endTime"].as_str()), (json!(["sunday"]), Some("23:59:59.0000000")));
    assert_eq!(from_graph(&out).map(|h| h.periods), Some(vec![late]));
    let midnight = graph(json!(["sunday"]), "18:00:00", "24:00:00.0000000", json!({"name": "UTC"}));
    assert_eq!(from_graph(&midnight).map(|h| h.periods), Some(vec![late]));
    // Days it doesn't know passed over; a zone by its IANA name.
    let odd = from_graph(&graph(json!(["monday", "caturday", 7, null]), "08:00", "17:00", json!({"name": "Asia/Tokyo"}))).unwrap();
    assert_eq!((odd.periods[0].days, odd.zone.offset_at(0)), (0b000_0001, 9 * 3600));
}

/// What Graph gives is hostile: a work time that can't be worked, or a zone that can't place
/// it, is none that can be read (the work time set here stays), never hours placed wrong.
#[test]
fn a_hostile_graph_working_hours_is_refused_or_clamped() {
    use serde_json::json;
    let ok = || graph(json!(["monday"]), "08:00:00.0000000", "17:00:00.0000000", json!({"name": "UTC"}));
    assert!(from_graph(&ok()).is_some());
    let with = |k: &str, v: serde_json::Value| {
        let mut x = ok();
        x[k] = v;
        x
    };
    let zone = |z: serde_json::Value| with("timeZone", z);
    let custom =
        |bias: serde_json::Value| zone(json!({"@odata.type": "#microsoft.graph.customTimeZone", "bias": bias, "name": "Customized Time Zone"}));
    let mut no_zone = ok();
    no_zone.as_object_mut().unwrap().remove("timeZone");
    for (why, bad) in [
        ("days that aren't a list", with("daysOfWeek", json!("monday"))),
        ("no days", with("daysOfWeek", json!([]))),
        ("no day the week has", with("daysOfWeek", json!(["funday", 7, null]))),
        ("more names of days than a fortnight has", with("daysOfWeek", json!(vec!["monday"; PERIODS_MAX + 1]))),
        ("an hour that isn't one", with("startTime", json!("99:99"))),
        ("a start at the day's end", with("startTime", json!("24:00:00.0000000"))),
        ("an end past the day", with("endTime", json!("24:00:01"))),
        ("a time that isn't text", with("startTime", json!(800))),
        ("no start", with("startTime", serde_json::Value::Null)),
        ("an end before the start", with("endTime", json!("07:00:00.0000000"))),
        ("no zone", no_zone),
        ("a zone that isn't one", zone(json!("UTC"))),
        ("a zone not known here", zone(json!({"name": "Mars Standard Time"}))),
        ("a zone's name of 10 000 characters", zone(json!({"name": "x".repeat(10_000)}))),
        ("a known zone's name past 100 characters", zone(json!({"name": format!("{}/Europe/Paris", "x".repeat(100))}))),
        ("a zone's name that isn't text", zone(json!({"name": 5}))),
        ("a bias past 32 bits", custom(json!(2_147_483_648_i64))),
        ("a bias past a day", custom(json!(1441))),
        ("a bias that isn't a whole number", custom(json!(480.5))),
        ("a bias that isn't a number", custom(json!("480"))),
        ("not an object", json!([1, 2])),
        ("nothing", serde_json::Value::Null),
    ] {
        assert_eq!(from_graph(&bad), None, "{why}");
    }
    // As many names of days as a fortnight has are read.
    assert!(from_graph(&with("daysOfWeek", json!(vec!["monday"; PERIODS_MAX]))).is_some());
}

/// Pacific time as Outlook on the web keeps a zone of the user's own making (Graph's
/// `customTimeZone`, as Graph's example of `getSchedule` gives it: bias 480, daylightBias -60),
/// with the changes of clocks Windows writes for it: summer from the second Sunday of March,
/// back on the first Sunday of November, at 02:00.
fn custom_pacific() -> serde_json::Value {
    serde_json::json!({"@odata.type": "#microsoft.graph.customTimeZone", "bias": 480, "name": "Customized Time Zone",
        "standardOffset": {"time": "02:00:00.0000000", "dayOccurrence": 1, "dayOfWeek": "sunday", "month": 11, "year": 0},
        "daylightOffset": {"time": "02:00:00.0000000", "dayOccurrence": 2, "dayOfWeek": "sunday", "month": 3, "year": 0, "daylightBias": -60}})
}

/// 1 July 2026 and 1 January 2026, 00:00 UTC: summer and winter in the north.
const JULY: i64 = 1_782_864_000;
const JANUARY: i64 = 1_767_225_600;

#[test]
fn a_graph_custom_time_zone_is_read_with_its_summer_time() {
    use serde_json::json;
    let h = from_graph(&graph(json!(["monday"]), "08:00:00.0000000", "16:00:00.0000000", custom_pacific())).unwrap();
    // Minutes west of UTC, as Windows counts; its name names no zone, so it isn't kept.
    assert_eq!((h.zone.bias, h.zone.name.as_deref()), (480, None));
    assert_eq!(h.zone.daylight, Some(ClockChange { bias: -60, month: 3, order: 2, weekday: 6, minute: 120 }));
    assert_eq!(h.zone.standard, Some(ClockChange { bias: 0, month: 11, order: 1, weekday: 6, minute: 120 }));
    // Summer: UTC−7; winter: UTC−8.
    assert_eq!((h.zone.offset_at(JULY), h.zone.offset_at(JANUARY)), (-25_200, -28_800));
    // Summer starts on 8 March 2026 (the second Sunday) at 02:00, 10:00 UTC.
    let march_8 = 1_772_928_000;
    assert_eq!((h.zone.offset_at(march_8 + 9 * 3600), h.zone.offset_at(march_8 + 11 * 3600)), (-28_800, -25_200));
    // Its hours there: 08:00 to 16:00 is 15:00 to 23:00 UTC on 29 June 2026, a Monday.
    let monday = JULY - 2 * 86_400;
    assert_eq!(h.spans(monday, monday + 86_400), [(monday + 15 * 3600, monday + 23 * 3600)]);
    // Given back to Graph as a zone of its own: read back the same.
    assert_eq!(graph_zone(&graph_zone_value(&h.zone)), Some(h.zone.clone()));
    // A name known here, given with a zone of the user's own: it places the hours.
    let mut named = custom_pacific();
    named["name"] = json!("Tokyo Standard Time");
    let tokyo = graph_zone(&named).unwrap();
    assert_eq!((tokyo.name.as_deref(), tokyo.offset_at(JULY)), (Some("Tokyo Standard Time"), 9 * 3600));
    assert_eq!(graph_zone_value(&tokyo), json!({"name": "Tokyo Standard Time"}));
    // One with no changes of clocks: its offset all year.
    let fixed = graph_zone(&json!({"@odata.type": "#microsoft.graph.customTimeZone", "bias": -330})).unwrap();
    assert_eq!((fixed.offset_at(JULY), fixed.offset_at(JANUARY)), (19_800, 19_800));
    assert_eq!(graph_zone(&graph_zone_value(&fixed)), Some(fixed));
}

/// A change of clocks alone (one without the other, one of a single year, or none: month 0, as
/// Windows writes a zone whose clocks never change) leaves the zone's standard time all year; a
/// change that isn't one places no hours at all, rather than hours placed wrong.
#[test]
fn a_change_of_clocks_alone_leaves_standard_time() {
    use serde_json::json;
    let read = |z: serde_json::Value| from_graph(&graph(json!(["monday"]), "08:00", "16:00", z)).map(|h| h.zone);
    let without = |k: &str| {
        let mut z = custom_pacific();
        z.as_object_mut().unwrap().remove(k);
        z
    };
    let changed = |k: &str, field: &str, v: serde_json::Value| {
        let mut z = custom_pacific();
        z[k][field] = v;
        z
    };
    for (why, z) in [
        ("summer time with no end", without("standardOffset")),
        ("an end of summer time with no start", without("daylightOffset")),
        ("summer time of a single year", changed("daylightOffset", "year", json!(2026))),
        ("an end of summer time of a single year", changed("standardOffset", "year", json!(2026))),
        ("no changes, as Windows writes them", changed("daylightOffset", "month", json!(0))),
    ] {
        let zone = read(z).unwrap_or_else(|| panic!("{why}: read"));
        assert_eq!((zone.standard, zone.daylight, zone.offset_at(JULY), zone.offset_at(JANUARY)), (None, None, -28_800, -28_800), "{why}");
    }
    for (why, z) in [
        ("a month that isn't one", changed("daylightOffset", "month", json!(13))),
        ("an order that isn't one", changed("daylightOffset", "dayOccurrence", json!(9))),
        ("a weekday that isn't one", changed("standardOffset", "dayOfWeek", json!("funday"))),
        ("a time that isn't one", changed("standardOffset", "time", json!("99:99"))),
        ("a summer bias past a day", changed("daylightOffset", "daylightBias", json!(-99_999))),
        ("a summer bias that isn't a number", changed("daylightOffset", "daylightBias", json!("-60"))),
        ("a change that isn't one", {
            let mut z = custom_pacific();
            z["standardOffset"] = json!(5);
            z
        }),
    ] {
        assert_eq!(read(z), None, "{why}");
    }
}

/// A zone said by its name alone, its changes of clocks left out or written in a way not read
/// here (dates with dashes): a name known here says it all, summer time included, the changes
/// kept as none. 08:45 to 16:45, Monday to Thursday, Paris time: 06:45 to 14:45 UTC in July,
/// 07:45 to 15:45 in January.
#[test]
fn a_zone_known_by_its_name_alone_keeps_its_summer_time() {
    let left_out = PARIS
        .replace("<Standard><Bias>0</Bias><ChangeDate><Time>03:00:00</Time><Date>0000/10/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></Standard>", "")
        .replace(
            "<DaylightSavings><Bias>-60</Bias><ChangeDate><Time>02:00:00</Time><Date>0000/03/05</Date><DayOfWeek>0</DayOfWeek></ChangeDate></DaylightSavings>",
            "",
        );
    let dashed = PARIS.replace("0000/10/05", "0000-10-05").replace("0000/03/05", "0000-03-05");
    // Mondays: 6 July 2026 (summer) and 5 January 2026 (winter), at midnight UTC.
    let (july, january) = (1_783_296_000, 1_767_571_200);
    for (what, doc) in [("changes left out", left_out), ("dates with dashes", dashed)] {
        let doc = doc.replace("08:00:00", "08:45:00").replace("17:00:00", "16:45:00").replace(" Friday", "");
        let h = from_xml(&doc).unwrap_or_else(|| panic!("{what}: not read"));
        assert_eq!((h.zone.standard, h.zone.daylight, h.zone.name.as_deref()), (None, None, Some("Romance Standard Time")), "{what}");
        assert_eq!(h.periods, [WorkPeriod { days: 0b000_1111, start: 8 * 60 + 45, end: 16 * 60 + 45 }], "{what}");
        assert_eq!(h.spans(july, july + 86_400), [(july + 6 * 3600 + 45 * 60, july + 14 * 3600 + 45 * 60)], "{what}: summer");
        assert_eq!(h.spans(january, january + 86_400), [(january + 7 * 3600 + 45 * 60, january + 15 * 3600 + 45 * 60)], "{what}: winter");
    }
}
