// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The time zone the work hours are in, as Outlook keeps one with them (its Calendar options'
//! Time zone): this computer's, unless a mailbox's hours were taken that would run past midnight
//! here (a mailbox set on the other side of the world); then that mailbox's zone is kept, and the
//! hours are shaded where they fall in this one, till the user puts them back in this computer's
//! (`calendar.workTimeHere`).
//!
//! Offsets are seconds east of UTC within a day ([`WorkZone::offset_at`]), and every sum and
//! difference of them saturates: a span open to the end of time can't overflow.

use quatrelle_model::pim::work_hours::{WorkPeriod, WorkZone};

use super::*;

impl Session {
    /// This computer's zone as a mailbox's work time is written in, this year.
    pub(super) fn local_work_zone(&self) -> WorkZone {
        let year = quatrelle_model::dates::civil_from_days(self.clock.now.div_euclid(86_400)).0;
        WorkZone::of_zone(&self.clock.local_zone(), year)
    }

    /// The zone the work hours are in, as a mailbox's work time keeps one: the one kept, else this
    /// computer's.
    pub fn work_zone_now(&self) -> WorkZone {
        self.prefs.calendar_look.work_zone.clone().unwrap_or_else(|| self.local_work_zone())
    }

    /// Seconds east of UTC, at `t`, where the work hours are kept.
    pub fn work_offset_at(&self, t: i64) -> i64 {
        match &self.prefs.calendar_look.work_zone {
            Some(z) => z.offset_at(t),
            None => self.clock.offset_at(t),
        }
    }

    /// `p`'s hours in `from`'s zone moved into `to`'s (`None`: where the work hours are kept),
    /// now; `None` when that takes them past midnight.
    pub(super) fn moved(&self, p: WorkPeriod, from: &WorkZone, to: Option<&WorkZone>) -> Option<WorkPeriod> {
        let now = self.clock.now;
        let there = to.map_or_else(|| self.work_offset_at(now), |z| z.offset_at(now));
        shifted(p, there.saturating_sub(from.offset_at(now)).div_euclid(60))
    }

    /// The work hours put back in this computer's time zone, as they read (their days and hours
    /// unchanged): the mailboxes that keep one are written over. Nothing changes when they're in
    /// it already.
    pub fn work_time_here(&mut self) -> CmdResult {
        if self.prefs.calendar_look.work_zone.take().is_some() {
            self.work_time_changed(true);
        }
        Ok(self.work_json())
    }
}

/// `p`'s hours moved by `minutes`, when they stay within the day.
fn shifted(p: WorkPeriod, minutes: i64) -> Option<WorkPeriod> {
    let at = |m: u16| u16::try_from(i64::from(m).checked_add(minutes)?).ok().filter(|m| *m <= 24 * 60);
    let (start, end) = (at(p.start)?, at(p.end)?);
    (start < end).then_some(WorkPeriod { start, end, ..p })
}
