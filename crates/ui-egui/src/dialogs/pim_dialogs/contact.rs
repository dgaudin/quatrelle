// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The contact form: Outlook's, with its full name and the name's parts, emails, phones by kind,
//! web pages and IM addresses, addresses and birthday — and the person's picture.

mod picture;

pub(crate) use picture::{HeaderPhotoAsk, header_photo_made, header_pixels, keep_header_photo, keep_header_photos, picture_for_contact};

use quatrelle_engine::model::vcard::Typed;

use super::*;

/// Outlook's phone fields, and the kind each keeps.
const PHONES: [(&str, &str); 5] = [("Business", "work"), ("Home", "home"), ("Mobile", "cell"), ("Fax", "fax"), ("Other", "")];
/// A web page's kinds, as an address's.
const PAGE_KINDS: [(&str, &str); 3] = [("Business", "work"), ("Home", "home"), ("Other", "")];
/// Outlook's addresses, and the kind each keeps.
const ADDRESSES: [(&str, &str); 3] = [("Business", "work"), ("Home", "home"), ("Other", "")];

/// A person being added or edited: Outlook's contact form (its emails, phones by kind, business,
/// home and other address, birthday).
#[derive(Clone, Debug, Default)]
pub struct ContactForm {
    /// What names the contact, and no other; none: a new one.
    pub uid: Option<String>,
    /// The full name, as shown.
    pub name: String,
    /// Its parts (upstream #324): the title before it, first, middle and last names, the suffix;
    /// shown under the full name once its button is pressed, as Outlook's Full Name button
    /// shows them.
    pub prefix: String,
    pub given: String,
    pub middle: String,
    pub family: String,
    pub suffix: String,
    pub parts_shown: bool,
    /// The name the parts made when last drawn: the full name follows them while it's this.
    pub made: String,
    /// Email, Email 2 and Email 3.
    pub emails: [String; 3],
    /// More than three, kept as they were.
    pub more_emails: Vec<String>,
    /// Business, home, mobile, fax and other (as [`PHONES`]).
    pub phones: [String; 5],
    /// Numbers beyond one of each kind, kept as they were.
    pub more_phones: Vec<quatrelle_engine::model::vcard::Typed>,
    /// The number in the Other place when the contact opened, and its kind when that is one the
    /// form has no place for (`pager`): the kind stays with that number only, a number typed
    /// there instead takes the place's own.
    pub other_phone: Option<(String, String)>,
    /// Business, home and other (as [`ADDRESSES`]).
    pub addresses: [quatrelle_engine::model::vcard::PostalAddress; 3],
    /// Addresses beyond one of each kind, kept as they were.
    pub more_addresses: Vec<quatrelle_engine::model::vcard::PostalAddress>,
    /// The address in the Other place when the contact opened, with its kind when that is one the
    /// form has no place for (`postal`): the kind stays with that address, not with one put
    /// there instead.
    pub other_address: Option<quatrelle_engine::model::vcard::PostalAddress>,
    /// The address shown in the form.
    pub address_shown: usize,
    /// `YYYY-MM-DD`.
    pub birthday: String,
    pub org: String,
    pub department: String,
    pub office: String,
    pub title: String,
    pub profession: String,
    pub manager: String,
    pub assistant: String,
    /// Web pages, each with its kind (work, home or none; another one kept until it's changed).
    pub pages: Vec<Typed>,
    /// IM addresses, each keeping its kind.
    pub ims: Vec<String>,
    pub nickname: String,
    pub spouse: String,
    pub anniversary: String,
    pub note: String,
    /// The person's picture (upstream issue #307), as the card has it or as chosen here, and
    /// whether it was changed here: sent only then, so a card's own stays as it was written.
    pub photo: Option<std::sync::Arc<[u8]>>,
    pub photo_changed: bool,
    /// The one the directory keeps for their address, shown while they have none of their own
    /// ([`ContactForm::with_server_photo`]).
    pub(crate) directory: Option<std::sync::Arc<[u8]>>,
    pub error: Option<String>,
    /// What the card said as the form opened ([`ContactForm::stamp`]): Save compares it with what
    /// the card says then, so a card changed or deleted meanwhile (by a sync, in another window)
    /// isn't put back as it was. `None` for a new contact.
    pub was: Option<u64>,
}

