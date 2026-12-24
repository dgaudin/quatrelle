// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The second time zone of the Day and Week views (File › Options › Calendar): a column of its
//! hours before those here, each under its name. Each hour is the one its clocks show at that
//! instant. A week has one column for all its days: the hours of the days the two zones are as far
//! apart as they mostly are; a day they aren't says by how much in its heading.

use quatrelle_engine::model::zone::{Zone, utc_text};
use quatrelle_engine::{ahead_on, time_in};

use super::*;

/// The width of its hours, before those here.
pub(super) const WIDTH: f32 = 58.0;

/// The column, as the days shown have it.
pub(super) struct Column {
    zone: Zone,
    name: String,
    /// The day whose hours the column has, and how far ahead the zone is then, in seconds.
    day: i64,
    ahead: i64,
    /// More than a day is shown.
    several: bool,
}

impl Column {
    /// The column for `days`, when a second zone is shown.
    pub(super) fn of(s: &Session, days: &[i64]) -> Option<Column> {
        let second = &s.prefs.defaults.second_zone;
        let zone = second.shown()?;
        let apart: Vec<(i64, [i64; 3])> = days.iter().map(|d| (*d, ahead_on(&s.clock, zone, *d))).collect();
        // The days neither's clocks change; of them, the first that is as most are.
        let steady: Vec<(i64, i64)> = apart.iter().filter(|(_, [a, b, c])| a == b && b == c).map(|(d, [a, ..])| (*d, *a)).collect();
        let alike = |ahead: i64| steady.iter().filter(|(_, a)| *a == ahead).count();
        let most = steady.iter().map(|(_, a)| alike(*a)).max().unwrap_or(0);
        let first = apart.first().map(|(d, [_, noon, _])| (*d, *noon));
        let (day, ahead) = steady.iter().copied().find(|(_, a)| alike(*a) == most).or(first)?;
        Some(Column { zone, name: second.name(), day, ahead, several: days.len() > 1 })
    }

    /// What its clocks show when those here show `secs` from midnight: `HH:MM`, or nothing for an
    /// hour the clocks here pass over.
    pub(super) fn hour(&self, s: &Session, secs: i64) -> Option<String> {
        time_in(&s.clock, self.zone, self.day, secs).map(|t| format!("{:02}:{:02}", t / 3600, t % 3600 / 60))
    }

    /// What the heading of `day` says when the zone isn't then as far ahead as the column has it:
    /// `+1 h`, `−0:30`; and whether that's for part of the day alone.
    pub(super) fn shift(&self, s: &Session, day: i64) -> Option<(String, bool)> {
        let [start, noon, end] = ahead_on(&s.clock, self.zone, day).map(|a| a.saturating_sub(self.ahead));
        let shift = [noon, start, end].into_iter().find(|a| *a != 0).filter(|_| self.several)?;
        let in_part = [start, noon, end].iter().any(|a| *a != shift);
        let sign = if shift < 0 { '−' } else { '+' };
        let m = shift.unsigned_abs() / 60;
        let text = if m.is_multiple_of(60) { format!("{sign}{} h", m / 60) } else { format!("{sign}{}:{:02}", m / 60, m % 60) };
        Some((text, in_part))
    }

    /// That, in `r` of the day's heading, the zone's name after it as room allows; in whole words
    /// under the pointer.
    pub(super) fn note(&self, ui: &mut Ui, t: &Tokens, r: Rect, (shift, in_part): &(String, bool), salt: (i64, usize)) {
        let text = widgets::one_line(ui, &format!("{shift} · {}", self.name), theme::regular(11.0), t.warn, r.width());
        ui.painter().galley(pos2(r.max.x - text.size().x, r.center().y - text.size().y / 2.0), text, t.warn);
        let resp = ui.interact(r, ui.scope_id().with(("zone-shift", salt)), Sense::hover());
        let about = if *in_part {
            tf!("For part of that day, {zone} is {shift} from the hours shown at the side", zone = self.name, shift = shift)
        } else {
            tf!("That day, {zone} is {shift} from the hours shown at the side", zone = self.name, shift = shift)
        };
        widgets::named(ui, &resp, &about, true, None);
        resp.on_hover_text(about);
    }

    /// The names over the two columns of hours, in the heading's `gutter`: this zone's, then the one
    /// here; each zone whole, with its offset, under the pointer.
    pub(super) fn names(&self, ui: &mut Ui, s: &Session, t: &Tokens, head: Rect, gutter: f32) {
        let here = s.clock.local_zone();
        let noon = s.clock.utc(self.day.saturating_mul(86_400).saturating_add(43_200));
        let columns = [(self.name.as_str(), self.zone, 0.0, WIDTH), (&here.place(), here, WIDTH, gutter)];
        for (name, zone, from, to) in columns {
            let r = Rect::from_x_y_ranges(head.min.x + from..=head.min.x + to - 4.0, head.max.y - 20.0..=head.max.y);
            let text = widgets::one_line(ui, name, theme::regular(11.0), t.dim, r.width());
            ui.painter().galley(pos2(r.max.x - text.size().x, r.center().y - text.size().y / 2.0), text, t.dim);
            let resp = ui.interact(r, ui.scope_id().with(("zone-name", from as i32)), Sense::hover());
            let offset = utc_text(zone.offset_at(noon));
            let whole = zone.name().map_or_else(|| offset.clone(), |id| format!("{id} ({offset})"));
            widgets::named(ui, &resp, &format!("{name}, {whole}"), true, None);
            resp.on_hover_text(whole);
        }
    }
}
