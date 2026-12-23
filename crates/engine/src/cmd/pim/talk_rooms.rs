// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a Talk room's menu (the Talk module). What a room offers ([`Session::chat_actions`])
//! and which rooms the list shows: neither asks anything of the server nor changes a room. Its
//! settings (read, favourite, notifications, calls, archive, name, description) are shown at once
//! and sent when the network is there; leaving, deleting and clearing the history are asked now
//! or never. Every one of those asks an agent first. Every param is checked before anything
//! changes.

use quatrelle_model::pim::teams::{ChatFilter, ChatSetting, NotifyLevel, Removal};

use super::*;
use crate::ChatService;

/// The picture of a conversation.
mod avatar;
/// Conversations a server opens to its users, and one's own.
mod entering;
/// The settings of a conversation its moderators change.
mod rules;

pub(crate) use rules::rule_given;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = of_its_menu();
    all.extend(rules::commands());
    all.extend(entering::commands());
    all.extend(avatar::commands());
    all
}

fn of_its_menu() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.actions", "Conversation actions", MODULE, actions)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one, if any), "message"?: string (one of the open conversation's messages: what it offers instead, empty for one that offers nothing)} → [{"id": string, "command": string | null (the command it runs; null: the window's own), "params": object, "group": string, "possible": bool, "local": bool}] (what its menu offers, in order; an entry not possible now keeps its place)"#),
        CommandSpec::new("talk.filter", "Filter", MODULE, filter)
            .params(r#"{"filter": "all" (all but the archived) | "unread" | "favorites" | "archived"} (which conversations the list shows; the one open stays open)"#)
            .when(ready),
        CommandSpec::new("talk.setRead", "Mark as read or unread", MODULE, set_read)
            .params(r#"{"chat": string (a listed conversation's id), "read": bool (false: unread, if the server has `chat-unread`; the open one then stays unread while on screen, until it is opened again), "message"?: string (with "read": true, one of its messages: read up to it only, never back)} (shown at once, sent when the network is there; the server's refusal puts it back and says so)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.setFavorite", "Add to or remove from Favorites", MODULE, set_favorite)
            .params(r#"{"chat": string (a listed conversation's id), "on": bool} (if the server has `favorites`; as talk.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.setNotify", "Notifications", MODULE, set_notify)
            .params(r#"{"chat": string (a listed conversation's id), "level": "all" | "mentions" | "never"} (what of its news is announced, if the server has `notification-levels`; as talk.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.setCalls", "Notifications of calls", MODULE, set_calls)
            .params(r#"{"chat": string (a listed conversation's id), "on": bool} (whether its calls ring, if the server has `notification-calls`; as talk.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.setArchived", "Archive or unarchive", MODULE, set_archived)
            .params(r#"{"chat": string (a listed conversation's id), "on": bool} (archived, it leaves the list's "all"; open, it stays open; if the server has `archived-conversations-v2`; as talk.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.rename", "Rename", MODULE, rename)
            .params(r#"{"chat": string (a listed conversation the user moderates, not of two nor of another server), "name": string (1 to 255 characters on one line, no hidden character)} (as talk.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.describe", "Edit the description", MODULE, describe)
            .params(r#"{"chat": string (as talk.rename's), "text": string (at most 2000 characters, lines kept; empty takes it off)} (if the server has `room-description`; as talk.setRead)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.clearHistory", "Clear the history", MODULE, clear_history)
            .params(r#"{"chat": string (a listed conversation the user moderates, that can be written in, not of another server)} (its messages go for every participant, if the server has `clear-history`; asked now or never: refused offline, said done once the server agrees)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.leave", "Leave the conversation", MODULE, leave)
            .params(r#"{"chat": string (a listed conversation the server lets the user leave)} (asked now or never: refused offline; once the server agrees it goes from the list, its thread closed if open)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.deleteConversation", "Delete the conversation", MODULE, delete_conversation)
            .params(r#"{"chat": string (a listed conversation the server lets the user delete, not of two nor of another server)} (for every participant; as talk.leave)"#)
            .when(ready)
            .asks(),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_unavailable()
}

/// The `chat` param: absent or null for none, else a conversation's id (1 to 255 bytes).
pub(super) fn chat_param(v: &Value) -> Result<Option<&str>, CmdError> {
    match v.get("chat") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(c)) if !c.is_empty() && c.len() <= 255 => Ok(Some(c)),
        Some(_) => Err(CmdError::Params("`chat` must be a conversation's id".into())),
    }
}

fn actions(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match chat_param(v)? {
        Some(c) if s.talk_chats.row(c).is_none() => return Err(CmdError::Params("that conversation isn't listed".into())),
        Some(c) => Some(c.to_string()),
        None => s.talk_chats.open.clone(),
    };
    let listed = match p::str(v, "message") {
        Some(m) if m.is_empty() || m.len() > 255 => return Err(CmdError::Params("`message` must be a message's id".into())),
        Some(m) => s.message_actions(ChatService::Talk, chat.as_deref().unwrap_or_default(), m),
        None => s.chat_actions(ChatService::Talk, chat.as_deref()),
    };
    serde_json::to_value(listed).map_err(|e| CmdError::Failed(e.to_string()))
}

fn filter(s: &mut Session, v: &Value) -> CmdResult {
    let filter = p::req_str(v, "filter")?;
    let filter = ChatFilter::from_code(filter)
        .filter(|f| *f != ChatFilter::Hidden)
        .ok_or_else(|| CmdError::Params("`filter` is one of all, unread, favorites, archived".into()))?;
    s.talk_chats.filter = filter;
    Ok(json!({"filter": filter.code()}))
}

/// The `chat` param, required.
fn chat_of(v: &Value) -> Result<&str, CmdError> {
    chat_param(v)?.ok_or_else(|| CmdError::Params("`chat` (a conversation's id) is required".into()))
}

fn on(v: &Value, k: &str) -> Result<bool, CmdError> {
    p::bool(v, k).ok_or_else(|| CmdError::Params(format!("`{k}` (true or false) is required")))
}

fn set(s: &mut Session, v: &Value, setting: ChatSetting) -> CmdResult {
    s.talk_set(chat_of(v)?, setting)?;
    Ok(json!({}))
}

/// The `message` a conversation is read up to, when it's given: with `read` true alone.
pub(crate) fn up_to(v: &Value, read: bool) -> Result<Option<&str>, CmdError> {
    match v.get("message") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(m)) if read && !m.is_empty() => Ok(Some(m)),
        Some(_) => Err(CmdError::Params("`message` goes with \"read\": true, a message's id".into())),
    }
}

fn set_read(s: &mut Session, v: &Value) -> CmdResult {
    let read = on(v, "read")?;
    if let Some(message) = up_to(v, read)? {
        let last = message.parse::<i64>().ok().filter(|n| *n > 0);
        let last = last.ok_or_else(|| CmdError::Params("`message` must be one of the conversation's messages".into()))?;
        let chat = chat_of(v)?;
        if s.talk_chats.room(chat).is_none() {
            return Err(CmdError::Params("that conversation isn't listed".into()));
        }
        s.talk_send_mark_read(chat, last);
        return Ok(json!({}));
    }
    set(s, v, if read { ChatSetting::Read } else { ChatSetting::Unread })
}

fn set_favorite(s: &mut Session, v: &Value) -> CmdResult {
    let on = on(v, "on")?;
    set(s, v, ChatSetting::Favorite(on))
}

fn set_notify(s: &mut Session, v: &Value) -> CmdResult {
    let level = p::str(v, "level")
        .and_then(NotifyLevel::from_code)
        .filter(|l| *l != NotifyLevel::Default)
        .ok_or_else(|| CmdError::Params("`level` is one of all, mentions, never".into()))?;
    set(s, v, ChatSetting::Notify(level))
}

fn set_calls(s: &mut Session, v: &Value) -> CmdResult {
    let on = on(v, "on")?;
    set(s, v, ChatSetting::Calls(on))
}

fn set_archived(s: &mut Session, v: &Value) -> CmdResult {
    let on = on(v, "on")?;
    set(s, v, ChatSetting::Archived(on))
}

fn rename(s: &mut Session, v: &Value) -> CmdResult {
    let name = p::req_str(v, "name")?.to_string();
    set(s, v, ChatSetting::Name(name))
}

fn describe(s: &mut Session, v: &Value) -> CmdResult {
    let text = p::req_str(v, "text")?.to_string();
    set(s, v, ChatSetting::Description(text))
}

fn remove(s: &mut Session, v: &Value, what: Removal) -> CmdResult {
    s.talk_remove(chat_of(v)?, what)?;
    Ok(json!({}))
}

fn clear_history(s: &mut Session, v: &Value) -> CmdResult {
    remove(s, v, Removal::ClearHistory)
}

fn leave(s: &mut Session, v: &Value) -> CmdResult {
    remove(s, v, Removal::Leave)
}

fn delete_conversation(s: &mut Session, v: &Value) -> CmdResult {
    remove(s, v, Removal::Delete)
}
