// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Nextcloud's other way of signing in, for when the browser's can't be used: a user name and a
//! password typed in a window of their own, sent once to the engine, then forgotten.
//!
//! What is protected here: the password. It is typed in a masked box, its `Debug` says nothing of
//! it, and it is kept nowhere once it's sent or the window is put away: not in the form, not in the
//! box's undo history (cleared each frame), only in `nextcloud.signInPassword`'s params, which take
//! it to the account's own server.

use quatrelle_engine::model::Secret;

use super::*;

/// What the window holds: the account and its address (whose server it is), and what's typed.
#[derive(Clone, Debug)]
pub struct NextcloudSignIn {
    pub account: String,
    pub email: String,
    pub login: String,
    /// Shown as dots; `Debug` says nothing of it.
    pub password: Secret,
}

impl Dialog {
    /// Nextcloud's sign-in by user name and password, for account `a`.
    pub fn nextcloud_password(a: &AccountConfig) -> Dialog {
        Dialog::NextcloudPassword(Box::new(NextcloudSignIn {
            account: a.id.clone(),
            email: a.email.clone(),
            login: String::new(),
            password: Secret::default(),
        }))
    }
}

/// The password box's id, for its state to be cleared.
fn password_id() -> egui::Id {
    egui::Id::unique("nextcloud-password")
}

/// Its undo history holds what was typed: emptied after each frame, and the whole state dropped
/// once the window goes.
fn forget_typing(ui: &Ui, all: bool) {
    let id = password_id();
    if all {
        ui.data_mut(|d| d.remove::<egui::text_edit::TextEditState>(id));
    } else if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
        st.clear_undoer();
        egui::TextEdit::store_state(ui.ctx(), id, st);
    }
}

/// The window: its user name and password, Sign in once both are typed. `false` once it's done
/// with, its fields emptied.
pub(super) fn draw(ui: &mut Ui, f: &mut NextcloudSignIn, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(420.0);
    title(ui, t, "Sign in to Nextcloud");
    let whose = tf!("The Nextcloud server of {email}, with your user name and a password.", email = f.email);
    ui.add(egui::Label::new(RichText::new(whose).color(t.dim)).wrap());
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("User name")).color(t.text));
    let r = ui.add(egui::TextEdit::singleline(&mut f.login).desired_width(f32::INFINITY));
    // The first thing to type: ready for it.
    if ui.memory(|m| m.focused().is_none()) {
        r.request_focus();
    }
    ui.add_space(4.0);
    ui.label(RichText::new(tl!("Password")).color(t.text));
    ui.add(egui::TextEdit::singleline(&mut *f.password.0).id(password_id()).password(true).desired_width(f32::INFINITY));
    forget_typing(ui, false);
    ui.add_space(6.0);
    let warning = tl!(
        "This skips your organization's sign-in page and its second step: use Sign in when you can, and an app password from Nextcloud's security settings rather than your own."
    );
    ui.add(egui::Label::new(RichText::new(warning).color(t.faint).size(12.0)).wrap());
    let ready = !f.login.trim().is_empty() && !f.password.0.is_empty();
    let (ok, cancel) = buttons(ui, t, "Sign in", ready);
    if ok {
        acts.push(Action::Run("nextcloud.signInPassword", json!({"account": f.account, "login": f.login.trim(), "password": f.password.0.as_str()})));
    }
    if ok || cancel {
        f.password.0.clear();
        f.login.clear();
        forget_typing(ui, true);
        return false;
    }
    true
}
