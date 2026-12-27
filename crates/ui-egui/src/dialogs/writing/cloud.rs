// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Attach File › Browse Nextcloud: the user's own Nextcloud's folders and files (the account's
//! own server, or another account's chosen at the top), several files picked (Ctrl, Shift), then
//! how they go: as a public link (the file stays on the server) or as a copy. A server that
//! requires a password for links, or offers one, has the link's rights asked first, with a
//! password drawn already. The rights alone, for a link already made, are [`draw_rights`]; a
//! file of this computer too big for the message is offered as a link by [`draw_big_file`].
//!
//! What is hostile here: the names and paths the server lists, drawn on one line, without
//! control or bidi characters and cut ([`shown`]), never as links. The password typed or drawn
//! stays in the form, in memory: never in a log ([`RightsForm`]'s `Debug` hides it), a draft or
//! a file.

use quatrelle_engine::model::cloud::{CloudEntry, MAX_LINK_NOTE};
use quatrelle_engine::model::dates;
use serde_json::Value;

use super::*;
use crate::pim_dialogs::pickers;

/// A row of the list's height.
const ROW: f32 = 28.0;
const SIZE_W: f32 = 90.0;
const DATE_W: f32 = 150.0;
/// The folders of the path named in the trail at most (the last ones), past "Nextcloud".
const TRAIL_MAX: usize = 4;

/// Where the window is: the files, how to attach those picked, the links' rights before they're
/// made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudStep {
    #[default]
    Browse,
    Question,
    Rights,
}

/// The Nextcloud window: an account's folder, the files picked in it, and how they go.
#[derive(Clone, Debug, Default)]
pub struct CloudForm {
    /// The account whose Nextcloud is shown, among those signed in to theirs (the message's
    /// first).
    pub account: String,
    pub accounts: Vec<String>,
    /// The folder shown, from the root (`/`, `/Folder`).
    pub path: String,
    /// The ask its listing comes with, or the least one still awaited (it is newer than any
    /// listing kept when the folder was asked for).
    pub ask: u64,
    /// The files picked, by path, in the order picked; the row a Shift-click picks from.
    pub picked: Vec<String>,
    pub anchor: Option<usize>,
    pub step: CloudStep,
    /// As a link (else as a copy).
    pub as_link: bool,
    /// The links' rights, when the server wants a password asked before they're made.
    pub rights: RightsForm,
    pub error: Option<String>,
    /// The message the files go to (its size bounds the copies).
    pub compose: u64,
    /// How many times the account's server said files changed, as of the last listing asked
    /// (Client Push, [`Session::cloud_changes`]): when it moves, the folder is read again.
    pub changes: u64,
    /// The least ask of the folder read again for a change, until it is answered: the listing
    /// shown stays the one before meanwhile.
    pub(crate) rereading: Option<u64>,
}

/// A link's rights and password: before links are made (`link` none), or for the link `link`
/// of the message being written.
#[derive(Clone, Default)]
pub struct RightsForm {
    pub link: Option<u64>,
    /// Those who have the link may change the file; offered when the user can (`can_edit`).
    pub edit: bool,
    pub can_edit: bool,
    pub download: bool,
    /// The link's last day (`YYYY-MM-DD`), empty for none; at most `max_expires`, required with
    /// `must_expire`.
    pub expires: String,
    pub max_expires: Option<String>,
    pub must_expire: bool,
    pub note: String,
    /// Protected by `password` (kept as it is when empty, for a link made); required with
    /// `must_protect`.
    pub protect: bool,
    pub must_protect: bool,
    pub password: quatrelle_engine::model::Secret,
    pub error: Option<String>,
    /// Today, the day the date's month opens on.
    pub today: i64,
}

impl std::fmt::Debug for RightsForm {
    // The password never goes into a log or a test's message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RightsForm")
            .field("link", &self.link)
            .field("edit", &self.edit)
            .field("download", &self.download)
            .field("expires", &self.expires)
            .field("protect", &self.protect)
            .field("password", &if self.password.0.is_empty() { "" } else { "(hidden)" })
            .finish_non_exhaustive()
    }
}

