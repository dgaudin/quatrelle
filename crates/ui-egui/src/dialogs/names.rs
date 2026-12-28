// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Outlook's address book: what's typed to find someone, the book looked in and who's found,
//! shared by Select Names (a message's To, Cc and Bcc, here) and Select Attendees and Resources
//! (a meeting's, over its window). An Exchange account's directory (the Global Address List) is
//! one of the books: listed as it's scrolled to, and searched, by the server ([`directory`]), with
//! a colleague's card a click away ([`colleague`]).

pub(crate) mod colleague;
mod directory;

use quatrelle_engine::FieldId;
use quatrelle_engine::model::EmailAddress;

pub use colleague::ColleagueForm;
pub use directory::Listing;

use super::people_field::{BOOK_FIELDS, PeopleFields, accepts_of};
use super::*;

/// The address book being looked at.
#[derive(Clone, Debug, Default)]
pub struct AddressSearch {
    pub query: String,
    /// The address book shown: `all` (everyone known), `people` (every contact) or one book
    /// (`book:<account>:<id>`); empty until the one it opens with is known.
    pub source: String,
    /// The one it opens with.
    pub default_source: String,
    /// Each account's address books: (source, name, the account's address).
    pub books: Vec<(String, String, String)>,
    pub list: Vec<EmailAddress>,
    /// The list must be read again (the search or the book changed).
    pub stale: bool,
    /// The session's address book as it was listed ([`Session::contacts_revision`]): listed
    /// again as it fills in.
    pub revision: u64,
    pub selected: Option<usize>,
    /// The directory (`directory:<account>`): its rows, in place of `list`.
    pub listing: Listing,
}

impl AddressSearch {
    /// One to open: listed at the next frame.
    pub fn new() -> AddressSearch {
        AddressSearch { stale: true, ..Default::default() }
    }

    /// The list from what the session's address book knows now: when the search changed, or
    /// the book did (it's read a slice a frame, the first time). The first time, with the book
    /// to open with (one gone is everyone).
    pub fn refresh(&mut self, s: &mut Session) {
        // The directory's rows are what's in sight of it: looked at each frame, as it scrolls.
        if let Some(account) = self.source.strip_prefix("directory:").map(str::to_string) {
            if std::mem::take(&mut self.stale) {
                self.listing.restart(s);
                self.list.clear();
            }
            self.listing.refresh(s, &account, &self.query);
            return;
        }
        if !self.stale && self.revision == s.contacts_revision() {
            return;
        }
        if self.source.is_empty() {
            self.books = s.address_books();
            self.default_source = s.prefs.address_book.clone();
            let known = self.default_source == "people" || self.books.iter().any(|(b, _, _)| *b == self.default_source);
            self.source = if known { self.default_source.clone() } else { "all".into() };
            if self.source.starts_with("directory:") {
                return self.refresh(s);
            }
        }
        self.list = s.address_book_now(&self.source, &self.query);
        self.revision = s.contacts_revision();
        self.stale = false;
    }

    /// The account whose book is shown (its directory, or one of its address books).
    pub fn account(&self) -> Option<&str> {
        self.source.strip_prefix("directory:").or_else(|| self.source.strip_prefix("book:")?.split_once(':').map(|(a, _)| a))
    }

    /// `account`'s `directory` in place of another account's; in place of any list, everyone's too,
    /// when the user `chose` the account. One without a directory to read: everyone's in place of
    /// another account's.
    pub fn follow(&mut self, account: &str, directory: bool, chose: bool) {
        let anothers = self.source.starts_with("directory:");
        let its = if directory { format!("directory:{account}") } else { "all".to_string() };
        if (anothers || chose && directory) && self.source != its {
            self.source = its;
            self.stale = true;
            self.selected = None;
        }
    }

    /// The person picked in the list.
    pub fn picked(&self) -> Option<&EmailAddress> {
        if self.in_directory() {
            return self.listing.picked.as_ref();
        }
        self.selected.and_then(|i| self.list.get(i))
    }

    fn in_directory(&self) -> bool {
        self.source.starts_with("directory:")
    }
}

