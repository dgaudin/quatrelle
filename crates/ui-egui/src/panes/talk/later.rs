// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The user's messages the server sends later in a conversation: the line under its bar that says
//! how many ([`line`]), and the window that lists them ([`draw`]), each changed or deleted there
//! (`talk.reschedule`, `talk.unschedule`). The box schedules one (`writing/sending.rs`).
//!
//! What is hostile here: the texts are the user's own as the server gives them, drawn as text; a
//! mention stays written `@"id"`. One the server says it couldn't send may have gone: it is said so.

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::dates;
use quatrelle_engine::model::pim::teams::one_line;
use serde_json::json;

use crate::dialogs::{button_row, title};
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// How wide the window is, inside.
const WIDTH: f32 = 520.0;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct LaterForm {
    /// The conversation (a row id), and its name.
    pub(crate) chat: String,
    pub(crate) name: String,
    /// Why what was asked wasn't taken before it went to the server.
    pub(crate) error: Option<String>,
    /// The list was asked for as the window opened.
    pub(crate) asked: bool,
}

/// What opens the window for conversation `chat`; nothing where messages can't be sent later.
pub(crate) fn open(s: &Session, chat: &str) -> Option<Action> {
    let name = one_line(&s.talk_chats.row(chat)?.name);
    let can = s.talk_can_scheduled(chat);
    can.then(|| Action::Dialog(Dialog::TalkLater(Box::new(LaterForm { chat: chat.to_string(), name, ..LaterForm::default() }))))
}

/// Under the bar of the open conversation `chat`: how many messages wait there to be sent later, and
/// Show, which opens the window; nothing without any.
pub(super) fn line(s: &Session, ui: &mut Ui, t: &Tokens, chat: &str, acts: &mut Vec<Action>) {
    let waiting = s.talk_chats.room(chat).is_some_and(|r| r.scheduled > 0);
    if !waiting || !s.talk_can_scheduled(chat) {
        return;
    }
    // How many is the list's to say, read once for it.
    let laters = s.talk_chats.laters(chat);
    if laters.is_none() {
        acts.push(Action::Run("talk.scheduled", json!({"chat": chat})));
    }
    let count = laters.and_then(|l| l.list.as_ref()).map_or(0, Vec::len);
    if count > 0 {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tf!("Scheduled messages: {n}", n = count)).size(12.5).color(t.dim));
            if ui.link(RichText::new(tl!("Show")).size(12.5)).clicked() {
                acts.extend(open(s, chat));
            }
        });
    }
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut LaterForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if !std::mem::replace(&mut f.asked, true) {
        acts.push(Action::Run("talk.scheduled", json!({"chat": f.chat})));
    }
    ui.set_width(ui.available_width().min(WIDTH));
    title(ui, t, "Scheduled messages");
    ui.label(RichText::new(f.name.as_str()).color(t.dim).small());
    let laters = s.talk_chats.laters(&f.chat);
    let failed = laters.and_then(|l| l.error).map(|why| super::why_text(why.said()));
    for why in f.error.iter().chain(&failed) {
        ui.label(RichText::new(why.as_str()).color(t.danger).small());
    }
    match laters.and_then(|l| l.list.as_deref()) {
        Some([]) => {
            ui.label(RichText::new(tl!("No message is scheduled here")).color(t.dim));
        }
        Some(list) => list.iter().for_each(|l| {
            ui.label(RichText::new(crate::i18n::date(&dates::full_time(l.at, &s.clock))).color(t.dim).small());
            ui.add(egui::Label::new(RichText::new(l.text.as_str()).color(t.text)).wrap());
        }),
        None => {}
    }
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}
