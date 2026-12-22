// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: who is written to in Talk and who is in its conversations (the Talk module).
//! Searching the directory and reading a conversation's people change nothing; beginning a
//! conversation, adding people, taking one out and making a moderator reach other people: each asks
//! an agent first. Someone is named by what the directory gave (`source` and `id`), or by their
//! number in the conversation, never by a name: two people can have the same.

use quatrelle_model::pim::talk::{MAX_PICKS, TalkSource};
use quatrelle_model::pim::teams::PEOPLE_QUERY_CHARS;

use super::talk_rooms::chat_param;
use super::*;
use crate::session::pim::TalkBegun;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.people", "Search the directory", MODULE, people)
            .params(r#"{"account": string (whose Nextcloud server), "query": string (at most 64 characters; empty: what was found is forgotten), "chat"?: string (a listed conversation: those in it are left out)} → {"asked": bool}; those the directory finds are shown under the window's "To:", those an AI agent looks for are not; no command gives them back, and talk.startWith and talk.addPeople then take them by their source and their id"#)
            .when(ready),
        CommandSpec::new("talk.startWith", "Start a conversation with people", MODULE, start_with)
            .params(r#"{"account": string (whose Nextcloud server), "people": [{"source": "user"|"group"|"team"|"email"|"federated", "id": string}] (1 to 20, as talk.people gave them), "name"?: string (a group's, at most 255 characters; without it, the names of its people), "text": string (the first message, within the server's limit)} → {"ask": number} | {"chat": string, "local": string} (the conversation of two there already, now open, the message sent to it). Online only, asked once; the conversation opens once it is made, and why it wasn't is said in the window alone"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.members", "People in a conversation", MODULE, members)
            .params(r#"{"chat": string (a listed conversation's id)} → {"ask": number}; its people are read, for the next commands to take one by their number (no command gives the list back; the window shows the one it asks for)"#)
            .when(ready),
        CommandSpec::new("talk.addPeople", "Add people", MODULE, add)
            .params(r#"{"chat": string (a listed conversation the user moderates, a group's or a public one of this server), "people": [{"source": …, "id": string}] (as talk.startWith's)} → {"ask": number} (each is added in turn; those the server refuses are named to the user, in the window or by a notification)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.removePerson", "Remove someone", MODULE, remove)
            .params(r#"{"chat": string (a conversation whose people were read), "person": number (one of them, not the user nor an owner)} → {"ask": number} (for a group or a team, those here only through it leave too; a refusal is said to the user)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.setModerator", "Make or unmake a moderator", MODULE, set_moderator)
            .params(r#"{"chat": string (a conversation whose people were read), "person": number (one of them, a user or a guest, not an owner), "on": bool} → {"ask": number}"#)
            .when(ready)
            .asks(),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_groups_unavailable()
}

/// The `chat` param, required.
fn chat_of(v: &Value) -> Result<&str, CmdError> {
    chat_param(v)?.ok_or_else(|| CmdError::Params("`chat` (a conversation's id) is required".into()))
}

/// The `people` param: 1 to [`MAX_PICKS`] entries of the directory, each a kind that can be added
/// and an id.
fn picks(v: &Value) -> Result<Vec<(TalkSource, String)>, CmdError> {
    let bad = || CmdError::Params(format!(r#"`people` is a list of 1 to {MAX_PICKS} {{"source", "id"}} the directory gave"#));
    let given = v.get("people").and_then(Value::as_array).filter(|l| (1..=MAX_PICKS).contains(&l.len())).ok_or_else(bad)?;
    let one = |p: &Value| {
        let source = TalkSource::from_code(p.get("source")?.as_str()?)?;
        let id = p.get("id")?.as_str().filter(|id| !id.is_empty() && id.len() <= 255)?;
        Some((source, id.to_string()))
    };
    given.iter().map(one).collect::<Option<Vec<_>>>().ok_or_else(bad)
}

/// The `person` param: a participant's number.
fn person(v: &Value) -> Result<i64, CmdError> {
    p::i64(v, "person").filter(|n| *n >= 1).ok_or_else(|| CmdError::Params("`person` (their number in the conversation) is required".into()))
}

fn people(s: &mut Session, v: &Value) -> CmdResult {
    let query = p::req_str(v, "query")?.trim();
    if query.chars().count() > PEOPLE_QUERY_CHARS || query.chars().any(char::is_control) {
        return Err(CmdError::Params(format!("`query` is at most {PEOPLE_QUERY_CHARS} characters on one line")));
    }
    let asked = s.talk_search_people(p::req_str(v, "account")?, query, chat_param(v)?)?;
    Ok(json!({"asked": asked}))
}

fn start_with(s: &mut Session, v: &Value) -> CmdResult {
    let name = match v.get("name") {
        None | Some(Value::Null) => "",
        Some(Value::String(n)) => n.as_str(),
        Some(_) => return Err(CmdError::Params("`name` must be a string".into())),
    };
    let begun = s.talk_start_with(p::req_str(v, "account")?, &picks(v)?, name, p::req_str(v, "text")?)?;
    Ok(match begun {
        TalkBegun::Chat { chat, local } => json!({"chat": chat, "local": local}),
        TalkBegun::Asked { ask } => json!({"ask": ask}),
    })
}

fn members(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_ask_members(chat_of(v)?)?}))
}

fn add(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_add_people(chat_of(v)?, &picks(v)?)?}))
}

fn remove(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_remove_person(chat_of(v)?, person(v)?)?}))
}

fn set_moderator(s: &mut Session, v: &Value) -> CmdResult {
    let on = p::bool(v, "on").ok_or_else(|| CmdError::Params("`on` (true or false) is required".into()))?;
    Ok(json!({"ask": s.talk_set_moderator(chat_of(v)?, person(v)?, on)?}))
}
