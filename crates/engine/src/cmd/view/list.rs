// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: how the message list looks (File › Options › Mail): every other message shaded,
//! the categories by name, a tagged message tinted; the table's columns moved.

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
            r#"{"order"?: [column] (these first, in this order; the rest as they stand), "reset"?: true (Quatrelle's own order)} (column: importance, icon, attachments, from, subject, received, size, categories, flag) → the order"#,
        ),
    ]
}

/// The table's columns moved (#358): those named first, the others as they stand; or put back
/// in Quatrelle's own order. A name it doesn't know, one named twice or more names than there
/// are columns changes nothing.
fn column_order(s: &mut Session, v: &Value) -> CmdResult {
    use crate::session::TABLE_COLUMNS;
    if p::bool(v, "reset") == Some(true) {
        s.prefs.column_order.clear();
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
        let rest: Vec<&'static str> = s.prefs.table_columns().into_iter().filter(|c| !first.contains(c)).collect();
        first.extend(rest);
        s.prefs.set_column_order(&first);
    }
    Ok(json!({"order": s.prefs.table_columns()}))
}
