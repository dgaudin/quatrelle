// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! People: the address books, searchable, with a card for the person picked.

use std::cell::RefCell;
use std::rc::Rc;

use egui::{Margin, RichText, Sense, Ui, vec2};
use quatrelle_engine::Session;
use serde_json::json;

use crate::icons::{self, Icon};
use crate::look::portraits::{self, Cut, Portrait};
use crate::theme::{self, Tokens};
use crate::{Action, Dialog, UiState, widgets};

pub(crate) mod card;
pub(crate) mod picking;
pub(crate) mod views;

pub use card::show;
use views::{cards, phone_list};

/// How the contacts are laid out, their List view's columns and sort: the engine's, kept in the
/// preferences and set by `contacts.view`.
pub use quatrelle_engine::{PeopleColumn as Column, PeopleList as ListSettings, PeopleView};

/// What a column of the List view draws, beyond what the engine knows of it.
pub(crate) trait ColumnShown {
    /// Its share of the width against the others shown.
    fn weight(self) -> f32;
    /// What it shows for someone.
    fn text(self, s: &Session, p: &quatrelle_engine::Person) -> String;
}

impl ColumnShown for Column {
    fn weight(self) -> f32 {
        match self {
            Column::Email | Column::Notes => 1.4,
            Column::BusinessAddress | Column::HomeAddress => 1.6,
            Column::Birthday => 0.7,
            Column::Book => 1.1,
            _ => 1.0,
        }
    }

    fn text(self, s: &Session, p: &quatrelle_engine::Person) -> String {
        let c = &p.card;
        let phone = |kinds: &[&str]| c.phones.iter().find(|x| kinds.contains(&x.kind.as_str())).map(|x| x.value.clone()).unwrap_or_default();
        match self {
            Column::Company => c.org.clone(),
            Column::Title => c.title.clone(),
            Column::Email => c.emails.first().map(|e| e.value.clone()).unwrap_or_default(),
            Column::Business => phone(&["work", "voice", "pref"]),
            Column::Fax => phone(&["fax"]),
            Column::BusinessAddress => c.addresses.iter().find(|a| a.kind == "work").map(|a| a.one_line()).unwrap_or_default(),
            Column::HomeAddress => c.addresses.iter().find(|a| a.kind == "home").map(|a| a.one_line()).unwrap_or_default(),
            Column::Birthday => quatrelle_engine::model::dates::birthday(&c.birthday),
            Column::Categories => c.categories.join(", "),
            Column::Location => location(c),
            Column::Mobile => phone(&["cell", "mobile"]),
            Column::Home => phone(&["home"]),
            Column::Notes => c.note.lines().next().unwrap_or_default().to_string(),
            Column::Book => s
                .pim
                .get(&p.account)
                .and_then(|pim| pim.books.iter().find(|b| b.id == p.book))
                .map(|b| match b.id.as_str() {
                    quatrelle_engine::model::pim::LOCAL => tl!("Contacts").to_string(),
                    quatrelle_engine::GROUPS_BOOK => tl!("Groups on this computer").to_string(),
                    _ => b.name.clone(),
                })
                .unwrap_or_default(),
        }
    }
}

/// Where someone is: the town and country of their business address, else of their home's,
/// else of any.
fn location(c: &quatrelle_engine::model::vcard::Card) -> String {
    let at = c.addresses.iter().find(|a| a.kind == "work").or_else(|| c.addresses.iter().find(|a| a.kind == "home")).or_else(|| c.addresses.first());
    at.map(|a| [a.city.trim(), a.country.trim()].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join(", ")).unwrap_or_default()
}

/// Columns to tick (Outlook's Field Chooser), for the header's right-click, the ribbon and View
/// settings: each shown or left out by `contacts.view`.
pub fn column_menu(ui: &mut Ui, s: &Session, acts: &mut Vec<Action>) {
    for c in Column::ALL {
        let mut on = s.prefs.people_list.columns.contains(&c);
        if ui.checkbox(&mut on, tl!(c.label())).changed() {
            acts.push(Action::Run("contacts.view", json!({"column": c.code(), "on": on})));
        }
    }
}

/// A way of laying the contacts out, as the ribbon draws it.
pub(crate) trait ViewIcon {
    fn icon(self) -> Icon;
}

impl ViewIcon for PeopleView {
    fn icon(self) -> Icon {
        match self {
            PeopleView::People => Icon::Person,
            PeopleView::Cards => Icon::Layout,
            PeopleView::Phone => Icon::Phone,
        }
    }
}

fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase()
}

/// The A–Z index's width.
const INDEX_W: f32 = 18.0;

/// A name's index letter: its first letter without its accent (É under E, where the list has it),
/// or `#` for one that isn't a letter.
fn index_letter(name: &str) -> char {
    match name.chars().next() {
        Some(c) if c.is_alphabetic() => {
            let plain = quatrelle_engine::model::search::fold_word(c.encode_utf8(&mut [0; 4])).chars().next().unwrap_or(c);
            plain.to_uppercase().next().unwrap_or(plain)
        }
        _ => '#',
    }
}

/// The people shown, and what they were worked out from (the address books' revision, the search,
/// the book chosen).
type Shown = (u64, String, Option<(String, String)>, Rc<Vec<quatrelle_engine::Person>>);

thread_local! {
    /// The people last shown ([`shown`]), drawn on every frame from the same search.
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// The side pane: everyone, A to Z (searched from the box at the top).
/// The people shown: those matching the search, in the address book chosen. Worked out again
/// only when the address books, the search or the book change: every frame, it read every card of
/// every book (the public folders' thousands) twice, the list and the status bar's count.
pub(crate) fn shown(s: &Session, st: &UiState) -> Rc<Vec<quatrelle_engine::Person>> {
    shown_in(s, &st.people_query, &st.people_book)
}

/// [`shown`] for a search and an address book of its own: what an export would have.
pub(crate) fn shown_in(s: &Session, query: &str, chosen: &Option<(String, String)>) -> Rc<Vec<quatrelle_engine::Person>> {
    SHOWN.with_borrow_mut(|kept| {
        if let Some((revision, searched, book, people)) = kept.as_ref()
            && *revision == s.pim_revision
            && searched == query
            && book == chosen
        {
            return Rc::clone(people);
        }
        let mut people = s.people(query);
        if let Some((account, book)) = chosen {
            people.retain(|p| p.account == *account && p.book == *book);
        }
        let people = Rc::new(people);
        *kept = Some((s.pim_revision, query.to_string(), chosen.clone(), Rc::clone(&people)));
        people
    })
}

/// Every account's address books: its id, the book, its address.
pub(crate) fn all_books(s: &Session) -> Vec<(String, quatrelle_engine::model::pim::BookInfo, String)> {
    s.accounts
        .iter()
        .filter_map(|a| s.pim.get(&a.config.id).map(|p| (a, p)))
        .flat_map(|(a, p)| p.books.iter().map(move |b| (a.config.id.clone(), b.clone(), a.config.email.clone())))
        .collect()
}

/// An address book's name as the side pane shows it: Contacts for an account's own; with the
/// account's address after it when `accounts` (more than one) have books, unless it's one shared
/// with you (its tip says whose).
pub(crate) fn book_label(b: &quatrelle_engine::model::pim::BookInfo, email: &str, accounts: usize) -> String {
    let name = if b.id == quatrelle_engine::GROUPS_BOOK {
        tl!("Groups on this computer").to_string()
    } else if b.id == quatrelle_engine::model::pim::LOCAL || b.name.is_empty() || b.name == "Contacts" {
        tl!("Contacts").to_string()
    } else {
        b.name.clone()
    };
    if accounts > 1 && !b.read_only { format!("{name} ({email})") } else { name }
}

/// Why a contact can't be changed here (`None`: it can): a contact group, by what its server and
/// its members allow; anyone else, by where they're kept.
pub(crate) fn change_refused(s: &Session, p: quatrelle_engine::PersonRef<'_>) -> Option<&'static str> {
    if p.card.is_group() { s.group_change_refused(&p.who()) } else { s.card_change_refused(&p.who()) }
}

/// What's said of a contact group kept on this computer though its account's contacts are on
/// Microsoft 365.
pub(crate) fn kept_here() -> String {
    crate::i18n::sentence(tl!("Microsoft 365 gives apps no contact groups: this one stays on this computer"))
}

/// What a contact is under its name: its first address, or its company; a contact group, that.
fn subtitle(c: &quatrelle_engine::model::vcard::Card) -> String {
    match c.emails.first() {
        _ if c.is_group() => tl!("Contact group").to_string(),
        Some(e) => e.value.clone(),
        None => c.org.clone(),
    }
}

/// Each account's address books, as Outlook lists contact folders (its Contacts, an
/// organisation's shared ones in public folders): a click shows that one alone.
fn books(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    let all = all_books(s);
    if all.len() < 2 {
        if st.people_book.is_some() {
            st.people_book = None;
        }
        return;
    }
    // A book gone (an account removed): everyone again.
    if st.people_book.as_ref().is_some_and(|(a, b)| !all.iter().any(|(x, y, _)| x == a && y.id == *b)) {
        st.people_book = None;
    }
    let accounts = all.iter().map(|(a, _, _)| a).collect::<std::collections::BTreeSet<_>>().len();
    let row = |ui: &mut Ui, on: bool, label: &str, tip: Option<String>, shared: bool| {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
        widgets::listed_as(&resp, on, &[label]);
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 5.0, if on { t.accent_soft } else { t.hover_row });
        }
        let icon = egui::Rect::from_center_size(r.left_center() + vec2(14.0, 0.0), vec2(14.0, 14.0));
        icons::paint(ui.painter(), icon, if shared { Icon::People } else { Icon::Person }, if on { t.accent } else { t.dim });
        ui.painter().with_clip_rect(r.shrink2(vec2(4.0, 0.0))).text(
            r.left_center() + vec2(28.0, 0.0),
            egui::Align2::LEFT_CENTER,
            label,
            theme::regular(13.0),
            t.text,
        );
        match tip {
            Some(tip) => resp.on_hover_text(tip),
            None => resp,
        }
    };
    ui.label(RichText::new(tl!("Address books")).font(theme::bold(12.0)).color(t.dim));
    if row(ui, st.people_book.is_none(), tl!("All contacts"), None, false).clicked() {
        st.people_book = None;
    }
    for (account, b, email) in &all {
        let on = st.people_book.as_ref().is_some_and(|(a, x)| a == account && *x == b.id);
        let label = book_label(b, email, accounts);
        let tip = if b.read_only { tf!("Shared with you through {account}: read-only", account = email) } else { email.clone() };
        let resp = row(ui, on, &label, Some(tip), b.read_only);
        if resp.clicked() {
            st.people_book = Some((account.clone(), b.id.clone()));
        }
        // Someone else's Contacts opened here: closed from its menu.
        if let Some(owner) = quatrelle_engine::model::pim::shared_book_owner(&b.id) {
            resp.context_menu(|ui| {
                if ui.button(tl!("Close these contacts")).clicked() {
                    acts.push(Action::Run("contacts.closeShared", json!({"account": account, "email": owner})));
                    ui.close();
                }
            });
        }
    }
    ui.add_space(6.0);
    ui.separator();
}

