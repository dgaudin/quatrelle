// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: an account's own name, which the folder pane shows it by (Outlook's Account name).

use super::*;

pub(super) fn draw(
    ui: &mut Ui,
    account: &str,
    name: &mut String,
    error: &mut Option<String>,
    s: &Session,
    t: &Tokens,
    acts: &mut Vec<Action>,
) -> bool {
    // Removed while the box was open: nothing to name.
    let Some(a) = s.account(account) else { return false };
    ui.set_width(380.0);
    title(ui, t, "Rename account");
    let about = tf!("The folder pane shows {email} by this name. Left empty, it shows the address.", email = a.config.email);
    ui.add(egui::Label::new(RichText::new(about).color(t.dim)).wrap());
    ui.add_space(8.0);
    let mut out = egui::TextEdit::singleline(name).hint_text(tl!("Account name")).char_limit(100).desired_width(f32::INFINITY).show(ui);
    // The one thing to type: ready for it, the name it has selected.
    if ui.memory(|m| m.focused().is_none()) {
        out.response.request_focus();
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(name.chars().count()));
        out.state.cursor.set_char_range(Some(all));
        out.state.store(ui.ctx(), out.response.id);
    }
    if let Some(e) = error {
        ui.label(RichText::new(crate::i18n::error(e)).color(t.danger).small());
    }
    let (ok, cancel) = buttons(ui, t, "Rename", true);
    if ok {
        *error = None;
        acts.push(Action::Submit("account.rename", json!({"account": account, "name": name.trim()})));
    }
    !cancel
}

impl Dialog {
    pub fn rename_account(config: &AccountConfig) -> Dialog {
        Dialog::RenameAccount { account: config.id.clone(), name: config.account_name.clone(), error: None }
    }
}
