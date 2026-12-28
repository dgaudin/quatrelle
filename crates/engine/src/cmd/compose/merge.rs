// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a mail merge (a message of their own to each of a list), from its people to its
//! stop; it goes with `compose.send`, once its summary was read. None is ever an AI agent's
//! ([`crate::Session::agent_command`]).

use super::*;

/// The most contacts one is begun with: more than it writes to, so as to say how many there are.
const CONTACTS_MAX: usize = 100_000;

fn merging(s: &Session) -> Option<&'static str> {
    has_compose(s).or_else(|| s.compose.as_ref().is_none_or(|c| c.merge.is_none()).then_some("the message isn't a mail merge"))
}

/// The browser keeps no Outbox to send them from.
fn can_merge(s: &Session) -> Option<&'static str> {
    has_account(s).or_else(|| cfg!(target_arch = "wasm32").then_some("mail merge is in the app on your computer"))
}

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("compose.merge", "Mail merge", "Message › Options", |s, v| match (v.get("refs"), v.get("contacts")) {
            (None, None) if s.compose.is_none() => Err(CmdError::Disabled("no message is being written".into())),
            (None, None) => s.start_merge(),
            (refs, uids) => {
                let words = |list: Option<&Value>, what: &str| -> Result<Vec<String>, CmdError> {
                    let Some(list) = list else { return Ok(Vec::new()) };
                    let list = list.as_array().ok_or_else(|| CmdError::Params(what.into()))?;
                    Ok(list.iter().filter_map(Value::as_str).take(CONTACTS_MAX).map(str::to_string).collect())
                };
                let mut whos = words(refs, "`refs` is a list of contacts' refs")?;
                if whos.iter().any(|r| !crate::is_contact_ref(r)) {
                    return Err(CmdError::Params("`refs` are contacts', as contact.list gives them".into()));
                }
                whos.extend(words(uids, "`contacts` is a list of contacts' uids")?.iter().map(|uid| crate::session::pim::by_uid(uid).into_owned()));
                let begun = s.merge_to_contacts(&whos)?;
                if p::bool(v, "shown").unwrap_or(false) {
                    let count = begun["people"].as_u64().unwrap_or(0).to_string();
                    s.notice_with("You didn't pick several contacts: the mail merge is to everyone shown ({count})", &[("count", &count)], false);
                }
                Ok(begun)
            }
        })
        .params(r#"{"refs"?: [string] (contacts and contact groups, by their `ref` as contact.list gives it: a new message, to each of them), "contacts"?: [string] (by their uids, that they alone have; without it, the message being written, to each person in its To), "shown"?: bool (they're everyone shown, none having been picked: said)} → {"compose", "people"}"#)
        .when(can_merge),
        CommandSpec::new("compose.mergeFile", "Take a list from a file", "Message › Mail merge", |s, v| {
            let (name, data) = file_param(v)?;
            s.take_merge_file(&name, data)
        })
        .params(r#"{"path": string (a CSV file: a row a person, its first line the columns' names, each a field)} | {"name": string, "data": [bytes]}"#)
        .when(|s| has_compose(s).or_else(|| can_merge(s)))
        .asks_when(|_, v| v.get("path").is_some()),
        CommandSpec::new("compose.mergeColumn", "The column of the addresses", "Message › Mail merge", |s, v| s.merge_addresses_from(p::req_str(v, "column")?))
            .params(r#"{"column": string (of the file)}"#)
            .when(merging),
        CommandSpec::new("compose.mergeField", "Insert a field", "Message › Mail merge", |s, v| {
            let subject = match p::str(v, "in") {
                None | Some("body") => false,
                Some("subject") => true,
                Some(_) => return Err(CmdError::Params("`in` is \"body\" or \"subject\"".into())),
            };
            let at = p::u64(v, "at").and_then(|at| usize::try_from(at).ok());
            s.insert_merge_field(p::req_str(v, "field")?, at, subject)
        })
        .params(r#"{"field": string (its name: "First name", or a column's), "at"?: number (a character; default the end), "in"?: "body" (default) | "subject"} → {"at": where the cursor goes}"#)
        .when(merging),
        CommandSpec::new("compose.mergeFallback", "Write in place of an empty field", "Message › Mail merge", |s, v| {
            s.merge_instead(p::req_str(v, "field")?, p::str(v, "text").unwrap_or_default())
        })
        .params(r#"{"field": string, "text"?: string (without it, nothing is written there)}"#)
        .when(merging),
        CommandSpec::new("compose.mergePreview", "Preview", "Message › Mail merge", |s, v| {
            s.preview_merge(p::u64(v, "person").map(|n| usize::try_from(n).unwrap_or(usize::MAX)))
        })
        .params(r#"{"person"?: number (from 0; without it, the text being written again)} → {"person", "of", "to", "subject", "body"}"#)
        .when(merging),
        CommandSpec::new("compose.mergeOff", "Back to an ordinary message", "Message › Mail merge", |s, _| s.stop_merge()).when(merging),
        CommandSpec::new("compose.mergeCancel", "Cancel the mail merge being made", "Message › Mail merge", |s, _| {
            let id = s.compose.as_ref().map(|c| c.id).unwrap_or_default();
            Ok(json!({ "cancelled": s.cancel_merge(id) }))
        })
        .when(merging),
        CommandSpec::new("outbox.merges", "Mail merges going", "Outbox", |s, _| Ok(json!(s.outbox_merges()))),
        CommandSpec::new("outbox.stopMerge", "Stop what hasn't gone", "Outbox", |s, v| s.stop_mailing(p::u64(v, "id")))
            .params(r#"{"id"?: number (from outbox.merges; the only one without it)}"#)
            .when(|s| (!s.outbox_merges().iter().any(crate::OutboxMerge::can_stop)).then_some("no mail merge is going"))
            .asks(),
    ]
}
