// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook, Google Contacts and Thunderbird column names, folded to one alphabet.

use super::{marks, text};
use crate::merge::Detail;

mod google;
mod outlook;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Target {
    Email,
    Phone,
    Web,
    Address,
}

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Fixed(&'static str),
    Label(Target, usize),
}

#[derive(Clone, Copy)]
pub(super) enum Part {
    /// A line of the street, counted from 0: they follow each other whatever the columns' order.
    Street(u8),
    /// A line of an `Address` column: the street, unless the street has columns of its own.
    Address(u8),
    PoBox,
    City,
    Region,
    Postcode,
    Country,
    Formatted,
}

#[derive(Clone, Copy)]
pub(super) enum Binding {
    DisplayName,
    /// What a contact is filed under: its name when it has no other.
    FileAs,
    Given,
    Additional,
    Family,
    Prefix,
    Suffix,
    Org,
    Department,
    Title,
    /// `Title` alone: the job, or what comes before the name ([`columns`] says which).
    AnyTitle,
    Profession,
    Office,
    Manager,
    Assistant,
    Nickname,
    Spouse,
    Note,
    Categories,
    /// Google's groups, its own among them.
    Labels,
    Birthday,
    Anniversary,
    Private,
    Sensitivity,
    Initials,
    /// Something a card has no field for: noted, but for the values that say nothing.
    Noted(&'static [&'static str]),
    /// How an address is shown (`Zoé Martin (zoe@studio.example)`).
    EmailName(usize),
    Email(usize, Kind),
    Phone(usize, Kind),
    Web(usize, Kind),
    Label(Target, usize),
    Address(usize, Kind, Part),
}

/// The longest column name kept, in characters: it's said again in each card's note.
const MAX_COLUMN_NAME: usize = 100;

/// A column's name as it's said, in a note or among those left out.
pub(super) fn said(name: &str) -> String {
    text::clean(&marks::unprotect(name), true).trim().chars().take(MAX_COLUMN_NAME).collect()
}

pub(super) struct Column {
    /// Its name as [`said`].
    pub(super) name: String,
    pub(super) binding: Binding,
}

/// A header folded as the task requires: case, accents, spaces and punctuation do not matter.
fn normalized(header: &str) -> String {
    crate::search::fold_word(header).chars().filter(|c| c.is_alphanumeric()).collect()
}

fn binding(header: &str) -> Option<Binding> {
    let name = normalized(header);
    outlook::simple(&name)
        .or_else(|| outlook::typed(&name))
        .or_else(|| outlook::postal(&name))
        .or_else(|| outlook::french(&name))
        .or_else(|| google::numbered_column(&name))
}

/// What a contact's card says that the column `header` does: for a list of people to write to
/// ([`crate::merge`]), whose address is its first column of addresses.
pub(super) fn says(header: &str) -> Option<Detail> {
    Some(match binding(header)? {
        Binding::DisplayName => Detail::FullName,
        Binding::Given => Detail::FirstName,
        Binding::Family => Detail::LastName,
        Binding::Org => Detail::Company,
        Binding::Title | Binding::AnyTitle => Detail::JobTitle,
        Binding::Email(..) => Detail::Email,
        Binding::Phone(..) => Detail::Phone,
        Binding::Address(_, _, Part::City) => Detail::City,
        _ => return None,
    })
}

/// How many headers are recognized, used to choose among comma, semicolon and tab.
pub(super) fn recognized(header: &[String]) -> usize {
    header.iter().filter(|name| binding(name).is_some()).count()
}

/// Align recognized bindings with the header, keeping the original name for notes and notices.
/// Outlook's `Title` is what comes before the name (`Dr.`) when the job has a column of its own:
/// `Job Title`, or a second `Titre`, as its French export has.
pub(super) fn columns(header: &[String]) -> Vec<Option<Column>> {
    let bindings: Vec<Option<Binding>> = header.iter().map(|name| binding(name)).collect();
    let job = bindings.iter().any(|b| matches!(b, Some(Binding::Title)));
    let mut titles = bindings.iter().filter(|b| matches!(b, Some(Binding::AnyTitle))).count();
    header
        .iter()
        .zip(bindings)
        .map(|(name, binding)| {
            let binding = match binding? {
                Binding::AnyTitle => {
                    let before_the_name = job || titles > 1;
                    titles = 0;
                    if before_the_name { Binding::Prefix } else { Binding::Title }
                }
                other => other,
            };
            Some(Column { name: said(name), binding })
        })
        .collect()
}

/// The columns that hold dates, by their place, and whether one of them is named in French.
pub(super) fn dated(header: &[String]) -> (Vec<usize>, bool) {
    let mut french = false;
    let places = header.iter().enumerate().filter(|(_, name)| {
        let date = matches!(binding(name), Some(Binding::Birthday | Binding::Anniversary));
        french |= date && outlook::french_date(&normalized(name));
        date
    });
    let places = places.map(|(at, _)| at).collect();
    (places, french)
}
