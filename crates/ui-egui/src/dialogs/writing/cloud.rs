// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Attach File › Browse Nextcloud: the user's own Nextcloud's files (the account's own server, or
//! another account's), found by where they are, by when they changed, by their star or by their
//! name (`cloud/browse.rs`), several of them chosen wherever they are; then how they go: as a
//! public link (the file stays on the server) or as a copy. A server that requires a password for
//! links, or offers one, has the link's rights asked first, with a password drawn already
//! (`cloud/rights.rs`). A file of this computer too big for the message is offered as a link by
//! [`draw_big_file`].
//!
//! What is hostile here: the names and paths the server lists, drawn on one line, without
//! control or bidi characters and cut ([`shown`]), never as links. What is typed in the search and
//! a link's password stay in the form, in memory: never in a log (the `Debug` of [`CloudScreen`] and
//! [`RightsForm`] hide them), a draft or a file.

use std::sync::Arc;

use quatrelle_engine::PATHS_MAX;
use quatrelle_engine::model::cloud::{CloudEntry, MAX_LINK_NOTE, MAX_LINKS, Place, View};
use quatrelle_engine::model::dates;
use serde_json::Value;

use super::*;
use crate::pim_dialogs::pickers;

mod big_file;
mod browse;
mod lines;
mod list;
mod rights;

pub use big_file::BigFileForm;
pub(super) use big_file::draw_big_file;
pub use rights::RightsForm;
pub(super) use rights::draw_rights;

/// The frames a list is put back where it was for ([`CloudForm::restore`]).
const RESTORE: u8 = 3;
/// The screens Back goes back to at most: past them, the oldest goes.
const BACK_MAX: usize = 50;

/// Where the window is: the files, how to attach those picked, the links' rights before they're
/// made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CloudStep {
    #[default]
    Browse,
    Question,
    Rights,
}

/// What the list shows, as Back finds it again: a place, what is typed in the search over it, how
/// far it is scrolled and the file the keyboard is on (its path).
#[derive(Clone, Default, PartialEq)]
pub struct CloudScreen {
    pub of: Place,
    pub query: String,
    pub scroll: f32,
    pub on: Option<String>,
}

impl std::fmt::Debug for CloudScreen {
    // What is typed never goes into a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudScreen").field("of", &self.of).field("typed", &self.query.chars().count()).finish_non_exhaustive()
    }
}

/// The Nextcloud window: what it shows, the files picked, and how they go.
#[derive(Clone, Debug, Default)]
pub struct CloudForm {
    /// The account whose Nextcloud is shown, among those signed in to theirs (the message's
    /// first).
    pub account: String,
    pub accounts: Vec<String>,
    pub here: CloudScreen,
    /// The screens before, the last one last.
    pub(crate) before: Vec<CloudScreen>,
    /// The files picked, in the order picked, wherever they were seen: of one account.
    pub picked: Vec<CloudEntry>,
    /// The file a Shift-click picks from.
    pub(crate) anchor: Option<String>,
    pub(crate) sort: Option<lines::Sort>,
    pub step: CloudStep,
    /// As a link (else as a copy).
    pub as_link: bool,
    /// The links' rights, when the server wants a password asked before they're made.
    pub rights: RightsForm,
    pub error: Option<String>,
    /// The message the files go to (its size bounds the copies).
    pub compose: u64,
    /// Ask again a server that said it has no search: it may have been a proxy's answer.
    pub(crate) search_again: bool,
    /// How many times the account's server said files changed, as of the last listing asked
    /// (Client Push, [`Session::cloud_changes`]): when it moves, the place is read again.
    pub changes: u64,
    /// When it was last read, by the session's clock.
    pub(crate) read_at: i64,
    /// The account picked in place of this one while files are picked: they go with it, asked first.
    pub(crate) leaving: Option<String>,
    /// When the search was last typed in, and what was last asked of the server.
    pub(crate) typed_at: f64,
    pub(crate) asked: Option<String>,
    /// What the list does next: take the keyboard (or the search does), show the file it is on,
    /// scroll where [`CloudScreen::scroll`] says.
    pub(crate) to_list: bool,
    pub(crate) to_search: bool,
    pub(crate) reveal: bool,
    /// For as many frames: egui keeps a list within the height it had the frame before.
    pub(crate) restore: u8,
    /// The file last clicked, and whether something else shows since: the second click of a
    /// double-click is for the same file, never for what the first one showed.
    pub(crate) clicked: Option<String>,
    pub(crate) moved: bool,
    pub(crate) lines: Option<Arc<lines::Lines>>,
}

