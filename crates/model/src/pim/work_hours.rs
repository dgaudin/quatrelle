// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! When someone works: their working days and hours, as Outlook's Work time keeps them, and the
//! spans of a window they work in, to shade the hours they don't.

use serde::{Deserialize, Serialize};

const DAY: i64 = 86_400;
/// The most days a window is looked through.
pub const DAYS_MAX: i64 = 400;
/// The most working periods kept of someone's week.
pub const PERIODS_MAX: usize = 14;

/// The most minutes a zone's bias, or a change of its clocks, moves it from UTC: a day.
pub const BIAS_MAX: i32 = 24 * 60;
/// The longest zone name kept.
pub const ZONE_NAME_MAX: usize = 100;
/// What begins the error of a mailbox's work time not reached (offline, a connection that
/// failed), as against a server that answered and keeps none that can be read: the engine asks
/// again with the next sync, and says nothing.
pub const WORK_TIME_UNREACHED: &str = "the mailbox couldn't be reached";

/// The weekday (0 Monday … 6 Sunday) of a local day (days since 1970-01-01).
fn weekday_index(day: i64) -> u32 {
    u32::try_from(day.saturating_add(3).rem_euclid(7)).unwrap_or(0)
}

/// The days of the week, Monday first, as `WorkPeriod::days` holds them (bit 0 Monday … bit 6
/// Sunday).
pub const MONDAY_TO_FRIDAY: u8 = 0b001_1111;

/// Some days of the week worked between two times of the day (minutes since midnight).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkPeriod {
    /// Bit 0 Monday … bit 6 Sunday.
    pub days: u8,
    pub start: u16,
    pub end: u16,
}

impl Default for WorkPeriod {
    /// Monday to Friday, 08:00 to 17:00, as Outlook starts.
    fn default() -> WorkPeriod {
        WorkPeriod { days: MONDAY_TO_FRIDAY, start: 8 * 60, end: 17 * 60 }
    }
}

impl WorkPeriod {
    /// Whether it's worked on a weekday (0 Monday … 6 Sunday).
    pub fn works_on(&self, weekday: u32) -> bool {
        weekday < 7 && self.days & (1 << weekday) != 0
    }

    /// Whether it's worked on the local `day` (days since 1970-01-01).
    pub fn works(&self, day: i64) -> bool {
        self.works_on(weekday_index(day))
    }
}

/// Where `periods` are worked between `from` and `to` (Unix seconds), each day's span apart, in
/// order: a local day's start and end placed by `offset_at` (seconds east of UTC at an instant).
/// A period that ends before it starts is none; a window is looked through for [`DAYS_MAX`] days
/// at most.
pub fn work_spans(periods: &[WorkPeriod], from: i64, to: i64, offset_at: impl Fn(i64) -> i64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    if to <= from {
        return out;
    }
    let first = from.saturating_add(offset_at(from)).div_euclid(DAY).saturating_sub(1);
    let last = to.saturating_add(offset_at(to)).div_euclid(DAY).saturating_add(1);
    let end = last.min(first.saturating_add(DAYS_MAX));
    if end < first {
        return out;
    }
    for day in first..=end {
        for p in periods.iter().take(PERIODS_MAX).filter(|p| p.works(day) && p.end > p.start) {
            let local = |m: u16| day.saturating_mul(DAY).saturating_add(i64::from(m) * 60);
            let (a, b) = (local(p.start), local(p.end));
            let (a, b) = (a.saturating_sub(offset_at(a.saturating_sub(offset_at(a)))), b.saturating_sub(offset_at(b.saturating_sub(offset_at(b)))));
            let (a, b) = (a.max(from), b.min(to));
            if a < b {
                out.push((a, b));
            }
        }
    }
    out.sort_unstable();
    out
}

/// Where two lists of spans (each in order, apart) both are: when two people both work.
pub fn overlap(a: &[(i64, i64)], b: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while let (Some(x), Some(y)) = (a.get(i), b.get(j)) {
        let (from, to) = (x.0.max(y.0), x.1.min(y.1));
        if from < to {
            out.push((from, to));
        }
        if x.1 < y.1 { i += 1 } else { j += 1 }
    }
    out
}

