// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The window of the conversations a server opens to its users (`talk.openRooms`): looked for by
//! name, and joined at a click (`talk.joinRoom`), a password asked for first where there is one.
//!
//! What is hostile here: the names and descriptions are strangers': on one line or a few, cut, never
//! a link. Nothing is joined by reading them. A password is typed in a box that keeps no copy, and
//! goes with its command alone.

use egui::{RichText, Ui};
use quatrelle_engine::Session;

use crate::dialogs::{button_row, title};
use crate::theme::Tokens;
use crate::{Action, Dialog};

/// How wide the window is, inside.
const WIDTH: f32 = 520.0;

/// What the window holds.
#[derive(Clone, Debug, Default)]
pub struct EnteringForm {
    /// The account whose server is looked through.
    pub(crate) account: String,
    pub(crate) error: Option<String>,
}

/// What opens the window; nothing where no server opens conversations.
pub(crate) fn open(s: &Session) -> Option<Action> {
    let account = s.talk_open_rooms_on().first().map(|a| a.to_string())?;
    Some(Action::Dialog(Dialog::TalkEntering(Box::new(EnteringForm { account, error: None }))))
}

/// The window; whether it stays open.
pub(crate) fn draw(ui: &mut Ui, f: &mut EnteringForm, s: &Session, t: &Tokens, _acts: &mut Vec<Action>) -> bool {
    ui.set_width(ui.available_width().min(WIDTH));
    title(ui, t, "Open conversations");
    if let Some(account) = s.account(&f.account) {
        ui.label(RichText::new(account.config.email.as_str()).color(t.dim).small());
    }
    if let Some(e) = &f.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    button_row(ui, |ui| !ui.button(tl!("Close")).clicked())
}
