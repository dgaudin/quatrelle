// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: a folder's permissions on its server, and a calendar or contacts shared (on a server
//! that takes people one by one, [`finding`]).
//! What's listed is what the server said last ([`Session::permissions`], read each time the
//! window opens); the window edits a copy of it — a person's level or rights right by right,
//! someone added from the address book or typed, someone taken off — then shows the summary of
//! what changes, with a warning when everyone would see more than the usual, and writes only on
//! a second click. What the server kept is then read again and listed; where it isn't what was
//! asked, the window says so. A share is the same write for one person, and a notice to them
//! opened as a draft once the server has it (nothing is sent).

mod finding;
#[cfg(test)]
pub(crate) use finding::principal_text;
mod invitations;
pub(crate) use invitations::{draw_invitations, open_invitations};

use quatrelle_engine::model::job::{
    INVITATION_CHANGED, ItemAccess, Level, PERMISSIONS_CHANGED, PUBLIC_LINK_APPEARED, Permission, PermissionChange, PermissionFolder, PermissionGap,
    PermissionSet, ReadAccess, Rights, Who, everyone_widened, permission_changes,
};

use super::*;
use crate::dialogs::names::{self, AddressSearch};

/// The window on a folder's permissions: the entries as edited here, from the server's last answer.
#[derive(Clone, Debug)]
pub struct PermissionsForm {
    pub account: String,
    pub folder: PermissionFolder,
    pub name: String,
    pub entries: Vec<Permission>,
    /// The answer (its revision) the entries were taken from; none yet.
    pub taken: Option<u64>,
    pub selected: Option<usize>,
    /// The address being added, and the address book to pick it from (shown on asking).
    pub adding: String,
    pub book: bool,
    pub search: AddressSearch,
    /// The summary is shown, before the write.
    pub reviewing: bool,
    pub error: Option<String>,
}

/// Share a calendar or contacts with someone.
#[derive(Clone, Debug)]
pub struct ShareForm {
    pub account: String,
    pub folder: PermissionFolder,
    pub name: String,
    pub email: String,
    /// Whom the server's search found and was picked, where it shares with its own people alone.
    pub who: Option<Who>,
    pub level: Level,
    pub book: bool,
    pub search: AddressSearch,
    pub reviewing: bool,
    /// The share was asked: the server's answer is waited for.
    pub asked: bool,
    pub error: Option<String>,
}

/// The kind and id a command names `folder` by.
fn kind_and_id(folder: &PermissionFolder) -> (&'static str, &str) {
    match folder {
        PermissionFolder::Mail { path } => ("mail", path),
        PermissionFolder::Calendar { id } => ("calendar", id),
        PermissionFolder::Contacts { id } => ("contacts", id),
        PermissionFolder::Tasks { id } => ("tasks", id),
    }
}

/// Ask the server for `folder`'s permissions and open the window on them (with `share`, the
/// window sharing it).
pub(crate) fn open_permissions(account: &str, folder: PermissionFolder, name: &str, share: bool, acts: &mut Vec<Action>) {
    let (kind, id) = kind_and_id(&folder);
    acts.push(Action::Run("folder.permissions", json!({"account": account, "kind": kind, "id": id})));
    let dialog = if share {
        let level = if folder.is_calendar() { Level::FreeBusyTimeAndSubjectAndLocation } else { Level::Reviewer };
        Dialog::Share(Box::new(ShareForm {
            account: account.to_string(),
            folder,
            name: name.to_string(),
            email: String::new(),
            who: None,
            level,
            book: false,
            search: AddressSearch::new(),
            reviewing: false,
            asked: false,
            error: None,
        }))
    } else {
        Dialog::Permissions(Box::new(PermissionsForm {
            account: account.to_string(),
            folder,
            name: name.to_string(),
            entries: Vec::new(),
            taken: None,
            selected: None,
            adding: String::new(),
            book: false,
            search: AddressSearch::new(),
            reviewing: false,
            error: None,
        }))
    };
    acts.push(Action::Dialog(dialog));
}

