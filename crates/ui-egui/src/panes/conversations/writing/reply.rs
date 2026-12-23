// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The quote over the box when a message is answered, of Talk's or of Webex's (`Reading::replying`): "Replying
//! to {name}", the message's first line, and a cross, "Remove the quote". Enter sends the words
//! with `replyTo` and the quote is forgotten; so is it when the user takes it away, changes
//! conversation, or the message is no longer in the window (the engine answers only a message it
//! shows). An answer to an answer goes to the first message of its thread in Webex, which has one level of
//! them ([`answered`]).
//!
//! What is hostile here: the name and the line are another person's: on one line, cut to the
//! box ([`short_line`]).

use quatrelle_engine::ChatMembers;
use quatrelle_engine::model::pim::teams::{ChatMessage, short_line};
use quatrelle_engine::model::pim::webex::assumed::reply_parent;

use super::super::chat::name_of;
use super::*;

/// The key of the box of a private reply being written (`Reading::private_draft`): not a
/// chat's id.
pub(crate) const PRIVATE: &str = "\u{1}private";

/// The most characters of the quoted line drawn.
const LINE_CHARS: usize = 120;

/// The quote of the open chat, taken out of the screen's state for the frame (put back with the
/// box's other state): none for the new conversation or another chat's.
pub(super) fn take(c: &mut ConversationsUi, chat: &str, new: bool) -> Option<(String, String)> {
    c.reading.replying.take().filter(|(of, _)| of == chat && !new)
}

/// The message the quote is of, when the window still holds it.
fn quoted<'a>(view: &'a ChatView, reply: &(String, String)) -> Option<&'a ChatMessage> {
    view.window.iter().find(|m| m.id == reply.1)
}

/// The quote over the box: its name, its line and a cross. Forgotten when its message left the
/// window or the user clicked the cross.
pub(super) fn banner(ui: &mut Ui, t: &Tokens, view: &ChatView, reply: &mut Option<(String, String)>) {
    // Talk's messages say who they are of themselves.
    banner_among(ui, t, view, &ChatMembers::default(), reply);
}

/// [`banner`] in a conversation of these `members`: named as over their messages.
pub(super) fn banner_among(ui: &mut Ui, t: &Tokens, view: &ChatView, members: &ChatMembers, reply: &mut Option<(String, String)>) {
    let Some(r) = reply.as_ref() else { return };
    let Some(m) = quoted(view, r) else {
        *reply = None;
        return;
    };
    let name = widgets::shorten(&name_of(view.service, members, &m.sender), 60);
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

/// `replyTo` in the params of a message sent: the quote's message ([`answered`]), and the quote
/// forgotten.
pub(super) fn attach(params: &mut Map<String, Value>, view: &ChatView, reply: &mut Option<(String, String)>) {
    if let Some((_, message)) = reply.take() {
        params.insert("replyTo".into(), json!(answered(view, &message)));
    }
}

/// The message that an answer to `message` is sent as an answer to: itself, but in Webex the first of its
/// thread. While the window doesn't hold that one, itself again: the engine answers only a message it
/// shows, and finds the first from it.
fn answered<'a>(view: &'a ChatView, message: &'a str) -> &'a str {
    match view.service {
        Service::Teams | Service::Talk => message,
        Service::Webex => {
            let first = view.message(message).map(reply_parent).filter(|first| view.message(first).is_some());
            first.unwrap_or(message)
        }
    }
}

/// `text` put in the box of `chat`, after what it holds (a blank line between), the caret at its
/// end and the keyboard given to the box: a message forwarded, a private reply's quote.
pub(crate) fn prepare(c: &mut ConversationsUi, chat: &str, text: &str) {
    let d = draft(c, chat);
    let new = if d.text.trim().is_empty() { text.to_string() } else { format!("{}\n\n{text}", d.text.trim_end()) };
    let end = new.chars().count();
    d.styles = Styles::default();
    d.mentions.clear();
    d.text = new;
    d.sel = end..end;
    d.caret_to = Some(end..end);
    d.changed();
}

/// The keyboard given to the box whose draft is `key` ([`Reading::key`](super::super::Reading::key)),
/// where it was left in it, once it is drawn: on the user's own gesture alone, or what they type for one
/// place would go in another.
pub(crate) fn keyboard_to(c: &mut ConversationsUi, key: &str) {
    let d = draft(c, key);
    if d.caret_to.is_none() {
        d.caret_to = Some(d.sel.clone());
    }
}

/// The line over the box of a private reply: whom it is for, and a cross to drop it. True when
/// the cross was clicked.
pub(super) fn private_banner(ui: &mut Ui, t: &Tokens, name: &str) -> bool {
    let name = widgets::shorten(name, 60);
    let mut dropped = false;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(3.0, 20.0), egui::Sense::hover());
        ui.painter().rect_filled(rect, 1.0, t.accent);
        ui.label(RichText::new(tf!("Private reply to {name}", name = name)).size(12.5).color(t.dim));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            dropped = widgets::bar_icon_button(ui, Icon::Close, "Drop the private reply", t).clicked();
        });
    });
    ui.add_space(2.0);
    dropped
}

/// Enter in a private reply's box: what is written goes to the one it is for, `talk.sendPrivately`,
/// which makes the conversation of two with them as it sends. The words stay in the box until the
/// server has answered (a refusal leaves them to send again); nothing goes while one is on its way.
pub(super) fn send_private(s: &Session, d: &ChatDraft, origin: Option<&(String, String)>, acts: &mut Vec<Action>) {
    let Some((chat, of)) = origin else { return };
    if s.talk_chats.private_reply.as_ref().is_some_and(|p| p.sending.is_some()) {
        return;
    }
    let Some(params) = message(d, false) else { return };
    let text = params.get("text").cloned().unwrap_or_default();
    acts.extend(Service::Talk.act("sendPrivately", json!({"chat": chat, "message": of, "text": text})));
}