/// Whether an address is still the one it was: something of it, a street, a city, a postcode or
/// a country, stays as it was.
fn same_place(was: &quatrelle_engine::model::vcard::PostalAddress, now: &quatrelle_engine::model::vcard::PostalAddress) -> bool {
    [(&was.street, &now.street), (&was.city, &now.city), (&was.postcode, &now.postcode), (&was.country, &now.country)]
        .into_iter()
        .any(|(a, b)| !a.trim().is_empty() && a.trim() == b.trim())
}

impl ContactForm {
    /// A new contact with a name and address filled in (Add to contacts on someone in a message).
    pub fn from_address(a: &quatrelle_engine::model::EmailAddress) -> ContactForm {
        let mut f = ContactForm { uid: None, name: a.name.trim().to_string(), ..Default::default() };
        f.emails[0] = a.email.trim().to_string();
        f.name_typed("");
        f
    }

    /// The form of the contact `who` names, whose card is `c`.
    pub fn edit(who: &str, c: &quatrelle_engine::model::vcard::Card) -> ContactForm {
        let [middle, prefix, suffix] = c.name_extras();
        let mut f = ContactForm {
            uid: Some(who.to_string()),
            name: c.display(),
            prefix,
            given: c.given.clone(),
            middle,
            family: c.family.clone(),
            suffix,
            org: c.org.clone(),
            department: c.department.clone(),
            office: c.office.clone(),
            title: c.title.clone(),
            profession: c.profession.clone(),
            manager: c.manager.clone(),
            assistant: c.assistant.clone(),
            pages: c.web_pages.clone(),
            ims: c.ims.iter().map(|t| t.value.clone()).collect(),
            nickname: c.nickname.clone(),
            spouse: c.spouse.clone(),
            anniversary: c.anniversary.clone(),
            note: c.note.clone(),
            birthday: c.birthday.clone(),
            photo: c.photo.as_ref().and_then(|p| p.bytes(quatrelle_engine::model::vcard::MAX_PHOTO)).map(std::sync::Arc::from),
            ..Default::default()
        };
        for (i, e) in c.emails.iter().enumerate() {
            match f.emails.get_mut(i) {
                Some(slot) => *slot = e.value.clone(),
                None => f.more_emails.push(e.value.clone()),
            }
        }
        for ph in &c.phones {
            let kind = match ph.kind.as_str() {
                "mobile" => "cell",
                k if PHONES.iter().any(|(_, x)| *x == k) => k,
                _ => "",
            };
            let slot = PHONES.iter().position(|(_, k)| *k == kind).and_then(|i| f.phones.get_mut(i)).filter(|s| s.is_empty());
            match slot {
                Some(slot) => {
                    *slot = ph.value.clone();
                    if kind.is_empty() {
                        f.other_phone = Some((ph.value.clone(), ph.kind.clone()));
                    }
                }
                None => f.more_phones.push(ph.clone()),
            }
        }
        for a in &c.addresses {
            let known = ADDRESSES.iter().position(|(_, k)| *k == a.kind);
            let i = known.unwrap_or(2);
            match f.addresses.get_mut(i).filter(|s| s.is_empty()) {
                Some(slot) => {
                    *slot = a.clone();
                    if i == 2 {
                        f.other_address = Some(a.clone());
                    }
                }
                None => f.more_addresses.push(a.clone()),
            }
        }
        f.address_shown = f.addresses.iter().position(|a| !a.is_empty()).unwrap_or(0);
        f.made = f.composed();
        f.was = Some(f.stamp());
        f
    }

