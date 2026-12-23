// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The open space (the module's right pane): its name, its messages and the box to write in; asking to
//! choose one when none is open. For now its head says its name alone.

use egui::{RichText, Ui};
use quatrelle_engine::Session;
use quatrelle_engine::model::pim::teams::one_line;

use crate::panes::conversations::{self, ChatView, Reader};
use crate::{Action, UiState, theme, widgets};

/// The open space.
pub(crate) fn chat(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    conversations::draw_asks(ui, &mut ui_state.conversations, s, &ui_state.tokens, acts);
    let view = ChatView::of_webex(s);
    let open = view.open.and_then(|open| s.webex_chats.row(open));
    let Some(row) = open else {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(tl!("Choose a conversation")).color(ui_state.tokens.dim)));
        return;
    };
    let me = &s.prefs.webex_chat.me;
    let reader = Reader { me: &me.id, tenant: &me.org, members: &s.webex_chats.members, teams_link: None };
    let t = ui_state.tokens;
    let head = |_: &conversations::Pane, ui: &mut Ui, _: &mut Vec<Action>| {
        let name = widgets::one_line(ui, &one_line(&row.name), theme::bold(16.0), t.text, ui.available_width());
        ui.label(name);
    };
    conversations::show_chat(s, ui_state, ui, view, row, &reader, head, acts);
}
