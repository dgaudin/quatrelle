// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! When a colleague works, as Microsoft Graph gives it beside their free/busy time (a
//! `scheduleInformation`'s `workingHours`): their days, the hours they start and end, and their
//! zone, by name or one of their own making with its changes of clocks
//! ([`graph_zone`](crate::work_time::graph_zone), as the mailbox's own work time is read).
//!
//! What's hostile in it: lists of any length, times that aren't ones, a zone named anything,
//! offsets of any size. Kept: the days the week has, times as Graph writes them (`24:00` as an
//! end only), and a zone that can place them (known here by a name of 100 characters at most, or
//! one of their own within a day); else no hours at all, never hours placed wrong.

use quatrelle_model::pim::work_hours::{WorkHours, WorkPeriod, clock_minute};
use serde_json::Value;

/// The days as Graph names them, Monday first (`WorkPeriod::days`' order).
const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
/// The most names of days looked at.
const DAYS_READ: usize = 64;

/// When someone works, from their entry of a `getSchedule` answer: none when it doesn't say,
/// names no day, has no hours that can be read or a zone not known here.
pub fn work_in(v: &Value) -> Option<WorkHours> {
    let w = v.get("workingHours")?;
    let days = w
        .get("daysOfWeek")?
        .as_array()?
        .iter()
        .take(DAYS_READ)
        .filter_map(Value::as_str)
        .filter_map(|d| DAYS.iter().position(|x| x.eq_ignore_ascii_case(d.trim())))
        .fold(0u8, |m, i| m | (1 << i));
    let start = clock_minute(w.get("startTime")?.as_str()?, false)?;
    let end = clock_minute(w.get("endTime")?.as_str()?, true)?;
    let zone = crate::work_time::graph_zone(w.get("timeZone")?)?;
    WorkHours { periods: vec![WorkPeriod { days, start, end }], zone }.kept()
}

#[cfg(test)]
mod tests {
    use quatrelle_model::pim::work_hours::MONDAY_TO_FRIDAY;
    use serde_json::json;

    use super::*;
    use crate::fakes::fake_graph::{Data, TOKEN, serve};

    fn hours(days: Value, start: &str, end: &str, zone: &str) -> Value {
        json!({"workingHours": {"daysOfWeek": days, "startTime": start, "endTime": end, "timeZone": {"name": zone}}})
    }

    /// Through the fake server: a colleague's working hours come with their free/busy time, in
    /// their zone; someone whose answer has none has none.
    #[test]
    fn graph_availability_carries_the_colleagues_working_hours() {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        let weekdays = json!(["monday", "tuesday", "wednesday", "thursday", "friday"]);
        let ana = hours(weekdays, "08:00:00.0000000", "17:00:00.0000000", "Romance Standard Time");
        d.schedule_hours.push(("ana@example.com".into(), ana["workingHours"].clone()));
        let server = serve(d);
        let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
        let from = quatrelle_jmap::utc_date("2026-11-16T00:00:00Z").unwrap();
        let out = super::super::availability(&c, &["ana@example.com".into(), "bob@example.org".into()], from, from + 86_400).unwrap();
        let work = out[0].work.as_ref().expect("ana's hours");
        assert_eq!(work.periods, [WorkPeriod { days: MONDAY_TO_FRIDAY, start: 480, end: 1020 }]);
        assert_eq!((work.zone.offset_at(from), work.zone.offset_at(from - 140 * 86_400)), (3600, 7200), "Paris, winter and summer");
        assert_eq!(work.spans(from, from + 86_400), [(from + 7 * 3600, from + 16 * 3600)]);
        assert_eq!(out[1].work, None);
    }

