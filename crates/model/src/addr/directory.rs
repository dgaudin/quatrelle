// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book as it's browsed: a person's line (name, job title, department,
//! office, phone), their whole card (manager and reports), what's asked of a server
//! ([`DirectoryAsk`]) and what it answers ([`DirectorySaid`], [`DirectoryNo`]).
//!
//! What's hostile: every text a server, or a file from it, gives. Each is made one line without
//! control or bidi characters and cut ([`Colleague::cleaned`]) before it goes anywhere else, so a
//! name can't turn over the line it's shown on. A total is a number to scroll by, never a size to
//! allocate ([`MAX_PEOPLE`]).

use serde::{Deserialize, Serialize};

use super::{Addressee, AddresseeKind};
use crate::pim::teams::short_line;

pub mod book;

/// The people of one page asked of a server.
pub const PAGE: u32 = 100;
/// The most people a directory is taken to have: past them, the list stops and searching finds
/// the others.
pub const MAX_PEOPLE: u32 = 500_000;
/// The most reports kept on a card.
pub const MAX_REPORTS: usize = 200;
/// The longest line kept (a name, a job title), in characters.
const MAX_LINE: usize = 200;
/// The longest address kept, in bytes: an entry with a longer one has none.
const MAX_ADDRESS: usize = 320;
/// The longest postal address or note kept, in characters, and its lines.
const MAX_TEXT: usize = 2_000;
const MAX_TEXT_LINES: usize = 40;

/// Someone (or a list, a room) in the organisation's address book, as its list shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Colleague {
    pub name: String,
    pub address: String,
    pub kind: AddresseeKind,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub department: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub office: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub phone: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mobile: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub company: String,
}

/// A text of a server's, on one line, without control or bidi characters, cut.
pub fn directory_line(text: &str) -> String {
    short_line(text, MAX_LINE)
}

/// An address of a server's as it's kept: one `@` at least, no space nor anything that isn't
/// shown, of a sane length; empty otherwise.
pub fn directory_address(text: &str) -> String {
    let a = text.trim();
    let odd = |c: char| c.is_whitespace() || c.is_control() || crate::pim::teams::is_invisible(c) || matches!(c, '<' | '>' | ',' | ';' | '"');
    if a.len() > MAX_ADDRESS || !super::is_valid_email(a) || a.chars().any(odd) { String::new() } else { a.to_string() }
}

/// A text of several lines of a server's (a postal address, a note): each line cleaned, cut.
pub fn directory_text(text: &str) -> String {
    let cut: String = text.chars().take(MAX_TEXT).collect();
    let lines: Vec<String> = cut.lines().take(MAX_TEXT_LINES).map(|l| short_line(l, MAX_LINE)).collect();
    lines.join("\n").trim().to_string()
}

impl Colleague {
    pub fn who(&self) -> Addressee {
        Addressee::new(self.name.clone(), self.address.clone(), self.kind)
    }

    /// The name if there is one, else the address.
    pub fn display(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }

    /// Every text made fit to show and keep.
    #[must_use]
    pub fn cleaned(self) -> Colleague {
        Colleague {
            name: directory_line(&self.name),
            address: directory_address(&self.address),
            kind: self.kind,
            title: directory_line(&self.title),
            department: directory_line(&self.department),
            office: directory_line(&self.office),
            phone: directory_line(&self.phone),
            mobile: directory_line(&self.mobile),
            company: directory_line(&self.company),
        }
    }
}

/// What a phone number on a card is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PhoneKind {
    #[default]
    Work,
    Mobile,
    Home,
    Fax,
    Pager,
    Assistant,
    Other,
}

/// Someone's whole card in the organisation's address book.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColleagueCard {
    pub who: Colleague,
    pub phones: Vec<(PhoneKind, String)>,
    /// The postal address, on its lines.
    pub postal: String,
    pub assistant: String,
    pub notes: String,
    /// The manager, with their address when the server gives it (else a name to search).
    pub manager: Option<Addressee>,
    pub reports: Vec<Addressee>,
    /// The server has more reports than are here.
    pub more_reports: bool,
}

/// What's asked of the organisation's address book.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "camelCase")]
pub enum DirectoryAsk {
    /// The [`PAGE`] people from the `offset`th, in the order the server sorts them.
    Page { offset: u32 },
    /// Who a name or an address typed finds.
    Search { query: String },
    /// Someone's whole card.
    Card { address: String },
    /// Take a copy of the whole address book, to keep on this computer; `known`: the number of
    /// the copy there is already, which isn't taken again.
    Copy { known: Option<u32> },
    /// Read the copy kept on this computer.
    Open,
}

/// What it answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "said", rename_all = "camelCase")]
pub enum DirectorySaid {
    /// A page, and how many people there are in all.
    Page { total: u32, people: Vec<Colleague> },
    /// Those found; `more`: others fit.
    Found { people: Vec<Colleague>, more: bool },
    /// The card, none when the address book has no one there.
    Card { card: Option<Box<ColleagueCard>> },
    /// The copy, ready to be searched; `fresh`: just taken from the server.
    Book { book: book::Book, fresh: bool },
    /// The copy there is already is the server's latest.
    SameBook,
    /// There's no copy on this computer.
    NoBook,
}

/// Why it can't be answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "no", rename_all = "camelCase")]
pub enum DirectoryNo {
    /// This server can't list its address book without a name.
    NotBrowsable,
    /// The permissions the account gave don't cover it (Microsoft 365).
    NotPermitted,
    /// This server offers no copy to keep.
    NoCopy,
    /// It couldn't be asked this time.
    Failed { why: String },
}

impl DirectoryNo {
    /// Whether asking again could go another way.
    pub fn may_pass(&self) -> bool {
        matches!(self, DirectoryNo::Failed { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trapped_name_is_one_plain_line() {
        let c = Colleague {
            name: "Ann\u{202E}\nLee\u{0}".into(),
            address: "ann\u{202E}@x.example".into(),
            title: "x".repeat(10_000),
            ..Default::default()
        }
        .cleaned();
        assert_eq!(c.name, "Ann Lee");
        assert_eq!(c.address, "", "an address with a hidden character isn't one to write to");
        assert_eq!(c.title.chars().count(), MAX_LINE);
        for bad in ["a b@x.example", "a@x.example, b@x.example", "<a@x.example>", "nobody", &format!("{}@x.example", "a".repeat(400))] {
            assert_eq!(directory_address(bad), "", "{bad}");
        }
        assert_eq!(directory_address(" ann@x.example "), "ann@x.example");
        assert_eq!(directory_text("1 High St\r\nTown\u{202E}\n"), "1 High St\nTown");
    }
}
