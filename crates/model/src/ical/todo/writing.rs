// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A task written: the lines of the fields changed put in its server's item, in place of those
//! that said them, and every other line as it was; or a file of its own.

use super::super::*;
use super::{X_REPEAT, X_STATUS, alarm_moment};
use crate::pim::tasks::{
    CH_ALL, CH_CATEGORIES, CH_DUE, CH_IMPORTANCE, CH_NOTES, CH_PARENT, CH_PRIVATE, CH_REMINDER, CH_REPEAT, CH_START, CH_STATUS, CH_SUBJECT, mid_url,
};
use crate::pim::{Task, TaskStatus};
use crate::zone::Zone;

/// A file of one task with nothing said but its uid, stamped `now`.
fn bare(uid: &str, now: i64, method: Option<&str>) -> String {
    let mut out = String::new();
    let method = method.map(|m| format!("METHOD:{m}"));
    let head = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Quatrelle//Quatrelle//EN"].into_iter().chain(method.as_deref());
    let created = format!("CREATED:{}", stamp(now));
    let uid = format!("UID:{uid}");
    let stamped = format!("DTSTAMP:{}", stamp(now));
    for l in head.chain(["BEGIN:VTODO", &uid, &stamped, &created, "END:VTODO", "END:VCALENDAR"]) {
        fold(l, &mut out);
    }
    out
}

/// A calendar file published with this one task, stamped `now`: its days are written as dates,
/// the time it's due by, when it has one, as the clock says it (no zone).
pub fn write_task(t: &Task, now: i64) -> String {
    let file = bare(&t.uid.replace(['\r', '\n'], ""), now, Some("PUBLISH"));
    patched(&file, t, CH_ALL, now, None).unwrap_or(file)
}

/// A new item for a calendar server: this task alone, `local` the zone its times are in.
pub fn new_task(t: &Task, now: i64, local: Zone) -> String {
    let file = bare(&stored_uid(&t.uid), now, None);
    patched(&file, t, CH_ALL, now, Some(local)).unwrap_or(file)
}

/// The server's item `data` with the fields of `t` that `changed` names (`CH_*`) in place of its
/// own; every other line, known or not, stays as it was. `None`: there's no task in it to write.
pub fn patch_task(data: &str, t: &Task, changed: u32, now: i64, local: Zone) -> Option<String> {
    patched(data, t, changed, now, Some(local))
}

/// The uid of the task an item holds, as the server has it.
pub fn task_uid_in(data: &str) -> Option<String> {
    let all: Vec<Option<Line>> = unfolded(data)?.iter().map(|r| parse_line(r)).collect();
    let (from, to) = series_in(&all)?;
    all.get(from..to)?.iter().flatten().find(|l| l.name == "UID").map(|l| stored_uid(&l.value))
}

