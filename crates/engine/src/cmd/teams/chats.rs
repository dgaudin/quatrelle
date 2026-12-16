// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a Teams chat's menu (the Conversations module). What a chat offers
//! ([`Session::chat_actions`]) and which chats the list shows: neither asks anything of Graph nor
//! changes a chat. Every param is checked before anything changes.

use quatrelle_model::pim::teams::ChatFilter;

use super::*;
use crate::ChatService;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("teams.actions", "Conversation actions", MODULE, actions)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one, if any)} → [{"id": string, "command": string | null (the command it runs; null: the window's own), "params": object, "group": string, "possible": bool, "local": bool}] (what its menu offers, in order; an entry not possible now keeps its place)"#),
        CommandSpec::new("teams.filter", "Filter", MODULE, filter)
            .params(r#"{"filter": "all" | "unread"} (which conversations the list shows; the one open stays open)"#)
            .when(ready),
    ]
}

fn actions(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        None | Some(Value::Null) => s.teams.open.clone(),
        Some(Value::String(c)) if !c.is_empty() && c.len() <= MAX_ID && s.teams.has_chat(c) => Some(c.clone()),
        Some(Value::String(_)) => return Err(CmdError::Params("that conversation isn't listed".into())),
        Some(_) => return Err(CmdError::Params("`chat` must be a conversation's id".into())),
    };
    serde_json::to_value(s.chat_actions(ChatService::Teams, chat.as_deref())).map_err(|e| CmdError::Failed(e.to_string()))
}

fn filter(s: &mut Session, v: &Value) -> CmdResult {
    let filter = ChatFilter::from_code(p::req_str(v, "filter")?)
        .filter(|f| matches!(f, ChatFilter::All | ChatFilter::Unread))
        .ok_or_else(|| CmdError::Params("`filter` is all or unread".into()))?;
    s.teams.filter = filter;
    Ok(json!({"filter": filter.code()}))
}
