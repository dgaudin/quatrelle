// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An open thread, beside its conversation or in its place: its title and the conversation it is of,
//! its first message, how many answered, the replies, and a box to answer in ([`pane`]). The messages
//! and the box are the conversation's own parts (`chat.rs`, `writing.rs`), drawn on the thread's
//! window: reactions, edits, files, polls and sounds need nothing of their own here.
//!
//! To come: the bell (as the conversation, all messages, mentions, nothing), ⋯ (rename it, copy the
//! link of its first message).

use egui::{Align, Layout, RichText, Sense, Ui, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{ChatRow, one_line};
use serde_json::json;

use super::super::view::{ChatView, ThreadView};
use super::super::{ConversationsUi, Pane, Reader, Reading, show_chat};
use super::{place, replies};
use crate::icons::{self, Icon};
use crate::{Action, UiState, theme, widgets};

/// The thread `view` is of, of the conversation `row`, read by `reader`; `alone`: in the
/// conversation's place, which its arrow goes back to.
pub(crate) fn pane(s: &Session, st: &mut UiState, ui: &mut Ui, view: ChatView, row: &ChatRow, reader: &Reader, alone: bool, acts: &mut Vec<Action>) {
    let Some(thread) = view.thread.clone() else { return };
    let c = &mut st.conversations;
    let at = place(&thread.root);
    if c.threads.reading.place != at {
        c.threads.reading = Reading { place: at, ..Reading::default() };
    }
    turn(c);
    show_chat(s, st, ui, view, row, reader, |p, ui, acts| head(p, ui, &thread, row, alone, acts), acts);
    turn(&mut st.conversations);
}

/// The thread's reading put in the conversation's place, or back in its own.
fn turn(c: &mut ConversationsUi) {
    std::mem::swap(&mut c.reading, &mut c.threads.reading);
}

/// Its title and its conversation, and the way out of it.
fn head(p: &Pane, ui: &mut Ui, thread: &ThreadView, row: &ChatRow, alone: bool, acts: &mut Vec<Action>) {
    let mut close = false;
    ui.horizontal(|ui| {
        if alone {
            close |= widgets::tiny_icon_button(ui, Icon::Back, "Back", &p.t).clicked();
        }
        let (at, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        icons::paint(ui.painter(), at, Icon::Threads, p.t.dim);
        let title = thread.summary.title.as_deref().unwrap_or_default();
        let g = widgets::one_line(ui, title, theme::bold(15.0), p.t.text, (ui.available_width() - 40.0).max(60.0));
        ui.label(g);
        if !alone {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= widgets::tiny_icon_button(ui, Icon::Close, "Close the thread", &p.t).clicked();
            });
        }
    });
    let of = widgets::shorten(&one_line(&row.name), 60);
    ui.label(RichText::new(tf!("in {conversation}", conversation = of)).size(12.5).color(p.t.dim));
    for said in thread.note.as_deref().into_iter().chain(thread.loading.then_some(tl!("Loading…"))) {
        ui.label(RichText::new(said).size(12.5).color(p.t.dim));
    }
    if let Some(chat) = p.view.open.filter(|_| close) {
        acts.extend(p.view.service.act("closeThread", json!({"chat": chat})));
    }
}

/// Under the first message of the open thread: how many answered it, between two lines.
pub(in super::super) fn beginning(p: &Pane, ui: &mut Ui, thread: &ThreadView) {
    ui.add_space(8.0);
    let label = replies(thread.summary.replies);
    let g = ui.painter().layout_no_wrap(label, theme::regular(12.0), p.t.dim);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 4.0), Sense::hover());
    let (left, stroke) = (r.left() + g.size().x + 8.0, egui::Stroke::new(1.0, p.t.border));
    ui.painter().galley(r.left_top() + vec2(0.0, 2.0), g, p.t.dim);
    ui.painter().hline(left..=r.right(), r.center().y, stroke);
}
