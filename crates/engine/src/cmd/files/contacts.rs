// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! `contacts.exportCsv` and `contacts.exportVcf`: the displayed people, written where the user
//! agreed to save them.

use std::path::Path;

use super::*;

/// A native path has no meaning in the browser: its UI makes the file and downloads it.
fn disk_available(_: &Session) -> Option<&'static str> {
    cfg!(target_arch = "wasm32").then_some("use the browser's download action")
}

/// An optional string that is present but has another JSON type is an error, never an absent
/// filter (which could silently broaden an export to every contact).
pub(super) fn optional_string<'a>(v: &'a Value, key: &str) -> Result<Option<&'a str>, CmdError> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(CmdError::Params(format!("`{key}` must be a string"))),
    }
}

/// Whose contacts go in the file, and where it is: its folder must be there already, as an export
/// never makes one.
struct Asked<'a> {
    path: &'a str,
    query: &'a str,
    account: Option<&'a str>,
    book: Option<&'a str>,
}

fn asked(v: &Value) -> Result<Asked<'_>, CmdError> {
    let (path, _) = named(v)?;
    let parent = Path::new(path).parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        return Err(CmdError::Params(format!("{path}: the parent folder isn't a directory")));
    }
    let query = optional_string(v, "query")?.unwrap_or_default();
    Ok(Asked { path, query, account: optional_string(v, "account")?, book: optional_string(v, "book")? })
}

pub(super) fn commands() -> [CommandSpec; 2] {
    [
        CommandSpec::new("contacts.exportCsv", "Export contacts (CSV)", "File › Open & Export", export_csv)
            .params(
                r#"{"path": string (required), "query"?: string (the people search), "account"?: string, "book"?: string (account and book together, exact ids; neither: every book)} → {"saved", "bytes", "contacts", "incomplete" (contacts with something a CSV has no column for: a picture, a sixth address; contacts.exportVcf has it), "groups" (contact groups, left out)}"#,
            )
            .when(disk_available)
            .asks(),
        CommandSpec::new("contacts.exportVcf", "Export contacts (.vcf)", "File › Open & Export", export_vcf)
            .params(
                r#"{"path": string (required), "query"?: string (the people search), "account"?: string, "book"?: string (account and book together, exact ids; neither: every book)} → {"saved", "bytes", "contacts", "groups" (contact groups in it), "groupsLeftOut" (a member can't be read here, or has no address), "coming" (contacts without their picture, and groups left out, that their server is being asked for: export again in a moment), "picturesNotGiven" (asked for more than once, and the server gave none each time), "picturesPastHeld" (more than are kept at once: one address book at a time, or a search, has them), "picturesLeftOut" (too big to be kept on this computer)}"#,
            )
            .when(disk_available)
            .asks(),
    ]
}

// The store's writer fills an owner-only scratch file beside the destination, flushes it, then
// renames it over the destination. A link is replaced, never followed, and a failure leaves the
// old file whole. The new file keeps the scratch file's private permissions.

fn export_csv(s: &mut Session, v: &Value) -> CmdResult {
    let asked = asked(v)?;
    let csv = s.contacts_csv(asked.query, asked.account, asked.book)?;
    crate::store::write_atomic(Path::new(asked.path), &csv.bytes).map_err(|e| CmdError::Failed(e.to_string()))?;
    Ok(json!({"saved": asked.path, "bytes": csv.bytes.len(), "contacts": csv.contacts, "incomplete": csv.incomplete, "groups": csv.groups}))
}

fn export_vcf(s: &mut Session, v: &Value) -> CmdResult {
    let asked = asked(v)?;
    let mut answer = Err(CmdError::Failed(String::new()));
    // Written as it's made: an address book with its pictures isn't held whole.
    let saved = crate::store::write_atomic_with(Path::new(asked.path), |file| {
        answer = s.write_contacts_vcf(asked.query, asked.account, asked.book, file);
        if answer.is_ok() { Ok(()) } else { Err(std::io::Error::other("the export stopped")) }
    });
    // Why it stopped, when it did, rather than that it did.
    let mut said = answer?.answer();
    saved.map_err(|e| CmdError::Failed(e.to_string()))?;
    if let Some(said) = said.as_object_mut() {
        said.insert("saved".into(), json!(asked.path));
    }
    Ok(said)
}
