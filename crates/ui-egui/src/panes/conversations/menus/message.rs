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
use quatrelle_engine::{ChatAction, ChatActionId, ChatService, Session};
use serde_json::{Value, json};

use super::{ConversationsUi, Pick, forward, icon_of};
use crate::panes::conversations::view::ChatView;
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
    Action::ChatPick(Pick { service, chat: chat.to_string(), message: Some(message.to_string()), id: a.id, params })
}

/// The menu of message `message` of the open conversation `chat`: its possible entries, grouped.
/// Nothing to offer closes it at once.
pub(crate) fn message_menu(ui: &mut Ui, s: &Session, service: ChatService, chat: &str, message: &str, acts: &mut Vec<Action>) {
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
                super::mark(r.response, a);
            }
            _ => {
                if super::mark(ui.button(label), a).clicked() {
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

/// What an entry picked in a message's menu asks of the window: the quote over the box, the
/// clipboard (the words or the link, at the next frame: nothing is opened), the picker or the
/// box for a time, the delete question, the edit in the box, else the command to run (the caller
/// runs it). Forward and the reactions come with what they go to.
pub(crate) fn picked(c: &mut ConversationsUi, s: &mut Session, p: Pick) -> Option<Action> {
    let message = p.message.clone()?;
    let a = s.message_actions(p.service, &p.chat, &message).into_iter().find(|a| a.id == p.id && a.possible)?;
    let has = |key: &str| p.params.get(key).is_some();
    match p.id {
        ChatActionId::Reply => {
            c.reading.replying = Some((p.chat, message));
            None
        }
        ChatActionId::CopyText => {
            c.to_copy = words_of(s, p.service, &message);
            None
        }
        ChatActionId::CopyMessageLink => {
            c.to_copy = match p.service {
                ChatService::Talk => s.talk_message_link(&p.chat, &message),
                ChatService::Teams => s.teams.message_link(&p.chat, &message).map(str::to_string),
            };
            None
        }
        ChatActionId::React if !has("emoji") => {
            c.reading.reacting = Some((message, Default::default()));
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
            c.reading.edit_asked = Some(message);
            None
        }
        ChatActionId::Delete => {
            c.reading.deleting = Some(message);
            None
        }
        _ => a.command.map(|cmd| Action::Run(cmd, p.params)),
    }
}

/// The words of message `message` of the open conversation, an edit going out's when there is one.
fn words_of(s: &Session, service: ChatService, message: &str) -> Option<String> {
    match service {
        ChatService::Talk => {
            let m = s.talk_chats.window.iter().find(|m| m.id == message)?;
            match ChatView::of_talk(s).change_of(message) {
                Some(o) if matches!(o.what, OutKind::Edit { .. }) => Some(o.body.plain()),
                _ => Some(m.body.plain()),
            }
        }
        ChatService::Teams => {
            let m = s.teams.window.iter().find(|m| m.id == message)?;
            match s.teams.change_of(message) {
                Some(o) if matches!(o.what, OutKind::Edit { .. }) => Some(o.body.plain()),
                _ => Some(m.body.plain()),
            }
        }
    }
}
