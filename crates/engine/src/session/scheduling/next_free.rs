// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The next time a meeting's guests, its rooms and the user are all free (upstream issue #277;
//! Outlook's AutoPick Next in its Scheduling Assistant): on the half hour, within the working
//! hours of a working day, from a moment on, as far as six weeks.
//!
//! What a guest's server says is a stranger's data: the guests and rooms looked at are capped
//! ([`MAX_PEOPLE`]), the stretches of each ([`MAX_SLOTS`], kept so by the answer's reading), and
//! the time looked through ([`NEXT_FREE_DAYS`]). The search asks the server once, for one window
//! over all of it and everyone at once ([`Session::request_availability`], which keeps what
//! came): it never asks per time it tries, and reads only what's kept.

use quatrelle_model::ical::ShowAs;

use crate::AgendaItem;

use super::*;

/// How far ahead the next free time is looked for, in days: six weeks (an Exchange server
/// answers 42 days at a time at the least).
pub const NEXT_FREE_DAYS: i64 = 42;
/// The step a meeting is put on: the half hour, as Outlook's AutoPick moves it.
const STEP: i64 = 1800;

/// What the search found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NextFree {
    /// Someone's times are still on their way from the server.
    Waiting,
    /// The meeting starts then.
    At(i64),
    /// No such time within [`NEXT_FREE_DAYS`].
    None,
}

impl Session {
    /// The window whose free/busy the search reads, looking from `from` on (from now at the
    /// earliest): the local day it starts on, and six weeks after it.
    pub fn next_free_window(&self, from: i64) -> (i64, i64) {
        let day = self.clock.local_day(from.max(self.clock.now));
        (self.clock.midnight(day), self.clock.midnight(day.saturating_add(NEXT_FREE_DAYS)))
    }

    /// The people and rooms whose times count, to be asked of the server as they are: their
    /// addresses in lower case, the user's own left out (their own calendar counts instead),
    /// each once, the first [`MAX_PEOPLE`] of them.
    pub fn next_free_people(&self, emails: &[String]) -> Vec<String> {
        let mut people: Vec<String> = Vec::new();
        for e in emails.iter().map(|e| e.trim().to_ascii_lowercase()) {
            if people.len() == MAX_PEOPLE {
                break;
            }
            if e.contains('@') && e.len() < 320 && !self.is_my_address(&e) && !people.contains(&e) {
                people.push(e);
            }
        }
        people
    }

    /// The first time at or after `from` (now at the earliest), `length` seconds long, on the
    /// half hour, when the user and `emails` (guests and rooms) are all free within the working
    /// hours of a working day (any time of any day for a meeting longer than those hours).
    /// The user's own calendars in `account` count, but for `except` (the meeting being moved:
    /// its uid, and the occurrence of a series it is); the others' free/busy through `account`
    /// as it's kept for [`Session::next_free_window`]: busy, tentative and out of office take
    /// their time, working elsewhere and no information don't, and someone whose times couldn't
    /// be had, or hasn't come in [`SCHEDULE_WAIT`], counts as free. Someone's still on their way:
    /// [`NextFree::Waiting`].
    pub fn next_free_time(&self, account: &str, emails: &[String], from: i64, length: i64, except: Option<(&str, Option<i64>)>) -> NextFree {
        let (window_from, window_to) = self.next_free_window(from);
        if length <= 0 || length > 86_400 {
            return NextFree::None;
        }
        let mut hi = window_to;
        let mut taken: Vec<(i64, i64)> = Vec::new();
        for email in self.next_free_people(emails) {
            let k = key(account, &email, window_from, window_to);
            // Awaited past [`SCHEDULE_WAIT`]: no information, as the Schedule view says it.
            let late = || self.free_busy_asked.get(&k).is_some_and(|at| self.clock.now.saturating_sub(*at) >= SCHEDULE_WAIT);
            match self.free_busy.get(&k) {
                Some(Fetched::Loading) if late() => {}
                None | Some(Fetched::Loading) => return NextFree::Waiting,
                Some(Fetched::Failed(_)) => {}
                Some(Fetched::Ready(a)) if a.error.is_some() => {}
                Some(Fetched::Ready(a)) => {
                    // As many stretches as are kept: past the last one, nothing is known.
                    if a.slots.len() >= MAX_SLOTS {
                        hi = hi.min(a.slots.iter().map(|s| s.end).max().unwrap_or(hi));
                    }
                    taken.extend(
                        a.slots
                            .iter()
                            .filter(|s| matches!(s.kind, BusyKind::Busy | BusyKind::Tentative | BusyKind::OutOfOffice))
                            .map(|s| (s.start, s.end)),
                    );
                }
            }
        }
        let lo = self.on_the_half_hour(from.max(self.clock.now));
        let mine = |a: &str, c: &str| a == account && crate::session::pim::own_calendar(c);
        let skipped = |it: &AgendaItem| match except {
            Some((uid, occurrence)) => it.uid == uid && occurrence.is_none_or(|o| it.occurrence == o),
            None => false,
        };
        taken.extend(
            self.agenda_of(lo, hi, &mine)
                .into_iter()
                .filter(|it| {
                    !skipped(it)
                        && it.show_as != ShowAs::Free
                        && !it.status.eq_ignore_ascii_case("CANCELLED")
                        && !it.answer.as_deref().is_some_and(|a| a.eq_ignore_ascii_case("DECLINED"))
                })
                .map(|it| (it.start, it.end.max(it.start + 1))),
        );
        let taken = merged(taken);
        let (work_from, work_to) = self.prefs.calendar_look.work_hours();
        let (work_from, work_to) = (i64::from(work_from) * 60, i64::from(work_to) * 60);
        // A meeting longer than the working day can't fit in one: any time of any day.
        let whole_days = length > work_to - work_from;
        let first_day = self.clock.local_day(lo);
        for day in first_day..first_day.saturating_add(NEXT_FREE_DAYS + 1) {
            let midnight = self.clock.midnight(day);
            if midnight >= hi {
                break;
            }
            let (open, close) = if whole_days {
                (midnight, self.clock.midnight(day + 1))
            } else if (day + 3).rem_euclid(7) < 5 {
                (self.clock.utc(day * 86_400 + work_from), self.clock.utc(day * 86_400 + work_to))
            } else {
                continue;
            };
            let close = close.min(hi);
            let mut start = self.on_the_half_hour(open.max(lo));
            while start.saturating_add(length) <= close {
                // The first stretch that ends after it starts (they're merged: in order of both
                // their starts and their ends), in the way if it starts before it ends.
                let next = taken.get(taken.partition_point(|(_, b)| *b <= start));
                match next.filter(|(a, _)| *a < start + length) {
                    None => return NextFree::At(start),
                    // Past what's in the way, on the half hour again.
                    Some((_, b)) => start = self.on_the_half_hour((*b).max(start + 1)),
                }
            }
        }
        NextFree::None
    }

    /// `t`, or the first local half hour after it.
    fn on_the_half_hour(&self, t: i64) -> i64 {
        let local = self.clock.local(t);
        let up = local.saturating_add(STEP - 1).div_euclid(STEP).saturating_mul(STEP);
        t.saturating_add(up - local)
    }
}

/// Stretches merged where they meet or overlap, in order.
fn merged(mut spans: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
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