/// Whom an entry is for, in words.
fn who_text(w: &Who) -> String {
    match w {
        Who::Default => tl!("Default (everyone in your organisation)").to_string(),
        Who::Anonymous => tl!("Anonymous (anyone not signed in)").to_string(),
        Who::User { name, address, .. } if !name.is_empty() && !address.is_empty() && !name.eq_ignore_ascii_case(address) => {
            format!("{name} <{address}>")
        }
        Who::Principal { .. } => finding::principal_text(w),
        other => other.shown().to_string(),
    }
}

/// A level in words; a custom set says what the server's label said when it disagreed.
fn level_text(p: &Permission, calendar: bool) -> String {
    match (p.level(calendar), p.said) {
        (Level::Custom, Some(said)) => tf!("Custom (the server's label says {level})", level = tl!(said.label())),
        (level, _) => tl!(level.label()).to_string(),
    }
}

/// What everyone given more than the usual means, in words.
fn widened_text(who: &Who, calendar: bool) -> &'static str {
    match (who, calendar) {
        (Who::Anonymous, _) => tl!("Warning: anyone, even someone not signed in, will have rights here."),
        (_, true) => tl!("Warning: everyone in your organisation will see more than when you're busy."),
        (_, false) => tl!("Warning: everyone in your organisation will have rights in this folder."),
    }
}

/// A line of the summary.
fn change_text(c: &PermissionChange) -> String {
    match c {
        PermissionChange::Added { who, level } => tf!("Added: {who}, {level}", who = who_text(who), level = tl!(level.label())),
        PermissionChange::Changed { who, from, to } if from == to => tf!("Changed: {who}, rights in detail", who = who_text(who)),
        PermissionChange::Changed { who, from, to } => {
            tf!("Changed: {who}, from {from} to {to}", who = who_text(who), from = tl!(from.label()), to = tl!(to.label()))
        }
        PermissionChange::Removed { who, level } => tf!("Taken off: {who} (was {level})", who = who_text(who), level = tl!(level.label())),
        PermissionChange::Unknown { count } => {
            tf!("{n} entries the server can't name (removed accounts, mostly): the server may drop them when the set is written.", n = count)
        }
    }
}

/// Where the server's answer isn't what was asked, in words.
fn gap_text(g: &PermissionGap) -> String {
    match g {
        PermissionGap::Other { who, asked, got } => {
            tf!("{who}: asked {asked}, the server gives {got}", who = who_text(who), asked = tl!(asked.label()), got = tl!(got.label()))
        }
        PermissionGap::Missing { who, asked } => {
            tf!("{who}: asked {asked}, the server doesn't list them", who = who_text(who), asked = tl!(asked.label()))
        }
        PermissionGap::Kept { who, level } => {
            tf!("{who}: taken off, the server still gives {level}", who = who_text(who), level = tl!(level.label()))
        }
        PermissionGap::Extra { who, level } => tf!("{who}: not asked, the server gives {level}", who = who_text(who), level = tl!(level.label())),
    }
}

/// The summary of a write, its warnings, and a dim line when nothing changes.
fn summary(ui: &mut Ui, t: &Tokens, read: &PermissionSet, wanted: &[Permission], also: Option<&String>) {
    let changes = permission_changes(read, wanted);
    egui::ScrollArea::vertical().id_salt("permissions-summary").max_height(260.0).show(ui, |ui| {
        if changes.is_empty() {
            ui.label(RichText::new(tl!("Nothing changes.")).color(t.dim));
        }
        for c in &changes {
            ui.add(egui::Label::new(RichText::new(change_text(c)).color(t.text)).wrap());
        }
        finding::public_line(ui, t, read);
        finding::also_line(ui, t, also);
        for who in everyone_widened(read.calendar, wanted) {
            ui.add(egui::Label::new(RichText::new(widened_text(&who, read.calendar)).color(t.warn).strong()).wrap());
        }
    });
}

/// The server's last answer as the window reads it: why it can't be shown, or the view.
fn view_of<'a>(s: &'a Session, account: &str, folder: &PermissionFolder) -> Option<&'a quatrelle_engine::PermissionsView> {
    s.permissions.as_ref().filter(|v| v.account == account && v.folder == *folder)
}

