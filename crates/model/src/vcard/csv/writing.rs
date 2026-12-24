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
    Categories,
    Note,
}

const FIELDS: &[(Field, &str)] = &[
    (Field::Given, "First Name"),
    (Field::Additional, "Middle Name"),
    (Field::Family, "Last Name"),
    (Field::DisplayName, "Display Name"),
    (Field::Prefix, "Name Prefix"),
    (Field::Suffix, "Name Suffix"),
    (Field::Org, "Company"),
    (Field::Department, "Department"),
    (Field::Title, "Job Title"),
    (Field::Profession, "Profession"),
    (Field::Office, "Office Location"),
    (Field::Manager, "Manager's Name"),
    (Field::Assistant, "Assistant's Name"),
    (Field::Nickname, "Nickname"),
    (Field::Spouse, "Spouse"),
    (Field::Address("work", Part::Street), "Business Street"),
    (Field::Address("work", Part::City), "Business City"),
    (Field::Address("work", Part::Region), "Business State"),
    (Field::Address("work", Part::Postcode), "Business Postal Code"),
    (Field::Address("work", Part::Country), "Business Country"),
    (Field::Address("home", Part::Street), "Home Street"),
    (Field::Address("home", Part::City), "Home City"),
    (Field::Address("home", Part::Region), "Home State"),
    (Field::Address("home", Part::Postcode), "Home Postal Code"),
    (Field::Address("home", Part::Country), "Home Country"),
    (Field::Address("other", Part::Street), "Other Street"),
    (Field::Address("other", Part::City), "Other City"),
    (Field::Address("other", Part::Region), "Other State"),
    (Field::Address("other", Part::Postcode), "Other Postal Code"),
    (Field::Address("other", Part::Country), "Other Country"),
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
        Part::Street | Part::Street2 | Part::Formatted => &address.street,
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
        Field::Categories => Cow::Owned(card.categories.join(", ")),
        Field::Note => Cow::Borrowed(&card.note),
    }
}

/// Write one case, quoting exactly what RFC 4180 requires and marking spreadsheet formulas first.
fn push_field(out: &mut String, value: &str, name: bool, first: bool) {
    if !first {
        out.push(',');
    }
    let cleaned = text::clean(value, name);
    let protected = text::protect(&cleaned);
    let quoted = protected.contains([',', '"', '\r', '\n']);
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
}

/// Write cards in the common Outlook shape. A CSV has no place for a vCard UID, photo or unknown
/// properties; those are deliberately not invented here.
pub fn write(cards: &[Card]) -> String {
    let mut out = String::from("\u{feff}");
    for (index, (_, header)) in FIELDS.iter().enumerate() {
        push_field(&mut out, header, false, index == 0);
    }
    out.push_str("\r\n");
    for card in cards.iter().take(MAX_CARDS) {
        for (index, (field, _)) in FIELDS.iter().enumerate() {
            push_field(&mut out, &value(card, *field), field.is_name(), index == 0);
        }
        out.push_str("\r\n");
    }
    out
}
