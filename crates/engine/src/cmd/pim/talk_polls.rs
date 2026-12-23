// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: polls and voice messages in the open Talk conversation (the Talk module). Reading a
//! poll and fetching a shared sound change nothing; making a poll, voting, ending one and sending
//! a voice message reach other people: each asks an agent first. None of them opens the
//! microphone: only the window records, on the user's click, and `talk.sendVoice` sends a file,
//! never one of the window's recordings but for the window itself.
//! Every param is checked before anything is asked.

use quatrelle_model::pim::talk::{NewPoll, POLL_OPTIONS_MAX, POLL_OPTIONS_READ, Place};

use super::talk_rooms::chat_param;
use super::talk_threads::number;
use super::*;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.poll", "Read a poll", MODULE, poll)
            .params(r#"{"chat": string (the open conversation), "poll": string (a poll's number, as one of its messages says it)} → {"asked": bool}; once read it is shown in the conversation (no command gives it back)"#)
            .when(polls),
        CommandSpec::new("talk.createPoll", "Create a poll", MODULE, create)
            .params(r#"{"chat": string (the open conversation, a group's or a public one), "question": string (at most 1,000 characters), "options": [string] (2 to 20 different answers, at most 500 characters each), "anonymous"?: bool (nobody sees who voted for what), "multiple"?: bool (several answers can be chosen), "thread"?: string (as talk.send's)} → {"ask": number} (online only, asked once; how it went is said in the window alone)"#)
            .when(polls)
            .asks(),
        CommandSpec::new("talk.vote", "Vote", MODULE, vote)
            .params(r#"{"chat": string (the open conversation), "poll": string (a poll read with talk.poll, not ended), "options": [number] (the answers chosen, by their place from 0, in place of the vote before; empty: the vote taken back)} → {"ask": number} (online only)"#)
            .when(polls)
            .asks(),
        CommandSpec::new("talk.closePoll", "End the poll", MODULE, end)
            .params(r#"{"chat": string (the open conversation), "poll": string (a poll of the user's, or of a conversation they moderate)} → {"ask": number} (for everyone, for good; online only)"#)
            .when(polls)
            .asks(),
        CommandSpec::new("talk.sendVoice", "Send a voice message", MODULE, send_voice)
            .params(r#"{"chat": string (the open conversation), "path": string (a WAV file's full path, at most 25 MB; not a recording of Quatrelle's window, which the user sends from there), "replyTo"?: string (a message of the conversation that can be answered), "silent"?: bool (nobody is notified, if the server has `media-caption`), "thread"?: string (as talk.send's)} → {"ask": number} (nothing is recorded: the file is sent as it is; online only)"#)
            .when(|s| s.talk_voice_unavailable())
            .asks(),
        CommandSpec::new("talk.listen", "Listen", MODULE, listen)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages), "attachment": string (its shared sound's id)} → {"asked": bool}; its bytes are fetched from the user's own server for the window to play, nothing is saved"#)
            .when(|s| s.talk_listen_unavailable()),
    ]
}

fn polls(s: &Session) -> Option<&'static str> {
    s.talk_polls_unavailable()
}

/// The `chat` param, required.
fn chat_of(v: &Value) -> Result<&str, CmdError> {
    chat_param(v)?.ok_or_else(|| CmdError::Params("`chat` (a conversation's id) is required".into()))
}

/// The param `k`: an id of 1 to 255 bytes.
fn id_of<'a>(v: &'a Value, k: &str) -> Result<&'a str, CmdError> {
    p::str(v, k).filter(|t| !t.is_empty() && t.len() <= 255).ok_or_else(|| CmdError::Params(format!("`{k}` (an id) is required")))
}

/// A param that is a boolean when it is there; false when it isn't.
fn switch(v: &Value, k: &str) -> Result<bool, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CmdError::Params(format!("`{k}` must be true or false"))),
    }
}

/// The `options` param, a list of at most `most`, each read by `of`.
fn options_of<T>(v: &Value, most: usize, of: impl Fn(&Value) -> Option<T>) -> Result<Vec<T>, CmdError> {
    let given = v.get("options").and_then(Value::as_array).ok_or_else(|| CmdError::Params("`options` (a list) is required".into()))?;
    if given.len() > most {
        return Err(CmdError::Params(format!("`options` holds at most {most}")));
    }
    given.iter().map(of).collect::<Option<Vec<T>>>().ok_or_else(|| CmdError::Params("`options` holds something that isn't an answer".into()))
}

fn poll(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_ask_poll(chat_of(v)?, id_of(v, "poll")?)?}))
}

fn create(s: &mut Session, v: &Value) -> CmdResult {
    let poll = NewPoll {
        question: p::req_str(v, "question")?.to_string(),
        options: options_of(v, POLL_OPTIONS_MAX, |o| o.as_str().map(str::to_string))?,
        anonymous: switch(v, "anonymous")?,
        multiple: switch(v, "multiple")?,
    };
    poll.check().map_err(|e| CmdError::Params(e.said().into()))?;
    let chat = chat_of(v)?;
    let place = s.talk_in_thread(chat, Place::default(), number(v, "thread")?, None)?;
    Ok(json!({"ask": s.talk_make_poll(chat, poll.trimmed(), place)?}))
}

fn vote(s: &mut Session, v: &Value) -> CmdResult {
    let options = options_of(v, POLL_OPTIONS_READ, |o| o.as_u64().and_then(|n| u32::try_from(n).ok()))?;
    Ok(json!({"ask": s.talk_vote(chat_of(v)?, id_of(v, "poll")?, options)?}))
}

fn end(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"ask": s.talk_end_poll(chat_of(v)?, id_of(v, "poll")?)?}))
}

fn send_voice(s: &mut Session, v: &Value) -> CmdResult {
    let chat = chat_of(v)?;
    let place = super::talk_chat::place(s, chat, v, true)?;
    Ok(json!({"ask": s.talk_send_voice(chat, p::req_str(v, "path")?, place)?}))
}

fn listen(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_ask_sound(chat_of(v)?, id_of(v, "message")?, id_of(v, "attachment")?)?}))
}
