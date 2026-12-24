// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a Teams chat's menu and a message's (the Conversations module). What a chat or a
//! message offers ([`Session::chat_actions`], [`Session::message_actions`]), which chats the list
//! shows, a link copied, a message forwarded or answered privately: none asks anything of Graph
//! nor changes a chat (forwarding and a private reply open a chat with a text prepared in its box
//! and send nothing). A chat's settings, leaving it, a pin, a message restored and unread from a
//! message change Teams: each asks an agent first. Every param is checked before anything
//! changes.

use quatrelle_model::pim::teams::{ChatFilter, ChatSetting};

use super::*;
use crate::ChatService;
use crate::session::pim::TeamsPrivately;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("teams.actions", "Conversation actions", MODULE, actions)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one, if any), "message"?: string (one of the open conversation's messages: what it offers instead, empty for one that offers nothing)} → [{"id": string, "command": string | null (the command it runs; null: the window's own), "params": object, "group": string, "possible": bool, "local": bool}] (what its menu offers, in order; an entry not possible now keeps its place)"#),
        CommandSpec::new("teams.filter", "Filter", MODULE, filter)
            .params(r#"{"filter": "all" (all but the archived and the hidden) | "unread" | "favorites" | "archived" | "hidden"} (which conversations the list shows; the one open stays open)"#)
            .when(ready),
        CommandSpec::new("teams.setRead", "Mark as read or unread", MODULE, set_read)
            .params(r#"{"chat": string (a listed conversation the user is still in), "read": bool (false: unread; the open one then stays unread while on screen, until it is opened again), "message"?: string (with "read": true, one of its messages: read up to it only, never back)} (shown at once, sent when Teams can be asked; Teams' refusal puts it back and says so)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.hide", "Hide or show again", MODULE, hide)
            .params(r#"{"chat": string (a listed conversation's id), "on": bool (true: hidden, out of the list but under the "hidden" filter, until a new message brings it back)} (as teams.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.rename", "Rename", MODULE, rename)
            .params(r#"{"chat": string (a group conversation the user is still in), "name": string (1 to 250 characters on one line, no hidden character nor colon)} (as teams.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.leave", "Leave the conversation", MODULE, leave)
            .params(r#"{"chat": string (a group conversation the user is still in)} (asked now or never: refused offline; once Teams agrees it stays listed, read-only; it wants a permission of its own, asked for at a sign-in: teams.signIn's "leave")"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.link", "Copy the link", MODULE, link)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one)} → {"link": string} (its link in Teams, only one of Teams' own; nothing is opened)"#)
            .when(ready),
        CommandSpec::new("teams.messageLink", "Copy the message link", MODULE, message_link)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages)} → {"link": string} (its link in Teams, only one of Teams' own; nothing is opened)"#)
            .when(ready),
        CommandSpec::new("teams.forward", "Forward", MODULE, forward)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages, a text without files), "to": string (a listed conversation the user is still in and can write in)} → {"chat": string (`to`, now open), "text": string (its author, its date and its text quoted, for the box)} (nothing is sent: the user sends it)"#)
            .when(ready),
        CommandSpec::new("teams.replyPrivately", "Reply privately", MODULE, reply_privately)
            .params(r#"{"chat": string (the open conversation, a group or a meeting's), "message": string (a message of another in it, who can be written to)} → {"chat": string (the conversation of two with them, now open), "text": string (the quote, for the box)} | {"newChat": {"person": string (their user id, now one teams.create takes), "name": string, "address": string, "guest": bool, "tenant": string | null (the other organization they are of)}, "text": string} (nothing is sent nor made)"#)
            .when(ready),
        CommandSpec::new("teams.pin", "Pin or unpin a message", MODULE, pin)
            .params(r#"{"chat": string (the open conversation, the user still in it), "message": string (one of its messages; to unpin, one pinned), "on": bool} (shown at once in its band; Teams' refusal takes it out and says so)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.undelete", "Restore", MODULE, undelete)
            .params(r#"{"chat": string (the open conversation, the user still in it), "message": string (one's own deleted message in it)} → {"local": string} (sent as a change of the message; Teams' word stands)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.unreadFrom", "Mark unread from here", MODULE, unread_from)
            .params(r#"{"chat": string (the open conversation, the user still in it), "message": string (another's message the window shows)} (read up to the message before it; it stays unread while on screen)"#)
            .when(ready)
            .asks(),
    ]
}

fn actions(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        None | Some(Value::Null) => s.teams.open.clone(),
        Some(Value::String(c)) if !c.is_empty() && c.len() <= MAX_ID && s.teams.has_chat(c) => Some(c.clone()),
        Some(Value::String(_)) => return Err(CmdError::Params("that conversation isn't listed".into())),
        Some(_) => return Err(CmdError::Params("`chat` must be a conversation's id".into())),
    };
    let listed = match v.get("message") {
        None | Some(Value::Null) => s.chat_actions(ChatService::Teams, chat.as_deref()),
        Some(Value::String(m)) if !m.is_empty() && m.len() <= MAX_ID => s.message_actions(ChatService::Teams, chat.as_deref().unwrap_or_default(), m),
        Some(_) => return Err(CmdError::Params("`message` must be a message's id".into())),
    };
    serde_json::to_value(listed).map_err(|e| CmdError::Failed(e.to_string()))
}

fn filter(s: &mut Session, v: &Value) -> CmdResult {
    let filter = ChatFilter::from_code(p::req_str(v, "filter")?)
        .ok_or_else(|| CmdError::Params("`filter` is one of all, unread, favorites, archived, hidden".into()))?;
    s.teams.filter = filter;
    Ok(json!({"filter": filter.code()}))
}

/// A bool param, required.
fn flag(v: &Value, k: &str) -> Result<bool, CmdError> {
    p::bool(v, k).ok_or_else(|| CmdError::Params(format!("`{k}` (true or false) is required")))
}

fn set_read(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, read) = (id_param(v, "chat")?, flag(v, "read")?);
    let setting = match crate::cmd::pim::up_to(v, read)? {
        Some(message) => ChatSetting::ReadTo { message: message.to_string() },
        None if read => ChatSetting::Read,
        None => ChatSetting::Unread,
    };
    s.teams_set(chat, setting)?;
    Ok(json!({}))
}

fn hide(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, on) = (id_param(v, "chat")?, flag(v, "on")?);
    s.teams_set(chat, ChatSetting::Hidden(on))?;
    Ok(json!({}))
}

fn rename(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, name) = (id_param(v, "chat")?, p::req_str(v, "name")?);
    s.teams_set(chat, ChatSetting::Name(name.to_string()))?;
    Ok(json!({}))
}

