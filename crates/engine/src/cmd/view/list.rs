// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Commands: how the message list looks (File › Options › Mail): every other message shaded,
//! the categories by name, a tagged message tinted.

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
    ]
}
