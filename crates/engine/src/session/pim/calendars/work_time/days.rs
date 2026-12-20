// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The days and hours a server gave, made the work time: a mailbox's one set of hours for all its
//! days, or a calendar server's, each day its own.

use quatrelle_model::pim::work_hours::WorkPeriod;

use super::*;

impl Session {
    /// The days and hours a server gave, as the work time (its zone is set apart): one set of
    /// hours for all, or days with hours of their own when they differ, the working hours those
    /// most days have (on a tie, those of the day nearest Monday). A mailbox's one set, taken while
    /// the days here have their own, keeps them within its hours: the earliest start and the
    /// latest end move to its, the rest stay where they fit, and a day left outside gets its
    /// hours; so a calendar server is still given each day's.
    pub(super) fn take_work(&mut self, periods: &[WorkPeriod], mailbox: bool) {
        let (own, span) = (self.work_periods(), self.work_summary());
        let Some(most) = periods.iter().max_by_key(|p| (p.days.count_ones(), std::cmp::Reverse(p.days.trailing_zeros()))).copied() else {
            return;
        };
        let look = &mut self.prefs.calendar_look;
        look.work_days = periods.iter().fold(0u8, |d, p| d | p.days) & 0x7f;
        (look.work_start, look.work_end) = (most.start, most.end);
        look.day_hours.clear();
        if periods.len() > 1 {
            let hours = |d: u8| periods.iter().find(|p| p.days & (1 << d) != 0).copied().unwrap_or(most);
            look.day_hours = (0..7u8).map(|d| (d, DayHours { start: hours(d).start, end: hours(d).end })).collect();
        } else if let [new] = periods
            && mailbox
            && own.len() > 1
            // Hours that end before they start (a server's own) have no within to keep to.
            && new.start < new.end
        {
            let hours = |d: u32| own.iter().find(|p| p.works_on(d)).map_or((new.start, new.end), |p| (p.start, p.end));
            let within = |m: u16, was: u16, to: u16| if m == was { to } else { m.clamp(new.start, new.end) };
            look.day_hours = (0..7u8)
                .map(|d| {
                    let (start, end) = hours(u32::from(d));
                    let (start, end) = (within(start, span.start, new.start), within(end, span.end, new.end));
                    // A day's that would end before it starts: the hours taken.
                    (d, if start < end { DayHours { start, end } } else { DayHours { start: new.start, end: new.end } })
                })
                .collect();
        }
    }
}
