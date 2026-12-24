// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How the hours of the Day and Week views are laid out: a line for each step of the time scale
//! (a half hour at first: Calendar › View › Time scale), every line as tall whatever it stands
//! for, as Outlook draws them; and the whole day, or only the working hours (whole hours round
//! them: Calendar › View › Working hours).

use super::*;

/// The height of a line of the time scale, whatever it stands for (a half hour's at first).
pub(crate) const LINE: f32 = HOUR / 2.0;

/// The hours as drawn: what a line stands for, and the stretch of the day shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hours {
    /// Minutes a line stands for (one of the engine's `TIME_SCALES`).
    pub(crate) scale: i64,
    /// The stretch of the day drawn, in seconds from local midnight: the whole day, or the
    /// working hours.
    pub(crate) from: i64,
    pub(crate) to: i64,
}

/// What the clocks here show at the instant `t`, in seconds from midnight of `day`: where it's
/// drawn in that day's hours. (On the two days a year they change, the seconds gone by since
/// midnight aren't it: an appointment at nine was drawn at eight, or ten.)
pub(crate) fn clock_secs(s: &Session, day: i64, t: i64) -> i64 {
    s.clock.local(t).saturating_sub(day.saturating_mul(86_400))
}

/// [`clock_secs`] of both ends of a stretch: never the wrong way round, as one across the hour the clocks
/// show twice would be.
pub(crate) fn clock_span(s: &Session, day: i64, start: i64, end: i64) -> (i64, i64) {
    let a = clock_secs(s, day, start);
    let b = clock_secs(s, day, end);
    (a, if end > start { b.max(a.saturating_add(1)) } else { b })
}

/// The instant the clocks here show `secs` from midnight of `day`: [`clock_secs`] the other way.
pub(crate) fn instant(s: &Session, day: i64, secs: i64) -> i64 {
    s.clock.utc(day.saturating_mul(86_400).saturating_add(secs))
}

/// [`instant`], for what is at `now` and dragged there: an hour that comes twice (the clocks go back) is the
/// one `now` is in, or comes from, not always the first.
pub(crate) fn instant_from(s: &Session, day: i64, secs: i64, now: i64) -> i64 {
    let wall = day.saturating_mul(86_400).saturating_add(secs);
    let kept = wall.saturating_sub(s.clock.local(now).saturating_sub(now));
    if s.clock.local(kept) == wall { kept } else { s.clock.utc(wall) }
}

/// The instant `days` days after `t` at the same hour by the clocks here. (The seconds of as many days
/// take an appointment an hour off when the clocks change in between, and a whole day to the day before.)
pub(crate) fn days_after(s: &Session, t: i64, days: i64) -> i64 {
    s.clock.utc(s.clock.local(t).saturating_add(days.saturating_mul(86_400)))
}

impl Hours {
    /// The whole day, a line a half hour, as at first.
    #[cfg(test)]
    pub(crate) const DAY: Hours = Hours { scale: 30, from: 0, to: 86_400 };

    /// The hours as the settings have them.
    pub(crate) fn of(s: &Session) -> Hours {
        let look = &s.prefs.calendar_look;
        let scale = i64::from(look.scale()).max(1);
        let (from, to) = if look.working_hours_only {
            let (start, end) = look.work_hours();
            (i64::from(start) / 60 * 3600, (i64::from(end) + 59) / 60 * 3600)
        } else {
            (0, 86_400)
        };
        Hours { scale, from: from.clamp(0, 86_400 - 3600), to: to.clamp(from + 3600, 86_400) }
    }

    /// The height of an hour.
    pub(crate) fn hour(&self) -> f32 {
        LINE * 60.0 / self.scale as f32
    }

    /// Seconds a line stands for.
    pub(crate) fn line_secs(&self) -> i64 {
        self.scale * 60
    }

    /// The height of the hours drawn.
    pub(crate) fn height(&self) -> f32 {
        (self.to - self.from) as f32 / 3600.0 * self.hour()
    }

    /// Where `secs` from midnight is drawn, the grid's top at `top`.
    pub(crate) fn y(&self, top: f32, secs: i64) -> f32 {
        top + (secs - self.from) as f32 / 3600.0 * self.hour()
    }

