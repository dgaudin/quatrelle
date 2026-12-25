// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A day, a work week or a week printed as the calendar shows it (upstream issue #329): the
//! hours down the side (the working hours set in Options, and any hour an event falls in), each
//! event where it falls and as long as it lasts, side by side with those it overlaps
//! ([`crate::side_by_side`]), the all-day ones in a band over the hours. A month is printed as
//! boxes of days.

use super::*;

/// The shortest an event is taken to last, to tell those it overlaps (it's drawn that tall).
const SHORTEST: i64 = 20 * 60;

impl Session {
    /// `days` (each local day with its heading) as the day and week views show them.
    pub(super) fn days_with_hours<'a>(
        &self,
        days: Vec<(i64, Vec<Vec<print::Run>>)>,
        on: &dyn Fn(i64) -> (Vec<&'a AgendaItem>, usize),
    ) -> print::Block {
        let (start, end) = {
            let w = self.work_summary();
            (w.start, w.end)
        };
        let (mut first, mut last) = (u32::from(start) / 60, u32::from(end).div_ceil(60));
        let mut out = Vec::new();
        // The second time zone's hours, as the view shows them beside those here.
        let shown: Vec<i64> = days.iter().map(|(d, _)| *d).collect();
        let zone = crate::ZoneColumn::of(self, &shown);
        for (d, mut heading) in days {
            // A day it isn't as far off as in the others says so.
            if let Some((shift, _)) = zone.as_ref().and_then(|z| z.shift(self, d)) {
                let said = format!("{} {shift}", zone.as_ref().map_or("", |z| z.name.as_str()));
                heading.push(vec![print::Run { size: Some(6.5), color: Some(DIM), ..run(said) }]);
            }
            let (day0, day1) = (self.local_midnight(d), self.local_midnight(d + 1));
            let (items, all) = on(d);
            // A day's own: what starts and ends within a day; longer ones go with the all-day.
            let timed = |i: &&AgendaItem| !i.all_day && i.end.saturating_sub(i.start) < 86_400;
            let mut todays: Vec<&AgendaItem> = items.iter().copied().filter(timed).collect();
            todays.sort_by_key(|i| (i.start, std::cmp::Reverse(i.end.saturating_sub(i.start))));
            // The local time it's at on this day: from its start when it began the day before,
            // to its end when it goes on after.
            let minute = |t: i64| -> u32 {
                if t <= day0 {
                    0
                } else if t >= day1 {
                    24 * 60
                } else {
                    let c = dates::civil(t, &self.clock);
                    (c.hour * 60 + c.minute).min(24 * 60)
                }
            };
            let events = crate::side_by_side(&todays, SHORTEST)
                .into_iter()
                .map(|(i, lane, lanes)| {
                    let (start, end) = (minute(i.start), minute(i.end.max(i.start)));
                    first = first.min(start / 60);
                    last = last.max(end.div_ceil(60));
                    let mut detail = format!("{} – {}", self.print_hm(i.start), self.print_hm(i.end));
                    if !i.location.trim().is_empty() {
                        detail = format!("{detail} · {}", short(i.location.trim()));
                    }
                    print::HourEvent { start, end, lane, lanes, title: self.event_title(i), detail }
                })
                .collect();
            let all_day = items.iter().filter(|i| !timed(i)).map(|i| self.event_title(i)).collect();
            out.push(print::HoursDay { heading, all_day, events, hidden: all.saturating_sub(items.len()), more: self.word("{n} more") });
        }
        let first = first.min(23);
        let last = last.clamp(first + 1, 24);
        let labels = (first..last).map(|h| format!("{h:02}:00")).collect();
        let other = zone.map(|z| print::OtherHours {
            labels: (first..last).map(|h| z.hour(self, i64::from(h) * 3600).unwrap_or_default()).collect(),
            name: z.name.clone(),
            here: self.clock.local_zone().place(),
        });
        print::Block::Hours(print::Hours { days: out, first, last, labels, other })
    }
}
