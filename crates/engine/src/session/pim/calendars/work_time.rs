// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Work time, as Outlook's Calendar options keep it: the days of the week worked and the hours
//! between, which the work week shows and the day and week views shade outside of; or, as new
//! Outlook's may be, hours of each day's own (a shorter Friday). A mailbox keeps one set of hours
//! for all its days, so it is given the earliest start and the latest end of the days worked
//! ([`Session::work_summary`]): no hour worked falls outside what colleagues see. A calendar
//! server keeps each day's own ([`Session::work_periods`]).

use quatrelle_model::pim::work_hours::{WorkPeriod, work_spans};

use super::*;
use crate::DayHours;

mod days;
mod mailbox;
mod zone;
pub(crate) use mailbox::WorkSync;

/// The weekdays worked (0 Monday … 6 Sunday), from the one that starts the working week: the
/// first worked after one that isn't (Sunday for Sunday to Thursday), the calendar's first day
/// when all are.
fn week_from(days: u8, first_day: u32) -> Vec<u32> {
    let worked = |w: u32| days & (1 << (w % 7)) != 0;
    let start = (0..7).find(|w| worked(*w) && !worked(w + 6)).unwrap_or(first_day % 7);
    (start..start + 7).filter(|w| worked(*w)).map(|w| w % 7).collect()
}

/// The day of the week of a local day (0 Monday … 6 Sunday).
fn weekday(day: i64) -> u32 {
    quatrelle_model::dates::weekday_index(day)
}

impl Session {
    /// The days worked and the working hours: Monday to Friday, 08:00 to 17:00, when none is set
    /// (the hours of every day, when the days have hours of their own: [`Session::day_hours`]).
    pub fn work_time(&self) -> WorkPeriod {
        self.prefs.calendar_look.work_period()
    }

    /// Whether the days worked have hours of their own.
    pub fn hours_each_day(&self) -> bool {
        self.prefs.calendar_look.hours_each_day()
    }

    /// The hours worked on weekday `day` (0 Monday … 6 Sunday): its own when the days have
    /// theirs, else the working hours.
    pub fn day_hours(&self, day: u32) -> (u16, u16) {
        let look = &self.prefs.calendar_look;
        look.own_hours(day).unwrap_or_else(|| look.work_hours())
    }

    /// The days and hours worked, one period for each set of hours (the most a week has: seven).
    pub fn work_periods(&self) -> Vec<WorkPeriod> {
        let w = self.work_time();
        let mut out: Vec<WorkPeriod> = Vec::new();
        for d in (0..7).filter(|d| w.works_on(*d)) {
            let (start, end) = self.day_hours(d);
            match out.iter_mut().find(|p| p.start == start && p.end == end) {
                Some(p) => p.days |= 1 << d,
                None => out.push(WorkPeriod { days: 1 << d, start, end }),
            }
        }
        out
    }

    /// The work time as a mailbox keeps it, one set of hours for every day worked: the earliest
    /// start to the latest end.
    pub fn work_summary(&self) -> WorkPeriod {
        let w = self.work_time();
        let start = self.work_periods().iter().map(|p| p.start).min().unwrap_or(w.start);
        let end = self.work_periods().iter().map(|p| p.end).max().unwrap_or(w.end);
        WorkPeriod { start, end, ..w }
    }

    /// The local days the work week shows, in order: the week's worked days, the week starting
    /// on the first of them on or before the day shown; on a day off after them, the next
    /// week's when more of its days are in the calendar's week of that day (on a Sunday, weeks
    /// from Sunday, the coming Monday to Friday, not the last).
    pub fn work_week_days(&self) -> Vec<i64> {
        let d = self.cal_day();
        let week = week_from(self.work_time().days, self.clock.first_day);
        let (Some(first), Some(last)) = (week.first().copied(), week.last().copied()) else { return Vec::new() };
        let days = |start: i64| -> Vec<i64> { week.iter().map(|w| start.saturating_add((i64::from(*w) - i64::from(first)).rem_euclid(7))).collect() };
        let mut start = d.saturating_sub((i64::from(weekday(d)) - i64::from(first)).rem_euclid(7));
        let end = start.saturating_add((i64::from(last) - i64::from(first)).rem_euclid(7));
        let calendar_week = self.clock.week_of(d);
        let in_week = |start: i64| days(start).iter().filter(|x| (calendar_week..calendar_week.saturating_add(7)).contains(*x)).count();
        if d > end && in_week(start.saturating_add(7)) > in_week(start) {
            start = start.saturating_add(7);
        }
        days(start)
    }

    /// The local days the day and week views show, in order (the work week's may skip days; a
    /// work week of no day worked shows Monday to Friday, as `cal_days` has it).
    pub fn cal_day_list(&self) -> Vec<i64> {
        if self.cal_mode == CalMode::WorkWeek {
            let days = self.work_week_days();
            if !days.is_empty() {
                return days;
            }
        }
        let (d0, d1) = self.cal_days();
        (d0..d1).collect()
    }

    /// When the user works between `from` and `to` (Unix seconds), the hours in the zone they're
    /// kept in (this computer's, unless a far mailbox's was kept: `work_time/zone.rs`).
    pub fn work_spans(&self, from: i64, to: i64) -> Vec<(i64, i64)> {
        work_spans(&self.work_periods(), from, to, |t| self.work_offset_at(t))
    }

