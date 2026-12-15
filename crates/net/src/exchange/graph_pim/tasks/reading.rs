// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Reading To Do's tasks: each field bounded, what a read cut or didn't read marked on the task.

use super::*;

fn body_text(v: &Value) -> String {
    let body = v.get("body").cloned().unwrap_or(Value::Null);
    let content = s(&body, "content");
    if s(&body, "contentType").eq_ignore_ascii_case("html") { quatrelle_mime::html_to_text(&content) } else { content }
        .trim_end()
        .chars()
        .take(NOTES_KEPT)
        .collect()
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
    let categories: Vec<String> = v
        .get("categories")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .take(CATEGORIES_KEPT)
                .map(|c| c.chars().take(CATEGORY_KEPT).collect())
                .collect()
        })
        .unwrap_or_default();
    // A read that cut anything, or couldn't read the repeat rule, marks the task partial: its
    // body, categories and recurrence are then never written back (see [`StoredTask::partial`]).
    let title = s(v, "title");
    let notes = body_text(v);
    let recurrence = v.get("recurrence").filter(|x| !x.is_null());
    let partial = title.chars().count() > SUBJECT_KEPT
        || notes.chars().count() >= NOTES_KEPT
        || raw_categories > CATEGORIES_KEPT
        || categories.iter().any(|c| c.chars().count() >= CATEGORY_KEPT)
        || recurrence.is_some() && recurrence.and_then(rrule_of).is_none();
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
    Some(StoredTask { task, list: list.to_string(), href: location.to_string(), etag: s(v, "@odata.etag"), dirty: false, partial })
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

/// Every list's tasks, read again — all of them or none: one list over its bound, or whose pages
/// leave the account's server, is refused and the whole read is left out, so nothing kept is
/// taken for deleted.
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
        match c.all_whole(&format!("{}{TOP}", path(&list.raw, None)), MAX_TASKS) {
            Ok(None) => {
                out.errors.push(format!(
                    "{}: {}: more than {MAX_TASKS} tasks, or more than {} pages, so the list isn't synced",
                    what(),
                    list.name,
                    crate::graph::MAX_PAGES
                ));
                return;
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
                out.errors.push(refusal(&e));
                return;
            }
        }
    }
    out.tasks = Some(tasks);
}
