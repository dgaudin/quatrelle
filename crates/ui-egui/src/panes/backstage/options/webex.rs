// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Webex: the site and integration meetings are scheduled with, one sign-in for
//! them and for the messaging, and the messaging: its switch, what is kept of it on this computer, and
//! where it stands; then the rooms an appointment's window offers (`webex_rooms.rs`). Switched off, its copy is kept or deleted, as answered; signed out, it goes, and the
//! question says how many messages never went.
//!
//! What is hostile here: why a sign-in was refused is Webex's to say: of a refusal by the organisation, its
//! code alone is drawn, in Quatrelle's words.

use quatrelle_engine::model::WEBEX_REDIRECT_URI;
use quatrelle_engine::model::pim::webex as chat;

use super::*;
use crate::panes::webex::{lost_anyway, sign_in_word, standing};

/// A text box saved once it's left: `field` is the `webex.settings` param it sets, `current` what
/// is kept now. What is typed stays in the box when the setting is refused (a notice says why).
/// A secret is cleared once it's sent, and an empty one is left alone rather than forgotten.
fn field(ui: &mut Ui, acts: &mut Vec<Action>, field: &'static str, current: &str, hint: &str, secret: bool) {
    let id = egui::Id::unique(("options-webex", field));
    let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.to_string());
    let edit = egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(320.0);
    let r = if secret { crate::look::secret_box::add(ui, edit, None) } else { ui.add(edit) };
    if r.lost_focus() && text.trim() != current && !(secret && text.trim().is_empty()) {
        acts.push(Action::Run("webex.settings", json!({ field: text.trim() })));
        if secret {
            text.clear();
        }
    }
    ui.data_mut(|d| d.insert_temp(id, text));
}

/// A question asked over the page before the copy of the messages goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// The messaging switched off: the copy too?
    Off,
    /// Signed out: the copy goes.
    SignOut,
}

fn asking() -> egui::Id {
    egui::Id::unique("options-webex-asked")
}

fn asked_now(ctx: &egui::Context) -> Option<Asked> {
    ctx.data(|d| d.get_temp::<Asked>(asking()))
}

/// Whether one of the questions is asked (Escape answers it, not the File page).
pub(crate) fn asked(ctx: &egui::Context) -> bool {
    asked_now(ctx).is_some()
}

/// The File page closed: its question isn't asked any more (it would come back with the page).
pub(crate) fn forget(ctx: &egui::Context) {
    if asked(ctx) {
        ctx.data_mut(|d| d.remove::<Asked>(asking()));
    }
}

/// The switch of the messaging, and what is kept of it here; `first`: at the top of its card. Shown once it
/// is all written.
fn messaging(s: &Session, t: &Tokens, first: bool, ui: &mut Ui, acts: &mut Vec<Action>) {
    let settings = &s.prefs.webex_chat;
    if !(chat::WRITTEN || settings.on) {
        return;
    }
    let label = tl!("Use Webex messaging");
    let about = tl!(
        "Quatrelle keeps a copy of your recent messages on this computer. Webex tells it neither what you have already read nor the reactions: what is read is this computer's own."
    );
    setting_row(ui, t, first, name(t, label), Some(note(t, about)), |ui| {
        let mut on = settings.on;
        if !widgets::switch(ui, t, &mut on, label).changed() {
            return;
        }
        // With a copy that may be kept, which it is to be is asked first.
        if !on && settings.me.usable() {
            ui.ctx().data_mut(|d| d.insert_temp(asking(), Asked::Off));
        } else {
            acts.push(Action::Run("webex.chat", json!({"on": on})));
        }
    });
}

/// Who is signed in and Sign out; or the sign-in, which asks for the messaging's permissions once it is
/// switched on: one for it and the meetings, theirs staying until it is done.
fn account(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    let user = s.prefs.webex_user.trim();
    let who = match (s.prefs.webex_signed_in, user.is_empty()) {
        (true, true) => tl!("Signed in").to_string(),
        (true, false) => tf!("Signed in as {user}", user = user),
        (false, _) => tl!("Not signed in").to_string(),
    };
    let sign_in = sign_in_word(s).or_else(|| (!s.prefs.webex_signed_in).then(|| tl!("Sign in to Webex")));
    setting_row(ui, t, false, name(t, &who), None, |ui| {
        // Against the right edge, Sign out first.
        if s.prefs.webex_signed_in && ui.button(tl!("Sign out")).clicked() {
            if s.prefs.webex_chat.me.usable() {
                ui.ctx().data_mut(|d| d.insert_temp(asking(), Asked::SignOut));
            } else {
                acts.push(Action::Run("webex.signOut", json!({})));
            }
        }
        if s.webex.signing_in {
            ui.label(RichText::new(tl!("Waiting for the browser…")).color(t.dim));
            ui.spinner();
        } else if let Some(word) = sign_in
            && ui.add_enabled(!s.prefs.webex_client_id.is_empty(), egui::Button::new(word)).clicked()
        {
            acts.push(Action::Run("webex.signIn", json!({})));
        }
    });
    let line = |ui: &mut Ui, text: String, color: egui::Color32| {
        ui.label(RichText::new(text).color(color).size(12.5));
        ui.add_space(4.0);
    };
    // Webex's button at the window's edge leads here until someone is signed in: why is said.
    if s.prefs.webex_chat.on && !s.prefs.webex_signed_in && !s.webex.signing_in && !s.prefs.webex_client_id.is_empty() {
        line(ui, tl!("Sign in to see your Webex conversations: until then, the Webex button opens this page.").to_string(), t.danger);
    }
    if s.webex_unavailable().is_none()
        && let Some((text, wrong)) = standing(s)
    {
        line(ui, text, if wrong { t.danger } else { t.dim });
    }
    if let Some(e) = &s.webex.sign_in_error {
        line(ui, crate::pim_dialogs::webex::error_text(e), t.danger);
    }
}

