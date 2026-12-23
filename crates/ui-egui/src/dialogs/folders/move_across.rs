// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! *Move to folder* and *Copy to folder*: one window, with the folders of every account, those of
//! the account the mail is in first. IMAP mail moved to the Archives account is archived (whichever
//! of its folders is picked: it lands in the one named after where it came from), and archived
//! mail moved to an IMAP account is put back on its server. *New folder…* makes one in the account
//! and under the folder picked, and picks it.

use quatrelle_engine::SYNC_ISSUES;

use super::*;

/// The Archives account's name before it's made.
const ARCHIVES: &str = "Archives";

/// A folder being named in the window.
#[derive(Clone, Debug, Default)]
pub struct NewFolder {
    name: String,
    /// At the top of the account, not inside the folder picked.
    top: bool,
    error: Option<String>,
}

/// The window; `false` once it's done with.
pub(super) fn draw(
    ui: &mut Ui,
    s: &Session,
    t: &Tokens,
    acts: &mut Vec<Action>,
    filter: &mut String,
    chosen: &mut Option<(String, String)>,
    new_folder: &mut Option<NewFolder>,
    copy: bool,
) -> bool {
    ui.set_width(340.0);
    title(ui, t, if copy { tl!("Copy to folder") } else { tl!("Move to folder") });
    let r = ui.add(egui::TextEdit::singleline(filter).hint_text(tl!("Search folders")).desired_width(f32::INFINITY));
    if new_folder.is_none() {
        r.request_focus();
    }
    let going = s.acted_on();
    let mut accounts: Vec<&str> = going.iter().map(|k| k.account.as_str()).collect();
    accounts.sort_unstable();
    accounts.dedup();
    let Some(own) = accounts.first().and_then(|a| s.account(a)).map(|a| a.config.id.clone()) else {
        ui.label(RichText::new(tl!("Select a message first.")).color(t.dim));
        return !buttons(ui, t, "Close", false).1;
    };
    let one = accounts.len() == 1;
    // Moved from IMAP accounts alone, mail is archived where archiving puts it.
    let archiving = !copy && accounts.iter().all(|a| s.is_imap(a));
    // A click picks the folder and Move moves the mail there: a click moved it at once, and Move
    // was never on. A double click still moves it at once.
    let mut rows = Rows { needle: filter.to_lowercase(), chosen, shown: Vec::new(), twice: false };
    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        if let Some(a) = s.account(&own) {
            heading(ui, t, a.shown_name());
            rows.folders(ui, a, None);
        }
        for a in s.accounts.iter().filter(|a| a.config.id != own && a.config.id != SYNC_ISSUES) {
            let archives = s.archives_id().as_deref() == Some(&a.config.id);
            let at = archives.then_some("-").filter(|_| archiving);
            if !rows.any(a) && !(archives && rows.finds(&a.config.name)) {
                continue;
            }
            ui.add_space(6.0);
            heading(ui, t, a.shown_name());
            if archives {
                rows.row(ui, tl!("Archive on this computer"), (&a.config.id, "-"));
            }
            rows.folders(ui, a, at);
        }
        // Made on first use.
        if s.archives_id().is_none() && accounts.iter().any(|a| s.is_imap(a)) && rows.finds(ARCHIVES) {
            ui.add_space(6.0);
            heading(ui, t, ARCHIVES);
            rows.row(ui, tl!("Archive on this computer"), ("archives", "-"));
        }
    });
    // Every row shown this frame, picked or not: a picked one the search has since left out isn't
    // moved to unseen.
    let (shown, twice) = (rows.shown, rows.twice);
    if chosen.as_ref().is_some_and(|c| !shown.contains(c)) {
        *chosen = None;
    }
    if chosen.as_ref().is_some_and(|(to, _)| s.made_again(accounts.iter().copied(), to)) {
        ui.label(RichText::new(crate::nav::dropping::made_again()).color(t.dim));
    }
    if let Some(making) = new_folder {
        let (account, inside) = place(s, chosen.as_ref(), &own);
        match name_folder(ui, s, t, making, &account, inside.as_deref()) {
            Naming::Goes => {}
            Naming::Cancelled => *new_folder = None,
            Naming::Made(path) => {
                let parent = inside.filter(|_| !making.top);
                acts.push(Action::Run("folder.create", json!({"account": account, "parent": parent, "name": making.name.trim()})));
                // Picked, and in sight whatever was searched for.
                *chosen = Some((account, path));
                filter.clear();
                *new_folder = None;
            }
        }
        return true;
    }
    // Archiving picks the folder in Archives itself, and Archives may not be made yet.
    let to_archives = chosen.as_ref().is_some_and(|(to, _)| s.archives_id().as_deref() == Some(to) && archiving || s.account(to).is_none());
    if ui.add_enabled(!to_archives, egui::Button::new(tl!("New folder…"))).clicked() {
        *new_folder = Some(NewFolder::default());
    }
    let (ok, cancel) = buttons(ui, t, if copy { tl!("Copy") } else { tl!("Move") }, chosen.is_some());
    // Enter: the folder picked, or the one row the search left.
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let only = shown.first().filter(|_| shown.len() == 1 && enter).cloned();
    if let Some((to, path)) = chosen.clone().filter(|_| ok || enter || twice).or(only) {
        let params = if one && to == own { json!({ "folder": path }) } else { json!({ "account": to, "folder": path }) };
        acts.push(Action::Run(if copy { "mail.copy" } else { "mail.move" }, params));
        return false;
    }
    !cancel
}

