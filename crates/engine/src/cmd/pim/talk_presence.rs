// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: one's own presence in Talk (the status, its message, the ready-made messages). The
//! engine only asks: the Talk worker talks to the Nextcloud server, and what it reports is applied
//! by [`Session::talk_apply`]. Every param is checked before anything is asked; agents are asked
//! before a status or a message is changed (others see it), not before the ready-made messages are
//! read.

use quatrelle_model::pim::talk::StatusKind;

use super::*;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.setStatus", "Set your status", MODULE, set_status)
            .params(r#"{"status": "online"|"away"|"dnd"|"invisible", "account"?: string (whose Nextcloud server; default: the open conversation's, else the first with the user status app), "all"?: bool (every account with it)} → {"asks": [number]}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.setStatusMessage", "Set a status message", MODULE, set_message)
            .params(r#"{"message"?: string (one line, at most 80 characters), "icon"?: string (an emoji, at most 8 characters), "predefined"?: string (the id of a message talk.predefinedStatuses gave, instead of "message"), "clear"?: "never"|"today"|"week"|"30m"|"4h"… (minutes or hours, up to 400 days; a ready-made message's own time when none is said, else never), "account"?: string, "all"?: bool} → {"asks": [number]}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.clearStatusMessage", "Clear the status message", MODULE, clear_message)
            .params(r#"{"account"?: string, "all"?: bool} → {"asks": [number]}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.predefinedStatuses", "Ready-made status messages", MODULE, predefined)
            .params(r#"{"account"?: string} → {"ask": number}; the server's ready-made messages are listed in the status menu (no command gives them back)"#)
            .when(ready),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_status_unavailable()
}

/// A param that is a string when it is there (`null` is not there).
fn opt_str<'a>(v: &'a Value, k: &str) -> Result<Option<&'a str>, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(t)) => Ok(Some(t.as_str())),
        Some(_) => Err(CmdError::Params(format!("`{k}` must be a string"))),
    }
}

/// A param that is a boolean when it is there.
fn opt_bool(v: &Value, k: &str) -> Result<bool, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CmdError::Params(format!("`{k}` must be true or false"))),
    }
}

fn set_status(s: &mut Session, v: &Value) -> CmdResult {
    let kind = match p::req_str(v, "status")? {
        "online" => StatusKind::Online,
        "away" => StatusKind::Away,
        "dnd" => StatusKind::Dnd,
        "invisible" => StatusKind::Invisible,
        _ => return Err(CmdError::Params("`status` is one of online, away, dnd, invisible".into())),
    };
    let asks = s.talk_set_kind(kind, opt_str(v, "account")?, opt_bool(v, "all")?)?;
    Ok(json!({"asks": asks}))
}

fn set_message(s: &mut Session, v: &Value) -> CmdResult {
    let (message, predefined) = (opt_str(v, "message")?, opt_str(v, "predefined")?);
    if message.is_none() && predefined.is_none() {
        return Err(CmdError::Params("`message` (or `predefined`) is required".into()));
    }
    let icon = opt_str(v, "icon")?.unwrap_or_default();
    let asks = s.talk_set_message(message, icon, predefined, opt_str(v, "clear")?, opt_str(v, "account")?, opt_bool(v, "all")?)?;
    Ok(json!({"asks": asks}))
}

fn clear_message(s: &mut Session, v: &Value) -> CmdResult {
    let asks = s.talk_clear_message(opt_str(v, "account")?, opt_bool(v, "all")?)?;
    Ok(json!({"asks": asks}))
}

fn predefined(s: &mut Session, v: &Value) -> CmdResult {
    let ask = s.talk_ask_predefined(opt_str(v, "account")?)?;
    Ok(json!({"ask": ask}))
}
