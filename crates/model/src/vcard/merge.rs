// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail merge: one message written once, and a copy of its own for each person of a list, filled
//! in with what the list says of them.
//!
//! The list ([`List`]) is made of people (contacts, or the message's own To) or of a file's rows
//! ([`Rows`], read by [`super::csv::rows`]). What it says of each is its fields ([`Field`]),
//! written in the text as `«First name»` ([`written`]), found there by their exact names
//! ([`find`]) and replaced in one pass ([`fill`]): what a value says is never read again, so a
//! value that holds `«Last name»` stays as it is.
//!
//! What's hostile here is every value: a stranger wrote the contact's card, or the file. Each is
//! bounded and loses the characters the message's text gives a meaning to ([`value`]); it goes in
//! as text, before any HTML or header is made of it.

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::{Card, plain_address};
use crate::EmailAddress;

#[cfg(test)]
mod tests;

/// The most people one merge writes to.
pub const PEOPLE_MAX: usize = 1_000;
/// The most bytes of all its messages together: the Outbox and Sent Items each keep them all.
pub const BYTES_MAX: u64 = 200 << 20;
/// The longest value kept, in characters.
pub const VALUE_MAX: usize = 2_000;
/// The longest name of a field, in characters.
pub const NAME_MAX: usize = 100;
/// The most names of no field said ([`Found::strays`]).
pub const STRAYS_MAX: usize = 20;

const OPEN: char = '«';
const CLOSE: char = '»';

/// What a contact's card says of them, in the order it's offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Detail {
    FirstName,
    LastName,
    FullName,
    Company,
    JobTitle,
    Email,
    Phone,
    City,
}

impl Detail {
    pub const ALL: [Detail; 8] =
        [Detail::FirstName, Detail::LastName, Detail::FullName, Detail::Company, Detail::JobTitle, Detail::Email, Detail::Phone, Detail::City];

    /// Its name in English: the window gives them in the person's language.
    pub fn name(self) -> &'static str {
        match self {
            Detail::FirstName => "First name",
            Detail::LastName => "Last name",
            Detail::FullName => "Full name",
            Detail::Company => "Company",
            Detail::JobTitle => "Job title",
            Detail::Email => "Email address",
            Detail::Phone => "Phone",
            Detail::City => "City",
        }
    }

    /// What `card` says of it; its first address, number and town.
    fn of(self, card: &Card) -> String {
        match self {
            Detail::FirstName => card.given.clone(),
            Detail::LastName => card.family.clone(),
            Detail::FullName => full_name(card),
            Detail::Company => card.org.clone(),
            Detail::JobTitle => card.title.clone(),
            Detail::Email => card.emails.first().map(|e| e.value.clone()).unwrap_or_default(),
            Detail::Phone => card.phones.first().map(|p| p.value.clone()).unwrap_or_default(),
            Detail::City => card.addresses.iter().map(|a| a.city.trim()).find(|c| !c.is_empty()).unwrap_or_default().to_string(),
        }
    }
}

/// The whole name of `card`'s contact: none for one known by an address alone, which nobody is
/// called by.
fn full_name(card: &Card) -> String {
    let own = |name: &str| card.emails.iter().any(|e| e.value.trim().eq_ignore_ascii_case(name));
    match card.name.trim() {
        "" => [card.given.trim(), card.family.trim()].join(" ").trim().to_string(),
        name if own(name) => String::new(),
        name => name.to_string(),
    }
}

/// The contacts' fields as a message writes them: the names of the language it was begun in, kept
/// with it (a draft opened in another language still has its own).
pub type Names = BTreeMap<Detail, String>;

/// The names of [`Detail::name`].
pub fn names() -> Names {
    Detail::ALL.into_iter().map(|d| (d, d.name().to_string())).collect()
}

/// Where a field's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Detail(Detail),
    Column(usize),
}

/// A field of the list: its name, as the text says it between guillemets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    source: Source,
}

impl Field {
    /// Whether it's a column of the file (else what a contact's card says).
    pub fn is_column(&self) -> bool {
        matches!(self.source, Source::Column(_))
    }
}

/// Someone the merge writes to, and what the list says of them, field by field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recipient {
    pub who: EmailAddress,
    values: Vec<String>,
}

