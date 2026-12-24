// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! Dialogs: what closing Quatrelle would leave behind (messages being written, what online-only
//! accounts hold in memory, voice messages, an update about to be installed or still downloading),
//! and whether to empty Deleted Items as it quits.

use quatrelle_engine::model::pim::teams::one_line;

use super::*;
use crate::UpdateState;

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::LostOnClose { unsent, changes, sending, voices } => {
            ui.set_width(420.0);
            title(ui, t, "Close Quatrelle?");
            if *sending > 0 {
                ui.add(
                    egui::Label::new(
                        RichText::new(tf!(
                            "Messages still being sent: {n}. They may not go if Quatrelle closes now: wait a moment, or close anyway.",
                            n = sending
                        ))
                        .color(t.dim),
                    )
                    .wrap(),
                );
            }
            let mut said = Vec::new();
            if voices.sending > 0 {
                said.push(tf!(
                    "Voice messages still being sent: {n}. They may not go if Quatrelle closes now: wait a moment, or close anyway.",
                    n = voices.sending
                ));
            }
            if voices.files > 0 {
                said.push(tf!(
                    "Files still being shared: {n}. They may not go if Quatrelle closes now: wait a moment, or close anyway.",
                    n = voices.files
                ));
            }
            if voices.laters > 0 {
                said.push(tf!(
                    "Messages being scheduled: {n}. They may not be if Quatrelle closes now: wait a moment, or close anyway.",
                    n = voices.laters
                ));
            }
            if voices.kept > 0 {
                said.push(tf!(
                    "Voice messages not sent: {n} ({where}). Closing Quatrelle deletes them: cancel and send them from their conversation, or close anyway.",
                    n = voices.kept,
                    where = voices.rooms
                ));
            }
            if voices.not_kept > 0 {
                said.push(tf!(
                    "Webex messages not sent, held in memory only: {n}. Closing Quatrelle loses them: cancel and copy them from their conversation, or close anyway.",
                    n = voices.not_kept
                ));
            }
            for said in said {
                ui.add(egui::Label::new(RichText::new(said).color(t.dim)).wrap());
            }
            let mut lost = Vec::new();
            if *unsent > 0 {
                lost.push(tf!("Messages waiting to be sent: {n}", n = unsent));
            }
            if *changes > 0 {
                lost.push(tf!("Changes not yet on the server: {n}", n = changes));
            }
            if !lost.is_empty() {
                ui.add(
                    egui::Label::new(
                        RichText::new(tf!(
                            "These are held in memory only, as their accounts are online only, and are lost if Quatrelle closes now: {what}. Connect and send them first (Send / Receive), or close anyway.",
                            what = lost.join("; ")
                        ))
                        .color(t.dim),
                    )
                    .wrap(),
                );
            }
            let (ok, cancel) = danger_buttons(ui, t, "Close anyway", true);
            if ok {
                acts.push(Action::CloseAnyway);
                return false;
            }
            !cancel
        }
        Dialog::SaveOnClose(n) => {
            ui.set_width(400.0);
            title(ui, t, if *n == 1 { "Save the message you're writing?" } else { "Save the messages you're writing?" });
            let about = if *n == 1 {
                tl!("It's kept in Drafts if you save it.").to_string()
            } else {
                tf!("{n} messages are being written. They're kept in Drafts if you save them.", n = n)
            };
            ui.add(egui::Label::new(RichText::new(about).color(t.dim)).wrap());
            // To be encrypted with nothing to encrypt their drafts: they can't be saved, and
            // closing would lose them (upstream GHSA-8cfv-w723-3rmf).
            let refused = s.drafts_refused();
            if refused > 0 {
                ui.add_space(6.0);
                let why = tf!(
                    "Messages to be encrypted that can't be saved: {n}. Their account has no certificate or OpenPGP key to encrypt their drafts with. Cancel, then turn their encryption off or set one up in File › Info › Security; Don't save loses them.",
                    n = refused
                );
                ui.add(egui::Label::new(RichText::new(why).color(t.warn)).wrap());
            }
            ui.add_space(10.0);
            let mut keep = true;
            button_row(ui, |ui| {
                if ui.button(tl!("Cancel")).clicked() {
                    keep = false;
                }
                if ui.button(tl!("Don't save")).clicked() {
                    acts.push(Action::CloseAnyway);
                    keep = false;
                }
                let save = widgets::accent_button(ui, crate::icons::Icon::Drafts, "Save", t, refused == 0);
                if (save.clicked() || enter(ui)) && refused == 0 {
                    acts.push(Action::Run("compose.keepAll", json!({})));
                    acts.push(Action::CloseAnyway);
                    keep = false;
                }
            });
            keep
        }
        Dialog::EmptyOnClose(what) => {
            ui.set_width(440.0);
            title(ui, t, "Empty Deleted Items?");
            let say = |ui: &mut Ui, text: &str, color: egui::Color32| {
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            };
            say(ui, tl!("These messages will be deleted for good:"), t.dim);
            ui.add_space(4.0);
            egui::ScrollArea::vertical().id_salt("empty-on-close").max_height(180.0).show(ui, |ui| {
                for d in what.iter() {
                    let line = tf!("{account}: {n}", account = one_line(&d.name), n = d.keys.len());
                    say(ui, &line, t.text);
                }
            });
            if what.iter().any(|d| d.more > 0) {
                ui.add_space(4.0);
                say(ui, tl!("Older messages that are only on the server stay there."), t.dim);
            }
            if what.iter().any(|d| d.later) {
                ui.add_space(4.0);
                say(ui, tl!("An account that isn't connected empties its own the next time it connects."), t.dim);
            }
            ui.add_space(10.0);
            let mut keep = true;
            button_row(ui, |ui| {
                if ui.button(tl!("Cancel")).clicked() {
                    keep = false;
                }
                if ui.button(tl!("Empty and close")).clicked() {
                    acts.push(Action::DeletedOnClose(std::mem::take(what)));
                    keep = false;
                }
                // The safe answer is the default one: Enter deletes nothing.
                if widgets::primary_button(ui, "Close without emptying", t, true).clicked() || (keep && enter(ui)) {
                    acts.push(Action::DeletedOnClose(Vec::new()));
                    keep = false;
                }
            });
            keep
        }
        // Closing never installs an update, or drops a download, without a word.
        Dialog::UpdateOnClose(state) => match state {
            UpdateState::Ready { version, admin } => {
                ui.set_width(440.0);
                title(ui, t, &tf!("Install Quatrelle {version} as it closes?", version = version));
                let mut about = tl!("The update is downloaded and checked. It installs now, as Quatrelle closes, which takes a moment; open Quatrelle again when it's done.").to_string();
                if *admin {
                    about.push(' ');
                    about.push_str(tl!("Windows asks for an administrator's permission."));
                }
                ui.add(egui::Label::new(RichText::new(about).color(t.dim)).wrap());
                ui.add_space(10.0);
                let mut keep = true;
                button_row(ui, |ui| {
                    if ui.button(tl!("Cancel")).clicked() {
                        keep = false;
                    }
                    if ui.button(tl!("Close without updating")).on_hover_text(tl!("It installs the next time you close Quatrelle.")).clicked() {
                        acts.push(Action::UpdateOnClose(false));
                        keep = false;
                    }
                    if widgets::accent_button(ui, Icon::Sync, "Update and close", t, true).clicked() || enter(ui) {
                        acts.push(Action::UpdateOnClose(true));
                        keep = false;
                    }
                });
                keep
            }
            UpdateState::Downloading { version, done, total } => {
                ui.set_width(440.0);
                title(ui, t, "An update is still downloading");
                let so_far = if *total > 0 {
                    tf!(
                        "Quatrelle {version} is downloading ({done} of {total}).",
                        version = version,
                        done = widgets::human_size(usize::try_from(*done).unwrap_or(usize::MAX)),
                        total = widgets::human_size(usize::try_from(*total).unwrap_or(usize::MAX))
                    )
                } else {
                    tf!("Quatrelle {version} is downloading.", version = version)
                };
                let about = format!(
                    "{so_far} {}",
                    tl!("If you close Quatrelle now, the download pauses, and carries on from where it stopped the next time you open Quatrelle.")
                );
                ui.add(egui::Label::new(RichText::new(about).color(t.dim)).wrap());
                ui.add_space(10.0);
                let mut keep = true;
                button_row(ui, |ui| {
                    if ui.button(tl!("Keep Quatrelle open")).clicked() {
                        keep = false;
                    }
                    if widgets::accent_button(ui, Icon::Close, "Close", t, true).clicked() || enter(ui) {
                        // Kept for later: should it finish as Quatrelle closes, it isn't installed
                        // without its own question.
                        acts.push(Action::UpdateOnClose(false));
                        keep = false;
                    }
                });
                keep
            }
            // Nothing on its way any more (the download failed): nothing to ask.
            UpdateState::None => false,
        },
        _ => true,
    }
}