/// The address book for a message, and its To, Cc and Bcc as they'll go back to it. The rows are
/// contacts fields of the message's window (`book-to`, `book-cc`, `book-bcc`).
#[derive(Clone, Debug, Default)]
pub struct NamesForm {
    pub search: AddressSearch,
    /// The message it was opened for, and its account (whose directory).
    pub compose: u64,
    pub account: String,
    /// The field a double-click adds to (`to`, `cc`, `bcc`).
    pub target: &'static str,
    pub to: String,
    pub cc: String,
    pub bcc: String,
}

/// Add `a` to a recipient field (`a; b` as Outlook writes them), unless it's there: an address
/// in the field the same as its own, not one it's a part of (`joann@…`) or in a name.
pub(crate) fn add_to(field: &mut String, a: &EmailAddress) {
    let email = a.email.trim().to_lowercase();
    if email.is_empty() || quatrelle_engine::model::addr::parse_valid(field).iter().any(|x| x.email.to_lowercase() == email) {
        return;
    }
    let f = field.trim().trim_end_matches([';', ',']).trim().to_string();
    *field = if f.is_empty() { format!("{a}; ") } else { format!("{f}; {a}; ") };
}

/// The search box, the address book to look in and the people found, one picked by a click
/// (`id`: the dialog's, two can be open in different windows). `true`: one was double-clicked
/// (to go to the field the dialog was opened from).
pub(crate) fn search(ui: &mut Ui, id: egui::Id, f: &mut AddressSearch, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    // On two lines in a narrow window.
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(tl!("Search")).strong());
        let r = ui.add(
            egui::TextEdit::singleline(&mut f.query)
                .desired_width(240.0_f32.min(ui.available_width() - 20.0).max(80.0))
                .hint_text(tl!("Name or address")),
        );
        if ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        if r.changed() {
            f.stale = true;
            f.selected = None;
        }
        ui.add_space(12.0);
        ui.label(RichText::new(tl!("Address Book")).strong());
        // Everyone (the people written to or heard from, and contacts), every contact, or one
        // address book (each account's Contacts, an organisation's shared ones).
        let accounts = f.books.iter().map(|(_, _, a)| a).collect::<std::collections::BTreeSet<_>>().len();
        let mut choices: Vec<(String, String, &'static str)> = vec![
            ("all".into(), tl!("All addresses").to_string(), tl!("Everyone you've written to or heard from, and your contacts")),
            ("people".into(), tl!("All contacts").to_string(), tl!("Every contact, in every address book")),
        ];
        // Each account's address books when there are several, and each Exchange account's
        // directory.
        let books = f.books.iter().filter(|(s, _, _)| !s.starts_with("directory:")).count();
        for (source, name, account) in &f.books {
            let directory = source.starts_with("directory:");
            if !directory && books < 2 {
                continue;
            }
            let name = match name.as_str() {
                _ if directory => tl!("Global Address List").to_string(),
                "" | "Contacts" => tl!("Contacts").to_string(),
                _ => name.clone(),
            };
            let tip = if directory { tl!("Your organisation's directory, listed and searched on the server") } else { "" };
            choices.push((source.clone(), if accounts > 1 { format!("{name} ({account})") } else { name }, tip));
        }
        let shown = choices.iter().find(|(s, _, _)| *s == f.source).map_or_else(|| tl!("All addresses").to_string(), |(_, l, _)| l.clone());
        egui::ComboBox::from_id_salt(id.with("address-book")).width(220.0).selected_text(shown).show_ui(ui, |ui| {
            for (source, label, tip) in &choices {
                let mut r = ui.selectable_label(f.source == *source, label);
                if !tip.is_empty() {
                    r = r.on_hover_text(*tip);
                }
                if r.clicked() && f.source != *source {
                    f.source = source.clone();
                    f.stale = true;
                    f.selected = None;
                }
            }
        });
    });
    // Outlook's "Show this address list first".
    if !f.source.is_empty() && f.source != f.default_source {
        ui.horizontal(|ui| {
            ui.add_space((ui.available_width() - 260.0).max(0.0));
            if ui.link(RichText::new(tl!("Always open with this address book")).small()).clicked() {
                acts.push(Action::Run("contact.defaultBook", json!({"source": f.source})));
                f.default_source = f.source.clone();
            }
        });
    }
    ui.add_space(6.0);
    let mut chosen = false;
    egui::Frame::new().stroke(egui::Stroke::new(1.0, t.border)).corner_radius(4).show(ui, |ui| {
        ui.set_min_size(vec2(ui.available_width(), 230.0));
        if f.in_directory() {
            chosen = directory::list(ui, id, &mut f.listing, &f.query, t);
            return;
        }
        egui::Grid::new(id.with("names-head")).num_columns(2).min_col_width(250.0).show(ui, |ui| {
            ui.label(RichText::new(tl!("Name")).color(t.dim).small());
            ui.label(RichText::new(tl!("Email Address")).color(t.dim).small());
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt(id.with("names")).max_height(210.0).auto_shrink([false, false]).show(ui, |ui| {
            if f.list.is_empty() && !f.stale {
                ui.label(RichText::new(tl!("No one found.")).color(t.faint));
            }
            for (i, a) in f.list.iter().enumerate() {
                let on = f.selected == Some(i);
                // A row: name and address, left-aligned as in Outlook's list.
                let r = ui.horizontal(|ui| {
                    let name = if a.name.is_empty() { a.email.clone() } else { a.name.clone() };
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), egui::Sense::click());
                    if on || r.hovered() {
                        ui.painter().rect_filled(rect, 3.0, if on { t.accent_soft } else { t.hover_row });
                    }
                    // Each in its column, a long one cut short with "…" (the whole of it on hover).
                    let cell = |ui: &Ui, text: &str, x: f32, w: f32, c: egui::Color32| {
                        let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), theme::regular(13.5), c);
                        job.wrap.max_width = w;
                        job.wrap.max_rows = 1;
                        job.wrap.break_anywhere = true;
                        job.wrap.overflow_character = Some('…');
                        let g = ui.fonts_mut(|f| f.layout_job(job));
                        let cut = g.rows.first().is_some_and(|row| row.glyphs.len() < text.chars().count());
                        let pos = egui::pos2(rect.min.x + x, rect.center().y - g.size().y / 2.0);
                        ui.painter()
                            .with_clip_rect(Rect::from_min_size(egui::pos2(rect.min.x + x, rect.min.y), vec2(w + 2.0, rect.height())))
                            .galley(pos, g, c);
                        cut
                    };
                    let name_w = 244.0;
                    // A contact group has no address: its reference stands where one would.
                    let group = quatrelle_engine::model::addr::parse_group_ref(&a.email).is_some();
                    let email = if group { tl!("Contact group") } else { a.email.as_str() };
                    widgets::listed_as(&r, on, &[&name, if name == email { "" } else { email }]);
                    let cut_name = cell(ui, &name, 6.0, name_w, t.text);
                    let cut_email = cell(ui, email, 256.0, (rect.width() - 262.0).max(40.0), t.dim);
                    if cut_name || cut_email { r.on_hover_text(format!("{name} <{email}>")) } else { r }
                });
                if r.inner.clicked() {
                    f.selected = Some(i);
                }
                if r.inner.double_clicked() {
                    f.selected = Some(i);
                    chosen = true;
                }
            }
        });
    });
    chosen
}

