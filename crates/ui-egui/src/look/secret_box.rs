// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The box a password, a PIN, a passphrase or a key is typed in, the same in every window: shown
//! as dots, never cut or copied (egui's rule for a masked box), and with no undo history.
//!
//! egui keeps each box's undo history in its memory for as long as Quatrelle runs, and that
//! history holds the text as it was typed: for a secret, the secret itself, in the clear, long
//! after the window that asked for it is gone. Here it's emptied right after the box is drawn, on
//! every frame, so the box's state never keeps what was typed (Ctrl+Z does nothing in it).
//!
//! What is protected: what the user types. Nothing here comes from outside.

/// Adds `edit` as a secret's box (masked, no undo history), at `size` when given (as
/// `add_sized` does): its response.
pub(crate) fn add(ui: &mut egui::Ui, edit: egui::TextEdit<'_>, size: Option<egui::Vec2>) -> egui::Response {
    let edit = edit.password(true);
    let r = match size {
        Some(size) => ui.add_sized(size, edit),
        None => ui.add(edit),
    };
    forget_typing(ui.ctx(), r.id);
    r
}

/// Empties the undo history of box `id`, where egui keeps each version of what was typed.
fn forget_typing(ctx: &egui::Context, id: egui::Id) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        state.clear_undoer();
        egui::TextEdit::store_state(ctx, id, state);
    }
}

#[cfg(test)]
pub(crate) mod tests;
