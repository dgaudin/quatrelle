// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Outlook's Tasks.

use crate::{TaskChange, parse_local};
use quatrelle_model::pim::TaskStatus;

use super::*;

/// What a task.create or task.update can say, as their params describe it.
macro_rules! fields {
    () => {
        r#""subject"?: string, "notes"?: string, "start"?: "YYYY-MM-DD" | "today"|"tomorrow"|"thisWeek"|"nextWeek" | "none" | null, "due"?: (as "start", or "YYYY-MM-DDTHH:MM" to say a time too, where the server keeps one), "status"?: "NotStarted"|"InProgress"|"Completed"|"WaitingOnOthers"|"Deferred", "percent"?: 0-100, "importance"?: "high"|"normal"|"low", "reminder"?: "YYYY-MM-DD[THH:MM]" (8:00 when no time) | null, "categories"?: [string] | "Work, Clients", "private"?: bool, "repeat"?: string (an RFC 5545 rule by days, weeks, months or years: "FREQ=WEEKLY;BYDAY=MO") | null (no more), "repeatFrom"?: "due"|"done" (counted from the day it was due, or the day it was done; with "repeat"), "parent"?: string (the uid of the task it's a step of, in the same list) | null"#
    };
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("task.lists", "Task lists", "Tasks", |s, _| {
            Ok(json!(
                s.task_lists()
                    .iter()
                    .map(|l| json!({
                        "id": l.id, "name": l.name, "account": l.account, "readOnly": l.read_only,
                        "archive": l.archive, "mailbox": l.mailbox, "list": l.list,
                    }))
                    .collect::<Vec<_>>()
            ))
        })
        .params("(the My Tasks lists: the To-Do List, then each account's own and its other lists, its archive and shared mailboxes)"),
        CommandSpec::new("task.view", "Current View", "Tasks › View", |s, v| {
            let list = p::str(v, "list").unwrap_or("todo").to_string();
            if s.task_list(&list).is_none() {
                return Err(CmdError::Params(format!("no task list `{list}`")));
            }
            if let Some(code) = p::str(v, "view") {
                let view = quatrelle_model::pim::tasks::TaskView::from_code(code)
                    .ok_or_else(|| CmdError::Params(format!("`{code}` isn't a task view")))?;
                s.prefs.task_views.insert(list.clone(), view);
            }
            if let Some(code) = p::str(v, "arrange") {
                let arrange = quatrelle_model::pim::tasks::TaskArrange::from_code(code)
                    .ok_or_else(|| CmdError::Params(format!("`{code}` isn't a task arrangement")))?;
                s.prefs.task_arranges.insert(list.clone(), arrange);
                // A new arrangement starts in its natural order, as the mail's does.
                if v.get("reverse").is_none() {
                    s.prefs.task_reversed.remove(&list);
                }
            }
            match v.get("reverse") {
                None => {}
                Some(Value::Bool(true)) => {
                    s.prefs.task_reversed.insert(list.clone());
                }
                Some(Value::Bool(false)) => {
                    s.prefs.task_reversed.remove(&list);
                }
                Some(_) => return Err(CmdError::Params("`reverse` is true or false".into())),
            }
            let (view, arrange) = s.task_view(&list);
            Ok(json!({"list": list, "view": view.code(), "arrange": arrange.code(), "reverse": s.task_reversed(&list)}))
        })
        .params(r#"{"list"?: string (a task.lists id; default the To-Do List), "view"?: "simple"|"detailed"|"active"|"completed"|"next7"|"overdue"|"prioritized", "arrange"?: "due"|"start"|"importance"|"categories"|"folder"|"type" (a new one starts in its natural order), "reverse"?: bool (the other way round)}"#),
        CommandSpec::new("task.list", "Tasks", "Tasks", |s, v| {
            let list = p::str(v, "list").unwrap_or("todo");
            if s.task_list(list).is_none() {
                return Err(CmdError::Params(format!("no task list `{list}`")));
            }
            let tasks: Vec<Value> = s
                .todo_for(list, p::str(v, "query").unwrap_or(""), p::bool(v, "completed").unwrap_or(false))
                .iter()
                .filter_map(|r| r.task())
                .map(task_json)
                .collect();
            Ok(json!({"tasks": tasks, "list": list}))
        })
        .params(
            r#"{"query"?: string, "completed"?: bool (the completed ones too), "list"?: string (a task.lists id; default the To-Do List's tasks)}"#,
        ),
        CommandSpec::new("task.create", "New task", "Tasks", |s, v| {
            let mut change = change_of(v, &s.clock)?;
            change.message = match v.get("message") {
                None | Some(Value::Null) => None,
                Some(Value::String(id)) => Some(id.clone()),
                Some(_) => return Err(CmdError::Params("`message` is the Message-ID of the message it's made from".into())),
            };
            let (account, own) = match p::str(v, "list") {
                Some(id) => {
                    let list = s.task_list(id).ok_or_else(|| CmdError::Params(format!("no task list `{id}`")))?;
                    if list.read_only {
                        let why = if list.archive { crate::ARCHIVE_READ_ONLY } else { crate::LIST_READ_ONLY };
                        return Err(CmdError::Disabled(why.into()));
                    }
                    // The To-Do List gathers every account's: where a new task goes with none named.
                    if list.id == "todo" {
                        let account = s.pim_account(p::str(v, "account"))?;
                        let own = s.default_task_list(&account);
                        return s.create_task(Some(&account), &own, change);
                    }
                    // A shared mailbox's list: its tasks aren't kept in the account's own.
                    if list.mailbox.is_some() {
                        return Err(CmdError::Disabled(
                            "that list is a shared mailbox's: a task made there isn't kept in it yet".into(),
                        ));
                    }
                    (list.account, list.list.unwrap_or_default())
                }
                // A step goes where its task is; any other, to the account's list for new tasks.
                None => match change.parent.as_deref().filter(|p| !p.is_empty()).and_then(|p| s.task_ref(p)) {
                    Some(t) => (Some(t.account.to_string()), t.list.to_string()),
                    None => {
                        let account = s.pim_account(p::str(v, "account"))?;
                        let list = s.default_task_list(&account);
                        (Some(account), list)
                    }
                },
            };
            s.create_task(account.as_deref(), &own, change)
        })
        .key("Mod+Shift+K")
        .params(concat!(
            r#"{"subject": string, "#,
            fields!(),
            r#", "account"?: string, "list"?: string (a task.lists id; its account gets it), "message"?: string (the Message-ID of the message it's made from: kept as its link, except in an Exchange account)}"#
        )),
        CommandSpec::new("task.update", "Edit task", "Tasks", |s, v| {
            let change = change_of(v, &s.clock)?;
            s.update_task(p::req_str(v, "uid")?, change)
        })
        .params(concat!(r#"{"uid": string, "#, fields!(), "}")),
        CommandSpec::new("task.complete", "Mark complete", "Tasks", |s, v| {
            s.complete_task(p::req_str(v, "uid")?, p::bool(v, "done").unwrap_or(true))
        })
        .params(r#"{"uid": string, "done"?: bool (false: not complete again; default true)} (a task that repeats goes on to its next occurrence, a copy of this one left complete: "done" is the copy's uid, "next" the day)"#),
        CommandSpec::new("task.skip", "Skip occurrence", "Tasks", |s, v| s.skip_task(p::req_str(v, "uid")?))
            .params(r#"{"uid": string} (a task that repeats goes on to its next occurrence, this one neither done nor kept)"#),
        CommandSpec::new("task.delete", "Delete task", "Tasks", |s, v| s.delete_task(p::req_str(v, "uid")?)).params(r#"{"uid": string}"#).asks(),
        CommandSpec::new("task.move", "Move task", "Tasks › Home › Actions", |s, v| s.move_task(p::req_str(v, "uid")?, p::req_str(v, "list")?))
            .params(r#"{"uid": string, "list": string (a task.lists id: an account's own list or one of its others)} (where its server keeps it, or to another account, the task gets a uid of its own)"#),
        CommandSpec::new("task.categorize", "Categorize", "Tasks › Home › Tags", |s, v| {
            let (uid, category, on) = (p::req_str(v, "uid")?, p::req_str(v, "category")?, p::bool(v, "on"));
            // A To-Do List row: a task, or a flagged message by its key.
            if s.task_ref(uid).is_some() { s.categorize_task(uid, category, on) } else { s.categorize_message(uid, category, on) }
        })
        .params(r#"{"uid": string (a task's, or a flagged message's key as the To-Do List names it), "category": string (a message takes one of category.list), "on"?: bool (default: the other way from how it is)}"#),
        CommandSpec::new("task.lines", "Task groups", "Tasks › View", |s, v| {
            let list = p::str(v, "list").unwrap_or("todo").to_string();
            if s.task_list(&list).is_none() {
                return Err(CmdError::Params(format!("no task list `{list}`")));
            }
            let (view, arrange) = s.task_view(&list);
            let rows = s.todo_view(&list, p::str(v, "query").unwrap_or(""), p::bool(v, "completed").unwrap_or(false), view, arrange);
            let lines: Vec<Value> = s
                .task_lines(&list, &rows)
                .into_iter()
                .filter_map(|l| match l {
                    crate::TaskLine::Heading { heading, key, count, folded } => {
                        let text = match heading {
                            crate::TaskHeading::Fixed(w) => w.to_string(),
                            crate::TaskHeading::Category(n) | crate::TaskHeading::Name(n) => n,
                        };
                        Some(json!({"heading": text, "group": key, "count": count, "folded": folded}))
                    }
                    crate::TaskLine::Row(i, depth) => {
                        rows.get(i).map(|r| json!({"uid": r.uid(), "subject": r.subject(), "task": r.task().is_some(), "depth": depth}))
                    }
                })
                .collect();
            Ok(json!({"list": list, "lines": lines}))
        })
        .params(r#"{"list"?: string (a task.lists id; default the To-Do List), "query"?: string, "completed"?: bool (the completed ones too)} (the rows under their headings as the list is arranged, the done ones last; a folded heading's rows left out)"#),
        CommandSpec::new("task.foldGroup", "Collapse group", "Tasks › View", |s, v| {
            let folded = match v.get("folded") {
                None => None,
                Some(Value::Bool(b)) => Some(*b),
                Some(_) => return Err(CmdError::Params("`folded` is true or false".into())),
            };
            s.fold_task_group(p::str(v, "list").unwrap_or("todo"), p::req_str(v, "group")?, folded)
        })
        .params(r#"{"list"?: string (a task.lists id; default the To-Do List), "group": string (a heading's key, as task.lines gives it), "folded"?: bool (default: the other way from how it is)} (kept for the arrangement, between runs)"#),
        CommandSpec::new("task.foldAll", "Collapse all groups", "Tasks › View", |s, v| {
            let folded = match v.get("folded") {
                None => true,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(CmdError::Params("`folded` is true or false".into())),
            };
            s.fold_task_groups(p::str(v, "list").unwrap_or("todo"), folded)
        })
        .params(r#"{"list"?: string (a task.lists id; default the To-Do List), "folded"?: bool (false: expand them all; default true)}"#),
        CommandSpec::new("task.openMessage", "Open the message", "Tasks", |s, v| s.open_task_message(p::req_str(v, "uid")?))
            .params(r#"{"uid": string} (the message the task was made from, found by its Message-ID among those on this computer and opened in its own window; never searched for on a server)"#),
        CommandSpec::new("taskList.create", "New task list", "Tasks › Folder", |s, v| {
            s.create_task_list(p::req_str(v, "account")?, p::req_str(v, "name")?)
        })
        .params(r#"{"account": string, "name": string} (kept here at once, or made on the account's task server — Exchange or Microsoft To Do — at the next sync, which brings it in)"#),
        CommandSpec::new("taskList.rename", "Rename task list", "Tasks › Folder", |s, v| {
            s.rename_task_list(p::req_str(v, "list")?, p::req_str(v, "name")?)
        })
        .params(r#"{"list": string (a task.lists id of one of an account's other lists), "name": string}"#),
        CommandSpec::new("taskList.delete", "Delete task list", "Tasks › Folder", |s, v| s.delete_task_list(p::req_str(v, "list")?))
            .params(r#"{"list": string (a task.lists id of one of an account's other lists)} (its tasks with it; never the account's own list)"#)
            .asks(),
    ]
}

/// A task as the commands give it.
fn task_json(r: &crate::TaskRef) -> Value {
    let t = &r.task;
    let day = |d: Option<i64>| {
        d.map(|d| {
            let (y, m, dd) = quatrelle_model::dates::civil_from_days(d);
            format!("{y:04}-{m:02}-{dd:02}")
        })
    };
    json!({
        "uid": t.uid, "subject": t.subject, "notes": t.notes, "start": day(t.start), "due": day(t.due), "status": t.status.name(),
        "percent": t.percent, "completed": day(t.completed), "importance": t.importance, "reminder": t.reminder,
        "dueTime": t.due_time.filter(|_| t.due.is_some()).map(|m| format!("{:02}:{:02}", m / 60, m % 60)),
        "repeat": t.rrule, "repeatFrom": t.rrule.as_ref().map(|_| if t.after_done { "done" } else { "due" }), "parent": t.parent,
        "categories": t.categories, "private": t.private, "account": r.account, "list": r.list, "message": t.message_id(),
    })
}

/// What the params change (each one absent stays as it is).
pub(super) fn change_of(v: &Value, clock: &quatrelle_model::dates::Clock) -> Result<TaskChange, CmdError> {
    // A day as Follow Up's presets name it too (as a flag's, `mail.flag`), or none.
    let date = |k: &str| -> Result<Option<Option<i64>>, CmdError> {
        match v.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(x)) if x.trim().is_empty() || x.trim().eq_ignore_ascii_case("none") => Ok(Some(None)),
            Some(Value::String(x)) if quatrelle_model::dates::FollowUp::from_code(x).is_some() => {
                Ok(quatrelle_model::dates::FollowUp::from_code(x).map(|f| Some(f.due(clock))))
            }
            Some(Value::String(x)) => match parse_local(x, clock) {
                Some((t, true)) => Ok(Some(Some(t.div_euclid(86_400)))),
                // The time beside the day is `due_time`.
                Some((t, false)) if k == "due" => Ok(Some(Some(clock.local(t).div_euclid(86_400)))),
                _ => Err(CmdError::Params(format!("`{k}` is a day, YYYY-MM-DD, or today, tomorrow, thisWeek, nextWeek or none"))),
            },
            Some(_) => Err(CmdError::Params(format!("`{k}` is a day, YYYY-MM-DD"))),
        }
    };
    let reminder = match v.get("reminder") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(x)) if matches!(x.trim(), "" | "none") => Some(None),
        Some(x) => {
            let text = x.as_str().map(str::trim).map(|t| if t.len() == 10 { format!("{t}T08:00") } else { t.to_string() });
            match text.as_deref().and_then(|t| parse_local(t, clock)).or_else(|| x.as_i64().map(|n| (n, false))) {
                Some((t, false)) => Some(Some(t)),
                _ => return Err(CmdError::Params("`reminder` is YYYY-MM-DDTHH:MM, or null for none".into())),
            }
        }
    };
    let status = match p::str(v, "status") {
        Some(x) => Some(TaskStatus::named(x).ok_or_else(|| CmdError::Params(format!("`{x}` is not a task status")))?),
        None => None,
    };
    let percent = match v.get("percent") {
        Some(x) => Some(
            x.as_u64().filter(|n| *n <= 100).and_then(|n| u8::try_from(n).ok()).ok_or_else(|| CmdError::Params("`percent` is 0 to 100".into()))?,
        ),
        None => None,
    };
    let importance = match v.get("importance") {
        None => None,
        Some(x) => Some(match (x.as_str().map(|s| s.trim().to_ascii_lowercase()), x.as_i64()) {
            (Some(s), _) if s == "high" => 1,
            (Some(s), _) if s == "low" => -1,
            (Some(s), _) if s == "normal" => 0,
            (_, Some(n)) if (-1..=1).contains(&n) => i8::try_from(n).unwrap_or(0),
            _ => return Err(CmdError::Params("`importance` is high, normal or low".into())),
        }),
    };
    let due = date("due")?;
    let due_time = match v.get("due").and_then(Value::as_str).and_then(|x| parse_local(x, clock)) {
        Some((t, false)) => Some(u16::try_from(clock.local(t).rem_euclid(86_400) / 60).ok()),
        _ => None,
    };
    let after_done = match v.get("repeatFrom") {
        None | Some(Value::Null) => false,
        Some(x) => match x.as_str() {
            Some("done") => true,
            Some("due") => false,
            _ => return Err(CmdError::Params("`repeatFrom` is due or done".into())),
        },
    };
    let repeat = match v.get("repeat") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(Value::String(rule)) if rule.trim().is_empty() || rule.trim().eq_ignore_ascii_case("none") => Some(None),
        Some(Value::String(rule)) => {
            let rule = rule.trim().trim_start_matches("RRULE:").to_string();
            if !quatrelle_model::pim::tasks::repeat::followed(&rule) {
                return Err(CmdError::Params("`repeat` is a rule by days, weeks, months or years: FREQ=WEEKLY;BYDAY=MO".into()));
            }
            Some(Some((rule, after_done)))
        }
        Some(_) => return Err(CmdError::Params("`repeat` is a rule: FREQ=WEEKLY;BYDAY=MO, or null".into())),
    };
    let parent = match v.get("parent") {
        None => None,
        Some(Value::Null) => Some(String::new()),
        Some(Value::String(uid)) => Some(uid.trim().to_string()),
        Some(_) => return Err(CmdError::Params("`parent` is a task's uid, or null".into())),
    };
    Ok(TaskChange {
        subject: p::str(v, "subject").map(str::to_string),
        notes: p::str(v, "notes").map(str::to_string),
        start: date("start")?,
        due,
        due_time,
        repeat,
        parent,
        status,
        percent,
        importance,
        reminder,
        categories: super::pim::categories(v),
        private: p::bool(v, "private"),
        // Only a new task is made from a message (task.create).
        message: None,
    })
}
