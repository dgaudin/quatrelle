// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Calendar arithmetic for the message list: date groups (Today, Yesterday, Last week…) and the
//! short and long times shown for a message. Pure integer maths on Unix seconds plus the local
//! time zone (its offset on the date shown), so it works the same everywhere, wasm included.

use serde::{Deserialize, Serialize};

use crate::zone::Zone;

/// "Now" and the local time zone, as the app reports them each frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clock {
    /// Unix seconds, UTC.
    pub now: i64,
    /// Local offset from UTC in seconds (east positive), now.
    pub offset: i32,
    /// The local time zone, when known: then each time is shown with the offset in force on its
    /// own date (summer or winter), not today's.
    #[serde(skip)]
    pub zone: Option<Zone>,
    /// The weekday the calendar's weeks start on: 0 Monday … 6 Sunday (another number: Monday).
    #[serde(skip)]
    pub first_day: u32,
}

impl Clock {
    pub fn new(now: i64, offset: i32) -> Clock {
        Clock { now, offset: offset.clamp(-14 * 3600, 14 * 3600), zone: None, first_day: 0 }
    }

    /// The same clock, its calendar weeks starting on `first_day` (0 Monday … 6 Sunday; another
    /// number: Monday).
    pub fn weeks_from(self, first_day: u32) -> Clock {
        Clock { first_day: if first_day < 7 { first_day } else { 0 }, ..self }
    }

    /// The first day of the calendar week the local `day` is in, as this clock's weeks start.
    pub fn week_of(&self, day: i64) -> i64 {
        week_start(day, self.first_day)
    }

    /// The same clock in a time zone.
    pub fn in_zone(self, zone: Option<Zone>) -> Clock {
        Clock { zone, ..self }
    }

    /// The local zone: the one known, else today's offset all year.
    pub fn local_zone(&self) -> Zone {
        self.zone.unwrap_or(Zone::Fixed(self.offset))
    }

    /// The local offset (seconds east of UTC) at the instant `t`.
    pub fn offset_at(&self, t: i64) -> i64 {
        self.local_zone().offset_at(t)
    }

    /// The local wall-clock time of the instant `t` (seconds since the epoch, as if UTC).
    pub fn local(&self, t: i64) -> i64 {
        t.saturating_add(self.offset_at(t))
    }

    /// The instant of a local wall-clock time.
    pub fn utc(&self, local: i64) -> i64 {
        self.local_zone().to_utc(local)
    }

    /// The instant a local day (days since the epoch) starts.
    pub fn midnight(&self, day: i64) -> i64 {
        self.utc(day.saturating_mul(86_400))
    }

    /// The local day (days since the epoch) the instant `t` falls on.
    pub fn local_day(&self, t: i64) -> i64 {
        self.local(t).div_euclid(86_400)
    }
}

/// A date split into its parts (proleptic Gregorian).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// 0 = Monday … 6 = Sunday.
    pub weekday: u32,
}

/// Days since 1970-01-01 → (year, month, day). Howard Hinnant's `civil_from_days`.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// (year, month, day) → days since 1970-01-01.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y.saturating_sub(1) } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m.clamp(1, 12));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d.clamp(1, 31)) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let far = if era < 0 { i64::MIN } else { i64::MAX };
    era.checked_mul(146_097).and_then(|e| e.checked_add(doe - 719_468)).unwrap_or(far)
}

/// The day (days since the epoch) a floating midnight names: `day * 86_400`, as Exchange's
/// `PidLidTaskStartDate`/`PidLidTaskDueDate` hold a date ([MS-OXOTASK] 2.2.2.2.4), is read as
/// UTC, whatever the local zone is — reading it in the local zone shifts the day west of UTC.
pub fn utc_day(t: i64) -> i64 {
    t.div_euclid(86_400)
}

/// Split a time into local calendar parts.
pub fn civil(t: i64, clock: &Clock) -> Civil {
    let local = clock.local(t);
    let days = local.div_euclid(86_400);
    let secs = local.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    // 1970-01-01 was a Thursday (weekday 3 when Monday is 0).
    let weekday = (days + 3).rem_euclid(7) as u32;
    Civil { year, month, day, hour: (secs / 3600) as u32, minute: ((secs % 3600) / 60) as u32, weekday }
}

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const WEEKDAYS_LONG: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn weekday_name(c: &Civil) -> &'static str {
    WEEKDAYS.get(c.weekday as usize).copied().unwrap_or("")
}