    /// The form of an Exchange contact with the picture its server has, which isn't in the card:
    /// shown, to change or take away (sent only then); and with the one the directory keeps for
    /// the address, shown while the contact has none.
    pub(crate) fn with_server_photo(mut self: Box<Self>, s: &Session) -> Box<Self> {
        if self.photo.is_none() && !self.photo_changed {
            let theirs = self.uid.as_deref().and_then(|uid| s.contact_server_photo(uid));
            self.photo = theirs.and_then(|p| p.bytes(quatrelle_engine::model::vcard::MAX_PHOTO)).map(std::sync::Arc::from);
        }
        let directorys = self.uid.as_deref().and_then(|uid| s.person_ref(uid)).and_then(|p| s.card_directory_photo(p.card));
        self.directory = directorys.and_then(|p| p.bytes(quatrelle_engine::model::vcard::MAX_PHOTO)).map(std::sync::Arc::from);
        self
    }

    /// The picture in the form's header: the contact's, else the directory's.
    pub(crate) fn shown_photo(&self) -> Option<&std::sync::Arc<[u8]>> {
        self.photo.as_ref().or(self.directory.as_ref())
    }

    /// What the form says, as a number: a card opened twice as it stands gives the same one, a
    /// card changed meanwhile (its picture too) another. Not where it is: moved, it's the same.
    pub(crate) fn stamp(&self) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::hash::DefaultHasher::new();
        let mut said = self.params();
        if let Some(said) = said.as_object_mut() {
            said.remove("uid");
            said.remove("ref");
        }
        said.to_string().hash(&mut h);
        self.photo.as_deref().hash(&mut h);
        h.finish()
    }

    pub(crate) fn params(&self) -> Value {
        let emails: Vec<&str> =
            self.emails.iter().map(|e| e.trim()).chain(self.more_emails.iter().map(String::as_str)).filter(|e| !e.is_empty()).collect();
        // The Other place's own kind is none: what it opened with keeps the kind it had.
        let other_phone_kind = |v: &str| self.other_phone.as_ref().filter(|(was, _)| was.trim() == v.trim()).map_or("", |(_, kind)| kind.as_str());
        let mut phones: Vec<Value> = PHONES
            .iter()
            .zip(&self.phones)
            .filter(|(_, v)| !v.trim().is_empty())
            .map(|((_, kind), v)| json!({"value": v.trim(), "kind": if kind.is_empty() { other_phone_kind(v) } else { *kind }}))
            .collect();
        phones.extend(self.more_phones.iter().map(|x| json!({"value": x.value, "kind": x.kind})));
        // An address still the one it opened with (a part of it corrected, not the whole one
        // typed over) keeps its kind in the Other place.
        let other_address_kind = |a: &quatrelle_engine::model::vcard::PostalAddress| match &self.other_address {
            Some(was) if same_place(was, a) => was.kind.clone(),
            _ => String::new(),
        };
        let address = |kind: &str, a: &quatrelle_engine::model::vcard::PostalAddress| json!({"kind": kind, "street": a.street, "city": a.city, "region": a.region, "postcode": a.postcode, "country": a.country});
        let mut addresses: Vec<Value> = ADDRESSES
            .iter()
            .zip(&self.addresses)
            .filter(|(_, a)| !a.is_empty())
            .map(|((_, kind), a)| {
                let kind = if kind.is_empty() { other_address_kind(a) } else { (*kind).to_string() };
                address(&kind, a)
            })
            .collect();
        addresses.extend(self.more_addresses.iter().map(|a| address(&a.kind, a)));
        let pages: Vec<Value> =
            self.pages.iter().filter(|x| !x.value.trim().is_empty()).map(|x| json!({"value": x.value.trim(), "kind": x.kind})).collect();
        let ims: Vec<&str> = self.ims.iter().map(|x| x.trim()).filter(|x| !x.is_empty()).collect();
        let mut p = json!({
            "name": self.name.trim(),
            "prefix": self.prefix.trim(),
            "given": self.given.trim(),
            "middle": self.middle.trim(),
            "family": self.family.trim(),
            "suffix": self.suffix.trim(),
            "emails": emails,
            "phones": phones,
            "addresses": addresses,
            "birthday": self.birthday.trim(),
            "org": self.org.trim(),
            "department": self.department.trim(),
            "office": self.office.trim(),
            "title": self.title.trim(),
            "profession": self.profession.trim(),
            "manager": self.manager.trim(),
            "assistant": self.assistant.trim(),
            "webPages": pages,
            "ims": ims,
            "nickname": self.nickname.trim(),
            "spouse": self.spouse.trim(),
            "anniversary": self.anniversary.trim(),
            "note": self.note,
        });
        if let Some(u) = &self.uid {
            p = crate::people::picking::about(u, p);
        }
        if self.photo_changed {
            p["photo"] = json!(self.photo.as_deref().map_or_else(String::new, picture::data_uri));
        }
        p
    }

    /// The full name typed (it was `was`): its first and last names from it, while the parts
    /// were none or those of the name before, as Outlook fills them in from Full Name ("Ann
    /// Lee", or "Lee, Ann").
    pub(crate) fn name_typed(&mut self, was: &str) {
        let others = [&self.middle, &self.prefix, &self.suffix].iter().any(|x| !x.trim().is_empty());
        let now = (self.given.trim(), self.family.trim());
        if others || !(now == ("", "") || now == first_and_last(was)) {
            return;
        }
        let (given, family) = first_and_last(&self.name);
        (self.given, self.family) = (given.to_string(), family.to_string());
        self.made = self.composed();
    }

    /// The full name following its parts, while it's empty or what they made.
    pub(crate) fn follow_parts(&mut self) {
        let now = self.composed();
        if now != self.made && (self.name.trim().is_empty() || self.name.trim() == self.made) {
            self.name.clone_from(&now);
        }
        self.made = now;
    }

    /// The name its parts make, as Outlook's Full Name: prefix, first, middle and last names,
    /// suffix.
    fn composed(&self) -> String {
        [&self.prefix, &self.given, &self.middle, &self.family, &self.suffix]
            .into_iter()
            .map(|x| x.trim())
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A full name's first and last names: the last word is the last name, or what's before a comma.
fn first_and_last(name: &str) -> (&str, &str) {
    let name = name.trim();
    match name.split_once(',') {
        Some((family, given)) => (given.trim(), family.trim()),
        None => name.rsplit_once(char::is_whitespace).map_or((name, ""), |(g, f)| (g.trim(), f.trim())),
    }
}

/// A "+ Add …" link under a list's rows, lined up with the fields. `true`: it was pressed.
fn add_link(ui: &mut Ui, t: &Tokens, what: &str) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        ui.add_space(LABEL_W);
        let text = RichText::new(format!("+ {}", tl!(what))).color(t.accent);
        clicked = ui.add(egui::Button::new(text).frame(false)).clicked();
    });
    ui.add_space(8.0);
    clicked
}

