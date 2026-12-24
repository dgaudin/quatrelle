// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What passes a message on without sending it: the list of rooms a message can be forwarded to
//! (the same account's, ones that can be written in: the engine's `talk_forward_targets` and
//! `TeamsState::forward_targets`), and the
//! box that is prepared for it. Forwarding and a private reply open a conversation with the quote
//! in its box (`Session::take_talk_prepared`, taken every frame by [`each_frame`]), or, for a
//! private reply to someone no conversation of two is listed with, a draft ([`PrivateDraft`]):
//! the open room's box says whom it is for, and the room is made, with the message, only when the
//! user sends it (`talk.sendPrivately`). Abandoning the draft leaves nothing on the server.
//!
//! What is hostile here: the rooms' names come from a server: cut to one line before they are
//! listed, at most [`TARGETS_SHOWN`] of them; the quote is the engine's, already without control
//! characters.

use egui::Ui;
use quatrelle_engine::model::pim::teams::{NAME_SHOWN, Person, short_line};
use quatrelle_engine::{ChatAction, ChatService, Session};
use serde_json::{Value, json};

use super::message::pick_of;
use crate::Action;
use crate::panes::conversations::ConversationsUi;
use crate::panes::conversations::writing::{self, PRIVATE};

/// The most rooms listed to forward to.
const TARGETS_SHOWN: usize = 200;
/// The tallest the list grows; past it, it scrolls.
const TALLEST: f32 = 320.0;

/// A private reply being written, for someone no conversation of two is listed with: the open
/// room's box is its box until it is sent or dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateDraft {
    /// The account of the room and of the reply.
    pub account: String,
    /// Whom it goes to: their id on the server, and their name on one line.
    pub user: String,
    pub name: String,
    /// The room and the message it answers.
    pub origin: (String, String),
    /// What the box holds.
    pub text: String,
}

/// The rooms message `message` of `chat` can be forwarded to: their ids and names (on one line).
fn targets(s: &Session, service: ChatService, chat: &str) -> Vec<(String, String)> {
    match service {
        ChatService::Talk => {
            s.talk_forward_targets(chat).iter().take(TARGETS_SHOWN).map(|r| (r.id.clone(), short_line(&r.name, NAME_SHOWN))).collect()
        }
        ChatService::Teams => s.teams.forward_targets().take(TARGETS_SHOWN).map(|r| (r.id.clone(), short_line(&r.name, NAME_SHOWN))).collect(),
        ChatService::Webex => Vec::new(),
    }
}

/// The list of destinations under Forward…: one is picked, the message goes with it.
pub(super) fn items(ui: &mut Ui, s: &Session, service: ChatService, chat: &str, message: &str, a: &ChatAction, acts: &mut Vec<Action>) {
    egui::ScrollArea::vertical().max_height(TALLEST).show(ui, |ui| {
        for (id, name) in targets(s, service, chat) {
            if ui.button(name).clicked() {
                acts.push(pick_of(service, chat, message, a, json!({"chat": chat, "message": message, "to": id})));
                ui.close();
            }
        }
    });
}

/// Each frame: the text prepared for a room's box is put there, and the private reply the engine
/// holds is the draft the box shows (gone when the engine's is: sent, or another room opened).
pub(crate) fn each_frame(s: &mut Session, c: &mut ConversationsUi) {
    if std::mem::take(&mut c.reading.private_cancel) {
        s.talk_drop_private_reply();
    }
    if let Some((row, text)) = s.take_talk_prepared().or_else(|| s.take_teams_prepared()) {
        writing::prepare(c, &row, &text);
    }
    match s.talk_chats.private_reply.as_ref() {
        Some(r) if c.reading.private_draft.as_ref().is_none_or(|d| d.origin.0 != r.chat || d.origin.1 != r.message) => {
            c.reading.private_draft = Some(PrivateDraft {
                account: r.account.clone(),
                user: r.user.clone(),
                name: r.name.clone(),
                origin: (r.chat.clone(), r.message.clone()),
                text: r.text.clone(),
            });
            writing::drop_draft(c, PRIVATE, true);
            writing::prepare(c, PRIVATE, &r.text);
            // It is written in the conversation's box: a thread in its place would hide it.
            if c.column.alone && s.talk_chats.thread.is_some() {
                let chat = r.chat.clone();
                let _ = s.run("talk.closeThread", &json!({"chat": chat}));
            }
        }
        Some(_) => {}
        None => {
            if c.reading.private_draft.take().is_some() {
                writing::drop_draft(c, PRIVATE, true);
            }
        }
    }
}

/// What `teams.replyPrivately` gave when no conversation of two is listed with the author: the
/// new conversation's pane opens with that person picked and the quote in its box. Nothing is
/// made until the user sends it (`teams.create`); a result without a person does nothing.
pub(crate) fn begin_private_chat(s: &Session, c: &mut ConversationsUi, result: &Value) {
    let Some(who) = result.get("newChat") else { return };
    let (Some(id), Some(name)) = (who.get("person").and_then(Value::as_str), who.get("name").and_then(Value::as_str)) else { return };
    super::super::new_chat::open(s, c);
    let Some(n) = c.new_chat.as_mut() else { return };
    let known = n.picked.iter().any(|p| p.id.eq_ignore_ascii_case(id));
    if !known && n.picked.len() < quatrelle_engine::model::pim::teams::NEW_CHAT_PEOPLE {
        let said = |k: &str| who.get(k).and_then(Value::as_str).map(str::to_string);
        n.picked.push(Person {
            id: id.to_string(),
            name: short_line(name, NAME_SHOWN),
            address: said("address").unwrap_or_default(),
            guest: who.get("guest").and_then(Value::as_bool).unwrap_or_default(),
            tenant: said("tenant"),
        });
    }
    if let Some(text) = result.get("text").and_then(Value::as_str) {
        writing::prepare(c, super::super::new_chat::NEW, text);
    }
}
