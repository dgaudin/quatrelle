// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The quote over the box when a Talk message is answered ([`ConversationsUi::replying`]): "Replying
//! to {name}", the message's first line, and a cross, "Remove the quote". Enter sends the words
//! with `replyTo` and the quote is forgotten; so is it when the user takes it away, changes
//! conversation, or the message is no longer in the window (the engine answers only a message it
//! shows).
//!
//! What is hostile here: the name and the line are another person's: on one line, cut to the
//! box ([`short_line`]).

use quatrelle_engine::ChatMembers;
use quatrelle_engine::model::pim::teams::{ChatMessage, short_line};

use super::super::chat::name_of;
use super::*;

/// The most characters of the quoted line drawn.
const LINE_CHARS: usize = 120;

/// The quote of the open chat, taken out of the screen's state for the frame (put back with the
/// box's other state): none for the new conversation or another chat's.
pub(super) fn take(c: &mut ConversationsUi, chat: &str, new: bool) -> Option<(String, String)> {
    c.replying.take().filter(|(of, _)| of == chat && !new)
}

/// The message the quote is of, when the window still holds it.
fn quoted<'a>(view: &'a ChatView, reply: &(String, String)) -> Option<&'a ChatMessage> {
    view.window.iter().find(|m| m.id == reply.1)
}

/// The quote over the box: its name, its line and a cross. Forgotten when its message left the
/// window or the user clicked the cross.
pub(super) fn banner(ui: &mut Ui, t: &Tokens, view: &ChatView, reply: &mut Option<(String, String)>) {
    let Some(r) = reply.as_ref() else { return };
    let Some(m) = quoted(view, r) else {
        *reply = None;
        return;
    };
    let name = widgets::shorten(&name_of(view.service, &ChatMembers::default(), &m.sender), 60);
    let line = short_line(&m.plain_or_files(), LINE_CHARS);
    let mut removed = false;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(3.0, 30.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 1.0, t.accent);
        ui.vertical(|ui| {
            ui.label(RichText::new(tf!("Replying to {name}", name = name)).size(12.5).color(t.dim));
            ui.label(RichText::new(line).size(12.5).color(t.text));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            removed = widgets::bar_icon_button(ui, Icon::Close, "Remove the quote", t).clicked();
        });
    });
    ui.add_space(2.0);
    if removed {
        *reply = None;
    }
}

/// `replyTo` in the params of a message sent: the quote's message, and the quote forgotten.
pub(super) fn attach(params: &mut Map<String, Value>, reply: &mut Option<(String, String)>) {
    if let Some((_, message)) = reply.take() {
        params.insert("replyTo".into(), json!(message));
    }
}
