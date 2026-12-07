// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! An account's server settings, changed: its name and user name, its kind's own rows, and the
//! other servers it may send its password to.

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
    ui.add_space(6.0);
    if let Some(url) = f.ews.as_mut() {
        label(ui, "Exchange server");
        ui.add_sized([w, 26.0], egui::TextEdit::singleline(url).hint_text("mail.example.com"));
        user_agent_field(ui, t, w, &mut f.user_agent);
    } else if let Some((host, port, security)) = f.pop.as_mut() {
        label(ui, "Incoming mail (POP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(host).hint_text("pop.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(port).hint_text("995").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-popsec", security);
        });
        f.pop_keep.ui(ui);
        ui.add_space(4.0);
        label(ui, "Outgoing mail (SMTP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-smtpsec", &mut f.smtp_security);
        });
        f.smtp_sign_in.ui(ui, w);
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
    } else if f.ews.is_none() && f.pop.is_none() {
        label(ui, "Incoming mail (IMAP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.imap_host).hint_text("imap.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.imap_port).hint_text("993").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-imapsec", &mut f.imap_security);
        });
        ui.add_space(4.0);
        label(ui, "Outgoing mail (SMTP)");
        ui.horizontal(|ui| {
            ui.add_sized([host_w, 26.0], egui::TextEdit::singleline(&mut f.smtp_host).hint_text("smtp.example.com"));
            ui.add_sized([56.0, 26.0], egui::TextEdit::singleline(&mut f.smtp_port).hint_text("465").align(egui::Align2::CENTER_TOP));
            security_combo(ui, "edit-smtpsec", &mut f.smtp_security);
        });
        f.smtp_sign_in.ui(ui, w);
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
    let (ok, cancel) = buttons(ui, t, "Save", true);
    if ok {
        f.error = None;
        let typed = f.trust_add.trim();
        acts.push(if typed.is_empty() {
            Action::Submit("account.update", f.params())
        } else {
            Action::SaveWithDomain(json!({"account": f.account, "domain": typed}), f.params())
        });
    }
    !cancel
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
