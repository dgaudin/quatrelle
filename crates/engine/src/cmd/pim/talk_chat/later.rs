// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: the user's messages that the server sends later (`talk.scheduled`, `talk.schedule`,
//! `talk.reschedule`, `talk.unschedule`). A text and a time are checked before anything is asked
//! ([`NewLater::check`]), and one is only changed or deleted by the number the list gave. Reading the
//! list changes nothing; an agent is asked about the rest first.

use quatrelle_model::pim::talk::{NewLater, Place};

use super::*;

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.scheduled", "Scheduled messages", MODULE, scheduled)
            .params(r#"{"chat": string (a listed conversation's id)} → {"ask": number}; the user's messages that wait there to be sent later are read, for talk.reschedule and talk.unschedule to take one by its number (no command gives the list back), if the server has `scheduled-messages`"#)
            .when(ready),
        CommandSpec::new("talk.schedule", "Send later", MODULE, schedule)
            .params(r#"{"chat": string (a listed conversation's id), "text": string (within the server's limit), "mentions"?: [[from, to, id]] (as talk.send's), "at": number (seconds since 1970, in the future, at most a year ahead), "replyTo"?: string (a message of that conversation, then the open one, that can be answered), "silent"?: bool (nobody is notified, if the server has `silent-send`), "thread"?: string (as talk.send's, of the open conversation)} → {"ask": number} (the server sends it, sometimes a few minutes late, Quatrelle open or not; online only, asked once)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.reschedule", "Change a scheduled message", MODULE, reschedule)
            .params(r#"{"chat": string (a conversation whose scheduled messages were read), "scheduled": string (the number of one of them), "text": string (its new words, a mention written @"id"), "at": number (as talk.schedule's), "silent"?: bool (without it, as it is)} → {"ask": number} (what it answers stays; online only)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.unschedule", "Delete a scheduled message", MODULE, unschedule)
            .params(r#"{"chat": string (as talk.reschedule's), "scheduled": string (as talk.reschedule's)} → {"ask": number} (it is not sent; online only)"#)
            .when(ready)
            .asks(),
    ]
}

/// `text` to be sent in `chat` at the param `at`, once checked.
fn later(s: &Session, chat: &str, v: &Value, text: String, place: Place) -> Result<NewLater, CmdError> {
    let at = p::i64(v, "at").ok_or_else(|| CmdError::Params("`at` (seconds since 1970) is required".into()))?;
    if text.trim().is_empty() {
        return Err(CmdError::Params("`text` is empty".into()));
    }
    let longest = s.talk_longest(s.talk_chats.account_of(chat).unwrap_or_default());
    let later = NewLater { text, at, place };
    later.check(s.clock.now, longest).map_err(|why| CmdError::Params(why.said().into()))?;
    Ok(later)
}

fn scheduled(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_ask_laters(id_param(v, "chat")?)?}))
}

fn schedule(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, text) = (id_param(v, "chat")?, p::req_str(v, "text")?);
    let place = place(s, chat, v, false)?;
    let later = later(s, chat, v, s.talk_written(text, v.get("mentions"))?, place)?;
    Ok(json!({"ask": s.talk_schedule(chat, later, v)?}))
}

fn reschedule(s: &mut Session, v: &Value) -> CmdResult {
    let (chat, id, text) = (id_param(v, "chat")?, id_param(v, "scheduled")?, p::req_str(v, "text")?);
    let silent = match v.get("silent") {
        None | Some(Value::Null) => s.talk_chats.later(chat, id).is_some_and(|l| l.silent),
        Some(_) => switch(v, "silent")?,
    };
    let later = later(s, chat, v, text.to_string(), Place { silent, ..Place::default() })?;
    Ok(json!({"ask": s.talk_reschedule(chat, id, Some(later))?}))
}

fn unschedule(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_reschedule(id_param(v, "chat")?, id_param(v, "scheduled")?, None)?}))
}
