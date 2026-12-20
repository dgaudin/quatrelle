// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! When a colleague works, as Exchange gives it beside their free/busy time (a `FreeBusyView`'s
//! `WorkingHours`): their zone, as the availability service writes one (a bias and two changes
//! of clocks), and each period's days and minutes there.
//!
//! What's hostile in it: as many periods as it likes, numbers of any size, names of days and
//! times of day that aren't ones. Kept: [`PERIODS_MAX`] periods at most, biases within a day,
//! days and times as the schema names them; anything else in the zone and there are no hours
//! at all, never hours placed wrong.

use quatrelle_model::pim::work_hours::{BIAS_MAX, ClockChange, PERIODS_MAX, WorkHours, WorkPeriod, WorkZone, clock_minute};

use crate::ews::El;

/// The days of the week as the schema names them, Monday first (`WorkPeriod::days`' order).
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/// The most `WorkingPeriod`s looked at, and day names read in one.
const PERIODS_READ: usize = 64;
const DAY_NAMES_READ: usize = 16;

/// When someone works, from their `FreeBusyResponse`: none when it doesn't say, has no period
/// that can be read, or a zone that can't place them.
pub fn work_in(r: &El) -> Option<WorkHours> {
    let w = r.child("FreeBusyView")?.child("WorkingHours")?;
    let z = w.child("TimeZone")?;
    let zone = WorkZone { bias: bias(z)?, standard: change(z, "StandardTime")?, daylight: change(z, "DaylightTime")?, name: None };
    let periods = w.child("WorkingPeriodArray")?.children("WorkingPeriod").take(PERIODS_READ).filter_map(period).take(PERIODS_MAX).collect();
    WorkHours { periods, zone }.kept()
}

/// An element's `Bias`, in minutes, held within a day.
fn bias(e: &El) -> Option<i32> {
    let minutes = e.text_of("Bias")?.trim().parse::<i64>().ok()?;
    i32::try_from(minutes.clamp(-i64::from(BIAS_MAX), i64::from(BIAS_MAX))).ok()
}

/// A zone's `StandardTime` or `DaylightTime`: `Some(None)` when it has none; `None` when it
/// has one that can't be read.
fn change(zone: &El, name: &str) -> Option<Option<ClockChange>> {
    let Some(c) = zone.child(name) else { return Some(None) };
    let number = |n: &str| c.text_of(n).and_then(|v| v.trim().parse::<u32>().ok());
    let month = number("Month")?;
    // Month 0: the clocks never change (what's beside it says nothing).
    if month == 0 {
        return Some(Some(ClockChange { bias: bias(c)?, ..Default::default() }));
    }
    let day = c.text_of("DayOfWeek")?.trim();
    Some(Some(ClockChange {
        bias: bias(c)?,
        month,
        order: number("DayOrder")?,
        weekday: u32::try_from(DAYS.iter().position(|d| d.eq_ignore_ascii_case(day))?).ok()?,
        minute: u32::from(clock_minute(c.text_of("Time")?, false)?),
    }))
}

/// A `WorkingPeriod`: its days (the schema's names; `Day`, `Weekday` and `WeekendDay` for
/// several; others passed over) and minutes past midnight, ending after it starts.
fn period(p: &El) -> Option<WorkPeriod> {
    let days = p.text_of("DayOfWeek")?.split_whitespace().take(DAY_NAMES_READ).fold(0u8, |m, d| {
        m | match d {
            _ if d.eq_ignore_ascii_case("Day") => 0b111_1111,
            _ if d.eq_ignore_ascii_case("Weekday") => 0b001_1111,
            _ if d.eq_ignore_ascii_case("WeekendDay") => 0b110_0000,
            _ => DAYS.iter().position(|x| x.eq_ignore_ascii_case(d)).map_or(0, |i| 1 << i),
        }
    });
    let minute = |n: &str| p.text_of(n).and_then(|v| v.trim().parse::<u16>().ok());
    let (start, end) = (minute("StartTimeInMinutes")?, minute("EndTimeInMinutes")?);
    (days != 0 && start < end && end <= 24 * 60).then_some(WorkPeriod { days, start, end })
}