/// Why someone of the list isn't written to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// Nothing where their address would be.
    NoAddress,
    /// What's there isn't an address.
    NotAnAddress,
    /// More than one is: the message would go to more people than the list shows.
    Several,
    /// A row of the file that can't be read.
    Unreadable,
}

/// Someone of the list who isn't written to: their name, or their row in the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub who: String,
    pub why: Why,
}

/// Who a merge writes to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub fields: Vec<Field>,
    pub people: Vec<Recipient>,
    pub left_out: Vec<LeftOut>,
    /// The addresses there more than once: a contact is written to once, a file's rows each.
    pub twice: Vec<String>,
    /// How many values were cut at [`VALUE_MAX`].
    pub cut: usize,
}

/// A file's rows, as a spreadsheet saves them: a row a person, each column a field.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Rows {
    /// The file's name.
    pub name: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// The column of the addresses.
    pub address: usize,
    /// The columns that say what a contact's card does, whatever they're called.
    pub(super) details: BTreeMap<Detail, usize>,
    /// The rows that can't be read, by their number in the file.
    pub unread: Vec<usize>,
    /// The columns past the most kept.
    pub columns_left: usize,
    /// The number in the file of each of [`Rows::rows`].
    pub(super) lines: Vec<usize>,
}

impl Rows {
    /// Each row's address read in column `at` from now on; `false` when there's no such column.
    pub fn take_addresses_from(&mut self, at: usize) -> bool {
        if at < self.columns.len() {
            self.address = at;
        }
        at < self.columns.len()
    }

    /// What row `n` is called when nobody can be written to there: the name in it, else the first
    /// thing it says, else its number in the file.
    fn called(&self, n: usize) -> String {
        let row = self.rows.get(n).map(Vec::as_slice).unwrap_or_default();
        let of = |d: Detail| self.details.get(&d).and_then(|at| row.get(*at)).map(|v| one_line(&value(v).0)).unwrap_or_default();
        let first = row.iter().map(|v| one_line(&value(v).0)).find(|v| !v.is_empty());
        let names = [of(Detail::FullName), [of(Detail::FirstName), of(Detail::LastName)].join(" ").trim().to_string()];
        let called = names.into_iter().find(|n| !n.is_empty()).or(first).unwrap_or_default();
        let called: String = called.chars().take(NAME_MAX).collect();
        if called.is_empty() { format!("#{}", self.lines.get(n).copied().unwrap_or_default()) } else { called }
    }
}

/// A character a message's text gives a meaning to (a picture's or a signature's place, the marks
/// its HTML is made with), or that turns around what's read after it.
fn meaningful(c: char) -> bool {
    matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{fff9}'..='\u{fffc}' | '\u{feff}' | '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A value as it goes in a text: its lines, no other control character, none the message's text
/// gives a meaning to, [`VALUE_MAX`] characters at most; and whether it was cut there.
pub fn value(raw: &str) -> (String, bool) {
    let text = raw.replace("\r\n", "\n").replace(['\r', '\u{2028}', '\u{2029}'], "\n");
    let said = text.chars().filter(|c| (!c.is_control() || matches!(c, '\n' | '\t')) && !meaningful(*c));
    // Trimmed once the others are out: a space may have been behind one.
    let kept = said.skip_while(|c| c.is_whitespace());
    let mut out: String = kept.clone().take(VALUE_MAX).collect();
    out.truncate(out.trim_end().len());
    (out, kept.skip(VALUE_MAX).any(|c| !c.is_whitespace()))
}

/// What someone types to go in place of an empty value, as they type it: on one line, without the
/// characters [`value`] leaves out.
pub fn typed(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_control() && !meaningful(*c)).take(VALUE_MAX).collect()
}

