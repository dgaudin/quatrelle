// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The lines of the column of what was shared: a section for each kind there is something of, the
//! pictures that have a preview as thumbnails, each other message by its cards.

use egui::{RichText, Sense, Ui, vec2};
use quatrelle_engine::model::pim::talk::SharedKind;
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage};
use serde_json::json;

use crate::Action;
use crate::panes::conversations::{ConversationsUi, Pane, shared_cards, shared_thumbnail};
use crate::theme;

/// A thumbnail's side.
const THUMB: f32 = 88.0;

/// Every section, under one another; "Nothing was shared here yet" when the server has none.
pub(super) fn list(p: &Pane, c: &ConversationsUi, ui: &mut Ui, acts: &mut Vec<Action>) {
    let shared = &p.session().talk_chats.shared;
    if shared.lists.iter().all(|l| l.messages.is_empty()) {
        ui.label(RichText::new(tl!("Nothing was shared here yet")).color(p.t.dim));
        return;
    }
    egui::ScrollArea::vertical().id_salt("talk-shared-list").auto_shrink([false, false]).show(ui, |ui| {
        for l in shared.lists.iter().filter(|l| !l.messages.is_empty()) {
            ui.add_space(8.0);
            ui.label(RichText::new(tl!(l.kind.title())).font(theme::bold(13.0)).color(p.t.text));
            let pictures: Vec<(&ChatMessage, &str)> = if l.kind == SharedKind::Media { pictures(&l.messages) } else { Vec::new() };
            ui.horizontal_wrapped(|ui| pictures.iter().for_each(|(m, file)| thumbnail(p, c, ui, m, file, acts)));
            for m in l.messages.iter().filter(|m| !pictures.iter().any(|(x, _)| x.id == m.id)) {
                shared_cards(p, c, ui, m, ui.available_width(), acts);
            }
        }
    });
}

/// The pictures of `messages` that have a preview, each with its message.
fn pictures(messages: &[ChatMessage]) -> Vec<(&ChatMessage, &str)> {
    let of = |m: &'_ ChatMessage| -> Option<usize> { m.attachments.iter().position(|a| matches!(a, Attachment::Shared { preview: Some(_), .. })) };
    messages
        .iter()
        .filter_map(|m| match m.attachments.get(of(m)?)? {
            Attachment::Shared { id, .. } => Some((m, id.as_str())),
            _ => None,
        })
        .collect()
}

/// One of them: a click opens it, as its card's Open does.
fn thumbnail(p: &Pane, c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, file: &str, acts: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(THUMB, THUMB), Sense::click());
    shared_thumbnail(p, c, ui, file, rect, acts);
    if resp.clicked() {
        acts.push(Action::Run("talk.download", json!({"message": m.id, "attachment": file})));
    }
}
