// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Do not disturb: a silence the user asks for (for a while, or until they end it) and quiet
//! hours each day. While one holds, nothing is shown on the desktop and nothing sounds; the
//! badges and counts go on. A calendar reminder and a call that rings go through, unless the
//! user says otherwise. What comes during a silence isn't told again when it ends: the badges say it.
//!
//! The rule is worked out from the clock it is given ([`Quiet::silence`]), in local time: hours
//! that run past midnight belong to the day they begin on, and both ends are placed in the zone
//! of their own date (the night the clocks change is as long as it is).
//!
//! What is hostile here: the settings file may say anything. Times past the end of a day read as
//! its end, days that aren't weekdays are never one, and a time far away is only a long silence,
//! which a click ends.

use quatrelle_model::dates::{self, Clock};

use super::*;

/// A silence with no end of its own: until the user ends it.
const UNTIL_ENDED: i64 = i64::MAX;
/// The minutes of a day: the latest a quiet hour's end can be.
const DAY_MINUTES: u16 = 24 * 60;
/// "Until tomorrow" ends at this hour, as a conversation's mute does.
const MORNING: i64 = 8;

/// How long the user asks for silence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilenceFor {
    HalfHour,
    Hour,
    /// Until 8:00 tomorrow.
    Tomorrow,
    /// Until the user ends it.
    UntilEnded,
}

impl SilenceFor {
    pub const ALL: [SilenceFor; 4] = [SilenceFor::HalfHour, SilenceFor::Hour, SilenceFor::Tomorrow, SilenceFor::UntilEnded];

    /// The word a command takes for it.
    pub fn code(self) -> &'static str {
        match self {
            SilenceFor::HalfHour => "30m",
            SilenceFor::Hour => "1h",
            SilenceFor::Tomorrow => "tomorrow",
            SilenceFor::UntilEnded => "untilEnded",
        }
    }

    pub fn from_code(c: &str) -> Option<SilenceFor> {
        SilenceFor::ALL.into_iter().find(|f| f.code() == c)
    }
}

/// A silence that holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Silence {
    /// When it ends, in Unix seconds; none: when the user ends it.
    pub until: Option<i64>,
    /// The quiet hours alone make it (the user didn't ask for one now).
    pub hours: bool,
}

/// The silence asked for, the quiet hours, and what goes through them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Quiet {
    /// Silent until this time (Unix seconds); 0: not.
    until: i64,
    /// The quiet hours running are ended by hand: they count again from this time.
    skipped: i64,
    /// Quiet hours each day.
    pub hours: bool,
    /// From and to, in minutes past midnight; `to` at or before `from` is the next day's.
    from: u16,
    to: u16,
    /// The weekdays they begin on (0 Monday … 6 Sunday).
    pub days: BTreeSet<u32>,
    /// Calendar reminders are silent too.
    pub reminders: bool,
    /// Calls that ring are silent too.
    pub calls: bool,
}

impl Default for Quiet {
    fn default() -> Quiet {
        Quiet { until: 0, skipped: 0, hours: false, from: 19 * 60, to: 7 * 60, days: (0..7).collect(), reminders: false, calls: false }
    }
}

impl Quiet {
    /// The quiet hours' start and end, in minutes past midnight.
    pub fn times(&self) -> (u16, u16) {
        (self.from.min(DAY_MINUTES - 1), self.to.min(DAY_MINUTES))
    }

    /// Set them; a time past the day's end is its end.
    pub fn set_times(&mut self, from: u16, to: u16) {
        (self.from, self.to) = (from.min(DAY_MINUTES - 1), to.min(DAY_MINUTES));
    }

    /// The silence that holds at the clock's time, if any: the one asked for, the quiet hours, or
    /// both (then the one that ends last says when).
    pub fn silence(&self, clock: &Clock) -> Option<Silence> {
        let asked = (self.until > clock.now).then_some(self.until);
        let hours = self.hours_until(clock).filter(|_| clock.now >= self.skipped);
        let until = asked.into_iter().chain(hours).max()?;
        Some(Silence { until: (until != UNTIL_ENDED).then_some(until), hours: asked.is_none() })
    }

    /// When the quiet hours that hold now end.
    fn hours_until(&self, clock: &Clock) -> Option<i64> {
        if !self.hours {
            return None;
        }
        let (from, to) = self.times();
        let today = dates::today(clock);
        // Those begun yesterday may run into today.
        [today.saturating_sub(1), today]
            .into_iter()
            .filter(|day| self.days.contains(&dates::weekday_index(*day)))
            .filter_map(|day| {
                let at = |day: i64, minutes: u16| clock.utc(day.saturating_mul(86_400).saturating_add(i64::from(minutes) * 60));
                let (start, end) = (at(day, from), at(if to <= from { day.saturating_add(1) } else { day }, to));
                (start <= clock.now && clock.now < end).then_some(end)
            })
            .max()
    }

    /// Ask for silence from now.
    pub fn begin(&mut self, how_long: SilenceFor, clock: &Clock) {
        self.skipped = 0;
        self.until = match how_long {
            SilenceFor::HalfHour => clock.now.saturating_add(1_800),
            SilenceFor::Hour => clock.now.saturating_add(3_600),
            SilenceFor::Tomorrow => clock.utc(dates::today(clock).saturating_add(1).saturating_mul(86_400).saturating_add(MORNING * 3_600)),
            SilenceFor::UntilEnded => UNTIL_ENDED,
        };
    }

    /// End the silence that holds: the one asked for, and the quiet hours running (the next ones
    /// come as usual).
    pub fn end(&mut self, clock: &Clock) {
        self.until = 0;
        self.skipped = self.hours_until(clock).unwrap_or(0);
    }

