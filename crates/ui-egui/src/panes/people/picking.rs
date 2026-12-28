// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The contacts picked in People: one by a click, several with Ctrl or Shift (to make a contact
//! group of them), and a contact's right-click menu, the same in every layout.

use std::collections::BTreeSet;

use egui::{Response, Ui};
use quatrelle_engine::model::pim::is_local_book;
use quatrelle_engine::{BookServer, GROUPS_BOOK, Person, Session, is_contact_ref};
use serde_json::{Value, json};

use super::{all_books, book_label, favorite_menu};
use crate::{Action, Dialog, UiState};

/// A contact command's parameters: `more`, and the contact `who` names ([`Person::who`]).
pub(crate) fn about(who: &str, mut more: Value) -> Value {
    if let Some(more) = more.as_object_mut() {
        more.insert(if is_contact_ref(who) { "ref" } else { "uid" }.into(), json!(who));
    }
    more
}

/// The contacts picked beside [`UiState::person`], each by what names it alone ([`Person::who`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Picked {
    /// The person they were picked with: another one shown since, and they're no longer.
    with: String,
    also: BTreeSet<String>,
}

impl Picked {
    /// The contact `was` named goes by `now`: it moved to another address book.
    pub(crate) fn follow(&mut self, was: &str, now: &str) {
        if self.with == was {
            self.with = now.to_string();
        }
        if self.also.remove(was) {
            self.also.insert(now.to_string());
        }
    }
}

/// Whether the contact `uid` is picked, the one shown or with it.
pub(crate) fn is_picked(st: &UiState, uid: &str) -> bool {
    st.person.as_deref().is_some_and(|p| p == uid || p == st.people_picked.with && st.people_picked.also.contains(uid))
}

/// Every contact picked, in the order of `people`.
pub(crate) fn picked(st: &UiState, people: &[Person]) -> Vec<String> {
    people.iter().map(|p| &p.who).filter(|u| is_picked(st, u)).cloned().collect()
}

/// `uids` picked together, the first shown.
pub(crate) fn pick_all(st: &mut UiState, uids: &[String]) {
    st.person = uids.first().cloned();
    st.people_picked = Picked { with: st.person.clone().unwrap_or_default(), also: uids.iter().skip(1).cloned().collect() };
}

/// A heading of the List view (a category, a company): a click picks everyone `under` it, as
/// Outlook's; a right-click offers what's done with them.
pub(super) fn heading(s: &Session, st: &mut UiState, resp: &Response, under: impl Fn() -> Vec<String>, acts: &mut Vec<Action>) {
    if resp.clicked() || resp.secondary_clicked() {
        pick_all(st, &under());
    }
    resp.context_menu(|ui| {
        if ui.button(tl!("New contact group…")).clicked() {
            acts.push(Action::Dialog(Dialog::new_group(s, &under())));
            ui.close();
        }
        if !cfg!(target_arch = "wasm32") && ui.button(tl!("Mail merge…")).clicked() {
            acts.extend(merge_to(s, &under(), false));
            ui.close();
        }
    });
}

/// A click on `uid`, one of `rows` as they're listed: alone, with Ctrl in or out of those picked,
/// with Shift all those up to it.
fn pick(st: &mut UiState, rows: &[&str], uid: &str, held: egui::Modifiers) {
    let shown = st.person.clone().filter(|p| rows.contains(&p.as_str()));
    let Some(shown) = shown.filter(|_| held.command || held.shift) else {
        st.person = Some(uid.to_string());
        st.people_picked = Picked::default();
        return;
    };
    if st.people_picked.with != shown {
        st.people_picked = Picked { with: shown.clone(), also: BTreeSet::new() };
    }
    let also = &mut st.people_picked.also;
    if held.shift {
        if !held.command {
            also.clear();
        }
        let at = |u: &str| rows.iter().position(|r| *r == u);
        if let (Some(a), Some(b)) = (at(&shown), at(uid)) {
            also.extend(rows.iter().take(a.max(b).saturating_add(1)).skip(a.min(b)).map(|u| u.to_string()));
        }
    } else if uid == shown {
        // The one shown let go: another of those picked takes its place.
        also.remove(uid);
        if let Some(next) = also.pop_first() {
            st.people_picked.with.clone_from(&next);
            st.person = Some(next);
        }
    } else if !also.remove(uid) {
        also.insert(uid.to_string());
    }
}

