// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Writing tasks to To Do: the write shape, the pushes, the moves between lists, the deletions.

use super::reading::{has_parts_unread, importance_name, recurrence_of_task, status_code};
use super::*;
use quatrelle_model::pim::tasks::{CH_REMINDER, CH_STATUS};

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

/// A Quatrelle task as Graph's write shape. On a create (`patch` false) every field goes; on a
/// PATCH only the fields changed here since the read (`changed`, bits of `CH_SUBJECT` and the
/// rest), so a change made elsewhere (a phone) to another field isn't overwritten. A field the
/// read cut (`cut`) is never sent back, so a write doesn't send the server a truncated copy.
pub(crate) fn task_json(task: &Task, patch: bool, changed: u32, cut: quatrelle_model::pim::tasks::TaskCut) -> Result<Value> {
    use quatrelle_model::pim::tasks::{CH_CATEGORIES, CH_DUE, CH_IMPORTANCE, CH_NOTES, CH_REMINDER, CH_REPEAT, CH_START, CH_STATUS, CH_SUBJECT};
    // On a PATCH, only the fields changed here; on a create, all of them.
    let send = |bit: u32| !patch || changed & bit != 0;
    // Days go back as their UTC midnight; a reminder as the moment it comes. On a create a date
    // that isn't set isn't sent; on a PATCH a changed one is, as null when it was taken off.
    let day_json = |at: Option<i64>| at.map(|d| date_time(d.saturating_mul(86_400))).unwrap_or(Value::Null);
    let moment_json = |at: Option<i64>| at.map(date_time).unwrap_or(Value::Null);
    let mut value = Value::Object(serde_json::Map::new());
    if send(CH_SUBJECT) {
        value["title"] = json!(task.subject);
    }
    if send(CH_IMPORTANCE) {
        value["importance"] = json!(importance_name(task.importance));
    }
    if send(CH_STATUS) {
        value["status"] = json!(status_code(task.status));
        value["completedDateTime"] = day_json(task.completed);
    }
    if send(CH_REMINDER) {
        value["isReminderOn"] = json!(task.reminder.is_some());
        value["reminderDateTime"] = moment_json(task.reminder);
    }
    if send(CH_START) && (patch || task.start.is_some()) {
        value["startDateTime"] = day_json(task.start);
    }
    if send(CH_DUE) && (patch || task.due.is_some()) {
        value["dueDateTime"] = day_json(task.due);
    }
    // A cut field is never written back: the server's copy is longer than what was read.
    if send(CH_NOTES) && !cut.notes {
        let html = task.notes.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>");
        value["body"] = json!({"contentType": "html", "content": html});
    }
    if send(CH_CATEGORIES) && !cut.categories {
        value["categories"] = json!(task.categories);
    }
    // A repeat rule goes with a create (a move copies it too), and when it was changed here; one
    // the read couldn't make out never clears the server's.
    if patch && changed & CH_REPEAT != 0 && !cut.recurrence && task.rrule.is_none() {
        value["recurrence"] = Value::Null;
    }
    if send(CH_REPEAT)
        && !cut.recurrence
        && let Some(rule) = &task.rrule
    {
        // It has no pattern that counts from the day a task was done.
        if task.after_done {
            return Err(NetError::No("Microsoft To Do can't repeat a task from the day it was done".into()));
        }
        let at = task.due.or(task.start).map(|d| d.saturating_mul(86_400)).unwrap_or(task.modified);
        value["recurrence"] =
            recurrence_of_task(rule, at).ok_or_else(|| NetError::No(format!("Microsoft To Do can't keep this task's repeat rule: {rule}")))?;
    }
    Ok(value)
}

/// Whether a task on To Do that repeats was marked complete here.
fn completes(t: &StoredTask) -> bool {
    !t.href.is_empty() && t.changed & CH_STATUS != 0 && t.task.is_complete() && t.task.rrule.is_some()
}

/// What a task moved to another list is made of there: the server's copy `now` (the fields a
/// new task takes, as To Do has them), with `here` (the fields changed here) on top.
fn moved_copy(now: &Value, here: &Value) -> Value {
    const KEPT: [&str; 11] = [
        "title",
        "body",
        "importance",
        "status",
        "completedDateTime",
        "isReminderOn",
        "reminderDateTime",
        "startDateTime",
        "dueDateTime",
        "categories",
        "recurrence",
    ];
    let mut out = serde_json::Map::new();
    for key in KEPT {
        if let Some(v) = now.get(key).filter(|v| !v.is_null()) {
            out.insert(key.to_string(), v.clone());
        }
    }
    for (key, v) in here.as_object().into_iter().flatten() {
        if v.is_null() {
            out.remove(key);
        } else {
            out.insert(key.clone(), v.clone());
        }
    }
    Value::Object(out)
}