impl RightsForm {
    /// The rights of links about to be made on `account`'s Nextcloud: its defaults, its rules,
    /// and a password drawn when it requires or offers one (empty when the system gave no
    /// randomness: the user types one).
    pub(crate) fn for_new(s: &Session, account: &str, can_edit: bool) -> RightsForm {
        let policy = s.cloud_policy(account).cloned().unwrap_or_default();
        let defaults = s.cloud_default_rights(account);
        let today = dates::today(&s.clock);
        let max_expires = policy.expire_days.filter(|_| policy.expire_enforced).map(|d| dates::day_string(today.saturating_add(i64::from(d))));
        let protect = policy.password_enforced || policy.password_asked;
        RightsForm {
            link: None,
            edit: false,
            can_edit,
            download: !defaults.no_download,
            expires: defaults.expires.unwrap_or_default(),
            max_expires,
            must_expire: policy.expire_enforced,
            note: String::new(),
            protect,
            must_protect: policy.password_enforced,
            password: if protect {
                quatrelle_engine::new_link_password().map(quatrelle_engine::model::Secret::from).unwrap_or_default()
            } else {
                quatrelle_engine::model::Secret::field()
            },
            error: None,
            today,
        }
    }

    /// The rights of the message's link `l` as the server keeps them, within its server's rules;
    /// its password kept unless one is typed. None for a link not made yet.
    pub(crate) fn for_link(s: &Session, l: &quatrelle_engine::LinkAttachment) -> Option<RightsForm> {
        let shared = l.shared.as_ref()?;
        let mut f = RightsForm::for_new(s, &l.account, l.writable);
        let r = &shared.rights;
        f.link = Some(l.local);
        f.edit = r.edit && l.writable;
        f.download = !r.no_download;
        f.expires = r.expires.clone().unwrap_or_default();
        f.note = r.note.chars().take(MAX_LINK_NOTE).collect();
        f.protect = shared.protected || f.must_protect;
        // A password set stays unless one is typed; one drawn is offered for a link without.
        if shared.protected {
            f.password.0.clear();
        }
        Some(f)
    }

    /// What keeps OK from going, in words.
    fn problem(&self) -> Option<String> {
        let day = self.expires.trim();
        if day.is_empty() {
            if self.must_expire {
                return Some(tl!("This Nextcloud server requires links to end: give a day").to_string());
            }
        } else {
            let Some(d) = pickers::day_of(day) else { return Some(tl!("The end is a day, YYYY-MM-DD").to_string()) };
            if let Some(max) = self.max_expires.as_deref().filter(|m| pickers::text_of(d).as_str() > *m) {
                return Some(tf!("This server ends links on {date} at the latest", date = max));
            }
        }
        // A link made keeps its password when none is typed.
        if self.protect && self.password.0.is_empty() && self.link.is_none() {
            return Some(tl!("Type a password, or let the link go without one").to_string());
        }
        None
    }

    /// The rights as the commands take them.
    fn rights(&self) -> Value {
        let expires = pickers::day_of(&self.expires).map(pickers::text_of);
        let note: String = self.note.chars().take(MAX_LINK_NOTE).collect();
        json!({"edit": self.edit && self.can_edit, "download": self.download, "expires": expires, "note": note})
    }
}

impl Dialog {
    /// The Nextcloud window for the message `c`: its account's server first, on the folder last
    /// browsed there (asked for by [`crate::MailApp::cloud_browse`]).
    pub(crate) fn cloud_files(s: &Session, c: &Compose) -> Dialog {
        let accounts = s.cloud_accounts(&c.account);
        let account = accounts.first().cloned().unwrap_or_default();
        let path = s.cloud_folder(&account);
        let changes = s.cloud_changes(&account);
        Dialog::CloudFiles(Box::new(CloudForm { account, accounts, path, as_link: true, compose: c.id, changes, ..CloudForm::default() }))
    }
}

