// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One CSV record becomes one card, with typed values collected by their Google slot.

use std::collections::{BTreeMap, HashSet};

use super::super::{Card, MAX_CARD_ADDRESSES, MAX_CARD_EMAILS, MAX_CARD_LINKS, MAX_CARD_PHONES, PostalAddress, Typed, card_categories};
use super::columns::{Binding, Column, Kind, Part, Target};
use super::dates::Dates;
use super::{marks, text};
use crate::addr::is_valid_email;

/// A text's words, folded, each between two spaces: whether one says another is whether it holds
/// it, whatever the case, the commas and the lines.
fn in_words(text: &str) -> String {
    let folded = crate::search::fold_word(text);
    let mut out = String::from(" ");
    for word in folded.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()) {
        out.push_str(word);
        out.push(' ');
    }
    out
}

/// A postal address as its columns give it: the street's lines by their number, and the box.
#[derive(Default)]
struct Address {
    kind: String,
    /// The whole of it as Google writes it once more, for a file that has no more than that.
    formatted: String,
    /// The lines of its `Address` columns, and the name of the first.
    written: BTreeMap<u8, String>,
    column: String,
    lines: BTreeMap<u8, String>,
    po_box: String,
    city: String,
    region: String,
    postcode: String,
    country: String,
}

impl Address {
    /// The card's: a line for each of the street's that holds something, then the box, said to be
    /// one when it's a number alone. And what its `Address` says that the street's own columns
    /// don't: it's supposed to be the whole address once more, as Google seems to write it.
    fn finish(self) -> (PostalAddress, Option<String>) {
        let mut lines: Vec<String> = self.lines.into_values().collect();
        let mut written: Vec<String> = self.written.into_values().collect();
        if lines.is_empty() {
            lines = std::mem::take(&mut written);
        }
        let whole = in_words(&written.join("\n"));
        let repeated = lines.iter().all(|line| whole.contains(&in_words(line)));
        let other = (!written.is_empty() && !repeated).then(|| written.join("\n"));
        if !self.po_box.is_empty() {
            let number = !self.po_box.chars().any(char::is_alphabetic);
            lines.push(if number { format!("PO Box {}", self.po_box.trim()) } else { self.po_box });
        }
        if lines.is_empty() && [&self.city, &self.region, &self.postcode, &self.country].iter().all(|part| part.is_empty()) {
            lines.push(self.formatted);
        }
        let address = PostalAddress {
            kind: self.kind,
            street: text::bounded(&lines.join("\n")),
            city: self.city,
            region: self.region,
            postcode: self.postcode,
            country: self.country,
        };
        (address, other)
    }
}

/// What Google puts between the values of one cell.
const BETWEEN: &str = " ::: ";

/// The longest middle name, title or suffix kept as one, in bytes: a third of what a card keeps of
/// them ([`Card::name_rest`]) holds it even with each character escaped.
const MAX_PART: usize = 160;

/// The longest name of a number's or an address's kind kept, in characters.
const MAX_LABEL: usize = 64;

/// The values of a cell, each by its order there: one as it's written, or several.
fn values(cell: &str) -> impl Iterator<Item = (usize, &str)> {
    let several = cell.contains(BETWEEN);
    cell.split(BETWEEN).map(move |value| if several { value.trim() } else { value }).enumerate().filter(|(_, value)| !value.is_empty())
}

/// Values by their column's place, then by their order there: two columns of one place, or
/// several values in one cell, follow each other.
type Places = BTreeMap<(usize, usize), Typed>;

#[derive(Default)]
struct Builder {
    card: Card,
    emails: Places,
    phones: Places,
    web: Places,
    addresses: BTreeMap<(usize, usize), Address>,
    labels: BTreeMap<(Target, usize), String>,
    additional: String,
    prefix: String,
    suffix: String,
    file_as: Option<(usize, String)>,
    initials: Option<(String, String)>,
    /// How each address is shown, by its slot, with its column's name.
    email_names: BTreeMap<usize, (String, String)>,
    /// What the card has no place for, with its column's name: the end of its note.
    notes: Vec<String>,
    dates: Dates,
    read: Record,
}