/// A list's name for the messages: never its id, which tells the reader nothing.
fn list_name(lists: &[ToDoList], list: &str, raw: &str) -> String {
    lists.iter().find(|l| l.id == list || l.raw == raw).map(|l| l.name.clone()).unwrap_or_else(|| "another list".to_string())
}

/// Tasks changed here, into their To Do lists: one in the account's own list goes to To Do's
/// default one. A task moved here to another list is moved on the server — but only when its
/// server copy is whole (nothing cut or unread): made in the new list (POST), then deleted from
/// the old one, and only if the POST went through and the copy was complete; if the DELETE fails
/// the task stays in both, said so — never lost. When the old list isn't on To Do any more
/// (deleted here after the move, or on another device) the copy here is all there is: made in
/// the new list even when the read cut it, said so then.
pub(crate) fn push(c: &Client, pim: &Pim, lists: &[ToDoList], out: &mut DavSync) {
    let raw_of = |list: &str| -> Option<String> {
        if let Some(l) = lists.iter().find(|l| l.id == list) {
            return Some(l.raw.clone());
        }
        // The account's own list: To Do's default one. None when To Do has no default list: no
        // POST to `/me/todo/lists//tasks` then, said once below.
        list.is_empty().then(|| lists.iter().find(|l| l.id.is_empty()).map(|l| l.raw.clone())).flatten()
    };
    let name_of = |list: &str, raw: &str| list_name(lists, list, raw);
    let mut no_default_said = false;
    for stored in pim.tasks.iter().filter(|t| t.dirty || pim.task_moves.contains_key(&t.href)) {
        let Some(raw) = raw_of(&stored.list) else {
            if stored.list.is_empty() && !no_default_said {
                no_default_said = true;
                out.errors.push(format!("{}: no default list, so its tasks aren't synced", what()));
            }
            continue;
        };
        // One that repeats, marked complete here: To Do makes the next (a supposition: its
        // documentation doesn't say who does). Done already, or on another day, it was elsewhere,
        // and marking it complete would do the next one as well.
        let mut done_elsewhere = None;
        if completes(stored)
            && let Some(was) = &stored.was
        {
            match task_path(&stored.href).and_then(|p| c.get_item(&p)) {
                Ok(now) => {
                    let there = super::reading::task_of(&now, &raw, &stored.list, None).map(|t| t.task);
                    if there.is_some_and(|t| t.is_complete() || t.first_day() != was.first_day()) {
                        done_elsewhere = Some(StoredTask { changed: stored.changed & !(CH_STATUS | CH_REMINDER), ..stored.clone() });
                    }
                }
                Err(e) if crate::gone(&e) => {
                    out.gone_tasks.push(stored.href.clone());
                    continue;
                }
                Err(e) => {
                    out.errors.push(format!("{}: {}", stored.task.subject, refusal(&e)));
                    continue;
                }
            }
        }
        let stored = done_elsewhere.as_ref().unwrap_or(stored);
        // Moved here to another list? Then the write is a full create in the new one, not a PATCH.
        let moving = !stored.href.is_empty() && pim.task_moves.get(&stored.href).is_some_and(|there| *there != stored.list);
        let body = match task_json(&stored.task, !stored.href.is_empty() && !moving, stored.changed, stored.cut) {
            Ok(body) => body,
            Err(e) => {
                out.errors.push(format!("{}: {e}", stored.task.subject));
                continue;
            }
        };
        // Moved here to another list: made in the new one on the server, then deleted from the
        // old — only if the copy is complete (nothing cut or unread) and the POST went through;
        // a failed DELETE leaves it in both, said so.
        if moving {
            let Some(there) = pim.task_moves.get(&stored.href) else { continue };
            // The old list as To Do names it: from the lists read, else (gone since, or past the
            // lists read) from the task's own item.
            let listed = raw_of(there);
            let Some(old_raw) = listed.clone().or_else(|| href_parts(&stored.href).map(|(list, _)| list)) else { continue };
            let cut = !stored.cut.is_empty();
            if cut && listed.is_some() {
                out.errors.push(format!(
                    "{}: not moved from {} to {}: the read cut it or didn't read all of it",
                    stored.task.subject,
                    name_of(there, &old_raw),
                    name_of(&stored.list, &raw)
                ));
                continue;
            }
            // The server's copy as it is now: what goes to the new list is that copy, with the
            // fields changed here on top — a change made there since the read (a phone) isn't
            // lost to the copy here, nor its notes' formatting. One that has steps, files or
            // links since isn't moved: Quatrelle doesn't read them, the copy would lose them.
            let body = if listed.is_some() && !cut {
                match task_path(&stored.href).and_then(|old| c.get_item(&format!("{old}?$expand=checklistItems,linkedResources"))) {
                    Ok(now) if has_parts_unread(&now) => {
                        out.errors.push(format!(
                            "{}: not moved from {} to {}: it has steps, files or links on Microsoft To Do; move it there",
                            stored.task.subject,
                            name_of(there, &old_raw),
                            name_of(&stored.list, &raw)
                        ));
                        continue;
                    }
                    Ok(now) => match task_json(&stored.task, true, stored.changed, stored.cut) {
                        Ok(here) => moved_copy(&now, &here),
                        Err(e) => {
                            out.errors.push(format!("{}: {e}", stored.task.subject));
                            continue;
                        }
                    },
                    // Deleted there since: the copy here is all there is.
                    Err(e) if crate::gone(&e) => body,
                    Err(e) => {
                        out.errors.push(refusal(&e));
                        continue;
                    }
                }
            } else {
                body
            };
            match c.post(&path(&raw, None), &body) {
                Ok(value) => {
                    let id = s(&value, "id");
                    if id.is_empty() || id.len() > ID_MAX {
                        out.errors.push(format!("{}: Microsoft To Do made a task without a usable id", stored.task.subject));
                        continue;
                    }
                    if cut {
                        // Not the whole task, so never deleted from where it was: kept there if
                        // its list is still on To Do somewhere past those read.
                        out.errors.push(format!(
                            "{}: its list wasn't found on Microsoft To Do: made in {} from the copy here, which the read had cut",
                            stored.task.subject,
                            name_of(&stored.list, &raw)
                        ));
                    } else if let Ok(old_path) = task_path(&stored.href) {
                        match c.delete_item(&old_path) {
                            Ok(_) => {}
                            Err(e) if crate::gone(&e) => {}
                            Err(e) => out.errors.push(format!(
                                "{}: moved to {}, and kept in {} too: {}",
                                stored.task.subject,
                                name_of(&stored.list, &raw),
                                name_of(there, &old_raw),
                                refusal(&e)
                            )),
                        }
                    }
                    out.pushed_tasks.push(StoredTask {
                        href: href(&raw, &id),
                        etag: etag(&value),
                        list: stored.list.clone(),
                        dirty: false,
                        changed: 0,
                        ..stored.clone()
                    });
                }
                // No idempotency key at Graph: an answer that didn't come (the connection closed,
                // a protocol failure) may have made the task — a duplicate can appear.
                Err(e) if matches!(e, NetError::Closed(_) | NetError::Protocol(_)) => out.errors.push(format!(
                    "{}: moved to {}: the answer didn't come, the task may have been made and a duplicate can appear: {e}",
                    stored.task.subject,
                    name_of(&stored.list, &raw)
                )),
                Err(e) => out.errors.push(format!("{}: {}", stored.task.subject, refusal(&e))),
            }
            continue;
        }
        // A PATCH sends only the fields changed here; none changed (the server's copy moved on
        // meanwhile): nothing to send, the server's copy is taken as it is.
        if !stored.href.is_empty() && stored.changed == 0 {
            out.pushed_tasks.push(StoredTask { dirty: false, changed: 0, ..stored.clone() });
            continue;
        }
        let previous = if stored.href.is_empty() { None } else { href_parts(&stored.href) };
        let sent = if stored.href.is_empty() {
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
        match sent {
            Ok(value) => {
                let id = s(&value, "id");
                let old_id = previous.as_ref().map_or("", |(_, id)| id.as_str());
                if id.len() > ID_MAX {
                    out.errors.push(format!("{}: Microsoft To Do answered with an over-long id", stored.task.subject));
                    continue;
                }
                if id.is_empty() && old_id.is_empty() {
                    out.errors.push(format!("{}: Microsoft To Do made a task without an id", stored.task.subject));
                    continue;
                }
                let id = if id.is_empty() { old_id.to_string() } else { id };
                out.pushed_tasks.push(StoredTask {
                    href: href(&raw, &id),
                    etag: etag(&value),
                    list: stored.list.clone(),
                    dirty: false,
                    changed: 0,
                    ..stored.clone()
                });
            }
            Err(e) if crate::gone(&e) => out.gone_tasks.push(stored.href.clone()),
            // No idempotency key at Graph: a create whose answer didn't come may have made the
            // task — a duplicate can appear.
            Err(e) if stored.href.is_empty() && matches!(e, NetError::Closed(_) | NetError::Protocol(_)) => out
                .errors
                .push(format!("{}: the answer didn't come, the task may have been made and a duplicate can appear: {e}", stored.task.subject)),
            Err(e) => out.errors.push(format!("{}: {}", stored.task.subject, refusal(&e))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list not found is named neutrally in a message, never by its id.
    #[test]
    fn a_list_not_found_is_named_without_its_id() {
        let lists = [ToDoList { raw: "RAW1".into(), id: "graph:todo:RAW1".into(), name: "Errands".into(), foreign: false }];
        assert_eq!(list_name(&lists, "graph:todo:RAW1", "RAW1"), "Errands");
        let name = list_name(&lists, "graph:todo:SECRET", "SECRET-RAW");
        assert!(!name.contains("SECRET") && !name.is_empty(), "{name}");
    }
}