/// The To-Do bar's favorite people: add this person, or take them off (a contact's or a
/// sender's right-click menu).
pub(crate) fn favorite_menu(ui: &mut Ui, s: &Session, email: &str, acts: &mut Vec<Action>) {
    let email = email.trim();
    if email.is_empty() {
        return;
    }
    let on = s.is_favorite_person(email);
    let label = if on { "Remove from Favorites" } else { "Add to Favorites" };
    if ui.button(tl!(label)).clicked() {
        acts.push(Action::Run("contact.favorite", json!({"email": email, "on": !on})));
        ui.close();
    }
}

/// The picture to draw for a person: their own (in their card, or read from its server), else the
/// one the directory keeps for their address. Asked for when it isn't here yet, for those `on
/// screen` only: a long list asks as it is scrolled, not all at once.
fn picture<'a>(
    s: &'a Session,
    p: quatrelle_engine::PersonRef<'a>,
    on_screen: bool,
    acts: &mut Vec<Action>,
) -> Option<&'a quatrelle_engine::model::vcard::Photo> {
    if on_screen && p.card.photo.is_none() {
        let who = p.who();
        if !s.card_photo_known(&who) {
            acts.push(Action::Run("contact.photo", picking::about(&who, json!({}))));
        }
    }
    s.card_photo(p)
}

/// The picture kept for an address (a contact's, or the directory's), to draw round and `side` points across: where a
/// person is shown by address (a message's sender, a card).
pub(crate) fn address_picture(ui: &Ui, s: &Session, email: &str, side: f32) -> Option<Portrait> {
    portraits::person(ui, s.person_photo(email.trim())?, Cut::Round, side)
}

