// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: moving mail (to another account's folders too, [`move_across`]), and making,
//! renaming, moving, copying, deleting and emptying folders; a folder's permissions
//! ([`permissions`]).

use super::*;

mod move_across;
mod permissions;
pub use permissions::{PermissionsForm, ShareForm};
pub(crate) use permissions::{draw_permissions, draw_share, open_permissions};

pub(super) fn draw(ui: &mut Ui, d: &mut Dialog, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    match d {
        Dialog::ConfirmDelete { count, exchange, keys, refused } => {
            ui.set_width(360.0);
            title(ui, t, "Delete permanently?");
            // Refused by another mailbox's server: why it's asked now.
            if *refused {
                let why = if *count == 1 {
                    tl!("The server wouldn't put this message in its mailbox's Deleted Items, so it's still there.").to_string()
                } else {
                    tf!("The server wouldn't put these {n} messages in their mailbox's Deleted Items, so they're still there.", n = count)
                };
                ui.label(RichText::new(why).color(t.dim));
            }
            // Exchange keeps what's deleted for good (`SoftDelete`, Graph's `DELETE`) as long as
            // the server is set to: no time is said.
            let what = match (*count == 1, *exchange) {
                (true, false) => tl!("This message will be deleted for good. This can't be undone.").to_string(),
                (false, false) => tf!("These {n} messages will be deleted for good. This can't be undone.", n = count),
                (true, true) => {
                    tl!("This message will be deleted from here, but the Exchange server keeps it for a while among its recoverable items.")
                        .to_string()
                }
                (false, true) => tf!(
                    "These {n} messages will be deleted from here, but the Exchange server keeps them for a while among its recoverable items.",
                    n = count
                ),
            };
            ui.label(RichText::new(what).color(t.dim));
            // Delete is the default button here (Shift+Delete, then Enter, deletes for good);
            // the other questions that can't be taken back answer no to Enter (`danger_buttons`).
            let (ok, cancel) = buttons(ui, t, "Delete", true);
            if ok {
                acts.push(match keys.as_slice() {
                    [] => Action::Run("mail.delete", json!({"permanent": true})),
                    [key] if !*refused => Action::Run("list.rowAction", json!({"key": key, "action": "delete"})),
                    keys => Action::Run("mail.deleteRefused", json!({"keys": keys})),
                });
                return false;
            }
            !cancel
        }
        Dialog::MoveTo { filter, chosen } => {
            ui.set_width(340.0);
            title(ui, t, "Move to folder");
            let r = ui.add(egui::TextEdit::singleline(filter).hint_text(tl!("Search folders")).desired_width(f32::INFINITY));
            r.request_focus();
            let mut accounts: Vec<String> = s.selected_iter().map(|m| m.key.account.clone()).collect();
            accounts.sort_unstable();
            accounts.dedup();
            let Some(account) = accounts.first().and_then(|a| s.account(a)) else {
                ui.label(RichText::new(tl!("Select a message first.")).color(t.dim));
                return !buttons(ui, t, "Close", false).1;
            };
            if accounts.len() > 1 {
                ui.label(RichText::new(tl!("Pick messages from one account to move them to a folder.")).color(t.warn).small());
            }
            let needle = filter.to_lowercase();
            let folders: Vec<&Folder> = account
                .folders
                .iter()
                .filter(|f| f.selectable && !f.archive && quatrelle_engine::model::utf7::decode(&f.path).to_lowercase().contains(&needle))
                .collect();
            // A click picks the folder and Move moves the mail there: a click moved it at once,
            // and Move was never on. A double click still moves it at once.
            let mut now = None;
            // Every row shown this frame, picked or not: a picked one the search has since left
            // out isn't moved to unseen.
            let mut shown: Vec<(String, String)> = Vec::new();
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for f in &folders {
                    let indent = "    ".repeat(f.depth());
                    shown.push((account.config.id.clone(), f.path.clone()));
                    let picked = chosen.as_ref().is_some_and(|(a, p)| *a == account.config.id && *p == f.path);
                    let row = ui.selectable_label(picked, format!("{indent}{}", crate::i18n::folder(f)));
                    if row.clicked() {
                        *chosen = Some((account.config.id.clone(), f.path.clone()));
                    }
                    if row.double_clicked() {
                        now = Some((account.config.id.clone(), f.path.clone()));
                    }
                }
                // Mail from one account only: archiving, or putting archived mail back.
                if accounts.len() == 1 && move_across::other_accounts(ui, s, t, &account.config.id, &needle, chosen, &mut shown) {
                    now = chosen.clone();
                }
            });
            if chosen.as_ref().is_some_and(|c| !shown.contains(c)) {
                *chosen = None;
            }
            let (ok, cancel) = buttons(ui, t, "Move", chosen.is_some());
            // Enter: the folder picked, or the one row the search left.
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let only = (shown.len() == 1).then(|| shown.first().cloned()).flatten();
            let go = now.or_else(|| chosen.clone().filter(|_| ok || enter)).or_else(|| only.filter(|_| enter));
            if let Some((to, path)) = go {
                let params = if to == account.config.id { json!({ "folder": path }) } else { json!({ "account": to, "folder": path }) };
                acts.push(Action::Run("mail.move", params));
                return false;
            }
            !cancel
        }
        Dialog::FolderName { account, parent, rename, name, error } => {
            ui.set_width(360.0);
            title(ui, t, if rename.is_some() { "Rename folder" } else { "New folder" });
            if rename.is_none() {
                let place = parent.as_deref().and_then(|p| s.folder(account, p)).map(Folder::display_name);
                let who = s.account(account).map(|a| a.shown_name().to_string()).unwrap_or_default();
                let text = match place {
                    Some(p) => tf!("Inside {folder} ({account})", folder = p, account = who),
                    None => tf!("At the top of {account}", account = who),
                };
                ui.label(RichText::new(text).color(t.dim).small());
                ui.add_space(4.0);
            }
            let r = ui.add(egui::TextEdit::singleline(name).hint_text(tl!("Folder name")).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            if let Some(e) = error {
                ui.label(RichText::new(e.as_str()).color(t.danger).small());
            }
            let ready = !name.trim().is_empty();
            let (ok, cancel) = buttons(ui, t, if rename.is_some() { "Rename" } else { "Create" }, ready);
            if ok {
                *error = None;
                match rename {
                    Some(path) => acts.push(Action::Submit("folder.rename", json!({"account": account, "folder": path, "name": name.trim()}))),
                    None => acts.push(Action::Submit("folder.create", json!({"account": account, "parent": parent, "name": name.trim()}))),
                }
            }
            !cancel
        }
        Dialog::MoveFolder { account, folder, filter, error, copy } => {
            ui.set_width(340.0);
            let name = s.folder(account, folder).map(Folder::display_name).unwrap_or_default();
            title(ui, t, &if *copy { tf!("Copy “{folder}” to", folder = name) } else { tf!("Move “{folder}” to", folder = name) });
            if *copy {
                ui.label(
                    RichText::new(tl!("The folder and every folder in it are copied on the server; nothing is taken from it.")).color(t.dim).small(),
                );
                ui.add_space(4.0);
            }
            let r = ui.add(egui::TextEdit::singleline(filter).hint_text(tl!("Search folders")).desired_width(f32::INFINITY));
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            let needle = filter.to_lowercase();
            let Some(acc) = s.account(account) else { return false };
            let d = acc.folders.iter().find_map(|f| f.delimiter);
            // A copy goes only among the account's own folders (not another mailbox's, not the
            // public folders).
            let own =
                |f: &Folder| f.mailbox.is_none() && acc.folder_mailbox(&f.path).is_none() && !quatrelle_engine::model::is_public_folder(&f.path);
            let mut chosen: Option<Option<String>> = None;
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                if needle.is_empty() && ui.selectable_label(false, RichText::new(tl!("(Top level)")).italics()).clicked() {
                    chosen = Some(None);
                }
                for f in acc.folders.iter().filter(|f| !f.archive && !quatrelle_engine::model::is_within(&f.path, folder, d) && (!*copy || own(f))) {
                    if !quatrelle_engine::model::utf7::decode(&f.path).to_lowercase().contains(&needle) {
                        continue;
                    }
                    let indent = "    ".repeat(f.depth());
                    if ui.selectable_label(false, format!("{indent}{}", crate::i18n::folder(f))).clicked() {
                        chosen = Some(Some(f.path.clone()));
                    }
                }
            });
            if let Some(e) = error {
                ui.label(RichText::new(crate::i18n::error(e)).color(t.danger).small());
            }
            if let Some(parent) = chosen {
                *error = None;
                let id = if *copy { "folder.copy" } else { "folder.move" };
                acts.push(Action::Submit(id, json!({"account": account, "folder": folder, "parent": parent})));
            }
            !buttons(ui, t, if *copy { "Copy" } else { "Move" }, false).1
        }
        Dialog::DeleteFolder { account, folder, name, permanent, error } => {
            ui.set_width(380.0);
            title(ui, t, &tf!("Delete “{folder}”?", folder = name));
            let text = if *permanent {
                tl!("The folder, its subfolders and all the mail in them will be deleted for good. This can't be undone.")
            } else {
                tl!("The folder and everything in it will be moved to Deleted Items.")
            };
            ui.label(RichText::new(text).color(t.dim));
            if let Some(e) = error {
                ui.label(RichText::new(e.as_str()).color(t.danger).small());
            }
            let (ok, cancel) = danger_buttons(ui, t, "Delete", true);
            if ok {
                *error = None;
                acts.push(Action::Submit("folder.delete", json!({"account": account, "folder": folder})));
            }
            !cancel
        }
        Dialog::FolderProperties { name, id, account, location, total, unread, size } => {
            ui.set_width(380.0);
            title(ui, t, &tf!("{folder} Properties", folder = name));
            egui::Grid::new("folder-props").num_columns(2).spacing(vec2(16.0, 6.0)).show(ui, |ui| {
                let rows = [
                    (tl!("Account"), account.clone()),
                    (tl!("Location"), location.clone()),
                    (tl!("Messages"), total.to_string()),
                    (tl!("Unread"), unread.to_string()),
                    (tl!("Size on this computer"), widgets::human_size(usize::try_from(*size).unwrap_or(usize::MAX))),
                ];
                for (label, value) in rows {
                    ui.label(RichText::new(label).color(t.dim));
                    ui.label(value);
                    ui.end_row();
                }
            });
            ui.add_space(8.0);
            // As Outlook's: every folder's size, here and on the server.
            button_row(ui, |ui| {
                let close = ui.button(tl!("Close")).clicked() || enter(ui);
                let sizes = ui.button(tl!("Folder Size…")).on_hover_text(tl!("How much space each folder takes, here and on the server")).clicked();
                if sizes {
                    acts.push(Action::Run("account.folderSizes", json!({"account": id})));
                    acts.push(Action::Dialog(Dialog::folder_size(s, id)));
                }
                !close && !sizes
            })
        }
        Dialog::ConfirmEmpty { account, folder, name, for_good, exchange } => {
            ui.set_width(400.0);
            if *for_good {
                title(ui, t, &tf!("Empty “{folder}”?", folder = name));
                // Exchange keeps what is emptied (`SoftDelete`, Graph's `DELETE`) as long as the
                // server is set to: Recover deleted items brings it back.
                let what = if *exchange {
                    tl!(
                        "Everything in it will be deleted from here, but the Exchange server keeps it for a while among its recoverable items. You can bring it back with Recover deleted items, in the Deleted Items menu."
                    )
                } else {
                    tl!("Everything in it will be deleted for good, including mail not downloaded to this computer. This can't be undone.")
                };
                ui.label(RichText::new(what).color(t.dim));
            } else {
                title(ui, t, &tf!("Delete everything in “{folder}”?", folder = name));
                ui.label(RichText::new(tl!("Every message in it will be moved to Deleted Items.")).color(t.dim));
            }
            let (ok, cancel) = danger_buttons(ui, t, if *for_good { "Empty" } else { "Delete all" }, true);
            if ok {
                acts.push(Action::Run("folder.empty", json!({"account": account, "folder": folder})));
                return false;
            }
            !cancel
        }
        // Every other kind is shown by its own group (`body`).
        _ => true,
    }
}

