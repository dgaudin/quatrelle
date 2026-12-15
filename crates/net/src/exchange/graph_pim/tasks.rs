// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft To Do lists and tasks through Microsoft Graph (`/me/todo/…`).
//!
//! To Do's own Tasks list (its well-known `defaultList`) is the account's own list here (an
//! empty [`StoredTask::list`]); each other list is a task list of its own
//! (`graph:todo:<id>`), and a task's item is `graph-task:<list>/<id>`. To Do's Flagged email list
//! isn't a list here: its tasks are the flagged messages, which the To-Do Bar lists from the mail
//! itself.
//!
//! What the server sends is hostile: a listing is read whole or not at all
//! ([`Client::all_whole`]: past its bound, or whose pages leave the account's server, it's
//! refused rather than cut short — a truncated read would take the tasks past the cap out of
//! their list), and each field is bounded.

use quatrelle_model::pim::{
    MAX_TASK_LISTS, Pim, StoredTask, TASK_LIST_NAME_CHARS, TODO_TASK_HREF, TODO_TASK_LIST, Task, TaskListChange, TaskStatus, is_todo_task,
    plain_name, todo_task_list,
};

use super::*;

/// The most lists read: the engine's own bound ([`MAX_TASK_LISTS`]).
const MAX_LISTS: usize = MAX_TASK_LISTS;
/// The most tasks of one list, and the most pages a listing is followed through.
const MAX_TASKS: usize = 20_000;
/// Bounds on what one task says: its subject, its notes, its categories (count and length), and
/// its id (an id past it names nothing here).
const SUBJECT_KEPT: usize = 1_000;
const NOTES_KEPT: usize = 20_000;
const CATEGORIES_KEPT: usize = 20;
const CATEGORY_KEPT: usize = 255;
const ID_MAX: usize = 512;
/// Asked on every To Do listing, so a server that pages by ten doesn't cap the read at the page
/// count's worth.
const TOP: &str = "?$top=100";

fn href(list: &str, id: &str) -> String {
    format!("{TODO_TASK_HREF}{}/{}", crate::http::pct(list), crate::http::pct(id))
}

fn href_parts(value: &str) -> Option<(String, String)> {
    let rest = value.strip_prefix(TODO_TASK_HREF)?;
    let (list, id) = rest.split_once('/')?;
    if list.is_empty() || id.is_empty() {
        return None;
    }
    Some((crate::oauth::unpct(list), crate::oauth::unpct(id)))
}

fn path(list: &str, id: Option<&str>) -> String {
    match id {
        Some(id) => format!("/me/todo/lists/{}/tasks/{}", seg(list), seg(id)),
        None => format!("/me/todo/lists/{}/tasks", seg(list)),
    }
}

fn task_path(href: &str) -> Result<String> {
    let (list, id) = href_parts(href).ok_or_else(|| NetError::No(format!("{}: invalid task id", what())))?;
    Ok(path(&list, Some(&id)))
}

fn what() -> &'static str {
    "Microsoft To Do"
}

fn refusal(e: &NetError) -> String {
    match e {
        NetError::No(message) if message.starts_with("HTTP 403") => {
            format!("sign in again to allow Quatrelle to sync Microsoft To Do tasks ({message})")
        }
        _ => format!("{}: {e}", what()),
    }
}

/// A To Do list as read: its raw Graph id, and its id here (`""` for the default one, the
/// account's own list; `graph:todo:<id>` for another), its name.
pub(super) struct ToDoList {
    pub(super) raw: String,
    pub(super) id: String,
    pub(super) name: String,
    /// Someone else's (not owned by the account): shown, never renamed or deleted from here.
    pub(super) foreign: bool,
}

/// A To Do list as Graph gives it, if it's one here. The default list is the account's own (`""`);
/// the Flagged email list isn't one (its tasks are the flagged messages, listed from the mail).
fn list_of(v: &Value, default: bool) -> Option<ToDoList> {
    let raw = s(v, "id");
    if raw.is_empty() || raw.len() > ID_MAX || s(v, "wellknownListName").eq_ignore_ascii_case("flaggedEmails") {
        return None;
    }
    let name = plain_name(&s(v, "displayName")).chars().take(TASK_LIST_NAME_CHARS).collect();
    let foreign = !v.get("isOwner").and_then(Value::as_bool).unwrap_or(true);
    let id = if default { String::new() } else { format!("{TODO_TASK_LIST}{raw}") };
    Some(ToDoList { raw, id, name, foreign })
}