    /// The quiet hours changed: what was ended by hand was the ones before.
    pub fn hours_changed(&mut self) {
        self.skipped = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Wednesday, 2026-12-23, at `h`:`m` UTC.
    fn at(h: i64, m: i64) -> Clock {
        Clock::new(1_797_984_000 + h * 3_600 + m * 60, 0)
    }

    fn nights() -> Quiet {
        let mut q = Quiet { hours: true, ..Quiet::default() };
        q.set_times(22 * 60, 7 * 60);
        q
    }

    #[test]
    fn the_test_day_is_a_wednesday() {
        assert_eq!((dates::weekday_index(dates::today(&at(0, 0))), at(0, 0).now % 86_400), (2, 0));
    }

    #[test]
    fn a_silence_asked_for_ends_when_it_was_said_to() {
        let mut q = Quiet::default();
        let now = at(15, 0);
        assert_eq!(q.silence(&now), None);
        q.begin(SilenceFor::HalfHour, &now);
        assert_eq!(q.silence(&at(15, 29)), Some(Silence { until: Some(at(15, 30).now), hours: false }));
        assert_eq!(q.silence(&at(15, 30)), None);
        q.begin(SilenceFor::Hour, &now);
        assert_eq!(q.silence(&now).and_then(|s| s.until), Some(at(16, 0).now));
        q.begin(SilenceFor::Tomorrow, &now);
        assert_eq!(q.silence(&now).and_then(|s| s.until), Some(at(32, 0).now), "8:00 the next day");
        q.begin(SilenceFor::UntilEnded, &now);
        assert_eq!(q.silence(&at(24 * 400, 0)), Some(Silence { until: None, hours: false }));
        q.end(&now);
        assert_eq!(q.silence(&now), None);
    }

    #[test]
    fn quiet_hours_run_past_midnight_from_the_day_they_begin() {
        let mut q = nights();
        assert_eq!(q.silence(&at(21, 59)), None);
        assert_eq!(q.silence(&at(22, 0)), Some(Silence { until: Some(at(31, 0).now), hours: true }));
        assert_eq!(q.silence(&at(3, 0)).and_then(|s| s.until), Some(at(7, 0).now), "Tuesday's");
        assert_eq!(q.silence(&at(7, 0)), None);
        // Only on Wednesdays: Tuesday's night isn't one, Wednesday's runs into Thursday.
        q.days = [2].into();
        assert_eq!(q.silence(&at(3, 0)), None);
        assert!(q.silence(&at(27, 0)).is_some());
        assert_eq!(q.silence(&at(24 + 22, 30)), None, "Thursday's");
        q.days.clear();
        assert_eq!(q.silence(&at(23, 0)), None);
    }

    #[test]
    fn quiet_hours_within_a_day_and_all_day() {
        let mut q = nights();
        q.set_times(12 * 60, 14 * 60);
        assert_eq!((q.silence(&at(11, 59)), q.silence(&at(14, 0))), (None, None));
        assert!(q.silence(&at(13, 0)).is_some());
        // The same time twice: the whole day from it.
        q.set_times(9 * 60, 9 * 60);
        assert!(q.silence(&at(8, 0)).is_some() && q.silence(&at(10, 0)).is_some());
    }

    /// The hours are local ones, each placed in the offset of its own date: the night the clocks
    /// go forward in Europe ends at 7:00 there, an hour sooner.
    #[test]
    fn quiet_hours_follow_the_change_of_clocks() {
        let zone = quatrelle_model::zone::Zone::named("Europe/Paris");
        assert!(zone.is_some(), "the zone is known");
        // Saturday 2026-03-28, 22:30 in Paris (UTC+1); the clocks change that night.
        let clock = Clock::new(1_774_733_400, 3_600).in_zone(zone);
        let until = nights().silence(&clock).and_then(|s| s.until);
        // Sunday 7:00 in Paris is 5:00 UTC.
        assert_eq!(until, Some(1_774_760_400));
    }

    /// One click ends the silence that holds, the quiet hours running with it; the next come as
    /// usual.
    #[test]
    fn ending_quiet_hours_lets_the_next_ones_come() {
        let mut q = nights();
        q.begin(SilenceFor::Hour, &at(22, 30));
        q.end(&at(22, 45));
        assert_eq!((q.silence(&at(22, 45)), q.silence(&at(30, 59))), (None, None));
        assert!(q.silence(&at(46, 0)).is_some(), "the next night");
        // Asked for again, it holds at once.
        q.begin(SilenceFor::Hour, &at(23, 0));
        assert!(q.silence(&at(23, 1)).is_some());
    }

    #[test]
    fn the_silence_that_ends_last_says_when() {
        let mut q = nights();
        q.begin(SilenceFor::Hour, &at(21, 30));
        assert_eq!(q.silence(&at(22, 0)), Some(Silence { until: Some(at(31, 0).now), hours: false }));
    }

    /// A file that says anything: nothing overflows, and a click ends it.
    #[test]
    fn hostile_settings_are_held_in_bounds() {
        let said =
            r#"{"until":9223372036854775806,"skipped":-9223372036854775808,"hours":true,"from":65535,"to":65535,"days":[0,1,2,3,4,5,6,4294967295]}"#;
        let mut q: Quiet = serde_json::from_str(said).unwrap_or_default();
        assert_eq!(q.times(), (1_439, 1_440));
        for now in [i64::MIN, -1, 0, i64::MAX] {
            let _ = q.silence(&Clock::new(now, 0));
        }
        assert!(q.silence(&at(12, 0)).is_some());
        q.end(&at(12, 0));
        assert_eq!(q.silence(&at(12, 0)), None);
    }
}
