// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in the open conversation (`talk.shared`), in a column at the right of its
//! messages: its pictures, files, links, voice messages… by kind (`shared/rows.rs`). In a pane too
//! narrow for both, the column takes the messages' place, but not while a voice message is
//! recorded there. It is closed by its cross, by Esc, and with the conversation it is for.
//!
//! What is hostile here: everything listed is a stranger's, drawn by the cards the messages have
//! (`conversations/chat/shared.rs`), with their guards: nothing is fetched without a click but the
//! preview of a picture on the user's own server.

use egui::{Align, Layout, Ui};
use quatrelle_engine::{ChatActionId, Session};
use serde_json::json;

use crate::icons::Icon;
use crate::panes::conversations::{self, ChatView, ConversationsUi, Pane, Reader};
use crate::theme;
use crate::{Action, UiState, i18n, widgets};

mod rows;

/// How wide the column is, and the narrowest pane that has room for it beside the messages.
const WIDTH: f32 = 320.0;
const BOTH: f32 = 760.0;

/// What the window keeps of the column.
#[derive(Clone, Debug, Default)]
pub(crate) struct SharedUi {
    /// The conversation it is open for (a row id).
    pub(crate) chat: Option<String>,
}

/// "Files and links" picked for conversation `chat`: the column shown beside it, or put away.
pub(crate) fn toggle(s: &Session, c: &mut ConversationsUi, chat: &str) -> Option<Action> {
    let shown = c.shared.chat.as_deref() == Some(chat) && s.talk_chats.open.as_deref() == Some(chat);
    c.shared.chat = (!shown && s.talk_can_shared(chat)).then(|| chat.to_string());
    // From the menu of another row: that conversation first.
    let elsewhere = c.shared.chat.is_some() && s.talk_chats.open.as_deref() != Some(chat);
    elsewhere.then(|| Action::Run("talk.open", json!({"chat": chat})))
}

/// Esc in Talk: the column put away, when it is shown and nothing over it, nor the box, has it first.
/// Whether it was (`app/keys.rs`).
pub(crate) fn escape(ctx: &egui::Context, s: &Session, c: &mut ConversationsUi) -> bool {
    let open = s.talk_chats.open.as_deref();
    let shown = open.is_some() && c.shared.chat.as_deref() == open && s.talk_can_shared(open.unwrap_or_default());
    let mine = shown && !egui::Popup::is_any_open(ctx) && !conversations::takes_escape(ctx, c, open);
    if mine {
        c.shared.chat = None;
    }
    mine
}

/// The button of the bar of the open conversation, where what was shared can be shown.
pub(super) fn button(s: &Session, p: &Pane, ui: &mut Ui, chat: &str, acts: &mut Vec<Action>) {
    if s.talk_can_shared(chat) && widgets::bar_icon_button(ui, Icon::Image, "Files and links", &p.t).clicked() {
        acts.push(super::pick(chat, ChatActionId::SharedItems));
    }
}

/// The column of the open conversation, when it is shown; whether it took the messages' place.
pub(super) fn column(s: &Session, st: &mut UiState, ui: &mut Ui, reader: &Reader, acts: &mut Vec<Action>) -> bool {
    let view = ChatView::of_talk(s);
    let shown = view.open.is_some_and(|o| st.conversations.shared.chat.as_deref() == Some(o) && s.talk_can_shared(o));
    if !shown {
        st.conversations.shared.chat = None;
        return false;
    }
    let alone = ui.available_width() < BOTH;
    // A microphone open says so in the box's place: that is never hidden.
    if alone && st.conversations.sound.taking.is_some() {
        return false;
    }
    let mut close = false;
    let UiState { conversations: c, teams_queue, tokens, .. } = st;
    let pane = Pane::of(s, view, *tokens, &teams_queue.pictures, reader, false);
    let inside = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            let g = widgets::one_line(ui, tl!("Files and links"), theme::bold(15.0), pane.t.text, (ui.available_width() - 40.0).max(60.0));
            ui.label(g);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= widgets::tiny_icon_button(ui, Icon::Close, "Close", &pane.t).clicked();
            });
        });
        rows::list(&pane, c, ui, acts);
    };
    let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 10));
    if alone {
        frame.show(ui, inside);
    } else {
        let end = if i18n::current().rtl() { egui::Panel::left("talk-shared") } else { egui::Panel::right("talk-shared") };
        end.resizable(false).default_size(WIDTH).size_range(WIDTH..=WIDTH).frame(frame).show(ui, inside);
    }
    if close {
        st.conversations.shared.chat = None;
    }
    alone
}
