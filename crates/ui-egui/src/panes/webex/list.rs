// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The spaces (the module's left pane): one row each, favourites first, then the most recently active.
//! For now the rows alone.

use egui::Ui;
use quatrelle_engine::Session;

use crate::panes::conversations::{ChatView, rows_pane};
use crate::{Action, UiState};

/// The list: the rows of the spaces, or that there is none.
pub(crate) fn list(s: &Session, ui_state: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = ui_state.tokens;
    let view = ChatView::of_webex(s);
    if view.rows.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(tl!("No conversations yet")).color(t.dim)));
        return;
    }
    rows_pane(s, &view, &mut ui_state.conversations, &ui_state.teams_queue.pictures, ui, &t, acts);
}
