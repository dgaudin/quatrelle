// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! How the calendar's Day and Week views are drawn (Calendar › View): the time scale, the whole
//! day or only the working hours, the tasks due listed under each day; and the working hours
//! themselves (File › Options › Calendar), with the time zone they're in. The arrangement shown
//! (Day… Schedule view) and the calendar group the Schedule view opened are kept too (the days
//! worked, each day's own hours and what was agreed with each mailbox are in `work_time.rs`). The
//! settings file may say anything: what isn't one of the choices reads as the choice at first.

use quatrelle_model::pim::work_hours::{MONDAY_TO_FRIDAY, WorkZone};

use super::*;

/// The time scales offered (View › Time scale), in minutes a line, as Outlook offers them.
pub const TIME_SCALES: [u8; 6] = [60, 30, 15, 10, 6, 5];
/// The time scale at first: a half hour a line.
pub const TIME_SCALE: u8 = 30;
/// The working hours at first, in minutes from local midnight: 08:00 to 17:00.
pub const WORK_HOURS: (u16, u16) = (8 * 60, 17 * 60);
/// The working hours start and end on these steps, in minutes.
pub const WORK_STEP: u16 = 30;
/// Minutes in a day: the latest the working day ends.
const DAY_MINUTES: u16 = 24 * 60;

/// The calendar's drawing settings ([`Prefs::calendar_look`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CalendarLook {
    /// Minutes a line of the Day and Week views stands for: one of [`TIME_SCALES`].
    pub time_scale: u8,
    /// Only the working hours are drawn in the Day and Week views, not the whole day.
    pub working_hours_only: bool,
    /// When the working day starts and ends, in minutes from local midnight.
    pub work_start: u16,
    pub work_end: u16,
    /// The days worked, a bit each (0 Monday … 6 Sunday); none, or one that isn't a day: Monday
    /// to Friday ([`CalendarLook::work_days`]).
    pub work_days: u8,
    /// Hours of each weekday's own (0 Monday … 6 Sunday), when they differ from day to day; none:
    /// the working hours, every day worked ([`CalendarLook::own_hours`]).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub day_hours: BTreeMap<u8, DayHours>,
    /// The tasks and the flagged mail due on a day listed under it (Outlook's Daily Task List).
    pub daily_tasks: bool,
    /// The ISO 8601 number of each week beside it in the month grids (File › Options › Calendar).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub week_numbers: bool,
    /// The weekday the calendar's weeks start on (0 Monday … 6 Sunday); none: the one the
    /// interface's language has ([`Session::first_day`]). What isn't a weekday in the settings
    /// file reads as none.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "checked_weekday")]
    pub first_day: Option<u8>,
    /// The arrangement shown ([`crate::CalMode::code`]); empty, or not one: a week.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// The calendar group whose members are the Schedule view's rows: its account and its
    /// name (empty: the calendars shown are).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub schedule_account: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub schedule_group: String,
    /// The work time was set here (File › Options › Calendar, or `calendar.workHours`): it wins
    /// over a mailbox's met for the first time. Always saved: a file without it was saved before
    /// it was kept ([`Prefs::from_saved`]).
    pub work_set: bool,
    /// The time zone the work hours are in, as Outlook keeps one with them: `None` for this
    /// computer's; a mailbox's when its hours, taken from it, would run past midnight here
    /// (`work_time/zone.rs`). One a file says that can't place hours is none.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "super::work_time::checked_zone")]
    pub work_zone: Option<WorkZone>,
    /// The work time each account's mailbox and this computer last agreed on, each side as it
    /// was, by account id (`work_time/mailbox.rs`): what tells which of them changed since.
    #[serde(skip_serializing_if = "BTreeMap::is_empty", deserialize_with = "super::work_time::readable_agreements")]
    pub mailbox_work: BTreeMap<String, AgreedWork>,
}

impl Default for CalendarLook {
    fn default() -> Self {
        CalendarLook {
            time_scale: TIME_SCALE,
            working_hours_only: false,
            work_start: WORK_HOURS.0,
            work_end: WORK_HOURS.1,
            work_days: MONDAY_TO_FRIDAY,
            day_hours: BTreeMap::new(),
            daily_tasks: false,
            week_numbers: false,
            first_day: None,
            mode: String::new(),
            schedule_account: String::new(),
            schedule_group: String::new(),
            work_set: false,
            work_zone: None,
            mailbox_work: BTreeMap::new(),
        }
    }
}

