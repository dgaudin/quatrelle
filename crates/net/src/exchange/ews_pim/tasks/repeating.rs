// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How an Exchange task repeats (`t:Recurrence`: an appointment's patterns, and those counted from
//! the day the last one was done, `…Regeneration`), and one marked complete.
//!
//! Exchange leaves a completed copy and moves the series on by itself as a task's status is set to
//! Completed, and as the days of one with a pattern of its own change: its answer then names the
//! task it made, and the id asked for stays the series', under another version (Microsoft's
//! documentation of `UpdateItem` on a task, [`send`]). A server may not: the task is read again
//! after, and if it's still there, complete and repeating on the same day, Quatrelle does it, the
//! same way whatever the server, when the series has no end. One with an end may be over (the
//! answer names it then too): it's left as it is, and said. The task is read before as well: one
//! another device moved on meanwhile was done there, and marking it complete would do the next one.

use quatrelle_model::dates::Clock;
use quatrelle_model::pim::tasks::{
    CH_CATEGORIES, CH_DUE, CH_IMPORTANCE, CH_NOTES, CH_PRIVATE, CH_REMINDER, CH_REPEAT, CH_START, CH_STATUS, CH_SUBJECT,
};

use super::*;

/// The patterns counted from the day the last one was done, with a rule's words.
const REGENERATIONS: [(&str, &str); 4] =
    [("DailyRegeneration", "DAILY"), ("WeeklyRegeneration", "WEEKLY"), ("MonthlyRegeneration", "MONTHLY"), ("YearlyRegeneration", "YEARLY")];

/// How a task repeats, as its server says it: its rule, whether it counts from the day it was
/// done, and whether it repeats in a way that couldn't be read.
pub(super) fn read(it: &El) -> (Option<String>, bool, bool) {
    let Some(r) = it.child("Recurrence") else { return (None, false, it.text_of("IsRecurring").is_some_and(|x| x.trim() == "true")) };
    if let Some((p, freq)) = REGENERATIONS.iter().find_map(|(name, freq)| Some((r.child(name)?, *freq))) {
        let interval = p.text_of("Interval").and_then(|n| n.trim().parse::<u32>().ok()).unwrap_or(1).max(1);
        // Its end, as any pattern's: the rule of a daily one says it.
        let mut any = r.clone();
        any.kids.retain(|k| !k.name.ends_with("Regeneration"));
        any.kids.push(El { name: "DailyRecurrence".into(), ..Default::default() });
        let end = rule_of(&any).and_then(|x| x.split_once(';').map(|(_, end)| format!(";{end}"))).unwrap_or_default();
        return (Some(format!("FREQ={freq};INTERVAL={interval}{end}")), true, false);
    }
    let rule = rule_of(r);
    let unread = rule.is_none();
    (rule, false, unread)
}

fn rule_of(r: &El) -> Option<String> {
    events::recurrence_json(r).as_ref().and_then(crate::graph_pim::rrule_of)
}

/// A task's repeat as Exchange writes it (none: it doesn't repeat); an error for one it has no
/// pattern for, rather than another in its place.
pub(super) fn xml(t: &Task) -> Result<Option<String>> {
    let Some(rule) = t.rrule.as_deref() else { return Ok(None) };
    let cant = || NetError::No(format!("Exchange can't keep this task's repeat: {rule}"));
    if !t.repeats() {
        return Err(cant());
    }
    let day = t.first_day().or(t.completed).unwrap_or(0).saturating_mul(86_400);
    if !t.after_done {
        let json = crate::graph_pim::recurrence_of(rule, day).ok_or_else(cant)?;
        // Every part of the rule said, or none: one left out is another repeat.
        if !crate::graph_pim::recurrence_keeps(rule, &json) {
            return Err(cant());
        }
        return events::recurrence_xml(rule, day).ok_or_else(cant).map(Some);
    }
    let part =
        |name: &str| rule.split(';').filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim());
    let freq = part("FREQ").unwrap_or_default();
    let name = REGENERATIONS.iter().find(|(_, f)| f.eq_ignore_ascii_case(freq)).map(|(n, _)| *n).ok_or_else(cant)?;
    let interval = part("INTERVAL").and_then(|n| n.parse::<u32>().ok()).unwrap_or(1).max(1);
    // Its range, as a daily pattern's.
    let end: String = ["COUNT", "UNTIL"].iter().filter_map(|k| part(k).map(|v| format!(";{k}={v}"))).collect();
    let daily = events::recurrence_xml(&format!("FREQ=DAILY{end}"), day).ok_or_else(cant)?;
    let range = daily.split_once("</t:DailyRecurrence>").map(|(_, rest)| rest).ok_or_else(cant)?;
    Ok(Some(format!("<t:Recurrence><t:{name}><t:Interval>{interval}</t:Interval></t:{name}>{range}")))
}

