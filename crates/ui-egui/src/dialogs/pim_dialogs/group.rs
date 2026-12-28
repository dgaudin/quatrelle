// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact group's window: its name, its members (each taken out by its button), the contacts
//! field for those to add, its note, and the address book a new one goes in. What's sent on Save
//! is what changed alone, so that a member that can't be read here, or put in elsewhere
//! meanwhile, stays. The names still to check and the groups added are settled first
//! (`app/sending.rs`, `dialog_ok`): a group goes in as its people.

use std::collections::HashSet;

use quatrelle_engine::model::EmailAddress;
use quatrelle_engine::model::addr::{format_field, group_ref, parse_group_ref};
use quatrelle_engine::model::pim::is_local_book;
use quatrelle_engine::model::vcard::{Card, plain_address};
use quatrelle_engine::model::{Addressee, AddresseeKind};
use quatrelle_engine::{BookServer, GROUPS_BOOK, GroupPeople, GroupRow, MAX_GROUP_NAME, MAX_GROUP_NOTE};

use super::super::names::{self, AddressSearch};
use super::super::people_field::{DIALOG_WINDOWS, PeopleFields, accepts_of, dialog_field};
use super::*;

/// The field of the people to add (dialog window 0's).
pub(crate) const GROUP_FIELD: &str = "group-members";

/// A member's line's height, and how tall the members' list grows before it scrolls.
const ROW: f32 = 26.0;
const LIST_H: f32 = 208.0;

/// Where a new group can go: the account, its book (none: where the engine puts its groups).
type Place = (String, Option<String>);

/// A contact group being made or changed.
#[derive(Clone, Debug, Default)]
pub struct GroupForm {
    /// What names the group's card, and no other; none: a new one.
    pub uid: Option<String>,
    pub name: String,
    pub note: String,
    /// The text of the contacts field: who to add.
    pub add: String,
    /// A new group's place (chosen as the window first draws).
    pub place: Option<Place>,
    pub error: Option<String>,
    /// The name and the note as the card last had them: only what differs is written.
    name_was: String,
    note_was: String,
    /// The members taken out, by their key.
    removed: HashSet<String>,
    /// The members known, those of `rows` still in, and the address books' revision they're of.
    known: GroupPeople,
    shown: Vec<usize>,
    read_at: Option<u64>,
    /// The address book shown to pick people from.
    book: bool,
    search: AddressSearch,
}

impl GroupForm {
    pub fn edit(who: &str, c: &Card) -> GroupForm {
        let name = quatrelle_engine::model::pim::plain_name(&c.display());
        GroupForm { uid: Some(who.to_string()), name_was: name.clone(), name, note: c.note.clone(), note_was: c.note.clone(), ..Default::default() }
    }

    /// A new group of `people` (contacts selected), saying who has no address to be in it by.
    pub fn of(s: &Session, uids: &[String]) -> GroupForm {
        let (mut members, mut without) = (Vec::new(), Vec::new());
        for (who, p) in uids.iter().filter_map(|u| Some((u, s.person_ref(u)?))) {
            let name = quatrelle_engine::model::pim::plain_name(&p.card.display());
            let address = match s.kept_group(who) {
                Some(g) => Some(group_ref(&g.who.item_id)),
                None => p.card.emails.iter().map(|e| e.value.trim()).find(|e| plain_address(e)).map(str::to_string),
            };
            match address {
                Some(a) => members.push(EmailAddress::new(name, a)),
                None => without.push(name),
            }
        }
        let error = (!without.is_empty()).then(|| tf!("Without an address, not added: {names}", names = few(&without)));
        GroupForm { add: format_field(&members), error, ..Default::default() }
    }

    /// The account whose people are offered first.
    pub(crate) fn account(&self, s: &Session) -> Option<String> {
        match &self.uid {
            Some(uid) => s.person_ref(uid).map(|p| p.account.to_string()),
            None => self.place.as_ref().map(|(a, _)| a.clone()),
        }
    }