    /// A zone this computer doesn't know, or none, gives no working hours: no shading rather
    /// than shading placed as if they were in UTC. Hostile lists and times are kept small.
    #[test]
    fn an_unknown_zone_gives_no_working_hours() {
        let monday = || json!(["monday"]);
        assert_eq!(work_in(&hours(monday(), "08:00", "17:00", "Mars Standard Time")), None);
        assert_eq!(work_in(&hours(monday(), "08:00", "17:00", "")), None);
        assert_eq!(work_in(&hours(monday(), "08:00", "17:00", &"Tokyo Standard Time".repeat(10))), None, "a name too long");
        assert_eq!(work_in(&json!({"workingHours": {"daysOfWeek": ["monday"], "startTime": "08:00", "endTime": "17:00"}})), None);
        let tokyo = work_in(&hours(monday(), "08:00", "17:00", "Tokyo Standard Time")).unwrap();
        assert_eq!(tokyo.zone.offset_at(0), 9 * 3600);
        // 24:00 as an end, never past it; an end before its start; no day the week has.
        assert_eq!(work_in(&hours(monday(), "00:00:00.0000000", "24:00:00.0000000", "UTC")).map(|w| w.periods[0].end), Some(1440));
        for (days, start, end) in [
            (monday(), "08:00", "25:00:00"),
            (monday(), "24:00", "24:00"),
            (monday(), "17:00", "08:00"),
            (monday(), "99:99", "17:00"),
            (json!(["funday", 7, null]), "08:00", "17:00"),
            (json!("monday"), "08:00", "17:00"),
        ] {
            assert_eq!(work_in(&hours(days.clone(), start, end, "UTC")), None, "{days} {start} {end}");
        }
        let many: Vec<Value> = (0..100_000).map(|n| json!(DAYS[n % 7])).collect();
        assert_eq!(work_in(&hours(json!(many), "08:00", "17:00", "UTC")).map(|w| w.periods[0].days), Some(0b111_1111));
        assert_eq!(work_in(&json!({"workingHours": "junk"})), None);
    }

    /// A colleague's zone of their own making (Outlook on the web's "Customized Time Zone") is
    /// placed by its offset and changes of clocks: their hours off are shaded where they are, not
    /// taken for UTC's (nor left out).
    #[test]
    fn a_colleagues_custom_zone_is_no_longer_taken_for_utc() {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        let pacific = json!({"@odata.type": "#microsoft.graph.customTimeZone", "bias": 480, "name": "Customized Time Zone",
            "standardOffset": {"time": "02:00:00.0000000", "dayOccurrence": 1, "dayOfWeek": "sunday", "month": 11, "year": 0},
            "daylightOffset": {"time": "02:00:00.0000000", "dayOccurrence": 2, "dayOfWeek": "sunday", "month": 3, "year": 0, "daylightBias": -60}});
        let ana = json!({"daysOfWeek": ["monday"], "startTime": "09:00:00.0000000", "endTime": "17:00:00.0000000", "timeZone": pacific});
        d.schedule_hours.push(("ana@example.com".into(), ana));
        let server = serve(d);
        let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
        // Mondays 2 November 2026 (winter there, UTC−8) and 26 October (summer, UTC−7): 09:00 to
        // 17:00 there is 17:00 to 01:00 UTC, then 16:00 to 00:00.
        for (monday, start) in [("2026-11-02", 17), ("2026-10-26", 16)] {
            let from = quatrelle_jmap::utc_date(&format!("{monday}T00:00:00Z")).unwrap();
            let out = super::super::availability(&c, &["ana@example.com".into()], from, from + 86_400).unwrap();
            let work = out.first().and_then(|a| a.work.clone()).expect("her hours");
            assert_eq!(work.spans(from - 86_400, from + 2 * 86_400), [(from + start * 3600, from + (start + 8) * 3600)], "{monday}");
            // Her hours off that day, as the Scheduling Assistant shades them.
            let off = quatrelle_model::pim::work_hours::outside(&work.spans(from, from + 86_400), from, from + 86_400);
            assert_eq!(off, [(from, from + start * 3600)], "{monday}");
        }
    }
}
