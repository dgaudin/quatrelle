// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The threads of the open Talk conversation in a column at the right of its messages: one open, or
//! their list (`conversations/threads.rs` draws them). In a pane too narrow for both, the column takes
//! the messages' place, but not while a voice message is recorded there. It is closed by its cross, by
//! its arrow when it is alone, by Esc, and with the conversation it is for; and by what was shared,
//! opened after it (`one_beside` in `talk.rs`: one column at a time).
//!
//! To come: those followed at the head of the list of conversations, the paperclip's "Start a
//! thread…", the bell, the menu, the keyboard, a click on a notification.

use egui::{Align, Layout, Ui};
use quatrelle_engine::model::pim::teams::ChatRow;
use quatrelle_engine::{ChatActionId, Session};
use serde_json::json;

use crate::icons::Icon;
use crate::panes::conversations::{self, ChatView, ConversationsUi, Pane, Reader};
use crate::{Action, UiState, i18n, theme, widgets};

/// How wide the column is at first and may be, and the narrowest pane that has room for it beside the
/// messages.
const WIDTH: f32 = 380.0;
const WIDTHS: std::ops::RangeInclusive<f32> = 320.0..=640.0;
const BOTH: f32 = 760.0;

/// Whether the column is to be shown beside the open conversation: a thread is open, or their list is.
pub(super) fn shown(s: &Session, c: &ConversationsUi) -> bool {
    let Some(open) = s.talk_chats.open.as_deref().filter(|o| s.talk_can_threads(o)) else { return false };
    s.talk_chats.thread.is_some() || c.threads.listed.as_deref() == Some(open)
}

/// "Threads" picked for conversation `chat`: their list shown beside it, or put away.
pub(crate) fn toggle(s: &Session, c: &mut ConversationsUi, chat: &str) -> Option<Action> {
    let here = s.talk_chats.open.as_deref() == Some(chat);
    let shown = here && c.threads.listed.as_deref() == Some(chat);
    c.threads.listed = (!shown && s.talk_can_threads(chat)).then(|| chat.to_string());
    // From the menu of another row: that conversation first.
    (c.threads.listed.is_some() && !here).then(|| Action::Run("talk.open", json!({"chat": chat})))
}

/// The column put away: the list, and the open thread closed.
pub(super) fn close(s: &Session, c: &mut ConversationsUi, acts: &mut Vec<Action>) {
    c.threads.listed = None;
    if let Some(chat) = s.talk_chats.open.as_deref().filter(|_| s.talk_chats.thread.is_some()) {
        acts.push(Action::Run("talk.closeThread", json!({"chat": chat})));
    }
}

/// Esc in Talk: the column put away, when it is shown and nothing over it, nor a box, has it first. What
/// is then to be done, if anything more is; none when Esc isn't the column's (`app/keys.rs`).
pub(crate) fn escape(ctx: &egui::Context, s: &Session, c: &mut ConversationsUi) -> Option<Vec<Action>> {
    let mine = shown(s, c) && !egui::Popup::is_any_open(ctx) && !conversations::takes_escape(ctx, c, s.talk_chats.open.as_deref());
    mine.then(|| {
        let mut acts = Vec::new();
        close(s, c, &mut acts);
        acts
    })
}

/// The button of the bar of the open conversation, where threads can be shown.
pub(super) fn button(s: &Session, p: &Pane, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    if s.talk_can_threads(chat) && widgets::bar_icon_button(ui, Icon::Threads, "Threads", &p.t).clicked() {
        acts.push(super::pick(chat, ChatActionId::Threads));
    }
}

/// The column of the open conversation `row`, when it is shown; whether it took the messages' place.
pub(super) fn column(s: &Session, st: &mut UiState, ui: &mut Ui, row: &ChatRow, reader: &Reader, acts: &mut Vec<Action>) -> bool {
    if !shown(s, &st.conversations) {
        st.conversations.threads.listed = None;
        return false;
    }
    let alone = ui.available_width() < BOTH;
    // A microphone open says so in the box's place: that is never hidden.
    if alone && st.conversations.sound.taking.is_some() {
        return false;
    }
    let mut inside = |ui: &mut Ui| match ChatView::of_thread(s) {
        Some(view) => conversations::thread_pane(s, st, ui, view, row, reader, alone, acts),
        None => listed(s, st, ui, &row.id, acts),
    };
    if alone {
        inside(ui);
    } else {
        let end = if i18n::current().rtl() { egui::Panel::left("talk-threads") } else { egui::Panel::right("talk-threads") };
        let widths = conversations::thread_widths(WIDTHS, ui.available_width());
        end.resizable(true).default_size(WIDTH).size_range(widths).frame(egui::Frame::new()).show(ui, inside);
    }
    alone
}

/// The threads of the open conversation, listed.
fn listed(s: &Session, st: &mut UiState, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    let t = st.tokens;
    egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(widgets::one_line(ui, tl!("Threads"), theme::bold(15.0), t.text, (ui.available_width() - 40.0).max(60.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::tiny_icon_button(ui, Icon::Close, "Close", &t).clicked() {
                    close(s, &mut st.conversations, acts);
                }
            });
        });
        let threads = s.talk_chats.threads_of(chat);
        let write = !s.talk_chats.read_only;
        if conversations::thread_list(ui, &t, &s.clock, conversations::Service::Talk, chat, threads, write, acts) {
            conversations::begin_thread(&mut st.conversations, chat);
        }
    });
}