/// What reading a record gave beside its card.
#[derive(Default)]
pub(super) struct Record {
    /// The columns, by their place, that hold something the card doesn't have.
    pub(super) left: Vec<usize>,
    /// The bytes of the columns' names and labels said again in its note.
    pub(super) said: usize,
}

/// A word as it's compared: its letters and digits, without case or accents.
fn fold(word: &str) -> String {
    crate::search::fold_word(word).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// The address at the end of a name it's shown by, between brackets.
fn in_brackets(shown: &str) -> Option<&str> {
    let (_, last) = shown.trim_end().strip_suffix(')')?.rsplit_once('(')?;
    Some(last.trim()).filter(|address| is_valid_email(address))
}

/// The kind a label says, `None` when it's a name someone made up.
fn kind_of(label: &str) -> Option<&'static str> {
    Some(match fold(label).as_str() {
        "" | "other" | "autre" | "main" | "principal" => "",
        "work" | "business" | "voice" | "professionnel" | "professionnelle" | "travail" => "work",
        "home" | "personal" | "domicile" | "personnel" | "personnelle" => "home",
        "cell" | "mobile" | "portable" => "cell",
        "fax" | "telecopie" | "workfax" | "homefax" | "mainfax" | "otherfax" => "fax",
        "pager" | "teleavertisseur" => "pager",
        _ => return None,
    })
}

impl Builder {
    /// The kind of a cell's `nth` value, and the label it has when that says none we know.
    fn kind(&self, rule: Kind, nth: usize) -> (String, Option<String>) {
        match rule {
            Kind::Fixed(kind) => (kind.to_string(), None),
            Kind::Label(target, slot) => {
                let labels = self.labels.get(&(target, slot)).map(String::as_str).unwrap_or_default();
                // A label for each value, or one for all.
                let label = labels.split(BETWEEN).nth(nth).or_else(|| labels.split(BETWEEN).next()).unwrap_or_default();
                match kind_of(label) {
                    Some(kind) => (kind.to_string(), None),
                    None => (String::new(), Some(label.trim().chars().take(MAX_LABEL).collect())),
                }
            }
        }
    }

    /// Keep in the note what has no place of its own, with the name of its column.
    fn note(&mut self, column: &str, value: &str) {
        if !value.trim().is_empty() {
            self.read.said = self.read.said.saturating_add(column.len());
            self.notes.push(format!("{column}: {value}"));
        }
    }

    /// A field that holds one value: the first column's to give one, another's goes to the note.
    fn once(&mut self, column: &Column, value: String, place: impl FnOnce(&mut Self) -> &mut String) {
        let place = place(self);
        if place.is_empty() {
            *place = value;
        } else if *place != value {
            self.note(&column.name, &value);
        }
    }

    fn date(&mut self, column: &Column, value: &str, anniversary: bool) {
        // Outlook writes `0/0/00` for a date nobody gave.
        let day = value.split_once('T').map_or(value, |(day, _)| day);
        if day.contains('0') && day.chars().all(|c| c == '0' || !c.is_alphanumeric()) {
            return;
        }
        match self.dates.read(value) {
            Some(date) => self.once(column, date, |b| if anniversary { &mut b.card.anniversary } else { &mut b.card.birthday }),
            None => self.note(&column.name, value),
        }
    }

    /// The card's categories; what it can't hold, too many or too long, goes to the note.
    /// Google's own groups, written with a star (`* myContacts`), say nothing of the person.
    fn categories(&mut self, column: &Column, value: &str, groups: bool) {
        let old = std::mem::take(&mut self.card.categories);
        let names = super::categories::split(value);
        let own = |name: &&str| !name.is_empty() && !(groups && name.starts_with('*'));
        let named = || names.iter().map(|name| name.trim()).filter(own);
        self.card.categories = card_categories(old.iter().map(String::as_str).chain(named()));
        let kept = &self.card.categories;
        let over: Vec<&str> = named().filter(|name| !kept.iter().any(|k| k.eq_ignore_ascii_case(name))).collect();
        self.note(&column.name, &over.join(", "));
    }

