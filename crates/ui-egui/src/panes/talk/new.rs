// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The small window "New conversation with a customer": a name and Create. Creating makes a
//! public conversation on the Nextcloud server and opens a new mail with its link (`talk.newWithMail`);
//! the mail is only opened, never sent. The window asks, the command does.

use egui::{RichText, Ui};
use serde_json::json;

use crate::dialogs::{buttons, title};
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// The longest name typed (a room's name is at most 255 characters on the server).
const NAME_MAX: usize = 255;

/// What opens the window.
pub(crate) fn open() -> Action {
    Action::Dialog(Dialog::TalkNew { name: String::new(), error: None })
}

/// The menu beside "New conversation" (the list's, the ribbon's): the one with a customer.
pub(crate) fn items(ui: &mut Ui, acts: &mut Vec<Action>) {
    if ui.button(tl!("New conversation with a customer")).clicked() {
        acts.push(open());
        ui.close();
    }
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, name: &mut String, error: &mut Option<String>, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(360.0);
    title(ui, t, "New conversation with a customer");
    ui.label(RichText::new(tl!("Anyone with the link can join, with no account")).color(t.dim).small());
    ui.add_space(4.0);
    let r = ui.add(egui::TextEdit::singleline(name).hint_text(tl!("Conversation name")).char_limit(NAME_MAX).desired_width(f32::INFINITY));
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    if let Some(e) = error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let ready = !name.trim().is_empty();
    let (ok, cancel) = buttons(ui, t, "Create", ready);
    if ok {
        *error = None;
        acts.push(Action::Submit("talk.newWithMail", json!({"name": name.trim(), "intro": super::link_intro()})));
    }
    !cancel
}
