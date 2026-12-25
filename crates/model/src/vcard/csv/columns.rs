// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Outlook, Google Contacts and Thunderbird column names, folded to one alphabet.

use super::text;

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
    Given,
    Additional,
    Family,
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
    Note,
    Categories,
    Birthday,
    Anniversary,
    Private,
    Sensitivity,
    Email(usize, Kind),
    Phone(usize, Kind),
    Web(usize, Kind),
    Label(Target, usize),
    Address(usize, Kind, Part),
}

pub(super) struct Column {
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

/// How many headers are recognized, used to choose among comma, semicolon and tab.
pub(super) fn recognized(header: &[String]) -> usize {
    header.iter().filter(|name| binding(name).is_some()).count()
}

/// Align recognized bindings with the header, keeping the original name for notes and notices.
pub(super) fn columns(header: &[String]) -> Vec<Option<Column>> {
    header.iter().map(|name| binding(name).map(|binding| Column { name: text::clean(text::unprotect(name), false), binding })).collect()
}