    /// Before each frame: the members read again when the address books changed (or while its
    /// server is being asked), a name or a note changed elsewhere taken unless changed here too.
    pub(crate) fn refresh(&mut self, s: &mut Session) {
        if self.book {
            self.search.refresh(s);
        }
        let Some(uid) = self.uid.clone() else {
            if self.place.is_none() {
                self.place = first_place(s);
            }
            return;
        };
        let waiting = self.known.loading || self.known.failed.is_some();
        if self.read_at == Some(s.pim_revision) && !waiting {
            return;
        }
        self.read_at = Some(s.pim_revision);
        if let Some(c) = s.person_ref(&uid).map(|p| p.card) {
            let name = quatrelle_engine::model::pim::plain_name(&c.display());
            for (typed, was, now) in [(&mut self.name, &mut self.name_was, &name), (&mut self.note, &mut self.note_was, &c.note)] {
                if typed == was && was != now {
                    typed.clone_from(now);
                    was.clone_from(now);
                }
            }
        }
        if let Ok(known) = s.group_people(&uid) {
            self.known = known;
            self.list();
            // Every member is on screen: a message to the group needn't stop to show them.
            if let Some(shown) = self.everyone(&[]) {
                s.group_shown_with(&uid, &shown);
            }
        }
    }

    /// The address of each member still in and of `added`, when the window lists everyone it goes
    /// to: not with one it can't list, nor with a group inside, whose people it doesn't show.
    pub(crate) fn everyone(&self, added: &[Addressee]) -> Option<Vec<String>> {
        let k = &self.known;
        let hides = |r: &GroupRow| r.group || (r.name.trim().is_empty() && r.address.trim().is_empty());
        if k.loading || k.failed.is_some() || k.more || k.hidden > 0 || k.rows.iter().any(hides) {
            return None;
        }
        let here = self.shown.iter().filter_map(|&i| k.rows.get(i)).map(|r| r.address.trim().to_string());
        Some(here.chain(added.iter().map(|a| a.address.trim().to_string())).filter(|a| !a.is_empty()).collect())
    }

    /// The members still in, worked out when they or those taken out change.
    fn list(&mut self) {
        let removed = &self.removed;
        self.shown = self.known.rows.iter().enumerate().filter(|(_, r)| r.key.is_empty() || !removed.contains(&r.key)).map(|(i, _)| i).collect();
    }

    /// Save: the command and its parameters, `people` those to add; or why not. A name or note
    /// changed elsewhere as well as here is said once, then written as it is here.
    pub(crate) fn command(&mut self, s: &Session, people: &[Addressee]) -> Result<(&'static str, Value), String> {
        let people: Vec<Value> = people.iter().map(|a| json!({"name": a.name, "email": a.address})).collect();
        let Some(uid) = &self.uid else {
            let mut p = json!({"name": self.name, "note": self.note, "members": people});
            if let Some((account, book)) = &self.place {
                p["account"] = json!(account);
                if let Some(book) = book {
                    p["book"] = json!(book);
                }
            }
            return Ok(("group.create", p));
        };
        let Some(c) = s.person_ref(uid).map(|p| p.card) else {
            return Err(tl!("It was deleted since you opened it. Copy what you need, then close it.").to_string());
        };
        let name = quatrelle_engine::model::pim::plain_name(&c.display());
        let theirs = |typed: &str, was: &str, now: &str| typed != was && was != now && typed != now;
        let changed = theirs(&self.name, &self.name_was, &name) || theirs(&self.note, &self.note_was, &c.note);
        let mut p = crate::people::picking::about(uid, json!({"add": people, "remove": self.removed.iter().collect::<Vec<_>>()}));
        if self.name != name && self.name != self.name_was {
            p["name"] = json!(self.name);
        }
        if self.note != c.note && self.note != self.note_was {
            p["note"] = json!(self.note);
        }
        if changed {
            self.name_was = if self.name == self.name_was { self.name.clone() } else { name };
            self.note_was = if self.note == self.note_was { self.note.clone() } else { c.note.clone() };
            return Err(tl!("It was changed since you opened it. Save again to keep what's here instead.").to_string());
        }
        Ok(("group.update", p))
    }
}

