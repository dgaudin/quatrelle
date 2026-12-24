// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! One CSV record becomes one card, with typed values collected by their Google slot.

use std::collections::BTreeMap;

use super::super::{Card, MAX_CARD_ADDRESSES, MAX_CARD_EMAILS, MAX_CARD_LINKS, MAX_CARD_PHONES, PostalAddress, Typed, card_categories};
use super::columns::{Binding, Column, Kind, Part, Target};
use super::text;

#[derive(Default)]
struct Builder {
    card: Card,
    emails: BTreeMap<usize, Typed>,
    phones: BTreeMap<usize, Typed>,
    web: BTreeMap<usize, Typed>,
    addresses: BTreeMap<usize, PostalAddress>,
    labels: BTreeMap<(Target, usize), String>,
    additional: String,
    prefix: String,
    suffix: String,
}

fn numbered_kind(label: &str) -> String {
    let folded = crate::search::fold_word(label).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    match folded.as_str() {
        "" => String::new(),
        "work" | "business" | "voice" | "professionnel" | "professionnelle" | "travail" => "work".into(),
        "home" | "personal" | "domicile" | "personnel" | "personnelle" => "home".into(),
        "cell" | "mobile" | "portable" => "cell".into(),
        "fax" | "telecopie" => "fax".into(),
        "pager" | "teleavertisseur" => "pager".into(),
        _ => "other".into(),
    }
}

impl Builder {
    fn kind(&self, rule: Kind) -> String {
        match rule {
            Kind::Fixed(kind) => kind.to_string(),
            Kind::Label(target, slot) => self.labels.get(&(target, slot)).map(|label| numbered_kind(label)).unwrap_or_default(),
        }
    }

    fn note(&mut self, column: &str, value: &str) {
        if value.is_empty() {
            return;
        }
        let mut note = std::mem::take(&mut self.card.note);
        if !note.is_empty() {
            note.push('\n');
        }
        note.push_str(column);
        note.push_str(": ");
        note.push_str(value);
        self.card.note = text::bounded(&note);
    }

    fn date(&mut self, column: &Column, value: &str, anniversary: bool) {
        if value.trim().is_empty() {
            return;
        }
        let empty = if anniversary { self.card.anniversary.is_empty() } else { self.card.birthday.is_empty() };
        if let Some(date) = parse_date(value).filter(|_| empty) {
            if anniversary {
                self.card.anniversary = date;
            } else {
                self.card.birthday = date;
            }
        } else {
            self.note(&column.name, value);
        }
    }

    fn categories(&mut self, value: &str) {
        let old = std::mem::take(&mut self.card.categories);
        let added = value.split([',', ';']).flat_map(|part| part.split(":::"));
        self.card.categories = card_categories(old.iter().map(String::as_str).chain(added));
    }

    fn typed(&mut self, target: Target, slot: usize, rule: Kind, value: String) {
        if value.trim().is_empty() {
            return;
        }
        let kind = self.kind(rule);
        let typed = Typed { value, kind };
        let (map, max) = match target {
            Target::Email => (&mut self.emails, MAX_CARD_EMAILS),
            Target::Phone => (&mut self.phones, MAX_CARD_PHONES),
            Target::Web => (&mut self.web, MAX_CARD_LINKS),
            Target::Address => return,
        };
        if !map.contains_key(&slot) && map.len() >= max {
            return;
        }
        map.entry(slot).or_insert(typed);
    }

    fn address(&mut self, column: &Column, slot: usize, rule: Kind, part: Part, value: String) {
        if value.is_empty() {
            return;
        }
        if matches!(part, Part::Formatted) && self.addresses.get(&slot).is_some_and(|address| !address.street.is_empty()) {
            self.note(&column.name, &value);
            return;
        }
        if !self.addresses.contains_key(&slot) && self.addresses.len() >= MAX_CARD_ADDRESSES {
            return;
        }
        let kind = self.kind(rule);
        let address = self.addresses.entry(slot).or_default();
        if !kind.is_empty() {
            address.kind = kind;
        }
        let line = match part {
            Part::Street | Part::Street2 | Part::Formatted => &mut address.street,
            Part::City => &mut address.city,
            Part::Region => &mut address.region,
            Part::Postcode => &mut address.postcode,
            Part::Country => &mut address.country,
        };
        if matches!(part, Part::Street2) && !line.is_empty() {
            line.push('\n');
        }
        if matches!(part, Part::Street | Part::Formatted) && !line.is_empty() {
            line.push('\n');
        }
        line.push_str(&value);
        *line = text::bounded(line);
    }

