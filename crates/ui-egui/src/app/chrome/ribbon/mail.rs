// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Mail's ribbon: Home and View (`mail/`), Folder (the folder open, acted on as its right-click
//! menu in the folder pane does) and, while searching, Search.

use quatrelle_engine::View;
use quatrelle_engine::model::{Folder, FolderRole};

use super::*;

mod home;
mod view;
pub(super) use home::home;
pub(super) use view::view;

/// Folder: the folder open, acted on with the commands and dialogs of its right-click menu in the
/// folder pane (`nav.rs`), and greyed out as that menu leaves them out. A new folder (in the
/// account shown) and a new Search Folder are there whatever is open; the rest wants a folder.
/// Too narrow a window draws the last groups compact, then folds them, from the right, as
/// Outlook's (New stays as it is).
pub(super) fn folder(s: &Session, st: &UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let enabled = |id: &str| can_run(s, id);
    // Another mailbox opened in the account: its folders are its owner's (Exchange moves them
    // within that mailbox), and its top folder's menu only closes it.
    let owner = |f: &Folder| s.account(&f.account).and_then(|a| a.config.folder_owner(&f.path)).map(str::to_string);
    let open = match &s.view {
        View::Folder { account, folder } => s.folder(account, folder),
        _ => None,
    }
    .filter(|f| owner(f).is_none_or(|o| !o.eq_ignore_ascii_case(&f.path)));
    // Renamed, moved or deleted: the user's own folders, not the online archive's.
    let own = open.filter(|f| !f.is_fixed() && owner(f).is_none() && !f.archive);
    let account = open.map(|f| f.account.clone()).or_else(|| s.current_account().map(|a| a.config.id.clone()));
    // In the folder open (as Outlook's New Folder starts), else at the account's top.
    if widgets::big_button(ui, Icon::Folder, "New folder", &t, account.is_some()).clicked()
        && let Some(account) = &account
    {
        let parent = open.filter(|f| !f.archive).map(|f| f.path.as_str());
        acts.push(Action::Dialog(Dialog::new_folder(account, parent)));
    }
    if widgets::big_button(ui, Icon::Search, "New Search Folder", &t, !s.accounts.is_empty()).clicked() {
        acts.push(Action::Dialog(Dialog::SearchFolder(Box::new(crate::dialogs::SearchFolderForm::new()))));
    }
    groups.end(ui, &t, "New");
    groups.fold(ui, &t, "Actions", Icon::Rename, |ui| {
        if widgets::big_button(ui, Icon::Rename, "Rename folder", &t, own.is_some()).clicked()
            && let Some(f) = own
        {
            acts.push(Action::Dialog(Dialog::rename_folder(f)));
        }
        // Copied with every folder in it, on its server: greyed, saying why, where it isn't offered.
        let refused = own.and_then(|f| s.folder_copy_refused(&f.account));
        let r = widgets::big_button(ui, Icon::Copy, "Copy folder", &t, own.is_some() && refused.is_none());
        let r = match refused {
            Some(why) => r.on_disabled_hover_text(crate::i18n::error(why)),
            None => r,
        };
        if r.clicked()
            && let Some(f) = own
        {
            acts.push(Action::Dialog(Dialog::copy_folder(f)));
        }
        if widgets::big_button(ui, Icon::Move, "Move folder", &t, own.is_some()).clicked()
            && let Some(f) = own
        {
            acts.push(Action::Dialog(Dialog::move_folder(f)));
        }
        if widgets::big_button(ui, Icon::Delete, "Delete folder", &t, own.is_some()).clicked()
            && let Some(f) = own
        {
            acts.push(Action::Dialog(Dialog::delete_folder(s, f)));
        }
    });
    groups.end(ui, &t, "Actions");
    groups.fold(ui, &t, "Clean up", Icon::Ignore, |ui| {
        let mail = open.filter(|f| f.selectable);
        // The folder's own list, as its menu does it (the list may hold a search's results).
        if widgets::big_button(ui, Icon::Read, "Mark all as read", &t, mail.is_some() && enabled("mail.markAllRead")).clicked()
            && let Some(f) = mail
        {
            acts.push(Action::Run("folder.open", json!({"account": f.account, "folder": f.path})));
            acts.push(Action::Run("mail.markAllRead", json!({})));
        }
        // Delete All, as Outlook's: Deleted Items and Junk are emptied for good, any other folder's
        // mail goes to Deleted Items; asked first.
        let changeable = mail.filter(|f| !f.archive);
        if widgets::big_button(ui, Icon::Delete, "Delete all", &t, changeable.is_some()).clicked()
            && let Some(f) = changeable
        {
            acts.push(Action::Dialog(Dialog::ConfirmEmpty {
                account: f.account.clone(),
                folder: f.path.clone(),
                name: crate::i18n::folder(f),
                for_good: matches!(f.look(), FolderRole::Trash | FolderRole::Junk),
                exchange: crate::dialogs::is_exchange(s, &f.account),
            }));
        }
        // The rules that are on, over the mail already in this folder: one, or all of them.
        let rules_on = s.rules.iter().any(|r| r.enabled);
        let r = widgets::big_button(ui, Icon::MailRules, "Run rules", &t, rules_on && changeable.is_some())
            .on_hover_text(tl!("Run the rules that are on over the mail already in this folder"))
            .on_disabled_hover_text(tl!("Run the rules that are on over the mail already in this folder"));
        if let Some(f) = changeable {
            egui::Popup::menu(&r).show(|ui| {
                for (i, rule) in s.rules.iter().enumerate().filter(|(_, r)| r.enabled) {
                    let name = if rule.name.trim().is_empty() { tl!("Untitled") } else { rule.name.as_str() };
                    if ui.button(name).clicked() {
                        acts.push(Action::Run("rules.run", json!({"index": i, "account": f.account, "folder": f.path})));
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(tl!("Run all")).clicked() {
                    acts.push(Action::Run("rules.run", json!({"account": f.account, "folder": f.path})));
                    ui.close();
                }
            });
        }
        // Show All Folders A to Z: the folder pane's order, the top four staying first.
        let az = s.prefs.folders_a_to_z;
        if widgets::big_toggle(ui, Icon::ListBullet, "Show all folders A to Z", &t, az)
            .on_hover_text(tl!("Inbox, Drafts, Sent Items and Deleted Items stay at the top; every other folder goes from A to Z"))
            .clicked()
        {
            acts.push(Action::Run("view.foldersAToZ", json!({"on": !az})));
        }
        let tip = tl!("Messages quoted in full by a later reply go to Deleted Items");
        if widgets::big_button(ui, Icon::Ignore, "Clean up folder", &t, enabled("folder.cleanUp") && !s.view_read_only()).on_hover_text(tip).clicked()
        {
            acts.push(Action::Run("folder.cleanUp", json!({})));
        }
        // What the server keeps of the mail deleted for good, for the account's mailbox.
        let blocked = account.as_deref().and_then(|a| crate::dialogs::recover_blocked(s, a));
        let r = widgets::big_button(ui, Icon::Undo, "Recover deleted items", &t, account.is_some() && blocked.is_none());
        let r = match blocked {
            Some(why) => r.on_disabled_hover_text(why),
            None => r,
        };
        if r.clicked()
            && let Some(account) = &account
        {
            crate::dialogs::open_recovery(account, acts);
        }
    });
    groups.end(ui, &t, "Clean up");
    groups.fold(ui, &t, "Favorites", Icon::Star, |ui| {
        let favorite = open.is_some_and(|f| s.favorites().iter().any(|r| r.account == f.account && r.folder == f.path));
        if widgets::big_button(ui, Icon::Star, if favorite { "Remove from Favorites" } else { "Show in Favorites" }, &t, open.is_some()).clicked()
            && let Some(f) = open
        {
            acts.push(Action::Run("folder.favorite", json!({"account": f.account, "folder": f.path, "on": !favorite})));
        }
    });
    groups.end(ui, &t, "Favorites");
    groups.fold(ui, &t, "Properties", Icon::Info, |ui| {
        // Exchange's archive and retention policies, where the server offers them for this folder.
        let policy = open.filter(|f| owner(f).is_none() && f.mailbox.is_none() && f.selectable && s.offers_policy(&f.account, &f.path));
        let r = widgets::big_button(ui, Icon::Clock, "Policy", &t, policy.is_some());
        if let Some(f) = policy {
            egui::Popup::menu(&r).show(|ui| {
                crate::panes::policy::policy_parts(ui, s, acts, crate::panes::policy::PolicyFor::Folder(&f.account, &f.path));
            });
        }
        // Who may see or change it, on its Exchange server.
        let candidates = open.map(|f| sharing::Offered {
            account: f.account.clone(),
            folder: quatrelle_engine::model::job::PermissionFolder::Mail { path: f.path.clone() },
            name: f.name.clone().unwrap_or_else(|| f.path.clone()),
        });
        let (items, why) = sharing::offered(s, candidates.into_iter().collect());
        sharing::button(ui, &t, Icon::Lock, "Folder permissions", &items, why.filter(|_| open.is_some()), false, false, acts);
        // Its size and how many items it holds.
        if widgets::big_button(ui, Icon::Info, "Folder properties", &t, open.is_some()).clicked()
            && let Some(f) = open
        {
            acts.push(Action::Dialog(Dialog::folder_properties(s, f)));
        }
    });
    groups.last(ui, &t, "Properties");
}

/// Search, while searching: where to look, terms to narrow it, Close Search.
pub(super) fn search(s: &Session, st: &mut UiState, ui: &mut Ui, groups: &mut widgets::Groups, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let query = s.search.as_ref().map(|(q, _)| q.clone()).unwrap_or_else(|| st.search_text.clone());
    let current = s.search.as_ref().map_or(s.prefs.search_scope, |(_, scope)| *scope);
    for pair in [[SearchScope::All, SearchScope::Mailbox], [SearchScope::Current, SearchScope::Subfolders]] {
        widgets::small_stack(ui, |ui| {
            for scope in pair {
                if widgets::ribbon_radio(ui, scope == current, scope_label(scope)).clicked() && scope != current {
                    acts.push(Action::Run("search.run", json!({"query": query, "scope": scope.code()})));
                }
            }
        });
    }
    groups.end(ui, &t, "Look in");
    // Terms to type a name after: put in the box, ready for it.
    for (icon, label, term) in [
        (Icon::Person, "From", "from:"),
        (Icon::Send, "Sent To", "to:"),
        (Icon::Read, "Subject", "subject:"),
        (Icon::Attach, "In attachments", "infile:"),
    ] {
        let mut b = widgets::big_button(ui, icon, label, &t, true);
        if term == "infile:" && s.files_lane() {
            let on = s.prefs.search_in_files;
            b = b.on_hover_text(if on { tl!("Look only in what the attachments say") } else { crate::panes::list::in_files::not_searched() });
        }
        if b.clicked() {
            let text = &mut st.search_text;
            if !text.is_empty() && !text.ends_with(' ') {
                text.push(' ');
            }
            text.push_str(term);
            st.focus_search = true;
            st.search_cursor_end = true;
        }
    }
    // Terms that narrow at once: on, or off again.
    for (icon, label, term) in [
        (Icon::Attach, "Has Attachments", "has:attachment"),
        (Icon::Unread, "Unread", "is:unread"),
        (Icon::Tag, "Categorized", "is:categorized"),
        (Icon::Flag, "Flagged", "is:flagged"),
        (Icon::Warning, "Important", "is:important"),
        (Icon::Send, "Awaiting reply", "is:awaiting"),
    ] {
        let words: Vec<&str> = query.split_whitespace().collect();
        let on = words.iter().any(|w| w.eq_ignore_ascii_case(term));
        if widgets::big_toggle(ui, icon, label, &t, on).clicked() {
            let q = if on {
                words.iter().filter(|w| !w.eq_ignore_ascii_case(term)).copied().collect::<Vec<_>>().join(" ")
            } else if query.trim().is_empty() {
                term.to_string()
            } else {
                format!("{} {term}", query.trim_end())
            };
            st.search_text = q.clone();
            if q.trim().is_empty() {
                acts.push(Action::Run("search.clear", json!({})));
            } else {
                acts.push(Action::Run("search.run", json!({"query": q, "scope": current.code()})));
            }
        }
    }
    groups.end(ui, &t, "Refine");
    if widgets::big_button(ui, Icon::Close, "Close Search", &t, true).clicked() {
        acts.push(Action::Run("search.clear", json!({})));
        st.search_text.clear();
        st.tab = RibbonTab::Home;
    }
    groups.last(ui, &t, "Close");
}
