// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Talk meetings in appointments, made on an account's Nextcloud server (the
//! appointment window). The engine only asks: the worker's thread calls Nextcloud, and its
//! answers wait in [`Session::talk_take_answer`] for the window that asked.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::{Job, TalkFields};

use super::*;
use crate::TalkAsk;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.createMeeting", "Talk meeting", "Appointment › Meeting", create)
            .params(r#"{"account"?: string (whose Nextcloud server makes it; default: the current account's, else the only account with one), "summary": string, "start": "YYYY-MM-DD[THH:MM]", "end"?: …, "allDay"?: bool, "repeat"?: "daily"|"weekly"|"monthly"|"yearly"|RRULE} → {"ask": number}; the meeting's link goes to the appointment window that asked (no command gives it back)"#)
            .asks(),
        CommandSpec::new("talk.updateMeeting", "Update Talk meeting", "Appointment › Meeting", update)
            .params(r#"{"account": string, "link": string (the meeting's link, on that account's Nextcloud server), … as talk.createMeeting}"#)
            .asks(),
        CommandSpec::new("talk.deleteMeeting", "Delete Talk meeting", "Appointment › Meeting", delete)
            .params(r#"{"account": string, "link": string (the meeting's link, on that account's Nextcloud server)} | {"ask": number (its window closed before the answer was taken)}"#)
            .asks(),
    ]
}

/// The account named, which must be there.
fn named_account(s: &Session, v: &Value) -> Result<String, CmdError> {
    let id = p::req_str(v, "account")?;
    if s.account(id).is_none() {
        return Err(CmdError::Params(format!("no account `{id}`")));
    }
    Ok(id.to_string())
}

/// The account's settings, when it has a Nextcloud server and is signed in to it.
fn signed_in(s: &Session, account: &str) -> Result<AccountConfig, CmdError> {
    let config = s.account(account).map(|a| a.config.clone()).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
    if config.nextcloud.is_none() {
        return Err(CmdError::Disabled("set the account's Nextcloud server in File › Info first".into()));
    }
    if !s.nextcloud_signed_in(account) {
        return Err(CmdError::Disabled("sign in to Nextcloud in File › Info first".into()));
    }
    Ok(config)
}

/// The meeting's fields from the params.
fn fields_of(s: &Session, v: &Value) -> Result<TalkFields, CmdError> {
    if p::str(v, "summary").is_none_or(|t| t.trim().is_empty()) || v.get("start").is_none() {
        return Err(CmdError::Params("a Talk meeting needs a title and a start".into()));
    }
    Ok(TalkFields::of(&event_from(s, v, CalEvent::default())?))
}

/// The title and the start a meeting's params give; none for ones no meeting can be made with.
pub(crate) fn meeting_given(s: &Session, v: &Value) -> Option<(String, i64)> {
    fields_of(s, v).ok().map(|f| (f.title, f.start))
}

/// `link`, when it is a Talk link on the account's Nextcloud server.
fn link_on(s: &Session, account: &str, v: &Value) -> Result<String, CmdError> {
    let link = p::req_str(v, "link")?;
    match s.talk_on(account, link) {
        Some(_) => Ok(link.to_string()),
        None => Err(CmdError::Params("`link` is not a Talk meeting on the account's Nextcloud server".into())),
    }
}

fn create(s: &mut Session, v: &Value) -> CmdResult {
    let fields = fields_of(s, v)?;
    let account = match p::str(v, "account") {
        Some(_) => named_account(s, v)?,
        None => {
            let current = s.current_account().map(|a| a.config.id.clone()).unwrap_or_default();
            match s.talk_server_for(&current) {
                Some(a) => a,
                None if s.talk_servers().is_empty() => {
                    return Err(CmdError::Disabled("set a Nextcloud server in an account's File › Info first".into()));
                }
                None => return Err(CmdError::Disabled("say which account's Nextcloud server makes it (`account`)".into())),
            }
        }
    };
    let config = signed_in(s, &account)?;
    let caps = s.nextcloud_of(&account).and_then(|n| n.caps.clone());
    if caps.as_ref().is_some_and(|c| !c.talk) {
        return Err(CmdError::Disabled("this Nextcloud server doesn't have Talk".into()));
    }
    let ask = s.talk_ask(TalkAsk { account, fields: fields.clone(), abandoned: false })?;
    // A conversation that belongs to the event only where Talk can make one.
    s.push_job(Job::TalkCreate { ask, account: config, fields, event_room: caps.is_some_and(|c| c.event_rooms) });
    Ok(json!({"ask": ask}))
}

fn update(s: &mut Session, v: &Value) -> CmdResult {
    let account = named_account(s, v)?;
    let link = link_on(s, &account, v)?;
    let after = fields_of(s, v)?;
    let config = signed_in(s, &account)?;
    let before = s.talk.sent.get(&link).cloned().unwrap_or_default();
    if !s.talk_send(config, link.clone(), before, after) {
        return Err(CmdError::Disabled("too many Talk meeting updates are on their way: try again shortly".into()));
    }
    Ok(json!({"link": link}))
}

fn delete(s: &mut Session, v: &Value) -> CmdResult {
    if let Some(ask) = p::u64(v, "ask") {
        // The window closed: a creation still on its way is deleted when it answers, and an
        // answer nobody took has a conversation that nothing will ever hold, deleted with the
        // account that made it.
        if let Some(a) = s.talk.asks.get_mut(&ask) {
            a.abandoned = true;
        } else if let Some((account, Ok(m))) = s.talk_take_answer(ask)
            && let Some(config) = s.talk_on(&account, &m.link)
        {
            s.talk_delete(config, m.link);
        }
        return Ok(json!({}));
    }
    let account = named_account(s, v)?;
    let link = link_on(s, &account, v)?;
    let config = signed_in(s, &account)?;
    s.talk_delete(config, link);
    Ok(json!({}))
}