/// The name's parts, as Outlook's Full Name button shows them: the title before it, first,
/// middle and last names, the suffix (a title or degree as wide as one).
fn name_rows(ui: &mut Ui, t: &Tokens, f: &mut ContactForm) {
    for (label, value, width) in [
        ("Prefix", &mut f.prefix, 140.0),
        ("First name", &mut f.given, f32::INFINITY),
        ("Middle name", &mut f.middle, f32::INFINITY),
        ("Last name", &mut f.family, f32::INFINITY),
        ("Suffix", &mut f.suffix, 140.0),
    ] {
        form_row(ui, t, false, None, label, |ui| {
            field(ui, value, "", width);
        });
    }
}

/// The web pages, each with its kind, and the IM addresses: one row each, an empty one more once
/// asked for (one of each, empty, when there's none).
fn web_rows(ui: &mut Ui, t: &Tokens, f: &mut ContactForm) {
    if f.pages.is_empty() {
        f.pages.push(Typed::default());
    }
    for (i, page) in f.pages.iter_mut().enumerate() {
        form_row(ui, t, false, None, "Web page", |ui| {
            field(ui, &mut page.value, "", (ui.available_width() - 128.0).max(120.0));
            // A kind the form has no name for shows as Other and stays until another is chosen.
            let shown = PAGE_KINDS.iter().position(|(_, k)| *k == page.kind).unwrap_or(2);
            let name = |i: usize| crate::i18n::tc("kind", PAGE_KINDS.get(i).map_or("Other", |(n, _)| *n));
            egui::ComboBox::from_id_salt(("contact-page-kind", i))
                .width(120.0)
                .selected_text(name(shown))
                .show_ui(ui, |ui| {
                    for (j, (_, kind)) in PAGE_KINDS.iter().enumerate() {
                        if ui.selectable_label(shown == j, name(j)).clicked() {
                            page.kind = (*kind).to_string();
                        }
                    }
                })
                .response
                .accessible_name(tl!("Web page"));
        });
    }
    if f.pages.iter().all(|p| !p.value.trim().is_empty()) && add_link(ui, t, "Add web page") {
        f.pages.push(Typed::default());
    }
    if f.ims.is_empty() {
        f.ims.push(String::new());
    }
    for im in &mut f.ims {
        form_row(ui, t, false, None, "IM address", |ui| {
            field(ui, im, "", f32::INFINITY);
        });
    }
    if f.ims.iter().all(|x| !x.trim().is_empty()) && add_link(ui, t, "Add IM address") {
        f.ims.push(String::new());
    }
}