/// Where a new folder goes: the account picked, else the mail's own, and the folder picked in it.
fn place(s: &Session, chosen: Option<&(String, String)>, own: &str) -> (String, Option<String>) {
    match chosen {
        Some((account, path)) => (account.clone(), s.folder(account, path).map(|f| f.path.clone())),
        None => (own.to_string(), None),
    }
}

/// What became of the folder being named this frame.
enum Naming {
    Goes,
    Cancelled,
    /// It can be made, and this is its path.
    Made(String),
}

/// The new folder's name, and where it goes.
fn name_folder(ui: &mut Ui, s: &Session, t: &Tokens, making: &mut NewFolder, account: &str, inside: Option<&str>) -> Naming {
    let who = s.account(account).map(|a| a.shown_name().to_string()).unwrap_or_default();
    ui.add_space(6.0);
    match inside.and_then(|p| s.folder(account, p)) {
        Some(f) => {
            ui.radio_value(&mut making.top, false, tf!("Inside {folder} ({account})", folder = crate::i18n::folder(f), account = who));
        }
        None => making.top = true,
    }
    ui.radio_value(&mut making.top, true, tf!("At the top of {account}", account = who));
    let r = ui.add(egui::TextEdit::singleline(&mut making.name).hint_text(tl!("Folder name")).desired_width(f32::INFINITY));
    r.request_focus();
    if r.changed() {
        making.error = None;
    }
    if let Some(e) = &making.error {
        ui.label(RichText::new(e.as_str()).color(t.danger).small());
    }
    let (ok, cancel) = buttons(ui, t, tl!("Create"), !making.name.trim().is_empty());
    if cancel {
        return Naming::Cancelled;
    }
    if !ok {
        return Naming::Goes;
    }
    match s.new_folder_path(account, inside.filter(|_| !making.top), &making.name) {
        Ok(path) => return Naming::Made(path),
        Err(quatrelle_engine::CmdError::Params(why) | quatrelle_engine::CmdError::Failed(why) | quatrelle_engine::CmdError::Disabled(why)) => {
            making.error = Some(crate::i18n::error(&why));
        }
        Err(e) => making.error = Some(crate::i18n::error(&e.to_string())),
    }
    Naming::Goes
}

/// An account's name above its folders.
fn heading(ui: &mut Ui, t: &Tokens, name: &str) {
    ui.label(RichText::new(name).strong().color(t.dim));
}

/// The rows of folders, those the search finds.
struct Rows<'a> {
    needle: String,
    chosen: &'a mut Option<(String, String)>,
    shown: Vec<(String, String)>,
    /// One was double-clicked.
    twice: bool,
}

impl Rows<'_> {
    fn finds(&self, name: &str) -> bool {
        name.to_lowercase().contains(&self.needle)
    }

    /// Whether mail can be filed in a folder the search finds.
    fn takes(&self, f: &Folder) -> bool {
        f.selectable && !f.archive && self.finds(&quatrelle_engine::model::utf7::decode(&f.path))
    }

    fn any(&self, a: &quatrelle_engine::AccountState) -> bool {
        a.folders.iter().any(|f| self.takes(f))
    }

    /// An account's folders; each stands for the folder `at` when one is given.
    fn folders(&mut self, ui: &mut Ui, a: &quatrelle_engine::AccountState, at: Option<&str>) {
        for f in &a.folders {
            if self.takes(f) {
                let label = format!("{}{}", "    ".repeat(f.depth()), crate::i18n::folder(f));
                self.row(ui, &label, (&a.config.id, at.unwrap_or(&f.path)));
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, label: &str, target: (&str, &str)) {
        let target = (target.0.to_string(), target.1.to_string());
        let r = ui.selectable_label(self.chosen.as_ref() == Some(&target), label);
        if r.clicked() {
            *self.chosen = Some(target.clone());
        }
        self.twice |= r.double_clicked();
        self.shown.push(target);
    }
}
