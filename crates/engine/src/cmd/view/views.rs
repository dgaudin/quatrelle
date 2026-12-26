// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: saved views (View › Current view in Mail, the Calendar, People and Tasks): the
//! module's views listed, one applied, what's shown saved as a view of the person's own, theirs
//! renamed and deleted, and Quatrelle's view shown reset to how it was made (a view keeps each
//! change made while it's shown, whichever command makes it). Each takes the module (default:
//! the one shown) and, in Tasks, the list (default: the To-Do List).

use crate::session::{ViewModule, ViewRef, quatrelle_views};

use super::*;

/// What every command here takes.
macro_rules! target {
    () => {
        r#""module"?: "mail"|"calendar"|"people"|"tasks" (default: the module shown), "list"?: string (Tasks: a task.lists id; default the To-Do List)"#
    };
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("view.views", "Change view", "View › Current view", |s, v| {
            let (m, list) = target(s, v)?;
            Ok(views_json(s, m, &list))
        })
        .params(concat!("{", target!(), r#"} → {"module", "list"?, "current": {"view": code}|{"name": string}, "changed": bool, "views": [{"view": code (Quatrelle's), "label", "settings", "current"} | {"name": string (yours), "settings", "current"}], "settings": (what's set now)}"#)),
        CommandSpec::new("view.apply", "Apply a view", "View › Current view › Change view", |s, v| {
            let (m, list) = target(s, v)?;
            let r = match (v.get("view"), v.get("name")) {
                (Some(_), None) => ViewRef::Quatrelle(p::req_str(v, "view")?.to_string()),
                (None, Some(_)) => ViewRef::Own(p::req_str(v, "name")?.to_string()),
                _ => {
                    let codes: Vec<&str> = quatrelle_views(m).iter().map(|q| q.code).collect();
                    return Err(CmdError::Params(format!("`view` (one of Quatrelle's: {}) or `name` (one of yours) is required", codes.join(", "))));
                }
            };
            let skipped = s.apply_view(m, &list, &r)?;
            let mut out = views_json(s, m, &list);
            out["skipped"] = json!(skipped);
            Ok(out)
        })
        .params(concat!("{", target!(), r#", "view"?: string (one of Quatrelle's, by its code) | "name"?: string (one of yours)} → as view.views, and "skipped": [the settings of the view this version doesn't know, left as they are]"#)),
        CommandSpec::new("view.saveAs", "Save current view as a new view", "View › Current view › Change view", |s, v| {
            let (m, list) = target(s, v)?;
            let name = p::req_str(v, "name")?;
            let replace = match v.get("replace") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(b)) => *b,
                Some(_) => return Err(CmdError::Params("`replace` is true or false".into())),
            };
            s.save_view(m, &list, name, replace)?;
            Ok(views_json(s, m, &list))
        })
        .params(concat!("{", target!(), r#", "name": string (1 to 64 characters), "replace"?: bool (a view of yours of that name takes what's shown now; default: refused)} → as view.views, the new view shown (saved in a folder with columns of its own: not shown until it's chosen)"#)),
        CommandSpec::new("view.renameView", "Rename a view", "View › Current view › Manage views", |s, v| {
            let (m, list) = target(s, v)?;
            s.rename_view(m, p::req_str(v, "name")?, p::req_str(v, "to")?)?;
            Ok(views_json(s, m, &list))
        })
        .params(concat!("{", target!(), r#", "name": string (one of yours), "to": string (1 to 64 characters, not another of yours)} (Quatrelle's views keep their names)"#)),
        CommandSpec::new("view.deleteView", "Delete a view", "View › Current view › Manage views", |s, v| {
            let (m, list) = target(s, v)?;
            s.delete_view(m, p::req_str(v, "name")?)?;
            Ok(views_json(s, m, &list))
        })
        .params(concat!("{", target!(), r#", "name": string (one of yours)} (Quatrelle's views can't be deleted; where it was shown, Quatrelle's view is shown, as it's kept)"#)),
        CommandSpec::new("view.reset", "Reset view", "View › Current view", |s, v| {
            let (m, list) = target(s, v)?;
            let changed = s.reset_view(m, &list);
            let mut out = views_json(s, m, &list);
            out["reset"] = json!(changed);
            Ok(out)
        })
        .params(concat!("{", target!(), r#"} → as view.views, and "reset": bool (whether Quatrelle's view shown had changed since it was made; yours keep each change, and have nothing to reset)"#)),
    ]
}

/// The module and the task list a command is about: the module named (else the one shown, when
/// it has views), and in Tasks the list named (else the To-Do List), which must exist.
fn target(s: &Session, v: &Value) -> Result<(ViewModule, String), CmdError> {
    let refused = || CmdError::Params("`module` is mail, calendar, people or tasks".into());
    let m = match v.get("module") {
        None | Some(Value::Null) => ViewModule::of(s.module).ok_or_else(refused)?,
        Some(_) => ViewModule::from_code(p::req_str(v, "module")?).ok_or_else(refused)?,
    };
    if m != ViewModule::Tasks {
        return Ok((m, String::new()));
    }
    let list = match v.get("list") {
        None | Some(Value::Null) => "todo",
        Some(_) => p::req_str(v, "list")?,
    };
    if list.len() > 1024 || s.task_list(list).is_none() {
        return Err(CmdError::Params(format!("no task list `{}`", list.chars().take(80).collect::<String>())));
    }
    Ok((m, list.to_string()))
}

/// Module `m`'s views (Tasks: for list `list`), the one shown, and what's set now.
fn views_json(s: &Session, m: ViewModule, list: &str) -> Value {
    let current = s.current_view(m, list);
    let views: Vec<Value> = s
        .views_of(m, list)
        .into_iter()
        .map(|item| {
            let mut v = item.view.to_json();
            if matches!(item.view, ViewRef::Quatrelle(_)) {
                v["label"] = json!(item.label);
            }
            v["settings"] = json!(item.settings);
            v["current"] = json!(item.view.is(&current));
            v
        })
        .collect();
    let mut out = json!({
        "module": m.code(),
        "current": current.to_json(),
        "changed": s.view_changed(m, list),
        "views": views,
        "settings": s.look_now(m, list),
    });
    if m == ViewModule::Tasks {
        out["list"] = json!(list);
    }
    out
}
