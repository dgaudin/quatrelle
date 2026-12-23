// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: the conversations a server opens to its users (`talk.openRooms`), one joined
//! (`talk.joinRoom`), and the user's conversation with themself (`talk.note`). Looking for them
//! changes nothing; joining one is seen by its people, and an agent is asked about both first.

use quatrelle_model::pim::talk::{LISTED_TERM, ROOM_PASSWORD, valid_token};

use super::*;
use crate::session::pim::TalkNoted;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.openRooms", "Open conversations", MODULE, open_rooms)
            .params(r#"{"account": string (whose Nextcloud server), "query"?: string (at most 64 characters; without it, all of them)} → {"ask": number}; the conversations its users can join without being added are listed in the window, those an AI agent looks for are not; no command gives them back, and talk.joinRoom then takes one by its token, if the server has `listable-rooms`"#)
            .when(ready),
        CommandSpec::new("talk.joinRoom", "Join a conversation", MODULE, join_room)
            .params(r#"{"account": string (whose Nextcloud server), "token": string (of a conversation talk.openRooms found), "password"?: string (when it asks for one)} → {"ask": number} (the user becomes one of its participants, for good; online only)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.note", "Note to self", MODULE, note)
            .params(r#"{"account"?: string (whose Nextcloud server; default: the current account's, else the first that has one)} → {"chat": string} (the user's conversation with themself, now open) | {"ask": number} (it is made, then opens), if the server has `note-to-self`"#)
            .when(ready)
            .asks(),
    ]
}

fn open_rooms(s: &mut Session, v: &Value) -> CmdResult {
    let query = match v.get("query") {
        None | Some(Value::Null) => "",
        Some(Value::String(q)) => q.trim(),
        Some(_) => return Err(CmdError::Params("`query` must be a string".into())),
    };
    if query.chars().count() > LISTED_TERM || query.chars().any(char::is_control) {
        return Err(CmdError::Params(format!("`query` is at most {LISTED_TERM} characters on one line")));
    }
    Ok(json!({"ask": s.talk_look_for_rooms(p::req_str(v, "account")?, query)?}))
}

fn join_room(s: &mut Session, v: &Value) -> CmdResult {
    let (account, token) = (p::req_str(v, "account")?, p::req_str(v, "token")?);
    if !valid_token(token) {
        return Err(CmdError::Params("`token` names a conversation `talk.openRooms` found".into()));
    }
    let password = match v.get("password") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) if (1..=ROOM_PASSWORD).contains(&t.chars().count()) => p::secret(v, "password"),
        Some(_) => return Err(CmdError::Params(format!("`password` is 1 to {ROOM_PASSWORD} characters"))),
    };
    Ok(json!({"ask": s.talk_enter(account, token, password)?}))
}

fn note(s: &mut Session, v: &Value) -> CmdResult {
    let account = match v.get("account") {
        None | Some(Value::Null) => None,
        Some(Value::String(a)) => Some(a.as_str()),
        Some(_) => return Err(CmdError::Params("`account` must be an account's id".into())),
    };
    Ok(match s.talk_open_note(account)? {
        TalkNoted::Chat(chat) => json!({"chat": chat}),
        TalkNoted::Asked(ask) => json!({"ask": ask}),
    })
}
