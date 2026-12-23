// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message's menu, the same for the secondary click on its bubble and for the ⋯ at the end of
//! the bar over it. It draws what `Session::message_actions` lists as possible, with the icon of
//! each entry and a line between its blocks (answering; copying and forwarding; pinning, the
//! reminder and unread; editing and deleting). React, Forward and Remind me open a list: the six
//! quick reactions and "More reactions", the rooms the message can go to (`menus/forward.rs`),
//! and the times a reminder is offered at (an hour, three hours, tomorrow and next Monday at
//! nine, or a date and time typed in a small box, asked before anything goes: `menus/asks.rs`).
//! An entry becomes a [`Pick`]; [`picked`] turns it into what the window does: the quote over the
//! box, the clipboard, the delete question, the edit in the box, or the command to run.
//!
//! What is hostile here: the message's words are copied as text and nothing else; the link
//! copied is the engine's (built of the room's link and a number, never opened); the offers are
//! the engine's list, the server's answer decides; a time offered is checked ahead of the call
//! (`check_ahead`), as the engine does again.

use egui::{RichText, Ui};
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::{OutKind, QUICK_REACTIONS, check_ahead};
use quatrelle_engine::{ChatAction, ChatActionId, ChatService, Session, chat_change_in};
use serde_json::{Value, json};

use super::{ConversationsUi, Pick, forward, icon_of};
use crate::panes::conversations::{Reading, keyboard_to, thread_draft};
use crate::{Action, theme, widgets};

/// The block an entry is in: a line is drawn where the block changes.
fn block_of(id: ChatActionId) -> u8 {
    match id {
        ChatActionId::Reply | ChatActionId::ReplyPrivately | ChatActionId::React => 0,
        ChatActionId::CopyText | ChatActionId::CopyMessageLink | ChatActionId::Forward => 1,
        ChatActionId::Pin | ChatActionId::Unpin | ChatActionId::Remind | ChatActionId::Unremind | ChatActionId::UnreadFrom => 2,
        _ => 3,
    }
}

/// An entry of message `message` of `chat`, picked with `params`.
pub(super) fn pick_of(service: ChatService, chat: &str, message: &str, a: &ChatAction, params: Value) -> Action {
    Action::ChatPick(Pick { service, chat: chat.to_string(), message: Some(message.to_string()), place: String::new(), id: a.id, params })
}

/// The menu of message `message` of the open conversation `chat`, drawn at `place` (`Reading::place`):
/// its possible entries, grouped. Nothing to offer closes it at once.
pub(crate) fn message_menu(ui: &mut Ui, s: &Session, service: ChatService, chat: &str, message: &str, place: &str, acts: &mut Vec<Action>) {
    let before = acts.len();
    entries(ui, s, service, chat, message, acts);
    for a in acts.iter_mut().skip(before) {
        if let Action::ChatPick(p) = a {
            p.place = place.to_string();
        }
    }
}

fn entries(ui: &mut Ui, s: &Session, service: ChatService, chat: &str, message: &str, acts: &mut Vec<Action>) {
    let list: Vec<ChatAction> = s.message_actions(service, chat, message).into_iter().filter(|a| a.possible).collect();
    if list.is_empty() {
        ui.close();
        return;
    }
    let mut last = None;
    for a in &list {
        if last.is_some_and(|b| b != block_of(a.id)) {
            ui.separator();
        }
        last = Some(block_of(a.id));
        let label = (widgets::menu_icon(Some(icon_of(a.id))), tl!(a.id.label()));
        match a.id {
            ChatActionId::React => {
                ui.menu_button(label, |ui| react_items(ui, service, chat, message, a, acts));
            }
            ChatActionId::Forward => {
                ui.menu_button(label, |ui| forward::items(ui, s, service, chat, message, a, acts));
            }
            ChatActionId::Remind => {
                let r = ui.menu_button(label, |ui| remind_items(ui, s, service, chat, message, a, acts));
                super::mark(service, r.response, a);
            }
            _ => {
                if super::mark(service, ui.button(label), a).clicked() {
                    acts.push(pick_of(service, chat, message, a, a.params.clone()));
                    ui.close();
                }
            }
        }
    }
}

/// The six quick reactions, then "More reactions" (the picker, over the window).
fn react_items(ui: &mut Ui, service: ChatService, chat: &str, message: &str, a: &ChatAction, acts: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        for emoji in QUICK_REACTIONS {
            if ui.button(RichText::new(emoji).font(theme::regular(16.0))).clicked() {
                acts.push(pick_of(service, chat, message, a, json!({"chat": chat, "message": message, "emoji": emoji})));
                ui.close();
            }
        }
    });
    if ui.button((widgets::menu_icon(None), tl!("More reactions"))).clicked() {
        acts.push(pick_of(service, chat, message, a, a.params.clone()));
        ui.close();
    }
}

/// When a reminder can be set for: the times offered that are in range, then the box.
fn remind_items(ui: &mut Ui, s: &Session, service: ChatService, chat: &str, message: &str, a: &ChatAction, acts: &mut Vec<Action>) {
    let now = s.clock.now;
    let times = [
        (tl!("In 1 hour"), now.saturating_add(3_600)),
        (tl!("In 3 hours"), now.saturating_add(10_800)),
        (tl!("Tomorrow at 9:00"), nine(s, 1)),
        (tl!("Next Monday at 9:00"), nine(s, 7 - i64::from(dates::civil(now, &s.clock).weekday))),
    ];
    for (label, at) in times {
        if check_ahead(at, now).is_ok() && ui.button((widgets::menu_icon(None), label)).clicked() {
            acts.push(pick_of(service, chat, message, a, json!({"chat": chat, "message": message, "at": at})));
            ui.close();
        }
    }
    ui.separator();
    if ui.button((widgets::menu_icon(None), tl!("Date and time…"))).clicked() {
        acts.push(pick_of(service, chat, message, a, a.params.clone()));
        ui.close();
    }
}