fn month_name(c: &Civil) -> &'static str {
    MONTHS.get(c.month.saturating_sub(1) as usize).copied().unwrap_or("")
}

/// The headings the message list groups by, newest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DateGroup {
    /// Dated in the future (a sender's clock is off): shown on top.
    Future,
    Today,
    Yesterday,
    /// Earlier this week (Monday-based); the weekday 0–6.
    ThisWeek(u32),
    LastWeek,
    TwoWeeksAgo,
    ThreeWeeksAgo,
    LastMonth,
    Older,
}

impl DateGroup {
    pub fn of(t: i64, clock: &Clock) -> DateGroup {
        let today = clock.local_day(clock.now);
        let day = clock.local_day(t);
        let diff = today - day;
        if diff < 0 {
            return DateGroup::Future;
        }
        if diff == 0 {
            return DateGroup::Today;
        }
        if diff == 1 {
            return DateGroup::Yesterday;
        }
        let today_wd = (today + 3).rem_euclid(7);
        let week_start = today - today_wd;
        if day >= week_start {
            return DateGroup::ThisWeek((day + 3).rem_euclid(7) as u32);
        }
        if day >= week_start - 7 {
            return DateGroup::LastWeek;
        }
        if day >= week_start - 14 {
            return DateGroup::TwoWeeksAgo;
        }
        if day >= week_start - 21 {
            return DateGroup::ThreeWeeksAgo;
        }
        let (ty, tm, _) = civil_from_days(today);
        let (y, m, _) = civil_from_days(day);
        let months_back = (ty * 12 + i64::from(tm)) - (y * 12 + i64::from(m));
        if months_back <= 1 { DateGroup::LastMonth } else { DateGroup::Older }
    }

    pub fn label(self) -> &'static str {
        match self {
            DateGroup::Future => "Upcoming",
            DateGroup::Today => "Today",
            DateGroup::Yesterday => "Yesterday",
            DateGroup::ThisWeek(wd) => WEEKDAYS_LONG.get(wd as usize).copied().unwrap_or("This week"),
            DateGroup::LastWeek => "Last week",
            DateGroup::TwoWeeksAgo => "Two weeks ago",
            DateGroup::ThreeWeeksAgo => "Three weeks ago",
            DateGroup::LastMonth => "Last month",
            DateGroup::Older => "Older",
        }
    }
}

/// The compact time in the message list: `14:05` today, `Mon 14:05` this week, `Oct 3` this
/// year, `2025-10-03` before that.
pub fn list_time(t: i64, clock: &Clock) -> String {
    let c = civil(t, clock);
    let now = civil(clock.now, clock);
    let days = clock.local_day(clock.now) - clock.local_day(t);
    if days == 0 {
        format!("{:02}:{:02}", c.hour, c.minute)
    } else if (1..7).contains(&days) {
        format!("{} {:02}:{:02}", weekday_name(&c), c.hour, c.minute)
    } else if c.year == now.year {
        format!("{} {}", month_name(&c), c.day)
    } else {
        format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
    }
}

/// A birthday as a card shows it: `Feb 20` when no year is known (vCard's `--02-20`, or the year
/// Exchange writes when a birthday has none, 1604), the date as it is otherwise.
pub fn birthday(text: &str) -> String {
    let text = text.trim();
    let rest = match text.strip_prefix("--").or_else(|| text.strip_prefix("1604-")) {
        Some(rest) => rest,
        None => return text.to_string(),
    };
    let mut it = rest.split('-');
    let (month, day) = (it.next().and_then(|m| m.parse::<u32>().ok()), it.next().and_then(|d| d.parse::<u32>().ok()));
    match (month, day) {
        (Some(m), Some(d)) if (1..=12).contains(&m) && (1..=31).contains(&d) => format!("{} {d}", MONTHS[(m - 1) as usize]),
        _ => text.to_string(),
    }
}

/// The full date in the reading pane: `Wed 2026-10-14 14:05`.
pub fn full_time(t: i64, clock: &Clock) -> String {
    let c = civil(t, clock);
    format!("{} {:04}-{:02}-{:02} {:02}:{:02}", weekday_name(&c), c.year, c.month, c.day, c.hour, c.minute)
}

/// When a flagged message is due, as Outlook's Follow Up menu offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowUp {
    Today,
    Tomorrow,
    /// The last working day of this week (Friday), or today from Friday on.
    ThisWeek,
    /// Friday next week.
    NextWeek,
}

impl FollowUp {
    pub const ALL: [FollowUp; 4] = [FollowUp::Today, FollowUp::Tomorrow, FollowUp::ThisWeek, FollowUp::NextWeek];