#[cfg(test)]
mod tests {
    use quatrelle_model::pim::work_hours::MONDAY_TO_FRIDAY;

    use super::*;
    use crate::fakes::fake_ews::{DOMAIN, Data, PASSWORD, USER, serve};

    /// Central Europe as Exchange writes it: an hour east, summer time from March's last
    /// Sunday 02:00 to October's last Sunday 03:00.
    fn central_europe(periods: &str) -> String {
        format!(
            "<t:WorkingHours><t:TimeZone><t:Bias>-60</t:Bias>\
             <t:StandardTime><t:Bias>0</t:Bias><t:Time>03:00:00</t:Time><t:DayOrder>5</t:DayOrder><t:Month>10</t:Month><t:DayOfWeek>Sunday</t:DayOfWeek></t:StandardTime>\
             <t:DaylightTime><t:Bias>-60</t:Bias><t:Time>02:00:00</t:Time><t:DayOrder>5</t:DayOrder><t:Month>3</t:Month><t:DayOfWeek>Sunday</t:DayOfWeek></t:DaylightTime>\
             </t:TimeZone><t:WorkingPeriodArray>{periods}</t:WorkingPeriodArray></t:WorkingHours>"
        )
    }

    fn period(days: &str, start: &str, end: &str) -> String {
        format!(
            "<t:WorkingPeriod><t:DayOfWeek>{days}</t:DayOfWeek><t:StartTimeInMinutes>{start}</t:StartTimeInMinutes><t:EndTimeInMinutes>{end}</t:EndTimeInMinutes></t:WorkingPeriod>"
        )
    }

    /// A `FreeBusyResponse` around a `WorkingHours`.
    fn response(hours: &str) -> El {
        let doc = crate::ews::parse(&format!(
            "<m:FreeBusyResponse xmlns:m=\"m\" xmlns:t=\"t\"><m:FreeBusyView><t:FreeBusyViewType>Detailed</t:FreeBusyViewType>{hours}</m:FreeBusyView></m:FreeBusyResponse>"
        ));
        doc.child("FreeBusyResponse").cloned().expect("the response")
    }

    /// Through the fake server: a colleague's working hours come with their free/busy time, in
    /// their zone; someone whose server says none has none.
    #[test]
    fn ews_availability_carries_the_colleagues_working_hours() {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        d.work_time.working_hours.push(("ana@example.com".into(), central_europe(&period("Weekday", "480", "1020"))));
        let server = serve(d);
        let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@example.com").unwrap();
        let from = quatrelle_jmap::utc_date("2026-11-16T00:00:00Z").unwrap();
        let out = super::super::availability(&c, &["ana@example.com".into(), "bob@example.org".into()], from, from + 86_400).unwrap();
        let work = out[0].work.as_ref().expect("ana's hours");
        assert_eq!(work.periods, [WorkPeriod { days: MONDAY_TO_FRIDAY, start: 480, end: 1020 }]);
        assert_eq!(work.zone.offset_at(from), 3600, "November: winter");
        assert_eq!(work.zone.offset_at(from - 140 * 86_400), 7200, "July: summer");
        assert_eq!(work.spans(from, from + 86_400), [(from + 7 * 3600, from + 16 * 3600)]);
        assert_eq!(out[1].work, None, "bob's server said nothing");
    }