/// The address book on its own (Home › Address book): the person picked written to, their
/// contact opened in People, or a contact made for them. A double-click opens their contact, or
/// makes one; in the organisation's directory, their details there. Whether it stays open.
pub(super) fn address_book(ui: &mut Ui, f: &mut AddressSearch, s: &Session, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width((ui.ctx().content_rect().width() - 80.0).clamp(280.0, 760.0));
    title(ui, t, "Address book");
    let chosen = search(ui, egui::Id::unique("address-book"), f, t, acts);
    if f.in_directory() {
        directory::copy(ui, &f.listing, t, acts);
    }
    ui.add_space(10.0);
    let picked = f.picked().cloned();
    let details = f.in_directory().then(|| f.listing.account.clone()).filter(|_| picked.is_some());
    // A contact group is found by its reference (it has no address).
    let contact = picked.as_ref().and_then(|a| match quatrelle_engine::model::addr::parse_group_ref(&a.email) {
        Some(id) => s.kept_groups(None).into_iter().find(|g| g.who.item_id == id).map(|g| g.card()),
        None => s.person_by_email(&a.email).map(|p| p.who),
    });
    let mut stays = true;
    let narrow = ui.available_width() < 460.0;
    button_row(ui, |ui| {
        if ui.button(tl!("Close")).clicked() {
            stays = false;
        }
        if (widgets::primary_button(ui, "New message", t, picked.is_some()).clicked() || (picked.is_some() && enter(ui)))
            && let Some(a) = &picked
        {
            acts.push(Action::Run("mail.new", json!({"to": a.to_string()})));
            stays = false;
        }
        let label = if contact.is_some() || picked.is_none() { "Open contact" } else { "Add to contacts" };
        if let (Some(account), Some(a)) = (&details, &picked)
            && (ui.button(tl!("Details")).clicked() || chosen)
        {
            let mut card = ColleagueForm::new(account, a.clone());
            card.book = Some(Box::new(std::mem::take(f)));
            colleague::open(card, acts);
            stays = false;
        } else if details.is_some() && narrow {
            // No room for a fourth button: their details have it.
        } else if ui.add_enabled(picked.is_some(), egui::Button::new(tl!(label))).clicked() || (chosen && picked.is_some()) {
            match (&contact, &picked) {
                (Some(uid), _) => acts.push(Action::PersonWindow { uid: uid.clone(), people: true }),
                (None, Some(a)) => acts.push(Action::Dialog(Dialog::contact_from(a))),
                (None, None) => {}
            }
            stays = false;
        }
    });
    stays
}

