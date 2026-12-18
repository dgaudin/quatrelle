// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The passwords of Nextcloud links to send apart: once a message whose links are protected is
//! sent, a bar over the panes says so, with Copy (the password to the clipboard, never drawn)
//! and a × that forgets the reminder. The reminders are kept in memory only.
//!
//! The first [`SHOWN`] reminders have a line each; the others are counted, and come up as those
//! are dismissed.
//!
//! What is hostile here: the files' names (from the user's Nextcloud), drawn on one line without
//! control or bidi characters, cut.

use crate::*;

/// The reminders drawn at once, one line each.
const SHOWN: usize = 3;
/// The most characters of the files' names drawn on a line.
const NAMES_MAX: usize = 300;

impl MailApp {
    /// Some password of a link sent is still to be sent apart.
    pub(crate) fn passwords_on(&self) -> bool {
        !self.session.cloud.reminders.is_empty()
    }

    /// The bar: a line for each reminder, with Copy and ×, and a count of the others.
    pub(crate) fn passwords_bar(&self, ui: &mut Ui, acts: &mut Vec<Action>) {
        use quatrelle_engine::model::pim::teams::{first_line, one_line};
        let t = self.ui.tokens;
        let all = &self.session.cloud.reminders;
        for (i, r) in all.iter().enumerate().take(SHOWN) {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                icons::paint(ui.painter(), rect, Icon::Lock, t.warn);
                let names = first_line(&r.names.iter().map(|n| one_line(n)).collect::<Vec<_>>().join(", "), NAMES_MAX);
                let said = tf!("The link to {names} is protected by a password. Send it separately.", names = names);
                ui.label(RichText::new(said).color(t.text));
                if ui.button(tl!("Copy")).on_hover_text(tl!("Copy the password")).clicked() {
                    ui.ctx().copy_text(r.password.0.to_string());
                }
                if widgets::tiny_icon_button(ui, Icon::Close, "Forget this reminder", &t).clicked() {
                    acts.push(Action::Run("cloud.dismissReminder", json!({"index": i})));
                }
            });
        }
        let more = all.len().saturating_sub(SHOWN);
        if more > 0 {
            ui.label(RichText::new(tf!("{count} more passwords to send separately", count = more)).color(t.dim));
        }
    }
}