/// The first few of `names`, and how many more.
fn few(names: &[String]) -> String {
    let first = names.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(5) {
        0 => first,
        more => format!("{first} {}", tf!("and {n} more", n = widgets::count_text(more as u64))),
    }
}

/// The address books a new group can go in, each with its name.
fn places(s: &Session) -> Vec<(Place, String)> {
    let accounts = s.accounts.len();
    let mut out = Vec::new();
    for a in &s.accounts {
        let (id, email) = (&a.config.id, &a.config.email);
        let microsoft = s.book_server(id) == Some(BookServer::Microsoft365);
        // Its groups have a book of their own, made with the first.
        if microsoft {
            let b = quatrelle_engine::model::pim::BookInfo { id: GROUPS_BOOK.into(), ..Default::default() };
            out.push(((id.clone(), None), crate::people::book_label(&b, email, accounts)));
        }
        let books = s.pim.get(id).map(|p| p.books.as_slice()).unwrap_or_default();
        for b in books.iter().filter(|b| !b.read_only && b.id != GROUPS_BOOK && (!microsoft || is_local_book(&b.id))) {
            out.push(((id.clone(), Some(b.id.clone())), crate::people::book_label(b, email, accounts)));
        }
        if !out.iter().any(|((x, _), _)| x == id) {
            out.push(((id.clone(), None), crate::people::book_label(&Default::default(), email, accounts)));
        }
    }
    out
}

/// Where new contacts go, for a group: the current account's.
fn first_place(s: &Session) -> Option<Place> {
    let all = places(s);
    let here = s.current_account().map(|a| a.config.id.clone());
    let main = here.as_deref().and_then(|a| s.main_book(a)).map(|b| b.id.clone());
    let of = |p: &Place| Some(&p.0) == here.as_ref();
    let first = all.iter().find(|(p, _)| of(p) && p.1.is_some() && p.1 == main).or_else(|| all.iter().find(|(p, _)| of(p))).or(all.first());
    first.map(|(p, _)| p.clone())
}

/// The window; whether it stays open.
pub(crate) fn group(ui: &mut Ui, f: &mut GroupForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width((ui.ctx().content_rect().width() - 46.0).clamp(280.0, 560.0));
    crate::dialogs::title(ui, t, if f.uid.is_some() { "Contact group" } else { "New contact group" });
    let refused = f.uid.as_deref().and_then(|u| s.group_change_refused(u));
    if let Some(why) = refused {
        ui.add(egui::Label::new(RichText::new(crate::i18n::sentence(tl!(why))).color(t.dim)).wrap());
        ui.add_space(4.0);
    }
    let said = ui.label(RichText::new(tl!("Name")).color(t.dim).small()).id;
    let name = ui.add_enabled(refused.is_none(), egui::TextEdit::singleline(&mut f.name).char_limit(MAX_GROUP_NAME).desired_width(f32::INFINITY));
    let name = name.labelled_by(said);
    if ui.memory(|m| m.focused().is_none()) {
        name.request_focus();
    }
    ui.add_space(8.0);
    if f.uid.is_some() {
        members(ui, f, refused.is_none(), t);
        ui.add_space(8.0);
    }
    if refused.is_none() {
        to_add(ui, f, s, people, t, acts);
        ui.add_space(8.0);
    }
    let said = ui.label(RichText::new(tl!("Notes")).color(t.dim).small()).id;
    let note = egui::TextEdit::multiline(&mut f.note).char_limit(MAX_GROUP_NOTE).desired_rows(3).desired_width(f32::INFINITY);
    ui.add_enabled(refused.is_none(), note).labelled_by(said);
    place(ui, f, s, t);
    if let Some(e) = &f.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(e.as_str()).color(t.danger).small()).wrap());
    }
    let held = people.holding(DIALOG_WINDOWS);
    if held {
        ui.add_space(4.0);
        ui.label(RichText::new(tl!("Checking names…")).color(t.faint).small());
    }
    let (ok, cancel) = crate::dialogs::buttons(ui, t, "Save", !f.name.trim().is_empty() && !held && refused.is_none());
    if ok {
        f.error = None;
        acts.push(Action::DialogOk);
    }
    !cancel
}