    /// Seconds from midnight at height `y`, the grid's top at `top`.
    pub(crate) fn secs_at(&self, top: f32, y: f32) -> i64 {
        self.from + ((y - top) / self.hour() * 3600.0).round() as i64
    }

    /// The first and the last line drawn, counted from midnight.
    pub(crate) fn lines(&self) -> (i64, i64) {
        let n = self.line_secs();
        (self.from / n, (self.to / n - 1).max(self.from / n))
    }

    /// The line at height `y` (counted from midnight), within those drawn.
    pub(crate) fn line_at(&self, top: f32, y: f32) -> i64 {
        let (first, last) = self.lines();
        (first + ((y - top) / LINE).floor() as i64).clamp(first, last)
    }

    /// Where line `line` (counted from midnight) starts, the grid's top at `top`.
    pub(crate) fn line_y(&self, top: f32, line: i64) -> f32 {
        self.y(top, line * self.line_secs())
    }

    /// The grain a dragged time snaps to: the quarter hour, or a line where the scale is finer.
    pub(crate) fn snap(&self) -> i64 {
        self.line_secs().min(900)
    }

    /// Whether `secs` from midnight is among the hours drawn.
    pub(crate) fn shows(&self, secs: i64) -> bool {
        (self.from..=self.to).contains(&secs)
    }

    /// Where the hours first open, from the grid's top: half an hour before the working day,
    /// when the whole day is drawn; its top otherwise.
    pub(crate) fn opening(&self, s: &Session) -> f32 {
        let start = i64::from(s.prefs.calendar_look.work_hours().0) * 60;
        self.y(0.0, (start - 1800).max(self.from)).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every scale draws its lines as tall as the half hour's, so an hour grows as the scale
    /// gets finer; the working hours draw from the whole hour before they start to the one after
    /// they end, and a line is found within them whatever the height.
    #[test]
    fn lines_stand_for_the_scale_within_the_hours_shown() {
        let noon = 1_800_000_000 - 1_800_000_000 % 86_400 + 12 * 3600;
        let mut s = Session::open(None, quatrelle_engine::model::dates::Clock::new(noon, 0));
        assert_eq!(Hours::of(&s), Hours::DAY);
        assert_eq!(Hours::DAY.hour(), HOUR, "a half hour a line: as before");
        for (scale, hour) in [(60, LINE), (15, 4.0 * LINE), (10, 6.0 * LINE), (6, 10.0 * LINE), (5, 12.0 * LINE)] {
            s.prefs.calendar_look.time_scale = scale;
            let h = Hours::of(&s);
            assert!((h.hour() - hour).abs() < 0.01, "{scale}: {}", h.hour());
            assert_eq!(h.lines(), (0, 1440 / i64::from(scale) - 1));
            assert_eq!(h.line_at(0.0, LINE * 2.5), 2);
        }
        s.prefs.calendar_look.time_scale = 30;
        s.prefs.calendar_look.working_hours_only = true;
        s.prefs.calendar_look.work_start = 8 * 60 + 30;
        s.prefs.calendar_look.work_end = 17 * 60 + 30;
        let h = Hours::of(&s);
        assert_eq!((h.from, h.to), (8 * 3600, 18 * 3600), "whole hours round the working day");
        assert_eq!(h.lines(), (16, 35));
        assert_eq!(h.line_at(100.0, 0.0), 16, "above the grid: its first line");
        assert_eq!(h.line_at(100.0, 1e9), 35, "below it: its last");
        assert_eq!(h.secs_at(100.0, 100.0 + HOUR), 9 * 3600);
        assert!((h.y(100.0, 9 * 3600) - (100.0 + HOUR)).abs() < 0.01);
        assert!((h.height() - 10.0 * HOUR).abs() < 0.01);
        assert_eq!(h.opening(&s), 0.0, "only the working hours: open at their top");
        assert!(!h.shows(7 * 3600) && h.shows(12 * 3600));
        // A settings file that says what isn't a working day draws the one at first.
        s.prefs.calendar_look.work_start = 900;
        s.prefs.calendar_look.work_end = 60;
        assert_eq!((Hours::of(&s).from, Hours::of(&s).to), (8 * 3600, 17 * 3600));
    }
}
