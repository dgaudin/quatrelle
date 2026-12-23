// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An open thread, beside its conversation or in its place: its title and the conversation it is of,
//! its first message, how many answered, the replies, and a box to answer in ([`pane`]). The messages
//! and the box are the conversation's own parts (`chat.rs`, `writing.rs`), drawn on the thread's
//! window: reactions, edits, files, polls and sounds need nothing of their own here.
//!
//! Its bell and ⋯ are `menus/thread.rs`'.

use egui::{Align, Layout, RichText, Sense, Ui, pos2, vec2};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::{ChatRow, one_line};
use serde_json::json;

use super::super::menus::{thread_refused, thread_tools};
use super::super::view::{ChatView, ThreadView};
use super::super::{ConversationsUi, Pane, Reader, Reading, show_chat};
use super::{heading, place, replies, start};
use crate::icons::Icon;
use crate::{Action, UiState, i18n, theme, widgets};

/// The narrowest its conversation is left beside it: its messages and its box are read whole there.
const BESIDE: f32 = 380.0;

/// How wide the column of a thread may be, of the `widths` it has, in a pane `room` wide.
pub(crate) fn widths(widths: std::ops::RangeInclusive<f32>, room: f32) -> std::ops::RangeInclusive<f32> {
    let (least, most) = (*widths.start(), *widths.end());
    least..=(room - BESIDE).clamp(least, most.max(least))
}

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
    let (toward, away) = (Layout::left_to_right(Align::Center), Layout::right_to_left(Align::Center));
    let (toward, away) = if i18n::current().rtl() { (away, toward) } else { (toward, away) };
    // What is at its end first: the title has the rest.
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 24.0), away, |ui| {
        if !alone {
            close |= widgets::tiny_icon_button(ui, Icon::Close, "Close the thread", &p.t).clicked();
        }
        thread_tools(p, ui, thread.summary, acts);
        ui.with_layout(toward, |ui| {
            if alone {
                close |= widgets::tiny_icon_button(ui, Icon::Back, "Back", &p.t).clicked();
            }
            heading(ui, &p.t, thread.summary, 15.0, ui.available_width());
        });
    });
    // Under the title, on its side.
    let side = if i18n::current().rtl() { Align::Max } else { Align::Min };
    ui.with_layout(Layout::top_down(side), |ui| {
        let of = widgets::shorten(&one_line(&row.name), 60);
        ui.label(RichText::new(tf!("in {conversation}", conversation = of)).size(12.5).color(p.t.dim));
        thread_refused(p, ui, thread.summary);
        for said in thread.note.as_deref().into_iter().chain(thread.loading.then_some(tl!("Loading…"))) {
            ui.label(RichText::new(said).size(12.5).color(p.t.dim));
        }
    });
    if let Some(chat) = p.view.open.filter(|_| close) {
        acts.extend(p.view.service.act("closeThread", json!({"chat": chat})));
    }
}

/// Under the first message of the open thread: how many answered it, before a line; the line alone when
/// nobody has.
pub(in super::super) fn beginning(p: &Pane, ui: &mut Ui, thread: &ThreadView) {
    ui.add_space(8.0);
    let label = if thread.summary.replies == 0 { String::new() } else { replies(thread.summary.replies) };
    let g = ui.painter().layout_no_wrap(label.clone(), theme::regular(12.0), p.t.dim);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 4.0), Sense::hover());
    if !label.is_empty() {
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
    }
    let wide = if g.size().x > 0.0 { g.size().x + 8.0 } else { 0.0 };
    let left = start(r, wide, r.width() - wide);
    ui.painter().hline(left..=left + r.width() - wide, r.center().y, egui::Stroke::new(1.0, p.t.border));
    ui.painter().galley(pos2(start(r, 0.0, g.size().x), r.top() + 2.0), g, p.t.dim);
}