/// What a contact's row or card does with the pointer: picked by a click, opened by two, its menu
/// by a right-click (which picks it, unless it's one of those picked). `rows`: the contacts as
/// they're listed.
pub(super) fn row(ui: &Ui, s: &Session, st: &mut UiState, resp: &Response, rows: &[&str], p: &Person, acts: &mut Vec<Action>) {
    let uid = p.who.as_str();
    if resp.clicked() {
        pick(st, rows, uid, ui.input(|i| i.modifiers));
    }
    // Someone only read opens as their card in a window of its own, as Outlook's.
    if resp.double_clicked() {
        match s.person_read_only(uid) {
            true => acts.push(Action::PersonWindow { uid: uid.to_string(), people: false }),
            false => acts.push(Action::Dialog(Dialog::edit_contact(uid, &p.card))),
        }
    }
    if resp.secondary_clicked() && !is_picked(st, uid) {
        pick(st, rows, uid, egui::Modifiers::NONE);
    }
    resp.context_menu(|ui| menu(ui, s, st, rows, p, acts));
}

fn menu(ui: &mut Ui, s: &Session, st: &UiState, rows: &[&str], p: &Person, acts: &mut Vec<Action>) {
    // In the order listed, one listed twice (under two categories) once.
    let mut seen = BTreeSet::new();
    let uids: Vec<String> = rows.iter().filter(|u| is_picked(st, u) && seen.insert(**u)).map(|u| u.to_string()).collect();
    if ui.button(tl!("New contact group…")).clicked() {
        acts.push(Action::Dialog(Dialog::new_group(s, &uids)));
        ui.close();
    }
    if !cfg!(target_arch = "wasm32") && (uids.len() > 1 || p.card.is_group()) && ui.button(tl!("Mail merge…")).clicked() {
        acts.extend(merge_to(s, &uids, false));
        ui.close();
    }
    if uids.len() > 1 {
        return;
    }
    let targets = copy_targets(s, &p.who);
    if !targets.is_empty() {
        ui.menu_button(tl!("Copy to"), |ui| copy_items(ui, &p.who, &targets, acts));
    }
    if let Some(e) = p.card.emails.first() {
        favorite_menu(ui, s, &e.value, acts);
    }
}

/// A mail merge to these contacts (`shown`: everyone shown, which is said), written where new mail
/// is.
fn merge_to(s: &Session, uids: &[String], shown: bool) -> Vec<Action> {
    let mut acts = vec![Action::Run("compose.merge", json!({"contacts": uids, "shown": shown}))];
    if !s.prefs.new_mail_window {
        acts.push(Action::Run("view.module", json!({"name": "mail"})));
    }
    acts
}

/// The ribbon's Mail merge: to the contacts picked, when there are several or a contact group;
/// else to everyone shown, which is said.
pub(crate) fn mail_merge(s: &Session, st: &UiState) -> Vec<Action> {
    let shown = super::shown(s, st);
    let uids = picked(st, &shown);
    let group = |uid: &String| s.person_ref(uid).is_some_and(|p| p.card.is_group());
    if uids.len() > 1 || uids.first().is_some_and(group) {
        return merge_to(s, &uids, false);
    }
    merge_to(s, &shown.iter().map(|p| p.card.uid.clone()).collect::<Vec<_>>(), true)
}

/// The window of a new contact group: of the contacts picked when there are several.
pub(crate) fn new_group(s: &Session, st: &UiState) -> Action {
    let uids = picked(st, &super::shown(s, st));
    Action::Dialog(Dialog::new_group(s, if uids.len() > 1 { &uids } else { &[] }))
}

/// The address books the contact group `uid` can be copied to (none for anyone else): every one
/// that's written, but its own; its account, the book, its name.
pub(crate) fn copy_targets(s: &Session, uid: &str) -> Vec<(String, String, String)> {
    let Some(p) = s.person_ref(uid).filter(|p| p.card.is_group()) else { return Vec::new() };
    let all = all_books(s);
    let accounts = all.iter().map(|(a, _, _)| a).collect::<BTreeSet<_>>().len();
    all.iter()
        .filter(|(a, b, _)| !b.read_only && !(a == p.account && b.id == p.book))
        // Microsoft 365 takes none: that account's are on this computer.
        .filter(|(a, b, _)| b.id == GROUPS_BOOK || is_local_book(&b.id) || s.book_server(a) != Some(BookServer::Microsoft365))
        .map(|(a, b, email)| (a.clone(), b.id.clone(), book_label(b, email, accounts)))
        .collect()
}

/// A menu of the books to copy a contact group to.
pub(crate) fn copy_items(ui: &mut Ui, uid: &str, targets: &[(String, String, String)], acts: &mut Vec<Action>) {
    for (account, book, name) in targets {
        if ui.button(name.as_str()).clicked() {
            acts.push(Action::Run("group.copy", about(uid, json!({"account": account, "book": book}))));
            ui.close();
        }
    }
}
