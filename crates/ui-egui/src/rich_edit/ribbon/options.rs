// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The Options tab of the message window's ribbon: Bcc, encrypting and signing, receipts, voting
//! buttons, delay delivery, where replies go, the message's properties and its format.

use super::*;

/// Options: Bcc, encrypting and signing (S/MIME or OpenPGP), receipts, voting buttons, delay
/// delivery, where replies go, the message's properties, the format.
pub(super) fn options(ui: &mut Ui, t: Tokens, c: &mut Compose, input: &RibbonInput<'_>, groups: &mut Groups, acts: &mut Vec<Action>) {
    groups.fold(ui, &t, "Show Fields", Icon::Bcc, |ui| {
        if widgets::big_toggle(ui, Icon::Bcc, "Bcc", &t, c.show_cc).on_hover_text(tl!("Hidden from the other recipients")).clicked() {
            c.show_cc = !c.show_cc;
        }
    });
    groups.end(ui, &t, "Show Fields");
    // Outlook's Encrypt group, for an account with a certificate or an OpenPGP key; with both,
    // which of the two.
    if input.has_cert || input.has_pgp {
        groups.fold(ui, &t, "Encrypt", Icon::Lock, |ui| encrypt(ui, t, c, input, acts));
        groups.end(ui, &t, "Encrypt");
    }
    groups.fold(ui, &t, "Tracking", Icon::Delivered, |ui| tracking(ui, t, c, input));
    groups.end(ui, &t, "Tracking");
    groups.fold(ui, &t, "More Options", Icon::DelayDelivery, |ui| more_options(ui, t, c, input, acts));
    groups.end(ui, &t, "More Options");
    groups.fold_shaped(ui, &t, "Format", Icon::File, None, |ui, _| format_choice(ui, c));
    groups.last(ui, &t, "Format");
}

fn encrypt(ui: &mut Ui, t: Tokens, c: &mut Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    let (encrypt_about, sign_about) = match (input.has_cert, input.has_pgp) {
        (true, false) => (
            tl!("Only the recipients can read it: each needs to have sent you a signed message"),
            tl!("Signed with your certificate: the recipients can tell it's from you and unchanged"),
        ),
        (false, _) => (
            tl!("Only the recipients can read it: each needs an OpenPGP key Quatrelle has (it comes with their mail)"),
            tl!("Signed with your OpenPGP key: the recipients can tell it's from you and unchanged"),
        ),
        (true, true) => (
            tl!("Only the recipients can read it: each needs a certificate or an OpenPGP key Quatrelle has"),
            tl!("Signed with your certificate or your OpenPGP key: the recipients can tell it's from you and unchanged"),
        ),
    };
    if widgets::big_toggle(ui, Icon::Lock, "Encrypt", &t, c.encrypt).on_hover_text(encrypt_about).clicked() {
        c.encrypt = !c.encrypt;
        // Chosen: it no longer follows the recipients.
        c.encrypt_auto = false;
    }
    if widgets::big_toggle(ui, Icon::Seal, "Sign", &t, c.sign).on_hover_text(sign_about).clicked() {
        c.sign = !c.sign;
    }
    if input.has_cert && input.has_pgp {
        scheme_choice(ui, t, c, input.scheme_now);
    }
    if input.has_pgp
        && widgets::big_button(ui, Icon::Attach, "Attach my public key", &t, true)
            .on_hover_text(tl!("Your OpenPGP public key goes with the message as a file, for the recipients to import"))
            .clicked()
    {
        acts.push(Action::Run("compose.attachPublicKey", json!({})));
    }
}

fn tracking(ui: &mut Ui, t: Tokens, c: &mut Compose, input: &RibbonInput<'_>) {
    if widgets::big_toggle(ui, Icon::Read, "Read receipt", &t, c.read_receipt)
        .on_hover_text(tl!("Ask the recipients to confirm they've read it (their mail app may not, or may ask them)"))
        .clicked()
    {
        c.read_receipt = !c.read_receipt;
    }
    if widgets::big_toggle(ui, Icon::Delivered, "Delivery receipt", &t, c.options.send.delivery_receipt)
        .on_hover_text(tl!("Ask the recipients' servers to confirm the message arrived"))
        .clicked()
    {
        c.options.send.delivery_receipt = !c.options.send.delivery_receipt;
    }
    // Outlook's Use Voting Buttons (Exchange carries them).
    if input.can_vote {
        let label = if c.voting.is_empty() { tl!("Voting buttons").to_string() } else { c.voting.replace(';', " · ") };
        let r = widgets::big_toggle(ui, Icon::Vote, &label, &t, !c.voting.is_empty()).on_hover_text(tl!("Let the recipients answer with a button"));
        egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| crate::reading::voting_menu(ui, &t, c));
    }
}

