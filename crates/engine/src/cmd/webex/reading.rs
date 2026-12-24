// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Webex's chat switched on or off, its list, a space opened, how far it is read, and its
//! settings. Webex isn't told of the last two: they are kept on this computer. Every param is checked
//! before anything changes.

use quatrelle_model::pim::teams::{ChatFilter, ChatSetting, NotifyLevel, check_ahead};
use quatrelle_model::pim::webex::{Mark, webex_id_ok};

use super::*;
use crate::ChatService;

/// Which spaces the list shows (`webex.filter`): none is archived nor hidden.
const FILTERS: [ChatFilter; 3] = [ChatFilter::All, ChatFilter::Unread, ChatFilter::Favorites];

/// The most rows said to be on screen at once.
const ROWS: usize = 100;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("webex.chat", "Use Webex messaging", OPTIONS, chat)
            .params(r#"{"on": bool (read and write your Webex spaces in Quatrelle; its permissions are asked for by the next webex.signIn), "deleteCopy"?: bool (with "on": false, delete the copy of the messages kept on this computer too, with what waits to be sent)} → {"on": bool, "allowed": bool (a sign-in was given its permissions)}"#)
            .asks(),
        CommandSpec::new("webex.localNoted", "Note on local settings read", MODULE, |s, _| {
            s.prefs.webex_chat.noted = true;
            Ok(json!({}))
        })
        .params(r#"{} (the note that a space's settings stay on this computer was read: it isn't shown again; kept as a preference)"#),
        CommandSpec::new("webex.open", "Open a conversation", MODULE, open)
            .params(r#"{"chat": string (a listed space's id) | null (none)}"#)
            .when(ready),
        CommandSpec::new("webex.older", "Older messages", MODULE, older)
            .params(r#"{"chat": string (the open space)} → {"asked": bool}"#)
            .when(ready),
        CommandSpec::new("webex.visible", "Conversations shown", MODULE, visible)
            .params(r#"{"chats": [string] (the ids of the listed spaces on screen, at most 100, none once the list isn't: who is in those nobody checked is read, to say who is from outside)} → {"asked": bool (they aren't the ones last told)}"#)
            .when(ready),
        CommandSpec::new("webex.filter", "Filter", MODULE, filter)
            .params(r#"{"filter": "all" | "unread" | "favorites"} (which spaces the list shows; the one open stays open)"#)
            .when(ready),
        CommandSpec::new("webex.actions", "Conversation actions", MODULE, actions)
            .params(r#"{"chat"?: string (a listed space's id; without it, the open one, if any), "message"?: string (one of the open space's messages: what it offers instead, empty for one that offers nothing)} → as teams.actions"#),
        CommandSpec::new("webex.setRead", "Mark as read or unread", MODULE, set_read)
            .params(r#"{"chat": string (a listed space's id), "read": bool (false: unread; the open one then stays unread while on screen, until it is opened again), "message"?: string (with "read": true, one of its messages: read up to it only, never back)} (kept on this computer only: Webex and the user's other devices never see it)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.setFavorite", "Add to or remove from Favorites", MODULE, set_favorite)
            .params(r#"{"chat": string (a listed space's id), "on": bool} (favourites come first in the list; as webex.setRead, on this computer only)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.setNotify", "Notifications", MODULE, set_notify)
            .params(r#"{"chat": string (a listed space's id), "level": "default" (File › Options › Notifications) | "all" | "mentions" | "never"} (what of its news Quatrelle announces; as webex.setRead, on this computer only)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("webex.mute", "Mute or unmute", MODULE, mute)
            .params(r#"{"chat": string (a listed space's id), "until": number (seconds since 1970: after now, at most a year ahead; 0 lifts the mute)} (nothing of its news is announced until then; as webex.setRead, on this computer only)"#)
            .when(ready)
            .asks(),
    ]
}

fn chat(s: &mut Session, v: &Value) -> CmdResult {
    let on = flag(v, "on")?;
    let delete_copy = switch(v, "deleteCopy")?.unwrap_or(false);
    if on && delete_copy {
        return Err(CmdError::Params("`deleteCopy` goes with \"on\": false".into()));
    }
    s.webex_switch(on, delete_copy)?;
    Ok(json!({"on": s.prefs.webex_chat.on, "allowed": s.prefs.webex_chat.allowed}))
}

fn open(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        Some(Value::Null) => None,
        _ => Some(listed(s, v)?),
    };
    s.webex_show(chat.clone());
    Ok(json!({"chat": chat}))
}

fn older(s: &mut Session, v: &Value) -> CmdResult {
    opened(s, v)?;
    Ok(json!({"asked": s.webex_older()?}))
}

fn visible(s: &mut Session, v: &Value) -> CmdResult {
    let given = v.get("chats").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`chats` (a list of ids) is required".into()))?;
    if given.len() > ROWS {
        return Err(CmdError::Params(format!("at most {ROWS} conversations at once")));
    }
    let id = |c: &Value| c.as_str().filter(|id| webex_id_ok(id)).map(str::to_string);
    let chats: Option<Vec<String>> = given.iter().map(id).collect();
    let chats = chats.ok_or_else(|| CmdError::Params("`chats` are ids of Webex's".into()))?;
    Ok(json!({"asked": s.webex_show_rows(chats)}))
}

fn filter(s: &mut Session, v: &Value) -> CmdResult {
    let filter = ChatFilter::from_code(p::req_str(v, "filter")?)
        .filter(|f| FILTERS.contains(f))
        .ok_or_else(|| CmdError::Params("`filter` is one of all, unread, favorites".into()))?;
    s.webex_chats.filter = filter;
    Ok(json!({"filter": filter.code()}))
}

fn actions(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        None | Some(Value::Null) => s.webex_chats.open.clone(),
        Some(_) => Some(listed(s, v)?),
    };
    let entries = match v.get("message") {
        None | Some(Value::Null) => s.chat_actions(ChatService::Webex, chat.as_deref()),
        Some(Value::String(m)) if webex_id_ok(m) => s.message_actions(ChatService::Webex, chat.as_deref().unwrap_or_default(), m),
        Some(_) => return Err(CmdError::Params("`message` must be a message's id".into())),
    };
    serde_json::to_value(entries).map_err(|e| CmdError::Failed(e.to_string()))
}

fn set_read(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, read) = (listed(s, v)?, flag(v, "read")?);
    let mark = match crate::cmd::pim::up_to(v, read)? {
        Some(message) if webex_id_ok(message) => Mark::UpTo(message.to_string()),
        Some(_) => return Err(CmdError::Params("`message` must be a message's id".into())),
        None if read => Mark::All,
        None => Mark::Unread,
    };
    s.webex_mark(&chat, mark)?;
    Ok(json!({}))
}

fn set_favorite(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, on) = (listed(s, v)?, flag(v, "on")?);
    s.webex_keep(&chat, ChatSetting::Favorite(on))?;
    Ok(json!({}))
}

fn set_notify(s: &mut Session, v: &Value) -> CmdResult {
    let chat = listed(s, v)?;
    let level =
        NotifyLevel::from_code(p::req_str(v, "level")?).ok_or_else(|| CmdError::Params("`level` is one of default, all, mentions, never".into()))?;
    s.webex_keep(&chat, ChatSetting::Notify(level))?;
    Ok(json!({}))
}

fn mute(s: &mut Session, v: &Value) -> CmdResult {
    let chat = listed(s, v)?;
    let until = p::i64(v, "until").ok_or_else(|| CmdError::Params("`until` (seconds since 1970, or 0) is required".into()))?;
    if until != 0 {
        check_ahead(until, s.clock.now).map_err(|why| CmdError::Params(why.into()))?;
    }
    s.webex_keep(&chat, ChatSetting::MuteUntil(until))?;
    Ok(json!({}))
}
