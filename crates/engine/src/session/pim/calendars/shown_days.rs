// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The days the calendar has on screen: the one it's on, and the span its arrangement shows.

use super::*;

impl Session {
    /// The local day (days since the epoch) the calendar shows.
    pub fn cal_day(&self) -> i64 {
        self.cal_day.unwrap_or_else(|| quatrelle_model::dates::today(&self.clock))
    }

    /// The weekday the calendar's weeks start on (0 Monday … 6 Sunday): the one chosen
    /// (File › Options › Calendar), else the one the interface's language has. Only the calendar
    /// goes by it: the message list's dates, the tasks and a search's weeks start on Monday.
    pub fn first_day(&self) -> u8 {
        self.prefs.calendar_look.first_day.filter(|d| *d < 7).unwrap_or(if self.language_first_day < 7 { self.language_first_day } else { 0 })
    }

    /// Start the calendar's weeks on the weekday `day` (0 Monday … 6 Sunday), or on the language's
    /// (`None`).
    pub fn set_first_day(&mut self, day: Option<u8>) {
        self.prefs.calendar_look.first_day = day.filter(|d| *d < 7);
        self.follow_first_day();
    }

    /// The day the interface's language starts its weeks on, as the window says it.
    pub fn set_language_first_day(&mut self, day: u8) {
        if self.language_first_day != day {
            self.language_first_day = day;
            self.follow_first_day();
        }
    }

    /// The clock's weeks start on the first day, however it came to be (set, or the language's).
    pub(crate) fn follow_first_day(&mut self) {
        self.clock = self.clock.weeks_from(u32::from(self.first_day()));
    }

    /// The local days on screen: a day, the work week (from its first worked day to its last:
    /// `cal_day_list` has those alone) or the whole week (from its first day), seven days from
    /// the one shown, or the weeks of the month.
    pub fn cal_days(&self) -> (i64, i64) {
        let d = self.cal_day();
        let week = |x: i64| self.clock.week_of(x);
        match self.cal_mode {
            CalMode::Day | CalMode::Schedule => (d, d.saturating_add(1)),
            CalMode::SevenDays => (d, d.saturating_add(7)),
            CalMode::WorkWeek => match self.work_week_days()[..] {
                [first, .., last] => (first, last.saturating_add(1)),
                [only] => (only, only.saturating_add(1)),
                [] => (week(d), week(d).saturating_add(5)),
            },
            CalMode::Week => (week(d), week(d).saturating_add(7)),
            CalMode::Month => {
                let (y, m, _) = civil_from_days(d);
                let first = week(days_from_civil(y, m, 1));
                (first, first.saturating_add(42))
            }
        }
    }
}