    /// A cell's addresses, numbers or web pages; those that can't be the card's go to the note.
    fn typed(&mut self, column: &Column, target: Target, slot: usize, rule: Kind, cell: &str) {
        let mut over = Vec::new();
        for (nth, value) in values(cell) {
            if !self.keep(target, slot, rule, nth, value) {
                over.push(value.trim());
            }
        }
        self.note(&column.name, &over.join(", "));
    }

    /// Whether `value`, the `nth` of its cell, is on the card, put there or there already.
    fn keep(&mut self, target: Target, slot: usize, rule: Kind, nth: usize, value: &str) -> bool {
        if value.trim().is_empty() {
            return true;
        }
        // What isn't an address would have the whole card refused. Exchange's own name for one
        // (`/o=…/cn=…`) has it beside, between brackets in the name it's shown by.
        let shown = self.email_names.get(&slot).filter(|_| target == Target::Email).and_then(|(_, shown)| in_brackets(shown));
        let value = match (target, shown) {
            (Target::Email, _) if is_valid_email(value) => value.trim(),
            (Target::Email, Some(address)) if value.trim_start().starts_with('/') => address,
            (Target::Email, _) => return false,
            _ => value,
        };
        let value = value.to_string();
        let (there, most) = match target {
            Target::Email => (&self.emails, MAX_CARD_EMAILS),
            Target::Phone => (&self.phones, MAX_CARD_PHONES),
            Target::Web => (&self.web, MAX_CARD_LINKS),
            Target::Address => return false,
        };
        let here = there.range((slot, 0)..=(slot, usize::MAX));
        let place = (slot, here.clone().count());
        if here.map(|(_, typed)| typed).any(|typed| typed.value == value) {
            return true;
        }
        if there.len() >= most {
            return false;
        }
        // The label is looked at for a value that is kept, not for each of a long cell.
        let (kind, label) = self.kind(rule, nth);
        let typed = Typed { value: value.clone(), kind };
        match target {
            Target::Email => self.emails.insert(place, typed),
            Target::Phone => self.phones.insert(place, typed),
            Target::Web => self.web.insert(place, typed),
            Target::Address => None,
        };
        if let Some(label) = label {
            self.note(&label, &value);
        }
        true
    }

    /// A part of a cell's addresses: the first of each part make the first address.
    fn address(&mut self, column: &Column, slot: usize, rule: Kind, part: Part, cell: &str) {
        let cell = cell.replace("\r\n", "\n");
        let mut over = Vec::new();
        for (nth, value) in values(&cell) {
            if !self.addresses.contains_key(&(slot, nth)) && self.addresses.len() >= MAX_CARD_ADDRESSES {
                over.push(value);
                continue;
            }
            let (kind, _) = self.kind(rule, nth);
            let address = self.addresses.entry((slot, nth)).or_default();
            if !kind.is_empty() {
                address.kind = kind;
            }
            let place = match part {
                Part::Street(line) => address.lines.entry(line).or_default(),
                Part::Address(line) => {
                    if address.column.is_empty() {
                        address.column.clone_from(&column.name);
                    }
                    address.written.entry(line).or_default()
                }
                Part::Formatted => &mut address.formatted,
                Part::PoBox => &mut address.po_box,
                Part::City => &mut address.city,
                Part::Region => &mut address.region,
                Part::Postcode => &mut address.postcode,
                Part::Country => &mut address.country,
            };
            if place.is_empty() {
                *place = value.to_string();
            } else if *place != value {
                over.push(value);
            }
        }
        self.note(&column.name, &over.join(", "));
    }

    /// A field that holds one value, from a cell that may hold several.
    fn first_of(&mut self, column: &Column, cell: &str, place: impl FnOnce(&mut Self) -> &mut String) {
        if !cell.contains(BETWEEN) {
            return self.once(column, cell.to_string(), place);
        }
        let mut all = values(cell).map(|(_, value)| value);
        let first = all.next().unwrap_or_default().to_string();
        let others = all.collect::<Vec<_>>().join(", ");
        self.once(column, first, place);
        self.note(&column.name, &others);
    }

