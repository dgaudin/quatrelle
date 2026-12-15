// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft To Do's lists: which of Graph's lists are task lists here, the changes made to them, and the listing itself.

use super::*;

/// A To Do list as read: its raw Graph id, and its id here (`""` for the default one, the
/// account's own list; `graph:todo:<id>` for another), its name.
pub(crate) struct ToDoList {
    pub(crate) raw: String,
    pub(crate) id: String,
    pub(crate) name: String,
    /// Someone else's (not owned by the account): shown, never renamed or deleted from here.
    pub(crate) foreign: bool,
}

/// A To Do list as Graph gives it, if it's one here. The default list is the account's own (`""`);
/// the Flagged email list isn't one (its tasks are the flagged messages, listed from the mail).
pub(crate) fn list_of(v: &Value, default: bool) -> Option<ToDoList> {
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
/// A 403 while the account is signed in without To Do's permission (`without_tasks`: the permission
/// was taken away) keeps the change waiting — the next sign-in may allow it again.
fn apply_changes(c: &Client, pim: &Pim, out: &mut DavSync, without_tasks: bool) {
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
        // A 403 while signed in without To Do's permission: the permission was taken away, the
        // change stays in the queue until a sign-in allows it again.
        if without_tasks && matches!(&r, Err(NetError::No(m)) if m.starts_with("HTTP 403")) {
            if let Err(e) = &r {
                out.errors.push(refusal(e));
            }
            continue;
        }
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
pub(crate) fn lists(c: &Client, pim: &Pim, out: &mut DavSync, without_tasks: bool) -> Option<Vec<ToDoList>> {
    apply_changes(c, pim, out, without_tasks);
    // Past the bound, the first lists are still synced, and the bound is said once (the engine
    // doesn't repeat the same sync error in a session).
    match c.all_capped(&format!("/me/todo/lists{TOP}"), MAX_LISTS) {
        Ok((mut values, over)) => {
            if over {
                out.errors.push(format!("{}: more than {MAX_LISTS} lists: the first {MAX_LISTS} are synced", what()));
            }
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
        Err(e) => {
            out.errors.push(refusal(&e));
            None
        }
    }
}