/// The changes to task lists made here, done on To Do now: those done, or refused for good
/// (said in the errors), no longer waiting; one it couldn't be asked about waits for the next sync.
fn apply_changes(c: &Client, pim: &Pim, out: &mut DavSync) {
    for change in &pim.task_list_changes {
        let r = match change {
            TaskListChange::Create { name } => c.post("/me/todo/lists", &json!({"displayName": name})),
            TaskListChange::Rename { list, name } => match todo_task_list(list) {
                Some(id) => match serde_json::to_vec(&json!({"displayName": name})) {
                    Ok(b) => crate::graph::gone_on_404(c.send_raw("PATCH", &format!("/me/todo/lists/{}", seg(id)), "application/json", b)),
                    Err(e) => Err(NetError::Protocol(e.to_string())),
                },
                // Not a To Do list: nothing to ask the server about, said once and done.
                None => Err(NetError::No(format!("{}: not a Microsoft To Do list: {list}", what()))),
            },
            TaskListChange::Delete { list } => match todo_task_list(list) {
                Some(id) => c.delete_item(&format!("/me/todo/lists/{}", seg(id))),
                None => Err(NetError::No(format!("{}: not a Microsoft To Do list: {list}", what()))),
            },
        };
        match r {
            Ok(_) => out.task_list_changes_done.push(change.clone()),
            // Refused for good (a 400, a 403, gone on the server): said once, out of the queue —
            // a change that stayed would be asked again at every sync, and a refused deletion would
            // keep its list hidden here for ever.
            Err(e @ NetError::No(_)) => {
                out.errors.push(refusal(&e));
                out.task_list_changes_done.push(change.clone());
            }
            Err(e) if crate::gone(&e) => out.task_list_changes_done.push(change.clone()),
            Err(e) => out.errors.push(refusal(&e)),
        }
    }
}

/// The lists, To Do's own Tasks list first: it's the default one, where a task made here goes
/// unless another list is chosen. A missing Tasks permission is reported with the rest of the PIM
/// sync left intact, so mail, calendars and contacts still sync (`None`: the lists aren't read,
/// those kept stay).
pub(super) fn lists(c: &Client, pim: &Pim, out: &mut DavSync) -> Option<Vec<ToDoList>> {
    apply_changes(c, pim, out);
    match c.all_whole(&format!("/me/todo/lists{TOP}"), MAX_LISTS) {
        Ok(Some(mut values)) => {
            values.sort_by_key(|v| !s(v, "wellknownListName").eq_ignore_ascii_case("defaultList"));
            let default =
                values.first().filter(|v| s(v, "wellknownListName").eq_ignore_ascii_case("defaultList")).map(|v| s(v, "id")).unwrap_or_default();
            let mut out_lists = Vec::new();
            for v in &values {
                if let Some(l) = list_of(v, s(v, "id") == default) {
                    out_lists.push(l);
                }
            }
            Some(out_lists)
        }
        Ok(None) => {
            out.errors.push(format!(
                "{}: more than {MAX_LISTS} lists, or more than {MAX_PAGES} pages, so tasks aren't synced",
                what(),
                MAX_PAGES = crate::graph::MAX_PAGES
            ));
            None
        }
        Err(e) => {
            out.errors.push(refusal(&e));
            None
        }
    }
}

/// Delete a To Do task; one already gone on the server counts as done.
pub(super) fn push_deletions(c: &Client, pim: &Pim, out: &mut DavSync) {
    for item in pim.deleted.iter().filter(|item| is_todo_task(&item.href)) {
        let r = task_path(&item.href).and_then(|path| c.delete_item(&path));
        match r {
            Ok(_) => out.deleted.push(item.href.clone()),
            Err(e) if crate::gone(&e) => out.deleted.push(item.href.clone()),
            Err(e) => out.errors.push(refusal(&e)),
        }
    }
}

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
fn moment(v: Option<&Value>) -> Option<i64> {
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
fn status_code(value: TaskStatus) -> &'static str {
    match value {
        TaskStatus::NotStarted => "notStarted",
        TaskStatus::InProgress => "inProgress",
        TaskStatus::Completed => "completed",
        TaskStatus::WaitingOnOthers => "waitingOnOthers",
        TaskStatus::Deferred => "deferred",
    }
}

