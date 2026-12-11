// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: files of the user's own Nextcloud attached to the message being written, as a
//! public link or as a copy (Message › Attach File › Browse Nextcloud).

use quatrelle_model::job::Secret;
use quatrelle_model::job::cloud::LinkRights;

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("cloud.list", "List a folder of Nextcloud", "Message › Attach File › Browse Nextcloud", |s, v| {
            let ask = s.cloud_list(p::req_str(v, "account")?, p::req_str(v, "path")?)?;
            Ok(json!({ "ask": ask }))
        })
        .params(r#"{"account": string (an account signed in to its Nextcloud), "path": string (a folder from the root: "/" or "/Folder")} (answers {"ask": number}; the listing comes later)"#)
        .when(has_cloud),
        CommandSpec::new("compose.attachCloud", "Attach from Nextcloud", "Message › Attach File › Browse Nextcloud", attach_cloud)
            .params(r#"{"account": string, "paths": [string] (files from the root, at most 20), "as": "link"|"copy", "rights"?: {"edit": bool, "download": bool, "expires": "YYYY-MM-DD"|null, "note": string} (a link's; the server's defaults without them), "password"?: string (one for the links made together)} (answers {"links": [number]} or {"copies": number})"#)
            .when(has_compose)
            // A public link is made: asked. A copy is only read from the user's own server.
            .asks_when(|_, v| p::str(v, "as") != Some("copy")),
        CommandSpec::new("compose.removeLink", "Remove a link", "Message › Attachments", |s, v| {
            let link = p::u64(v, "link").ok_or_else(|| CmdError::Params("`link` (number) is required".into()))?;
            s.cloud_remove_link(link)
        })
        .params(r#"{"link": number (a link of the message being written)} (its link is taken off Nextcloud)"#)
        .when(has_compose),
    ]
}

/// Some account is signed in to its Nextcloud.
fn has_cloud(s: &Session) -> Option<&'static str> {
    if s.cloud_accounts("").is_empty() { Some("no account is signed in to a Nextcloud server") } else { None }
}

fn attach_cloud(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?;
    let list = v.get("paths").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`paths` (a list of strings) is required".into()))?;
    if list.len() > crate::PATHS_MAX {
        return Err(CmdError::Params(format!("`paths` holds at most {} files", crate::PATHS_MAX)));
    }
    let paths = list.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<Vec<String>>>();
    let paths = paths.ok_or_else(|| CmdError::Params("`paths` is a list of strings".into()))?;
    let as_link = match p::str(v, "as") {
        Some("link") => true,
        Some("copy") => false,
        _ => return Err(CmdError::Params("`as` is \"link\" or \"copy\"".into())),
    };
    let rights = match v.get("rights") {
        None | Some(Value::Null) => None,
        Some(r) => Some(rights_param(r)?),
    };
    let password = match v.get("password") {
        None | Some(Value::Null) => None,
        Some(Value::String(pw)) => Some(Secret(pw.clone())),
        Some(_) => return Err(CmdError::Params("`password` is a string".into())),
    };
    s.cloud_attach(account, &paths, as_link, rights, password)
}

/// A link's rights as given: `{"edit": bool, "download": bool, "expires": string|null, "note": string}`.
fn rights_param(r: &Value) -> Result<LinkRights, CmdError> {
    if !r.is_object() {
        return Err(CmdError::Params("`rights` is {\"edit\", \"download\", \"expires\", \"note\"}".into()));
    }
    let expires = match r.get("expires") {
        None | Some(Value::Null) => None,
        Some(Value::String(d)) => Some(d.clone()),
        Some(_) => return Err(CmdError::Params("`expires` is a day (`YYYY-MM-DD`) or null".into())),
    };
    Ok(LinkRights {
        edit: p::bool(r, "edit").unwrap_or(false),
        no_download: !p::bool(r, "download").unwrap_or(true),
        expires,
        note: p::str(r, "note").unwrap_or("").to_string(),
    })
}
