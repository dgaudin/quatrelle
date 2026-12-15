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
        self.works_on(u32::try_from((day + 3).rem_euclid(7)).unwrap_or(0))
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
    for day in first..=last.min(first.saturating_add(DAYS_MAX)) {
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
}