impl CloudForm {
    /// A click on the row `at`: alone, it picks only that file; with Ctrl, it toggles it; with
    /// Shift, it picks the files from the last one picked. Folders are never picked.
    pub(crate) fn pick(&mut self, entries: &[CloudEntry], at: usize, ctrl: bool, shift: bool) {
        let Some(e) = entries.get(at).filter(|e| !e.folder) else { return };
        match (shift, self.anchor) {
            (true, Some(from)) => {
                if !ctrl {
                    self.picked.clear();
                }
                let (lo, hi) = (from.min(at), from.max(at));
                for e in entries.iter().skip(lo).take(hi.saturating_sub(lo).saturating_add(1)).filter(|e| !e.folder) {
                    if !self.picked.contains(&e.path) {
                        self.picked.push(e.path.clone());
                    }
                }
            }
            _ if ctrl => {
                if let Some(i) = self.picked.iter().position(|p| *p == e.path) {
                    self.picked.remove(i);
                } else {
                    self.picked.push(e.path.clone());
                }
                self.anchor = Some(at);
            }
            _ => {
                self.picked = vec![e.path.clone()];
                self.anchor = Some(at);
            }
        }
    }

    /// Show the folder `path`: asked for, and kept as the one to open next time.
    fn go(&mut self, s: &Session, path: String, acts: &mut Vec<Action>) {
        // Its ask is newer than every listing kept now.
        self.ask = s.cloud.listings.keys().next_back().map_or(0, |k| k.saturating_add(1));
        self.path = path;
        self.changes = s.cloud_changes(&self.account);
        self.rereading = None;
        self.picked.clear();
        self.anchor = None;
        self.error = None;
        acts.push(Action::Run("cloud.list", json!({"account": self.account, "path": self.path})));
        acts.push(Action::Run("cloud.folder", json!({"account": self.account, "path": self.path})));
    }

    /// The listing of the folder shown, once asked: the newest.
    fn listed<'a>(&self, s: &'a Session) -> Option<&'a quatrelle_engine::Listed> {
        // The folder read again isn't shown until it is here: the one before stays.
        let to = self.rereading.unwrap_or(u64::MAX);
        s.cloud.listings.range(self.ask..to).rev().map(|(_, l)| l).find(|l| l.account == self.account && l.path == self.path)
    }

    /// Read the folder shown again when its server said files changed, once the listing being
    /// waited for is here: what is picked stays, and the list shown stays until the new one
    /// comes. One reading at a time, and one more for all the changes said meanwhile.
    fn reread(&mut self, s: &Session, acts: &mut Vec<Action>) {
        if let Some(from) = self.rereading {
            let newest = s.cloud.listings.range(from..).rev().map(|(_, l)| l).find(|l| l.account == self.account && l.path == self.path);
            if newest.is_none_or(|l| l.listing.is_none() && l.error.is_none()) {
                return;
            }
            self.ask = from;
            self.rereading = None;
        }
        let answered = self.listed(s).is_some_and(|l| l.listing.is_some() || l.error.is_some());
        let now = s.cloud_changes(&self.account);
        if now != self.changes && answered {
            self.changes = now;
            self.rereading = Some(s.cloud.listings.keys().next_back().map_or(0, |k| k.saturating_add(1)));
            acts.push(Action::Run("cloud.list", json!({"account": self.account, "path": self.path})));
        }
    }

    /// The files picked as the listing has them (one it no longer has: its path alone).
    fn picked_entries(&self, s: &Session) -> Vec<CloudEntry> {
        let listing = self.listed(s).and_then(|l| l.listing.as_ref());
        self.picked
            .iter()
            .map(|p| {
                listing.and_then(|l| l.entries.iter().find(|e| e.path == *p)).cloned().unwrap_or_else(|| CloudEntry {
                    path: p.clone(),
                    name: p.rsplit('/').next().unwrap_or_default().to_string(),
                    shareable: true,
                    ..CloudEntry::default()
                })
            })
            .collect()
    }

    /// `compose.attachCloud` for the files picked, as links (with `rights`, the server's
    /// defaults without) or as copies.
    fn submit(&self, as_link: bool, rights: Option<&RightsForm>, acts: &mut Vec<Action>) {
        let mut p = json!({"account": self.account, "paths": self.picked, "as": if as_link { "link" } else { "copy" }});
        if let Some(r) = rights {
            p["rights"] = r.rights();
            if r.protect && !r.password.0.is_empty() {
                p["password"] = Value::String(r.password.0.to_string());
            }
        }
        acts.push(Action::Submit("compose.attachCloud", p));
    }
}

