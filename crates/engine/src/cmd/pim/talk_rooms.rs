// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a Talk room's menu (the Talk module). What a room offers ([`Session::chat_actions`])
//! and which rooms the list shows: neither asks anything of the server nor changes a room. Every
//! param is checked before anything changes.

use quatrelle_model::pim::teams::ChatFilter;

use super::*;
use crate::ChatService;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.actions", "Conversation actions", MODULE, actions)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one, if any)} → [{"id": string, "command": string | null (the command it runs; null: the window's own), "params": object, "group": string, "possible": bool, "local": bool}] (what its menu offers, in order; an entry not possible now keeps its place)"#),
        CommandSpec::new("talk.filter", "Filter", MODULE, filter)
            .params(r#"{"filter": "all" (all but the archived) | "unread" | "favorites" | "archived"} (which conversations the list shows; the one open stays open)"#)
            .when(ready),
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
    serde_json::to_value(s.chat_actions(ChatService::Talk, chat.as_deref())).map_err(|e| CmdError::Failed(e.to_string()))
}

fn filter(s: &mut Session, v: &Value) -> CmdResult {
    let filter = p::req_str(v, "filter")?;
    let filter = ChatFilter::from_code(filter)
        .filter(|f| *f != ChatFilter::Hidden)
        .ok_or_else(|| CmdError::Params("`filter` is one of all, unread, favorites, archived".into()))?;
    s.talk_chats.filter = filter;
    Ok(json!({"filter": filter.code()}))
}