impl Dialog {
    /// The Nextcloud window for the message `c`: its account's server first, on the view last
    /// chosen (asked for by [`crate::MailApp::cloud_browse`]).
    pub(crate) fn cloud_files(s: &Session, c: &Compose) -> Dialog {
        let accounts = s.cloud_accounts(&c.account);
        let account = accounts.first().cloned().unwrap_or_default();
        let here = CloudScreen { of: place_of(s, &account, s.prefs.cloud_view), ..CloudScreen::default() };
        let changes = s.cloud_changes(&account);
        let form = CloudForm {
            account,
            accounts,
            here,
            as_link: true,
            compose: c.id,
            changes,
            read_at: s.clock.now,
            to_search: true,
            restore: RESTORE,
            ..CloudForm::default()
        };
        Dialog::CloudFiles(Box::new(form))
    }
}

/// Where the view `view` of `account`'s files opens: the folders on the one last seen, and in
/// place of the recent files on a server that can't tell them.
fn place_of(s: &Session, account: &str, view: View) -> Place {
    match view {
        View::Recent if s.cloud_searches(account) => Place::Recent,
        View::Favorites => Place::Favorites,
        View::Recent | View::Files => Place::Folder(s.cloud_folder(account)),
    }
}

/// The view a place is in.
fn view_of(of: &Place) -> View {
    match of {
        Place::Recent => View::Recent,
        Place::Favorites => View::Favorites,
        Place::Folder(_) | Place::Named(_) => View::Files,
    }
}

impl CloudForm {
    /// The command that lists `of`.
    pub(crate) fn asking(&self, of: &Place) -> (&'static str, Value) {
        let account = &self.account;
        match of {
            Place::Folder(path) => ("cloud.list", json!({"account": account, "path": path})),
            Place::Recent => ("cloud.find", json!({"account": account, "what": "recent"})),
            Place::Favorites => ("cloud.find", json!({"account": account, "what": "favorites"})),
            Place::Named(text) => ("cloud.find", json!({"account": account, "what": "name", "text": text})),
        }
    }

    /// Ask for what is on screen.
    fn read(&mut self, s: &Session, acts: &mut Vec<Action>) {
        (self.changes, self.read_at) = (s.cloud_changes(&self.account), s.clock.now);
        let (id, p) = self.asking(&self.here.of);
        acts.push(Action::Run(id, p));
    }

    /// Show `to`: asked for (what was known of it shows meanwhile), a folder kept as the one to
    /// open next time.
    fn show(&mut self, s: &Session, to: CloudScreen, acts: &mut Vec<Action>) {
        if view_of(&to.of) != view_of(&self.here.of) {
            // The recent files by name are no longer the recent files.
            self.sort = None;
        }
        self.here = to;
        (self.restore, self.reveal) = (RESTORE, false);
        (self.anchor, self.error, self.asked, self.search_again) = (None, None, None, false);
        // A second click right after is for what was there before.
        self.moved = true;
        // What was typed on it goes at once.
        self.typed_at = f64::NEG_INFINITY;
        if let Place::Folder(path) = &self.here.of {
            acts.push(Action::Run("cloud.folder", json!({"account": self.account, "path": path})));
        }
        self.read(s, acts);
    }

    /// Go to `to`, and to what is there on the file `on`; Back comes back here.
    fn go(&mut self, s: &Session, to: Place, on: Option<String>, acts: &mut Vec<Action>) {
        if self.here.of != to || !self.here.query.is_empty() {
            if self.before.len() >= BACK_MAX {
                self.before.remove(0);
            }
            self.before.push(self.here.clone());
        }
        let reveal = on.is_some();
        self.show(s, CloudScreen { of: to, on, ..CloudScreen::default() }, acts);
        self.reveal = reveal;
    }

    fn back(&mut self, s: &Session, acts: &mut Vec<Action>) {
        if let Some(before) = self.before.pop() {
            self.show(s, before, acts);
        }
    }

    /// Up to the folder that holds the one on screen.
    fn up(&mut self, s: &Session, acts: &mut Vec<Action>) {
        if let Place::Folder(path) = &self.here.of
            && path != "/"
        {
            let (to, from) = (Place::Folder(parent(path)), path.clone());
            self.go(s, to, Some(from), acts);
        }
    }

