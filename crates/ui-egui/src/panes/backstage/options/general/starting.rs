// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! File › Options › General: the folder Quatrelle opens on (`options.startFolder`), and whether
//! quitting offers to empty Deleted Items (`options.emptyDeletedOnQuit`).

use quatrelle_engine::StartAt;

use super::*;

/// The card.
pub(super) fn card(ui: &mut Ui, s: &Session, t: &Tokens, acts: &mut Vec<Action>) {
    let o = Rows(t);
    o.group(ui, tl!("Opening and quitting"), None, &mut |ui| {
        let label = tl!("Folder shown when Quatrelle opens");
        o.setting(ui, true, label, None, &mut |ui| start_folder(ui, s, label, acts));
        let label = tl!("Empty Deleted Items when Quatrelle quits");
        let mut about = tl!("It asks each time, with the number of messages in each account. They are deleted for good.").to_string();
        if s.prefs.keep_running {
            about.push(' ');
            about.push_str(tl!("With Quatrelle kept in the notification area, closing its window doesn't quit: it asks when you choose Exit."));
        }
        if s.accounts.iter().any(|a| a.config.keeps_online()) {
            about.push(' ');
            about.push_str(tl!("An account that keeps nothing on this computer is left as it is."));
        }
        o.setting(ui, false, label, Some(&about), &mut |ui| {
            o.switch(ui, s.prefs.defaults.empty_deleted, label, "options.emptyDeletedOnQuit", acts);
        });
    });
}

fn start_folder(ui: &mut Ui, s: &Session, label: &str, acts: &mut Vec<Action>) {
    let now = &s.prefs.defaults.start;
    let shown = match now {
        StartAt::Inbox => tl!("Inbox").to_string(),
        StartAt::Last => tl!("The folder last shown").to_string(),
        // One gone is named by its path: it opens on the Inbox until another is chosen.
        StartAt::Folder { account, folder } => {
            let name = s.folder(account, folder).map_or_else(|| folder.clone(), crate::i18n::folder);
            match s.account(account) {
                Some(a) if s.accounts.len() > 1 => format!("{name} — {}", a.shown_name()),
                _ => name,
            }
        }
    };
    egui::ComboBox::from_id_salt("start-folder")
        .width(280.0)
        .selected_text(widgets::shorten(&shown, 60))
        .show_ui(ui, |ui| {
            if ui.selectable_label(*now == StartAt::Inbox, tl!("Inbox")).clicked() {
                acts.push(Action::Run("options.startFolder", json!({"at": "inbox"})));
            }
            if ui.selectable_label(*now == StartAt::Last, tl!("The folder last shown")).clicked() {
                acts.push(Action::Run("options.startFolder", json!({"at": "last"})));
            }
            for a in &s.accounts {
                ui.separator();
                ui.label(RichText::new(widgets::shorten(a.shown_name(), 60)).small());
                for f in a.folders.iter().filter(|f| f.selectable) {
                    let on = matches!(now, StartAt::Folder { account, folder } if *account == a.config.id && *folder == f.path);
                    let name = format!("{}{}", "    ".repeat(f.depth()), crate::i18n::folder(f));
                    if ui.selectable_label(on, name).clicked() {
                        acts.push(Action::Run("options.startFolder", json!({"at": "folder", "account": a.config.id, "folder": f.path})));
                    }
                }
            }
        })
        .response
        // The setting's name is beside it in the row, which doesn't hand it on.
        .accessible_name(label);
}
