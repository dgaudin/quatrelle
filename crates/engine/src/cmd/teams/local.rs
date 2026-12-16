// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: a Teams chat's settings that Teams doesn't keep, kept on this computer only (a
//! favourite, its notifications, a mute, archived, a message's reminder). Teams, its application
//! and the user's other devices never see them. Each is shown at once, handed to the worker with no
//! network, and put back and said when it can't be kept; each asks an agent first. Every param is
//! checked before anything changes.

use quatrelle_model::pim::teams::{ChatSetting, NotifyLevel};

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("teams.setFavorite", "Add to or remove from Favorites", MODULE, set_favorite)
            .params(r#"{"chat": string (a listed conversation's id), "on": bool} (favourites come first in the list; kept on this computer only: Teams and the user's other devices never see it; shown at once, put back and said when it can't be kept)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.setNotify", "Notifications", MODULE, set_notify)
            .params(r#"{"chat": string (a listed conversation's id), "level": "default" (the account's own, File › Options › Teams) | "all" | "mentions" | "never"} (what of its news Quatrelle announces; as teams.setFavorite)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.mute", "Mute or unmute", MODULE, mute)
            .params(r#"{"chat": string (a listed conversation's id), "until": number (seconds since 1970: after now, at most a year ahead; 0 lifts the mute)} (nothing of its news is announced until then; as teams.setFavorite)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.setArchived", "Archive or unarchive", MODULE, set_archived)
            .params(r#"{"chat": string (a listed conversation's id), "on": bool} (archived, it leaves the list's "all" for "archived", and a new message leaves it there; open, it stays open; as teams.setFavorite)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.remind", "Set or remove a reminder", MODULE, remind)
            .params(r#"{"chat": string (a listed conversation), "message": string (one of its messages), "at": number (when, in seconds since 1970: after now, at most a year ahead; 0: the reminder kept on it taken off)} (it comes due in the Reminders window, after a restart too; as teams.setFavorite)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.localNoted", "Note on local settings read", MODULE, local_noted)
            .params(r#"{} (the note that these settings stay on this computer was read: it isn't shown again; kept as a preference)"#),
    ]
}

fn local_noted(s: &mut Session, _: &Value) -> CmdResult {
    s.prefs.teams_local_noted = true;
    Ok(json!({}))
}

fn flag(v: &Value, k: &str) -> Result<bool, CmdError> {
    p::bool(v, k).ok_or_else(|| CmdError::Params(format!("`{k}` (true or false) is required")))
}

fn time(v: &Value, k: &str) -> Result<i64, CmdError> {
    p::i64(v, k).ok_or_else(|| CmdError::Params(format!("`{k}` (seconds since 1970, or 0) is required")))
}

fn set_favorite(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, on) = (id_param(v, "chat")?, flag(v, "on")?);
    s.teams_set_local(chat, ChatSetting::Favorite(on))?;
    Ok(json!({}))
}

fn set_notify(s: &mut Session, v: &Value) -> CmdResult {
    let chat = id_param(v, "chat")?;
    let level =
        NotifyLevel::from_code(p::req_str(v, "level")?).ok_or_else(|| CmdError::Params("`level` is one of default, all, mentions, never".into()))?;
    s.teams_set_local(chat, ChatSetting::Notify(level))?;
    Ok(json!({}))
}

fn mute(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, until) = (id_param(v, "chat")?, time(v, "until")?);
    s.teams_set_local(chat, ChatSetting::MuteUntil(until))?;
    Ok(json!({}))
}

fn set_archived(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, on) = (id_param(v, "chat")?, flag(v, "on")?);
    s.teams_set_local(chat, ChatSetting::Archived(on))?;
    Ok(json!({}))
}

fn remind(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, message, at) = (id_param(v, "chat")?, id_param(v, "message")?, time(v, "at")?);
    s.teams_set_local(chat, ChatSetting::Remind { message: message.to_string(), at })?;
    Ok(json!({}))
}
