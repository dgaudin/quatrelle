// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The File page: Options › Data: where the data files are, and the mail kept on this computer.

use super::*;

pub(super) mod search;

pub(super) fn data(s: &Session, st: &UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let o = Rows(&t);
    // Where the data files are (one per account, as Outlook's .pst files); movable as those are.
    if let Some((dir, movable)) = &st.data_folder {
        o.group(
            ui,
            tl!("Data files"),
            Some(tl!(
                "Each account's mail, contacts and calendar are kept in a Quatrelle data file (.quatrelle) in this folder, as Outlook keeps each account in a .pst in Outlook Files. An Outlook data file you open gets a .quatrelle file of its own here; Outlook's file is left as it was. To have a copy as a .pst, use Save as an Outlook data file under Info."
            )),
            &mut |ui| {
                let path = dir.display().to_string();
                o.setting(ui, true, tl!("Folder"), Some(&path), &mut |ui| {
                    if *movable && ui.button(tl!("Move…")).clicked() {
                        acts.push(Action::MoveDataFolder);
                    }
                    if ui.button(tl!("Open folder")).clicked() {
                        acts.push(Action::OpenFolder(dir.clone()));
                    }
                });
                // The account list, settings and log are in the app folder, not with the data
                // files (they're easy to look for in Documents).
                if let Some(app) = s.store.as_ref().map(|st| st.root().to_path_buf()).filter(|r| r != dir) {
                    let path = app.display().to_string();
                    o.setting(ui, false, tl!("Accounts and settings"), Some(&path), &mut |ui| {
                        if ui
                            .button(tl!("Open folder"))
                            .on_hover_text(tl!("The account list (no passwords), the window's settings and the log"))
                            .clicked()
                        {
                            acts.push(Action::OpenFolder(app.clone()));
                        }
                    });
                }
                if !*movable && st.pending_move.is_none() {
                    let why = if s.portable {
                        tl!("Portable: everything is kept in QuatrelleData beside Quatrelle, and passwords only until it closes.")
                    } else {
                        tl!("Chosen when Quatrelle was started (--data or QUATRELLE_DATA), so it can't be moved here.")
                    };
                    ui.label(RichText::new(why).color(t.faint).small());
                }
                if let Some(to) = &st.pending_move {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tf!("Moves to {folder} the next time Quatrelle starts.", folder = to.display().to_string()))
                                .color(t.warn)
                                .small(),
                        );
                        if ui.small_button(tl!("Cancel")).clicked() {
                            acts.push(Action::CancelDataMove);
                        }
                    });
                }
                ui.add_space(8.0);
            },
        );
    }

    // How much mail is kept on this computer, as Outlook's "Mail to keep offline" in Cached
    // Exchange Mode: what came in the last so long, whole.
    o.group(
        ui,
        tl!("Mail kept on this computer"),
        Some(tl!(
            "New mail always comes in. Mail kept here is downloaded whole, a little at a time; older mail stays on the server, where it can still be read."
        )),
        &mut |ui| {
            o.setting(ui, true, tl!("Keep mail from the last"), None, &mut |ui| {
                let choices: [(u32, &str); 10] = [
                    (3, tl!("3 days")),
                    (7, tl!("1 week")),
                    (14, tl!("2 weeks")),
                    (30, tl!("1 month")),
                    (91, tl!("3 months")),
                    (182, tl!("6 months")),
                    (365, tl!("1 year")),
                    (730, tl!("2 years")),
                    (1826, tl!("5 years")),
                    (0, tl!("All")),
                ];
                let days = s.prefs.keep_days;
                let current = choices.iter().find(|(d, _)| *d == days).map_or_else(|| tf!("{n} days", n = days), |(_, l)| (*l).to_string());
                egui::ComboBox::from_id_salt("keep-days").width(160.0).selected_text(current).show_ui(ui, |ui| {
                    for (d, label) in choices {
                        if ui.selectable_label(d == days, label).clicked() && d != days {
                            acts.push(Action::Run("account.keepMail", json!({"days": d})));
                        }
                    }
                });
            });
            // Issue #4: an account kept online only has none of its mail here.
            let servers: Vec<&quatrelle_engine::model::AccountConfig> =
                s.accounts.iter().map(|a| &a.config).filter(|c| c.can_be_online_only()).collect();
            for (i, c) in servers.iter().enumerate() {
                let label = tf!("Online only: {email}", email = c.email);
                o.setting(ui, false, &label, (i == 0).then(crate::dialogs::online_only_about), &mut |ui| {
                    let mut on = c.keeps_online();
                    if widgets::switch(ui, &t, &mut on, &label).changed() {
                        acts.push(Action::Run("account.onlineOnly", json!({"account": c.id, "on": on})));
                    }
                });
            }
        },
    );
}