/// A value on one line: where a line break would end what it's in (a subject, a table's cell).
pub fn one_line(value: &str) -> String {
    value.split(['\n', '\t']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

/// A field's name as it can be written between guillemets: on one line, without them, trimmed,
/// [`NAME_MAX`] characters at most.
pub fn field_name(raw: &str) -> String {
    let (text, _) = value(raw);
    let name: String = one_line(&text).chars().filter(|c| !matches!(*c, OPEN | CLOSE)).take(NAME_MAX).collect();
    name.trim().to_string()
}

/// The field `name` as the text says it.
pub fn written(name: &str) -> String {
    format!("{OPEN}{name}{CLOSE}")
}

/// A name as a header can say it: none when it would be read as another address.
fn header_name(name: &str, email: &str) -> String {
    super::member_name(name, email)
}

/// The one address of `cell`, or why there isn't.
fn one_address(cell: &str) -> Result<EmailAddress, Why> {
    let cell = cell.trim();
    if cell.is_empty() {
        return Err(Why::NoAddress);
    }
    let read = crate::addr::parse_list(cell).map_err(|_| match cell.matches('@').count() {
        0 | 1 => Why::NotAnAddress,
        _ => Why::Several,
    })?;
    match read.as_slice() {
        [] => Err(Why::NoAddress),
        [a] if plain_address(a.email.trim()) => Ok(EmailAddress::new(header_name(&a.name, a.email.trim()), a.email.trim())),
        [_] => Err(Why::NotAnAddress),
        _ => Err(Why::Several),
    }
}

impl List {
    /// The people of `to` (an address each, and their card when they're a contact), once each,
    /// with what their cards say; `names`, the fields' own.
    pub fn of_people<'a>(to: impl IntoIterator<Item = (EmailAddress, Option<&'a Card>)>, names: &Names) -> List {
        let mut out = List { fields: details(names, &[]), ..Default::default() };
        let mut there: HashSet<String> = HashSet::new();
        for (who, card) in to {
            let email = who.email.trim().to_string();
            if !plain_address(&email) {
                let why = if email.is_empty() { Why::NoAddress } else { Why::NotAnAddress };
                out.left_out.push(LeftOut { who: who.display().trim().to_string(), why });
                continue;
            }
            if !there.insert(email.to_lowercase()) {
                out.note_twice(&email);
                continue;
            }
            let said = |d: Detail| match d {
                Detail::Email => email.clone(),
                // With no card, a name is all the message has of them; never taken apart.
                Detail::FullName => card.map(|c| d.of(c)).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| who.name.clone()),
                d => card.map(|c| d.of(c)).unwrap_or_default(),
            };
            let values = out.fields.iter().map(|f| if let Source::Detail(d) = f.source { said(d) } else { String::new() }).collect();
            out.add(EmailAddress::new(header_name(&who.name, &email), email.clone()), values);
        }
        out
    }

    /// The people of a file, a row each; `contact`, the card of an address: what the file has no
    /// column for is what the contacts say.
    pub fn of_rows<'a>(rows: &Rows, names: &Names, contact: impl Fn(&str) -> Option<&'a Card>) -> List {
        let mut out = List { fields: details(names, &rows.columns), ..Default::default() };
        out.left_out.extend(rows.unread.iter().map(|line| LeftOut { who: format!("#{line}"), why: Why::Unreadable }));
        let mut there: HashSet<String> = HashSet::new();
        for (n, row) in rows.rows.iter().enumerate() {
            let cell = |at: usize| row.get(at).map(String::as_str).unwrap_or_default();
            let mut who = match one_address(cell(rows.address)) {
                Ok(who) => who,
                Err(why) => {
                    out.left_out.push(LeftOut { who: rows.called(n), why });
                    continue;
                }
            };
            if !there.insert(who.email.to_lowercase()) {
                out.note_twice(&who.email);
            }
            let card = contact(&who.email);
            let said = |d: Detail| {
                let here = rows.details.get(&d).map(|at| cell(*at)).filter(|v| !v.trim().is_empty());
                match d {
                    Detail::Email => who.email.clone(),
                    _ => here.map(str::to_string).or_else(|| card.map(|c| d.of(c))).unwrap_or_default(),
                }
            };
            let values = out
                .fields
                .iter()
                .map(|f| match f.source {
                    Source::Detail(d) => said(d),
                    Source::Column(at) => cell(at).to_string(),
                })
                .collect();
            if who.name.is_empty() {
                let first_and_last = [Detail::FirstName, Detail::LastName].map(said).join(" ");
                let name = Some(said(Detail::FullName)).filter(|n| !n.trim().is_empty()).unwrap_or(first_and_last);
                who.name = header_name(&one_line(&value(&name).0), &who.email);
            }
            out.add(who, values);
        }
        out
    }

    fn add(&mut self, who: EmailAddress, values: Vec<String>) {
        let values = values
            .iter()
            .map(|v| {
                let (v, cut) = value(v);
                self.cut = self.cut.saturating_add(usize::from(cut));
                v
            })
            .collect();
        self.people.push(Recipient { who, values });
    }

    fn note_twice(&mut self, email: &str) {
        if !self.twice.iter().any(|t| t.eq_ignore_ascii_case(email)) {
            self.twice.push(email.to_string());
        }
    }

    /// What the list says of person `n` for field `field`, or `instead` when it says nothing.
    pub fn say<'a>(&'a self, n: usize, field: usize, instead: &'a BTreeMap<String, String>) -> &'a str {
        let said = self.people.get(n).and_then(|p| p.values.get(field)).map(String::as_str).unwrap_or_default();
        if !said.is_empty() {
            return said;
        }
        self.fields.get(field).and_then(|f| instead.get(&f.name)).map(String::as_str).unwrap_or_default()
    }

    /// How many people the list says nothing of for `field`.
    pub fn missing(&self, field: usize) -> usize {
        self.people.iter().filter(|p| p.values.get(field).is_none_or(String::is_empty)).count()
    }

    /// Whether someone of the list but person `n` has this address.
    pub fn is_anothers(&self, n: usize, email: &str) -> bool {
        let email = email.trim();
        self.people.get(n).is_none_or(|p| !p.who.email.eq_ignore_ascii_case(email))
            && self.people.iter().any(|p| p.who.email.eq_ignore_ascii_case(email))
    }
}