    pub fn code(self) -> &'static str {
        match self {
            FollowUp::Today => "today",
            FollowUp::Tomorrow => "tomorrow",
            FollowUp::ThisWeek => "thisWeek",
            FollowUp::NextWeek => "nextWeek",
        }
    }

    pub fn from_code(s: &str) -> Option<FollowUp> {
        FollowUp::ALL.into_iter().find(|f| f.code().eq_ignore_ascii_case(s))
    }

    pub fn label(self) -> &'static str {
        match self {
            FollowUp::Today => "Today",
            FollowUp::Tomorrow => "Tomorrow",
            FollowUp::ThisWeek => "This week",
            FollowUp::NextWeek => "Next week",
        }
    }

    /// The local day it's due (days since 1970-01-01).
    pub fn due(self, clock: &Clock) -> i64 {
        let today = clock.local_day(clock.now);
        // 0 = Monday … 6 = Sunday; Friday is 4.
        let weekday = (today + 3).rem_euclid(7);
        match self {
            FollowUp::Today => today,
            FollowUp::Tomorrow => today + 1,
            FollowUp::ThisWeek => today + (4 - weekday).max(0),
            FollowUp::NextWeek => today + (7 - weekday) + 4,
        }
    }
}

/// Today, as a local day (days since 1970-01-01).
pub fn today(clock: &Clock) -> i64 {
    clock.local_day(clock.now)
}

/// The weekday (0 Monday … 6 Sunday) of a local day (days since 1970-01-01).
pub fn weekday_index(day: i64) -> u32 {
    u32::try_from(day.saturating_add(3).rem_euclid(7)).unwrap_or(0)
}

/// The first day of the week `day` is in, weeks starting on the weekday `first` (0 Monday … 6
/// Sunday; another number: Monday).
pub fn week_start(day: i64, first: u32) -> i64 {
    let first = if first < 7 { i64::from(first) } else { 0 };
    day.saturating_sub((i64::from(weekday_index(day)) - first).rem_euclid(7))
}

/// The weekdays (0 Monday … 6 Sunday) in a week's order, from `first` (another number: Monday).
pub fn week_days(first: u32) -> [u32; 7] {
    let first = if first < 7 { first } else { 0 };
    std::array::from_fn(|i| (first + i as u32) % 7)
}

/// The ISO 8601 week number of a row of seven days starting on `first_day`: that of the week most
/// of them are in, which holds the row's middle day (the row's own when it starts on Monday).
pub fn row_week(first_day: i64) -> u32 {
    iso_week(first_day.saturating_add(3))
}

/// A date's ISO 8601 week number: weeks start on Monday and week 1 holds 4 January. Saturating:
/// a day no calendar has gets a number all the same.
pub fn iso_week(day: i64) -> u32 {
    let thursday = day.saturating_sub(i64::from(weekday_index(day))).saturating_add(3);
    let year = civil_from_days(thursday).0;
    let jan4 = days_from_civil(year, 1, 4);
    let first_monday = jan4.saturating_sub(i64::from(weekday_index(jan4)));
    let week = thursday.saturating_sub(first_monday).div_euclid(7).saturating_add(1);
    u32::try_from(week.clamp(1, 53)).unwrap_or(1)
}

