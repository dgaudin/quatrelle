// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The days the calendar has on screen: the one it's on, and the span its arrangement shows.

use super::*;

impl Session {
    /// The local day (days since the epoch) the calendar shows.
    pub fn cal_day(&self) -> i64 {
        self.cal_day.unwrap_or_else(|| quatrelle_model::dates::today(&self.clock))
    }

    /// The local days on screen: a day, the work week (from its first worked day to its last: `cal_day_list` has those
    /// alone) or the whole week (Monday first), seven
    /// days from the one shown, or the weeks of the month.
    pub fn cal_days(&self) -> (i64, i64) {
        let d = self.cal_day();
        let monday = |x: i64| x - (x + 3).rem_euclid(7);
        match self.cal_mode {
            CalMode::Day | CalMode::Schedule => (d, d + 1),
            CalMode::SevenDays => (d, d + 7),
            CalMode::WorkWeek => match self.work_week_days()[..] {
                [first, .., last] => (first, last + 1),
                [only] => (only, only + 1),
                [] => (monday(d), monday(d) + 5),
            },
            CalMode::Week => (monday(d), monday(d) + 7),
            CalMode::Month => {
                let (y, m, _) = civil_from_days(d);
                let first = monday(days_from_civil(y, m, 1));
                (first, first + 42)
            }
        }
    }
}
