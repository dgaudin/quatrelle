// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Reading To Do's tasks: each field bounded, what a read cut or didn't read marked on the task.

use super::*;

/// A task's notes as text, cut to the bound, and whether they were longer than it.
fn body_text(v: &Value) -> (String, bool) {
    let body = v.get("body").cloned().unwrap_or(Value::Null);
    let content = s(&body, "content");
    let text = if s(&body, "contentType").eq_ignore_ascii_case("html") { quatrelle_mime::html_to_text(&content) } else { content };
    // Measured before it is cut: one character past the bound says the server holds more.
    let mut kept: String = text.trim_end().chars().take(NOTES_KEPT + 1).collect();
    let cut = kept.chars().count() > NOTES_KEPT;
    if cut {
        kept = kept.chars().take(NOTES_KEPT).collect();
    }
    (kept, cut)
}

/// A moment as To Do gives it (`dateTimeTimeZone`), in the zone it names: To Do's requests go
/// without `Prefer: outlook.timezone`, so a reminder set in another app comes in that app's
/// zone (a Windows or IANA name), not in UTC; read as UTC it went off hours away from when it
/// was set. A zone not known is taken for UTC.
pub(crate) fn moment(v: Option<&Value>) -> Option<i64> {
    let at = when(v)?;
    let zone = v.and_then(|v| v.get("timeZone")).and_then(Value::as_str).unwrap_or("UTC");
    Some(Zone::named(zone.strip_prefix("tzone://Microsoft/").unwrap_or(zone)).map_or(at, |z| z.to_utc(at)))
}

/// The day (since 1970) a moment falls on.
fn day(at: i64) -> i64 {
    (at + 43_200).div_euclid(86_400)
}

/// The day a To Do date (`dateTimeTimeZone` holding a day's midnight) names.
fn day_of(v: Option<&Value>) -> Option<i64> {
    when(v).map(day)
}

fn status(value: &str) -> TaskStatus {
    TaskStatus::named(value).unwrap_or_default()
}

/// A status as To Do names it.
pub(crate) fn status_code(value: TaskStatus) -> &'static str {
    match value {
        TaskStatus::NotStarted => "notStarted",
        TaskStatus::InProgress => "inProgress",
        TaskStatus::Completed => "completed",
        TaskStatus::WaitingOnOthers => "waitingOnOthers",
        TaskStatus::Deferred => "deferred",
    }
}

/// An importance as To Do names it.
pub(crate) fn importance_name(value: i8) -> &'static str {
    match value {
        1 => "high",
        -1 => "low",
        _ => "normal",
    }
}

fn importance(value: &str) -> i8 {
    match value.trim().to_ascii_lowercase().as_str() {
        "high" => 1,
        "low" => -1,
        _ => 0,
    }
}

/// A Graph `todoTask` as Quatrelle's task, in list `list` (`""` for the default one, whose item's
/// href is `location`), keeping the uid `uid` when it has one (a task keeps its id once stored).
pub(crate) fn task_of(v: &Value, list: &str, location: &str, uid: Option<&str>) -> Option<StoredTask> {
    let id = s(v, "id");
    if id.is_empty() || id.len() > ID_MAX {
        return None;
    }
    let modified = v.get("lastModifiedDateTime").and_then(Value::as_str).and_then(quatrelle_jmap::utc_date).unwrap_or(0);
    let status = status(&s(v, "status"));
    let completed = moment(v.get("completedDateTime")).map(day).filter(|_| status == TaskStatus::Completed);
    let raw_categories = v.get("categories").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0);
    // A category longer than its bound is cut, and said so before the cut.
    let mut category_cut = false;
    let categories: Vec<String> = v
        .get("categories")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .take(CATEGORIES_KEPT)
                .map(|c| {
                    category_cut |= c.chars().nth(CATEGORY_KEPT).is_some();
                    c.chars().take(CATEGORY_KEPT).collect()
                })
                .collect()
        })
        .unwrap_or_default();
    // What the read cut, or didn't read, is marked per field ([`TaskCut`]): a cut field is never
    // written back (a write would send the server the truncated copy), and a task with
    // anything cut or unread can't be copied whole on a move to another To Do list. The bounds
    // are strict: a field exactly at its bound wasn't cut.
    let title = s(v, "title");
    let (notes, notes_cut) = body_text(v);
    let recurrence = v.get("recurrence").filter(|x| !x.is_null());
    let cut = quatrelle_model::pim::tasks::TaskCut {
        notes: notes_cut,
        categories: raw_categories > CATEGORIES_KEPT || category_cut,
        recurrence: recurrence.is_some() && recurrence.and_then(rrule_of).is_none(),
        // Attachments, checklist items and linked resources are read only as counts (the
        // listing is asked for them expanded, bounded): any of them means the server has
        // something Quatrelle doesn't read of the task.
        unreadable: has_parts_unread(v) || title.chars().count() > SUBJECT_KEPT,
    };
    let mut task = Task {
        uid: uid.unwrap_or(location).to_string(),
        subject: title.chars().take(SUBJECT_KEPT).collect(),
        notes,
        start: day_of(v.get("startDateTime")),
        due: day_of(v.get("dueDateTime")),
        status,
        percent: if status == TaskStatus::Completed { 100 } else { 0 },
        completed,
        importance: importance(&s(v, "importance")),
        reminder: if v.get("isReminderOn").and_then(Value::as_bool) == Some(true) { moment(v.get("reminderDateTime")) } else { None },
        categories,
        rrule: recurrence.and_then(rrule_of),
        modified,
        ..Default::default()
    };
    task.settle(false, completed.unwrap_or(day(modified)));
    Some(StoredTask { task, list: list.to_string(), href: location.to_string(), etag: etag(v), dirty: false, cut, ..Default::default() })
}

