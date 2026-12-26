// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: IMAP folders, as Outlook's: the server's folders, each with a box saying whether it's
//! shown here: ticked, it's subscribed to; not, no longer. What's changed is sent with OK, and the window closes once the server took it.

use std::collections::{BTreeMap, HashSet};

use quatrelle_engine::model::addr::subscriptions::{ServerFolder, boxes as boxes_of};
use quatrelle_engine::model::{AccountConfig, FolderRole, utf7};

use super::*;

const ROW: f32 = 24.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SubscriptionsForm {
    pub account: String,
    /// The boxes changed since the server's answer.
    pub changed: BTreeMap<String, bool>,
    /// Only the subscribed folders shown, when changed.
    pub only: Option<bool>,
    pub find: String,
    /// The answer the boxes are from.
    taken: Option<u64>,
    /// OK was pressed: closed once the server took it all.
    sent: bool,
    pub error: Option<String>,
    lines: Lines,
}

/// Opens the window and asks the server for its folders.
pub(crate) fn open_subscriptions(account: &str, acts: &mut Vec<Action>) {
    acts.push(Action::Run("folder.subscriptions", json!({"account": account})));
    acts.push(Action::Dialog(Dialog::Subscriptions(Box::new(SubscriptionsForm { account: account.to_string(), ..Default::default() }))));
}

/// A folder by its place on the server, in readable names.
fn shown(f: &ServerFolder) -> String {
    let name = |p: &str| if p.eq_ignore_ascii_case("INBOX") { tl!("Inbox").to_string() } else { utf7::decode(p) };
    match f.delimiter {
        Some(d) => f.path.split(d).map(name).collect::<Vec<_>>().join(" › "),
        None => name(&f.path),
    }
}

/// What the window draws, worked out when the answer or a box changes: a server may list thousands
/// of folders, and a frame only draws a few.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Lines {
    /// The answer they're from, and what was looked for.
    of: Option<(u64, String)>,
    /// The folders found, in the order of their names, by their places in the answer.
    rows: Vec<(String, usize)>,
    /// For each folder of the answer, whether it's shown here with the boxes as they are.
    shown: Vec<bool>,
    /// How many the box for the subscribed ones alone hides; `None` when the server says none is
    /// subscribed to, so that it hides none.
    hides: Option<usize>,
}

/// The folders with `find` in their names, in the order of their names.
fn listed(folders: &[ServerFolder], find: &str) -> Vec<(String, usize)> {
    #[cfg(test)]
    LISTED.with(|n| n.set(n.get() + 1));
    let find = find.trim().to_lowercase();
    let mut out: Vec<(String, usize)> = folders.iter().enumerate().map(|(i, f)| (shown(f), i)).collect();
    out.retain(|(name, _)| find.is_empty() || name.to_lowercase().contains(&find));
    out.sort_by_cached_key(|(name, _)| name.to_lowercase());
    out
}