    fn value(&mut self, at: usize, column: &Column, raw: &str) {
        let binding = column.binding;
        if matches!(binding, Binding::Label(_, _) | Binding::EmailName(_)) {
            return;
        }
        let is_name = matches!(
            binding,
            Binding::DisplayName
                | Binding::FileAs
                | Binding::Given
                | Binding::Additional
                | Binding::Family
                | Binding::Prefix
                | Binding::Suffix
                | Binding::Org
                | Binding::Manager
                | Binding::Assistant
                | Binding::Nickname
                | Binding::Spouse
        );
        let value = text::clean(raw, is_name);
        if value.is_empty() {
            return;
        }
        match binding {
            // A name's other parts are short on a card, which would cut a longer one.
            Binding::Additional | Binding::Prefix | Binding::Suffix if value.len() > MAX_PART => self.note(&column.name, &value),
            Binding::DisplayName => self.once(column, value, |b| &mut b.card.name),
            Binding::FileAs => self.file_as = Some((at, value)),
            Binding::Given => self.once(column, value, |b| &mut b.card.given),
            Binding::Additional => self.once(column, value, |b| &mut b.additional),
            Binding::Family => self.once(column, value, |b| &mut b.card.family),
            Binding::Prefix => self.once(column, value, |b| &mut b.prefix),
            Binding::Suffix => self.once(column, value, |b| &mut b.suffix),
            Binding::Org => self.first_of(column, &value, |b| &mut b.card.org),
            Binding::Department => self.first_of(column, &value, |b| &mut b.card.department),
            Binding::Title | Binding::AnyTitle => self.first_of(column, &value, |b| &mut b.card.title),
            Binding::Profession => self.once(column, value, |b| &mut b.card.profession),
            Binding::Office => self.once(column, value, |b| &mut b.card.office),
            Binding::Manager => self.once(column, value, |b| &mut b.card.manager),
            Binding::Assistant => self.once(column, value, |b| &mut b.card.assistant),
            Binding::Nickname => self.once(column, value, |b| &mut b.card.nickname),
            Binding::Spouse => self.once(column, value, |b| &mut b.card.spouse),
            // (Outlook ends one with empty lines.)
            Binding::Note => self.once(column, value.trim_end().to_string(), |b| &mut b.card.note),
            Binding::Initials => self.initials = Some((column.name.clone(), value)),
            Binding::Noted(usual) => {
                if !usual.contains(&fold(&value).as_str()) {
                    self.note(&column.name, &value);
                }
            }
            Binding::Categories => self.categories(column, &value, false),
            Binding::Labels => self.categories(column, &value, true),
            Binding::Birthday => self.date(column, &value, false),
            Binding::Anniversary => self.date(column, &value, true),
            Binding::Private => self.card.private |= matches!(fold(&value).as_str(), "true" | "vrai" | "yes" | "oui" | "1"),
            Binding::Sensitivity => match fold(&value).as_str() {
                "private" | "prive" | "confidential" | "confidentiel" => self.card.private = true,
                "normal" | "normale" => {}
                _ => self.note(&column.name, &value),
            },
            Binding::Email(slot, kind) => self.typed(column, Target::Email, slot, kind, &value),
            Binding::Phone(slot, kind) => self.typed(column, Target::Phone, slot, kind, &value),
            Binding::Web(slot, kind) => self.typed(column, Target::Web, slot, kind, &value),
            Binding::Address(slot, kind, part) => self.address(column, slot, kind, part, &value),
            Binding::Label(_, _) | Binding::EmailName(_) => {}
        }
    }

