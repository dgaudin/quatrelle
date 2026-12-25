// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook's English columns, UTF-8 with its mark, and CRLF records.

use std::borrow::Cow;

use super::super::Card;
use super::MAX_CARDS;
use super::columns::Part;
use super::text;

#[derive(Clone, Copy)]
enum Field {
    Given,
    Additional,
    Family,
    DisplayName,
    Prefix,
    Suffix,
    Org,
    Department,
    Title,
    Profession,
    Office,
    Manager,
    Assistant,
    Nickname,
    Spouse,
    Address(&'static str, Part),
    Phone(&'static str, usize),
    Email(usize),
    Web(usize),
    Birthday,
    Anniversary,
    Private,
    Categories,
    Note,
}

const FIELDS: &[(Field, &str)] = &[
    (Field::Given, "First Name"),
    (Field::Additional, "Middle Name"),
    (Field::Family, "Last Name"),
    (Field::DisplayName, "Display Name"),
    (Field::Prefix, "Title"),
    (Field::Suffix, "Suffix"),
    (Field::Org, "Company"),
    (Field::Department, "Department"),
    (Field::Title, "Job Title"),
    (Field::Profession, "Profession"),
    (Field::Office, "Office Location"),
    (Field::Manager, "Manager's Name"),
    (Field::Assistant, "Assistant's Name"),
    (Field::Nickname, "Nickname"),
    (Field::Spouse, "Spouse"),
    (Field::Address("work", Part::Street(0)), "Business Street"),
    (Field::Address("work", Part::City), "Business City"),
    (Field::Address("work", Part::Region), "Business State"),
    (Field::Address("work", Part::Postcode), "Business Postal Code"),
    (Field::Address("work", Part::Country), "Business Country/Region"),
    (Field::Address("home", Part::Street(0)), "Home Street"),
    (Field::Address("home", Part::City), "Home City"),
    (Field::Address("home", Part::Region), "Home State"),
    (Field::Address("home", Part::Postcode), "Home Postal Code"),
    (Field::Address("home", Part::Country), "Home Country/Region"),
    (Field::Address("other", Part::Street(0)), "Other Street"),
    (Field::Address("other", Part::City), "Other City"),
    (Field::Address("other", Part::Region), "Other State"),
    (Field::Address("other", Part::Postcode), "Other Postal Code"),
    (Field::Address("other", Part::Country), "Other Country/Region"),
    (Field::Phone("home", 0), "Home Phone"),
    (Field::Phone("home", 1), "Home Phone 2"),
    (Field::Phone("work", 0), "Business Phone"),
    (Field::Phone("work", 1), "Business Phone 2"),
    (Field::Phone("cell", 0), "Mobile Phone"),
    (Field::Phone("cell", 1), "Mobile Phone 2"),
    (Field::Phone("fax", 0), "Home Fax"),
    (Field::Phone("fax", 1), "Business Fax"),
    (Field::Phone("pager", 0), "Pager"),
    (Field::Phone("", 0), "Other Phone"),
    (Field::Phone("", 1), "Other Phone 2"),
    (Field::Email(0), "E-mail Address"),
    (Field::Email(1), "E-mail 2 Address"),
    (Field::Email(2), "E-mail 3 Address"),
    (Field::Web(0), "Web Page"),
    (Field::Web(1), "Web Page 2"),
    (Field::Birthday, "Birthday"),
    (Field::Anniversary, "Anniversary"),
    (Field::Private, "Private"),
    (Field::Categories, "Categories"),
    (Field::Note, "Notes"),
];

impl Field {
    fn is_name(self) -> bool {
        matches!(
            self,
            Self::Given
                | Self::Additional
                | Self::Family
                | Self::DisplayName
                | Self::Prefix
                | Self::Suffix
                | Self::Org
                | Self::Manager
                | Self::Assistant
                | Self::Nickname
                | Self::Spouse
        )
    }
}

fn address_part(address: &super::super::PostalAddress, part: Part) -> &str {
    match part {
        Part::Street(_) | Part::PoBox | Part::Formatted => &address.street,
        Part::City => &address.city,
        Part::Region => &address.region,
        Part::Postcode => &address.postcode,
        Part::Country => &address.country,
    }
}

fn value<'a>(card: &'a Card, field: Field) -> Cow<'a, str> {
    match field {
        Field::Given => Cow::Borrowed(&card.given),
        Field::Family => Cow::Borrowed(&card.family),
        Field::DisplayName => Cow::Borrowed(&card.name),
        Field::Org => Cow::Borrowed(&card.org),
        Field::Department => Cow::Borrowed(&card.department),
        Field::Title => Cow::Borrowed(&card.title),
        Field::Profession => Cow::Borrowed(&card.profession),
        Field::Office => Cow::Borrowed(&card.office),
        Field::Manager => Cow::Borrowed(&card.manager),
        Field::Assistant => Cow::Borrowed(&card.assistant),
        Field::Nickname => Cow::Borrowed(&card.nickname),
        Field::Spouse => Cow::Borrowed(&card.spouse),
        Field::Additional => Cow::Owned(card.name_extras().first().cloned().unwrap_or_default()),
        Field::Prefix => Cow::Owned(card.name_extras().get(1).cloned().unwrap_or_default()),
        Field::Suffix => Cow::Owned(card.name_extras().get(2).cloned().unwrap_or_default()),
        Field::Address(kind, part) => {
            Cow::Borrowed(card.addresses.iter().find(|address| address.kind == kind).map(|address| address_part(address, part)).unwrap_or_default())
        }
        Field::Phone(kind, nth) => {
            Cow::Borrowed(card.phones.iter().filter(|phone| phone.kind == kind).nth(nth).map(|phone| phone.value.as_str()).unwrap_or_default())
        }
        Field::Email(index) => Cow::Borrowed(card.emails.get(index).map(|email| email.value.as_str()).unwrap_or_default()),
        Field::Web(index) => Cow::Borrowed(card.web_pages.get(index).map(|page| page.value.as_str()).unwrap_or_default()),
        Field::Birthday => Cow::Borrowed(&card.birthday),
        Field::Anniversary => Cow::Borrowed(&card.anniversary),
        // Said only of those that are: an address book shared with others doesn't show them.
        Field::Private => Cow::Borrowed(if card.private { "True" } else { "" }),
        Field::Categories => Cow::Owned(card.categories.join(", ")),
        Field::Note => Cow::Borrowed(&card.note),
    }
}

