// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: the threads of Talk's conversations (the Talk module), on a server that has them.
//! Reading them, opening one, going back in it and closing it change nothing: they are shown in the
//! window. Beginning one, renaming one for everyone and setting how it tells of its replies are asked
//! of an agent's user first. What is written in a thread goes by the commands that write in a
//! conversation (`talk.send`…), with `thread`, which must be the one open.
//! Every param is checked before anything is asked.

use quatrelle_model::pim::teams::NotifyLevel;

use super::talk_rooms::chat_param;
use super::*;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.threads", "Threads of the conversation", MODULE, threads)
            .params(r#"{"chat": string (the open conversation)} → {"asked": bool}; its threads are listed in the window (no command gives them back), if the server has `threads`"#)
            .when(ready),
        CommandSpec::new("talk.followedThreads", "Followed threads", MODULE, followed)
            .params(r#"{"show"?: bool (in place of the conversations, or no longer; without it, only read again)} → {"asked": bool}; the threads the user follows, in every conversation, are listed in the window (no command gives them back)"#)
            .when(ready),
        CommandSpec::new("talk.openThread", "Open the thread", MODULE, open)
            .params(r#"{"chat": string (a listed conversation's id, opened if it isn't), "thread": string (the id of the thread's first message), "message"?: string (one of its messages, to open it at)}; the thread is shown beside the conversation"#)
            .when(ready),
        CommandSpec::new("talk.closeThread", "Close the thread", MODULE, close)
            .params(r#"{"chat": string (the open conversation)}"#)
            .when(ready),
        CommandSpec::new("talk.olderInThread", "Older replies", MODULE, older)
            .params(r#"{"chat": string (the open conversation), "thread": string (the open thread)} → {"asked": bool} (its replies before the first shown)"#)
            .when(ready),
        CommandSpec::new("talk.startThread", "Start a thread", MODULE, start)
            .params(r#"{"chat": string (the open conversation), "title": string (at most 200 characters, for everyone), "text": string (its first message, at most the server's limit), "mentions"?: [[from, to, id]] (as talk.send's)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.renameThread", "Rename the thread", MODULE, rename)
            .params(r#"{"chat": string (a listed conversation's id), "thread": string (a thread of the user's, or of a conversation they moderate), "title": string (at most 200 characters, for everyone)} → {"ask": number} (online only)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.notifyThread", "Thread notifications", MODULE, notify)
            .params(r#"{"chat": string (a listed conversation's id), "thread": string (one of its threads), "level": "default" (as the conversation) | "all" | "mentions" | "never"} → {"ask": number} (online only)"#)
            .when(ready)
            .asks(),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_threads_unavailable()
}

/// The `chat` param, required.
fn chat_of(v: &Value) -> Result<&str, CmdError> {
    chat_param(v)?.ok_or_else(|| CmdError::Params("`chat` (a conversation's id) is required".into()))
}

/// The param `k`, a message's id, when it is there: digits as the server writes them, above 0.
pub(super) fn number(v: &Value, k: &str) -> Result<Option<i64>, CmdError> {
    let refused = || CmdError::Params(format!("`{k}` must be a message's id"));
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(t)) => t.parse::<i64>().ok().filter(|n| *n > 0 && n.to_string() == *t).map(Some).ok_or_else(refused),
        Some(_) => Err(refused()),
    }
}

/// The `thread` param, required.
fn thread_of(v: &Value) -> Result<i64, CmdError> {
    number(v, "thread")?.ok_or_else(|| CmdError::Params("`thread` (the id of its first message) is required".into()))
}

fn threads(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_ask_threads(chat_of(v)?)?}))
}

fn followed(s: &mut Session, v: &Value) -> CmdResult {
    let show = match v.get("show") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err(CmdError::Params("`show` must be true or false".into())),
    };
    Ok(json!({"asked": s.talk_ask_followed(show)?}))
}

fn open(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_open_thread(chat_of(v)?, thread_of(v)?, number(v, "message")?)?;
    Ok(json!({}))
}

fn close(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_close_thread(chat_of(v)?)?;
    Ok(json!({}))
}

fn older(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_older_in_thread(chat_of(v)?, thread_of(v)?)?}))
}

fn start(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, title, text) = (chat_of(v)?, p::req_str(v, "title")?, p::req_str(v, "text")?);
    let most = quatrelle_model::pim::talk::MAX_TEXT;
    if text.trim().is_empty() || text.chars().nth(most).is_some() {
        return Err(CmdError::Params(format!("`text` is a message of at most {most} characters")));
    }
    let written = s.talk_written(text, v.get("mentions"))?;
    Ok(json!({"local": s.talk_start_thread(chat, title, &written, text)?}))
}

fn rename(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_rename_thread(chat_of(v)?, thread_of(v)?, p::req_str(v, "title")?)?}))
}

fn notify(s: &mut Session, v: &Value) -> CmdResult {
    let level = p::str(v, "level").and_then(NotifyLevel::from_code).ok_or_else(|| {
        let levels: Vec<&str> = NotifyLevel::ALL.into_iter().map(NotifyLevel::code).collect();
        CmdError::Params(format!("`level` is one of {}", levels.join(", ")))
    })?;
    Ok(json!({"ask": s.talk_notify_thread(chat_of(v)?, thread_of(v)?, level)?}))
}