// The folder dialogs as they open.
impl Dialog {
    pub fn move_to() -> Dialog {
        Dialog::MoveTo { filter: String::new(), chosen: None }
    }

    /// A folder's Properties, from what this computer keeps of it.
    pub fn folder_properties(s: &Session, f: &quatrelle_engine::model::Folder) -> Dialog {
        let kept = s.store.as_ref().and_then(|st| st.load_folder(&f.account, &f.path).ok()).unwrap_or_default();
        let total = if kept.messages.is_empty() { f.total as usize } else { kept.messages.len() };
        let unread = if kept.messages.is_empty() { f.unread as usize } else { kept.messages.iter().filter(|m| !m.flags.seen).count() };
        let email = s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default();
        Dialog::FolderProperties {
            name: crate::i18n::folder(f),
            id: f.account.clone(),
            location: {
                let decoded = quatrelle_engine::model::utf7::decode(&f.path);
                match f.delimiter {
                    Some(d) => decoded.split(d).collect::<Vec<_>>().join(" › "),
                    None => decoded,
                }
            },
            account: email,
            total,
            unread,
            size: kept.messages.iter().map(|m| u64::from(m.size)).sum(),
        }
    }

    pub fn new_folder(account: &str, parent: Option<&str>) -> Dialog {
        Dialog::FolderName { account: account.into(), parent: parent.map(str::to_string), rename: None, name: String::new(), error: None }
    }

    pub fn rename_folder(f: &Folder) -> Dialog {
        Dialog::FolderName { account: f.account.clone(), parent: None, rename: Some(f.path.clone()), name: f.display_name(), error: None }
    }

    pub fn move_folder(f: &Folder) -> Dialog {
        Dialog::MoveFolder { account: f.account.clone(), folder: f.path.clone(), filter: String::new(), error: None, copy: false }
    }

    /// Copy a folder, with every folder in it, into another of its account (Folder › Copy folder).
    pub fn copy_folder(f: &Folder) -> Dialog {
        Dialog::MoveFolder { account: f.account.clone(), folder: f.path.clone(), filter: String::new(), error: None, copy: true }
    }

    /// Delete a folder: into Deleted Items, or for good when it's already there.
    pub fn delete_folder(s: &Session, f: &Folder) -> Dialog {
        let trash = s.account(&f.account).and_then(|a| a.folder(quatrelle_engine::model::FolderRole::Trash)).map(|t| t.path.clone());
        let permanent = trash.is_none_or(|t| quatrelle_engine::model::is_within(&f.path, &t, f.delimiter));
        Dialog::DeleteFolder { account: f.account.clone(), folder: f.path.clone(), name: f.display_name(), permanent, error: None }
    }
}