/// An importance as To Do names it.
fn importance_name(value: i8) -> &'static str {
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
fn task_of(v: &Value, list: &str, location: &str, uid: Option<&str>) -> Option<StoredTask> {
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

fn recurrence_keeps(rule: &str, converted: &Value) -> bool {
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

fn recurrence_of_task(rule: &str, start: i64) -> Option<Value> {
    let converted = recurrence_of(rule, start)?;
    recurrence_keeps(rule, &converted).then_some(converted)
}

/// A Quatrelle task as Graph's write shape (`patch`: the task has an item, so fields it hasn't
/// are taken off it; `full`: the read didn't cut anything — a partial task's body, categories
/// and recurrence are left out, so a write doesn't send back a truncated copy).
fn task_json(task: &Task, patch: bool, full: bool) -> Result<Value> {
    let html = task.notes.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>");
    let mut value = json!({
        "title": task.subject,
        "importance": importance_name(task.importance),
        "status": status_code(task.status),
        "isReminderOn": task.reminder.is_some(),
    });
    if full {
        value["body"] = json!({"contentType": "html", "content": html});
        value["categories"] = json!(task.categories);
    }
    // Days go back as their UTC midnight; a reminder as the moment it comes.
    let day_json = |at: Option<i64>| at.map(|d| date_time(d.saturating_mul(86_400))).unwrap_or(Value::Null);
    let moment_json = |at: Option<i64>| at.map(date_time).unwrap_or(Value::Null);
    if task.start.is_some() || patch {
        value["startDateTime"] = day_json(task.start);
    }
    if task.due.is_some() || patch {
        value["dueDateTime"] = day_json(task.due);
    }
    if task.reminder.is_some() || patch {
        value["reminderDateTime"] = moment_json(task.reminder);
    }
    if task.completed.is_some() || patch {
        value["completedDateTime"] = day_json(task.completed);
    }
    // A repeat rule is sent when it's set here; taken off (null) only on a full read — a rule
    // the read couldn't make out never clears the server's.
    if task.rrule.is_some() || (patch && full) {
        let at = task.due.or(task.start).map(|d| d.saturating_mul(86_400)).unwrap_or(task.modified);
        value["recurrence"] = match task.rrule.as_deref() {
            Some(rule) => {
                recurrence_of_task(rule, at).ok_or_else(|| NetError::No(format!("Microsoft To Do can't keep this task's repeat rule: {rule}")))?
            }
            None => Value::Null,
        };
    }
    Ok(value)
}

/// Tasks changed here, into their To Do lists: one in the account's own list goes to To Do's
/// default one. A task moved here to another list is moved on the server (POST into the new
/// list, then DELETE from the old one, only if the POST went through): if the DELETE fails the
/// task stays in both, said so — never lost.
pub(super) fn push(c: &Client, pim: &Pim, lists: &[ToDoList], out: &mut DavSync) {
    let raw_of = |list: &str| -> Option<String> {
        if let Some(l) = lists.iter().find(|l| l.id == list) {
            return Some(l.raw.clone());
        }
        // The account's own list: To Do's default one. None when To Do has no default list: no
        // POST to `/me/todo/lists//tasks` then, said once below.
        list.is_empty().then(|| lists.iter().find(|l| l.id.is_empty()).map(|l| l.raw.clone())).flatten()
    };
    let mut no_default_said = false;
    for stored in pim.tasks.iter().filter(|t| t.dirty || pim.task_moves.contains_key(&t.href)) {
        let Some(raw) = raw_of(&stored.list) else {
            if stored.list.is_empty() && !no_default_said {
                no_default_said = true;
                out.errors.push(format!("{}: no default list, so its tasks aren't synced", what()));
            }
            continue;
        };
        let body = match task_json(&stored.task, !stored.href.is_empty(), !stored.partial) {
            Ok(body) => body,
            Err(e) => {
                out.errors.push(format!("{}: {e}", stored.task.subject));
                continue;
            }
        };
        // Moved here to another list: made in the new one on the server, then deleted from the
        // old — only if the POST went through, and a failed DELETE leaves it in both, said so.
        if !stored.href.is_empty()
            && let Some(there) = pim.task_moves.get(&stored.href)
            && *there != stored.list
        {
            if raw_of(there).is_none() {
                continue;
            };
            let old_list = href_parts(&stored.href).map(|(l, _)| l).unwrap_or_default();
            match c.post(&path(&raw, None), &body) {
                Ok(value) => {
                    let id = s(&value, "id");
                    if id.is_empty() || id.len() > ID_MAX {
                        out.errors.push(format!("{}: Microsoft To Do made a task without an id", stored.task.subject));
                        continue;
                    }
                    if let Ok(old_path) = task_path(&stored.href) {
                        match c.delete_item(&old_path) {
                            Ok(_) => {}
                            Err(e) if crate::gone(&e) => {}
                            Err(e) => out.errors.push(format!(
                                "{}: moved to {}, and kept in {} too: {}",
                                stored.task.subject,
                                stored.list,
                                old_list,
                                refusal(&e)
                            )),
                        }
                    }
                    out.pushed_tasks.push(StoredTask {
                        href: href(&raw, &id),
                        etag: s(&value, "@odata.etag"),
                        list: stored.list.clone(),
                        dirty: false,
                        ..stored.clone()
                    });
                }
                Err(e) => out.errors.push(format!("{}: {}", stored.task.subject, refusal(&e))),
            }
            continue;
        }
        let previous = if stored.href.is_empty() { None } else { href_parts(&stored.href) };
        let changed = if stored.href.is_empty() {
            c.post(&path(&raw, None), &body)
        } else {
            match task_path(&stored.href) {
                // A 404 on a PATCH says the task is gone on the server: `Gone`, not an error
                // repeated at every sync.
                Ok(p) => match serde_json::to_vec(&body) {
                    Ok(b) => crate::graph::gone_on_404(c.send_raw("PATCH", &p, "application/json", b)),
                    Err(e) => Err(NetError::Protocol(e.to_string())),
                },
                Err(e) => Err(e),
            }
        };
        match changed {
            Ok(value) => {
                let id = s(&value, "id");
                let old_id = previous.as_ref().map_or("", |(_, id)| id.as_str());
                if id.is_empty() && old_id.is_empty() {
                    out.errors.push(format!("{}: Microsoft To Do made a task without an id", stored.task.subject));
                    continue;
                }
                let id = if id.is_empty() { old_id.to_string() } else { id };
                out.pushed_tasks.push(StoredTask {
                    href: href(&raw, &id),
                    etag: s(&value, "@odata.etag"),
                    list: stored.list.clone(),
                    dirty: false,
                    ..stored.clone()
                });
            }
            Err(e) if crate::gone(&e) => out.gone_tasks.push(stored.href.clone()),
            Err(e) => out.errors.push(format!("{}: {}", stored.task.subject, refusal(&e))),
        }
    }
}

/// Every list's tasks, read again — all of them or none: one list over its bound, or whose pages
/// leave the account's server, is refused and the whole read is left out, so nothing kept is
/// taken for deleted.
pub(super) fn read(c: &Client, pim: &Pim, lists: &[ToDoList], out: &mut DavSync) {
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

/// For the fuzz target: a `todoTask` as Quatrelle's task.
#[doc(hidden)]
pub fn task_of_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = task_of(&v, "TL", "graph-task:TL/x", None);
    }
}

/// For the fuzz target: a To Do list as Graph gives it.
#[doc(hidden)]
pub fn list_of_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = list_of(&v, true);
        let _ = list_of(&v, false);
    }
}

