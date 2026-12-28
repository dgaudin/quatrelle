// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's server settings, changed: its name and user name, its kind's own rows, and the
//! other servers it may send its password to. Changed servers or sign-in are checked before
//! they're saved (`checking`), each failure said under its field.

use super::page::{self, PageFields};
use super::*;

/// A server setting that leaves the password in the clear is said where it's chosen.
fn clear_text_warning(ui: &mut Ui, t: &Tokens, on: bool) {
    if on {
        ui.label(RichText::new(tl!("Without encryption your password travels in the clear. Use only for local test servers.")).color(t.warn).small());
    }
}

pub(super) fn edit_account(ui: &mut Ui, f: &mut EditForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(480.0);
    title(ui, t, "Server settings");
    ui.label(RichText::new(&f.email).color(t.dim));
    ui.add_space(8.0);
    // Save's check answered: saved as it was checked, once it passed; else scrolled to what it
    // said.
    if let Some((c, mut checked)) = f.check.fresh(s) {
        if c.passed() {
            acts.push(save(f, checked));
        } else {
            crate::wipe_strings(&mut checked);
            checking::scroll_to_said(ui);
        }
    }
    let said = f.check.said(s, f.smtp_sign_in.own);
    let w = ui.available_width();
    let host_w = (w - 196.0).max(140.0);
    let label = |ui: &mut Ui, s: &str| {
        ui.label(RichText::new(tl!(s)).strong().small());
    };
    label(ui, "Your name");
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.name).hint_text(tl!("Shown on mail you send")));
    ui.add_space(4.0);
    label(ui, "User name");
    ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.username).hint_text(tl!("Usually the email address")));
    // The password kept for it refused: with the user name, all there is here to change.
    checking::under(ui, t, &said, Field::Password);
    ui.add_space(6.0);
    if let Some(url) = f.ews.as_mut() {
        label(ui, "Exchange server");
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(url).hint_text("mail.example.com"));
        user_agent_field(ui, t, w, &mut f.user_agent);
        // The « logon security », hidden while signing in on the organisation's page.
        if !f.oidc {
            let email = f.email.trim().to_ascii_lowercase();
            let username = f.username.trim().to_string();
            f.kerberos.ui(ui, t, w, s, acts, &email, &username);
        }
        let fields = PageFields {
            on: &mut f.oidc,
            issuer: &mut f.oidc_issuer,
            client_id: &mut f.oidc_client_id,
            search: &mut f.page,
            email: &f.email,
            shown_above: false,
        };
        page::fields(ui, t, w, s, fields, acts);
        page::wait_in_settings(ui, t, f, s);
        checking::under(ui, t, &said, Field::Incoming);
        // What a Kerberos problem said, in words.
        if let Some(note) = said.incoming.as_ref().and_then(|n| note_for_error(&n.error)) {
            ui.label(RichText::new(note).color(t.warn).small());
        }
    } else if let Some((host, port, security)) = f.pop.as_mut() {
        label(ui, "Incoming mail (POP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(host).hint_text("pop.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(port).hint_text("995").align(egui::Align2::CENTER_TOP))
                .accessible_name(tl!("Port"));
            security_combo(ui, "edit-popsec", security);
        });
        checking::under(ui, t, &said, Field::Incoming);
        f.pop_keep.ui(ui);
        ui.add_space(4.0);
        label(ui, "Outgoing mail (SMTP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP))
                .accessible_name(tl!("Port"));
            security_combo(ui, "edit-smtpsec", &mut f.smtp_security);
        });
        checking::under(ui, t, &said, Field::Outgoing);
        f.smtp_sign_in.ui(ui, w);
        checking::under(ui, t, &said, Field::SmtpPassword);
        clear_text_warning(ui, t, *security == Security::None || f.smtp_security == Security::None);
    } else {
        ui.horizontal(|ui| {
            label(ui, "Mail server");
            ui.radio_value(&mut f.jmap, false, tl!("IMAP and SMTP"));
            ui.radio_value(&mut f.jmap, true, tl!("JMAP"));
        });
    }
    // (An Exchange server's address is all EWS needs.)
    if f.jmap && f.ews.is_none() {
        label(ui, "JMAP session address");
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(&mut f.jmap_url).hint_text("https://api.example.com/jmap/session"));
        checking::under(ui, t, &said, Field::Incoming);
    } else if f.ews.is_none() && f.pop.is_none() {
        label(ui, "Incoming mail (IMAP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.imap_host).hint_text("imap.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.imap_port).hint_text("993").align(egui::Align2::CENTER_TOP))
                .accessible_name(tl!("Port"));
            security_combo(ui, "edit-imapsec", &mut f.imap_security);
        });
        checking::under(ui, t, &said, Field::Incoming);
        ui.add_space(4.0);
        label(ui, "Outgoing mail (SMTP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP))
                .accessible_name(tl!("Port"));
            security_combo(ui, "edit-smtpsec", &mut f.smtp_security);
        });
        checking::under(ui, t, &said, Field::Outgoing);
        f.smtp_sign_in.ui(ui, w);
        checking::under(ui, t, &said, Field::SmtpPassword);
        clear_text_warning(ui, t, f.imap_security == Security::None || f.smtp_security == Security::None);
        root_folder_field(ui, t, w, &mut f.root_folder);
    }
    // Signed in with Microsoft: the organisation's own registration, or the built-in one.
    if f.oauth.as_deref() == Some("microsoft") {
        microsoft_app(ui, t, w, &mut f.client_id, &mut f.tenant, s.oauth_available.iter().any(|p| p == "microsoft"));
    }
    if f.pop.is_none() {
        online_only(ui, t, &mut f.online_only);
    }
    // Exchange: what of other mailboxes is kept here, as Outlook's Cached Exchange Mode.
    if f.ews.is_some() && !f.online_only {
        ui.add_space(6.0);
        ui.checkbox(&mut f.shared_kept, tl!("Keep shared mailboxes on this computer"));
        ui.checkbox(&mut f.public_favorites_kept, tl!("Keep the public folders in Favorites on this computer"));
        ui.add(egui::Label::new(RichText::new(tl!("Those not kept are read on the server when you open them.")).color(t.faint).small()).wrap());
    }
    other_servers(ui, t, f, s, acts);
    if let Some(e) = &f.error {
        ui.add_space(6.0);
        ui.label(RichText::new(e).color(t.danger));
    }
    let running = f.check.running(s);
    // Only while the form says what was checked: a field changed, Save checks again.
    let anyway = (said.anyway && !running && f.check.still(f.params())).then_some(tl!("Save anyway"));
    let in_browser = page::waiting(f.oidc, &f.check, s);
    let (ok, save_anyway, cancel) =
        checking::buttons(ui, t, "Save", !running, anyway, running && !in_browser, f.oidc && f.page.filled_in(&f.oidc_issuer));
    if ok {
        f.error = None;
        // What signs in unchanged (its name, a folder, how long POP keeps mail), or signing in
        // through the browser: saved as it is. Otherwise checked first, and saved once it passes.
        if f.sign_in_changed() {
            f.check.ask(s, f.params(), acts);
        } else {
            acts.push(save(f, f.params()));
        }
    }
    if save_anyway && let Some(p) = f.check.checked_params() {
        f.error = None;
        acts.push(save(f, p));
    }
    !cancel
}

