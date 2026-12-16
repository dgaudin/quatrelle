// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The File page: Info › Nextcloud, the account's Nextcloud server and its sign-in, for the Talk
//! meetings made from an appointment's window.
//!
//! What is hostile here: the address typed, which the engine keeps only as a Nextcloud server's
//! over https (and never says back: a password pasted into it would go wherever its error goes),
//! and what the server says of itself and of who signed in, shown as plain text. The password of
//! the other way of signing in is typed in a window of its own, never here.

use super::*;

/// What is typed in account `account`'s address box until it's saved.
fn typed_id(account: &str) -> egui::Id {
    egui::Id::unique(("info-nextcloud", account))
}

/// The address box and its Save, against the right edge (Save first); Enter saves too. What is
/// typed stays in the box when the engine refuses it (a notice says why).
fn address(ui: &mut Ui, id: &str, server: &str, acts: &mut Vec<Action>) {
    let key = typed_id(id);
    let mut text: String = ui.data_mut(|d| d.get_temp::<String>(key)).unwrap_or_else(|| server.to_string());
    let changed = text.trim() != server;
    let saved = ui.add_enabled(changed, egui::Button::new(tl!("Save"))).clicked();
    let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text("https://cloud.example.org").desired_width(300.0));
    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if changed && (saved || entered) {
        acts.push(Action::Run("nextcloud.settings", json!({"account": id, "server": text.trim()})));
    }
    ui.data_mut(|d| d.insert_temp(key, text));
}

/// The account's Nextcloud: its server's address, then, once there's one, who is signed in (Sign
/// out, and Sign in again when the server no longer takes it), the browser being waited for
/// (Cancel), or Sign in and the other way, with a user name and a password; what the server
/// lacks, or what went wrong. Not drawn where there's no browser to
/// sign in with (the web app).
pub(super) fn nextcloud(s: &Session, t: &Tokens, ui: &mut Ui, a: &AccountState, acts: &mut Vec<Action>) {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let id = a.config.id.as_str();
    let server = a.config.nextcloud.as_deref();
    let known = s.nextcloud_of(id);
    let about = tl!("Make Talk meetings from an appointment's window, on your organization's Nextcloud server.");
    card(ui, t, tl!("Nextcloud"), Some(about), |ui| {
        setting_row(ui, t, true, name(t, tl!("Server address")), None, |ui| address(ui, id, server.unwrap_or_default(), acts));
        if server.is_none() {
            return;
        }
        // Who the organization's own sign-in (the account's token) was accepted for, if it was.
        let token = known.and_then(|n| n.token_user.as_deref());
        match a.config.nextcloud_user.as_deref() {
            Some(user) => {
                // The server no longer takes the sign-in (revoked there): signing in again replaces it.
                let lapsed = known.is_some_and(|n| matches!(n.error, Some(quatrelle_engine::model::NextcloudError::SignIn)));
                let waiting = known.is_some_and(|n| n.signing_in);
                setting_row(ui, t, false, name(t, &tf!("Signed in as {user}", user = user)), None, |ui| {
                    if ui.button(tl!("Sign out")).clicked() {
                        acts.push(Action::Run("nextcloud.signOut", json!({"account": id})));
                    }
                    if waiting {
                        if ui.button(tl!("Cancel")).clicked() {
                            acts.push(Action::Run("nextcloud.cancelSignIn", json!({"account": id})));
                        }
                        ui.spinner();
                    } else if lapsed && ui.button(tl!("Sign in")).clicked() {
                        acts.push(Action::Run("nextcloud.signIn", json!({"account": id})));
                    }
                });
            }
            None if token.is_some() => {}
            None if known.is_some_and(|n| n.signing_in) => {
                setting_row(ui, t, false, name(t, tl!("Waiting for the browser…")), None, |ui| {
                    if ui.button(tl!("Cancel")).clicked() {
                        acts.push(Action::Run("nextcloud.cancelSignIn", json!({"account": id})));
                    }
                    ui.spinner();
                });
            }
            None => {
                setting_row(ui, t, false, name(t, tl!("Not signed in")), None, |ui| {
                    if ui.button(tl!("Another way: user name and password…")).clicked() {
                        acts.push(Action::Dialog(Dialog::nextcloud_password(&a.config)));
                    }
                    if ui.button(tl!("Sign in")).clicked() {
                        acts.push(Action::Run("nextcloud.signIn", json!({"account": id})));
                    }
                });
            }
        }
        if let Some(user) = token {
            setting_row(ui, t, false, name(t, &tf!("Signed in with your organization's sign-in as {user}", user = user)), None, |_| {});
        }
        if let Some(state) = s.talk_push(id) {
            use quatrelle_engine::model::pim::talk::PushState;
            let said = match state {
                PushState::Connected => tl!("Instant notifications: connected"),
                PushState::NotOffered => tl!("Instant notifications: not offered by the server"),
                PushState::Reconnecting => tl!("Instant notifications: reconnecting"),
                PushState::Refused => tl!("Instant notifications: refused by the server"),
            };
            ui.label(RichText::new(said).color(t.dim).size(12.5));
            ui.add_space(4.0);
        }
        let error = known.and_then(|n| n.error.as_ref());
        let no_talk = known.and_then(|n| n.caps.as_ref()).is_some_and(|c| !c.talk);
        if no_talk && !matches!(error, Some(quatrelle_engine::model::NextcloudError::NoTalk)) {
            ui.label(RichText::new(tl!("Talk isn't installed on this Nextcloud server")).color(t.dim).size(12.5));
            ui.add_space(4.0);
        }
        if let Some(e) = error {
            ui.label(RichText::new(crate::pim_dialogs::talk::error_text(e)).color(t.danger).size(12.5));
            ui.add_space(4.0);
        }
    });
}