/// The bits of a task's fields an update names.
fn bit_of(uri: &str) -> u32 {
    match uri {
        "item:Subject" => CH_SUBJECT,
        "item:Body" => CH_NOTES,
        "item:Sensitivity" => CH_PRIVATE,
        "item:Categories" => CH_CATEGORIES,
        "item:Importance" => CH_IMPORTANCE,
        "task:DueDate" => CH_DUE,
        "task:StartDate" => CH_START,
        "task:Status" | "task:PercentComplete" | TASK_COMPLETE | DATE_COMPLETED => CH_STATUS,
        "item:ReminderDueBy" | "item:ReminderIsSet" => CH_REMINDER,
        "task:Recurrence" => CH_REPEAT,
        _ => u32::MAX,
    }
}

/// The fields of `s` to write to its item, in the schema's order, and those to take off it
/// ([`task_fields`]): of one on the server, those changed here alone. The others may have changed
/// there, and the server moves a repeating task's days on itself.
pub(super) fn fields_of(s: &StoredTask) -> Result<(Vec<(&'static str, String)>, Vec<&'static str>)> {
    let (mut fields, mut absent) = task_fields(&s.task);
    if s.changed & CH_REPEAT != 0 && !s.cut.recurrence {
        match xml(&s.task)? {
            Some(x) => {
                let at = fields.iter().position(|(uri, _)| *uri == "task:PercentComplete").map_or(fields.len(), |i| i + 1);
                fields.insert(at, ("task:Recurrence", x));
            }
            None if !s.href.is_empty() => absent.push("task:Recurrence"),
            None => {}
        }
    }
    if !s.href.is_empty() && s.changed != 0 {
        let goes = |uri: &str| s.changed & bit_of(uri) != 0;
        fields.retain(|(uri, _)| goes(uri));
        absent.retain(|uri| goes(uri));
    }
    Ok((fields, absent))
}

/// The task as it is on the server now.
fn now_there(c: &Client, id: &str) -> Result<StoredTask> {
    let mut got = get_batch(c, &[id.to_string()], Shape::All(TASK_FIELDS))?;
    match got.pop().as_ref().and_then(task_of) {
        Some(t) => Ok(t),
        None => Err(NetError::Gone("the task isn't there any more".into())),
    }
}

/// Whether `s`, changed here, is one that repeats and was marked complete.
pub(super) fn completes(s: &StoredTask) -> bool {
    s.changed & CH_STATUS != 0 && s.task.is_complete() && s.task.repeats() && !s.href.is_empty()
}

/// A change sent: the item it's in, its version, and the task the server made of its own for the
/// occurrence changed, when it did.
pub(super) struct Sent {
    pub id: String,
    pub etag: String,
    pub made: Option<String>,
}

/// Task `s`, item `id`, changed on the server ([`update_task`]). An answer naming another item
/// names the one the server made of an occurrence: the task stays the one asked for, its version
/// read again.
pub(super) fn send(c: &Client, id: &str, s: &StoredTask) -> Result<Sent> {
    let (named, etag) = update_task(c, id, s)?;
    if named == id {
        return Ok(Sent { id: named, etag, made: None });
    }
    match now_there(c, id) {
        Ok(series) => Ok(Sent { id: id.to_string(), etag: series.etag, made: Some(named) }),
        Err(NetError::Gone(_)) => Ok(Sent { id: named, etag, made: None }),
        // The change is made: not sent again, which would change the next one too.
        Err(e) => {
            log::info!("{}: changed, and not read again yet ({e})", s.task.subject);
            Ok(Sent { id: id.to_string(), etag: String::new(), made: Some(named) })
        }
    }
}

/// A repeat set here (`s`) and not on the task as the server has it now: said, rather than left to
/// go without a word at the next read.
fn say_dropped(s: &StoredTask, now: &StoredTask, errors: &mut Vec<String>) {
    if s.task.rrule.is_some() && !s.cut.recurrence && now.task.rrule.is_none() && !now.cut.recurrence {
        errors.push(format!("{}: the server didn't keep how it repeats: it's there once, without its repeat", s.task.subject));
    }
}

/// [`say_dropped`] of item `id`, whose repeat was just written there.
pub(super) fn check_kept(c: &Client, s: &StoredTask, id: &str, errors: &mut Vec<String>) {
    if s.task.rrule.is_none() || id.is_empty() {
        return;
    }
    match now_there(c, id) {
        Ok(now) => say_dropped(s, &now, errors),
        Err(e) => log::info!("{}: its repeat wasn't read again ({e})", s.task.subject),
    }
}

/// A repeating task marked complete here (item `id`), done on the server once.
pub(super) fn complete(c: &Client, s: &StoredTask, id: &str, folder: &str, errors: &mut Vec<String>) -> Result<Sent> {
    let before = now_there(c, id)?;
    let day = s.was.as_deref().map_or(s.task.first_day(), Task::first_day);
    let mut change = s.clone();
    let mut sent = Sent { id: id.to_string(), etag: before.etag.clone(), made: None };
    if before.task.first_day() != day {
        // On another day already: this one was done elsewhere. What else changed here goes.
        change.changed &= !(CH_STATUS | CH_REMINDER | CH_START | CH_DUE);
        return if change.changed == 0 { Ok(sent) } else { send(c, id, &change) };
    }
    if !before.task.is_complete() {
        sent = send(c, id, &change)?;
        // The server made the copy done: the series is on its next.
        if sent.made.is_some() {
            return Ok(sent);
        }
    }
    let after = match now_there(c, &sent.id) {
        Ok(t) => t,
        Err(NetError::Gone(_)) => return Ok(sent),
        Err(e) => return Err(e),
    };
    sent.etag.clone_from(&after.etag);
    if s.changed & CH_REPEAT != 0 {
        say_dropped(s, &after, errors);
    }
    if !after.task.is_complete() || !after.task.repeats() || after.task.first_day() != day {
        return Ok(sent);
    }
    let done_on = s.task.completed.or(day).unwrap_or(0);
    let clock = Clock::new(0, 0).in_zone(Some(crate::system_zone()));
    let mut series = after.task.clone();
    // Completing took its reminder off: the next one has the same.
    series.reminder = s.was.as_deref().and_then(|w| w.reminder);
    let Some(next) = series.next_occurrence(done_on, &clock) else { return Ok(sent) };
    // How many times are left is the server's to count: this may have been the last.
    let ends =
        |r: &str| r.split(';').any(|p| p.split_once('=').is_some_and(|(k, _)| matches!(k.trim().to_ascii_uppercase().as_str(), "COUNT" | "UNTIL")));
    if series.rrule.as_deref().is_some_and(ends) {
        errors.push(format!(
            "{}: marked complete; its server made no next occurrence: if it wasn't the last one, make a new task for it",
            s.task.subject
        ));
        return Ok(sent);
    }
    // The series first: were the answer lost, the copy would be missing, never the next one made
    // twice.
    let moved = StoredTask { task: next, changed: CH_STATUS | CH_REMINDER | CH_START | CH_DUE | CH_REPEAT, was: None, ..after };
    let sent = send(c, &sent.id, &moved)?;
    let copy = StoredTask { task: series.done_copy(done_on), ..Default::default() };
    if let Err(e) = create_task(c, &copy, folder) {
        errors.push(format!("{}: its next occurrence is made; the one done couldn't be kept ({e})", s.task.subject));
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ews::parse;

    #[test]
    fn every_kind_of_repeat_goes_and_comes_back() {
        // Tuesday 27 October 2026.
        let due = quatrelle_model::dates::days_from_civil(2026, 10, 27);
        for (rule, after_done) in [
            ("FREQ=DAILY;INTERVAL=2", false),
            ("FREQ=WEEKLY;BYDAY=MO,WE;INTERVAL=2;COUNT=4", false),
            ("FREQ=MONTHLY;BYMONTHDAY=12", false),
            ("FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20271231T235959Z", false),
            ("FREQ=YEARLY;BYMONTH=10;BYMONTHDAY=27", false),
            ("FREQ=DAILY;INTERVAL=10", true),
            ("FREQ=WEEKLY;INTERVAL=1;COUNT=3", true),
            ("FREQ=MONTHLY;INTERVAL=2;UNTIL=20271231T235959Z", true),
            ("FREQ=YEARLY;INTERVAL=1", true),
        ] {
            let t = Task { rrule: Some(rule.into()), after_done, due: Some(due), ..Default::default() };
            let doc = parse(&format!("<t:Task><t:ItemId Id=\"T\"/>{}</t:Task>", xml(&t).unwrap().unwrap()));
            let back = task_of(&doc.kids[0]).unwrap();
            assert_eq!((back.task.rrule.as_deref(), back.task.after_done, back.cut.recurrence), (Some(rule), after_done, false));
        }
        // What it has no pattern for is said, never made another.
        for rule in ["FREQ=DAILY;BYDAY=MO;BYSETPOS=2", "FREQ=HOURLY", "FREQ=YEARLY;BYWEEKNO=3"] {
            let t = Task { rrule: Some(rule.into()), due: Some(due), ..Default::default() };
            assert!(xml(&t).is_err(), "{rule}: {:?}", xml(&t));
        }
    }

    #[test]
    fn a_repeat_that_cant_be_read_is_never_written_over() {
        for x in ["<t:IsRecurring>true</t:IsRecurring>", "<t:Recurrence/>", "<t:Recurrence><t:LunarRecurrence/><t:NoEndRecurrence/></t:Recurrence>"] {
            let doc = parse(&format!("<t:Task><t:ItemId Id=\"T\"/>{x}</t:Task>"));
            let mut s = task_of(&doc.kids[0]).unwrap();
            assert!(s.cut.recurrence && s.task.rrule.is_none(), "{x}");
            s.changed = u32::MAX;
            let (fields, absent) = fields_of(&s).unwrap();
            assert!(!fields.iter().map(|f| f.0).chain(absent).any(|uri| uri == "task:Recurrence"), "{x}");
        }
        let huge = parse(
            "<t:Task><t:ItemId Id=\"T\"/><t:Recurrence><t:DailyRegeneration><t:Interval>99999999999999</t:Interval></t:DailyRegeneration><t:NumberedRecurrence><t:NumberOfOccurrences>-4</t:NumberOfOccurrences></t:NumberedRecurrence></t:Recurrence></t:Task>",
        );
        assert!(task_of(&huge.kids[0]).is_some());
    }

    /// A field changed on a task that repeats goes alone: its days here may be the occurrence
    /// before.
    #[test]
    fn a_repeating_tasks_days_go_only_when_changed() {
        let task = Task { subject: "S".into(), due: Some(20_000), rrule: Some("FREQ=DAILY".into()), ..Default::default() };
        let s = StoredTask { href: "task:T".into(), task, changed: quatrelle_model::pim::tasks::CH_SUBJECT, ..Default::default() };
        let (fields, absent) = fields_of(&s).unwrap();
        let named: Vec<&str> = fields.iter().map(|f| f.0).chain(absent).collect();
        assert!(named.contains(&"item:Subject"));
        for uri in ["task:DueDate", "task:StartDate", "task:Status", "item:ReminderIsSet", "task:Recurrence", TASK_COMPLETE] {
            assert!(!named.contains(&uri), "{uri}");
        }
    }
}
