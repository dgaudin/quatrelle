// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A poll in a Talk conversation, as a card: its question, its answers to choose from, the counts
//! its server gives.
//!
//! What is hostile here: the question, the answers and the names of those who voted are
//! strangers': each on one line without bidi or control characters, cut to the card.

use egui::Ui;
use quatrelle_engine::model::pim::teams::{Attachment, ChatMessage, is_bidi, one_line};

use super::{ConversationsUi, Pane};
use crate::icons::{self, Icon};
use crate::{Action, theme, widgets};

/// The most polls of a message drawn.
const MOST: usize = 20;

/// The message's polls, each a card.
pub(super) fn cards(p: &Pane, _c: &ConversationsUi, ui: &mut Ui, m: &ChatMessage, width: f32, _acts: &mut Vec<Action>) {
    let t = &p.t;
    let polls = m.attachments.iter().filter_map(|a| if let Attachment::Poll { question, .. } = a { Some(question) } else { None });
    for question in polls.take(MOST) {
        let line: String = one_line(question).chars().filter(|&c| !is_bidi(c)).collect();
        ui.add_space(4.0);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6).inner_margin(8).show(ui, |ui| {
            ui.set_max_width(width.min(340.0));
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(egui::vec2(20.0, 20.0), egui::Sense::hover());
                icons::paint(ui.painter(), r, Icon::Poll, t.accent);
                let g = widgets::one_line(ui, &line, theme::bold(13.0), t.text, ui.available_width());
                ui.label(g);
            });
        });
    }
}