/// What of `from` to `to` lies outside the spans (in order, apart): the hours not worked.
pub fn outside(spans: &[(i64, i64)], from: i64, to: i64) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut at = from;
    for (a, b) in spans.iter().copied() {
        if a > at {
            out.push((at, a.min(to)));
        }
        at = at.max(b);
        if at >= to {
            break;
        }
    }
    if at < to {
        out.push((at, to));
    }
    out.retain(|(a, b)| a < b);
    out
}

/// Stretches merged where they meet or overlap, in order; empty or backwards ones dropped.
pub fn merged(mut spans: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    spans.retain(|(a, b)| b > a);
    spans.sort_unstable();
    let mut out: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
    for (a, b) in spans {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// A time of day as a server writes one (`08:30`, `08:30:00`, `08:30:00.0000000`), in minutes
/// past midnight: digits only, two of them for the minutes and seconds, nothing after the
/// fraction. `24:00` is a time only where it ends a day (`end_of_day`), with nothing after it.
pub fn clock_minute(text: &str, end_of_day: bool) -> Option<u16> {
    let digits = |x: &str, n: std::ops::RangeInclusive<usize>| n.contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit());
    let mut parts = text.trim().splitn(3, ':');
    let (h, m) = (parts.next()?, parts.next()?);
    let (secs, fraction) = match parts.next().map(|s| s.split_once('.').unwrap_or((s, "0"))) {
        Some((s, f)) if digits(f, 1..=9) => (s, f),
        Some(_) => return None,
        None => ("00", "0"),
    };
    if !digits(h, 1..=2) || !digits(m, 2..=2) || !digits(secs, 2..=2) {
        return None;
    }
    let (h, m, secs) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?, secs.parse::<u16>().ok()?);
    if m >= 60 || secs >= 60 {
        return None;
    }
    match h {
        0..=23 => Some(h * 60 + m),
        24 if end_of_day && m == 0 && secs == 0 && fraction.bytes().all(|b| b == b'0') => Some(24 * 60),
        _ => None,
    }
}

/// A change of clocks in a zone, as Exchange writes one (`SerializableTimeZone`'s
/// `StandardTime` or `DaylightTime`): the bias it adds, and when it comes each year, on the
/// clock it ends (the standard one for summer time, the summer one for its end). Month 0: no
/// change at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockChange {
    /// Minutes added to the zone's bias while it holds.
    pub bias: i32,
    /// 1 to 12; 0 when the clocks never change.
    pub month: u32,
    /// Which of the month's `weekday`s: 1 to 4, or 5 for its last.
    pub order: u32,
    /// 0 Monday … 6 Sunday.
    pub weekday: u32,
    /// Minutes past local midnight.
    pub minute: u32,
}

impl ClockChange {
    /// Whether it's one: a month, its order, a weekday and a time of day that all exist, and a
    /// bias within a day; or month 0, none.
    fn sane(&self) -> bool {
        self.month == 0
            || ((1..=12).contains(&self.month)
                && (1..=5).contains(&self.order)
                && self.weekday <= 6
                && self.minute < 24 * 60
                && (-BIAS_MAX..=BIAS_MAX).contains(&self.bias))
    }

    /// The local time (seconds since 1970, as if UTC) it comes in `year`.
    fn at(&self, year: i64) -> Option<i64> {
        if self.month == 0 || !self.sane() {
            return None;
        }
        let first = crate::dates::days_from_civil(year, self.month, 1);
        let next = if self.month == 12 {
            crate::dates::days_from_civil(year.saturating_add(1), 1, 1)
        } else {
            crate::dates::days_from_civil(year, self.month + 1, 1)
        };
        let to_weekday = (i64::from(self.weekday) - i64::from(weekday_index(first))).rem_euclid(7);
        let mut day = first.saturating_add(to_weekday).saturating_add(7 * i64::from(self.order - 1));
        // The fifth is the last: a week back where the month has only four.
        if day >= next {
            day = day.saturating_sub(7);
        }
        Some(day.saturating_mul(DAY).saturating_add(i64::from(self.minute) * 60))
    }
}