/// `pictures`: the contact keeps a picture where it's saved (not in a Microsoft 365 account's
/// contacts), so one can be added. `own_window`: the form fills a window of its own, not a dialog.
pub fn contact(ui: &mut Ui, f: &mut ContactForm, pictures: bool, own_window: bool, t: &Tokens, acts: &mut Vec<Action>) -> bool {
    if own_window {
        ui.set_width(ui.available_width());
    } else {
        ui.set_width(560.0);
    }
    // The person's initials once a name is typed, as the people list shows them.
    let initials: String = f.name.split_whitespace().filter_map(|w| w.chars().next()).take(2).collect::<String>().to_uppercase();
    let badge = if initials.is_empty() { Ok(Icon::Person) } else { Err(initials) };
    let title = if f.uid.is_some() { "Edit contact" } else { "New contact" };
    match picture::portrait(ui, f.shown_photo()) {
        Some(photo) => form_header_photo(ui, t, &photo, title),
        None => form_header(ui, t, badge, title),
    }
    if pictures {
        picture::row(ui, t, f, acts);
    }
    // In its window, the fields take what the buttons leave.
    let tall = if own_window { ui.available_height() - 64.0 } else { ui.ctx().content_rect().height() * 0.62 };
    egui::ScrollArea::vertical().max_height(tall.max(260.0)).auto_shrink([false, true]).show(ui, |ui| {
        // Room on the right for the scroll bar, so it doesn't run over the fields.
        ui.set_max_width((ui.available_width() - 14.0).max(120.0));
        // Outlook's Full Name: a button beside it shows the name's parts.
        let was = f.name.clone();
        let parts = button_row(ui, t, ui.make_persistent_id("contact-full-name"), "Full name", tl!("Add name details"), |ui| {
            field(ui, &mut f.name, tl!("First and last name"), f32::INFINITY).accessible_name(tl!("Full name"));
        });
        if parts {
            f.parts_shown = !f.parts_shown;
        }
        if f.name != was {
            f.name_typed(&was);
        }
        if f.parts_shown {
            name_rows(ui, t, f);
        }
        f.follow_parts();
        form_row(ui, t, false, None, "Company", |ui| {
            field(ui, &mut f.org, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Job title", |ui| {
            field(ui, &mut f.title, "", f32::INFINITY);
        });
        // Outlook's other work details, kept by Exchange, CardDAV and a .pst alike.
        form_row(ui, t, false, None, "Department", |ui| {
            field(ui, &mut f.department, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Office", |ui| {
            field(ui, &mut f.office, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Profession", |ui| {
            field(ui, &mut f.profession, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Manager", |ui| {
            field(ui, &mut f.manager, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Assistant", |ui| {
            field(ui, &mut f.assistant, "", f32::INFINITY);
        });
        web_rows(ui, t, f);
        form_row(ui, t, false, None, "Nickname", |ui| {
            field(ui, &mut f.nickname, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Spouse", |ui| {
            field(ui, &mut f.spouse, "", f32::INFINITY);
        });
        form_row(ui, t, false, None, "Anniversary", |ui| {
            field(ui, &mut f.anniversary, tl!("YYYY-MM-DD"), 140.0);
        });
        for (i, label) in ["Email", "Email 2", "Email 3"].into_iter().enumerate() {
            if let Some(v) = f.emails.get_mut(i) {
                form_row(ui, t, false, None, label, |ui| {
                    field(ui, v, "", f32::INFINITY);
                });
            }
        }
        for (i, (label, _)) in PHONES.iter().enumerate() {
            if let Some(v) = f.phones.get_mut(i) {
                let label = match *label {
                    "Business" => "Business phone",
                    "Home" => "Home phone",
                    "Mobile" => "Mobile phone",
                    "Fax" => "Business fax",
                    _ => "Other phone",
                };
                form_row(ui, t, false, None, label, |ui| {
                    field(ui, v, "", f32::INFINITY);
                });
            }
        }
        // One address at a time, as Outlook's form: choose which.
        form_row(ui, t, false, None, "Address", |ui| {
            let shown = f.address_shown.min(2);
            let name = |i: usize| match i {
                0 => tl!("Business"),
                1 => crate::i18n::tc("kind", "Home"),
                _ => tl!("Other"),
            };
            egui::ComboBox::from_id_salt("contact-address").selected_text(name(shown)).show_ui(ui, |ui| {
                for i in 0..3 {
                    let filled = f.addresses.get(i).is_some_and(|a| !a.is_empty());
                    let label = if filled { format!("{} ✓", name(i)) } else { name(i).to_string() };
                    if ui.selectable_label(shown == i, label).clicked() {
                        f.address_shown = i;
                    }
                }
            });
        });
        let shown = f.address_shown.min(2);
        if let Some(a) = f.addresses.get_mut(shown) {
            form_row(ui, t, false, None, "Street", |ui| {
                area(ui, &mut a.street, "", 2).accessible_name(tl!("Street"));
            });
            form_row(ui, t, false, None, "Postal code", |ui| {
                field(ui, &mut a.postcode, "", 110.0);
                ui.label(RichText::new(tl!("City")).color(t.dim));
                field(ui, &mut a.city, "", f32::INFINITY);
            });
            form_row(ui, t, false, None, "State/Province", |ui| {
                field(ui, &mut a.region, "", f32::INFINITY);
            });
            form_row(ui, t, false, None, "Country/Region", |ui| {
                field(ui, &mut a.country, "", f32::INFINITY);
            });
        }
        form_row(ui, t, false, None, "Birthday", |ui| {
            field(ui, &mut f.birthday, tl!("YYYY-MM-DD"), 140.0);
        });
        form_row(ui, t, false, None, "Notes", |ui| {
            area(ui, &mut f.note, "", 3).accessible_name(tl!("Notes"));
        });
    });
    if let Some(e) = &f.error {
        ui.label(RichText::new(e).color(t.danger));
    }
    footer_rule(ui, t);
    let mut keep = true;
    let any_email = f.emails.iter().any(|e| !e.trim().is_empty());
    // A row of the buttons' height, right after the fields (a layout of its own would take
    // all the height left, the buttons in its middle).
    ui.allocate_ui_with_layout(vec2(ui.available_width(), 32.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if widgets::accent_button(ui, crate::icons::Icon::Person, "Save", t, !f.name.trim().is_empty() || any_email).clicked() {
            f.error = None;
            acts.push(Action::Submit(if f.uid.is_some() { "contact.update" } else { "contact.create" }, f.params()));
        }
        if ui.button(tl!("Cancel")).clicked() {
            keep = false;
        }
        // What the form holds, saved or not (upstream issue #329).
        if ui.button(tl!("Print")).clicked() {
            let name = if f.name.trim().is_empty() { f.emails.first().cloned().unwrap_or_default() } else { f.name.trim().to_string() };
            acts.push(Action::PrintForm(crate::PrintForm { name, id: "contact.exportPdf", params: f.params() }));
        }
    });
    keep
}