impl CalendarLook {
    /// The time scale, in minutes: the one chosen, or the one at first when the settings file
    /// says something that isn't offered.
    pub fn scale(&self) -> u8 {
        if TIME_SCALES.contains(&self.time_scale) { self.time_scale } else { TIME_SCALE }
    }

    /// The arrangement kept: the one shown last, or a week.
    pub fn mode(&self) -> crate::CalMode {
        crate::CalMode::from_code(&self.mode).unwrap_or_default()
    }

    /// The working hours, in minutes from local midnight: the ones set, or the ones at first
    /// when what's kept isn't a working day. Hours set here are on the half hour
    /// ([`work_hours_valid`]); a mailbox's, taken as they are, may not be.
    pub fn work_hours(&self) -> (u16, u16) {
        let (start, end) = (self.work_start, self.work_end);
        if start < end && end <= DAY_MINUTES { (start, end) } else { WORK_HOURS }
    }
}

/// A weekday, 0 (Monday) to 6 (Sunday): anything else a hand-edited file says is no choice.
fn checked_weekday<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u8>, D::Error> {
    Ok(serde_json::Value::deserialize(d).ok().and_then(|v| v.as_u64()).and_then(|n| u8::try_from(n).ok()).filter(|n| *n < 7))
}

/// Whether `start` to `end` (minutes from midnight) is a working day: it starts before it ends,
/// both on [`WORK_STEP`]s, within the day.
pub fn work_hours_valid(start: u16, end: u16) -> bool {
    start < end && end <= DAY_MINUTES && start.is_multiple_of(WORK_STEP) && end.is_multiple_of(WORK_STEP)
}

/// A time of day typed `HH:MM` (`24:00`, the day's end, too), in minutes from midnight.
pub fn parse_time_of_day(text: &str) -> Option<u16> {
    let (h, m) = text.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?);
    let minutes = h.checked_mul(60)?.checked_add(m)?;
    (m < 60 && minutes <= DAY_MINUTES).then_some(minutes)
}

/// Minutes from midnight as `HH:MM`.
pub fn time_of_day_text(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the settings file says that isn't a choice reads as the choice at first.
    #[test]
    fn odd_values_read_as_the_first_choices() {
        let odd = CalendarLook { time_scale: 7, work_start: 17 * 60, work_end: 8 * 60, ..Default::default() };
        assert_eq!(odd.scale(), TIME_SCALE);
        assert_eq!(odd.work_hours(), WORK_HOURS);
        for (start, end) in [(0, 0), (61, 600), (0, 1470), (u16::MAX, u16::MAX)] {
            assert!(!work_hours_valid(start, end), "{start}–{end}");
        }
        assert!(work_hours_valid(0, 1440) && work_hours_valid(450, 1050));
        let read: CalendarLook = serde_json::from_value(serde_json::json!({"timeScale": 15, "workStart": 450})).unwrap_or_default();
        assert_eq!((read.scale(), read.work_hours()), (15, (450, WORK_HOURS.1)));
        // The arrangement: one of them, or a week.
        assert_eq!(read.mode(), crate::CalMode::Week);
        let read: CalendarLook = serde_json::from_value(serde_json::json!({"mode": "schedule"})).unwrap_or_default();
        assert_eq!(read.mode(), crate::CalMode::Schedule);
        let read: CalendarLook = serde_json::from_value(serde_json::json!({"mode": "sideways"})).unwrap_or_default();
        assert_eq!(read.mode(), crate::CalMode::Week);
        // The first day of the week: a weekday, or none (the language's).
        for odd in [
            serde_json::json!(9),
            serde_json::json!(7),
            serde_json::json!(-1),
            serde_json::json!("x"),
            serde_json::json!(1.5),
            serde_json::json!(null),
        ] {
            let read: CalendarLook = serde_json::from_value(serde_json::json!({"firstDay": odd})).unwrap_or_default();
            assert_eq!(read.first_day, None, "{odd}");
        }
        let read: CalendarLook = serde_json::from_value(serde_json::json!({"firstDay": 6})).unwrap_or_default();
        assert_eq!(read.first_day, Some(6));
    }

    #[test]
    fn times_of_day_are_read_whole() {
        assert_eq!(parse_time_of_day("08:30"), Some(510));
        assert_eq!(parse_time_of_day(" 7:00 "), Some(420));
        assert_eq!(parse_time_of_day("24:00"), Some(1440));
        for bad in ["", "8", "8:5", "24:30", "25:00", "08:60", "-1:00", "+1:00", "١:٠٠", "99999:00", "08:30:00"] {
            assert_eq!(parse_time_of_day(bad), None, "{bad}");
        }
        assert_eq!(time_of_day_text(510), "08:30");
    }
}