pub fn nav(s: &Session, st: &mut UiState, ui: &mut Ui, acts: &mut Vec<Action>) {
    let t = st.tokens;
    if widgets::accent_button(ui, Icon::Plus, "New contact", &t, !s.accounts.is_empty()).clicked() {
        acts.push(Action::Dialog(Dialog::new_contact()));
    }
    ui.add_space(8.0);
    books(s, st, ui, acts);
    let people = shown(s, st);
    if people.is_empty() {
        ui.label(RichText::new(tl!(if st.people_query.trim().is_empty() { "No contacts yet." } else { "No one matches." })).color(t.faint));
    }
    // How many are shown (the book chosen, the search typed), in every layout: each card of a
    // person in two books counts, as each is listed.
    let n = people.len();
    let count = if n == 1 { tl!("1 person").to_string() } else { tf!("{n} people", n = widgets::count_text(u64::try_from(n).unwrap_or(u64::MAX))) };
    ui.label(RichText::new(count).color(t.faint).small());
    if s.prefs.people_view != PeopleView::People {
        return;
    }
    // Outlook's A–Z index beside the list: a letter jumps to the first name under it.
    let letters: Vec<char> = {
        let mut v: Vec<char> = people.iter().map(|p| index_letter(&p.card.display())).collect();
        v.dedup();
        v
    };
    let jump_id = egui::Id::unique("people-jump");
    let jump: Option<char> = ui.ctx().data_mut(|d| d.remove_temp(jump_id));
    ui.horizontal_top(|ui| {
        // The list leaves room for the index and the gap before it exactly: a few pixels more and
        // the pane (shared by every module) grew a little each frame, up to its widest.
        let list_w = (ui.available_width() - INDEX_W - ui.spacing().item_spacing.x).max(80.0);
        ui.allocate_ui_with_layout(vec2(list_w, ui.available_height()), egui::Layout::top_down(egui::Align::Min), |ui| {
            crate::widgets::solid_scroll_bars(ui);
            egui::ScrollArea::vertical().auto_shrink(false).id_salt("people").show(ui, |ui| {
                let mut letter: Option<char> = None;
                let rows: Vec<&str> = people.iter().map(|p| p.who.as_str()).collect();
                for p in people.iter() {
                    let name = p.card.display();
                    let first = Some(index_letter(&name));
                    if first != letter {
                        letter = first;
                        ui.add_space(4.0);
                        let r = ui.label(RichText::new(first.map(String::from).unwrap_or_default()).font(theme::bold(12.0)).color(t.accent));
                        if jump == first {
                            r.scroll_to_me(Some(egui::Align::TOP));
                        }
                    }
                    let selected = picking::is_picked(st, &p.who);
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                    if selected || resp.hovered() {
                        ui.painter().rect_filled(r, 6.0, if selected { t.accent_soft } else { t.hover_row });
                    }
                    let initials: String = name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
                    // The list shows the picture as Outlook's does.
                    match picture(s, p.there(), ui.clip_rect().intersects(r), acts).and_then(|ph| portraits::person(ui, ph, Cut::Whole, 28.0)) {
                        Some(photo) => photo.whole(ui, egui::Rect::from_center_size(r.left_center() + vec2(20.0, 0.0), vec2(28.0, 28.0))),
                        None => {
                            widgets::avatar(ui, r.left_center() + vec2(20.0, 0.0), 14.0, &initials, theme::avatar_color(&name, t.dark));
                        }
                    }
                    ui.painter().with_clip_rect(r.shrink2(vec2(2.0, 0.0))).text(
                        r.left_center() + vec2(42.0, -7.0),
                        egui::Align2::LEFT_CENTER,
                        &name,
                        theme::regular(13.5),
                        t.text,
                    );
                    let sub = subtitle(&p.card);
                    widgets::listed_as(&resp, selected, &[&name, &sub]);
                    ui.painter().with_clip_rect(r.shrink2(vec2(2.0, 0.0))).text(
                        r.left_center() + vec2(42.0, 8.0),
                        egui::Align2::LEFT_CENTER,
                        sub,
                        theme::regular(11.5),
                        t.dim,
                    );
                    picking::row(ui, s, st, &resp, &rows, p, acts);
                }
            });
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for c in 'A'..='Z' {
                let has = letters.contains(&c);
                let (r, resp) = ui.allocate_exact_size(vec2(INDEX_W, 16.0), if has { Sense::click() } else { Sense::hover() });
                if has {
                    widgets::named(ui, &resp, &c.to_string(), true, None);
                }
                if resp.hovered() && has {
                    ui.painter().rect_filled(r, 3.0, t.hover_row);
                }
                ui.painter().text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    c.to_lowercase().to_string(),
                    theme::regular(11.0),
                    if has { t.accent } else { t.faint },
                );
                if resp.clicked() {
                    ui.ctx().data_mut(|d| d.insert_temp(jump_id, c));
                }
            }
        });
    });
}
