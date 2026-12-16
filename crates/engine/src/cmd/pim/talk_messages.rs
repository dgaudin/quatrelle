// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: what a Talk message offers beyond replying and reacting (the Talk module). Its link
//! is only read; forwarding it and replying privately open a conversation with a text prepared
//! in its box and send nothing by themselves (no agent is asked: nothing leaves). Sending a
//! private reply, pinning, a reminder and marking unread from a message change the server: each
//! asks an agent first. Every param is checked before anything changes.

use super::talk_rooms::chat_param;
use super::*;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.messageLink", "Copy the message link", MODULE, message_link)
            .params(r#"{"chat": string (a listed conversation's id, open or not), "message": string (one of its messages, a number)} → {"link": string} (the message's address on the conversation's server; nothing is opened)"#)
            .when(ready),
        CommandSpec::new("talk.forward", "Forward", MODULE, forward)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages, a text without files), "to": string (a listed conversation of the same account that can be written in)} → {"chat": string (`to`, now open), "text": string (its author, its date and its text quoted, for the box)} (nothing is sent: the user sends it)"#)
            .when(ready),
        CommandSpec::new("talk.replyPrivately", "Reply privately", MODULE, reply_privately)
            .params(r#"{"chat": string (the open conversation, a group of this server), "message": string (a message of another user of this server in it)} → {"chat"?: string (the conversation of two with them, now open, when it is listed), "user": string, "name": string, "text": string (the quote, for the box)} (nothing is sent; without a listed conversation of two, the reply waits in talk_chats.private_reply for talk.sendPrivately)"#)
            .when(ready),
        CommandSpec::new("talk.sendPrivately", "Send the private reply", MODULE, send_privately)
            .params(r#"{"chat": string, "message": string (those of the private reply waiting), "text": string (the reply, within the server's limit)} → {"local": string} (the conversation of two is made on the server with it, online only; it opens once sent)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.pin", "Pin or unpin a message", MODULE, pin)
            .params(r#"{"chat": string (a listed conversation the user moderates), "message": string (one of its messages, a number), "on": bool} (if the server has `pinned-messages`; shown at once, the server's refusal puts it back and says so)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.remind", "Set or remove a reminder", MODULE, remind)
            .params(r#"{"chat": string (a listed conversation), "message": string (one of its messages, a number), "at": number (when, in seconds since 1970: after now, at most a year ahead; 0: the reminder known on it taken off)} (if the server has `remind-me-later`; shown at once, the server's refusal puts it back)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.unreadFrom", "Mark unread from here", MODULE, unread_from)
            .params(r#"{"chat": string (the open conversation), "message": string (another's message the window shows)} (read up to the message before it, if the server has `chat-unread`; it stays unread while on screen)"#)
            .when(ready)
            .asks(),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_unavailable()
}

/// The `chat` param, required.
fn chat_of(v: &Value) -> Result<&str, CmdError> {
    chat_param(v)?.ok_or_else(|| CmdError::Params("`chat` (a conversation's id) is required".into()))
}

/// The `message` param: a message's id, 1 to 255 bytes.
fn message_of(v: &Value) -> Result<&str, CmdError> {
    p::str(v, "message").filter(|m| !m.is_empty() && m.len() <= 255).ok_or_else(|| CmdError::Params("`message` (a message's id) is required".into()))
}

fn message_link(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message) = (chat_of(v)?, message_of(v)?);
    let link = s
        .talk_message_link(chat, message)
        .ok_or_else(|| CmdError::Params("`chat` must be a listed conversation and `message` one of its messages".into()))?;
    Ok(json!({"link": link}))
}

fn forward(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message) = (chat_of(v)?, message_of(v)?);
    let to = p::str(v, "to")
        .filter(|t| !t.is_empty() && t.len() <= 255)
        .ok_or_else(|| CmdError::Params("`to` (a conversation's id) is required".into()))?;
    let text = s.talk_forward(chat, message, to)?;
    Ok(json!({"chat": to, "text": text}))
}

fn reply_privately(s: &mut Session, v: &Value) -> CmdResult {
    let p = s.talk_reply_privately(chat_of(v)?, message_of(v)?)?;
    let mut out = json!({"user": p.user, "name": p.name, "text": p.text});
    if let (Some(chat), Some(o)) = (p.chat, out.as_object_mut()) {
        o.insert("chat".into(), Value::String(chat));
    }
    Ok(out)
}

fn send_privately(s: &mut Session, v: &Value) -> CmdResult {
    let local = s.talk_send_privately(chat_of(v)?, message_of(v)?, p::req_str(v, "text")?)?;
    Ok(json!({"local": local}))
}

fn pin(s: &mut Session, v: &Value) -> CmdResult {
    let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` (true or false) is required".into()))?;
    s.talk_pin(chat_of(v)?, message_of(v)?, on)?;
    Ok(json!({}))
}

fn remind(s: &mut Session, v: &Value) -> CmdResult {
    let at = p::i64(v, "at").ok_or_else(|| CmdError::Params("`at` (seconds since 1970, or 0) is required".into()))?;
    s.talk_remind(chat_of(v)?, message_of(v)?, at)?;
    Ok(json!({}))
}

fn unread_from(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_unread_from(chat_of(v)?, message_of(v)?)?;
    Ok(json!({}))
}
