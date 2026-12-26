// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Exchange's part in a task written: a Completed status sets Outlook's "complete" flag
//! (`IsComplete`, PidLidTaskComplete), a status put back leaves it as it was (as a real Exchange
//! did: a task un-ticked elsewhere stayed struck through in Outlook), and the flag and the
//! day it was done, written as MAPI properties, are kept as `IsComplete` and `CompleteDate`.

use super::*;

/// PidLidTaskComplete's and PidLidTaskDateCompleted's ids in the Task property set.
const COMPLETE: &str = "33052";
const DATE_COMPLETED: &str = "33039";

fn task_property(u: &El) -> Option<&str> {
    u.find("ExtendedFieldURI").filter(|e| e.attr("DistinguishedPropertySetId") == Some("Task")).and_then(|e| e.attr("PropertyId"))
}

fn set_kid(task: &mut El, name: &str, text: &str) {
    task.kids.retain(|k| k.name != name);
    task.kids.push(El { name: name.into(), text: text.into(), ..Default::default() });
}

/// A MAPI property named by its tag (`0x1090`: Outlook's flag on a task), in lower case.
fn tag_of(u: &El) -> Option<String> {
    u.find("ExtendedFieldURI").and_then(|e| e.attr("PropertyTag")).map(str::to_ascii_lowercase)
}

/// After one `SetItemField` or `DeleteItemField` (`u`) was applied to `task`.
pub(super) fn after_update(task: &mut El, u: &El) {
    let set = u.name == "SetItemField";
    // One named by its tag is kept as itself, as Exchange keeps it: the value set in place of the
    // one before, or none once taken off.
    if let Some(tag) = tag_of(u) {
        let tagged = |k: &El| k.name == "ExtendedProperty" && tag_of(k).as_deref() == Some(tag.as_str());
        task.kids.retain(|k| !tagged(k));
        if set && let Some(new) = u.find("ExtendedProperty") {
            task.kids.push(new.clone());
        }
    }
    match task_property(u) {
        Some(COMPLETE) => {
            let on = set && u.find("Value").is_some_and(|v| v.text.trim() == "true");
            set_kid(task, "IsComplete", if on { "true" } else { "false" });
        }
        Some(DATE_COMPLETED) if !set => task.kids.retain(|k| k.name != "CompleteDate"),
        _ => {}
    }
    // Kept as the fields they stand for, not as properties of their own.
    task.kids.retain(|k| k.name != "ExtendedProperty" || task_property(k).is_none());
    if set && u.find("Status").is_some_and(|s| s.text.trim() == "Completed") {
        set_kid(task, "IsComplete", "true");
        set_kid(task, "CompleteDate", "2026-10-28T10:00:00Z");
    }
}

/// A task just made: its status and flag, as an update of each would leave them.
pub(super) fn after_create(task: &mut El) {
    let written: Vec<El> = task.kids.clone();
    for k in written.iter().filter(|k| k.name == "Status" || (k.name == "ExtendedProperty" && task_property(k).is_some())) {
        let u = El { name: "SetItemField".into(), kids: vec![k.clone()], ..Default::default() };
        after_update(task, &u);
    }
}

/// The task of its own a change to a repeating one (`was`, now `task`) makes, as Microsoft's page on
/// `UpdateItem` says: one marked complete, or its days changed when it doesn't count from the day
/// it was done. The series goes on to its next.
pub(super) fn one_off(was: &El, task: &mut El) -> Option<El> {
    if let Some(done) = regenerate(task) {
        return Some(done);
    }
    let repeats = was.child("Recurrence").filter(|r| !r.kids.iter().any(|k| k.name.ends_with("Regeneration")))?;
    let same = |name: &str| was.text_of(name) == task.text_of(name);
    if was.name != "Task"
        || (same("StartDate") && same("DueDate"))
        || task.child("Recurrence").map(|r| format!("{r:?}")) != Some(format!("{repeats:?}"))
    {
        return None;
    }
    let mut copy = task.clone();
    copy.kids.retain(|k| k.name != "Recurrence");
    let mut series = was.clone();
    set_kid(&mut series, "Status", "Completed");
    regenerate(&mut series)?;
    *task = series;
    Some(copy)
}

/// A repeating task just marked complete: the task itself goes on to its next day, and the copy
/// Exchange leaves of the one done, which doesn't repeat.
pub(super) fn regenerate(task: &mut El) -> Option<El> {
    if task.name != "Task" || task.text_of("Status").map(str::trim) != Some("Completed") {
        return None;
    }
    let mut read = task.clone();
    read.kids.push(El { name: "ItemId".into(), attrs: vec![("Id".into(), "x".into())], ..Default::default() });
    let t = crate::ews_pim::task_of(&read)?.task;
    let next = t.next_occurrence(t.first_day()?, &quatrelle_model::dates::Clock::new(0, 0))?;
    let mut copy = task.clone();
    copy.kids.retain(|k| k.name != "Recurrence");
    let day = |d: i64| {
        let (y, m, d) = quatrelle_model::dates::civil_from_days(d);
        format!("{y:04}-{m:02}-{d:02}T00:00:00Z")
    };
    for (name, d) in [("StartDate", next.start), ("DueDate", next.due)] {
        if let Some(d) = d {
            set_kid(task, name, &day(d));
        }
    }
    task.kids.retain(|k| k.name != "CompleteDate");
    set_kid(task, "Status", "NotStarted");
    set_kid(task, "PercentComplete", "0");
    set_kid(task, "IsComplete", "false");
    Some(copy)
}