/// The members it has: each with its address and a button that takes it out.
fn members(ui: &mut Ui, f: &mut GroupForm, editable: bool, t: &Tokens) {
    let n = f.shown.len().saturating_add(f.known.hidden);
    ui.horizontal(|ui| {
        ui.label(RichText::new(tf!("Members: {n}", n = widgets::count_text(n as u64))).font(theme::bold(13.0)).color(t.text));
        if f.known.loading {
            ui.add(egui::Spinner::new().size(14.0).color(t.faint));
        }
    });
    if let Some(e) = &f.known.failed {
        ui.add(egui::Label::new(RichText::new(tf!("This list couldn't be expanded: {error}", error = crate::i18n::error(e))).color(t.dim)).wrap());
    }
    let mut out = None;
    if !f.shown.is_empty() {
        egui::Frame::new().fill(t.surface).stroke(egui::Stroke::new(1.0, t.border)).corner_radius(6.0).inner_margin(Margin::same(4)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::ScrollArea::vertical().id_salt("group-members").max_height(LIST_H).auto_shrink([false, true]).show_rows(
                ui,
                ROW,
                f.shown.len(),
                |ui, range| {
                    for i in range {
                        if let Some(r) = f.shown.get(i).and_then(|&i| f.known.rows.get(i))
                            && member(ui, r, editable, t)
                        {
                            out = Some(r.key.clone());
                        }
                    }
                },
            );
        });
    }
    if let Some(key) = out {
        f.removed.insert(key);
        f.list();
    }
    // What the window can't list stays in the group: said, never dropped.
    let more = match f.known.hidden {
        0 if f.known.more => Some(tl!("and others, that stay in the group").to_string()),
        0 => None,
        n => Some(tf!("and {n} more, that stay in the group", n = widgets::count_text(n as u64))),
    };
    if let Some(more) = more {
        ui.label(RichText::new(more).color(t.dim).small());
    }
}

/// A member's line; whether it's taken out.
fn member(ui: &mut Ui, r: &GroupRow, editable: bool, t: &Tokens) -> bool {
    let (name, more) = match (r.name.trim(), r.address.trim()) {
        ("", "") => (tl!("A member that can't be read here"), ""),
        (name, "") if r.group => (name, tl!("Contact group")),
        (name, "") => (name, tl!("No address")),
        ("", address) => (address, ""),
        (name, address) if name == address => (name, ""),
        (name, address) => (name, address),
    };
    let (rect, line) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let said = if more.is_empty() { name.to_string() } else { format!("{name}, {more}") };
    line.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &said));
    if line.contains_pointer() {
        ui.painter().rect_filled(rect, 4.0, t.hover_row);
    }
    let icon = egui::Rect::from_center_size(rect.left_center() + vec2(14.0, 0.0), vec2(16.0, 16.0));
    icons::paint(ui.painter(), icon, if r.group { Icon::People } else { Icon::Person }, t.accent);
    let width = rect.width() - 28.0 - if editable { 32.0 } else { 6.0 };
    let half = if more.is_empty() { width } else { width * 0.5 };
    let mut at = rect.left_center() + vec2(28.0, 0.0);
    for (text, font, color, room) in [(name, theme::regular(13.5), t.text, half), (more, theme::regular(12.0), t.dim, width)] {
        let g = widgets::one_line(ui, text, font, color, room - (at.x - rect.left() - 28.0).max(0.0) * f32::from(u8::from(room == width)));
        let size = g.size();
        ui.painter().galley(at - vec2(0.0, size.y / 2.0), g, color);
        at.x += size.x + 10.0;
    }
    if !editable || r.key.is_empty() {
        return false;
    }
    let button = egui::Rect::from_center_size(rect.right_center() - vec2(16.0, 0.0), vec2(24.0, 22.0));
    let resp = ui.interact(button, ui.scope_id().with(("group-member-out", &r.key)), Sense::click());
    let label = tf!("Remove {name}", name = name);
    widgets::named(ui, &resp, &label, true, None);
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(button, 4.0, t.hover);
    }
    let color = if resp.hovered() || resp.has_focus() { t.danger } else { t.dim };
    icons::paint(ui.painter(), egui::Rect::from_center_size(button.center(), vec2(14.0, 14.0)), Icon::Close, color);
    resp.on_hover_text(label).clicked()
}