    fn value(&mut self, column: &Column, raw: &str) {
        let binding = column.binding;
        if matches!(binding, Binding::Label(_, _)) {
            return;
        }
        let is_name = matches!(
            binding,
            Binding::DisplayName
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
        match binding {
            Binding::DisplayName => self.card.name = value,
            Binding::Given => self.card.given = value,
            Binding::Additional => self.additional = value,
            Binding::Family => self.card.family = value,
            Binding::Prefix => self.prefix = value,
            Binding::Suffix => self.suffix = value,
            Binding::Org => self.card.org = value,
            Binding::Department => self.card.department = value,
            Binding::Title => self.card.title = value,
            Binding::Profession => self.card.profession = value,
            Binding::Office => self.card.office = value,
            Binding::Manager => self.card.manager = value,
            Binding::Assistant => self.card.assistant = value,
            Binding::Nickname => self.card.nickname = value,
            Binding::Spouse => self.card.spouse = value,
            Binding::Note => {
                if self.card.note.is_empty() {
                    self.card.note = value;
                } else {
                    self.note(&column.name, &value);
                }
            }
            Binding::Categories => self.categories(&value),
            Binding::Birthday => self.date(column, &value, false),
            Binding::Anniversary => self.date(column, &value, true),
            Binding::Email(slot, kind) => self.typed(Target::Email, slot, kind, value),
            Binding::Phone(slot, kind) => self.typed(Target::Phone, slot, kind, value),
            Binding::Web(slot, kind) => self.typed(Target::Web, slot, kind, value),
            Binding::Address(slot, kind, part) => self.address(column, slot, kind, part, value),
            Binding::Label(_, _) => {}
        }
    }

    fn finish(mut self) -> Option<Card> {
        self.card.set_name_extras(&self.additional, &self.prefix, &self.suffix);
        let named = !self.card.name.trim().is_empty()
            || !self.card.given.trim().is_empty()
            || !self.card.family.trim().is_empty()
            || !self.additional.trim().is_empty()
            || !self.card.nickname.trim().is_empty();
        if !named && self.emails.is_empty() && self.phones.is_empty() {
            return None;
        }
        self.card.emails = self.emails.into_values().take(MAX_CARD_EMAILS).collect();
        self.card.phones = self.phones.into_values().take(MAX_CARD_PHONES).collect();
        self.card.web_pages = self.web.into_values().take(MAX_CARD_LINKS).collect();
        self.card.addresses = self.addresses.into_values().take(MAX_CARD_ADDRESSES).collect();
        Some(self.card)
    }
}

/// Read one record. Label columns are collected first, so they can follow their values.
pub(super) fn card(fields: &[String], columns: &[Option<Column>]) -> Option<Card> {
    let mut builder = Builder::default();
    for (value, column) in fields.iter().zip(columns) {
        let Some(column) = column else { continue };
        if let Binding::Label(target, slot) = column.binding {
            let label = text::clean(text::unprotect(value), false).chars().take(64).collect();
            builder.labels.insert((target, slot), label);
        }
    }
    for (value, column) in fields.iter().zip(columns) {
        let Some(column) = column else { continue };
        builder.value(column, text::unprotect(value));
    }
    builder.finish()
}

fn number(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) { None } else { value.parse().ok() }
}

fn date_parts(year: Option<u32>, month: u32, day: u32) -> Option<String> {
    if !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let leap_year = year.unwrap_or(2000);
    let leap = leap_year.is_multiple_of(4) && (!leap_year.is_multiple_of(100) || leap_year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > days || year.is_some_and(|y| !(1..=9999).contains(&y)) {
        return None;
    }
    // Exchange's placeholder year means that only the day and month were entered.
    let year = year.filter(|y| *y != 1604);
    Some(match year {
        Some(year) => format!("{year:04}-{month:02}-{day:02}"),
        None => format!("--{month:02}-{day:02}"),
    })
}

/// A date only when its field order is known. Ambiguous day/month order stays in the note.
fn parse_date(value: &str) -> Option<String> {
    let value = value.trim();
    let day = value.split('T').next().unwrap_or(value);
    if let Some(rest) = day.strip_prefix("--") {
        if rest.len() == 4 && rest.bytes().all(|b| b.is_ascii_digit()) {
            return date_parts(None, number(rest.get(..2)?)?, number(rest.get(2..4)?)?);
        }
        let mut parts = rest.split('-');
        let month = number(parts.next()?)?;
        let day = number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        return date_parts(None, month, day);
    }
    if day.len() == 8 && day.bytes().all(|b| b.is_ascii_digit()) {
        return date_parts(Some(number(day.get(..4)?)?), number(day.get(4..6)?)?, number(day.get(6..8)?)?);
    }
    let parts = day.split(['-', '/', '.']).take(4).collect::<Vec<_>>();
    if parts.len() != 3 {
        return None;
    }
    let first = parts.first().copied().unwrap_or_default();
    let second = parts.get(1).copied().unwrap_or_default();
    let third = parts.get(2).copied().unwrap_or_default();
    if first.len() == 4 && first.bytes().all(|b| b.is_ascii_digit()) {
        return date_parts(Some(number(first)?), number(second)?, number(third)?);
    }
    if third.len() != 4 {
        return None;
    }
    let a = number(first)?;
    let b = number(second)?;
    let year = number(third)?;
    if a > 12 && b <= 12 {
        date_parts(Some(year), b, a)
    } else if b > 12 && a <= 12 {
        date_parts(Some(year), a, b)
    } else {
        None
    }
}
