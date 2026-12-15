// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The days worked and each day's own hours, as the settings file keeps them (Calendar options).
//! The file may say anything: what isn't a day worked, or hours that aren't, reads as the values
//! at first.

use quatrelle_model::pim::work_hours::{MONDAY_TO_FRIDAY, WorkPeriod};

use super::*;

/// One day's work hours, minutes past midnight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayHours {
    pub start: u16,
    pub end: u16,
}

impl DayHours {
    /// Whether these are hours worked: they start before they end, within the day.
    pub fn valid(&self) -> bool {
        self.start < self.end && self.end <= 24 * 60
    }
}

impl CalendarLook {
    /// The days worked, a bit each (0 Monday … 6 Sunday): the ones set, or Monday to Friday when
    /// the settings file names none or names what isn't a day.
    pub fn work_days(&self) -> u8 {
        if self.work_days == 0 || self.work_days > 0x7f { MONDAY_TO_FRIDAY } else { self.work_days }
    }

    /// The hours weekday `day` has of its own (0 Monday … 6 Sunday), when it has: an entry that
    /// isn't hours worked reads as none.
    pub fn own_hours(&self, day: u32) -> Option<(u16, u16)> {
        let h = self.day_hours.get(&u8::try_from(day).ok().filter(|d| *d < 7)?)?;
        h.valid().then_some((h.start, h.end))
    }

    /// Whether the days worked have hours of their own (a weekday's: settings edited by hand may
    /// name others, which nothing reads).
    pub fn hours_each_day(&self) -> bool {
        (0..7).any(|d| self.own_hours(d).is_some())
    }

    /// The days worked and the working hours, as one period.
    pub fn work_period(&self) -> WorkPeriod {
        let (start, end) = self.work_hours();
        WorkPeriod { days: self.work_days(), start, end }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings edited by hand: what isn't a day or hours reads as the ones at first.
    #[test]
    fn odd_work_settings_read_as_the_first_ones() {
        let read = |v: serde_json::Value| -> CalendarLook { serde_json::from_value(v).unwrap_or_default() };
        assert_eq!(read(serde_json::json!({"workDays": 0})).work_days(), MONDAY_TO_FRIDAY);
        assert_eq!(read(serde_json::json!({"workDays": 255})).work_days(), MONDAY_TO_FRIDAY);
        assert_eq!(read(serde_json::json!({"workDays": 0b100_0001})).work_days(), 0b100_0001);
        let odd =
            read(serde_json::json!({"dayHours": {"0": {"start": 900, "end": 60}, "1": {"start": 0, "end": 1441}, "9": {"start": 60, "end": 120}}}));
        assert!(!odd.hours_each_day(), "none of them is hours worked on a weekday");
        assert_eq!((odd.own_hours(0), odd.own_hours(1), odd.own_hours(9)), (None, None, None));
        let good = read(serde_json::json!({"dayHours": {"4": {"start": 480, "end": 780}}}));
        assert_eq!((good.hours_each_day(), good.own_hours(4)), (true, Some((480, 780))));
        assert_eq!(CalendarLook::default().work_period(), WorkPeriod::default());
        assert!(!serde_json::to_string(&CalendarLook::default()).unwrap_or_default().contains("dayHours"), "omitted when empty");
    }
}
