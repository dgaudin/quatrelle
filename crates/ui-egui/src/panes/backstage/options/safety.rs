// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Security and privacy: what is sent, checked and loaded.

use super::*;

pub(super) fn safety(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    o.group(ui, tl!("Safety"), None, &mut |ui| {
        o.setting(
            ui,
            true,
            tl!("Send where photos were taken"),
            Some(tl!("Off, the place a phone writes into a photo is taken out of JPEG and PNG files as they're sent")),
            &mut |ui| {
                o.switch(ui, s.prefs.keep_photo_location, tl!("Send where photos were taken"), "view.photoLocation", acts);
            },
        );
        o.setting(
            ui,
            false,
            tl!("Encrypt by itself when everyone can receive it"),
            Some(tl!(
                "A new message is encrypted while every recipient has a certificate or an OpenPGP key Quatrelle can encrypt to, until you choose Encrypt yourself"
            )),
            &mut |ui| {
                o.switch(ui, s.prefs.encrypt_when_possible, tl!("Encrypt by itself when everyone can receive it"), "view.encryptWhenPossible", acts);
            },
        );
        o.setting(
            ui,
            false,
            tl!("Open links without their tracking"),
            Some(tl!("A link opens where it really goes: out of redirects that carry the real address, without the tags that say who clicked")),
            &mut |ui| {
                o.switch(ui, s.prefs.clean_links, tl!("Open links without their tracking"), "view.cleanLinks", acts);
            },
        );
        o.setting(
            ui,
            false,
            tl!("Check whether certificates were withdrawn"),
            Some(tl!(
                "As signed mail is shown, its certificate's authority is asked whether it withdrew it. Its authority then learns whose mail you're reading"
            )),
            &mut |ui| {
                o.switch(ui, s.prefs.check_revocation, tl!("Check whether certificates were withdrawn"), "view.checkRevocation", acts);
            },
        );
        // Who mail is really from: both off at first, so the list keeps its usual look.
        o.setting(
            ui,
            false,
            tl!("Sender addresses in the message list"),
            Some(tl!("The address a message comes from, after the sender's name: a familiar name can come from anyone's address")),
            &mut |ui| {
                use quatrelle_engine::SenderAddresses as A;
                let options = [tl!("Never"), tl!("People you don't know"), tl!("Always")];
                let values = [A::Never, A::Strangers, A::Always];
                let now = values.iter().position(|v| *v == s.prefs.sender_addresses).unwrap_or(0);
                if let Some(i) = widgets::segmented(ui, &t, "sender-addresses", &options, now)
                    && let Some(v) = values.get(i)
                {
                    acts.push(Action::Run("view.senderAddresses", json!({"show": v.code()})));
                }
            },
        );
        o.setting(
            ui,
            false,
            tl!("Tag mail from outside your organisation"),
            Some(tl!("Messages from other domains are tagged External, in the list and above the message")),
            &mut |ui| {
                o.switch(ui, s.prefs.external_tag, tl!("Tag mail from outside your organisation"), "view.externalTag", acts);
            },
        );
        // Always shown: the signature check reads them too, with the tag off.
        let about = format!(
            "{} {}",
            tl!("Used for the External tag and the signature check."),
            tl!("Separated by commas. Left empty, the domains of your accounts, mail services such as Gmail left out")
        );
        o.setting(ui, false, tl!("Your organisation's domains"), Some(&about), &mut |ui| {
            let id = egui::Id::unique("org-domains");
            let saved = s.prefs.org_domains.join(", ");
            let mut text: String = ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or_else(|| saved.clone());
            // Left empty, the field says which domains count (none before the check is
            // first gathered: it can't tell yet).
            let hint = match s.organisation() {
                Some(own) if own.is_empty() => tl!("None: nothing is tagged").to_string(),
                Some(own) => own.iter().map(String::as_str).collect::<Vec<_>>().join(", "),
                None => String::new(),
            };
            let r = ui.add(egui::TextEdit::singleline(&mut text).hint_text(hint).desired_width(260.0));
            if r.lost_focus() && text.trim() != saved {
                acts.push(Action::Run("view.externalTag", json!({"domains": text.trim()})));
            }
            // Kept while it's typed in; the saved list shows again after.
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(id, text));
            } else {
                ui.data_mut(|d| d.remove::<String>(id));
            }
        });
    });

    o.group(
        ui,
        tl!("Privacy"),
        Some(tl!(
            "A picture from the web can tell its sender that you read the message, and when. Mail in Junk Email waits to be asked, and tracking pictures never load."
        )),
        &mut |ui| {
            use quatrelle_engine::PictureLoading;
            let named = |p: PictureLoading| match p {
                PictureLoading::Ask => tl!("Only when I ask"),
                PictureLoading::Known => tl!("From my contacts and the senders I trust"),
                PictureLoading::Always => tl!("Always"),
            };
            o.setting(ui, true, tl!("Load pictures from the web"), None, &mut |ui| {
                let now = s.prefs.pictures;
                egui::ComboBox::from_id_salt("pictures").width(280.0).selected_text(named(now)).show_ui(ui, |ui| {
                    for p in PictureLoading::ALL {
                        if ui.selectable_label(p == now, named(p)).clicked() && p != now {
                            acts.push(Action::Run("view.pictures", json!({"value": p.code()})));
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(RichText::new(tl!("These senders' pictures always load:")).color(t.dim).small());
            if s.prefs.trusted_senders.is_empty() {
                ui.add_space(4.0);
                ui.label(RichText::new(tl!("No senders yet.")).color(t.faint).small());
                ui.add_space(8.0);
            }
            for who in &s.prefs.trusted_senders {
                o.setting(ui, false, who, None, &mut |ui| {
                    if ui.button(tl!("Remove")).clicked() {
                        acts.push(Action::Run("view.trustSender", json!({"address": who, "on": false})));
                    }
                });
            }
        },
    );
}