/// A zone as Exchange's availability service writes one: minutes west of UTC (UTC = local +
/// `bias`), and its two changes of clocks when it has them; or (Microsoft Graph) its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkZone {
    pub bias: i32,
    #[serde(default)]
    pub standard: Option<ClockChange>,
    #[serde(default)]
    pub daylight: Option<ClockChange>,
    /// A zone's name (Windows' or IANA's), which says it all when it's known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl WorkZone {
    /// A zone of the database as Exchange writes one with someone's work hours: its offset and its
    /// two changes of clocks in `year` (none when it has no summer time), and its Windows name
    /// when it has one.
    pub fn of_zone(zone: &crate::zone::Zone, year: i64) -> WorkZone {
        let r = crate::ical::year_rule(zone, year);
        let minutes = |s: i64| i32::try_from(s.div_euclid(60).clamp(-i64::from(BIAS_MAX), i64::from(BIAS_MAX))).unwrap_or(0);
        // Outlook's weekdays run from Sunday (0); a work time's, from Monday.
        let change = |c: Option<crate::ical::ZoneChange>, bias: i32| {
            c.map(|c| ClockChange {
                bias,
                month: c.month,
                order: c.nth,
                weekday: (c.weekday + 6) % 7,
                minute: u32::try_from(c.time.div_euclid(60)).unwrap_or(0),
            })
        };
        WorkZone {
            bias: -minutes(r.standard),
            standard: change(r.to_standard, 0),
            daylight: change(r.to_daylight, -minutes(r.daylight.saturating_sub(r.standard))),
            name: zone.windows_name().map(str::to_string),
        }
    }

    /// Seconds east of UTC at the instant `t`: by its name when it's one known here, else by its
    /// bias and its changes of clocks; within a day either way.
    pub fn offset_at(&self, t: i64) -> i64 {
        match self.name.as_deref().and_then(crate::zone::Zone::named) {
            Some(zone) => zone.offset_at(t),
            None => self.biased_offset(t),
        }
    }

    /// Seconds east of UTC at `t` by the bias and the changes of clocks: summer time only with
    /// both changes, each one that exists.
    fn biased_offset(&self, t: i64) -> i64 {
        let east = |more: i32| (i64::from(self.bias) + i64::from(more)).clamp(-i64::from(BIAS_MAX), i64::from(BIAS_MAX)) * -60;
        let standard = east(self.standard.map_or(0, |c| c.bias));
        let (Some(std), Some(dst)) = (self.standard, self.daylight) else { return standard };
        let local = t.saturating_add(standard);
        let (year, _, _) = crate::dates::civil_from_days(local.div_euclid(DAY));
        let (Some(on), Some(off)) = (dst.at(year), std.at(year)) else { return standard };
        let daylight = east(dst.bias);
        // Summer time starts on the standard clock and ends on its own: its end brought back to
        // the standard clock. North, it starts and ends within the year; south, across its turn.
        let off = off.saturating_sub(daylight - standard);
        let summer = if on < off { local >= on && local < off } else { local >= on || local < off };
        if summer { daylight } else { standard }
    }

    /// The same zone: by its name when that's one known here (a Windows name, an IANA name or an
    /// offset naming the same zone, whatever year its changes of clocks were worked out for); one
    /// with no name and no changes of clocks by its offset; else the same bias, changes and name.
    pub fn same(&self, other: &WorkZone) -> bool {
        match (self.known(), other.known()) {
            (Some(a), Some(b)) => a == b,
            _ => self == other,
        }
    }

    /// The zone it surely is: the one its name names, else (no name) the offset of a zone whose
    /// clocks never change.
    fn known(&self) -> Option<crate::zone::Zone> {
        if let Some(name) = &self.name {
            return crate::zone::Zone::named(name);
        }
        let real = |c: Option<ClockChange>| c.is_some_and(|c| c.month != 0);
        if real(self.standard) || real(self.daylight) {
            return None;
        }
        i32::try_from(self.biased_offset(0)).ok().map(crate::zone::Zone::Fixed)
    }

    /// The zone, when it can place someone's hours (as [`WorkHours::kept`] keeps a server's): a
    /// settings file edited by hand may say anything.
    pub fn kept(self) -> Option<WorkZone> {
        self.sane().then_some(self)
    }

    /// Whether it can place someone's hours: a name of a zone known here, of
    /// [`ZONE_NAME_MAX`] characters at most; or a bias within a day and both changes of clocks
    /// sane, or neither (no half of a summer time).
    fn sane(&self) -> bool {
        if let Some(name) = &self.name {
            return name.chars().count() <= ZONE_NAME_MAX && crate::zone::Zone::named(name).is_some();
        }
        let real = |c: Option<ClockChange>| c.is_some_and(|c| c.month != 0);
        (-BIAS_MAX..=BIAS_MAX).contains(&self.bias)
            && self.standard.is_none_or(|c| c.sane())
            && self.daylight.is_none_or(|c| c.sane())
            && real(self.standard) == real(self.daylight)
    }
}

