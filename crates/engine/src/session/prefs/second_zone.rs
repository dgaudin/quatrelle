// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A second time zone in the calendar's Day and Week views (File › Options › Calendar), as
//! Outlook's: what its clocks show beside the hours here. Each hour is worked out from the instant
//! it is on its own day, so it's right on the days either zone's clocks change and in zones a half
//! or a quarter of an hour off.

use quatrelle_model::zone::Zone;

use super::*;

/// The longest name given to it, in characters.
pub const ZONE_LABEL_MAX: usize = 30;

/// The second time zone chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SecondZone {
    /// Shown; one switched off is kept for the next time.
    pub on: bool,
    /// Its name in the IANA database (`Asia/Tokyo`), or an offset (`+0530`).
    pub zone: String,
    /// The name it goes by over its hours; empty: its place's.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
}

impl SecondZone {
    pub(super) fn is_none(&self) -> bool {
        *self == SecondZone::default()
    }

    /// As the settings file has it: a zone that isn't one is none.
    pub(super) fn read(v: Option<&Value>) -> SecondZone {
        let Some(v) = v else { return SecondZone::default() };
        let text = |name: &str| v.get(name).and_then(Value::as_str).unwrap_or_default();
        match Zone::named(text("zone")) {
            Some(z) => SecondZone { on: v.get("on") == Some(&Value::Bool(true)), zone: z.id(), label: zone_label(text("label")) },
            None => SecondZone::default(),
        }
    }

    /// The zone, while it's to be shown.
    pub fn shown(&self) -> Option<Zone> {
        Zone::named(&self.zone).filter(|_| self.on)
    }

    /// The name over its hours.
    pub fn name(&self) -> String {
        if self.label.is_empty() { Zone::named(&self.zone).map(|z| z.place()).unwrap_or_default() } else { self.label.clone() }
    }
}

/// A name for a time zone's hours, on one line, trimmed, [`ZONE_LABEL_MAX`] characters at most.
pub fn zone_label(text: &str) -> String {
    let line = quatrelle_model::pim::teams::one_line(text);
    line.trim().chars().take(ZONE_LABEL_MAX).collect::<String>().trim_end().to_string()
}

/// What `zone`'s clocks show when those of `clock` show `secs` from midnight of the local `day`: in
/// seconds from its own midnight. None when the clocks here never show that time (they go forward
/// over it); one they show twice is the first.
pub fn time_in(clock: &Clock, zone: Zone, day: i64, secs: i64) -> Option<i64> {
    let wall = day.saturating_mul(86_400).saturating_add(secs);
    let at = clock.utc(wall);
    (clock.local(at) == wall).then(|| zone.local(at).rem_euclid(86_400))
}

/// How far ahead of the clocks here `zone`'s are as the local `day` starts, at its noon and as it
/// ends, in seconds: not all the same when either's clocks change that day.
pub fn ahead_on(clock: &Clock, zone: Zone, day: i64) -> [i64; 3] {
    let noon = clock.utc(day.saturating_mul(86_400).saturating_add(43_200));
    [clock.midnight(day), noon, clock.midnight(day.saturating_add(1)).saturating_sub(1)].map(|t| zone.offset_at(t).saturating_sub(clock.offset_at(t)))
}

/// The second zone's hours beside those of several days (a week's, on screen or on paper): one
/// column for them all, of the hours of the days the two zones are as far apart as they mostly
/// are.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneColumn {
    pub zone: Zone,
    /// The name over it.
    pub name: String,
    /// The day whose hours it has, and how far ahead the zone is then, in seconds.
    pub day: i64,
    ahead: i64,
    /// It's for more than a day.
    several: bool,
}

impl ZoneColumn {
    /// The column for `days`, when a second zone is shown.
    pub fn of(s: &Session, days: &[i64]) -> Option<ZoneColumn> {
        let second = &s.prefs.defaults.second_zone;
        let zone = second.shown()?;
        let apart: Vec<(i64, [i64; 3])> = days.iter().map(|d| (*d, ahead_on(&s.clock, zone, *d))).collect();
        // The days neither's clocks change; of them, the first that is as most are.
        let steady: Vec<(i64, i64)> = apart.iter().filter(|(_, [a, b, c])| a == b && b == c).map(|(d, [a, ..])| (*d, *a)).collect();
        let alike = |ahead: i64| steady.iter().filter(|(_, a)| *a == ahead).count();
        let most = steady.iter().map(|(_, a)| alike(*a)).max().unwrap_or(0);
        let first = apart.first().map(|(d, [_, noon, _])| (*d, *noon));
        let (day, ahead) = steady.iter().copied().find(|(_, a)| alike(*a) == most).or(first)?;
        Some(ZoneColumn { zone, name: second.name(), day, ahead, several: days.len() > 1 })
    }

    /// What its clocks show when those here show `secs` from midnight: `HH:MM`, or nothing for an
    /// hour the clocks here pass over.
    pub fn hour(&self, s: &Session, secs: i64) -> Option<String> {
        time_in(&s.clock, self.zone, self.day, secs).map(|t| format!("{:02}:{:02}", t / 3600, t % 3600 / 60))
    }

    /// What the heading of `day` says when the zone isn't then as far ahead as the column has it:
    /// `+1 h`, `−0:30`; and whether that's for part of the day alone.
    pub fn shift(&self, s: &Session, day: i64) -> Option<(String, bool)> {
        let [start, noon, end] = ahead_on(&s.clock, self.zone, day).map(|a| a.saturating_sub(self.ahead));
        let shift = [noon, start, end].into_iter().find(|a| *a != 0).filter(|_| self.several)?;
        let in_part = [start, noon, end].iter().any(|a| *a != shift);
        let sign = if shift < 0 { '−' } else { '+' };
        let m = shift.unsigned_abs() / 60;
        let text = if m.is_multiple_of(60) { format!("{sign}{} h", m / 60) } else { format!("{sign}{}:{:02}", m / 60, m % 60) };
        Some((text, in_part))
    }
}
