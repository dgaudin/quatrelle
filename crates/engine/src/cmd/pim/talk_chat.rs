// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Talk's conversations (the Talk module). The engine only asks: the Talk worker
//! talks to the Nextcloud server and keeps the copy, and what it reports is applied by
//! [`Session::talk_apply`]. Every param is checked before anything changes. Agents are asked
//! before what Teams' jumelle asks them for (send, create) and before accepting an invitation.

use super::*;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.open", "Open a conversation", MODULE, open)
            .params(r#"{"chat": string (a listed conversation's id) | null (none)}"#)
            .when(ready),
        CommandSpec::new("talk.older", "Older messages", MODULE, older)
            .params("() (the open conversation's messages before the first shown)")
            .when(ready),
        CommandSpec::new("talk.send", "Send a message", MODULE, send)
            .params(r#"{"text": string (to the open conversation, at most the server's limit)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.retry", "Send again", MODULE, retry)
            .params(r#"{"local": string (a message going out that wasn't sent)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.discard", "Delete a message going out", MODULE, discard)
            .params(r#"{"local": string (a message going out)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.markRead", "Mark as read", MODULE, mark_read)
            .params(r#"{"last": number (the id of the last message of the open conversation the window shows)}"#)
            .when(ready),
        CommandSpec::new("talk.create", "Start a conversation", MODULE, create)
            .params(r#"{"account": string (whose Nextcloud server makes it), "name": string} → {"ask": number}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.accept", "Accept an invitation", MODULE, accept)
            .params(r#"{"account": string, "id": number (an invitation waiting)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.decline", "Decline an invitation", MODULE, decline)
            .params(r#"{"account": string, "id": number (an invitation waiting)}"#)
            .when(ready),
        CommandSpec::new("talk.link", "Copy the link", MODULE, link)
            .params(r#"() → {"link": string} (the open conversation's address on its server)"#)
            .when(ready),
        CommandSpec::new("talk.joinCall", "Join the call", MODULE, join_call)
            .params("() (the open conversation's address, handed to the window to open in the browser)")
            .when(ready)
            .asks(),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_unavailable()
}

fn open(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        Some(Value::Null) => None,
        Some(Value::String(c)) if s.talk_chats.row(c).is_some() => Some(c.clone()),
        Some(Value::String(_)) => return Err(CmdError::Params("that conversation isn't listed".into())),
        _ => return Err(CmdError::Params("`chat` (a conversation's id, or null) is required".into())),
    };
    s.talk_show(chat.clone());
    Ok(json!({"chat": chat}))
}

fn older(s: &mut Session, _: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_older()?}))
}

fn send(s: &mut Session, v: &Value) -> CmdResult {
    let local = s.talk_send_text(p::req_str(v, "text")?)?;
    Ok(json!({"local": local}))
}

fn retry(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_retry_send(p::req_str(v, "local")?)?;
    Ok(json!({}))
}

fn discard(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_discard_send(p::req_str(v, "local")?)?;
    Ok(json!({}))
}

fn mark_read(s: &mut Session, v: &Value) -> CmdResult {
    let last =
        v.get("last").and_then(Value::as_i64).filter(|l| *l > 0).ok_or_else(|| CmdError::Params("`last` (a message's id) is required".into()))?;
    s.talk_mark_read(last)?;
    Ok(json!({}))
}

fn create(s: &mut Session, v: &Value) -> CmdResult {
    let ask = s.talk_make(p::req_str(v, "account")?, p::req_str(v, "name")?)?;
    Ok(json!({"ask": ask}))
}

/// The invitation's account and id from the params.
fn invitation(v: &Value) -> Result<(&str, i64), CmdError> {
    let id = v.get("id").and_then(Value::as_i64).ok_or_else(|| CmdError::Params("`id` (an invitation's number) is required".into()))?;
    Ok((p::req_str(v, "account")?, id))
}

fn accept(s: &mut Session, v: &Value) -> CmdResult {
    let (account, id) = invitation(v)?;
    s.talk_answer(account, id, true)?;
    Ok(json!({}))
}

fn decline(s: &mut Session, v: &Value) -> CmdResult {
    let (account, id) = invitation(v)?;
    s.talk_answer(account, id, false)?;
    Ok(json!({}))
}

fn link(s: &mut Session, _: &Value) -> CmdResult {
    let link = s.talk_link().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
    Ok(json!({"link": link}))
}

/// The open conversation's address handed to the window to open (a call opens on its page).
fn join_call(s: &mut Session, _: &Value) -> CmdResult {
    let link = s.talk_link().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
    if !link.starts_with("https://") {
        return Err(CmdError::Disabled("this conversation's server address isn't protected".into()));
    }
    if s.open_urls.len() < 8 {
        s.open_urls.push(link.clone());
    }
    Ok(json!({"url": link}))
}