/// The question asked, if one is: the copy of the messages kept or deleted as the messaging is switched
/// off; or signed out, with what goes then. Both say how many messages wait to be sent; the first, apart,
/// those that aren't in the copy, which are lost even when it is kept.
fn question(s: &Session, t: &Tokens, ctx: &egui::Context, acts: &mut Vec<Action>) {
    let Some(asked) = asked_now(ctx) else { return };
    // Answered some other way since.
    let holds = match asked {
        Asked::Off => s.prefs.webex_chat.on,
        Asked::SignOut => s.prefs.webex_signed_in,
    };
    if !holds {
        return forget(ctx);
    }
    let (unsent, kept) = (s.webex_unsent(), s.webex_in_copy());
    let not_kept = unsent.saturating_sub(kept);
    // The command to run, or none for Cancel.
    let mut answer: Option<Option<Action>> = None;
    egui::Modal::new(asking().with("modal")).frame(crate::dialogs::dialog_frame(t)).show(ctx, |ui| {
        ui.set_width(420.0);
        let (title, about, waiting, buttons) = match asked {
            Asked::Off => (
                tl!("Stop using Webex messaging"),
                tl!("Delete the copy of the messages too?"),
                [
                    (kept == 1).then(|| tl!("1 message not sent yet is in that copy").to_string()),
                    (kept > 1).then(|| tf!("{n} messages not sent yet are in that copy", n = kept)),
                    (not_kept > 0).then(|| lost_anyway(not_kept)),
                ],
                vec![
                    (tl!("Keep"), Action::Run("webex.chat", json!({"on": false, "deleteCopy": false}))),
                    (tl!("Delete"), Action::Run("webex.chat", json!({"on": false, "deleteCopy": true}))),
                ],
            ),
            Asked::SignOut => (
                tl!("Sign out of Webex"),
                tl!("The copy of your messages kept on this computer is deleted too, with your favorites and what you have read."),
                [
                    (unsent == 1).then(|| tl!("1 message not sent yet will be lost").to_string()),
                    (unsent > 1).then(|| tf!("{n} messages not sent yet will be lost", n = unsent)),
                    None,
                ],
                vec![(tl!("Sign out"), Action::Run("webex.signOut", json!({})))],
            ),
        };
        ui.label(RichText::new(title).font(theme::bold(18.0)).color(t.text));
        ui.add_space(4.0);
        ui.label(RichText::new(about).color(t.text));
        for said in waiting.into_iter().flatten() {
            ui.add_space(4.0);
            ui.label(RichText::new(said).color(t.danger));
        }
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            for (word, act) in buttons {
                if ui.button(word).clicked() {
                    answer = Some(Some(act));
                }
            }
            if ui.button(tl!("Cancel")).clicked() {
                answer = Some(None);
            }
        });
    });
    if answer.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        answer = Some(None);
    }
    let Some(answer) = answer else { return };
    forget(ctx);
    acts.extend(answer);
}

/// The section: the integration and the sign-in, but where there is no browser to sign in with (the web
/// app); then the rooms, whose links need neither.
pub(super) fn webex(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    if !cfg!(target_arch = "wasm32") {
        integration(s, st, ui, acts);
    }
    super::webex_rooms::webex_rooms(ui, s, &st.tokens, acts);
}

/// The site, and the integration as it is registered.
fn registered(s: &Session, t: &Tokens, ui: &mut Ui, acts: &mut Vec<Action>) {
    setting_row(ui, t, true, name(t, tl!("Site")), None, |ui| field(ui, acts, "site", &s.prefs.webex_site, "acme.webex.com", false));
    setting_row(ui, t, false, name(t, tl!("Client ID")), None, |ui| field(ui, acts, "clientId", &s.prefs.webex_client_id, "", false));
    setting_row(ui, t, false, name(t, tl!("Client secret")), Some(note(t, tl!("Kept in the system keychain, and never shown again"))), |ui| {
        field(ui, acts, "secret", "", "", true)
    });
    setting_row(ui, t, false, name(t, tl!("Redirect URI")), Some(note(t, tl!("Paste it where the integration asks for its redirect URI"))), |ui| {
        // Against the right edge, the button first.
        if ui.button(tl!("Copy")).clicked() {
            ui.ctx().copy_text(WEBEX_REDIRECT_URI.to_string());
        }
        ui.label(RichText::new(WEBEX_REDIRECT_URI).monospace().color(t.text));
    });
}

/// Webex's site, the integration's client id and secret, the address to register, the messaging's switch,
/// then the sign-in. The sample's made-up Webex has no integration: the first four aren't shown until it is
/// signed out of.
fn integration(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = &st.tokens;
    card(
        ui,
        t,
        tl!("Webex"),
        Some(tl!(
            "Read and write your Webex messages, and schedule Webex meetings from an appointment's window. Register an integration at developer.webex.com, then sign in with it here."
        )),
        |ui| {
            if !s.sample_webex() {
                registered(s, t, ui, acts);
            }
            messaging(s, t, s.sample_webex(), ui, acts);
            account(s, t, ui, acts);
            if s.prefs.webex_chat.on {
                super::notifications::link_row(t, ui, false, acts);
            }
        },
    );
    question(s, t, ui.ctx(), acts);
}
