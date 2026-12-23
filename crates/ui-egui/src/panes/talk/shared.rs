// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared in the open conversation (`talk.shared`), in a column at the right of its
//! messages: its pictures, files, links, voice messages… by kind (`shared/rows.rs`). In a pane too
//! narrow for both, the column takes the messages' place, but not while a voice message is
//! recorded there. It is closed by its cross, by Esc, and with the conversation it is for.
//!
//! The newest of each kind are asked for as it opens, and again when a message with something in it
//! comes to the open conversation; "Show all" has one kind alone, a page at a time.
//!
//! What is hostile here: everything listed is a stranger's, drawn by the cards the messages have
//! (`conversations/chat/shared.rs`), with their guards: nothing is fetched without a click but the
//! preview of a picture on the user's own server.

use egui::{Align, Layout, Ui};
use quatrelle_engine::model::pim::talk::SharedKind;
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
    /// The one kind shown, all of it; none: the newest of each.
    pub(crate) kind: Option<SharedKind>,
    /// It has the messages' place: they aren't drawn.
    pub(crate) alone: bool,
    /// What was shared was asked for since it opened, and the newest message with something in it then.
    asked: bool,
    newest: Option<String>,
    /// How tall each line was drawn, by its first message, at the width the lines have.
    heights: rows::Heights,
}

impl SharedUi {
    /// Opened for `chat`, or put away.
    fn turn(&mut self, chat: Option<String>) {
        *self = SharedUi { chat, ..SharedUi::default() };
    }
}

/// The newest message of the open conversation's window that carries something.
fn newest(s: &Session) -> Option<&str> {
    s.talk_chats.window.iter().rev().find(|m| !m.attachments.is_empty()).map(|m| m.id.as_str())
}

/// What was shared asked for, once as the column opens (and when the conversation, opened again, has
/// forgotten it), then as something new comes.
fn ask(s: &Session, c: &mut SharedUi, chat: &str, acts: &mut Vec<Action>) {
    let shared = &s.talk_chats.shared;
    if shared.waiting.is_some() {
        return;
    }
    let now = newest(s);
    let forgotten = !shared.told && shared.error.is_none();
    if !c.asked || forgotten || (now.is_some() && c.newest.as_deref() != now) {
        (c.asked, c.newest) = (true, now.map(str::to_string));
        acts.push(Action::Run("talk.shared", json!({"chat": chat})));
    }
}

/// Why the server wasn't heard, in the interface's words: a waiting room says what it is.
fn why(said: &str) -> String {
    const LOBBY: &str = "Waiting room: only moderators come in";
    if said == LOBBY { tl!("Waiting room: only moderators come in").to_string() } else { super::why_text(said) }
}

/// "Files and links" picked for conversation `chat`: the column shown beside it, or put away.
pub(crate) fn toggle(s: &Session, c: &mut ConversationsUi, chat: &str) -> Option<Action> {
    let shown = c.shared.chat.as_deref() == Some(chat) && s.talk_chats.open.as_deref() == Some(chat);
    c.shared.turn((!shown && s.talk_can_shared(chat)).then(|| chat.to_string()));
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
        c.shared.turn(None);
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
        if st.conversations.shared.chat.is_some() {
            st.conversations.shared.turn(None);
        }
        return false;
    }
    let alone = ui.available_width() < BOTH;
    // A microphone open says so in the box's place: that is never hidden.
    let hidden = alone && st.conversations.sound.taking.is_some();
    st.conversations.shared.alone = alone && !hidden;
    if hidden {
        return false;
    }
    let chat = view.open.unwrap_or_default();
    ask(s, &mut st.conversations.shared, chat, acts);
    let mut close = false;
    let mut kind = st.conversations.shared.kind;
    let mut heights = std::mem::take(&mut st.conversations.shared.heights);
    let UiState { conversations: c, teams_queue, tokens, .. } = st;
    let pane = Pane::of(s, view, *tokens, &teams_queue.pictures, reader, false);
    let inside = |ui: &mut Ui| {
        ui.horizontal(|ui| {
            if kind.is_some() {
                let back = if i18n::current().rtl() { Icon::ChevronRight } else { Icon::ChevronLeft };
                if widgets::tiny_icon_button(ui, back, "Back", &pane.t).clicked() {
                    kind = None;
                }
            }
            let title = kind.map_or("Files and links", SharedKind::title);
            let g = widgets::one_line(ui, tl!(title), theme::bold(15.0), pane.t.text, (ui.available_width() - 40.0).max(60.0));
            ui.label(g);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= widgets::tiny_icon_button(ui, Icon::Close, "Close", &pane.t).clicked();
            });
        });
        match rows::list(&pane, c, ui, chat, kind, &mut heights, acts) {
            Some(rows::Did::All(k)) => kind = Some(k),
            // The messages, to see it in.
            Some(rows::Did::Went) => close |= alone,
            None => {}
        }
    };
    let frame = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 10));
    if alone {
        frame.show(ui, inside);
    } else {
        let end = if i18n::current().rtl() { egui::Panel::left("talk-shared") } else { egui::Panel::right("talk-shared") };
        end.resizable(false).default_size(WIDTH).size_range(WIDTH..=WIDTH).frame(frame).show(ui, inside);
    }
    let c = &mut st.conversations.shared;
    (c.kind, c.heights) = (kind, heights);
    if close {
        c.turn(None);
    }
    alone
}