    /// Set the work time: the days worked (0 Monday … 6 Sunday), and the hours between (minutes
    /// past midnight, on the half hour), what isn't given kept; with `day`, that day's own hours
    /// (the days having theirs); without, every day's. Nothing changes when something is refused.
    pub fn set_work_time(&mut self, days: Option<&[u32]>, start: Option<u16>, end: Option<u16>, day: Option<u32>) -> CmdResult {
        let was = self.prefs.calendar_look.clone();
        let (before, summary) = (self.work_periods(), self.work_summary());
        let done = self.set_work_time_in(days, start, end, day);
        if done.is_err() {
            self.prefs.calendar_look = was;
        } else if self.work_periods() != before {
            self.work_time_changed(self.work_summary() != summary);
        }
        done
    }

    fn set_work_time_in(&mut self, days: Option<&[u32]>, start: Option<u16>, end: Option<u16>, day: Option<u32>) -> CmdResult {
        if let Some(days) = days {
            if let Some(bad) = days.iter().find(|d| **d > 6) {
                return Err(CmdError::Params(format!("a day is 0 (Monday) to 6 (Sunday), not {bad}")));
            }
            let bits = days.iter().fold(0u8, |b, d| b | (1 << d));
            if bits == 0 {
                return Err(CmdError::Params("at least one day is worked".into()));
            }
            self.prefs.calendar_look.work_days = bits;
        }
        let (start0, end0) = self.prefs.calendar_look.work_hours();
        let ends_after_start = |s: u16, e: u16| {
            if crate::work_hours_valid(s, e) {
                Ok(())
            } else {
                Err(CmdError::Params("the working day starts before it ends, on the half hour".into()))
            }
        };
        match day {
            Some(d) => {
                let d = u8::try_from(d).ok().filter(|d| *d < 7).ok_or_else(|| CmdError::Params("`day` is 0 (Monday) to 6 (Sunday)".into()))?;
                if !self.hours_each_day() {
                    return Err(CmdError::Params("the days don't have hours of their own: turn on `eachDay` first".into()));
                }
                let (s0, e0) = self.day_hours(u32::from(d));
                let h = DayHours { start: start.unwrap_or(s0), end: end.unwrap_or(e0) };
                if start.is_some() || end.is_some() {
                    ends_after_start(h.start, h.end)?;
                    self.prefs.calendar_look.day_hours.insert(d, h);
                }
            }
            None if start.is_some() || end.is_some() => {
                let (s, e) = (start.unwrap_or(start0), end.unwrap_or(end0));
                ends_after_start(s, e)?;
                let look = &mut self.prefs.calendar_look;
                (look.work_start, look.work_end) = (s, e);
                // Hours given for all: every day's.
                for h in look.day_hours.values_mut() {
                    *h = DayHours { start: s, end: e };
                }
            }
            None => {}
        }
        Ok(self.work_json())
    }

    /// Give each day hours of its own (each starting with the working hours), or one set of hours
    /// for all again: those most of the days worked had (on a tie, those of the day nearest
    /// Monday).
    pub fn set_hours_each_day(&mut self, on: bool) -> CmdResult {
        if on == self.hours_each_day() {
            return Ok(self.work_json());
        }
        let (before, summary) = (self.work_periods(), self.work_summary());
        if on {
            let (start, end) = self.prefs.calendar_look.work_hours();
            self.prefs.calendar_look.day_hours = (0..7).map(|d| (d, DayHours { start, end })).collect();
        } else {
            let periods = self.work_periods();
            let most = periods.iter().max_by_key(|p| (p.days.count_ones(), std::cmp::Reverse(p.days.trailing_zeros()))).copied();
            let look = &mut self.prefs.calendar_look;
            if let Some(p) = most.filter(|p| crate::work_hours_valid(p.start, p.end)) {
                (look.work_start, look.work_end) = (p.start, p.end);
            }
            look.day_hours.clear();
        }
        if self.work_periods() != before {
            self.work_time_changed(self.work_summary() != summary);
        }
        Ok(self.work_json())
    }

    /// The work time as the command gives it back: whether only it is drawn, the days, the hours,
    /// each day's own when they differ, and the time zone they're in when it isn't this
    /// computer's (its Windows name, when it has one, and its offset now, in minutes east of UTC).
    pub fn work_json(&self) -> serde_json::Value {
        let hm = crate::time_of_day_text;
        let look = &self.prefs.calendar_look;
        let (start, end) = look.work_hours();
        let w = self.work_time();
        let days: Vec<u32> = (0..7).filter(|d| w.works_on(*d)).collect();
        let mut v = json!({"only": look.working_hours_only, "start": hm(start), "end": hm(end), "days": days});
        if self.hours_each_day() {
            let each: Vec<serde_json::Value> = (0..7)
                .map(|d| {
                    let (start, end) = self.day_hours(d);
                    json!({"day": d, "start": hm(start), "end": hm(end)})
                })
                .collect();
            v["eachDay"] = json!(each);
        }
        if let Some(z) = &look.work_zone {
            v["zone"] = json!({"name": z.name, "offset": self.work_offset_at(self.clock.now).div_euclid(60)});
        }
        v
    }
}

#[cfg(test)]
mod tests;
