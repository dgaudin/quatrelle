// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: what is written in Webex's spaces, a new conversation, the files, and the Webex
//! application. Each that reaches someone, a file or another application asks an agent first. Every param
//! is checked before anything changes.

use quatrelle_model::pim::teams::{LOCAL_MAX, PATH_MAX, PEOPLE_QUERY_CHARS};
use quatrelle_model::pim::webex::{AppLink, DirectTo, webex_address_ok, webex_id_ok};

use super::*;
use crate::cmd::teams::{parts, typed};
use crate::session::pim::{Created, WebexNewSend, WebexWantedFile};

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("webex.send", "Send a message", MODULE, send)
            .params(r#"{"chat": string (a listed space's id), "text": string ("" with files), "bold"?: [[from, to]], "italic"?: [[from, to]] (as teams.send's), "mentions"?: [[from, to, "person id"]] (at most 50 byte ranges of the text, each a name on one line, apart: the open space's members, or "all" for everyone in it), "replyTo"?: string (a message of the open space: this one answers it), "files"?: [string], "pictures"?: [string] (the full paths of files to send, each in a message of its own, the text with the last)} → {"locals": [string]}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.edit", "Edit a message", MODULE, edit)
            .params(r#"{"chat": string (the open space), "message": string (one's own message in it, without a file), "text": string, "bold"?: …, "italic"?: …, "mentions"?: … (as webex.send's)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.delete", "Delete a message", MODULE, delete)
            .params(r#"{"chat": string (the open space), "message": string (one's own message in it)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.retry", "Send again", MODULE, |s, v| s.webex_retry(local(v)?).map(|()| json!({})))
            .params(r#"{"local": string (a message going out that wasn't sent, or isn't known to have been)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.discard", "Delete a message going out", MODULE, |s, v| s.webex_discard(local(v)?).map(|()| json!({})))
            .params(r#"{"local": string (a message going out)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.people", "Search the directory", MODULE, people)
            .params(r#"{"query": string (a name, at most 64 characters; "" forgets the people found)} → {"ask": number (0: nothing asked)}; who is found is listed in the window (no command gives it back)"#)
            .when(ready),
        CommandSpec::new("webex.startWith", "Start a conversation", MODULE, start_with)
            .params(r#"{"person": string (someone the directory found) | "address": string (their whole address), "text": string, "bold"?: …, "italic"?: … (as webex.send's)} → {"chat": string, "local": string} (the conversation with them was there: opened, the message sent to it) | {"creating": string} (made online with its first message)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.download", "Open or save a shared file", MODULE, download)
            .params(r#"{"message": string (a message of the open space), "attachment": string (its shared file's id), "to"?: string (a full path to save it at; without it, it is opened with the system's app), "unscanned"?: bool (though the organisation's antivirus couldn't check it)} → {"asked": bool}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.preview", "Show a shared image's preview", MODULE, |s, v| Ok(json!({"asked": s.webex_preview(id_param(v, "file")?)?})))
            .params(r#"{"file": string (the id of an image the open space shares)} → {"asked": bool}; it comes without a click, from Webex alone, only for what the window shows"#)
            .when(ready),
        CommandSpec::new("webex.openInWebex", "Open in Webex", MODULE, |s, v| app(s, v, AppLink::Im))
            .params(r#"{"chat": string (a listed one-to-one conversation)} → {"url": string} (opened in the Webex application)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.call", "Call", MODULE, |s, v| app(s, v, AppLink::Call))
            .params(r#"{"chat": string (a listed one-to-one conversation)} → {"url": string} (the other person called, in the Webex application)"#)
            .when(ready)
            .asks(),
    ]
}

fn send(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, typed, parts) = (listed(s, v)?, typed(v)?, parts(v)?);
    let reply_to = match v.get("replyTo") {
        None | Some(Value::Null) => None,
        Some(_) => Some(id_param(v, "replyTo")?.to_string()),
    };
    if typed.text.trim().is_empty() && parts.is_empty() {
        return Err(CmdError::Params("`text` is empty".into()));
    }
    let locals = s.webex_send(WebexNewSend { chat, typed, reply_to, parts })?;
    Ok(json!({"locals": locals}))
}

fn edit(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message, typed) = (opened(s, v)?, id_param(v, "message")?, typed(v)?);
    if typed.text.trim().is_empty() {
        return Err(CmdError::Params("`text` is empty".into()));
    }
    let local = s.webex_edit_message(&chat, message, &typed)?;
    Ok(json!({"local": local}))
}

fn delete(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message) = (opened(s, v)?, id_param(v, "message")?);
    let local = s.webex_delete_message(&chat, message)?;
    Ok(json!({"local": local}))
}

/// The local id of a message going out.
fn local(v: &Value) -> Result<&str, CmdError> {
    p::str(v, "local")
        .filter(|l| !l.is_empty() && l.len() <= LOCAL_MAX)
        .ok_or_else(|| CmdError::Params(format!("`local` (a message's local id, at most {LOCAL_MAX} bytes) is required")))
}

fn people(s: &mut Session, v: &Value) -> CmdResult {
    let query = p::req_str(v, "query")?.trim();
    if query.chars().count() > PEOPLE_QUERY_CHARS || query.chars().any(char::is_control) {
        return Err(CmdError::Params(format!("`query` is a name of at most {PEOPLE_QUERY_CHARS} characters on one line")));
    }
    let ask = s.webex_search_people(query)?;
    Ok(json!({"ask": ask}))
}

fn start_with(s: &mut Session, v: &Value) -> CmdResult {
    let to = match (p::str(v, "person"), p::str(v, "address")) {
        (Some(person), None) if webex_id_ok(person) => DirectTo::Person(person.to_string()),
        (None, Some(address)) if webex_address_ok(address.trim()) => DirectTo::Address(address.trim().to_string()),
        (Some(_), None) => return Err(CmdError::Params("`person` must be someone's id".into())),
        (None, Some(_)) => return Err(CmdError::Params("`address` must be a whole address, as ana@studio.example".into())),
        _ => return Err(CmdError::Params("`person` or `address` is required, one of the two".into())),
    };
    let typed = typed(v)?;
    if typed.text.trim().is_empty() {
        return Err(CmdError::Params("`text` is empty".into()));
    }
    Ok(match s.webex_start_with(to, &typed)? {
        Created::Chat { chat, local } => json!({"chat": chat, "local": local}),
        Created::Creating { local } => json!({"creating": local}),
    })
}

fn download(s: &mut Session, v: &Value) -> CmdResult {
    let (message, attachment) = (id_param(v, "message")?.to_string(), id_param(v, "attachment")?.to_string());
    let to = match v.get("to") {
        None | Some(Value::Null) => None,
        Some(Value::String(to)) if !to.is_empty() && to.len() <= PATH_MAX && !to.contains('\0') && std::path::Path::new(to).is_absolute() => {
            Some(to.clone())
        }
        Some(_) => return Err(CmdError::Params(format!("`to` is a full path, at most {PATH_MAX} bytes"))),
    };
    let unscanned = switch(v, "unscanned")?.unwrap_or(false);
    let asked = s.webex_download(WebexWantedFile { message, attachment, to, unscanned })?;
    Ok(json!({"asked": asked}))
}

fn app(s: &mut Session, v: &Value, to: AppLink) -> CmdResult {
    let chat = listed(s, v)?;
    Ok(json!({"url": s.webex_app(to, &chat)?}))
}