/// Reading or writing: a spinner and what's waited for.
fn waiting(ui: &mut Ui, t: &Tokens, writing: bool) {
    ui.horizontal(|ui| {
        ui.spinner();
        let what = if writing { tl!("Writing to the server, then reading it again…") } else { tl!("Reading the permissions on the server…") };
        ui.label(RichText::new(what).color(t.dim));
    });
}

/// What the server said against the last reading or writing; or that nothing was written, the
/// permissions having changed since they were read (Quatrelle's word, not the server's).
fn said(ui: &mut Ui, t: &Tokens, error: Option<&String>) {
    match error {
        Some(e) if [PERMISSIONS_CHANGED, PUBLIC_LINK_APPEARED, INVITATION_CHANGED].contains(&e.as_str()) => {
            ui.add(egui::Label::new(RichText::new(crate::i18n::error(e)).color(t.warn)).wrap());
        }
        Some(e) => {
            ui.add(egui::Label::new(RichText::new(tf!("The server said: {error}", error = crate::i18n::error(e))).color(t.danger)).wrap());
        }
        None => {}
    }
}

/// The rights of one entry, right by right; whether they changed.
fn rights_editor(ui: &mut Ui, p: &mut Permission, calendar: bool) -> bool {
    let before = p.rights;
    let mut level = p.level(calendar);
    ui.horizontal(|ui| {
        ui.label(tl!("Level"));
        egui::ComboBox::from_id_salt("permission-level").width(260.0).selected_text(tl!(level.label())).show_ui(ui, |ui| {
            for &l in Level::named(calendar) {
                ui.selectable_value(&mut level, l, tl!(l.label()));
            }
        });
    });
    if level != p.level(calendar)
        && let Some(r) = level.rights()
    {
        p.rights = r;
    }
    let r = &mut p.rights;
    ui.columns(2, |cols| {
        let [left, right] = cols else { return };
        left.checkbox(&mut r.create_items, tl!("Create items"));
        left.checkbox(&mut r.create_subfolders, tl!("Create subfolders"));
        left.checkbox(&mut r.folder_owner, tl!("Folder owner"));
        left.checkbox(&mut r.folder_contact, tl!("Folder contact"));
        left.checkbox(&mut r.folder_visible, tl!("Folder visible"));
        right.label(RichText::new(tl!("Read")).strong());
        right.radio_value(&mut r.read, ReadAccess::None, tl!("None"));
        if calendar {
            right.radio_value(&mut r.read, ReadAccess::TimeOnly, tl!("When busy"));
            right.radio_value(&mut r.read, ReadAccess::TimeAndSubjectAndLocation, tl!("When busy, subject and location"));
        }
        right.radio_value(&mut r.read, ReadAccess::FullDetails, tl!("Everything"));
    });
    ui.columns(2, |cols| {
        let [left, right] = cols else { return };
        left.label(RichText::new(tl!("Change items")).strong());
        right.label(RichText::new(tl!("Delete items")).strong());
        for (a, label) in [(ItemAccess::None, "None"), (ItemAccess::Owned, "Their own"), (ItemAccess::All, "All")] {
            left.radio_value(&mut r.edit, a, tl!(label));
            right.radio_value(&mut r.delete, a, tl!(label));
        }
    });
    let changed = p.rights != before;
    if changed {
        // Chosen again: what the server gave oddly or labelled otherwise no longer stands.
        p.unreadable = false;
        p.said = None;
    }
    changed
}

/// An address typed or picked from the address book, and the book on asking; the address taken
/// when it's one.
pub(in crate::dialogs) fn address_field(
    ui: &mut Ui,
    t: &Tokens,
    text: &mut String,
    book: &mut bool,
    search: &mut AddressSearch,
    id: &str,
    acts: &mut Vec<Action>,
) -> Option<String> {
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(text).hint_text(tl!("name@example.com")).desired_width(320.0));
        if ui.selectable_label(*book, tl!("Address book…")).clicked() {
            *book = !*book;
        }
    });
    if *book {
        let picked = names::search(ui, egui::Id::unique(id), search, t, acts);
        if let Some(a) = search.picked()
            && (picked || a.email.as_str() != text.trim())
            && ui.button(tl!("Use this address")).clicked()
        {
            *text = a.email.clone();
            *book = false;
        }
    }
    let typed = text.trim().to_ascii_lowercase();
    let one = quatrelle_engine::model::addr::parse_list(&typed)
        .is_ok_and(|l| l.len() == 1 && l.first().is_some_and(|a| a.email.eq_ignore_ascii_case(&typed)));
    one.then_some(typed)
}

