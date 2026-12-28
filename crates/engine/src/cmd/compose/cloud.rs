// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: files of the user's own Nextcloud attached to the message being written, as a
//! public link or as a copy (Message › Attach File › Browse Nextcloud), a link's rights and
//! password, a link made a copy and back, a big file of the computer put up and linked.

use quatrelle_model::job::Secret;
use quatrelle_model::job::cloud::{LinkRights, PasswordChange};

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("cloud.list", "List a folder of Nextcloud", "Message › Attach File › Browse Nextcloud", |s, v| {
            let ask = s.cloud_list(p::req_str(v, "account")?, p::req_str(v, "path")?)?;
            Ok(json!({ "ask": ask }))
        })
        .params(r#"{"account": string (an account signed in to its Nextcloud), "path": string (a folder from the root: "/" or "/Folder")} (answers {"ask": number}; the listing comes later)"#)
        .when(has_cloud),
        CommandSpec::new("cloud.find", "Find files on Nextcloud", "Message › Attach File › Browse Nextcloud", |s, v| {
            let ask = s.cloud_find(p::req_str(v, "account")?, p::req_str(v, "what")?, p::str(v, "text"), p::bool(v, "again").unwrap_or(false))?;
            Ok(json!({ "ask": ask }))
        })
        .params(r#"{"account": string (an account signed in to its Nextcloud), "what": "recent" (the files last changed)|"favorites" (the ones with a star)|"name", "text"?: string (with "name": 2 to 100 characters of it), "again"?: bool (ask a server that said it has no search, too)} (across all the folders; answers {"ask": number}; the listing comes later)"#)
        .when(has_cloud),
        CommandSpec::new("compose.attachCloud", "Attach from Nextcloud", "Message › Attach File › Browse Nextcloud", attach_cloud)
            .params(r#"{"account": string, "paths": [string] (files from the root, at most 50, and 20 links in a message), "as": "link"|"copy", "rights"?: {"edit": bool, "download": bool, "expires": "YYYY-MM-DD"|null, "note": string} (a link's; the server's defaults without them), "password"?: string (one for the links made together)} (answers {"links": [number]} or {"copies": number})"#)
            .when(has_compose)
            // A public link is made: asked. A copy is only read from the user's own server.
            .asks_when(|_, v| p::str(v, "as") != Some("copy")),
        CommandSpec::new("compose.removeLink", "Remove a link", "Message › Attachments", |s, v| {
            let link = p::u64(v, "link").ok_or_else(|| CmdError::Params("`link` (number) is required".into()))?;
            s.cloud_remove_link(link)
        })
        .params(r#"{"link": number (a link of the message being written)} (its link is taken off Nextcloud, unless it went with a message)"#)
        .when(has_compose),
        CommandSpec::new("compose.linkRights", "Link Settings", "Message › Attachments › Link", |s, v| {
            let link = link_param(v)?;
            let rights = rights_param(v)?;
            // Absent: kept; null: taken off; a string: that one, as a secret at once.
            let password = match v.get("password") {
                None => PasswordChange::Keep,
                Some(Value::Null) => PasswordChange::Remove,
                Some(Value::String(pw)) => PasswordChange::Set(Secret::from(pw.as_str())),
                Some(_) => return Err(CmdError::Params("`password` is a string or null".into())),
            };
            s.cloud_set_rights(link, rights, password)
        })
        .params(r#"{"link": number, "edit": bool, "download": bool, "expires": "YYYY-MM-DD"|null, "note": string, "password"?: string|null (absent: kept; null: taken off)} (the link's rights change on Nextcloud)"#)
        .when(has_compose)
        // It can widen a public link.
        .asks(),
        CommandSpec::new("compose.linkToCopy", "Attach a Copy Instead", "Message › Attachments › Link", |s, v| s.cloud_link_to_copy(link_param(v)?))
            .params(r#"{"link": number} (its link is taken off Nextcloud, unless it went with a message, and the file attached as a copy)"#)
            .when(has_compose),
        CommandSpec::new("compose.copyToLink", "Share a Link Instead", "Message › Attachments", |s, v| {
            let index = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` (number) is required".into()))?;
            s.cloud_copy_to_link(index)
        })
        .params(r#"{"index": number (an attachment copied from Nextcloud)} (a public link to the file replaces it)"#)
        .when(has_compose)
        .asks(),
        CommandSpec::new("compose.retryLink", "Try Again", "Message › Attachments › Link", |s, v| s.cloud_retry(link_param(v)?))
            .params(r#"{"link": number} (a link that failed is made anew, one not checked is read again)"#)
            .when(has_compose)
            .asks(),
        CommandSpec::new("compose.uploadAndLink", "Upload and Share a Link", "Message › Attach File", |s, v| s.cloud_upload_and_link(p::req_str(v, "path")?))
            .params(r#"{"path": string (a file of this computer, at most 100 MB)} (put up on the account's Nextcloud, then linked; answers {"link": number})"#)
            .when(has_compose)
            .asks(),
        CommandSpec::new("cloud.dismissReminder", "Dismiss", "Mail › Password reminder", |s, v| {
            let index = p::u64(v, "index").and_then(|i| usize::try_from(i).ok()).ok_or_else(|| CmdError::Params("`index` (number) is required".into()))?;
            s.cloud_dismiss_reminder(index)
        })
        .params(r#"{"index": number (a reminder of a link's password to send apart)}"#),
        CommandSpec::new("cloud.folder", "Remember the folder", "Message › Attach File › Browse Nextcloud", |s, v| {
            s.cloud_remember_folder(p::req_str(v, "account")?, p::req_str(v, "path")?)
        })
        .params(r#"{"account": string, "path": string (a folder from the root)} (the Nextcloud window opens there next time)"#),
        CommandSpec::new("cloud.view", "Remember the view", "Message › Attach File › Browse Nextcloud", |s, v| s.cloud_keep_view(p::req_str(v, "view")?))
            .params(r#"{"view": "recent"|"favorites"|"files"} (the Nextcloud window opens on it next time)"#),
        CommandSpec::new("cloud.pick", "Keep the files chosen", "Message › Attach File › Browse Nextcloud", |s, v| {
            let account = p::req_str(v, "account")?;
            s.cloud_pick(account, &paths_param(v)?)
        })
        .params(r#"{"account": string, "paths": [string] (files seen in a listing, at most 50)} (what is known of them is kept until they're attached)"#),
    ]
}

/// The files a command is given, from the root.
fn paths_param(v: &Value) -> Result<Vec<String>, CmdError> {
    let list = v.get("paths").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`paths` (a list of strings) is required".into()))?;
    if list.len() > crate::PATHS_MAX {
        return Err(CmdError::Params(format!("`paths` holds at most {} files", crate::PATHS_MAX)));
    }
    let paths = list.iter().map(|x| x.as_str().map(str::to_string)).collect::<Option<Vec<String>>>();
    paths.ok_or_else(|| CmdError::Params("`paths` is a list of strings".into()))
}

fn link_param(v: &Value) -> Result<u64, CmdError> {
    p::u64(v, "link").ok_or_else(|| CmdError::Params("`link` (number) is required".into()))
}

/// Some account is signed in to its Nextcloud.
fn has_cloud(s: &Session) -> Option<&'static str> {
    if s.cloud_accounts("").is_empty() { Some("no account is signed in to a Nextcloud server") } else { None }
}

fn attach_cloud(s: &mut Session, v: &Value) -> CmdResult {
    let account = p::req_str(v, "account")?;
    let paths = paths_param(v)?;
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
        Some(Value::String(pw)) => Some(Secret::from(pw.as_str())),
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
