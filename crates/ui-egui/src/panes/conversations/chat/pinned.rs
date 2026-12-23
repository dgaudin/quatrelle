// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The band of pinned messages, a line under the conversation's header: the pin, the latest
//! pinned message (its author, then its words, on one line, cut to the window) and how many are
//! pinned. A click goes to the message (`talk.openAt`, `teams.open` at it: the window comes back
//! around it when it doesn't hold it). None while the worker hasn't said what is pinned, or nothing is.
//!
//! What is hostile here: the author's name and the words are another person's, from the server:
//! drawn on one line ([`short_line`]), cut to the band's width; the click asks only for the id
//! the list carries, which the engine takes only as a number, of the open room.

use egui::{Sense, Ui};
use quatrelle_engine::model::pim::teams::{NAME_SHOWN, PinnedMessage, short_line};
use quatrelle_engine::{ChatService, Session};
use serde_json::json;

use crate::icons::{self, Icon};
use crate::theme::{self, Tokens};
use crate::{Action, widgets};

/// The most characters of the line kept before it is cut to the band's width.
const LINE_CHARS: usize = 200;

/// The messages pinned in the open conversation, the latest first.
fn pinned(s: &Session, service: ChatService) -> Option<(&str, &[PinnedMessage])> {
    match service {
        ChatService::Talk => {
            let t = &s.talk_chats;
            let (row, list) = t.pinned.as_ref().filter(|(row, list)| t.open.as_deref() == Some(row.as_str()) && !list.is_empty())?;
            Some((row.as_str(), list.as_slice()))
        }
        ChatService::Teams => {
            let t = &s.teams;
            let (chat, list) = t.pinned.as_ref().filter(|(chat, list)| t.open.as_deref() == Some(chat.as_str()) && !list.is_empty())?;
            Some((chat.as_str(), list.as_slice()))
        }
        // Webex says nothing of them.
        ChatService::Webex => None,
    }
}

/// The band: the latest pinned message and their number.
pub(crate) fn pinned_band(ui: &mut Ui, s: &Session, service: ChatService, t: &Tokens, acts: &mut Vec<Action>) {
    let Some((chat, list)) = pinned(s, service) else { return };
    let Some(first) = list.first() else { return };
    let author = short_line(&first.author, NAME_SHOWN);
    let said = short_line(&first.excerpt, LINE_CHARS);
    let line = if author.is_empty() { said } else { format!("{author}: {said}") };
    let count = tf!("Pinned: {n}", n = list.len());
    let band = egui::Frame::new().fill(t.surface).inner_margin(egui::Margin::symmetric(16, 5)).show(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), Sense::hover());
            icons::paint(ui.painter(), rect, Icon::Pin, t.dim);
            let wide = ui.painter().layout_no_wrap(count.clone(), theme::regular(12.0), t.dim).size().x;
            let room = (ui.available_width() - wide - ui.spacing().item_spacing.x * 2.0).max(40.0);
            let g = widgets::one_line(ui, &line, theme::regular(13.0), t.text, room);
            ui.label(g);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(&count).size(12.0).color(t.dim));
            });
        });
    });
    let rect = band.response.rect;
    let resp = ui.interact(rect, egui::Id::unique("pinned-band"), Sense::click());
    widgets::named(ui, &resp, tl!("Go to the pinned message"), true, None);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, t.border));
    if resp.on_hover_text(tl!("Go to the pinned message")).clicked() {
        let (verb, params) = match service {
            ChatService::Talk => ("talk.openAt", json!({"chat": chat, "message": first.id})),
            // As a search's hit opens its chat at the message found.
            ChatService::Teams => ("teams.open", json!({"chat": chat, "message": first.id})),
            ChatService::Webex => ("webex.open", json!({"chat": chat})),
        };
        acts.push(Action::Run(verb, params));
    }
}