/// Whether `added` more bytes fit under `max` (`None`: no output cap).
fn room(out: &str, max: Option<usize>, added: usize) -> bool {
    max.is_none_or(|max| added <= max.saturating_sub(out.len()))
}

/// Write one case, quoting exactly what RFC 4180 requires and marking spreadsheet formulas first.
/// False means the output cap would be exceeded; nothing of this case is appended then.
fn push_field(out: &mut String, value: &str, name: bool, first: bool, max: Option<usize>) -> bool {
    let cleaned = text::clean(value, name);
    let protected = text::protect(&cleaned);
    let quoted = protected.contains([',', '"', '\r', '\n']);
    let quotes = protected.chars().filter(|c| *c == '"').count();
    let added = protected.len().saturating_add(quotes).saturating_add(if quoted { 2 } else { 0 }).saturating_add(if first { 0 } else { 1 });
    if !room(out, max, added) {
        return false;
    }
    if !first {
        out.push(',');
    }
    if quoted {
        out.push('"');
    }
    for c in protected.chars() {
        if c == '"' {
            out.push('"');
        }
        out.push(c);
    }
    if quoted {
        out.push('"');
    }
    true
}

fn end_record(out: &mut String, max: Option<usize>) -> bool {
    if !room(out, max, 2) {
        return false;
    }
    out.push_str("\r\n");
    true
}

fn write_impl(cards: &[Card], out: &mut String, max: Option<usize>) -> bool {
    for (index, (_, header)) in FIELDS.iter().enumerate() {
        if !push_field(out, header, false, index == 0, max) {
            return false;
        }
    }
    if !end_record(out, max) {
        return false;
    }
    cards.iter().take(MAX_CARDS).all(|card| write_line(card, out, max))
}

fn write_line(card: &Card, out: &mut String, max: Option<usize>) -> bool {
    for (index, (field, _)) in FIELDS.iter().enumerate() {
        if !push_field(out, &value(card, *field), field.is_name(), index == 0, max) {
            return false;
        }
    }
    end_record(out, max)
}

/// A card's line alone, without the columns' names: what a file says of it, to tell whether
/// another line says the same.
pub fn line(card: &Card) -> String {
    let mut out = String::new();
    write_line(card, &mut out, None);
    out
}

/// Write cards in the common Outlook shape. A CSV has no place for a vCard UID, photo or unknown
/// properties; those are deliberately not invented here. At most [`MAX_CARDS`] are written.
pub fn write(cards: &[Card]) -> String {
    let mut out = String::from("\u{feff}");
    write_impl(cards, &mut out, None);
    out
}

/// [`write`], but `None` rather than an output longer than `max_bytes` or past [`MAX_CARDS`].
/// The mark and every delimiter and line ending count towards the limit.
pub fn write_bounded(cards: &[Card], max_bytes: usize) -> Option<String> {
    if cards.len() > MAX_CARDS {
        return None;
    }
    let mut out = String::from("\u{feff}");
    if write_impl(cards, &mut out, Some(max_bytes)) { Some(out) } else { None }
}