/// A name or path from the server as drawn: on one line, without control or bidi characters,
/// cut.
fn shown(name: &str) -> String {
    quatrelle_engine::model::pim::teams::one_line(name)
}

/// The folder holding `path` (the root's is the root).
fn parent(path: &str) -> String {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some((p, _)) if !p.is_empty() => p.to_string(),
        _ => "/".into(),
    }
}

/// Why a folder couldn't be listed, in words.
fn folder_error(e: &str) -> String {
    use quatrelle_engine::model::NextcloudError;
    if e == NextcloudError::SignIn.to_string() {
        tl!("Sign in to Nextcloud again, in the account's settings").to_string()
    } else if e == NextcloudError::Gone.to_string() || e.starts_with("Nextcloud answered 404") {
        tl!("This folder is no longer on Nextcloud").to_string()
    } else if e == (NextcloudError::Busy { retry_after: None }).to_string() {
        tl!("The Nextcloud server is busy; try again in a moment").to_string()
    } else {
        tf!("Nextcloud couldn't list this folder: {why}", why = crate::i18n::error(e))
    }
}

pub(super) fn draw_cloud(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(680.0);
    title(ui, t, "Attach from Nextcloud");
    match f.step {
        CloudStep::Browse => browse(ui, f, s, t, acts),
        CloudStep::Question => question(ui, f, s, t, acts),
        CloudStep::Rights => {
            rights_fields(ui, &mut f.rights, t);
            error_line(ui, t, f.error.as_deref());
            let problem = f.rights.problem();
            let (ok, cancel) = buttons(ui, t, "OK", problem.is_none());
            if ok {
                f.submit(true, Some(&f.rights), acts);
            }
            !cancel
        }
    }
}

fn error_line(ui: &mut Ui, t: &Tokens, e: Option<&str>) {
    if let Some(e) = e {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e).color(t.danger).small()).wrap());
    }
}