/// The fields of a list whose file has `columns`: what a contact's card says, but what a column
/// is called the same, then the columns.
fn details(names: &Names, columns: &[String]) -> Vec<Field> {
    let details = Detail::ALL.into_iter().filter_map(|d| {
        let name = names.get(&d).map(|n| field_name(n)).filter(|n| !n.is_empty()).unwrap_or_else(|| d.name().to_string());
        (!columns.contains(&name)).then_some(Field { name, source: Source::Detail(d) })
    });
    details.chain(columns.iter().enumerate().map(|(at, name)| Field { name: name.clone(), source: Source::Column(at) })).collect()
}

/// A field in a text: its characters, guillemets included, and which.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spot {
    pub at: Range<usize>,
    pub field: usize,
}

/// The fields of a text ([`find`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub spots: Vec<Spot>,
    /// What's written as a field is and names none of the list's: it goes as it is.
    pub strays: Vec<String>,
}

/// The fields `text` has: a name of `fields` between guillemets, exactly. Quotes have a space
/// after the first and before the last (`« quoted »`); without, and with no field's name between
/// them, they're said ([`Found::strays`]).
pub fn find(text: &str, fields: &[Field]) -> Found {
    let mut out = Found::default();
    // Where the last `«` was, and what followed it.
    let mut open: Option<(usize, String)> = None;
    for (at, c) in text.chars().enumerate() {
        match c {
            OPEN => open = Some((at, String::new())),
            CLOSE => {
                let Some((from, name)) = open.take() else { continue };
                if let Some(field) = fields.iter().position(|f| f.name == name) {
                    out.spots.push(Spot { at: from..at.saturating_add(1), field });
                } else if !name.is_empty() && name.trim() == name && !out.strays.contains(&name) && out.strays.len() < STRAYS_MAX {
                    out.strays.push(name);
                }
            }
            '\n' => open = None,
            c => {
                if let Some((_, name)) = &mut open {
                    name.push(c);
                }
                if open.as_ref().is_some_and(|(from, _)| at.saturating_sub(*from) > NAME_MAX) {
                    open = None;
                }
            }
        }
    }
    out
}

/// `text` with each of its fields replaced by what `say` answers, in one pass.
pub fn fill<'a>(text: &str, spots: &[Spot], mut say: impl FnMut(&Spot) -> std::borrow::Cow<'a, str>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    let mut at = 0usize;
    for spot in spots {
        let before = spot.at.start.saturating_sub(at);
        out.extend(chars.by_ref().take(before));
        chars.by_ref().take(spot.at.len()).for_each(drop);
        out.push_str(&say(spot));
        at = spot.at.end;
    }
    out.extend(chars);
    out
}