/// A message of their own to each person in To: not a reply's, whose thread is between the people
/// in it, nor in the browser, which keeps no Outbox to send them from.
fn mail_merge(ui: &mut Ui, t: &Tokens, c: &Compose, acts: &mut Vec<Action>) {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let on = c.merge.is_some();
    let can = c.mode.is_none() && c.quote.is_none();
    let r = ui.add_enabled_ui(can || on, |ui| widgets::big_toggle(ui, Icon::People, "Mail merge", t, on)).inner;
    let r = if can {
        r.on_hover_text(tl!("Each person in To gets a message of their own, with their name and what you know of them in it"))
    } else {
        r.on_disabled_hover_text(tl!("A reply or a forward goes to the people in it, not to a list"))
    };
    if r.clicked() {
        acts.push(Action::Run(if on { "compose.mergeOff" } else { "compose.merge" }, json!({})));
    }
}

/// Outlook's Delay Delivery and Direct Replies To, and the message's properties.
fn more_options(ui: &mut Ui, t: Tokens, c: &mut Compose, input: &RibbonInput<'_>, acts: &mut Vec<Action>) {
    if input.can_delay {
        let label = match c.send_after {
            Some(at) => tf!("Sends {when}", when = crate::i18n::date(&quatrelle_engine::model::dates::full_time(at, input.clock))),
            None => tl!("Delay delivery").to_string(),
        };
        let r = widgets::big_toggle(ui, Icon::DelayDelivery, &label, &t, c.send_after.is_some()).on_hover_text(tl!(
            "Keep it in the Outbox and send it later. If the account's server doesn't keep it until then, Quatrelle has to be running at that time."
        ));
        egui::Popup::menu(&r)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| crate::reading::delay_menu(ui, &t, c, input.clock));
    }
    if widgets::big_toggle(ui, Icon::Reply, "Replies to", &t, c.show_reply_to || !c.reply_to.is_empty())
        .on_hover_text(tl!("Have replies sent to another address"))
        .clicked()
    {
        c.show_reply_to = !c.show_reply_to;
    }
    mail_merge(ui, &t, c, acts);
    crate::dialogs::properties_button(ui, &t, c, input.clock, acts);
}

/// HTML or plain text, as Outlook's Format group.
pub(super) fn format_choice(ui: &mut Ui, c: &mut Compose) {
    widgets::stack(ui, |ui| {
        if widgets::ribbon_radio(ui, !c.plain, tl!("HTML")).clicked() {
            c.plain = false;
        }
        if widgets::ribbon_radio(ui, c.plain, tl!("Plain text")).on_hover_text(tl!("Send without formatting")).clicked() {
            c.plain = true;
        }
    });
}

/// A protection's name, as the message window offers it.
pub(crate) fn scheme_name(s: Scheme) -> &'static str {
    match s {
        Scheme::Auto => tl!("Automatic"),
        Scheme::Smime => tl!("S/MIME"),
        Scheme::Pgp => tl!("OpenPGP"),
    }
}

/// With both a certificate and an OpenPGP key: which one signs and encrypts the message
/// (Automatic, as it starts: the one every recipient can receive, or a reply's), and, under
/// Automatic, the one it would take now.
fn scheme_choice(ui: &mut Ui, t: Tokens, c: &mut Compose, now: Option<Scheme>) {
    let r = widgets::big_toggle(ui, Icon::Gear, scheme_name(c.scheme), &t, !c.scheme.is_auto()).on_hover_text(tl!(
        "Sign and encrypt with S/MIME or OpenPGP: Automatic takes the one every recipient can receive, or the one of the message answered"
    ));
    egui::Popup::menu(&r).show(|ui| {
        ui.set_min_width(220.0);
        for s in [Scheme::Auto, Scheme::Smime, Scheme::Pgp] {
            if ui.radio(c.scheme == s, scheme_name(s)).clicked() {
                c.scheme = s;
                ui.close();
            }
        }
        if let Some(now) = now.filter(|_| c.scheme.is_auto()) {
            ui.separator();
            ui.label(RichText::new(tf!("Automatic takes {scheme} for this message", scheme = scheme_name(now))).color(t.dim).small());
        }
    });
}