/// The account, the trail of folders, the list and Attach.
fn browse(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    // Where to go is applied once the list is drawn: the list drawn is the one asked for
    // before this frame (the ask made now is answered after it).
    let mut to = None;
    f.reread(s, acts);
    if f.accounts.len() > 1 {
        ui.horizontal(|ui| {
            ui.label(RichText::new(tl!("Account")).strong());
            let email = |id: &str| s.account(id).map_or_else(|| id.to_string(), |a| a.config.email.clone());
            egui::ComboBox::from_id_salt("cloud-account").width(280.0).selected_text(email(&f.account)).show_ui(ui, |ui| {
                for id in &f.accounts {
                    if ui.selectable_label(f.account == *id, email(id)).clicked() && f.account != *id {
                        to = Some((id.clone(), s.cloud_folder(id)));
                    }
                }
            });
        });
        ui.add_space(4.0);
    }
    if let Some(path) = trail(ui, f, t) {
        to = Some((f.account.clone(), path));
    }
    ui.add_space(4.0);
    let listed = f.listed(s);
    let mut clicked = None;
    let mods = ui.input(|i| i.modifiers);
    let width = ui.available_width();
    let name_w = (width - SIZE_W - DATE_W - 40.0).max(120.0);
    let up = f.path != "/";
    let entries = listed.and_then(|l| l.listing.as_ref()).map(|x| &x.entries[..]);
    let rows = usize::from(up) + entries.map_or(0, <[CloudEntry]>::len);
    let scroll = egui::ScrollArea::vertical().id_salt(("cloud-rows", &f.account, &f.path)).max_height(360.0).min_scrolled_height(360.0);
    scroll.auto_shrink([false, false]).show_rows(ui, ROW, rows, |ui, range| {
        for i in range {
            if up && i == 0 {
                if parent_row(ui, t, width) {
                    to = Some((f.account.clone(), parent(&f.path)));
                }
                continue;
            }
            let at = i - usize::from(up);
            let Some(e) = entries.and_then(|x| x.get(at)) else { continue };
            let resp = entry_row(ui, t, s, e, f.picked.contains(&e.path), width, name_w);
            if resp.double_clicked() && e.folder {
                to = Some((f.account.clone(), e.path.clone()));
            } else if resp.clicked() {
                clicked = Some(at);
            }
        }
    });
    match (listed, entries) {
        // Not asked (refused at once, or a listing pushed out by newer ones).
        (None, _) => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(tl!("Quatrelle couldn't ask Nextcloud for this folder.")).color(t.warn));
                if ui.button(tl!("Try again")).clicked() {
                    to = Some((f.account.clone(), f.path.clone()));
                }
            });
        }
        (Some(quatrelle_engine::Listed { error: None, .. }), None) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new(tl!("Loading…")).color(t.dim));
            });
        }
        (Some(l), None) => {
            let e = l.error.as_deref().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(RichText::new(folder_error(e)).color(t.warn)).wrap());
                if ui.button(tl!("Try again")).clicked() {
                    to = Some((f.account.clone(), f.path.clone()));
                }
            });
        }
        (Some(l), Some(x)) => {
            if x.is_empty() {
                ui.label(RichText::new(tl!("This folder is empty.")).color(t.dim));
            } else if l.listing.as_ref().is_some_and(|x| x.more) {
                ui.label(RichText::new(tf!("Only the first {n} items of this folder are shown.", n = x.len())).color(t.dim).small());
            }
        }
    }
    if let Some(at) = clicked
        && let Some(x) = listed.and_then(|l| l.listing.as_ref())
    {
        f.pick(&x.entries, at, mods.command || mods.ctrl, mods.shift);
    }
    if let Some((account, path)) = to {
        f.account = account;
        f.go(s, path, acts);
    }
    error_line(ui, t, f.error.as_deref());
    let (ok, cancel) = buttons(ui, t, "Attach", !f.picked.is_empty());
    if ok {
        f.error = None;
        let links = s.cloud_policy(&f.account).is_some_and(|p| p.allowed);
        if links {
            // The link first, unless a file picked can't be shared by one.
            f.as_link = f.picked_entries(s).iter().all(|e| e.shareable);
            f.step = CloudStep::Question;
        } else {
            f.submit(false, None, acts);
        }
    }
    !cancel
}

/// The way up to the folder holding the one shown: whether it was clicked.
fn parent_row(ui: &mut Ui, t: &Tokens, width: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    widgets::named(ui, &resp, tl!("Parent folder"), true, None);
    if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, t.hover_row);
    }
    let icon_at = crate::icons::centered(Rect::from_min_size(r.left_top() + vec2(6.0, 0.0), vec2(20.0, ROW)), 16.0);
    crate::icons::paint(ui.painter(), icon_at, Icon::ChevronUp, t.dim);
    ui.painter().text(r.left_center() + vec2(34.0, 0.0), egui::Align2::LEFT_CENTER, tl!("Parent folder"), theme::regular(13.0), t.text);
    resp.clicked()
}

/// One file or folder of the list: its icon, name, size and date; marked when it can't be
/// shared by a link.
fn entry_row(ui: &mut Ui, t: &Tokens, s: &Session, e: &CloudEntry, picked: bool, width: f32, name_w: f32) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(width, ROW), Sense::click());
    if picked {
        ui.painter().rect_filled(r, 4.0, t.accent.gamma_multiply(0.25));
    } else if resp.hovered() {
        ui.painter().rect_filled(r, 4.0, t.hover_row);
    }
    let icon = if e.folder { Icon::Folder } else { Icon::File };
    crate::icons::paint(ui.painter(), crate::icons::centered(Rect::from_min_size(r.left_top() + vec2(6.0, 0.0), vec2(20.0, ROW)), 16.0), icon, t.dim);
    let font = theme::regular(13.0);
    let unshared = !e.folder && !e.shareable;
    let mark = if unshared { tl!("copy only") } else { "" };
    let mark_w = if unshared { 80.0 } else { 0.0 };
    let g = widgets::one_line(ui, &shown(&e.name), font.clone(), t.text, name_w - mark_w);
    ui.painter().galley(egui::pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, t.text);
    if unshared {
        let at = egui::pos2(r.left() + 34.0 + name_w - mark_w + 6.0, r.center().y);
        ui.painter().text(at, egui::Align2::LEFT_CENTER, mark, theme::regular(11.5), t.faint);
    }
    let size = if e.folder { String::new() } else { e.size.map(widgets::size_text).unwrap_or_default() };
    let size_at = egui::pos2(r.left() + 34.0 + name_w + SIZE_W, r.center().y);
    ui.painter().text(size_at, egui::Align2::RIGHT_CENTER, &size, font.clone(), t.dim);
    let kind = if e.folder { tl!("Folder") } else { "" };
    let when = e.modified.filter(|d| *d > 0).map(|d| crate::i18n::date(&dates::list_time(d, &s.clock))).unwrap_or_default();
    widgets::listed_as(&resp, picked, &[&shown(&e.name), kind, mark, &size, &when]);
    ui.painter().text(egui::pos2(r.right() - 6.0, r.center().y), egui::Align2::RIGHT_CENTER, when, font, t.dim);
    if unshared { resp.on_hover_text(tl!("This file can't be shared by a link: it can only be attached as a copy")) } else { resp }
}