/// Who to add: the contacts field, and the address book to pick them in when it's shown.
fn to_add(ui: &mut Ui, f: &mut GroupForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tl!("Add members")).font(theme::bold(13.0)).color(t.text));
        ui.add_space(8.0);
        if widgets::small_toggle(ui, Icon::People, "Address book", t, f.book).clicked() {
            f.book = !f.book;
            f.search = AddressSearch::new();
        }
    });
    let mut add = f.book && names::search(ui, egui::Id::unique("group-book"), &mut f.search, t, acts);
    let field = dialog_field(0, GROUP_FIELD);
    let account = f.account(s);
    let can_expand = s.directory_account(account.as_deref()).is_some();
    let hint = "Names <addresses>, separated by ; or ,";
    let label = if f.book { "Members ->" } else { "" };
    let accepts = accepts_of(GROUP_FIELD);
    add |= people.draw(ui, t, field, account.as_deref(), accepts, label, hint, &mut f.add, false, can_expand, f.book, acts).book;
    if add && let Some(a) = f.search.picked() {
        let who = match parse_group_ref(&a.email) {
            Some(id) => Addressee { item_id: id.to_string(), ..Addressee::new(a.name.clone(), "", AddresseeKind::ContactGroup) },
            None => Addressee::from(a.clone()),
        };
        people.add(field, who);
    }
    people.choice_dialog(ui.ctx(), t, s, DIALOG_WINDOWS, &[GROUP_FIELD], acts);
}

/// Where it's kept: chosen for a new group, and said when it stays on this computer though its
/// account's contacts are on a server.
fn place(ui: &mut Ui, f: &mut GroupForm, s: &Session, t: &Tokens) {
    let here = match (&f.uid, &f.place) {
        (Some(uid), _) => s.person_ref(uid).is_some_and(|p| p.book == GROUPS_BOOK),
        (None, Some((account, book))) => book.is_none() && s.book_server(account) == Some(BookServer::Microsoft365),
        (None, None) => false,
    };
    if f.uid.is_none() {
        let all = places(s);
        if all.len() > 1 {
            ui.add_space(8.0);
            let label = ui.label(RichText::new(tl!("Address book")).color(t.dim).small()).id;
            let shown = all.iter().find(|(p, _)| Some(p) == f.place.as_ref()).map(|(_, n)| n.clone()).unwrap_or_default();
            let width = ui.available_width().min(360.0);
            let list = egui::ComboBox::from_id_salt("group-place").width(width).selected_text(shown).show_ui(ui, |ui| {
                for (p, name) in all {
                    let on = f.place.as_ref() == Some(&p);
                    if ui.selectable_label(on, name).clicked() {
                        f.place = Some(p);
                    }
                }
            });
            list.response.labelled_by(label);
        }
    }
    if here {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(crate::people::kept_here()).color(t.dim).small()).wrap());
    }
}
