// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `contacts.exportCsv`: the displayed people, written where the user agreed to save them.

use super::*;

/// A native path has no meaning in the browser: its UI uses `Session::contacts_csv` and a download.
fn disk_available(_: &Session) -> Option<&'static str> {
    cfg!(target_arch = "wasm32").then_some("use the browser's CSV download action")
}

/// An optional string that is present but has another JSON type is an error, never an absent
/// filter (which could silently broaden an export to every contact).
fn optional_string<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, CmdError> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(CmdError::Params(format!("`{key}` must be a string"))),
    }
}

pub(super) fn command() -> CommandSpec {
    CommandSpec::new("contacts.exportCsv", "Export contacts (CSV)", "File › Open & Export", export)
        .params(
            r#"{"path": string (required), "query"?: string (the people search), "account"?: string, "book"?: string (account and book together, exact ids; neither: every book)} → {"saved", "bytes", "contacts", "incomplete" (contacts with something a CSV has no column for: a picture, a sixth address; their .vcf has it), "groups" (contact groups, left out)}"#,
        )
        .when(disk_available)
        .asks()
}

fn export(s: &mut Session, v: &Value) -> CmdResult {
    let (path, _) = named(v)?;
    let query = optional_string(v, "query")?.unwrap_or_default();
    let account = optional_string(v, "account")?;
    let book = optional_string(v, "book")?;
    let destination = std::path::Path::new(path);
    let parent = destination.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
    if !parent.is_dir() {
        return Err(CmdError::Params(format!("{path}: the parent folder isn't a directory")));
    }
    let csv = s.contacts_csv(query, account, book)?;
    // The parent must already exist: an export never creates a directory hierarchy of its own.
    // The store's writer fills an owner-only scratch file beside the destination, flushes it,
    // then renames it over the destination. A link is replaced, never followed, and a failure
    // leaves the old file whole. The new file keeps the scratch file's private permissions.
    crate::store::write_atomic(destination, &csv.bytes).map_err(|e| CmdError::Failed(e.to_string()))?;
    Ok(json!({"saved": path, "bytes": csv.bytes.len(), "contacts": csv.contacts, "incomplete": csv.incomplete, "groups": csv.groups}))
}