/// A local day as `YYYY-MM-DD`.
pub fn day_string(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A moment (Unix seconds) as an ISO 8601 date and time in UTC, without a zone: `2026-11-03T10:00:00`
/// (what Microsoft Graph takes with `"timeZone": "UTC"` beside it).
pub fn utc_date_time(t: i64) -> String {
    let s = t.rem_euclid(86_400);
    format!("{}T{:02}:{:02}:{:02}", day_string(t.div_euclid(86_400)), s / 3600, s / 60 % 60, s % 60)
}

/// A moment (Unix seconds) as an RFC 3339 time in UTC: `2026-11-03T10:00:00Z`.
pub fn utc_stamp(t: i64) -> String {
    format!("{}Z", utc_date_time(t))
}

/// A local day as the reading pane shows it: `Fri 2026-10-16`.
pub fn day_label(day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    // 1970-01-01 was a Thursday; any day, however far off (it may come from disk).
    let weekday = WEEKDAYS.get((day.rem_euclid(7) + 3).rem_euclid(7) as usize).copied().unwrap_or("");
    format!("{weekday} {y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A birthday with no year is shown as Outlook shows it: the day and month alone.
    #[test]
    fn birthdays_without_a_year_lose_their_placeholder() {
        assert_eq!(birthday("1604-02-20"), "Feb 20", "Exchange's \"no year\" date");
        assert_eq!(birthday("--02-20"), "Feb 20", "vCard's yearless date");
        assert_eq!(birthday("1990-07-12"), "1990-07-12", "a real year is kept");
        assert_eq!(birthday("1604-13-01"), "1604-13-01", "not a date: as it came");
        assert_eq!(birthday(""), "");
    }

    #[test]
    fn follow_up_days() {
        // NOW is a Wednesday, 2026-10-14.
        let clock = Clock::new(NOW, 0);
        let day = |f: FollowUp| day_string(f.due(&clock));
        assert_eq!(day(FollowUp::Today), "2026-10-14");
        assert_eq!(day(FollowUp::Tomorrow), "2026-10-15");
        assert_eq!(day(FollowUp::ThisWeek), "2026-10-16");
        assert_eq!(day(FollowUp::NextWeek), "2026-10-23");
        // On a Saturday, "this week" is today.
        let sat = Clock::new(NOW + 3 * 86_400, 0);
        assert_eq!(day_string(FollowUp::ThisWeek.due(&sat)), "2026-10-17");
        assert_eq!(day_string(FollowUp::NextWeek.due(&sat)), "2026-10-23");
        assert_eq!(day_label(FollowUp::ThisWeek.due(&clock)), "Fri 2026-10-16");
        // A day from a damaged file, far off either way: a label all the same.
        assert!(!day_label(i64::MAX).is_empty() && !day_label(i64::MIN).is_empty());
        assert_eq!(FollowUp::from_code("nextweek"), Some(FollowUp::NextWeek));
    }

    // 2026-10-14 12:00:00 UTC, a Wednesday.
    const NOW: i64 = 1_791_979_200;

    #[test]
    fn civil_round_trip() {
        for d in [-800_000i64, -1, 0, 1, 365, 20_000, 2_000_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // A year no calendar has (from a hostile server or file): the nearest end, no overflow.
        assert_eq!(days_from_civil(i64::MAX, 12, 31), i64::MAX);
        assert_eq!(days_from_civil(i64::MIN, 1, 1), i64::MIN);
        assert_eq!(days_from_civil(9_000_000_000_000_000_000, 1, 1), i64::MAX);
        let c = civil(NOW, &Clock::new(NOW, 0));
        assert_eq!((c.year, c.month, c.day, c.hour, c.weekday), (2026, 10, 14, 12, 2));
    }

    #[test]
    fn iso_week_follows_iso_8601() {
        let week = |y, m, d| iso_week(days_from_civil(y, m, d));
        assert_eq!(week(2021, 1, 3), 53);
        assert_eq!(week(2021, 1, 4), 1);
        assert_eq!(week(2020, 12, 28), 53);
        assert_eq!(week(2024, 12, 30), 1);
        assert_eq!(week(2026, 12, 31), 53);
        assert_eq!(week(2015, 12, 31), 53);
        assert_eq!(week(2016, 1, 1), 53);
        assert_eq!(week(2021, 12, 31), 52);
        assert_eq!(week(2022, 1, 3), 1);
        for day in [i64::MAX, i64::MIN, i64::MAX - 3, i64::MIN + 3] {
            assert!((1..=53).contains(&iso_week(day)));
        }
    }

    /// Weeks from another day than Monday (Sunday, as the USA's calendars start).
    #[test]
    fn weeks_start_on_the_first_day_chosen() {
        // Wednesday 4 November 2026; the Sunday before it, the 1st, and the Monday, the 2nd.
        let wednesday = days_from_civil(2026, 11, 4);
        let (sunday, monday) = (wednesday - 3, wednesday - 2);
        assert_eq!(week_start(wednesday, 0), monday);
        assert_eq!(week_start(wednesday, 6), sunday);
        assert_eq!(week_start(sunday, 0), sunday - 6, "Monday first: Sunday ends a week");
        assert_eq!(week_start(sunday, 6), sunday, "Sunday first: it starts one");
        assert_eq!(week_start(wednesday, 5), sunday - 1, "Saturday first");
        assert_eq!(week_start(wednesday, 99), monday, "a weekday no week has: Monday");
        assert_eq!(week_days(6), [6, 0, 1, 2, 3, 4, 5]);
        assert_eq!(week_days(0), [0, 1, 2, 3, 4, 5, 6]);
        assert_eq!(week_days(99), [0, 1, 2, 3, 4, 5, 6]);
        let clock = Clock::new(wednesday * 86_400 + 43_200, 0).weeks_from(6);
        assert_eq!(clock.week_of(wednesday), sunday);
        assert_eq!(clock.weeks_from(9).week_of(wednesday), monday);
        // A row's week number is the ISO week most of its days are in: Sunday 3 January 2021 to
        // Saturday the 9th is week 1 (Monday the 4th to Sunday the 10th), not 53.
        assert_eq!(row_week(days_from_civil(2021, 1, 3)), 1);
        assert_eq!(row_week(days_from_civil(2021, 1, 4)), 1, "a Monday's row is its own week");
        assert_eq!(row_week(days_from_civil(2020, 12, 27)), 53);
        // A day no calendar has: a week all the same, never a panic.
        for day in [i64::MAX, i64::MIN] {
            for first in [0, 6, 99] {
                let _ = (week_start(day, first), row_week(day));
            }
            let _ = clock.week_of(day);
        }
    }

    #[test]
    fn groups() {
        let clock = Clock::new(NOW, 0);
        let day = 86_400;
        assert_eq!(DateGroup::of(NOW - 60, &clock), DateGroup::Today);
        assert_eq!(DateGroup::of(NOW + day, &clock), DateGroup::Future);
        assert_eq!(DateGroup::of(NOW - day, &clock), DateGroup::Yesterday);
        assert_eq!(DateGroup::of(NOW - 2 * day, &clock), DateGroup::ThisWeek(0));
        assert_eq!(DateGroup::of(NOW - 4 * day, &clock), DateGroup::LastWeek);
        assert_eq!(DateGroup::of(NOW - 12 * day, &clock), DateGroup::TwoWeeksAgo);
        assert_eq!(DateGroup::of(NOW - 30 * day, &clock), DateGroup::LastMonth);
        assert_eq!(DateGroup::of(NOW - 400 * day, &clock), DateGroup::Older);
    }

    #[test]
    fn offsets_move_the_day_boundary() {
        // 23:30 UTC on the 13th is already the 14th in UTC+2.
        let t = NOW - 12 * 3600 - 1800;
        assert_eq!(DateGroup::of(t, &Clock::new(NOW, 0)), DateGroup::Yesterday);
        assert_eq!(DateGroup::of(t, &Clock::new(NOW, 7200)), DateGroup::Today);
    }

    /// In a zone, each time is shown with the offset of its own date: a meeting at 09:00 in New
    /// York reads 09:00 in January and in July, whichever season it is now.
    #[test]
    fn times_in_the_viewers_zone() {
        let ny = Zone::named("America/New_York");
        let clock = Clock::new(NOW, -4 * 3600).in_zone(ny);
        let jan = days_from_civil(2026, 1, 5) * 86_400 + 14 * 3600;
        let jul = days_from_civil(2026, 7, 6) * 86_400 + 13 * 3600;
        assert_eq!((civil(jan, &clock).hour, civil(jul, &clock).hour), (9, 9));
        assert_eq!(full_time(jan, &clock), "Mon 2026-01-05 09:00");
        assert_eq!(clock.midnight(days_from_civil(2026, 1, 5)), days_from_civil(2026, 1, 5) * 86_400 + 5 * 3600);
        assert_eq!(clock.midnight(days_from_civil(2026, 7, 6)), days_from_civil(2026, 7, 6) * 86_400 + 4 * 3600);
        // Without a zone, today's offset all year (as before).
        let fixed = Clock::new(NOW, -4 * 3600);
        assert_eq!((civil(jan, &fixed).hour, civil(jul, &fixed).hour), (10, 9));
        assert_eq!(fixed.local_zone(), Zone::Fixed(-4 * 3600));
    }

    #[test]
    fn formats() {
        let clock = Clock::new(NOW, 0);
        assert_eq!(list_time(NOW - 3600, &clock), "11:00");
        assert_eq!(list_time(NOW - 2 * 86_400, &clock), "Mon 12:00");
        assert_eq!(list_time(NOW - 30 * 86_400, &clock), "Sep 14");
        assert_eq!(list_time(NOW - 400 * 86_400, &clock), "2025-09-09");
        assert_eq!(full_time(NOW, &clock), "Wed 2026-10-14 12:00");
        // Hostile values never panic.
        let _ = full_time(i64::MAX, &clock);
        let _ = list_time(i64::MIN, &clock);
        let _ = DateGroup::of(i64::MIN, &Clock::new(i64::MAX, i32::MAX));
    }
}