/// Nine in the morning, local time, `days` days after today.
pub(super) fn nine(s: &Session, days: i64) -> i64 {
    let day = dates::today(&s.clock).saturating_add(days);
    s.clock.utc(day.saturating_mul(86_400).saturating_add(9 * 3_600))
}

/// What is read at `place`: the conversation, or the thread beside it, whichever is being drawn.
fn reading_at<'a>(c: &'a mut ConversationsUi, place: &str) -> Option<&'a mut Reading> {
    [&mut c.reading, &mut c.threads.reading].into_iter().find(|r| r.place == place)
}

/// The thread that message `message` of `chat` begins, which an answer to it goes in.
fn begun_by(s: &Session, service: ChatService, chat: &str, message: &str) -> bool {
    let t = &s.talk_chats;
    let known = || t.threads_of(chat).iter().any(|x| x.root == message) || t.held(message).is_some_and(|m| m.begins_thread().is_some());
    service == ChatService::Talk && s.talk_can_threads(chat) && known()
}

/// "Reply" on message `message` of `chat`, drawn at `place`: quoted over the box there. The first
/// message of a thread is answered in its thread, which opens with the keyboard in its box
/// (`panes/talk/threads.rs`): every answer there is one to that message, so it isn't quoted. What is to
/// be done, if anything more is.
pub(crate) fn answer(s: &Session, c: &mut ConversationsUi, place: &str, service: ChatService, chat: &str, message: &str) -> Option<Action> {
    if begun_by(s, service, chat, message) {
        let open = s.talk_chats.thread.as_ref().is_some_and(|t| t.root.to_string() == message);
        if open {
            keyboard_to(c, &thread_draft(chat, message));
        }
        return (!open).then(|| Action::Run("talk.openThread", json!({"chat": chat, "thread": message})));
    }
    if let Some(r) = reading_at(c, place) {
        r.replying = Some((chat.to_string(), message.to_string()));
    }
    None
}

/// What an entry picked in a message's menu asks of the window: the quote over the box, the
/// clipboard (the words or the link, at the next frame: nothing is opened), the picker or the
/// box for a time, the delete question, the edit in the box, else the command to run (the caller
/// runs it). Forward and the reactions come with what they go to.
pub(crate) fn picked(c: &mut ConversationsUi, s: &mut Session, p: Pick) -> Option<Action> {
    let message = p.message.clone()?;
    let a = s.message_actions(p.service, &p.chat, &message).into_iter().find(|a| a.id == p.id && a.possible)?;
    let has = |key: &str| p.params.get(key).is_some();
    match p.id {
        ChatActionId::Reply => answer(s, c, &p.place, p.service, &p.chat, &message),
        ChatActionId::CopyText => {
            c.to_copy = words_of(s, p.service, &message);
            None
        }
        ChatActionId::CopyMessageLink => {
            c.to_copy = match p.service {
                ChatService::Talk => s.talk_message_link(&p.chat, &message),
                ChatService::Teams => s.teams.message_link(&p.chat, &message).map(str::to_string),
                ChatService::Webex => None,
            };
            None
        }
        ChatActionId::React if !has("emoji") => {
            reading_at(c, &p.place)?.reacting = Some((message, Default::default()));
            None
        }
        ChatActionId::Forward if !p.params.get("to").is_some_and(Value::is_string) => None,
        ChatActionId::Remind if !has("at") => {
            let c0 = dates::civil(nine(s, 1), &s.clock);
            let text = format!("{:04}-{:02}-{:02} {:02}:{:02}", c0.year, c0.month, c0.day, c0.hour, c0.minute);
            c.asking = Some(super::Ask::When { pick: p, text, error: None });
            None
        }
        ChatActionId::Edit => {
            reading_at(c, &p.place)?.edit_asked = Some(message);
            None
        }
        ChatActionId::Delete => {
            reading_at(c, &p.place)?.deleting = Some(message);
            None
        }
        _ => a.command.map(|cmd| Action::Run(cmd, p.params)),
    }
}

/// The words of message `message` of the open conversation, or of the thread beside it, an edit going
/// out's when there is one: a thread's goes out in its own list.
fn words_of(s: &Session, service: ChatService, message: &str) -> Option<String> {
    let m = match service {
        ChatService::Talk => s.talk_chats.held(message),
        ChatService::Teams => s.teams.window.iter().find(|m| m.id == message),
        ChatService::Webex => s.webex_chats.message(message),
    }?;
    let in_thread = || match service {
        ChatService::Talk => s.talk_chats.thread.as_ref().and_then(|t| chat_change_in(&t.outgoing, message)),
        ChatService::Teams | ChatService::Webex => None,
    };
    match s.chat_change_of(service, message).or_else(in_thread) {
        Some(o) if matches!(o.what, OutKind::Edit { .. }) => Some(o.body.plain()),
        _ => Some(m.body.plain()),
    }
}
