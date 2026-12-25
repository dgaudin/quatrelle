// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A server's task item (`VTODO`) read: the series, or the one task, it holds. Its occurrences
//! already dealt with (Thunderbird writes each as an item of its own, `RECURRENCE-ID`; others
//! take them out, `EXDATE`) are passed over, so what shows is the one still to do.

use std::collections::HashSet;

use super::super::*;
use super::{NOTES_KEPT, SUBJECT_KEPT, X_REPEAT, X_STATUS, alarm_moment};
use crate::dates::Clock;
use crate::pim::tasks::{TaskCut, mid_id};
use crate::pim::{Task, TaskStatus};
use crate::zone::Zone;

/// The most occurrences with an item of their own looked at in one file, and passed over.
const OCCURRENCES_MAX: usize = 1_000;
/// The most categories, and characters in one.
const CATEGORIES_KEPT: usize = 20;
const CATEGORY_KEPT: usize = 255;
/// The longest uid a task is linked by.
const UID_MAX: usize = 1_000;

/// A task read from its server's item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadTask {
    pub task: Task,
    pub cut: TaskCut,
}

/// One `VTODO`'s own lines, and its alarms'.
#[derive(Default)]
struct Todo<'a> {
    own: Vec<&'a Line>,
    alarms: Vec<Vec<&'a Line>>,
}

impl<'a> Todo<'a> {
    fn get(&self, name: &str) -> Option<&'a Line> {
        self.own.iter().find(|l| l.name == name).copied()
    }

    fn text(&self, name: &str) -> String {
        self.get(name).map(|l| l.value.trim().to_string()).unwrap_or_default()
    }
}

/// The tasks of a file, one after another.
fn todos(all: &[Line]) -> Vec<Todo<'_>> {
    let mut out: Vec<Todo<'_>> = Vec::new();
    let mut cur: Option<Todo<'_>> = None;
    // The components open inside it.
    let mut depth = 0usize;
    let mut in_alarm = false;
    for l in all {
        let what = l.value.trim();
        match (l.name.as_str(), cur.as_mut()) {
            ("BEGIN", None) if what.eq_ignore_ascii_case("VTODO") => {
                cur = Some(Todo::default());
                (depth, in_alarm) = (0, false);
            }
            (_, None) => {}
            ("BEGIN", Some(t)) => {
                depth = depth.saturating_add(1);
                in_alarm = depth == 1 && what.eq_ignore_ascii_case("VALARM");
                if in_alarm {
                    t.alarms.push(Vec::new());
                }
            }
            ("END", Some(_)) if depth > 0 => {
                depth -= 1;
                in_alarm = false;
            }
            ("END", Some(_)) => {
                if what.eq_ignore_ascii_case("VTODO") && out.len() <= OCCURRENCES_MAX {
                    out.extend(cur.take());
                }
            }
            (_, Some(t)) if depth == 0 => t.own.push(l),
            (_, Some(t)) if in_alarm => {
                if let Some(a) = t.alarms.last_mut() {
                    a.push(l);
                }
            }
            _ => {}
        }
    }
    out
}

/// A date or time read as a day where the user is, and its minute of the day (none for a date).
fn local_moment(zones: &FileZones, l: &Line, local: Zone) -> Option<(i64, Option<u16>)> {
    let (t, all_day, _) = zones.time(l, "")?;
    if all_day {
        return Some((t.div_euclid(86_400), None));
    }
    let at = local.local(t);
    Some((at.div_euclid(86_400), u16::try_from(at.rem_euclid(86_400) / 60).ok()))
}