// How many times the folders were listed, for the tests.
#[cfg(test)]
thread_local!(pub(crate) static LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

impl SubscriptionsForm {
    /// Works out which folders are shown with the boxes as they are, and how many the last hides.
    fn work_out(&mut self, folders: &[ServerFolder], config: &AccountConfig) {
        let after: Vec<ServerFolder> =
            folders.iter().map(|f| ServerFolder { subscribed: self.changed.get(&f.path).copied().unwrap_or(f.subscribed), ..f.clone() }).collect();
        let mut hidden: HashSet<&str> = config.hidden_folders.iter().map(String::as_str).collect();
        for (path, on) in &self.changed {
            if *on {
                hidden.remove(path.as_str())
            } else {
                hidden.insert(path.as_str())
            };
        }
        let count = |only| boxes_of(&after, &hidden, only).into_iter().filter(|on| *on).count();
        self.lines.hides = after.iter().any(|f| f.subscribed).then(|| count(false).saturating_sub(count(true)));
        self.lines.shown = boxes_of(&after, &hidden, self.only.unwrap_or(config.subscribed_only));
    }

    /// A folder's box ticked or not: sent only where what's shown isn't that already.
    fn tick(&mut self, at: usize, on: bool, folders: &[ServerFolder], config: &AccountConfig) {
        let Some(folder) = folders.get(at) else { return };
        self.changed.remove(&folder.path);
        self.work_out(folders, config);
        if self.lines.shown.get(at) != Some(&on) {
            self.changed.insert(folder.path.clone(), on);
            self.work_out(folders, config);
        }
    }
}

pub(crate) fn draw_subscriptions(ui: &mut Ui, f: &mut SubscriptionsForm, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(480.0_f32.min(ui.ctx().content_rect().width() - 48.0));
    title(ui, t, "IMAP folders");
    let config = s.account(&f.account).map(|a| &a.config);
    ui.label(RichText::new(config.map_or("", |c| c.email.as_str())).color(t.dim));
    ui.label(
        RichText::new(tl!("A folder you unsubscribe from is no longer shown here nor kept on this computer. It stays on the server, with its mail."))
            .color(t.dim),
    );
    ui.add_space(6.0);
    let close = |acts: &mut Vec<Action>| acts.push(Action::Run("folder.closeSubscriptions", json!({})));
    let view = s.subscriptions.as_ref().filter(|v| v.account == f.account);
    let loading = view.is_some_and(|v| v.loading);
    if let Some(v) = view.filter(|v| !v.loading && f.taken != Some(v.revision)) {
        // The server took it all: done. Otherwise its boxes, as they are now.
        if f.sent && v.error.is_none() {
            close(acts);
            return false;
        }
        (f.taken, f.sent) = (Some(v.revision), false);
        f.changed.clear();
        f.only = None;
        f.lines = Lines::default();
    }
    if let Some(e) = view.and_then(|v| v.error.as_ref()).or(f.error.as_ref()) {
        ui.label(RichText::new(crate::i18n::error(e)).color(t.danger));
        ui.add_space(4.0);
    }
    if loading {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(RichText::new(tl!("Asking the server…")).color(t.dim));
        });
    }
    if let (Some(config), Some((revision, folders))) = (config, view.and_then(|v| Some((v.revision, v.folders.as_deref()?)))) {
        ui.add_enabled_ui(!loading, |ui| boxes(ui, f, (revision, folders), config, t));
        ui.add_space(6.0);
        let now = config.subscribed_only;
        let mut only = f.only.unwrap_or(now);
        let r = ui.add_enabled(!loading, egui::Checkbox::new(&mut only, tl!("Show only the subscribed folders")));
        if r.changed() {
            f.only = (only != now).then_some(only);
            f.work_out(folders, config);
        }
        // What it does, before it's ticked: under it, not in a tip.
        ui.indent("imap-folders-only", |ui| {
            let says = match f.lines.hides {
                Some(n) => tf!("Folders this hides, and lets go of on this computer: {n}", n = n),
                None => tl!("The server says no folder is subscribed to: this hides none.").to_string(),
            };
            ui.label(RichText::new(tl!("Without this, a folder unsubscribed from elsewhere is still shown here")).color(t.dim).small());
            ui.label(RichText::new(says).color(if f.lines.hides.is_some_and(|n| n > 0) { t.text } else { t.dim }).small());
        });
    }
    let changes = !loading && (!f.changed.is_empty() || f.only.is_some());
    ui.add_space(10.0);
    button_row(ui, |ui| {
        let cancel = ui.button(tl!("Cancel")).clicked();
        let ok = ui.add_enabled(!loading, egui::Button::new(tl!("OK"))).clicked() || (!loading && enter(ui));
        if ok && changes {
            let of = |on: bool| f.changed.iter().filter(|(_, v)| **v == on).map(|(p, _)| p.clone()).collect::<Vec<_>>();
            (f.sent, f.error) = (true, None);
            acts.push(Action::Run(
                "folder.setSubscriptions",
                json!({"account": f.account, "subscribe": of(true), "unsubscribe": of(false), "only": f.only}),
            ));
            return true;
        }
        if cancel || ok {
            close(acts);
        }
        !(cancel || ok)
    })
}

/// The box to find a folder by its name, and the folders of the answer `revision`, each with its own.
fn boxes(ui: &mut Ui, f: &mut SubscriptionsForm, (revision, folders): (u64, &[ServerFolder]), config: &AccountConfig, t: &Tokens) {
    ui.add(egui::TextEdit::singleline(&mut f.find).hint_text(tl!("Find a folder")).desired_width(f32::INFINITY));
    ui.add_space(4.0);
    if f.lines.of.as_ref().is_none_or(|(r, find)| *r != revision || *find != f.find) {
        f.lines.rows = listed(folders, &f.find);
        f.lines.of = Some((revision, f.find.clone()));
        f.work_out(folders, config);
    }
    if f.lines.rows.is_empty() {
        ui.label(RichText::new(tl!("No folders.")).color(t.dim));
        return;
    }
    let mut ticked = None;
    // Only the rows on screen are drawn: a server may list thousands.
    let rows = f.lines.rows.len();
    egui::ScrollArea::vertical().id_salt("imap-folders").max_height(320.0).auto_shrink([false, true]).show_rows(ui, ROW, rows, |ui, range| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        for (name, at) in f.lines.rows.get(range).unwrap_or_default() {
            let fixed = folders.get(*at).is_none_or(|x| x.role != FolderRole::Other);
            let mut on = f.lines.shown.get(*at).copied().unwrap_or(fixed);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let r = ui.add_enabled(!fixed, egui::Checkbox::new(&mut on, name.as_str()));
                let r = r.on_disabled_hover_text(tl!("This account's mail is filed there: it's always shown"));
                if r.changed() {
                    ticked = Some((*at, on));
                }
            });
        }
    });
    if let Some((at, on)) = ticked {
        f.tick(at, on, folders, config);
    }
}
