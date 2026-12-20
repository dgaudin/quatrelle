// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The days worked and each day's own hours, as the settings file keeps them (Calendar options);
//! the time zone they're in, and what each mailbox and this computer last agreed on. The file may
//! say anything: what isn't a day worked, or hours that aren't, reads as the values at first; a
//! zone that can't place hours, as none (this computer's); an agreement that can't be read, as
//! none (the mailbox met anew).

use quatrelle_model::pim::work_hours::{MONDAY_TO_FRIDAY, WorkHours, WorkPeriod, WorkZone};

use super::*;

/// One day's work hours, minutes past midnight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayHours {
    pub start: u16,
    pub end: u16,
}

/// A work time a mailbox (or a calendar server) and this computer agreed on: each side as it was
/// then, so a change on either is told as its own, whatever their time zones (a change of clocks
/// in one zone alone moves one against the other, and is a change of neither).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AgreedWork {
    /// Quatrelle's days and hours, as a mailbox is given them ([`crate::Session::work_summary`]),
    /// in `zone` (`None`: this computer's).
    pub local: WorkPeriod,
    /// Quatrelle's as the server keeps them: each day's own hours (a CalDAV server's), or one set
    /// for all (`local`, Exchange's). Empty in an agreement from before days had their own: it
    /// reads as `local`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub each_day: Vec<WorkPeriod>,
    pub zone: Option<WorkZone>,
    /// The mailbox's, as it gave it.
    pub mailbox: WorkHours,
}

/// The zone the work hours are kept in: one that can't place hours (a file edited by hand) is
/// none, this computer's.
pub(super) fn checked_zone<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<WorkZone>, D::Error> {
    Ok(serde_json::Value::deserialize(d).ok().and_then(|v| serde_json::from_value::<WorkZone>(v).ok()).and_then(WorkZone::kept))
}

/// What was agreed with each mailbox: an entry that can't be read, or that doesn't say this
/// computer's side (one saved as the hours alone), is none (that mailbox is met anew), the others
/// kept.
pub(super) fn readable_agreements<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<String, AgreedWork>, D::Error> {
    let v = serde_json::Value::deserialize(d).ok();
    let entries = v.as_ref().and_then(serde_json::Value::as_object).into_iter().flatten();
    Ok(entries
        .filter(|(_, a)| a.get("local").is_some())
        .filter_map(|(id, a)| Some((id.clone(), serde_json::from_value::<AgreedWork>(a.clone()).ok()?)))
        .collect())
}

impl DayHours {
    /// Whether these are hours worked: they start before they end, within the day.
    pub fn valid(&self) -> bool {
        self.start < self.end && self.end <= 24 * 60
    }
}

impl CalendarLook {
    /// The days worked, a bit each (0 Monday … 6 Sunday): the ones set, or Monday to Friday when
    /// the settings file names none or names what isn't a day.
    pub fn work_days(&self) -> u8 {
        if self.work_days == 0 || self.work_days > 0x7f { MONDAY_TO_FRIDAY } else { self.work_days }
    }

    /// The hours weekday `day` has of its own (0 Monday … 6 Sunday), when it has: an entry that
    /// isn't hours worked reads as none.
    pub fn own_hours(&self, day: u32) -> Option<(u16, u16)> {
        let h = self.day_hours.get(&u8::try_from(day).ok().filter(|d| *d < 7)?)?;
        h.valid().then_some((h.start, h.end))
    }

    /// Whether the days worked have hours of their own (a weekday's: settings edited by hand may
    /// name others, which nothing reads).
    pub fn hours_each_day(&self) -> bool {
        (0..7).any(|d| self.own_hours(d).is_some())
    }

    /// The days worked and the working hours, as one period.
    pub fn work_period(&self) -> WorkPeriod {
        let (start, end) = self.work_hours();
        WorkPeriod { days: self.work_days(), start, end }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Settings edited by hand: what isn't a day or hours reads as the ones at first.
    #[test]
    fn odd_work_settings_read_as_the_first_ones() {
        let read = |v: serde_json::Value| -> CalendarLook { serde_json::from_value(v).unwrap_or_default() };
        assert_eq!(read(serde_json::json!({"workDays": 0})).work_days(), MONDAY_TO_FRIDAY);
        assert_eq!(read(serde_json::json!({"workDays": 255})).work_days(), MONDAY_TO_FRIDAY);
        assert_eq!(read(serde_json::json!({"workDays": 0b100_0001})).work_days(), 0b100_0001);
        let odd =
            read(serde_json::json!({"dayHours": {"0": {"start": 900, "end": 60}, "1": {"start": 0, "end": 1441}, "9": {"start": 60, "end": 120}}}));
        assert!(!odd.hours_each_day(), "none of them is hours worked on a weekday");
        assert_eq!((odd.own_hours(0), odd.own_hours(1), odd.own_hours(9)), (None, None, None));
        let good = read(serde_json::json!({"dayHours": {"4": {"start": 480, "end": 780}}}));
        assert_eq!((good.hours_each_day(), good.own_hours(4)), (true, Some((480, 780))));
        assert_eq!(CalendarLook::default().work_period(), WorkPeriod::default());
        assert!(!serde_json::to_string(&CalendarLook::default()).unwrap_or_default().contains("dayHours"), "omitted when empty");
    }

    /// The zone the hours are kept in, edited by hand: one that can't place them reads as none
    /// (this computer's), and the rest of the settings stay; an agreement with a mailbox that
    /// can't be read is none, the others kept.
    #[test]
    fn a_work_zone_edited_by_hand_reads_as_this_computers() {
        let read = |v: serde_json::Value| -> CalendarLook { serde_json::from_value(v).unwrap_or_default() };
        for odd in [
            serde_json::json!({"bias": 99_999}),
            serde_json::json!({"bias": -60, "name": "Mars Standard Time"}),
            serde_json::json!({"bias": "x"}),
            serde_json::json!("Europe/Paris"),
            serde_json::json!([1, 2]),
            serde_json::json!({"bias": -60, "daylight": {"bias": -60, "month": 3, "order": 5, "weekday": 6, "minute": 120}}),
        ] {
            let look = read(serde_json::json!({"workZone": odd, "workStart": 540}));
            assert_eq!((look.work_zone, look.work_start), (None, 540), "{odd}");
        }
        let sydney = serde_json::json!({"bias": -600, "name": "AUS Eastern Standard Time"});
        assert_eq!(read(serde_json::json!({"workZone": sydney})).work_zone.and_then(|z| z.name), Some("AUS Eastern Standard Time".into()));
        let look = read(serde_json::json!({
            "workStart": 540,
            "mailboxWork": {"a": {"local": {"days": 31, "start": 480, "end": 1020}}, "b": {"local": "x"}, "c": 7, "d": {"days": 31, "start": 480, "end": 1020}},
        }));
        assert_eq!((look.work_start, look.mailbox_work.keys().map(String::as_str).collect::<Vec<_>>()), (540, vec!["a"]));
        assert!(!serde_json::to_string(&CalendarLook::default()).unwrap_or_default().contains("workZone"), "none: not written");
    }
}