pub(crate) fn draw_permissions(ui: &mut Ui, f: &mut PermissionsForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(660.0_f32.min(ui.ctx().content_rect().width() - 80.0));
    title(ui, t, "Permissions");
    let account = s.account(&f.account).map(|a| a.config.email.clone()).unwrap_or_default();
    ui.label(RichText::new(format!("{} · {account}", f.name)).color(t.dim));
    ui.add_space(6.0);
    let close = |acts: &mut Vec<Action>| acts.push(Action::Run("folder.closePermissions", json!({})));
    let Some(v) = view_of(s, &f.account, &f.folder) else {
        ui.label(RichText::new(tl!("These permissions aren't open any more.")).color(t.dim));
        return close_row(ui);
    };
    let calendar = f.folder.is_calendar();
    // A new answer from the server: its set, as it said.
    if f.taken != Some(v.revision) && !v.loading && !v.writing {
        f.entries = v.read.as_ref().map(|r| r.entries.clone()).unwrap_or_default();
        f.taken = Some(v.revision);
        f.selected = None;
        f.reviewing = false;
    }
    if v.loading || v.writing {
        waiting(ui, t, v.writing);
        let open = close_row(ui);
        if !open {
            close(acts);
        }
        return open;
    }
    let Some(read) = v.read.as_ref() else {
        said(ui, t, v.error.as_ref().or(f.error.as_ref()));
        ui.label(RichText::new(tl!("What the server has now isn't known: read it again.")).color(t.dim));
        return button_row(ui, |ui| {
            let shut = ui.button(tl!("Close")).clicked() || enter(ui);
            if ui.button(tl!("Read again")).clicked() {
                acts.push(Action::Run("folder.rereadPermissions", json!({})));
            }
            if shut {
                close(acts);
            }
            !shut
        });
    };
    let also = finding::also_text(s, &f.account, &f.folder);
    if f.reviewing {
        ui.label(RichText::new(tl!("What writing to the server changes:")).strong());
        ui.add_space(4.0);
        summary(ui, t, read, &f.entries, also.as_ref());
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(tl!("The server is read again after, and what it kept is shown.")).color(t.dim).small()).wrap());
        let mut open = true;
        button_row(ui, |ui| {
            if widgets::primary_button(ui, "Write to the server", t, true).clicked() {
                let entries = serde_json::to_value(&f.entries).unwrap_or_default();
                acts.push(Action::Run("folder.setPermissions", json!({"entries": entries, "confirm": true})));
                f.reviewing = false;
            }
            if ui.button(tl!("Back")).clicked() {
                f.reviewing = false;
            }
            if ui.button(tl!("Close")).clicked() {
                close(acts);
                open = false;
            }
        });
        return open;
    }
    let locked = read.unwritable();
    finding::public_line(ui, t, read);
    finding::also_line(ui, t, also.as_ref());
    if let Some(why) = locked {
        ui.add(egui::Label::new(RichText::new(crate::i18n::error(why)).color(t.warn)).wrap());
    }
    // Who has what, as the server listed them (and as changed here).
    let mut remove = None;
    egui::ScrollArea::vertical().id_salt("permissions-list").max_height(200.0).auto_shrink([false, true]).show(ui, |ui| {
        for (i, p) in f.entries.iter().enumerate() {
            let on = f.selected == Some(i);
            ui.horizontal(|ui| {
                let mut row = format!("{}  —  {}", who_text(&p.who), level_text(p, calendar));
                if let Some(reply) = finding::reply_text(read, &p.who) {
                    row.push_str(&format!("  ({reply})"));
                }
                if ui.selectable_label(on, row).clicked() {
                    f.selected = Some(i);
                }
                if on && read.removable(&p.who) && locked.is_none() && ui.small_button(tl!("Take off")).clicked() {
                    remove = Some(i);
                }
            });
        }
        for u in &read.unknown {
            ui.label(RichText::new(tf!("{entry} (the server can't name it)", entry = u)).color(t.faint));
        }
    });
    if let Some(i) = remove {
        f.entries.remove(i);
        f.selected = None;
    }
    if read.cut {
        ui.label(RichText::new(tl!("The server lists more people than Quatrelle reads.")).color(t.warn).small());
    }
    ui.separator();
    if let Some(p) = f.selected.and_then(|i| f.entries.get_mut(i)) {
        ui.label(RichText::new(who_text(&p.who)).strong());
        ui.add_enabled_ui(
            locked.is_none(),
            |ui| {
                if read.terms.is_some() { finding::level_picker(ui, p, read) } else { rights_editor(ui, p, calendar) }
            },
        );
        if p.who.is_everyone() && p.rights.beyond_the_usual(calendar) {
            ui.add(egui::Label::new(RichText::new(widened_text(&p.who, calendar)).color(t.warn).strong()).wrap());
        }
        if p.unreadable && read.terms.is_none() {
            ui.label(RichText::new(tl!("The server gave some of these rights oddly: choose them again before writing.")).color(t.warn).small());
        }
        ui.separator();
    }
    // Someone added, at the least level that lets them see the folder.
    ui.add_enabled_ui(locked.is_none(), |ui| {
        ui.label(RichText::new(tl!("Add someone")).strong());
        if read.terms.as_ref().is_some_and(|t| t.find) {
            if let Some(who) = finding::search(ui, t, &mut f.adding, v, None, acts) {
                f.selected = f.entries.iter().position(|p| p.who.key() == who.key());
                if f.selected.is_none() {
                    f.entries.push(Permission { who, rights: Level::Reviewer.rights().unwrap_or_default(), said: None, unreadable: false });
                    f.selected = Some(f.entries.len() - 1);
                }
            }
            return;
        }
        let address = address_field(ui, t, &mut f.adding, &mut f.book, &mut f.search, "permissions-book", acts);
        let known = |a: &str| f.entries.iter().any(|p| p.who.address().is_some_and(|x| x.eq_ignore_ascii_case(a)));
        let own = account.eq_ignore_ascii_case(f.adding.trim());
        let ok = address.as_deref().is_some_and(|a| !known(a)) && !own;
        if ui.add_enabled(ok, egui::Button::new(tl!("Add"))).clicked()
            && let Some(address) = address
        {
            let least = quatrelle_engine::share_levels(read, calendar).first().copied();
            let level = least.unwrap_or(Level::Reviewer);
            let who = Who::User { address, name: String::new(), sid: String::new() };
            f.entries.push(Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false });
            f.selected = Some(f.entries.len() - 1);
            f.adding.clear();
        }
    });
    ui.add_space(6.0);
    // What the last write came to: what the server did otherwise than asked.
    match &v.gaps {
        Some(gaps) if gaps.is_empty() => {
            ui.label(RichText::new(tl!("The server did as asked: what's listed is what it has now.")).color(t.dim));
        }
        Some(gaps) => {
            ui.label(RichText::new(tl!("The server didn't do all that was asked; what's listed is what it has now:")).color(t.warn));
            for g in gaps {
                ui.label(RichText::new(gap_text(g)).color(t.warn).small());
            }
        }
        None => {}
    }
    said(ui, t, v.error.as_ref().or(f.error.as_ref()));
    let changed = !permission_changes(read, &f.entries).is_empty();
    let stuck = read.terms.is_none() && f.entries.iter().any(|p| p.unreadable);
    ui.add_space(6.0);
    button_row(ui, |ui| {
        let ready = changed && locked.is_none() && !stuck;
        if widgets::primary_button(ui, "Review the changes", t, ready).clicked() || (ready && enter(ui)) {
            f.error = None;
            f.reviewing = true;
        }
        if ui.button(tl!("Read again")).clicked() {
            acts.push(Action::Run("folder.rereadPermissions", json!({})));
        }
        let shut = ui.button(tl!("Close")).clicked();
        if shut {
            close(acts);
        }
        !shut
    })
}