    /// Show another account's files, the ones picked let go.
    fn change_account(&mut self, s: &Session, account: String, acts: &mut Vec<Action>) {
        self.leaving = None;
        self.picked.clear();
        self.before.clear();
        self.account = account;
        let to = CloudScreen {
            of: place_of(s, &self.account, view_of(&self.here.of)),
            query: std::mem::take(&mut self.here.query),
            ..CloudScreen::default()
        };
        self.show(s, to, acts);
        self.keep_picked(acts);
    }

    /// The engine keeps what is known of the files picked: their size and rights are still known
    /// when they are attached.
    fn keep_picked(&self, acts: &mut Vec<Action>) {
        acts.push(Action::Run("cloud.pick", json!({"account": self.account, "paths": self.paths()})));
    }

    fn paths(&self) -> Vec<&str> {
        self.picked.iter().map(|e| e.path.as_str()).collect()
    }

    pub(super) fn is_picked(&self, path: &str) -> bool {
        self.picked.iter().any(|e| e.path == path)
    }

    /// Pick the file `e`, or let it go. Folders are never picked.
    pub(super) fn toggle(&mut self, e: &CloudEntry) {
        self.anchor = Some(e.path.clone());
        match self.picked.iter().position(|p| p.path == e.path) {
            Some(at) => {
                self.picked.remove(at);
                self.error = None;
            }
            None => self.add(e),
        }
    }

    /// Pick the file `e` too, unless as many as go at once are picked.
    pub(super) fn add(&mut self, e: &CloudEntry) {
        if e.folder || self.is_picked(&e.path) {
            return;
        }
        if self.picked.len() >= PATHS_MAX {
            self.error = Some(tf!("At most {n} files are attached at once.", n = PATHS_MAX));
            return;
        }
        self.error = None;
        self.picked.push(e.clone());
    }

    /// The files picked are to be attached: how is asked, when there is a choice.
    fn attach(&mut self, s: &Session, acts: &mut Vec<Action>) {
        if self.picked.is_empty() {
            return;
        }
        self.error = None;
        if s.cloud_policy(&self.account).is_some_and(|p| p.allowed) {
            // The link first, unless a file picked can't be shared by one.
            self.as_link = self.why_no_link(s).is_none();
            self.step = CloudStep::Question;
        } else {
            self.submit(false, None, acts);
        }
    }

    /// Back to the files from how they go, as they were left.
    fn browse_again(&mut self) {
        self.step = CloudStep::Browse;
        self.rights = RightsForm::default();
        self.error = None;
        // The keyboard where it was: on a file, or in the search.
        (self.restore, self.to_list) = (RESTORE, self.here.on.is_some());
    }

    /// Whether the files picked can only go as copies for being too many, on a server that allows
    /// links.
    pub(super) fn too_many_links(&self, s: &Session) -> bool {
        let links = s.all_composes().find(|c| c.id == self.compose).map_or(0, |c| c.links.len());
        s.cloud_policy(&self.account).is_some_and(|p| p.allowed) && links.saturating_add(self.picked.len()) > MAX_LINKS
    }

    /// Why the files picked can't go as links, in words.
    fn why_no_link(&self, s: &Session) -> Option<String> {
        if !self.picked.iter().all(|e| e.shareable) {
            Some(tl!("A file picked can't be shared by a link.").to_string())
        } else if self.too_many_links(s) {
            Some(tf!("A message holds at most {n} links.", n = MAX_LINKS))
        } else {
            None
        }
    }

    /// `compose.attachCloud` for the files picked, as links (with `rights`, the server's
    /// defaults without) or as copies.
    fn submit(&self, as_link: bool, rights: Option<&RightsForm>, acts: &mut Vec<Action>) {
        let mut p = json!({"account": self.account, "paths": self.paths(), "as": if as_link { "link" } else { "copy" }});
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

pub(super) fn draw_cloud(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if f.step == CloudStep::Browse {
        return browse::draw(ui, f, s, t, acts);
    }
    ui.set_width((ui.ctx().content_rect().width() - 80.0).clamp(300.0, 600.0));
    title(ui, t, "Attach from Nextcloud");
    let cancel = if f.step == CloudStep::Question {
        question(ui, f, s, t, acts)
    } else {
        rights::rights_fields(ui, &mut f.rights, t);
        error_line(ui, t, f.error.as_deref());
        let problem = f.rights.problem();
        let (ok, cancel) = buttons(ui, t, "OK", problem.is_none());
        if ok {
            f.submit(true, Some(&f.rights), acts);
        }
        cancel
    };
    // Cancel and Escape go back to the files, the ones picked still there: only the window's own
    // Cancel lets go of them.
    let escape = !egui::Popup::is_any_open(ui.ctx()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if cancel || escape {
        f.browse_again();
    }
    true
}

fn error_line(ui: &mut Ui, t: &Tokens, e: Option<&str>) {
    if let Some(e) = e {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e).color(t.danger).small()).wrap());
    }
}