/// Someone's working week, in their zone.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkHours {
    pub periods: Vec<WorkPeriod>,
    pub zone: WorkZone,
}

impl WorkHours {
    /// Where they work between `from` and `to` (Unix seconds), in order and apart (a server's
    /// periods may overlap: they're joined, as [`overlap`] wants them).
    pub fn spans(&self, from: i64, to: i64) -> Vec<(i64, i64)> {
        // The name looked up once, not at every instant placed.
        let named = self.zone.name.as_deref().and_then(crate::zone::Zone::named);
        merged(work_spans(&self.periods, from, to, |t| named.as_ref().map_or_else(|| self.zone.biased_offset(t), |z| z.offset_at(t))))
    }

    /// What a server said, as it's kept: [`PERIODS_MAX`] periods at most, each on some day and
    /// ending after it starts, within the day; and a zone that can place them. None when no
    /// period is left or the zone can't: no hours shaded rather than hours shaded wrong.
    pub fn kept(mut self) -> Option<WorkHours> {
        self.periods.retain(|p| p.days & 0b111_1111 != 0 && p.start < p.end && p.end <= 24 * 60);
        self.periods.truncate(PERIODS_MAX);
        (!self.periods.is_empty() && self.zone.sane()).then_some(self)
    }

    /// The same work time: each weekday worked at the same hours, however its periods group the
    /// days, in the same zone ([`WorkZone::same`]). A CalDAV server's work time read on 31
    /// December and again on 1 January is the same.
    pub fn same(&self, other: &WorkHours) -> bool {
        (0..7).all(|d| self.hours_on(d) == other.hours_on(d)) && self.zone.same(&other.zone)
    }

