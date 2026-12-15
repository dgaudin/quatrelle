// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Writing tasks to To Do: the write shape, the pushes, the moves between lists, the deletions.

use super::reading::{importance_name, recurrence_of_task, status_code};
use super::*;

/// Delete a To Do task; one already gone on the server counts as done.
pub(crate) fn push_deletions(c: &Client, pim: &Pim, out: &mut DavSync) {
    for item in pim.deleted.iter().filter(|item| is_todo_task(&item.href)) {
        let r = task_path(&item.href).and_then(|path| c.delete_item(&path));
        match r {
            Ok(_) => out.deleted.push(item.href.clone()),
            Err(e) if crate::gone(&e) => out.deleted.push(item.href.clone()),
            Err(e) => out.errors.push(refusal(&e)),
        }
    }
}

/// A Quatrelle task as Graph's write shape (`patch`: the task has an item, so fields it hasn't
/// are taken off it; `full`: the read didn't cut anything — a partial task's body, categories
/// and recurrence are left out, so a write doesn't send back a truncated copy).
pub(crate) fn task_json(task: &Task, patch: bool, full: bool) -> Result<Value> {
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
pub(crate) fn push(c: &Client, pim: &Pim, lists: &[ToDoList], out: &mut DavSync) {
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