/// How the files picked go: a link (offered first) or a copy, each greyed with its reason when
/// it can't be; whether it was cancelled.
fn question(ui: &mut Ui, f: &mut CloudForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    let what = match f.picked.as_slice() {
        [one] => tf!("How do you want to attach {name}?", name = shown(&one.name)),
        all => tf!("How do you want to attach these {n} files?", n = all.len()),
    };
    ui.add(egui::Label::new(RichText::new(what).color(t.text)).wrap());
    ui.add_space(8.0);
    let no_link = f.why_no_link(s);
    let total = f.picked.iter().filter_map(|e| e.size).fold(0u64, u64::saturating_add);
    let max = u64::try_from(quatrelle_engine::ATTACH_MAX).unwrap_or(u64::MAX);
    let used = s.all_composes().find(|c| c.id == f.compose).map_or(0, Compose::estimated_size);
    let can_copy = total <= max.saturating_sub(used);
    ui.add_enabled_ui(no_link.is_none(), |ui| ui.radio_value(&mut f.as_link, true, tl!("Share a link — the file stays on your Nextcloud")));
    if let Some(why) = &no_link {
        ui.label(RichText::new(why).color(t.dim).small());
    }
    ui.add_enabled_ui(can_copy, |ui| ui.radio_value(&mut f.as_link, false, tl!("Attach a copy")));
    if !can_copy {
        let why = tf!("A copy would take the message over {size}.", size = widgets::size_text(max));
        ui.label(RichText::new(why).color(t.dim).small());
    }
    error_line(ui, t, f.error.as_deref());
    let ready = if f.as_link { no_link.is_none() } else { can_copy };
    // The third click of a fast hand is still for the file whose second one attached it.
    let third = ui.input(|i| i.pointer.button_triple_clicked(egui::PointerButton::Primary));
    let (ok, cancel) = buttons(ui, t, "OK", ready);
    if ok && !third {
        f.error = None;
        let policy = s.cloud_policy(&f.account).cloned().unwrap_or_default();
        if f.as_link && (policy.password_enforced || policy.password_asked) {
            // The password, and the rest of the rights, before the links are made.
            f.rights = RightsForm::for_new(s, &f.account, f.picked.iter().all(|e| e.writable));
            f.step = CloudStep::Rights;
        } else {
            f.submit(f.as_link, None, acts);
        }
    }
    cancel && !third
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, folder: bool) -> CloudEntry {
        CloudEntry { path: path.into(), name: path.trim_start_matches('/').into(), folder, shareable: true, ..CloudEntry::default() }
    }

    /// A file is picked then let go, a folder never is, and no more than go at once are.
    #[test]
    fn picking_files_skips_the_folders_and_stops_at_fifty() {
        let mut f = CloudForm::default();
        f.toggle(&entry("/A", true));
        assert!(f.picked.is_empty(), "a folder isn't picked");
        f.toggle(&entry("/b", false));
        f.toggle(&entry("/c", false));
        f.add(&entry("/c", false));
        assert_eq!(f.paths(), ["/b", "/c"], "once");
        f.toggle(&entry("/b", false));
        assert_eq!(f.paths(), ["/c"]);
        for i in 0..60 {
            f.add(&entry(&format!("/f{i}"), false));
        }
        assert_eq!(f.picked.len(), PATHS_MAX);
        assert!(f.error.as_ref().is_some_and(|e| e.contains("50")), "said");
        f.toggle(&entry("/c", false));
        assert!(f.error.is_none(), "room again");
    }

    #[test]
    fn the_parent_of_a_folder() {
        assert_eq!(parent("/"), "/");
        assert_eq!(parent("/A"), "/");
        assert_eq!(parent("/A/B"), "/A");
        assert_eq!(parent("/A/B/"), "/A");
    }

    #[test]
    fn what_is_typed_never_shows_in_debug() {
        let f = CloudForm { here: CloudScreen { query: "salary".into(), ..CloudScreen::default() }, ..CloudForm::default() };
        assert!(!format!("{f:?}").contains("salary"));
    }
}