    /// The hours worked on a weekday (0 Monday … 6 Sunday), in order, each once; of the
    /// [`PERIODS_MAX`] periods kept, as [`WorkHours::spans`] places them.
    fn hours_on(&self, weekday: u32) -> Vec<(u16, u16)> {
        let mut hours: Vec<(u16, u16)> = self.periods.iter().take(PERIODS_MAX).filter(|p| p.works_on(weekday)).map(|p| (p.start, p.end)).collect();
        hours.sort_unstable();
        hours.dedup();
        hours
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-16 was a Monday; 00:00 UTC.
    const MONDAY: i64 = 1_794_787_200;
    const DAY: i64 = 86_400;

    #[test]
    fn work_spans_follow_the_days_and_hours() {
        let p = WorkPeriod::default();
        let week = work_spans(&[p], MONDAY, MONDAY + 7 * DAY, |_| 0);
        assert_eq!(week.len(), 5, "Monday to Friday: {week:?}");
        assert_eq!(week[0], (MONDAY + 8 * 3600, MONDAY + 17 * 3600));
        // An hour east of UTC: an hour earlier in UTC; cut to the window.
        let east = work_spans(&[p], MONDAY + 10 * 3600, MONDAY + DAY, |_| 3600);
        assert_eq!(east, [(MONDAY + 10 * 3600, MONDAY + 16 * 3600)]);
        let none = work_spans(&[WorkPeriod { start: 600, end: 500, ..p }], MONDAY, MONDAY + DAY, |_| 0);
        assert!(none.is_empty(), "an end before its start: none");
        assert!(WorkPeriod { days: 1 << 6, ..p }.works(MONDAY / DAY + 6), "Sunday");
        assert!(!p.works(MONDAY / DAY + 6) && p.works(MONDAY / DAY));
        let sunday = work_spans(&[WorkPeriod { days: 1 << 6, ..p }], MONDAY, MONDAY + 7 * DAY, |_| 0);
        assert_eq!(sunday, [(MONDAY + 6 * DAY + 8 * 3600, MONDAY + 6 * DAY + 17 * 3600)]);
    }

    #[test]
    fn a_window_is_looked_through_for_a_year_at_most() {
        let spans = work_spans(&[WorkPeriod { days: 0x7f, ..Default::default() }], 0, 10_000 * DAY, |_| 0);
        assert!(spans.len() <= usize::try_from(DAYS_MAX).unwrap_or(0) + 2, "{}", spans.len());
    }

    #[test]
    fn spans_meet_and_leave_gaps() {
        let a = [(0, 10), (20, 30)];
        let b = [(5, 25)];
        assert_eq!(overlap(&a, &b), [(5, 10), (20, 25)]);
        assert_eq!(overlap(&a, &[]), []);
        assert_eq!(outside(&a, 0, 40), [(10, 20), (30, 40)]);
        assert_eq!(outside(&a, 5, 25), [(10, 20)]);
        assert_eq!(outside(&[], 5, 25), [(5, 25)]);
    }

    #[test]
    fn merged_joins_what_touches() {
        assert_eq!(merged(vec![(20, 30), (0, 10), (10, 15), (12, 14)]), [(0, 15), (20, 30)]);
        assert_eq!(merged(vec![(5, 5), (7, 3)]), []);
        assert_eq!(merged(Vec::new()), []);
    }

    #[test]
    fn a_zone_s_clocks_change() {
        // Central Europe, as Exchange writes it: UTC+1, +2 from March's last Sunday 02:00 to
        // October's last Sunday 03:00 (summer time).
        let cet = WorkZone {
            bias: -60,
            standard: Some(ClockChange { bias: 0, month: 10, order: 5, weekday: 6, minute: 180 }),
            daylight: Some(ClockChange { bias: -60, month: 3, order: 5, weekday: 6, minute: 120 }),
            name: None,
        };
        let named = WorkZone { name: Some("W. Europe Standard Time".into()), ..Default::default() };
        assert_eq!((named.offset_at(MONDAY), named.offset_at(MONDAY - 140 * DAY)), (3600, 7200), "by its Windows name");
        assert_eq!(cet.offset_at(MONDAY), 3600, "November: winter");
        assert_eq!(cet.offset_at(MONDAY - 140 * DAY), 7200, "July: summer");
        // The hour either side of each change: 2026-03-29 01:00 UTC and 2026-10-25 01:00 UTC.
        let (march, october) = (crate::dates::days_from_civil(2026, 3, 29) * DAY, crate::dates::days_from_civil(2026, 10, 25) * DAY);
        assert_eq!((cet.offset_at(march + 3000), cet.offset_at(march + 3600 + 600)), (3600, 7200), "02:00 winter is 03:00 summer");
        assert_eq!((cet.offset_at(october + 1800), cet.offset_at(october + 5400)), (7200, 3600), "03:00 summer is 02:00 winter");
        assert_eq!(cet.offset_at(october + 5400), named.offset_at(october + 5400));
        let hours = WorkHours { periods: vec![WorkPeriod::default()], zone: cet.clone() };
        assert_eq!(hours.spans(MONDAY, MONDAY + DAY), [(MONDAY + 7 * 3600, MONDAY + 16 * 3600)], "08:00 to 17:00 there is 07:00 to 16:00 UTC");
        // The south: on in October, off in April.
        let south = WorkZone {
            bias: -600,
            standard: Some(ClockChange { bias: 0, month: 4, order: 1, weekday: 6, minute: 180 }),
            daylight: Some(ClockChange { bias: -60, month: 10, order: 1, weekday: 6, minute: 120 }),
            name: None,
        };
        assert_eq!(south.offset_at(MONDAY), 11 * 3600, "November there: summer");
        assert_eq!(south.offset_at(MONDAY - 140 * DAY), 10 * 3600, "July there: winter");
        assert_eq!(WorkZone { bias: 300, ..Default::default() }.offset_at(MONDAY), -5 * 3600, "no changes");
        let never = ClockChange { month: 0, ..Default::default() };
        assert_eq!(WorkZone { bias: -540, standard: Some(never), daylight: Some(never), name: None }.offset_at(MONDAY), 9 * 3600, "month 0: none");
        // Absurd changes and extreme instants never panic, and stay within a day.
        assert_eq!(WorkZone { name: Some("Not a real zone".into()), ..Default::default() }.offset_at(MONDAY), 0);
        let odd = WorkZone {
            bias: i32::MAX,
            standard: Some(ClockChange { bias: i32::MAX, month: 99, order: 99, weekday: 99, minute: u32::MAX }),
            daylight: Some(ClockChange { bias: i32::MIN, month: 12, order: 5, weekday: 6, minute: u32::MAX }),
            name: None,
        };
        for t in [i64::MIN, -1, 0, MONDAY, i64::MAX] {
            assert!(odd.offset_at(t).abs() <= 86_400 && cet.offset_at(t).abs() <= 86_400 && south.offset_at(t).abs() <= 86_400, "{t}");
        }
        assert!(hours.spans(i64::MAX - DAY, i64::MAX).len() <= 2);
        assert!(hours.spans(i64::MIN, i64::MIN + DAY).len() <= 2);
    }

    #[test]
    fn clock_times_are_read_strictly() {
        assert_eq!(clock_minute("08:00:00.0000000", false), Some(480));
        assert_eq!(clock_minute(" 8:30 ", false), Some(510));
        assert_eq!(clock_minute("17:00:59", false), Some(1020));
        assert_eq!(clock_minute("24:00:00.0000000", true), Some(1440), "an end of day");
        assert_eq!(clock_minute("24:00", false), None, "a start");
        for junk in [
            "24:00:01",
            "24:00:00.1",
            "25:00",
            "08:60",
            "08:00:60",
            "08",
            "",
            "08:0",
            "+8:00",
            "08:00:00.",
            "08:00:00:00",
            "٠٨:00",
            "08:00 am",
            "08:00:00.0000000000",
        ] {
            assert_eq!(clock_minute(junk, true), None, "{junk:?}");
        }
    }

    /// A mailbox's work time is written in this computer's zone, as Exchange writes one: Berlin's
    /// is Central Europe's above, with its Windows name; Tokyo's has no changes.
    #[test]
    fn a_zone_is_written_as_exchange_writes_one() {
        let z = WorkZone::of_zone(&crate::zone::Zone::named("Europe/Berlin").unwrap(), 2026);
        assert_eq!(z.bias, -60);
        assert_eq!(z.standard, Some(ClockChange { bias: 0, month: 10, order: 5, weekday: 6, minute: 180 }));
        assert_eq!(z.daylight, Some(ClockChange { bias: -60, month: 3, order: 5, weekday: 6, minute: 120 }));
        assert_eq!(z.name.as_deref(), Some("W. Europe Standard Time"));
        let unnamed = WorkZone { name: None, ..z };
        assert_eq!((unnamed.offset_at(MONDAY), unnamed.offset_at(MONDAY - 140 * DAY)), (3600, 7200));
        let tokyo = WorkZone::of_zone(&crate::zone::Zone::named("Asia/Tokyo").unwrap(), 2026);
        assert_eq!((tokyo.bias, tokyo.standard, tokyo.daylight), (-540, None, None));
        assert_eq!(WorkZone::of_zone(&crate::zone::Zone::Fixed(-18_000), 2026).bias, 300);
    }

    /// A far mailbox's zone kept with the work hours: Paris as Exchange writes it (an hour east,
    /// summer time from March's last Sunday at 02:00 to October's at 03:00), placing the hours as
    /// the zone database does; one a settings file can't place is none.
    #[test]
    fn of_zone_gives_central_europes_changes() {
        let paris = crate::zone::Zone::named("Europe/Paris").unwrap();
        let z = WorkZone::of_zone(&paris, 2026);
        assert_eq!(z.bias, -60);
        assert_eq!(z.standard, Some(ClockChange { bias: 0, month: 10, order: 5, weekday: 6, minute: 180 }), "StandardTime: October");
        assert_eq!(z.daylight, Some(ClockChange { bias: -60, month: 3, order: 5, weekday: 6, minute: 120 }), "DaylightTime: March");
        assert_eq!(z.name.as_deref(), Some("Romance Standard Time"));
        let unnamed = WorkZone { name: None, ..z.clone() };
        for t in [MONDAY, MONDAY - 140 * DAY, crate::dates::days_from_civil(2026, 3, 29) * DAY + 3600] {
            assert_eq!((z.offset_at(t), unnamed.offset_at(t)), (paris.offset_at(t), paris.offset_at(t)), "{t}");
        }
        assert_eq!(z.clone().kept(), Some(z));
        assert_eq!(WorkZone { bias: 5000, ..Default::default() }.kept(), None);
        assert_eq!(WorkZone { name: Some("Nowhere Standard Time".into()), ..Default::default() }.kept(), None);
    }

    /// The same work time: each weekday worked at the same hours, however its periods group the
    /// days, in the same zone, a zone known by any of its names (Windows', IANA's, an offset's)
    /// the same whatever year its changes of clocks were worked out for.
    #[test]
    fn the_same_days_and_hours_in_the_same_zone() {
        let p = WorkPeriod::default();
        let utc = |periods: Vec<WorkPeriod>| WorkHours { periods, zone: WorkZone::default() };
        let week = utc(vec![p]);
        let split = utc(vec![WorkPeriod { days: 0b000_0011, ..p }, WorkPeriod { days: 0b001_1100, ..p }]);
        assert!(week.same(&split) && split.same(&week), "Monday to Friday, in one period or two");
        assert!(week.same(&utc(vec![p, p])), "a period twice");
        assert!(!week.same(&utc(vec![WorkPeriod { days: 0b000_1111, ..p }])), "Friday off");
        assert!(!week.same(&utc(vec![WorkPeriod { days: 0b001_1110, ..p }, WorkPeriod { days: 1, end: 16 * 60, ..p }])), "Monday shorter");
        assert!(!week.same(&utc(vec![p, WorkPeriod { days: 1, start: 18 * 60, end: 19 * 60 }])), "Monday's evening too");
        let zoned = |zone: WorkZone| WorkHours { periods: vec![p], zone };
        let named = |name: &str| zoned(WorkZone { name: Some(name.into()), ..WorkZone::default() });
        let berlin = crate::zone::Zone::named("Europe/Berlin").unwrap();
        let (y2025, y2026) = (zoned(WorkZone::of_zone(&berlin, 2025)), zoned(WorkZone::of_zone(&berlin, 2026)));
        assert!(y2025.same(&y2026) && y2026.same(&named("Europe/Berlin")), "its Windows name or its IANA one, any year");
        assert!(!named("Europe/Berlin").same(&named("Europe/Paris")), "another zone, though its clocks keep the same time");
        assert!(named("+0100").same(&zoned(WorkZone { bias: -60, ..WorkZone::default() })), "an offset, by name or by its bias");
        assert!(named("UTC").same(&week) && named("+0000").same(&week));
        let unnamed = zoned(WorkZone { name: None, ..WorkZone::of_zone(&berlin, 2026) });
        assert!(unnamed.same(&unnamed.clone()) && !unnamed.same(&y2026), "changes of clocks alone: as they are");
        assert!(named("Nowhere").same(&named("Nowhere")) && !named("Nowhere").same(&named("Elsewhere")));
    }

    #[test]
    fn what_a_server_says_is_kept_small_and_sane() {
        let p = WorkPeriod::default();
        let many = WorkHours { periods: vec![p; 100], zone: WorkZone::default() };
        assert_eq!(many.kept().map(|w| w.periods.len()), Some(PERIODS_MAX));
        let odd = vec![
            WorkPeriod { days: 0, ..p },
            WorkPeriod { start: 600, end: 600, ..p },
            WorkPeriod { end: 1441, ..p },
            WorkPeriod { days: 0x80, ..p },
        ];
        assert_eq!(WorkHours { periods: odd, zone: WorkZone::default() }.kept(), None, "no day, no time, past midnight");
        let zone = |zone: WorkZone| WorkHours { periods: vec![p], zone }.kept().is_some();
        assert!(zone(WorkZone { name: Some("Tokyo Standard Time".into()), ..Default::default() }));
        assert!(!zone(WorkZone { name: Some("Nowhere Standard Time".into()), ..Default::default() }), "unknown: no hours");
        assert!(!zone(WorkZone { name: Some("x".repeat(500)), ..Default::default() }));
        assert!(!zone(WorkZone { bias: 1441, ..Default::default() }));
        let change = ClockChange { bias: -60, month: 3, order: 5, weekday: 6, minute: 120 };
        assert!(zone(WorkZone { bias: -60, standard: Some(ClockChange { bias: 0, month: 10, ..change }), daylight: Some(change), name: None }));
        assert!(!zone(WorkZone { bias: -60, standard: None, daylight: Some(change), name: None }), "half a summer time");
        assert!(!zone(WorkZone { bias: -60, standard: Some(ClockChange { month: 13, ..change }), daylight: Some(change), name: None }));
        assert!(!zone(WorkZone { bias: -60, standard: Some(ClockChange { order: 0, ..change }), daylight: Some(change), name: None }));
        // Periods that overlap: one stretch a day, as `overlap` wants them.
        let both = WorkHours { periods: vec![WorkPeriod { end: 720, ..p }, WorkPeriod { start: 600, ..p }], zone: WorkZone::default() };
        assert_eq!(both.spans(MONDAY, MONDAY + DAY), [(MONDAY + 8 * 3600, MONDAY + 17 * 3600)]);
    }
}
