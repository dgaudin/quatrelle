// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks that repeat, as Outlook's do ([MS-OXOTASK] 3.1.4.6): one task holds the series, on the
//! occurrence still to do. Marked complete, a copy of it is left, done, and the task itself goes
//! on to the next one: its first day (its start, else its due day) becomes the rule's next day,
//! and the other days and the reminder follow by as much. A rule either has days of its own
//! ([`Task::rrule`], RFC 5545's), or counts from the day the last one was done
//! ([`Task::after_done`], Outlook's "regenerate").
//!
//! Rules come from servers and files: one Quatrelle can't follow (every hour or second, too long,
//! holding a control character) is kept with the task and never followed; the search for the next
//! day is bounded by `ical`'s own caps and by a century.

use super::{Task, TaskStatus};
use crate::dates::{Clock, civil_from_days, days_from_civil};
use crate::ical::{self, CalEvent};

/// The longest repeat rule followed.
pub const RULE_MAX: usize = 500;

/// The most periods between two occurrences (every 999 days, weeks, months or years).
const INTERVAL_MAX: i64 = 999;

/// How far ahead the next day is looked for, in days: a little first, as nearly every rule's next
/// day is near.
const WINDOWS: [i64; 4] = [62, 800, 4_500, 36_600];

/// The value of `rule`'s part `name`.
fn part<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    rule.split(';').filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim())
}

/// `rule` without the parts named.
fn without(rule: &str, names: &[&str]) -> String {
    let kept = |p: &&str| !p.trim().is_empty() && p.split_once('=').is_none_or(|(k, _)| !names.iter().any(|n| k.trim().eq_ignore_ascii_case(n)));
    rule.split(';').filter(kept).collect::<Vec<_>>().join(";")
}

/// Whether a repeat rule is one Quatrelle follows: by days, weeks, months or years.
pub fn followed(rule: &str) -> bool {
    rule.len() <= RULE_MAX
        && !rule.contains(char::is_control)
        && part(rule, "FREQ").is_some_and(|f| ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"].iter().any(|k| f.eq_ignore_ascii_case(k)))
}

/// How many times a rule still goes on (`COUNT`), when it says.
fn count(rule: &str) -> Option<u64> {
    part(rule, "COUNT").and_then(|n| n.parse().ok())
}

/// The rule for the occurrences after this one: `COUNT` one less. `None`: this was the last.
fn after_one(rule: &str) -> Option<String> {
    match count(rule) {
        None => Some(rule.to_string()),
        Some(n) if n > 1 => Some(format!("{};COUNT={}", without(rule, &["COUNT"]), n - 1)),
        Some(_) => None,
    }
}

/// The first day after `day` a rule counted from `day` falls on.
fn next_on(rule: &str, day: i64) -> Option<i64> {
    let start = day.checked_mul(86_400)?;
    // The days alone: a task's occurrence is a day, whatever times the rule adds in it.
    let rrule = Some(without(rule, &["COUNT", "BYHOUR", "BYMINUTE", "BYSECOND"]));
    let e = CalEvent { start, end: start, all_day: true, rrule, ..Default::default() };
    WINDOWS.into_iter().find_map(|w| {
        let before = start.checked_add(w * 86_400)?;
        ical::starts(&e, before).into_iter().find(|t| *t > start).map(|t| t.div_euclid(86_400))
    })
}

/// The day so many of the rule's periods after `day` (a month's day kept, or its last).
fn periods_after(rule: &str, day: i64) -> Option<i64> {
    let n = part(rule, "INTERVAL").and_then(|n| n.parse::<i64>().ok()).unwrap_or(1).clamp(1, INTERVAL_MAX);
    let months = |n: i64| {
        let (y, m, d) = civil_from_days(day);
        let total = i64::from(m) - 1 + n;
        let (y, m) = (y.checked_add(total.div_euclid(12))?, u32::try_from(total.rem_euclid(12) + 1).ok()?);
        (28..=d.max(28)).rev().map(|last| days_from_civil(y, m, d.min(last))).find(|x| civil_from_days(*x).1 == m)
    };
    match part(rule, "FREQ")?.to_ascii_uppercase().as_str() {
        "DAILY" => day.checked_add(n),
        "WEEKLY" => day.checked_add(n * 7),
        "MONTHLY" => months(n),
        "YEARLY" => months(n * 12),
        _ => None,
    }
}

impl Task {
    /// Whether it repeats, by a rule Quatrelle follows.
    pub fn repeats(&self) -> bool {
        self.rrule.as_deref().is_some_and(followed)
    }

    /// The day its rule counts from: its start, else the day it's due.
    pub fn first_day(&self) -> Option<i64> {
        self.start.or(self.due)
    }

    /// The task on its next occurrence, this one done with on `done_on` (or skipped): not begun,
    /// its days and its reminder moved on. `None` when it doesn't repeat, or this was the last.
    pub fn next_occurrence(&self, done_on: i64, clock: &Clock) -> Option<Task> {
        let rule = self.rrule.as_deref().filter(|r| followed(r))?;
        let from = self.first_day().unwrap_or(done_on);
        let next = if self.after_done { periods_after(rule, done_on)? } else { next_on(rule, from)? };
        // A rule counted from the day it was done ends on its last day as any other.
        if self.after_done && until(rule).is_some_and(|last| next > last) {
            return None;
        }
        let moved = next.checked_sub(from)?;
        let mut t = self.clone();
        t.rrule = Some(after_one(rule)?);
        t.start = self.start.and_then(|d| d.checked_add(moved));
        t.due = self.due.and_then(|d| d.checked_add(moved));
        if t.start.is_none() && t.due.is_none() {
            t.due = Some(next);
        }
        // At the same time of the day it moved to, summer or winter.
        t.reminder = self.reminder.map(|at| clock.utc(clock.local(at).saturating_add(moved.saturating_mul(86_400))));
        t.status = TaskStatus::NotStarted;
        t.percent = 0;
        t.completed = None;
        Some(t)
    }

    /// The copy left of this occurrence, done on `today`: it doesn't repeat. Named after the
    /// series and the day it was for, so that two devices marking the same one complete leave the
    /// same copy, not two.
    pub fn done_copy(&self, today: i64) -> Task {
        let mut t = Task { uid: occurrence_uid(&self.uid, self.first_day().unwrap_or(today)), rrule: None, after_done: false, ..self.clone() };
        t.status = TaskStatus::NotStarted;
        t.set_complete(true, today);
        t
    }
}

/// The last day a rule may fall on (`UNTIL`).
fn until(rule: &str) -> Option<i64> {
    let v = part(rule, "UNTIL")?;
    let n = |a: usize, b: usize| v.get(a..b).filter(|s| s.bytes().all(|c| c.is_ascii_digit())).and_then(|s| s.parse::<u32>().ok());
    let (y, m, d) = (n(0, 4)?, n(4, 6)?, n(6, 8)?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(i64::from(y), m, d))
}

/// The uid of the copy left of a series' occurrence for `day`.
pub fn occurrence_uid(series: &str, day: i64) -> String {
    let (y, m, d) = civil_from_days(day);
    // A long uid by its digest (FNV-1a), so the copy's name stays one a server takes.
    let base = if series.len() <= 160 && !series.contains(char::is_control) {
        series.to_string()
    } else {
        format!("{:016x}", series.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)))
    };
    format!("{base}-done-{y:04}{m:02}{d:02}")
}