    /// A hostile answer: too many periods, an absurd bias, unknown days, times past the day or
    /// the wrong way round; and zones that can't be read give no hours at all.
    #[test]
    fn a_hostile_working_hours_answer_is_kept_small() {
        let many: String = (0..100).map(|_| period("Monday", "480", "1020")).collect();
        let w = work_in(&response(&central_europe(&many))).unwrap();
        assert_eq!(w.periods.len(), PERIODS_MAX);
        let huge = central_europe(&period("Monday", "480", "1020")).replacen("<t:Bias>-60</t:Bias>", "<t:Bias>2147483647</t:Bias>", 1);
        assert_eq!(work_in(&response(&huge)).map(|w| w.zone.bias), Some(BIAS_MAX), "held within a day");
        let odd = [
            period("Funday Tuesday", "480", "1020"),
            period("Funday", "480", "1020"),
            period("Wednesday", "1020", "480"),
            period("Thursday", "0", "1440"),
            period("Friday", "0", "1500"),
            period("Saturday", "-60", "600"),
            period("Sunday", "x", "600"),
        ]
        .concat();
        let w = work_in(&response(&central_europe(&odd))).unwrap();
        assert_eq!(
            w.periods,
            [WorkPeriod { days: 1 << 1, start: 480, end: 1020 }, WorkPeriod { days: 1 << 3, start: 0, end: 1440 }],
            "24:00 as an end only"
        );
        let nothing = [period("Funday", "480", "1020"), period("Monday", "600", "600")].concat();
        assert_eq!(work_in(&response(&central_europe(&nothing))), None, "no period left");
        // Zones that can't place anyone: no hours rather than hours shaded wrong.
        let monday = period("Monday", "480", "1020");
        for (from, to) in [
            ("<t:Month>10</t:Month>", "<t:Month>13</t:Month>"),
            ("<t:DayOrder>5</t:DayOrder><t:Month>3</t:Month>", "<t:DayOrder>9</t:DayOrder><t:Month>3</t:Month>"),
            ("<t:Time>03:00:00</t:Time>", "<t:Time>25:00:00</t:Time>"),
            ("<t:Time>03:00:00</t:Time>", "<t:Time>24:00:00</t:Time>"),
            ("<t:DayOfWeek>Sunday</t:DayOfWeek></t:DaylightTime>", "<t:DayOfWeek>Weekday</t:DayOfWeek></t:DaylightTime>"),
            ("<t:Bias>-60</t:Bias><t:StandardTime>", "<t:Bias>west</t:Bias><t:StandardTime>"),
            ("<t:Bias>-60</t:Bias><t:StandardTime>", "<t:Bias>99999999999999999999</t:Bias><t:StandardTime>"),
            ("<t:Month>3</t:Month>", "<t:Month>0</t:Month>"),
        ] {
            let hours = central_europe(&monday).replacen(from, to, 1);
            assert_ne!(hours, central_europe(&monday), "{to}");
            assert_eq!(work_in(&response(&hours)), None, "{to}");
        }
        let without_zone = format!("<t:WorkingHours><t:WorkingPeriodArray>{monday}</t:WorkingPeriodArray></t:WorkingHours>");
        assert_eq!(work_in(&response(&without_zone)), None, "no zone: not taken for UTC");
        // A zone whose clocks never change, as Exchange writes one (Tokyo).
        let tokyo = "<t:WorkingHours><t:TimeZone><t:Bias>-540</t:Bias>\
             <t:StandardTime><t:Bias>0</t:Bias><t:Time>00:00:00</t:Time><t:DayOrder>0</t:DayOrder><t:Month>0</t:Month><t:DayOfWeek>Sunday</t:DayOfWeek></t:StandardTime>\
             <t:DaylightTime><t:Bias>0</t:Bias><t:Time>00:00:00</t:Time><t:DayOrder>0</t:DayOrder><t:Month>0</t:Month><t:DayOfWeek>Sunday</t:DayOfWeek></t:DaylightTime>\
             </t:TimeZone><t:WorkingPeriodArray>"
            .to_string()
            + &monday
            + "</t:WorkingPeriodArray></t:WorkingHours>";
        assert_eq!(work_in(&response(&tokyo)).map(|w| w.zone.offset_at(0)), Some(9 * 3600));
        assert_eq!(work_in(&response("")), None);
    }
}
