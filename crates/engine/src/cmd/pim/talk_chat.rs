// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Commands: Talk's conversations (the Talk module). The engine only asks: the Talk worker
//! talks to the Nextcloud server and keeps the copy, and what it reports is applied by
//! [`Session::talk_apply`]. Every param is checked before anything changes. Agents are asked
//! before what Teams' jumelle asks them for (send, create) and before accepting an invitation.

use quatrelle_model::pim::talk::Place;

use super::talk_rooms::chat_param;
use super::talk_threads::number;
use super::*;

/// Messages the server sends later: listed, scheduled, changed, deleted.
mod later;
/// Several files shared together, with their words.
mod parcel;
/// What was shared in the open conversation.
mod shared;

const MODULE: &str = "Talk";

pub(super) fn commands() -> Vec<CommandSpec> {
    let mut all = of_the_open_one();
    all.extend(parcel::commands());
    all.extend(later::commands());
    all.extend(shared::commands());
    all
}

fn of_the_open_one() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("talk.open", "Open a conversation", MODULE, open)
            .params(r#"{"chat": string (a listed conversation's id) | null (none)}"#)
            .when(ready),
        CommandSpec::new("talk.older", "Older messages", MODULE, older)
            .params("() (the open conversation's messages before the first shown)")
            .when(ready),
        CommandSpec::new("talk.openAt", "Go to the quoted message", MODULE, open_at)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages, in the window or not: a quote's)} → {"asked": bool}; the conversation goes to it on the screen, or says there that it is older than what is loaded"#)
            .when(ready),
        CommandSpec::new("talk.search", "Search the conversations", MODULE, search)
            .params(r#"{"query": string (at least 2 and at most 200 characters, no control character; empty closes the search), "here"?: bool (only the open conversation)} → {"ask": number (0 when closed)}; what each account's server finds is listed in the window (no command gives it back)"#)
            .when(ready),
        CommandSpec::new("talk.searchMore", "More results", MODULE, search_more)
            .params(r#"() → {"asked": bool} (the next page of each account that has one)"#)
            .when(ready),
        CommandSpec::new("talk.openHit", "Open a search result", MODULE, open_hit)
            .params(r#"{"chat": string (a listed conversation's id), "message": string (one of its messages' ids)} → {"asked": bool}; the conversation opens around the message (as talk.openAt)"#)
            .when(ready),
        CommandSpec::new("talk.send", "Send a message", MODULE, send)
            .params(r#"{"text": string (to the open conversation, at most the server's limit), "mentions"?: [[from, to, id]] (byte ranges of `text` naming someone, the id the server suggested: each is sent as @"id"), "replyTo"?: string (a message of the open conversation that can be answered: this one answers it), "silent"?: bool (nobody is notified, if the server has `silent-send`), "thread"?: string (the open thread, by its first message's id: it goes there; refused when another is open), "chat"?: string (the conversation it was written in: refused when another is open)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.react", "React to a message", MODULE, react)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages), "emoji": string (set, or taken back when it's the user's)} → {"local": string, "on": bool}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.edit", "Edit a message", MODULE, edit)
            .params(r#"{"chat": string (the open conversation), "message"?: string (one's own message in it, written in the last day) | "local"?: string (one's own message going out), "text": string, "mentions"?: [[from, to, id]] (as talk.send's)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.delete", "Delete a message", MODULE, delete)
            .params(r#"{"chat": string (the open conversation), "message": string (one's own message in it, written in the last six hours)} → {"local": string}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.reactors", "Who reacted", MODULE, reactors)
            .params(r#"{"chat": string (the open conversation), "message": string (one of its messages)} → {"ask": number}; who reacted is shown over the message (no command gives it back)"#)
            .when(ready),
        CommandSpec::new("talk.mentionsFor", "People to mention", MODULE, mentions_for)
            .params(r#"{"search": string (what follows an "@" typed, at most 100 characters)} → {"ask": number}; the server's suggestions for the open conversation are listed over its box (no command gives them back)"#)
            .when(ready),
        CommandSpec::new("talk.retry", "Send again", MODULE, retry)
            .params(r#"{"local": string (a message going out that wasn't sent)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.discard", "Delete a message going out", MODULE, discard)
            .params(r#"{"local": string (a message going out)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.markRead", "Mark as read", MODULE, mark_read)
            .params(r#"{"last": number (the id of the last message of the open conversation the window shows)}"#)
            .when(ready),
        CommandSpec::new("talk.create", "Start a conversation", MODULE, create)
            .params(r#"{"account": string (whose Nextcloud server makes it), "name": string} → {"ask": number}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.newWithMail", "New conversation with a customer", MODULE, new_with_mail)
            .params(r#"{"name": string, "account"?: string (whose Nextcloud server makes it; default: the current account's, else the first that chats), "intro"?: string (the sentence before the link, in the language written) } → {"ask": number}; once the room exists a new mail opens with its link (nothing is sent)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.replyByTalk", "Reply by Talk", MODULE, reply_by_talk)
            .params(r#"{"intro"?: string (the sentence before the link), "untitled"?: string (the room's name for a mail without a subject)} → {"ask": number}; the message open gets a room named after its subject, and its reply opens with the link on top (nothing is sent)"#)
            .when(|s| s.talk_reply_unavailable())
            .asks(),
        CommandSpec::new("talk.mailLink", "Send the link by mail", MODULE, mail_link)
            .params(r#"{"intro"?: string (the sentence before the link), "chat"?: string (a listed conversation's id; without it, the open one)} → {"compose": number}; a new mail with the conversation's link (nothing is sent)"#)
            .when(ready),
        CommandSpec::new("talk.download", "Open or save a shared file", MODULE, download)
            .params(r#"{"message": string (a message of the open conversation), "attachment": string (its shared file's id), "to"?: string (a full path to save it at; without it, it is opened with the system's app)} → {"asked": bool}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.preview", "Show a shared image's preview", MODULE, preview)
            .params(r#"{"file": string (the number of an image the open conversation shares, or quotes, whose preview the server has: one to nineteen digits)} → {"asked": bool}; the preview comes without a click, only from the user's own server, only for what the window shows"#)
            .when(ready),
        CommandSpec::new("talk.attach", "Share a file", MODULE, attach)
            .params(r#"{"chat": string (the open conversation, the one the file is for: refused when another is open), "path": string (a local file's full path, at most 100 MB; put on the user's Nextcloud and shared in that conversation), "silent"?: bool (nobody is notified, if the server has `media-caption`), "thread"?: string (as talk.send's) | "title"?: string (it begins a thread of that title, for everyone)} → {"ask": number}; talk.sendFiles shares several, with words"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.accept", "Accept an invitation", MODULE, accept)
            .params(r#"{"account": string, "id": number (an invitation waiting)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.decline", "Decline an invitation", MODULE, decline)
            .params(r#"{"account": string, "id": number (an invitation waiting; it is deleted on the server, and the inviting server is told)}"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.link", "Copy the link", MODULE, link)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one)} → {"link": string} (the conversation's address on its server; nothing is opened)"#)
            .when(ready),
        CommandSpec::new("talk.joinCall", "Join the call", MODULE, join_call)
            .params(r#"{"chat"?: string (a listed conversation's id; without it, the open one)} (the conversation's address, handed to the window to open in the browser)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.joinRinging", "Answer the call", MODULE, join_ringing)
            .params(r#"{"chat": string (the conversation ringing: its row id)} (its address, handed to the window to open in the browser; the ring stops)"#)
            .when(ready)
            .asks(),
        CommandSpec::new("talk.ignoreRinging", "Ignore the call", MODULE, ignore_ringing)
            .params(r#"{"chat": string (the conversation ringing: its row id)} (the ring stops here, for this call; the server and other devices are not told)"#)
            .when(ready),
    ]
}

fn ready(s: &Session) -> Option<&'static str> {
    s.talk_unavailable()
}

fn open(s: &mut Session, v: &Value) -> CmdResult {
    let chat = match v.get("chat") {
        Some(Value::Null) => None,
        Some(Value::String(c)) if s.talk_chats.row(c).is_some() => Some(c.clone()),
        Some(Value::String(_)) => return Err(CmdError::Params("that conversation isn't listed".into())),
        _ => return Err(CmdError::Params("`chat` (a conversation's id, or null) is required".into())),
    };
    s.talk_show(chat.clone());
    Ok(json!({"chat": chat}))
}

fn older(s: &mut Session, _: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_older()?}))
}

fn open_at(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_open_at(id_param(v, "chat")?, id_param(v, "message")?)?}))
}

fn search(s: &mut Session, v: &Value) -> CmdResult {
    let here = match v.get("here") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(CmdError::Params("`here` must be true or false".into())),
    };
    Ok(json!({"ask": s.talk_search(p::req_str(v, "query")?, here)?}))
}

fn search_more(s: &mut Session, _: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_search_more()?}))
}

fn open_hit(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"asked": s.talk_open_hit(id_param(v, "chat")?, id_param(v, "message")?)?}))
}

fn send(s: &mut Session, v: &Value) -> CmdResult {
    let text = p::req_str(v, "text")?;
    // What is kept to show while it goes out has the message's limit too, whatever the mentions make of it.
    if text.chars().nth(quatrelle_model::pim::talk::MAX_TEXT).is_some() {
        return Err(CmdError::Params(format!("a message is at most {} characters", quatrelle_model::pim::talk::MAX_TEXT)));
    }
    if let Some(chat) = p::str(v, "chat") {
        s.talk_still_open(chat)?;
    }
    let open = s.talk_chats.open.clone().ok_or_else(|| CmdError::Disabled("open a conversation first".into()))?;
    let place = place(s, &open, v, false)?;
    let local = s.talk_send_text(&s.talk_written(text, v.get("mentions"))?, text, place)?;
    Ok(json!({"local": local}))
}

/// Where what is sent to `chat` goes, by the params `replyTo`, `silent` ([`Session::talk_place`]) and
/// `thread` ([`Session::talk_in_thread`]).
pub(super) fn place(s: &Session, chat: &str, v: &Value, with_files: bool) -> Result<Place, CmdError> {
    let reply_to = match v.get("replyTo") {
        None | Some(Value::Null) => None,
        Some(Value::String(r)) => Some(r.as_str()),
        Some(_) => return Err(CmdError::Params("`replyTo` must be a message's id".into())),
    };
    let place = s.talk_place(chat, reply_to, switch(v, "silent")?, with_files)?;
    s.talk_in_thread(chat, place, number(v, "thread")?, None)
}

/// The param `k`, true or false; false when it isn't given.
fn switch(v: &Value, k: &str) -> Result<bool, CmdError> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CmdError::Params(format!("`{k}` must be true or false"))),
    }
}

/// A message's or conversation's id from the params: a string of at most 255 bytes.
fn id_param<'a>(v: &'a Value, k: &str) -> Result<&'a str, CmdError> {
    p::str(v, k).filter(|x| !x.is_empty() && x.len() <= 255).ok_or_else(|| CmdError::Params(format!("`{k}` (an id) is required")))
}

fn react(s: &mut Session, v: &Value) -> CmdResult {
    let (local, on) = s.talk_react(id_param(v, "chat")?, id_param(v, "message")?, p::req_str(v, "emoji")?)?;
    Ok(json!({"local": local, "on": on}))
}

fn edit(s: &mut Session, v: &Value) -> CmdResult {
    let text = p::req_str(v, "text")?;
    if text.chars().nth(quatrelle_model::pim::talk::MAX_TEXT).is_some() {
        return Err(CmdError::Params(format!("a message is at most {} characters", quatrelle_model::pim::talk::MAX_TEXT)));
    }
    let (message, local) = (p::str(v, "message"), p::str(v, "local"));
    let written = s.talk_written(text, v.get("mentions"))?;
    let local = s.talk_edit(id_param(v, "chat")?, message, local, &written, text)?;
    Ok(json!({"local": local}))
}

fn delete(s: &mut Session, v: &Value) -> CmdResult {
    let local = s.talk_delete_message(id_param(v, "chat")?, id_param(v, "message")?)?;
    Ok(json!({"local": local}))
}

fn reactors(s: &mut Session, v: &Value) -> CmdResult {
    let ask = s.talk_ask_reactors(id_param(v, "chat")?, id_param(v, "message")?)?;
    Ok(json!({"ask": ask}))
}

fn mentions_for(s: &mut Session, v: &Value) -> CmdResult {
    let search = match v.get("search") {
        None | Some(Value::Null) => "",
        Some(Value::String(t)) => t,
        Some(_) => return Err(CmdError::Params("`search` must be a string".into())),
    };
    Ok(json!({"ask": s.talk_ask_mentions(search)?}))
}

fn retry(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_retry_send(p::req_str(v, "local")?)?;
    Ok(json!({}))
}

fn discard(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_discard_send(p::req_str(v, "local")?)?;
    Ok(json!({}))
}

fn mark_read(s: &mut Session, v: &Value) -> CmdResult {
    let last =
        v.get("last").and_then(Value::as_i64).filter(|l| *l > 0).ok_or_else(|| CmdError::Params("`last` (a message's id) is required".into()))?;
    s.talk_mark_read(last)?;
    Ok(json!({}))
}

fn create(s: &mut Session, v: &Value) -> CmdResult {
    let ask = s.talk_make(p::req_str(v, "account")?, p::req_str(v, "name")?)?;
    Ok(json!({"ask": ask}))
}

fn new_with_mail(s: &mut Session, v: &Value) -> CmdResult {
    let ask = s.talk_new_with_mail(p::str(v, "account"), p::req_str(v, "name")?, p::str(v, "intro"))?;
    Ok(json!({"ask": ask}))
}

fn reply_by_talk(s: &mut Session, v: &Value) -> CmdResult {
    let ask = s.talk_reply_by_talk(p::str(v, "intro"), p::str(v, "untitled"))?;
    Ok(json!({"ask": ask}))
}

fn download(s: &mut Session, v: &Value) -> CmdResult {
    let asked = s.talk_download(p::req_str(v, "message")?, p::req_str(v, "attachment")?, p::str(v, "to"))?;
    Ok(json!({"asked": asked.is_some()}))
}

fn preview(s: &mut Session, v: &Value) -> CmdResult {
    let asked = s.talk_preview(p::req_str(v, "file")?)?;
    Ok(json!({"asked": asked}))
}

fn attach(s: &mut Session, v: &Value) -> CmdResult {
    let chat = p::req_str(v, "chat")?;
    let title = match v.get("title") {
        None | Some(Value::Null) => None,
        Some(Value::String(t)) => Some(t.as_str()),
        Some(_) => return Err(CmdError::Params("`title` must be a string".into())),
    };
    let path = p::req_str(v, "path")?;
    let place = s.talk_place(chat, None, switch(v, "silent")?, true)?;
    let place = s.talk_in_thread(chat, place, number(v, "thread")?, title)?;
    let ask = s.talk_attach_file(chat, path, place)?;
    Ok(json!({"ask": ask}))
}

fn mail_link(s: &mut Session, v: &Value) -> CmdResult {
    s.talk_mail_link(chat_param(v)?, p::str(v, "intro"))
}

/// The invitation's account and id from the params.
fn invitation(v: &Value) -> Result<(&str, i64), CmdError> {
    let id = v.get("id").and_then(Value::as_i64).ok_or_else(|| CmdError::Params("`id` (an invitation's number) is required".into()))?;
    Ok((p::req_str(v, "account")?, id))
}

fn accept(s: &mut Session, v: &Value) -> CmdResult {
    let (account, id) = invitation(v)?;
    s.talk_answer(account, id, true)?;
    Ok(json!({}))
}

fn decline(s: &mut Session, v: &Value) -> CmdResult {
    let (account, id) = invitation(v)?;
    s.talk_answer(account, id, false)?;
    Ok(json!({}))
}

/// The link of the conversation `chat` names (a listed one), else of the open one.
fn link_of(s: &Session, v: &Value) -> Result<String, CmdError> {
    match chat_param(v)? {
        Some(chat) => s.talk_link_of(chat).ok_or_else(|| CmdError::Params("that conversation isn't listed".into())),
        None => s.talk_link().ok_or_else(|| CmdError::Disabled("open a conversation first".into())),
    }
}

fn link(s: &mut Session, v: &Value) -> CmdResult {
    Ok(json!({"link": link_of(s, v)?}))
}

/// The conversation's address handed to the window to open (a call opens on its page).
fn join_call(s: &mut Session, v: &Value) -> CmdResult {
    let link = link_of(s, v)?;
    if !link.starts_with("https://") {
        return Err(CmdError::Disabled("this conversation's server address isn't protected".into()));
    }
    if s.open_urls.len() < 8 {
        s.open_urls.push(link.clone());
    }
    Ok(json!({"url": link}))
}

/// The address of the call that rings, handed to the window to open, as `talk.joinCall` does; the
/// ring stops.
fn join_ringing(s: &mut Session, v: &Value) -> CmdResult {
    let chat = p::req_str(v, "chat")?;
    let link = s.talk_join_ringing(chat).ok_or_else(|| CmdError::Disabled("no call rings from that conversation".into()))?;
    if !link.starts_with("https://") {
        return Err(CmdError::Disabled("this conversation's server address isn't protected".into()));
    }
    if s.open_urls.len() < 8 {
        s.open_urls.push(link.clone());
    }
    Ok(json!({"url": link}))
}

fn ignore_ringing(s: &mut Session, v: &Value) -> CmdResult {
    let chat = p::req_str(v, "chat")?;
    if !s.talk_ignore_ringing(chat) {
        return Err(CmdError::Disabled("no call rings from that conversation".into()));
    }
    Ok(json!({}))
}