/// Whether a uid is one [`occurrence_uid`] gives: that of a copy left done.
pub fn is_occurrence_uid(uid: &str) -> bool {
    uid.rsplit_once("-done-").is_some_and(|(_, day)| day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock() -> Clock {
        Clock::new(0, 0).in_zone(crate::zone::Zone::named("Europe/Paris"))
    }

    fn series(rule: &str, start: Option<i64>, due: Option<i64>) -> Task {
        Task { uid: "s".into(), subject: "Report".into(), rrule: Some(rule.into()), start, due, ..Default::default() }
    }

    #[test]
    fn the_next_one_is_the_rules_next_day() {
        let d = days_from_civil;
        // Friday 25 December 2026.
        let today = d(2026, 12, 25);
        let next = |rule: &str, due: i64| series(rule, None, Some(due)).next_occurrence(today, &clock()).and_then(|t| t.due);
        assert_eq!(next("FREQ=DAILY", today), Some(today + 1));
        assert_eq!(next("FREQ=DAILY;INTERVAL=3", today - 1), Some(today + 2), "from its own day, not from today");
        assert_eq!(next("FREQ=WEEKLY;BYDAY=MO,WE", d(2026, 12, 21)), Some(d(2026, 12, 23)));
        assert_eq!(next("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO", d(2026, 12, 21)), Some(d(2027, 1, 4)));
        assert_eq!(next("FREQ=MONTHLY;BYDAY=-1FR", today), Some(d(2027, 1, 29)));
        assert_eq!(next("FREQ=MONTHLY;BYMONTHDAY=28,29,30,31;BYSETPOS=-1", d(2027, 1, 31)), Some(d(2027, 2, 28)));
        assert_eq!(next("FREQ=YEARLY", d(2028, 2, 29)), Some(d(2032, 2, 29)));
        // Its end: the last day, or so many times.
        assert_eq!(next("FREQ=DAILY;UNTIL=20261225", today), None);
        assert_eq!(next("FREQ=DAILY;COUNT=1", today), None);
        let t = series("FREQ=DAILY;COUNT=3", None, Some(today)).next_occurrence(today, &clock()).unwrap();
        assert_eq!(t.rrule.as_deref(), Some("FREQ=DAILY;COUNT=2"), "one time less");
    }

    #[test]
    fn its_other_days_and_its_reminder_follow() {
        let (start, due) = (days_from_civil(2027, 3, 22), days_from_civil(2027, 3, 24));
        let c = clock();
        // 8:00 in Paris, the week before summer time.
        let at = c.utc(due * 86_400 + 8 * 3600);
        let mut t = Task { reminder: Some(at), ..series("FREQ=WEEKLY", Some(start), Some(due)) };
        t.percent = 40;
        t.status = TaskStatus::InProgress;
        let n = t.next_occurrence(due, &c).unwrap();
        assert_eq!((n.start, n.due), (Some(start + 7), Some(due + 7)));
        assert_eq!(n.reminder.map(|r| c.local(r)), Some((due + 7) * 86_400 + 8 * 3600), "8:00 still, in summer time");
        assert_eq!((n.status, n.percent, n.completed), (TaskStatus::NotStarted, 0, None));
        // The copy left of this one: done, on its own days, not repeating, always the same name.
        let left = t.done_copy(due + 1);
        assert!(left.is_complete() && !left.repeats() && left.completed == Some(due + 1) && left.due == Some(due));
        assert_eq!((left.uid.as_str(), left.reminder), ("s-done-20270322", None));
        assert_eq!(left.uid, t.done_copy(due + 9).uid);
        assert_ne!(left.uid, n.done_copy(due + 9).uid);
        assert!(super::is_occurrence_uid(&left.uid) && !super::is_occurrence_uid(&t.uid));
    }

    #[test]
    fn after_it_was_done_counts_from_that_day() {
        let d = days_from_civil;
        let (due, done) = (d(2026, 12, 1), d(2026, 12, 31));
        let again = |rule: &str| Task { after_done: true, ..series(rule, None, Some(due)) }.next_occurrence(done, &clock()).and_then(|t| t.due);
        assert_eq!(again("FREQ=DAILY;INTERVAL=10"), Some(done + 10));
        assert_eq!(again("FREQ=WEEKLY"), Some(done + 7));
        assert_eq!(again("FREQ=MONTHLY;INTERVAL=2"), Some(d(2027, 2, 28)), "a shorter month: its last day");
        assert_eq!(again("FREQ=YEARLY"), Some(d(2027, 12, 31)));
        assert_eq!(again("FREQ=DAILY;UNTIL=20270105;INTERVAL=10"), None, "past its end");
        // No day of its own: from the day it's done, either way.
        let none = series("FREQ=DAILY;INTERVAL=2", None, None).next_occurrence(done, &clock()).unwrap();
        assert_eq!((none.start, none.due), (None, Some(done + 2)));
    }

    /// Rules from a stranger's server: never followed, or at once found to have no next day.
    #[test]
    fn hostile_rules_go_nowhere() {
        let long = format!("FREQ=DAILY;BYDAY={}", "MO,".repeat(400));
        for rule in ["FREQ=SECONDLY", "FREQ=HOURLY;INTERVAL=1", "", "FREQ=", "garbage", "FREQ=DAILY\nX:1", &long] {
            let t = series(rule, None, Some(20_000));
            assert!(!t.repeats() && t.next_occurrence(20_000, &clock()).is_none(), "{rule:?}");
        }
        let began = std::time::Instant::now();
        for rule in [
            "FREQ=DAILY;BYSETPOS=2",
            "FREQ=MONTHLY;BYMONTHDAY=31;BYMONTH=2",
            "FREQ=YEARLY;INTERVAL=10000",
            "FREQ=DAILY;INTERVAL=-4;COUNT=0",
            "FREQ=DAILY;BYSECOND=0,1,2,3;BYMINUTE=1,2,3;BYHOUR=1,2,3;BYSETPOS=300",
        ] {
            assert!(series(rule, None, Some(20_000)).next_occurrence(20_000, &clock()).is_none(), "{rule}");
        }
        for day in [i64::MAX, i64::MIN, i64::MAX / 86_400, 3_000_000_000] {
            let _ = series("FREQ=MONTHLY", Some(day), Some(day)).next_occurrence(0, &clock());
        }
        assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    }

    #[test]
    fn a_long_uid_names_its_copies_shortly() {
        let long = "x".repeat(5_000);
        let (a, b) = (occurrence_uid(&long, 1), occurrence_uid(&format!("{long}y"), 1));
        assert!(a.len() < 40 && a != b && a == occurrence_uid(&long, 1));
    }
}