pub(super) fn select_names(ui: &mut Ui, f: &mut NamesForm, s: &Session, people: &mut PeopleFields, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    ui.set_width(620.0);
    title(ui, t, "Select Names");
    let mut add = search(ui, egui::Id::unique("select-names"), &mut f.search, t, acts).then_some(f.target);
    ui.add_space(8.0);
    // The rows are the contacts field (chips, suggestions, Ctrl+K); the button before each adds
    // the person picked to it, as Outlook's `To ->` does.
    let can_expand = s.directory_account(Some(&f.account)).is_some();
    for (name, target, label) in [("book-to", "to", "To ->"), ("book-cc", "cc", "Cc ->"), ("book-bcc", "bcc", "Bcc ->")] {
        let field = match target {
            "to" => &mut f.to,
            "cc" => &mut f.cc,
            _ => &mut f.bcc,
        };
        let id = FieldId { window: f.compose, name };
        if people.draw(ui, t, id, Some(&f.account), accepts_of(id.name), label, "", field, false, can_expand, true, acts).book {
            add = Some(target);
        }
    }
    people.choice_dialog(ui.ctx(), t, s, f.compose, &BOOK_FIELDS, acts);
    if let (Some(target), Some(a)) = (add, f.search.picked().cloned()) {
        let field = match target {
            "to" => &mut f.to,
            "cc" => &mut f.cc,
            _ => &mut f.bcc,
        };
        add_to(field, &a);
    }
    let (ok, cancel) = buttons(ui, t, "OK", true);
    if ok {
        acts.push(Action::Submit("compose.update", json!({"to": f.to.trim(), "cc": f.cc.trim(), "bcc": f.bcc.trim()})));
        return true;
    }
    !cancel
}

/// Select Names adds someone whose address is part of another's, or of a name, in the field; not
/// someone already there, whatever the case.
#[cfg(test)]
#[test]
fn an_address_is_added_unless_it_is_there_whole() {
    let ann = EmailAddress::new("Ann", "ann@x.example");
    let added = |field: &str| {
        let mut f = field.to_string();
        add_to(&mut f, &ann);
        f
    };
    assert_eq!(added(""), "Ann <ann@x.example>; ");
    assert_eq!(added("joann@x.example; "), "joann@x.example; Ann <ann@x.example>; ");
    assert_eq!(added("\"ann@x.example's desk\" <desk@x.example>"), "\"ann@x.example's desk\" <desk@x.example>; Ann <ann@x.example>; ");
    assert_eq!(added("bo@x.example, zo"), "bo@x.example, zo; Ann <ann@x.example>; ");
    for there in ["ann@x.example", "Ann Lee <ANN@x.example>; ", "bo@x.example; Ann@X.example; "] {
        assert_eq!(added(there), there);
    }
}
