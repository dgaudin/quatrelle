// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Teams with people of other organisations. A conversation begun in Teams itself, a stranger
//! accepted, a file that couldn't be shared shared on OneDrive's page or mailed, a meeting's conversation,
//! and who comes in to the meetings. Every param is checked here, before the session does anything; each
//! that reaches someone, opens something or lets someone in asks an agent first.
//!
//! What is hostile here: the params, an agent's or a script's. An address is one that can go in a link
//! ([`outside_address`]); a meeting's link one of Teams' own; who comes in and who presents, one of a closed
//! list, and nothing chosen when nothing is said: what isn't understood is refused, never taken for a choice.

use quatrelle_model::pim::teams::{
    Lobby, MeetingAccess, MeetingRef, NEW_CHAT_PEOPLE, OUTSIDE_MAX, Presenters, SEND_MAX, outside_address, teams_meeting_url, valid_teams_meeting_id,
};

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("teams.newInTeams", "Start a conversation in Teams", MODULE, new_in_teams)
            .params(r#"{"people": [string] (1 to 20 whole addresses, once each)} → {"url": string} (Teams' own page to begin a conversation with them, in the meetings browser's window: it can invite people Quatrelle can't write to; nothing is sent before the user does it there)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.accept", "Accept someone outside your organization", MODULE, accept)
            .params(r#"{"chat": string (a listed conversation someone outside the organization began, not accepted yet)} (their links and files come on, and they can be answered; they aren't told; not before Teams said who is there, or that it doesn't say)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.shareInOneDrive", "Share it in OneDrive", MODULE, share_in_onedrive)
            .params(r#"{"seq": number (a message of the open conversation that wasn't sent, its file not shared with someone outside the organization), "local"?: string (its local id, for one numbered 0)} → {"url": string} (the file's page on the user's OneDrive, in the browser: shared there once, teams.retry sends the message)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("teams.mailInstead", "Write an e-mail instead", MODULE, mail_instead)
            .params(r#"{"seq": number (a message of the open conversation that wasn't sent: its words and files), "local"?: string (its local id, for one numbered 0)} | {"people": [string] (1 to 20 whole addresses), "text"?: string (at most 80 KB)} → as mail.new (a new mail to them, the files attached, for the user to look over: nothing is sent)"#)
            .when(ready)
            // A file of the user's put in a mail to people outside.
            .asks(),
        CommandSpec::new("teams.meetingChat", "The meeting's conversation", MODULE, meeting_chat)
            .params(r#"{"joinUrl": string (the link that joins a Teams meeting)} → {"chat": string} (the listed conversation of that meeting; {} when there is none)"#)
            .when(ready),
        CommandSpec::new("calendar.teamsMeetingAccess", "Who comes in to your Teams meetings", "File › Options › Calendar", meetings_access)
            .params(r#"{"lobby": "onlyMe" | "organization" | "trusted" | "everyone" | null (who comes in without waiting), "presenters": "onlyMe" | "organization" | "everyone" | null} → the same (for the Teams meetings made from then on; null, or left out: what the organization decides)"#)
            // Strangers let in to every meeting to come.
            .asks(),
    ]
}

/// Whole addresses from the params: 1 to [`NEW_CHAT_PEOPLE`], each one that can go in a link, once whatever
/// its capitals.
pub(crate) fn addresses(v: &Value) -> Result<Vec<String>, CmdError> {
    let bad = || CmdError::Params(format!("`people` is 1 to {NEW_CHAT_PEOPLE} whole addresses, once each, at most {OUTSIDE_MAX} characters each"));
    let given = v.get("people").and_then(Value::as_array).filter(|g| (1..=NEW_CHAT_PEOPLE).contains(&g.len())).ok_or_else(bad)?;
    let mut out: Vec<String> = Vec::with_capacity(given.len());
    for a in given {
        let a = a.as_str().and_then(outside_address).ok_or_else(bad)?;
        if out.iter().any(|o| o.eq_ignore_ascii_case(a.as_str())) {
            return Err(bad());
        }
        out.push(a.as_str().to_string());
    }
    Ok(out)
}

fn new_in_teams(s: &mut Session, v: &Value) -> CmdResult {
    let people = addresses(v)?;
    Ok(json!({"url": s.teams_new_in_teams(&people)?}))
}

fn accept(s: &mut Session, v: &Value) -> CmdResult {
    let chat = id_param(v, "chat")?;
    if !s.teams.has_chat(chat) {
        return Err(CmdError::Params("that conversation isn't listed".into()));
    }
    s.teams_accept(chat)?;
    Ok(json!({}))
}

fn share_in_onedrive(s: &mut Session, v: &Value) -> CmdResult {
    let (seq, local) = outgoing_param(v)?;
    Ok(json!({"url": s.teams_share_in_onedrive(seq, local)?}))
}

fn mail_instead(s: &mut Session, v: &Value) -> CmdResult {
    match (v.get("seq"), v.get("people")) {
        (Some(_), None) => {
            let (seq, local) = outgoing_param(v)?;
            s.teams_mail_unsent(seq, local)
        }
        (None, Some(_)) => {
            let people = addresses(v)?;
            let text = match v.get("text") {
                None | Some(Value::Null) => "",
                Some(Value::String(t)) if t.len() <= SEND_MAX => t,
                Some(_) => return Err(CmdError::Params(format!("`text` is a string of at most {SEND_MAX} bytes"))),
            };
            s.teams_mail_people(&people, text)
        }
        _ => Err(CmdError::Params("`seq` (a message that wasn't sent) or `people` (whole addresses) is required".into())),
    }
}

fn meeting_chat(s: &mut Session, v: &Value) -> CmdResult {
    let url = p::str(v, "joinUrl").filter(|u| teams_meeting_url(u));
    let url = url.ok_or_else(|| CmdError::Params("`joinUrl` (a Teams meeting's own link) is required".into()))?;
    let chat = s.teams_meeting_chat(url)?;
    Ok(chat.map_or_else(|| json!({}), |chat| json!({"chat": chat})))
}

/// Who comes in and who presents, from `{"lobby"?, "presenters"?}` (null for none of the two): one of each
/// list, or none, which is what the organisation decides. Anything else is refused.
pub(crate) fn access(v: &Value) -> Result<MeetingAccess, CmdError> {
    if !(v.is_object() || v.is_null()) {
        return Err(CmdError::Params("who comes in and who presents are given as an object".into()));
    }
    fn one<T>(v: &Value, k: &str, of: fn(&str) -> Option<T>, all: &str) -> Result<Option<T>, CmdError> {
        match v.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(x) => x.as_str().and_then(of).map(Some).ok_or_else(|| CmdError::Params(format!("`{k}` is one of {all}, or null"))),
        }
    }
    Ok(MeetingAccess {
        lobby: one(v, "lobby", Lobby::of_id, "onlyMe, organization, trusted, everyone")?,
        presenters: one(v, "presenters", Presenters::of_id, "onlyMe, organization, everyone")?,
    })
}

/// The meeting `event.teamsMeeting`'s `access` names: by its id, or by the link that joins it.
pub(crate) fn meeting_named(v: &Value) -> Result<MeetingRef, CmdError> {
    match (p::str(v, "meeting"), p::str(v, "joinUrl")) {
        (Some(id), None) if valid_teams_meeting_id(id) => Ok(MeetingRef::Id { id: id.to_string() }),
        (None, Some(url)) if teams_meeting_url(url) => Ok(MeetingRef::Link { url: url.to_string() }),
        _ => Err(CmdError::Params("`meeting` (a Teams meeting's id) or `joinUrl` (a Teams meeting's own link) is required".into())),
    }
}

/// `event.teamsMeeting`'s `access`: read when neither who comes in nor who presents is given, else changed.
pub(super) fn meeting_access(s: &mut Session, v: &Value) -> CmdResult {
    let meeting = meeting_named(v)?;
    let set = Some(access(v)?).filter(|a| !a.is_unset());
    Ok(json!({"ask": s.teams_ask_meeting_access(meeting, set)?}))
}

fn meetings_access(s: &mut Session, v: &Value) -> CmdResult {
    s.prefs.teams_meeting_access = access(v)?;
    let a = s.prefs.teams_meeting_access;
    Ok(json!({"lobby": a.lobby.map(Lobby::id), "presenters": a.presenters.map(Presenters::id)}))
}