/// A rule's part as it means, not as it's written: a list's items in any order, a number by its
/// value (`INTERVAL=02` is 2), an end by its day. To Do keeps an end as a date, given back as
/// that day's end (`UNTIL=20261231T235959Z`), and Quatrelle's repeat writes the day alone
/// (`UNTIL=20261231`): compared as written, every repeating task with an end, and every number
/// written with a nought before it, was refused and never sent.
fn meaning(key: &str, value: &str) -> Vec<String> {
    if key == "UNTIL" {
        return vec![value.get(..8).unwrap_or(value).to_string()];
    }
    let mut items: Vec<String> =
        value.split(',').map(str::trim).map(|v| v.parse::<i64>().map_or_else(|_| v.to_string(), |n| n.to_string())).collect();
    items.sort();
    items
}

/// Whether a task read with its checklist items and linked resources expanded has any of them,
/// or files: parts Quatrelle doesn't read (only their presence), lost to a copy made from here.
pub(super) fn has_parts_unread(v: &Value) -> bool {
    v.get("hasAttachments").and_then(Value::as_bool).unwrap_or(false)
        || v.get("checklistItems").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
        || v.get("linkedResources").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

pub(crate) fn recurrence_keeps(rule: &str, converted: &Value) -> bool {
    let Some(back) = rrule_of(converted) else { return false };
    let parts = |r: &str| {
        r.split(';')
            .filter_map(|part| part.split_once('='))
            .map(|(key, value)| (key.trim().to_ascii_uppercase(), value.trim().to_ascii_uppercase()))
            .collect::<std::collections::HashMap<_, _>>()
    };
    let before = parts(rule);
    let after = parts(&back);
    before.into_iter().all(|(key, value)| {
        if (key == "INTERVAL" && value.parse::<u64>().is_ok_and(|n| n == 1)) || (key == "WKST" && value == "MO") {
            return true;
        }
        after.get(&key).is_some_and(|kept| meaning(&key, kept) == meaning(&key, &value))
    })
}

pub(crate) fn recurrence_of_task(rule: &str, start: i64) -> Option<Value> {
    let converted = recurrence_of(rule, start)?;
    recurrence_keeps(rule, &converted).then_some(converted)
}

/// Every list's tasks, read again — each list all of its tasks or none: one over its bound, whose
/// pages leave the account's server, or refused (a list shared and no longer, a server error) is
/// said and named in `tasks_unread_lists`, so its tasks kept here aren't taken for deleted, and
/// the other lists are read all the same.
pub(crate) fn read(c: &Client, pim: &Pim, lists: &[ToDoList], out: &mut DavSync) {
    let mut uids: std::collections::HashMap<(String, String), String> = std::collections::HashMap::new();
    for task in pim.tasks.iter().filter(|task| !task.href.is_empty()) {
        uids.insert((task.list.clone(), task.href.clone()), task.task.uid.clone());
    }
    // A task just stored successfully is the authoritative identity for its href.
    for task in out.pushed_tasks.iter().filter(|task| !task.href.is_empty()) {
        uids.insert((task.list.clone(), task.href.clone()), task.task.uid.clone());
    }
    let mut tasks = Vec::new();
    for list in lists {
        // Asked for the checklist items and linked resources expanded too, so a task that has
        // them is known unreadable (only their presence is read, never their content).
        match c.all_whole(&format!("{}{TOP}&$expand=checklistItems,linkedResources", path(&list.raw, None)), MAX_TASKS) {
            Ok(None) => {
                out.errors.push(format!(
                    "{}: {}: more than {MAX_TASKS} tasks, or more than {} pages, so the list isn't synced",
                    what(),
                    list.name,
                    crate::graph::MAX_PAGES
                ));
                out.tasks_unread_lists.push(list.id.clone());
            }
            Ok(Some(values)) => {
                for value in values {
                    let id = s(&value, "id");
                    if id.is_empty() {
                        continue;
                    }
                    let location = href(&list.raw, &id);
                    let uid = uids.get(&(list.id.clone(), location.clone())).map(String::as_str);
                    if let Some(task) = task_of(&value, &list.id, &location, uid) {
                        tasks.push(task);
                    }
                }
            }
            Err(e) => {
                // Said once, however many lists it refused.
                let said = refusal(&e);
                if !out.errors.contains(&said) {
                    out.errors.push(said);
                }
                out.tasks_unread_lists.push(list.id.clone());
            }
        }
    }
    out.tasks = Some(tasks);
}
