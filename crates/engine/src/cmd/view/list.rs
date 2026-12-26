// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: how the message list looks (File › Options › Mail): every other message shaded,
//! the categories by name, a tagged message tinted; the table's columns moved, made
//! wider or narrower, kept for one folder or given to the others.

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("view.stripedList", "Shade every other message", "File › Options › Mail", |s, v| {
            s.prefs.striped_list = p::bool(v, "on").unwrap_or(!s.prefs.striped_list);
            Ok(json!({"on": s.prefs.striped_list}))
        })
        .params(r#"{"on"?: bool (default: the other way)}"#),
        CommandSpec::new("view.categoryNames", "Show category names in the list", "File › Options › Mail", |s, v| {
            s.prefs.category_names = p::bool(v, "on").unwrap_or(!s.prefs.category_names);
            Ok(json!({"on": s.prefs.category_names}))
        })
        .params(r#"{"on"?: bool (default: the other way)}"#),
        CommandSpec::new("view.categoryTint", "Tint messages in their category's colour", "File › Options › Mail", |s, v| {
            s.prefs.category_tint = p::bool(v, "on").unwrap_or(!s.prefs.category_tint);
            Ok(json!({"on": s.prefs.category_tint}))
        })
        .params(r#"{"on"?: bool (default: the other way)}"#),
        CommandSpec::new("view.columnOrder", "Column order", "Message list › Column headings", column_order).params(
            r#"{"order"?: [column] (these first, in this order; the rest as they stand), "reset"?: true (Quatrelle's own order)} (column: checkboxes, importance, icon, attachments, from, to, cc, subject, received, sent, size, folder, account, categories, sensitivity, due, expires, flag) → the order"#,
        ),
        CommandSpec::new("view.columnWidth", "Column width", "Message list › Column headings", column_width).params(
            r#"{"name"?: column (one that can be dragged: from, to, cc, received, sent, size, folder, account, categories, sensitivity, due, expires), "width"?: number (points; none: as the table sets it), "reset"?: true (every column)} → the widths set"#,
        ),
        CommandSpec::new("view.ownColumns", "Columns and sort of this folder's own", "Message list › Column headings", |s, v| {
            let on = p::bool(v, "on").unwrap_or(!s.has_own_list());
            Ok(json!({"on": s.set_own_list(on)?}))
        })
        .params(r#"{"on"?: bool (the folder shown keeps its own; false: it shares the others' again; default: the other way)}"#),
        CommandSpec::new("view.formatting", "Conditional formatting", "View › Current view › View settings", formatting).params(
            r#"{"rules"?: [{"name": string, "enabled"?: bool, "states"?: ["unread"|"flagged"|"overdue"|"expired"], "conditions"?: [a mail rule's (`rules.set`), but its text's, its headers' and a meeting request's], "look": {"color"?: 0-25, "fill"?: 0-25, "bold"?: bool, "italic"?: bool, "strike"?: bool}}] (all of them, in their order), "unread"?: bool, "expired"?: bool (Quatrelle's own looks)} → the rules as they are"#,
        )
        // Reading them asks nothing; changing them drops those there were, and one can vouch for a sender.
        .asks_when(|_, v| ["rules", "unread", "expired"].iter().any(|k| v.get(*k).is_some())),
        CommandSpec::new("view.giveColumns", "Give this folder's columns and sort to other folders", "Message list › Column headings", |s, v| {
            let within = match p::str(v, "to") {
                Some("all") => false,
                Some("within") => true,
                _ => return Err(CmdError::Params("`to` is `all` or `within`".into())),
            };
            Ok(json!({"changed": s.give_list_look(within)?}))
        })
        .params(r#"{"to": "all" (every folder)|"within" (the folders within the one shown)} → how many folders had others of their own"#)
        .asks(),
    ]
}

/// The table's columns moved (#358): those named first, the others as they stand; or put back
/// in Quatrelle's own order. A name it doesn't know, one named twice or more names than there
/// are columns changes nothing.
fn column_order(s: &mut Session, v: &Value) -> CmdResult {
    use crate::session::TABLE_COLUMNS;
    if p::bool(v, "reset") == Some(true) {
        s.change_list_look(|l| l.order.clear());
    } else if let Some(order) = v.get("order") {
        let names = order.as_array().ok_or_else(|| CmdError::Params("`order` is a list of columns".into()))?;
        if names.len() > TABLE_COLUMNS.len() {
            return Err(CmdError::Params(format!("`order` names at most {} columns", TABLE_COLUMNS.len())));
        }
        let mut first: Vec<&'static str> = Vec::with_capacity(names.len());
        for name in names {
            let known = name
                .as_str()
                .and_then(|n| TABLE_COLUMNS.into_iter().find(|c| *c == n))
                .ok_or_else(|| CmdError::Params(format!("a column is one of {}", TABLE_COLUMNS.join(", "))))?;
            if first.contains(&known) {
                return Err(CmdError::Params(format!("`{known}` is named twice")));
            }
            first.push(known);
        }
        let rest: Vec<&'static str> = s.list_look().columns().into_iter().filter(|c| !first.contains(c)).collect();
        first.extend(rest);
        s.change_list_look(|l| l.set_order(&first));
    }
    Ok(json!({"order": s.list_look().columns()}))
}

/// A column of the list shown as wide as asked, or as the table sets it; every one with `reset`.
fn column_width(s: &mut Session, v: &Value) -> CmdResult {
    if p::bool(v, "reset") == Some(true) {
        s.change_list_look(|l| l.widths.clear());
    } else {
        let name = p::req_str(v, "name")?;
        if crate::session::column_bounds(name).is_none() {
            return Err(CmdError::Params(format!("`{name}` isn't a column with a width to set")));
        }
        let width = match v.get("width") {
            None | Some(Value::Null) => None,
            Some(w) => Some(w.as_f64().ok_or_else(|| CmdError::Params("`width` is a number of points".into()))?),
        };
        s.change_list_look(|l| l.set_width(name, width));
    }
    Ok(json!({"widths": s.list_look().widths}))
}

/// Conditional formatting: the rules set, all of them, or none when one can't be; Quatrelle's own
/// looks on or off; with nothing named, as they are.
fn formatting(s: &mut Session, v: &Value) -> CmdResult {
    use crate::session::{FORMATTING_MAX, FormatRule};
    let mut rules = None;
    if let Some(list) = v.get("rules") {
        let list = list.as_array().ok_or_else(|| CmdError::Params("`rules` is a list".into()))?;
        if list.len() > FORMATTING_MAX {
            return Err(CmdError::Params(format!("at most {FORMATTING_MAX} rules")));
        }
        let read = |r: &Value| serde_json::from_value::<FormatRule>(r.clone()).map_err(|e| CmdError::Params(e.to_string()));
        rules = Some(list.iter().map(read).collect::<Result<Vec<_>, _>>()?);
    }
    if let Some(rules) = rules {
        s.prefs.formatting = rules;
    }
    if let Some(on) = p::bool(v, "unread") {
        s.prefs.unread_look = on;
    }
    if let Some(on) = p::bool(v, "expired") {
        s.prefs.expired_look = on;
    }
    Ok(json!({"rules": s.prefs.formatting, "unread": s.prefs.unread_look, "expired": s.prefs.expired_look}))
}