/// What a level a share offers lets the person do.
fn meaning(level: Level, calendar: bool) -> &'static str {
    match level {
        Level::FreeBusyTimeOnly => tl!("They see when you're busy"),
        Level::FreeBusyTimeAndSubjectAndLocation => tl!("They also see each appointment's subject and place"),
        Level::Reviewer if calendar => tl!("They see every detail"),
        Level::Reviewer => tl!("They see the contacts"),
        _ => tl!("They can also change, add and delete"),
    }
}

pub(crate) fn draw_share(ui: &mut Ui, f: &mut ShareForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let calendar = f.folder.is_calendar();
    ui.set_width(560.0_f32.min(ui.ctx().content_rect().width() - 80.0));
    title(ui, t, if calendar { "Share calendar" } else { "Share contacts" });
    let account = s.account(&f.account).map(|a| (a.config.email.clone(), a.config.name.clone())).unwrap_or_default();
    ui.label(RichText::new(format!("{} · {}", f.name, account.0)).color(t.dim));
    ui.add_space(6.0);
    let close = |acts: &mut Vec<Action>| acts.push(Action::Run("folder.closePermissions", json!({})));
    let Some(v) = view_of(s, &f.account, &f.folder) else {
        ui.label(RichText::new(tl!("These permissions aren't open any more.")).color(t.dim));
        return close_row(ui);
    };
    if f.asked && v.notice_opened.is_some() {
        // Done: the notice waits in its draft to be read and sent.
        close(acts);
        return false;
    }
    if v.loading || v.writing {
        waiting(ui, t, v.writing);
        return close_row(ui);
    }
    let Some(read) = v.read.as_ref() else {
        said(ui, t, v.error.as_ref());
        return close_row(ui);
    };
    // Nothing was written (the engine refused, or the permissions had changed since they were
    // read): back to the form, why said there.
    if f.asked && v.gaps.is_none() && !v.shared {
        f.asked = false;
        f.reviewing = false;
    }
    if f.asked {
        if v.shared {
            // Given, with nobody to write to about it.
            ui.label(RichText::new(tl!("The server did as asked: it's shared.")).color(t.dim));
            let open = close_row(ui);
            if !open {
                close(acts);
            }
            return open;
        }
        // Answered without the notice: the server didn't give what was asked.
        ui.label(RichText::new(tl!("The server didn't give what was asked, so no notice was opened.")).color(t.warn));
        for g in v.gaps.iter().flatten() {
            ui.label(RichText::new(gap_text(g)).color(t.warn).small());
        }
        said(ui, t, v.error.as_ref());
        let open = close_row(ui);
        if !open {
            close(acts);
        }
        return open;
    }
    if let Some(why) = read.unwritable() {
        ui.add(egui::Label::new(RichText::new(crate::i18n::error(why)).color(t.warn)).wrap());
        return close_row(ui);
    }
    let offered = quatrelle_engine::share_levels(read, calendar);
    if !offered.contains(&f.level) {
        f.level = offered.first().copied().unwrap_or(Level::Reviewer);
    }
    let find = read.terms.as_ref().is_some_and(|t| t.find);
    let email = f.email.trim().to_ascii_lowercase();
    let mut wanted = read.entries.clone();
    let rights: Rights = f.level.rights().unwrap_or_default();
    let who = match &f.who {
        Some(who) if find => who.clone(),
        _ => Who::User { address: email.clone(), name: String::new(), sid: String::new() },
    };
    match wanted.iter_mut().find(|p| p.who.key() == who.key()) {
        Some(p) => p.rights = rights,
        None => wanted.push(Permission { who: who.clone(), rights, said: None, unreadable: false }),
    }
    let also = finding::also_text(s, &f.account, &f.folder);
    if f.reviewing {
        ui.label(RichText::new(tl!("What writing to the server changes:")).strong());
        summary(ui, t, read, &wanted, also.as_ref());
        ui.add_space(6.0);
        // Someone the server gives no address for has no message to open.
        ui.add_visible(
            who.address().is_some(),
            egui::Label::new(
                RichText::new(tl!("Once the server has it, a message to them opens as a draft for you to read and send: nothing is sent by itself."))
                    .color(t.dim)
                    .small(),
            )
            .wrap(),
        );
        let mut open = true;
        button_row(ui, |ui| {
            if widgets::primary_button(ui, "Share", t, true).clicked() {
                let (kind, id) = kind_and_id(&f.folder);
                let me = if account.1.trim().is_empty() { account.0.clone() } else { account.1.clone() };
                let level = tl!(f.level.label()).to_string();
                let dav = read.terms.is_some() && s.account(&f.account).is_some_and(|a| a.config.graph.is_none());
                let (subject, body) = if dav {
                    finding::notice(calendar, &f.name, &level, &me, find)
                } else if calendar {
                    (
                        tf!("Calendar shared with you: {calendar}", calendar = f.name),
                        tf!(
                            "Hello,\n\nI've given you access to my calendar \"{calendar}\" ({level}).\n\nTo see it, open another person's calendar in your mail program and choose my address: {address}.\n\n{name}\n",
                            calendar = f.name,
                            level = level,
                            address = account.0,
                            name = me
                        ),
                    )
                } else {
                    (
                        tf!("Contacts shared with you: {book}", book = f.name),
                        tf!(
                            "Hello,\n\nI've given you access to my contacts \"{book}\" ({level}).\n\nTo see them, open another person's contacts in your mail program and choose my address: {address}.\n\n{name}\n",
                            book = f.name,
                            level = level,
                            address = account.0,
                            name = me
                        ),
                    )
                };
                let folder_key = if kind == "calendar" { "calendar" } else { "book" };
                let command = if kind == "calendar" { "calendar.share" } else { "contacts.share" };
                let named = match &who {
                    Who::Principal { href, .. } => href.clone(),
                    _ => email.clone(),
                };
                let mut params = json!({"email": named, "level": f.level, "subject": subject, "body": body, "confirm": true});
                params[folder_key] = json!(id);
                acts.push(Action::Run(command, params));
                f.asked = true;
            }
            if ui.button(tl!("Back")).clicked() {
                f.reviewing = false;
            }
            if ui.button(tl!("Close")).clicked() {
                close(acts);
                open = false;
            }
        });
        return open;
    }
    finding::public_line(ui, t, read);
    finding::also_line(ui, t, also.as_ref());
    ui.label(RichText::new(tl!("With whom?")).strong());
    let chosen = if find {
        if let Some(picked) = finding::search(ui, t, &mut f.email, v, f.who.as_ref(), acts) {
            f.who = Some(picked);
        }
        // Someone picked is one of those listed: another search, and nobody is.
        let listed = |w: &Who| !v.finding && v.found.as_ref().is_some_and(|x| x.people.iter().any(|p| p.key() == w.key()));
        f.who = f.who.take().filter(listed);
        f.who.clone()
    } else {
        address_field(ui, t, &mut f.email, &mut f.book, &mut f.search, "share-book", acts).map(|address| Who::User {
            address,
            name: String::new(),
            sid: String::new(),
        })
    };
    if let Some(now) = chosen.as_ref().and_then(|w| read.get(w)) {
        ui.label(RichText::new(tf!("They have now: {level}", level = level_text(now, calendar))).color(t.dim).small());
    }
    ui.add_space(6.0);
    ui.label(RichText::new(tl!("What they can do")).strong());
    for level in offered {
        ui.radio_value(&mut f.level, level, format!("{} — {}", tl!(level.label()), meaning(level, calendar)));
    }
    said(ui, t, v.error.as_ref().or(f.error.as_ref()));
    let own = account.0.eq_ignore_ascii_case(&email);
    let ready = chosen.is_some() && !own;
    let (next, cancel) = buttons(ui, t, "Continue", ready);
    if next && ready {
        f.error = None;
        f.reviewing = true;
    }
    if cancel {
        close(acts);
    }
    !cancel
}