/// Saving `params`, with the domain typed under Other servers allowed when there's one.
fn save(f: &EditForm, params: serde_json::Value) -> Action {
    let typed = f.trust_add.trim();
    if typed.is_empty() {
        Action::Submit("account.update", params)
    } else {
        Action::SaveWithDomain(json!({"account": f.account, "domain": typed}), params)
    }
}

/// The other domains the account may send its password or sign-in to (`trusted_domains`): each
/// with Remove, and a field with Add. They go through the account's trust commands, which
/// normalise, cap and save them and start the account again at once (not on Save, which only
/// adds what is still typed): the form never edits the field itself. The list is the account's,
/// read each frame.
fn other_servers(ui: &mut Ui, t: &Tokens, f: &mut EditForm, s: &Session, acts: &mut Vec<Action>) {
    ui.add_space(8.0);
    ui.label(RichText::new(tl!("Other servers allowed")).strong().small());
    let allowed: Vec<String> = s.account(&f.account).map(|a| a.config.trusted_domains.clone()).unwrap_or_default();
    for domain in &allowed {
        ui.horizontal(|ui| {
            ui.label(RichText::new(domain).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(tl!("Remove")).clicked() {
                    acts.push(Action::Run("account.distrustDomain", json!({"account": f.account, "domain": domain})));
                }
            });
        });
    }
    let typed = !f.trust_add.trim().is_empty();
    let mut add = false;
    ui.horizontal(|ui| {
        // Add at the right edge, as each Remove is; the field takes the rest.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            add = ui.add_enabled(typed, egui::Button::new(tl!("Add"))).clicked();
            let width = ui.available_width().max(140.0);
            let r = ui.add_sized([width, 26.0], egui::TextEdit::singleline(&mut f.trust_add).hint_text("example.com").char_limit(300));
            // Enter there adds it, and is taken: it doesn't press Save too.
            add |= r.lost_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        });
    });
    if add && typed {
        acts.push(Action::Run("account.trustDomain", json!({"account": f.account, "domain": f.trust_add.trim()})));
        f.trust_add.clear();
    }
}