/// "Nextcloud › Folder › Folder": each a way back to that folder (the last few named); the one
/// clicked.
fn trail(ui: &mut Ui, f: &CloudForm, t: &Tokens) -> Option<String> {
    let segs: Vec<&str> = f.path.split('/').filter(|x| !x.is_empty()).collect();
    let skip = segs.len().saturating_sub(TRAIL_MAX);
    let mut to = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let crumb = |ui: &mut Ui, text: String, last: bool| {
            let color = if last { t.text } else { t.accent };
            let r = ui.add(egui::Button::new(RichText::new(text).color(color)).frame(false));
            !last && r.clicked()
        };
        if crumb(ui, "Nextcloud".into(), segs.is_empty()) {
            to = Some("/".to_string());
        }
        if skip > 0 {
            ui.label(RichText::new("› …").color(t.dim));
        }
        for (i, seg) in segs.iter().enumerate().skip(skip) {
            ui.label(RichText::new("›").color(t.dim));
            let name: String = shown(seg).chars().take(40).collect();
            if crumb(ui, name, i + 1 == segs.len()) {
                to = Some(format!("/{}", segs.get(..=i).unwrap_or_default().join("/")));
            }
        }
    });
    to
}

/// How the files picked go: a link (offered first) or a copy, each greyed with its reason when
/// it can't be.
fn question(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let picked = f.picked_entries(s);
    let what = match picked.as_slice() {
        [one] => tf!("How do you want to attach {name}?", name = shown(&one.name)),
        _ => tf!("How do you want to attach these {n} files?", n = picked.len()),
    };
    ui.add(egui::Label::new(RichText::new(what).color(t.text)).wrap());
    ui.add_space(8.0);
    let can_link = picked.iter().all(|e| e.shareable);
    let total = picked.iter().filter_map(|e| e.size).fold(0u64, u64::saturating_add);
    let max = u64::try_from(quatrelle_engine::ATTACH_MAX).unwrap_or(u64::MAX);
    let used = s.all_composes().find(|c| c.id == f.compose).map_or(0, Compose::estimated_size);
    let can_copy = total <= max.saturating_sub(used);
    ui.add_enabled_ui(can_link, |ui| ui.radio_value(&mut f.as_link, true, tl!("Share a link — the file stays on your Nextcloud")));
    if !can_link {
        ui.label(RichText::new(tl!("A file picked can't be shared by a link.")).color(t.dim).small());
    }
    ui.add_enabled_ui(can_copy, |ui| ui.radio_value(&mut f.as_link, false, tl!("Attach a copy")));
    if !can_copy {
        let why = tf!("A copy would take the message over {size}.", size = widgets::size_text(max));
        ui.label(RichText::new(why).color(t.dim).small());
    }
    error_line(ui, t, f.error.as_deref());
    let ready = if f.as_link { can_link } else { can_copy };
    let (ok, cancel) = buttons(ui, t, "OK", ready);
    if ok {
        f.error = None;
        let policy = s.cloud_policy(&f.account).cloned().unwrap_or_default();
        if f.as_link && (policy.password_enforced || policy.password_asked) {
            // The password, and the rest of the rights, before the links are made.
            f.rights = RightsForm::for_new(s, &f.account, picked.iter().all(|e| e.writable));
            f.step = CloudStep::Rights;
        } else {
            f.submit(f.as_link, None, acts);
        }
    }
    !cancel
}

