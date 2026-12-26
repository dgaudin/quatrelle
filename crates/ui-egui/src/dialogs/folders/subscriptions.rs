// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dialogs: IMAP folders, as Outlook's: the server's folders, each with a box saying whether it's
//! subscribed to. What's changed is sent with OK, and the window closes once the server took it.

use std::collections::BTreeMap;

use quatrelle_engine::SubscriptionsView;
use quatrelle_engine::model::addr::subscriptions::ServerFolder;
use quatrelle_engine::model::{FolderRole, utf7};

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

/// The folders with `find` in their names, in the order of their names.
fn listed<'a>(v: &'a SubscriptionsView, find: &str) -> Vec<(String, &'a ServerFolder)> {
    let find = find.trim().to_lowercase();
    let mut out: Vec<(String, &ServerFolder)> = v.folders.iter().flatten().map(|f| (shown(f), f)).collect();
    out.retain(|(name, _)| find.is_empty() || name.to_lowercase().contains(&find));
    out.sort_by_cached_key(|(name, _)| name.to_lowercase());
    out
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
    if let Some(v) = view.filter(|v| v.folders.is_some()) {
        ui.add_enabled_ui(!loading, |ui| boxes(ui, f, v, t));
        ui.add_space(6.0);
        let now = config.is_some_and(|c| c.subscribed_only);
        let mut only = f.only.unwrap_or(now);
        let r = ui.add_enabled(!loading, egui::Checkbox::new(&mut only, tl!("Show only the subscribed folders")));
        if r.on_hover_text(tl!("Without this, a folder unsubscribed from elsewhere is still shown here")).changed() {
            f.only = (only != now).then_some(only);
        }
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

/// The box to find a folder by its name, and the folders, each with its own.
fn boxes(ui: &mut Ui, f: &mut SubscriptionsForm, v: &SubscriptionsView, t: &Tokens) {
    ui.add(egui::TextEdit::singleline(&mut f.find).hint_text(tl!("Find a folder")).desired_width(f32::INFINITY));
    ui.add_space(4.0);
    let rows = listed(v, &f.find);
    if rows.is_empty() {
        ui.label(RichText::new(tl!("No folders.")).color(t.dim));
        return;
    }
    // Only the rows on screen are drawn: a server may list thousands.
    egui::ScrollArea::vertical().id_salt("imap-folders").max_height(320.0).auto_shrink([false, true]).show_rows(ui, ROW, rows.len(), |ui, range| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        for (name, folder) in rows.get(range).unwrap_or_default() {
            let fixed = folder.role != FolderRole::Other;
            let mut on = fixed || f.changed.get(&folder.path).copied().unwrap_or(folder.subscribed);
            ui.allocate_ui_with_layout(vec2(ui.available_width(), ROW), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let r = ui.add_enabled(!fixed, egui::Checkbox::new(&mut on, name.as_str()));
                let r = r.on_disabled_hover_text(tl!("This account's mail is filed there: it's always shown"));
                if r.changed() {
                    if on == folder.subscribed {
                        f.changed.remove(&folder.path);
                    } else {
                        f.changed.insert(folder.path.clone(), on);
                    }
                }
            });
        }
    });
}