/// For the fuzz target: a `dateTimeTimeZone` as To Do gives it.
#[doc(hidden)]
pub fn moment_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data) {
        let _ = moment(Some(&v));
    }
}

/// For the fuzz target: whether a converted rule keeps the one as written (`{"rule": …, "converted": …}`).
#[doc(hidden)]
pub fn recurrence_keeps_fuzz(data: &[u8]) {
    if let Ok(v) = serde_json::from_slice::<Value>(data)
        && let (Some(rule), Some(converted)) = (v.get("rule").and_then(Value::as_str), v.get("converted"))
    {
        let _ = recurrence_keeps(rule, converted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listing is read to its last page, and one with more than it may hold isn't taken as
    /// whole: before, the first `max` came in as if they were all, and the tasks past the cap
    /// were taken out of their list here.
    #[test]
    fn a_listing_is_whole_or_none() {
        let mut d = crate::fakes::fake_graph::Data::default();
        d.folder("Inbox", None, Some("inbox"));
        d.task_lists.push(("TL".into(), "Tasks".into()));
        for n in 0..5 {
            d.tasks.push(json!({"id": format!("T{n}"), "list": "TL", "title": "x", "status": "notStarted", "importance": "normal"}));
        }
        let server = crate::fakes::fake_graph::serve(d);
        let c = Client::connect(&server.base, crate::fakes::fake_graph::TOKEN).unwrap();
        assert_eq!(c.all_whole(&path("TL", None), 5).unwrap().map(|v| v.len()), Some(5), "three pages of two");
        assert!(c.all_whole(&path("TL", None), 4).unwrap().is_none(), "over the bound: refused, not truncated");
    }

    #[test]
    fn task_rules_keep_every_constraint() {
        let task = Task { uid: "t".into(), rrule: Some("FREQ=DAILY;BYDAY=MO".into()), ..Default::default() };
        assert!(task_json(&task, false, true).is_err());
        let daily = Task { rrule: Some("FREQ=DAILY".into()), ..task };
        assert!(task_json(&daily, false, true).is_ok());
        // The same rule written another way is kept: an end as Quatrelle's repeat writes it (the
        // day alone), a number with a nought before it, a list's days in another order.
        let due = Some(1_792_000_000 / 86_400);
        for kept in ["FREQ=WEEKLY;BYDAY=MO;UNTIL=20271231", "FREQ=WEEKLY;BYDAY=MO;INTERVAL=02", "FREQ=WEEKLY;BYDAY=WE,MO", "FREQ=DAILY;COUNT=05"] {
            let t = Task { rrule: Some(kept.into()), due, ..daily.clone() };
            assert!(task_json(&t, false, true).is_ok(), "{kept}");
        }
        for lost in ["FREQ=WEEKLY;BYDAY=MO;BYHOUR=9", "FREQ=MONTHLY;BYMONTHDAY=1,15"] {
            let t = Task { rrule: Some(lost.into()), due, ..daily.clone() };
            assert!(task_json(&t, false, true).is_err(), "{lost}");
        }
        let padded = Task { rrule: Some("FREQ=WEEKLY;BYDAY=MO;INTERVAL=02".into()), ..daily };
        assert!(task_json(&padded, false, true).is_ok());
    }

    /// A list as Graph gives it: the default one is the account's own, Flagged email isn't a
    /// list, another is `graph:todo:<id>`.
    #[test]
    fn lists_are_whose_they_are() {
        let default = list_of(&json!({"id": "TL-T", "displayName": "Tasks", "wellknownListName": "defaultList"}), true).unwrap();
        assert_eq!((default.raw.as_str(), default.id.as_str(), default.name.as_str()), ("TL-T", "", "Tasks"));
        let other = list_of(&json!({"id": "TL-G", "displayName": "Groceries", "wellknownListName": "none"}), false).unwrap();
        assert_eq!((other.raw.as_str(), other.id.as_str()), ("TL-G", "graph:todo:TL-G"));
        assert!(list_of(&json!({"id": "TL-F", "wellknownListName": "flaggedEmails"}), false).is_none());
        assert!(list_of(&json!({"displayName": "No id"}), false).is_none());
        // A list shared with the account (not owned by it) is foreign; its name is on one line;
        // an id past the bound names nothing.
        let shared = list_of(&json!({"id": "TL-S", "displayName": "Shared\nlist", "isOwner": false}), false).unwrap();
        assert!(shared.foreign && shared.name == "Shared list", "{:?}", shared.name);
        assert!(list_of(&json!({"id": "x".repeat(ID_MAX + 1), "displayName": "Big"}), false).is_none());
    }

    /// A task the read cut (a `partial` one) never writes its body, categories or a cleared
    /// repeat rule back, so a write doesn't send the server a truncated copy; a rule set here is
    /// sent all the same.
    #[test]
    fn a_partial_task_is_never_written_back_cut() {
        let task = Task { uid: "t".into(), subject: "S".into(), notes: "cut notes".into(), categories: vec!["C".into()], ..Default::default() };
        let partial = task_json(&task, true, false).unwrap();
        assert!(partial.get("body").is_none() && partial.get("categories").is_none(), "{partial}");
        assert!(partial.get("recurrence").is_none(), "a rule the read couldn't make out is never cleared: {partial}");
        let full = task_json(&task, true, true).unwrap();
        assert!(full.get("body").is_some() && full.get("categories").is_some() && full.get("recurrence").is_some(), "{full}");
        let with_rule = Task { rrule: Some("FREQ=DAILY".into()), ..task };
        assert!(task_json(&with_rule, true, false).unwrap().get("recurrence").is_some(), "a rule set here is sent even on a partial task");
    }
}