/// A link's rights: who may change the file, downloads, its last day, a password, a note.
fn rights_fields(ui: &mut Ui, f: &mut RightsForm, t: &Tokens) {
    egui::Grid::new("link-rights").num_columns(2).spacing(vec2(12.0, 8.0)).show(ui, |ui| {
        ui.label(tl!("Access"));
        ui.horizontal(|ui| {
            ui.radio_value(&mut f.edit, false, tl!("Read only"));
            let r = ui.add_enabled_ui(f.can_edit, |ui| ui.radio_value(&mut f.edit, true, tl!("Can edit"))).response;
            if !f.can_edit {
                f.edit = false;
                let _ = r.on_disabled_hover_text(tl!("You can't change this file yourself"));
            }
        });
        ui.end_row();
        ui.label(tl!("Download"));
        ui.checkbox(&mut f.download, tl!("Allowed"));
        ui.end_row();
        ui.label(tl!("Ends on"));
        ui.horizontal(|ui| {
            pickers::date(ui, t, "link-ends", &mut f.expires, f.today);
            if let Some(max) = &f.max_expires {
                ui.label(RichText::new(tf!("at the latest {date}", date = max)).color(t.dim).small());
            }
        });
        ui.end_row();
        ui.label(tl!("Password"));
        ui.vertical(|ui| {
            ui.add_enabled_ui(!f.must_protect, |ui| ui.checkbox(&mut f.protect, tl!("Protect with a password")));
            if f.must_protect {
                f.protect = true;
            }
            if f.protect {
                ui.horizontal(|ui| {
                    let hint = if f.link.is_some() { tl!("Unchanged") } else { "" };
                    ui.add(egui::TextEdit::singleline(&mut *f.password.0).desired_width(220.0).char_limit(256).hint_text(hint));
                    if ui.add_enabled(!f.password.0.is_empty(), egui::Button::new(tl!("Copy"))).clicked() {
                        ui.ctx().copy_text(f.password.0.to_string());
                    }
                });
                ui.label(RichText::new(tl!("Send it to them apart from the message.")).color(t.dim).small());
            }
        });
        ui.end_row();
        ui.label(tl!("Note"));
        ui.add(
            egui::TextEdit::multiline(&mut f.note)
                .desired_rows(2)
                .desired_width(320.0)
                .char_limit(MAX_LINK_NOTE)
                .hint_text(tl!("For those who open the link")),
        );
        ui.end_row();
    });
    if let Some(p) = f.problem() {
        ui.add_space(4.0);
        ui.label(RichText::new(p).color(t.dim).small());
    }
}

/// A link's rights on their own, for a link of the message (from its piece): OK changes them on
/// the server, the window kept with the server's refusal.
pub(super) fn draw_rights(ui: &mut Ui, f: &mut RightsForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(560.0);
    title(ui, t, "Link Rights");
    rights_fields(ui, f, t);
    error_line(ui, t, f.error.as_deref());
    let (ok, cancel) = buttons(ui, t, "OK", f.problem().is_none() && f.link.is_some());
    if ok && let Some(link) = f.link {
        let mut p = f.rights();
        p["link"] = json!(link);
        // Taken off, set anew, or (none typed) kept as it is.
        if !f.protect {
            p["password"] = Value::Null;
        } else if !f.password.0.is_empty() {
            p["password"] = Value::String(f.password.0.to_string());
        }
        f.error = None;
        acts.push(Action::Submit("compose.linkRights", p));
    }
    !cancel
}

/// A file of this computer too big for the message (alone, or with what it carries), offered as
/// a link to the account's Nextcloud.
#[derive(Clone, Debug)]
pub struct BigFileForm {
    pub path: std::path::PathBuf,
    pub size: u64,
}