fn leave(s: &mut Session, v: &Value) -> CmdResult {
    s.teams_leave(id_param(v, "chat")?)?;
    Ok(json!({}))
}

/// The link of the conversation named, or of the open one.
pub(super) fn link_of(s: &Session, v: &Value) -> Result<String, CmdError> {
    let chat = match v.get("chat") {
        None | Some(Value::Null) => s.teams.open.clone().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?,
        Some(_) => id_param(v, "chat")?.to_string(),
    };
    if !s.teams.has_chat(&chat) {
        return Err(CmdError::Params("that conversation isn't listed".into()));
    }
    s.teams.link_of(&chat).map(str::to_string).ok_or_else(|| CmdError::Disabled("this conversation has no link to Teams".into()))
}

fn link(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"link": link_of(s, v)?}))
}

fn message_link(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message) = (id_param(v, "chat")?, id_param(v, "message")?);
    let link = s.teams.message_link(chat, message).ok_or_else(|| CmdError::Disabled("this message has no link to Teams".into()))?;
    Ok(json!({"link": link}))
}

fn forward(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message, to) = (id_param(v, "chat")?, id_param(v, "message")?, id_param(v, "to")?);
    let text = s.teams_forward(chat, message, to)?;
    Ok(json!({"chat": to, "text": text}))
}

fn reply_privately(s: &mut Session, v: &Value) -> CmdResult {
    Ok(match s.teams_reply_privately(id_param(v, "chat")?, id_param(v, "message")?)? {
        TeamsPrivately::Chat { chat, text } => json!({"chat": chat, "text": text}),
        TeamsPrivately::NewChat { person: p, text } => {
            json!({"newChat": {"person": p.id, "name": p.name, "address": p.address, "guest": p.guest, "tenant": p.tenant}, "text": text})
        }
    })
}

fn pin(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message, on) = (id_param(v, "chat")?, id_param(v, "message")?, flag(v, "on")?);
    s.teams_pin(chat, message, on)?;
    Ok(json!({}))
}

fn undelete(s: &mut Session, v: &Value) -> CmdResult {
    let local = s.teams_undelete(id_param(v, "chat")?, id_param(v, "message")?)?;
    Ok(json!({"local": local}))
}

fn unread_from(s: &mut Session, v: &Value) -> CmdResult {
    s.teams_unread_from(id_param(v, "chat")?, id_param(v, "message")?)?;
    Ok(json!({}))
}