/// The lines of a file, unfolded, each as it was (one that isn't a property's too). `None`: a
/// file past what's read, which can't be written back whole.
fn unfolded(data: &str) -> Option<Vec<String>> {
    if data.len() > MAX_INPUT {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for l in data.split('\n') {
        // A CR inside a line is taken out, as the reading does.
        let l = l.replace('\r', "");
        match (l.strip_prefix([' ', '\t']), out.last_mut()) {
            (Some(rest), Some(prev)) => prev.push_str(rest),
            _ => out.push(l),
        }
    }
    // One that begins with a blank (a fold of an empty line) would be written back as a piece of
    // the line before.
    let blank = [' ', '\t'];
    out.iter_mut().filter(|l| l.starts_with(blank)).for_each(|l| *l = l.trim_start_matches(blank).to_string());
    out.retain(|l| !l.is_empty());
    Some(out)
}

/// Where the series (or the one task) is among a file's lines: its `BEGIN` and its `END`; the
/// first task that isn't one occurrence, else the first there is.
fn series_in(all: &[Option<Line>]) -> Option<(usize, usize)> {
    let mut found: Option<(usize, usize)> = None;
    let mut open: Option<usize> = None;
    let mut depth = 0usize;
    let mut occurrence = false;
    for (i, l) in all.iter().enumerate() {
        let Some(l) = l else { continue };
        let todo = l.value.trim().eq_ignore_ascii_case("VTODO");
        match (l.name.as_str(), open) {
            ("BEGIN", None) if todo => (open, depth, occurrence) = (Some(i), 0, false),
            (_, None) => {}
            ("BEGIN", Some(_)) => depth += 1,
            ("END", Some(_)) if depth > 0 => depth -= 1,
            // An end of something else, begun nowhere, isn't its own: as it's read.
            ("END", Some(from)) if todo => {
                if !occurrence {
                    return Some((from, i));
                }
                found = found.or(Some((from, i)));
                open = None;
            }
            ("RECURRENCE-ID", Some(_)) if depth == 0 => occurrence = true,
            _ => {}
        }
    }
    found
}

/// The zone a time was written in, to write the next one the same way.
enum Written {
    Utc,
    /// As the clock says it.
    Floating,
    In(String, EventZone),
}

impl Written {
    fn line(&self, name: &str, at: i64, floating: i64) -> String {
        match self {
            Written::Utc => format!("{name}:{}", stamp(at)),
            Written::Floating => format!("{name}:{}", local_stamp(floating)),
            Written::In(id, z) => format!("{name};TZID={}:{}", tzid_param(id), local_stamp(z.local(at))),
        }
    }
}

/// `DTSTART` and `DUE`, both dates or both times (RFC 5545 §3.8.2.3): times when it's due by one,
/// or, due no day, when it started at one.
fn day_lines(t: &Task, start_was: Option<&Line>, due_was: Option<&Line>, zones: &FileZones, local: Option<Zone>) -> Vec<String> {
    let clock_time = |l: Option<&Line>| {
        let (at, all_day, _) = zones.time(l?, "")?;
        (!all_day).then(|| zones.local.local(at).rem_euclid(86_400))
    };
    let started = clock_time(start_was);
    let timed = if t.due.is_some() { t.due_time.is_some() } else { started.is_some() };
    let date = |name: &str, d: i64| format!("{name};VALUE=DATE:{}", day(d.saturating_mul(86_400)));
    if !timed {
        return [("DTSTART", t.start), ("DUE", t.due)].into_iter().filter_map(|(n, d)| d.map(|d| date(n, d))).collect();
    }
    let was = due_was.or(start_was);
    let how = match (local, was) {
        (None, _) => Written::Floating,
        // As the clock says it: the days its rule names are the user's, not those in UTC.
        (_, None) if t.rrule.is_some() => Written::Floating,
        (_, Some(l)) => match l.param("TZID").map(|z| z.trim_matches('"').trim()).and_then(|id| Some((id.to_string(), zones.resolve(id)?))) {
            Some((id, z)) => Written::In(id, z),
            None if l.value.contains('T') && !l.value.trim().ends_with(['Z', 'z']) && l.param("TZID").is_none() => Written::Floating,
            None => Written::Utc,
        },
        _ => Written::Utc,
    };
    let at = |d: i64, secs: i64| {
        let wall = d.saturating_mul(86_400).saturating_add(secs);
        (zones.local.to_utc(wall), wall)
    };
    let mut out = Vec::new();
    if let Some(d) = t.start {
        let (utc, wall) = at(d, started.unwrap_or(0));
        out.push(how.line("DTSTART", utc, wall));
    }
    if let Some(d) = t.due {
        let (utc, wall) = at(d, i64::from(t.due_time.unwrap_or(0)) * 60);
        out.push(how.line("DUE", utc, wall));
    }
    out
}

fn status_lines(t: &Task, now: i64, local: Zone) -> Vec<String> {
    let status = match t.status {
        TaskStatus::Completed => "COMPLETED",
        TaskStatus::InProgress => "IN-PROCESS",
        _ => "NEEDS-ACTION",
    };
    let mut out = vec![format!("STATUS:{status}"), format!("PERCENT-COMPLETE:{}", t.percent.min(100))];
    if let Some(d) = t.completed.filter(|_| t.is_complete()) {
        // Today: at this moment. Another day: its noon, that day in nearly every zone.
        let at = if local.local(now).div_euclid(86_400) == d { now } else { local.to_utc(d.saturating_mul(86_400).saturating_add(43_200)) };
        out.push(format!("COMPLETED:{}", stamp(at)));
    }
    match t.status {
        TaskStatus::WaitingOnOthers => out.push(format!("{X_STATUS}:WAITING")),
        TaskStatus::Deferred => out.push(format!("{X_STATUS}:DEFERRED")),
        _ => {}
    }
    out
}

/// The lines that say the fields `changed`, but its days and its reminder.
fn field_lines(t: &Task, changed: u32, now: i64, local: Zone) -> Vec<String> {
    let mut out = Vec::new();
    let on = |bit: u32| changed & bit != 0;
    if on(CH_SUBJECT) {
        out.push(format!("SUMMARY:{}", escape(&t.subject)));
    }
    if on(CH_NOTES) && !t.notes.is_empty() {
        out.push(format!("DESCRIPTION:{}", escape(&t.notes)));
    }
    if on(CH_STATUS) {
        out.extend(status_lines(t, now, local));
    }
    if on(CH_IMPORTANCE) {
        // RFC 5545's priorities: 1 the highest, 9 the lowest, 5 the middle.
        out.push(format!(
            "PRIORITY:{}",
            match t.importance.signum() {
                1 => 1,
                -1 => 9,
                _ => 5,
            }
        ));
    }
    if on(CH_CATEGORIES) && !t.categories.is_empty() {
        out.push(format!("CATEGORIES:{}", t.categories.iter().map(|c| escape(c)).collect::<Vec<_>>().join(",")));
    }
    if on(CH_PRIVATE) && t.private {
        out.push(format!("CLASS:{}", t.private_kind.class()));
    }
    if on(CH_REPEAT)
        && let Some(rule) = t.rrule.as_deref().map(str::trim).filter(|r| !r.is_empty())
    {
        out.push(format!("RRULE:{rule}"));
        if t.after_done {
            out.push(format!("{X_REPEAT}:AFTER-DONE"));
        }
    }
    if on(CH_PARENT) && !t.parent.is_empty() {
        out.push(format!("RELATED-TO;RELTYPE=PARENT:{}", stored_uid(&t.parent)));
    }
    out
}

/// The properties a changed field's lines take the place of.
fn replaced(l: &Line, changed: u32) -> bool {
    let on = |bit: u32| changed & bit != 0;
    match l.name.as_str() {
        "DTSTAMP" | "LAST-MODIFIED" => true,
        "SUMMARY" => on(CH_SUBJECT),
        "DESCRIPTION" => on(CH_NOTES),
        "DTSTART" | "DUE" | "DURATION" => on(CH_START | CH_DUE),
        "STATUS" | "PERCENT-COMPLETE" | "COMPLETED" | X_STATUS => on(CH_STATUS),
        "PRIORITY" => on(CH_IMPORTANCE),
        "CATEGORIES" => on(CH_CATEGORIES),
        "CLASS" => on(CH_PRIVATE),
        "RRULE" | X_REPEAT => on(CH_REPEAT),
        "RELATED-TO" => on(CH_PARENT) && l.param("RELTYPE").is_none_or(|r| r.eq_ignore_ascii_case("PARENT")),
        _ => false,
    }
}

/// [`patch_task`]; no zone: a file's times are as the clock says them.
fn patched(data: &str, t: &Task, changed: u32, now: i64, local: Option<Zone>) -> Option<String> {
    let raw = unfolded(data)?;
    // A series read further on than its item has it (occurrences done or taken out): its days
    // written, its rule goes with them, as many times left as it was read with.
    let ahead = || {
        let item = raw.iter().filter_map(|r| parse_line(r)).filter(|l| l.name == "RRULE").any(|l| t.rrule.as_deref() == Some(l.value.trim()));
        !item && t.rrule.is_some() && super::read_task(data, local.unwrap_or(Zone::Fixed(0))).is_some_and(|r| r.task.rrule == t.rrule)
    };
    let moved = changed & (CH_START | CH_DUE) != 0 && changed & CH_REPEAT == 0 && ahead();
    let changed = if moved { changed | CH_REPEAT } else { changed };
    let all: Vec<Option<Line>> = raw
        .iter()
        .map(|r| {
            parse_line(r).map(|mut l| {
                l.raw.clone_from(r);
                l
            })
        })
        .collect();
    let (from, to) = series_in(&all)?;
    let known: Vec<Line> = all.iter().flatten().cloned().collect();
    let zones = FileZones::read(&known, local.unwrap_or(Zone::Fixed(0)));
    // The series' own lines and its alarms, where they are.
    let mut own: Vec<usize> = Vec::new();
    let mut alarms: Vec<std::ops::Range<usize>> = Vec::new();
    let mut depth = 0usize;
    for i in from + 1..to {
        let Some(l) = all.get(i).and_then(Option::as_ref) else { continue };
        match l.name.as_str() {
            "BEGIN" => {
                if depth == 0 && l.value.trim().eq_ignore_ascii_case("VALARM") {
                    alarms.push(i..i);
                }
                depth += 1;
            }
            "END" => {
                depth = depth.saturating_sub(1);
                if depth == 0
                    && let Some(a) = alarms.last_mut().filter(|a| a.start == a.end)
                {
                    a.end = i + 1;
                }
            }
            _ if depth == 0 => own.push(i),
            _ => {}
        }
    }
    let line = |i: usize| all.get(i).and_then(Option::as_ref);
    let get = |name: &str| own.iter().filter_map(|i| line(*i)).find(|l| l.name == name);
    let mut gone: std::collections::HashSet<usize> = own.iter().copied().filter(|i| line(*i).is_some_and(|l| replaced(l, changed))).collect();
    let mut new = vec![format!("DTSTAMP:{}", stamp(now)), format!("LAST-MODIFIED:{}", stamp(now))];
    new.extend(field_lines(t, changed, now, zones.local));
    // The days taken out up to the one it's now on are behind it: left, the day chosen would be passed over as it's
    // read again.
    if let Some(first) = t.first_day().filter(|_| changed & (CH_START | CH_DUE) != 0) {
        for i in own.iter().copied() {
            let Some(l) = line(i).filter(|l| l.name == "EXDATE") else { continue };
            let after = |v: &&str| {
                let one = Line { value: (*v).to_string(), ..l.clone() };
                let day = |at: i64| if v.contains('T') { local.unwrap_or(Zone::Fixed(0)).local(at) } else { at }.div_euclid(86_400);
                zones.times(&one, "", 1).first().is_none_or(|at| day(*at) > first)
            };
            let kept: Vec<&str> = l.value.split(',').filter(after).collect();
            if kept.len() < l.value.split(',').count() {
                gone.insert(i);
                new.extend(l.raw.strip_suffix(l.value.as_str()).filter(|_| !kept.is_empty()).map(|head| format!("{head}{}", kept.join(","))));
            }
        }
    }
    // A message's link, in a file of its own: another program shows it as the task's link.
    if changed == CH_ALL
        && get("URL").is_none()
        && let Some(id) = t.message_id()
    {
        new.push(format!("URL:{}", mid_url(id)));
    }
    let days = if changed & (CH_START | CH_DUE) != 0 {
        day_lines(t, get("DTSTART"), get("DUE"), &zones, local)
    } else {
        ["DTSTART", "DUE"].iter().filter_map(|n| get(n)).map(|l| l.raw.clone()).collect()
    };
    if changed & CH_REMINDER != 0 {
        // The days as they are now: an alarm set so long before them may ring when it's to.
        let now_days: Vec<Line> = days.iter().filter_map(|l| parse_line(l)).collect();
        let day_of = |n: &str| now_days.iter().find(|l| l.name == n);
        let rings = |a: &std::ops::Range<usize>, start: Option<&Line>, due: Option<&Line>| {
            let inside: Vec<&Line> = a.clone().filter_map(line).collect();
            alarm_moment(inside.iter().copied(), &zones, start, due)
        };
        let kept = t.reminder.is_some() && alarms.iter().filter_map(|a| rings(a, day_of("DTSTART"), day_of("DUE"))).min() == t.reminder;
        if !kept {
            // The alarm the reminder was read from goes; the others stay.
            let was = alarms.iter().filter_map(|a| rings(a, get("DTSTART"), get("DUE")).map(|at| (at, a.clone()))).min_by_key(|(at, _)| *at);
            gone.extend(was.into_iter().flat_map(|(_, a)| a));
        }
        if let Some(at) = t.reminder.filter(|_| !kept) {
            // After every property of the task's own.
            new.extend(["BEGIN:VALARM".into(), "ACTION:DISPLAY".into(), format!("DESCRIPTION:{}", escape(&t.subject))]);
            new.extend([format!("TRIGGER;VALUE=DATE-TIME:{}", stamp(at)), "END:VALARM".into()]);
        }
    }
    if changed & (CH_START | CH_DUE) != 0 {
        let at = new.iter().position(|l| l == "BEGIN:VALARM").unwrap_or(new.len());
        new.splice(at..at, days);
    }
    // The new lines go before the first component the task holds, else at its end.
    let at = (from + 1..to).find(|i| line(*i).is_some_and(|l| l.name == "BEGIN")).unwrap_or(to);
    let mut out = String::with_capacity(data.len().saturating_add(256));
    for (i, r) in raw.iter().enumerate() {
        if i == at {
            for l in &new {
                fold(l, &mut out);
            }
        }
        if !gone.contains(&i) {
            // As it was, whatever it holds: a character left out would make it another line.
            crate::ical::write::fold_chars(r.chars(), &mut out);
        }
    }
    Some(out)
}