/// The big file's question: put up on Nextcloud and linked (on this click only), or not.
pub(super) fn draw_big_file(ui: &mut Ui, f: &mut BigFileForm, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    use quatrelle_engine::model::pim::talk::FILE_MAX_UPLOAD;
    ui.set_width(480.0);
    title(ui, t, "This file is too big to attach");
    let name: String = f.path.file_name().map(|n| shown(&n.to_string_lossy())).unwrap_or_default().chars().take(80).collect();
    let max = u64::try_from(quatrelle_engine::ATTACH_MAX).unwrap_or(u64::MAX);
    let (size, most) = (widgets::size_text(f.size), widgets::size_text(max));
    let why = if f.size > max {
        tf!("{name} is {size}, more than the {max} a message carries.", name = name, size = size, max = most)
    } else {
        tf!("With {name} ({size}), the message would carry more than {max}.", name = name, size = size, max = most)
    };
    ui.add(egui::Label::new(RichText::new(why).color(t.text)).wrap());
    let fits = f.size <= FILE_MAX_UPLOAD;
    if fits {
        ui.label(RichText::new(tl!("Put it on your Nextcloud and attach a link to it?")).color(t.dim));
    } else {
        let over = tf!("It's bigger than Quatrelle puts on Nextcloud ({max}).", max = widgets::size_text(FILE_MAX_UPLOAD));
        ui.add(egui::Label::new(RichText::new(over).color(t.warn)).wrap());
    }
    let (ok, cancel) = buttons(ui, t, "Upload and Share a Link", fits);
    if ok {
        acts.push(Action::Submit("compose.uploadAndLink", json!({"path": f.path.to_string_lossy()})));
    }
    !cancel
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, folder: bool) -> CloudEntry {
        CloudEntry { path: path.into(), name: path.trim_start_matches('/').into(), folder, shareable: true, ..CloudEntry::default() }
    }

    /// A click picks one file, Ctrl toggles, Shift picks the files between (never a folder).
    #[test]
    fn picking_files_skips_the_folders() {
        let entries = [entry("/A", true), entry("/b", false), entry("/c", false), entry("/d", false)];
        let mut f = CloudForm::default();
        f.pick(&entries, 0, false, false);
        assert!(f.picked.is_empty() && f.anchor.is_none(), "a folder isn't picked");
        f.pick(&entries, 1, false, false);
        f.pick(&entries, 3, true, false);
        assert_eq!(f.picked, ["/b", "/d"]);
        f.pick(&entries, 3, true, false);
        assert_eq!(f.picked, ["/b"]);
        f.pick(&entries, 1, false, false);
        f.pick(&entries, 3, false, true);
        assert_eq!(f.picked, ["/b", "/c", "/d"]);
        f.pick(&entries, 99, false, false);
        assert_eq!(f.picked.len(), 3, "a row gone does nothing");
    }

    #[test]
    fn the_parent_of_a_folder() {
        assert_eq!(parent("/"), "/");
        assert_eq!(parent("/A"), "/");
        assert_eq!(parent("/A/B"), "/A");
        assert_eq!(parent("/A/B/"), "/A");
    }

    /// The rights are checked before OK: a day, the server's last one, a password before links
    /// are made; and the password never shows in `Debug`.
    #[test]
    fn the_rights_say_what_keeps_ok_from_going() {
        let mut r = RightsForm { download: true, ..RightsForm::default() };
        assert_eq!(r.problem(), None);
        r.expires = "soon".into();
        assert!(r.problem().is_some());
        r.expires = "2027-01-20".into();
        r.max_expires = Some("2027-01-10".into());
        assert!(r.problem().is_some(), "past the server's last day");
        r.expires = "2027-01-09".into();
        assert_eq!(r.problem(), None);
        r.protect = true;
        assert!(r.problem().is_some(), "a password to type");
        r.password = quatrelle_engine::model::Secret::from("Secret-Pw-42");
        assert_eq!(r.problem(), None);
        assert!(!format!("{r:?}").contains("Secret"), "hidden in Debug");
        assert_eq!(r.rights(), json!({"edit": false, "download": true, "expires": "2027-01-09", "note": ""}));
    }
}