/// Read the task a server's item holds: `None` when it holds none, or none with a uid. Floating
/// times are where the user is (`local`), as days are.
pub fn read_task(data: &str, local: Zone) -> Option<ReadTask> {
    if data.len() > MAX_INPUT {
        return None;
    }
    let all = lines(data);
    let zones = FileZones::read(&all, local);
    let todos = todos(&all);
    // The series (or the one task there is), then the occurrences with an item of their own.
    let at = todos.iter().position(|t| t.get("RECURRENCE-ID").is_none()).unwrap_or(0);
    let t = todos.get(at)?;
    let uid = stored_uid(&t.text("UID"));
    if uid.is_empty() || uid.len() > UID_MAX {
        return None;
    }
    let day = |name: &str| t.get(name).and_then(|l| local_moment(&zones, l, local));
    let start = day("DTSTART");
    let due = day("DUE").or_else(|| {
        // A start and how long it takes.
        let (l, long) = (t.get("DTSTART")?, duration(&t.get("DURATION")?.value)?);
        let (at, all_day, _) = zones.time(l, "")?;
        let end = at.checked_add(long.max(0))?;
        if all_day {
            return Some((end.div_euclid(86_400), None));
        }
        let end = local.local(end);
        Some((end.div_euclid(86_400), u16::try_from(end.rem_euclid(86_400) / 60).ok()))
    });
    let mut cut = TaskCut::default();
    let mut notes = t.get("DESCRIPTION").map(|l| unescape(&l.value).replace("\r\n", "\n")).unwrap_or_default();
    if notes.chars().nth(NOTES_KEPT).is_some() {
        notes = notes.chars().take(NOTES_KEPT).collect();
        cut.notes = true;
    }
    let mut categories: Vec<String> = Vec::new();
    for c in t.own.iter().filter(|l| l.name == "CATEGORIES").flat_map(|l| split_text_list(&l.value)) {
        let c: String = c.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string();
        if c.is_empty() || categories.contains(&c) {
            continue;
        }
        if categories.len() >= CATEGORIES_KEPT || c.chars().nth(CATEGORY_KEPT).is_some() {
            cut.categories = true;
            continue;
        }
        categories.push(c);
    }
    let said = t.text(X_STATUS).to_ascii_uppercase();
    let percent = t.text("PERCENT-COMPLETE").parse::<u8>().unwrap_or(0).min(100);
    let status = match t.text("STATUS").to_ascii_uppercase().as_str() {
        // One called off is no longer to do.
        "COMPLETED" | "CANCELLED" => TaskStatus::Completed,
        // Done, by a program that says only when.
        "" if t.get("COMPLETED").is_some() || percent == 100 => TaskStatus::Completed,
        "IN-PROCESS" => TaskStatus::InProgress,
        _ if said == "WAITING" => TaskStatus::WaitingOnOthers,
        _ if said == "DEFERRED" => TaskStatus::Deferred,
        _ if (1..100).contains(&percent) => TaskStatus::InProgress,
        _ => TaskStatus::NotStarted,
    };
    let done = status == TaskStatus::Completed;
    let class = PrivateKind::from_class(&t.text("CLASS"));
    let rrule = t.get("RRULE").map(|l| l.value.trim().to_string()).filter(|r| !r.is_empty() && !r.contains(char::is_control));
    let reminder = t.alarms.iter().filter_map(|a| alarm_moment(a.iter().copied(), &zones, t.get("DTSTART"), t.get("DUE"))).min();
    let parent = t
        .own
        .iter()
        .find(|l| l.name == "RELATED-TO" && l.param("RELTYPE").is_none_or(|r| r.eq_ignore_ascii_case("PARENT")))
        .map(|l| stored_uid(&l.value))
        .filter(|p| p.len() <= UID_MAX && *p != uid)
        .unwrap_or_default();
    let modified = ["LAST-MODIFIED", "DTSTAMP"].iter().find_map(|n| t.get(n).and_then(|l| zones.time(l, ""))).map_or(0, |(at, ..)| at);
    let mut task = Task {
        uid,
        subject: unescape(&t.get("SUMMARY").map(|l| l.value.clone()).unwrap_or_default())
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(SUBJECT_KEPT)
            .collect::<String>()
            .trim()
            .to_string(),
        notes,
        start: start.map(|(d, _)| d),
        due: due.map(|(d, _)| d),
        due_time: due.and_then(|(_, m)| m),
        status,
        percent: if done { 100 } else { percent.min(99) },
        completed: day("COMPLETED").map(|(d, _)| d).filter(|_| done),
        importance: match t.text("PRIORITY").parse::<u8>().unwrap_or(0) {
            1..=4 => 1,
            6..=9 => -1,
            _ => 0,
        },
        reminder: reminder.filter(|_| !done),
        categories,
        private: class.is_some(),
        private_kind: class.unwrap_or_default(),
        after_done: rrule.is_some() && t.text(X_REPEAT).eq_ignore_ascii_case("AFTER-DONE"),
        rrule,
        parent,
        modified,
        message: t.get("URL").and_then(|l| mid_id(&l.value)).unwrap_or_default(),
    };
    if task.status == TaskStatus::NotStarted {
        task.percent = 0;
    }
    if task.repeats() && !done {
        pass_over(&mut task, &closed_days(&todos, at, &zones, local), local);
    }
    Some(ReadTask { task, cut })
}

/// The days of a series' occurrences already dealt with: done or called off, or taken out.
fn closed_days(todos: &[Todo<'_>], series: usize, zones: &FileZones, local: Zone) -> HashSet<i64> {
    let mut out = HashSet::new();
    for (i, t) in todos.iter().enumerate() {
        if i == series {
            for l in t.own.iter().filter(|l| l.name == "EXDATE") {
                let room = OCCURRENCES_MAX.saturating_sub(out.len());
                let all_day = !l.value.contains('T');
                out.extend(zones.times(l, "", room).into_iter().map(|at| if all_day { at } else { local.local(at) }.div_euclid(86_400)));
            }
        } else if matches!(t.text("STATUS").to_ascii_uppercase().as_str(), "COMPLETED" | "CANCELLED") || t.get("COMPLETED").is_some() {
            out.extend(t.get("RECURRENCE-ID").and_then(|l| local_moment(zones, l, local)).map(|(d, _)| d));
        }
    }
    out
}

/// The series moved on past the days dealt with; one with nothing left is done.
fn pass_over(task: &mut Task, closed: &HashSet<i64>, local: Zone) {
    let clock = Clock::new(0, 0).in_zone(Some(local));
    for _ in 0..closed.len().min(OCCURRENCES_MAX) {
        let Some(day) = task.first_day().filter(|d| closed.contains(d)) else { return };
        match task.next_occurrence(day, &clock) {
            Some(next) => *task = next,
            None => {
                task.set_complete(true, day);
                return;
            }
        }
    }
}
