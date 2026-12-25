// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which column each of a card's numbers and addresses goes to, and what no column can hold.
//! Outlook has a few of each kind: one past them takes a place left free among the others.

use super::super::{Card, PostalAddress, Typed};
use super::MAX_FIELD_BYTES;

/// Outlook's columns for numbers (and the second mobile and other number, which are ours), by the
/// kind each takes, in the order they're read back.
const PHONES: [(&str, &str); 17] = [
    ("home", "Home Phone"),
    ("home", "Home Phone 2"),
    ("work", "Business Phone"),
    ("work", "Business Phone 2"),
    ("work", "Company Main Phone"),
    ("cell", "Mobile Phone"),
    ("cell", "Mobile Phone 2"),
    ("fax", "Business Fax"),
    ("fax", "Home Fax"),
    ("fax", "Other Fax"),
    ("pager", "Pager"),
    ("", "Other Phone"),
    ("", "Other Phone 2"),
    ("", "Primary Phone"),
    ("", "Callback"),
    ("", "Car Phone"),
    ("", "Radio Phone"),
];

/// How many e-mail addresses (Outlook has three; the others are ours) and web pages (one) are
/// written.
const EMAILS: usize = 5;
const WEB_PAGES: usize = 2;

/// A number's kind among those with columns: any other is another number.
fn phone_kind(kind: &str) -> &'static str {
    match kind {
        "work" | "voice" => "work",
        "home" => "home",
        "cell" | "mobile" => "cell",
        "fax" => "fax",
        "pager" => "pager",
        _ => "",
    }
}

fn address_kind(kind: &str) -> &'static str {
    match kind {
        "work" => "work",
        "home" => "home",
        _ => "",
    }
}

/// Where a card's values go.
pub(super) struct Places<'a> {
    phones: [(&'static str, &'static str, &'a str); PHONES.len()],
    addresses: [(&'static str, Option<&'a PostalAddress>); 3],
    pub(super) emails: Vec<&'a str>,
    pub(super) web_pages: Vec<&'a str>,
    /// Whether each has a place.
    all: bool,
}

/// The values that say something.
fn said(list: &[Typed]) -> impl Iterator<Item = &Typed> {
    list.iter().filter(|x| !x.value.trim().is_empty())
}

impl<'a> Places<'a> {
    pub(super) fn of(card: &'a Card) -> Places<'a> {
        let mut places = Places {
            phones: PHONES.map(|(kind, column)| (kind, column, "")),
            addresses: [("work", None), ("home", None), ("", None)],
            emails: said(&card.emails).map(|x| x.value.as_str()).collect(),
            web_pages: said(&card.web_pages).map(|x| x.value.as_str()).collect(),
            all: true,
        };
        places.all = places.emails.len() <= EMAILS && places.web_pages.len() <= WEB_PAGES;
        // Each in a place of its kind first, then those past them in what the others left.
        let past: Vec<&str> = said(&card.phones).filter(|x| !places.put_phone(phone_kind(&x.kind), &x.value)).map(|x| x.value.as_str()).collect();
        for value in past {
            places.all &= places.put_phone("", value);
        }
        let past: Vec<&PostalAddress> =
            card.addresses.iter().filter(|a| !a.is_empty()).filter(|a| !places.put_address(address_kind(&a.kind), a)).collect();
        for address in past {
            places.all &= places.put_address("", address);
        }
        places
    }

    fn put_phone(&mut self, kind: &str, value: &'a str) -> bool {
        let free = self.phones.iter_mut().find(|(of, _, there)| *of == kind && there.is_empty());
        free.map(|(_, _, there)| *there = value).is_some()
    }

    fn put_address(&mut self, kind: &str, address: &'a PostalAddress) -> bool {
        let free = self.addresses.iter_mut().find(|(of, there)| *of == kind && there.is_none());
        free.map(|(_, there)| *there = Some(address)).is_some()
    }

    /// The number of the column named `column`.
    pub(super) fn phone(&self, column: &str) -> &'a str {
        self.phones.iter().find(|(_, name, _)| *name == column).map(|(_, _, value)| *value).unwrap_or_default()
    }

    pub(super) fn address(&self, kind: &str) -> Option<&'a PostalAddress> {
        self.addresses.iter().find(|(of, _)| *of == kind).and_then(|(_, address)| *address)
    }
}

/// Whether a CSV holds everything someone put on a card. A picture, a file, an instant-messaging
/// address, a number or an address past the columns there are, a note past the longest cell: only
/// a `.vcf` has them. The lines another program keeps on a card for itself aren't counted, nor is
/// the kind of a value that took another's place.
pub fn whole(card: &Card) -> bool {
    Places::of(card).all
        && said(&card.ims).next().is_none()
        && card.photo.is_none()
        && !card.photo_left_out
        && card.note.len() <= MAX_FIELD_BYTES
        && crate::pim::files::card_files(card).is_empty()
}