    /// Outlook writes everyone's initials, and shows each address by the name and the address once
    /// more: noted only when they say something else.
    fn said_again(&mut self) {
        let names = [&self.card.given, &self.additional, &self.card.family].map(|name| in_words(name));
        if let Some((column, initials)) = self.initials.take() {
            let first =
                |names: &[String]| names.iter().flat_map(|name| name.split_whitespace()).filter_map(|word| word.chars().next()).collect::<String>();
            let [given, _, family] = names.clone();
            let (whole, short) = (first(&names), first(&[given, family]));
            if ![whole, short].contains(&fold(&initials)) {
                self.note(&column, &initials);
            }
        }
        let c = &self.card;
        let mut said = in_words(&[&c.name, &self.prefix, &self.suffix, &c.nickname, &c.org].map(|x| x.as_str()).join(" "));
        said.push_str(&names.concat());
        for email in self.emails.values() {
            said.push_str(&in_words(&email.value));
        }
        let said: HashSet<&str> = said.split_whitespace().collect();
        for (column, shown) in std::mem::take(&mut self.email_names).into_values() {
            if !in_words(&shown).split_whitespace().all(|word| said.contains(word)) {
                self.note(&column, &shown);
            }
        }
    }

    fn finish(mut self) -> Option<(Card, Record)> {
        self.card.set_name_extras(&self.additional, &self.prefix, &self.suffix);
        if let Some((at, name)) = self.file_as.take() {
            if [&self.card.name, &self.card.given, &self.card.family].iter().all(|x| x.trim().is_empty()) {
                self.card.name = name;
            } else if name.trim() != self.card.display() {
                self.read.left.push(at);
            }
        }
        self.said_again();
        for mut address in std::mem::take(&mut self.addresses).into_values() {
            let column = std::mem::take(&mut address.column);
            let (address, other) = address.finish();
            self.card.addresses.push(address);
            if let Some(other) = other {
                self.note(&column, &other);
            }
        }
        if !self.notes.is_empty() {
            let own = std::mem::take(&mut self.card.note);
            let lines: Vec<String> = Some(own).filter(|note| !note.is_empty()).into_iter().chain(std::mem::take(&mut self.notes)).collect();
            self.card.note = text::bounded(&lines.join("\n"));
        }
        // As a note is read: what was added to it can end with blanks too.
        self.card.note.truncate(self.card.note.trim_end().len());
        self.card.emails = self.emails.into_values().collect();
        self.card.phones = self.phones.into_values().collect();
        self.card.web_pages = self.web.into_values().collect();
        // Nobody without a name, an address or a number: a company alone is no contact, and one
        // with an address goes by its own name. (Each has a name to show, or the engine would
        // refuse the card.)
        let c = &self.card;
        let somebody = [&c.name, &c.given, &c.family, &self.additional, &c.nickname].iter().any(|name| !name.trim().is_empty())
            || !(c.emails.is_empty() && c.phones.is_empty())
            || c.addresses.iter().any(|address| !address.is_empty());
        if !somebody || c.display().is_empty() {
            return None;
        }
        Some((self.card, self.read))
    }
}

/// Read one record: its card, and what is left out of it. Label columns are collected first, so they can follow their values.
pub(super) fn card(fields: &[String], columns: &[Option<Column>], dates: Dates) -> Option<(Card, Record)> {
    let mut builder = Builder { dates, ..Default::default() };
    for (value, column) in fields.iter().zip(columns) {
        let Some(column) = column else { continue };
        if let Binding::EmailName(slot) = column.binding {
            let shown = text::clean(&marks::unprotect(value), true);
            if !shown.trim().is_empty() {
                builder.email_names.entry(slot).or_insert_with(|| (column.name.clone(), shown));
            }
        }
        if let Binding::Label(target, slot) = column.binding {
            let label = text::clean(&marks::unprotect(value), true).chars().take(MAX_LABEL * MAX_CARD_PHONES).collect();
            builder.labels.insert((target, slot), label);
        }
    }
    for (at, value) in fields.iter().enumerate() {
        match columns.get(at).and_then(Option::as_ref) {
            Some(column) => builder.value(at, column, &marks::unprotect(value)),
            None if value.trim().is_empty() => {}
            None => builder.read.left.push(at),
        }
    }
    builder.finish()
}
