// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Who is there already, when a file has no identifiers to say it, or when the server gave its
//! own to those that came in from it.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, RandomState};

use quatrelle_model::vcard::csv;

use super::*;

/// A name as it's compared: its words, folded, in one order (`Martin, Zoé` is `Zoe Martin`).
/// An address written as a name is none.
fn name_key(name: &str) -> Option<String> {
    let folded = quatrelle_model::search::fold_word(name);
    if folded.trim().is_empty() || addr::is_valid_email(name) {
        return None;
    }
    let mut words: Vec<&str> = folded.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect();
    words.sort_unstable();
    Some(if words.is_empty() { folded.trim().to_string() } else { words.join(" ") })
}

/// The names a person has: the one shown, and the one its parts make (a file gives either).
/// Someone with neither is called by their nickname.
fn names(card: &Card) -> Vec<String> {
    let [additional, _, suffix] = card.name_extras();
    let parts = [card.given.as_str(), &additional, &card.family, &suffix].join(" ");
    let mut names: Vec<String> = [card.name.as_str(), &parts].into_iter().filter_map(name_key).collect();
    if names.is_empty() {
        names.extend(name_key(&card.nickname));
    }
    names.dedup();
    names
}

/// A phone only when its punctuation can be removed without discarding letters or an extension.
fn phone_number(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || !value.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '(' | ')' | '-' | '.' | ' ' | '\t')) {
        return None;
    }
    let digits: String = value.chars().filter(char::is_ascii_digit).collect();
    (digits.len() >= 3).then_some(digits)
}

/// Who is there already, as a file without identifiers can tell. Someone is the same person when
/// an address and a name are both the same, or when one of the two has the address and no name:
/// a family, or `contact@`, has one address for several people, and losing someone is worse than
/// having them twice. Without an address, a number and a name must agree; without either, a name
/// and the rest of the line, but for the categories (each program has its own). Each is kept as its hash: a long name isn't copied for each address it has.
#[derive(Default)]
pub(super) struct Known {
    hasher: RandomState,
    /// Every address there is.
    addresses: HashSet<u64>,
    /// Those of someone without a name, until one with a name is taken for them.
    nameless: HashSet<u64>,
    /// Each address with each name it has.
    named: HashSet<u64>,
    /// Each number with each name it has.
    numbers: HashSet<u64>,
    /// The lines of those with neither, with each name they have.
    lines: HashSet<u64>,
}

/// What tells who someone is, as [`Known`] keeps it.
struct Who {
    /// Each address, and the address with each name.
    addresses: Vec<(u64, Vec<u64>)>,
    numbers: Vec<u64>,
    lines: Vec<u64>,
}

impl Known {
    fn who(&self, card: &Card) -> Who {
        let hash = |what: &str, name: &str| self.hasher.hash_one((what, name));
        let mut names = names(card);
        let addresses: Vec<(u64, Vec<u64>)> = card
            .emails
            .iter()
            .map(|e| e.value.trim().to_lowercase())
            .filter(|e| !e.is_empty())
            .map(|e| (hash(&e, ""), names.iter().map(|name| hash(&e, name)).collect()))
            .collect();
        // A company has a number as a person does.
        if names.is_empty() {
            names.extend(name_key(&card.org));
        }
        let numbers: Vec<u64> = card
            .phones
            .iter()
            .filter_map(|phone| phone_number(&phone.value))
            .flat_map(|number| names.iter().map(|name| hash(&number, name)).collect::<Vec<_>>())
            .collect();
        let mut lines = Vec::new();
        if addresses.is_empty() && numbers.is_empty() {
            let unnamed = Card { name: String::new(), given: String::new(), family: String::new(), name_rest: String::new(), ..card.clone() };
            let rest = csv::line(&Card { categories: Vec::new(), note: card.note.trim_end().to_string(), ..unnamed });
            if names.is_empty() {
                names.push(String::new());
            }
            lines.extend(names.iter().map(|name| hash(&rest, name)));
        }
        Who { addresses, numbers, lines }
    }

    /// Everyone of `there` is known.
    pub(super) fn of<'a>(there: impl IntoIterator<Item = &'a Card>) -> Known {
        let mut known = Known::default();
        for card in there {
            known.add(known.who(card));
        }
        known
    }

    fn add(&mut self, who: Who) {
        for (address, named) in who.addresses {
            if named.is_empty() {
                self.nameless.insert(address);
            }
            self.addresses.insert(address);
            self.named.extend(named);
        }
        self.numbers.extend(who.numbers);
        self.lines.extend(who.lines);
    }

    /// Whether `card` is someone there already; if not, they are from now on.
    pub(super) fn seen(&mut self, card: &Card) -> bool {
        let who = self.who(card);
        let there = if who.addresses.is_empty() {
            who.numbers.iter().any(|number| self.numbers.contains(number)) || who.lines.iter().any(|line| self.lines.contains(line))
        } else if who.addresses.iter().all(|(_, named)| named.is_empty()) {
            who.addresses.iter().any(|(address, _)| self.addresses.contains(address))
        } else {
            who.addresses.iter().flat_map(|(_, named)| named).any(|named| self.named.contains(named))
        };
        if there {
            return true;
        }
        // The one without a name is this person, and nobody else after them.
        if let Some((address, named)) = who.addresses.iter().find(|(address, _)| self.nameless.contains(address)) {
            self.nameless.remove(address);
            self.named.extend(named);
            return true;
        }
        self.add(who);
        false
    }
}

/// Those of an account whose server gives every contact its own identifier (Exchange, Microsoft
/// 365): the file's can't say who of it came in already. Each of them stands for one person of
/// the file, whoever has an address and a name in common with them (a number and a name, or the
/// name when there's neither), and for no other: two cards of one person are two, here as there.
pub(super) struct Twins {
    hasher: RandomState,
    /// Those that have each trait, by their place.
    of: HashMap<u64, Vec<usize>>,
    /// Those a card of the file was taken for.
    taken: Vec<bool>,
}

impl Twins {
    pub(super) fn of<'a>(there: impl IntoIterator<Item = &'a Card>) -> Twins {
        let mut twins = Twins { hasher: RandomState::new(), of: HashMap::new(), taken: Vec::new() };
        for card in there {
            for key in twins.traits(card) {
                twins.of.entry(key).or_default().push(twins.taken.len());
            }
            twins.taken.push(false);
        }
        twins
    }

    fn traits(&self, card: &Card) -> Vec<u64> {
        let hash = |what: &str, name: &str| self.hasher.hash_one((what, name));
        let mut names = names(card);
        if card.is_group() {
            return names.iter().map(|name| hash("group", name)).collect();
        }
        let addresses: Vec<String> = card.emails.iter().map(|e| e.value.trim().to_lowercase()).filter(|e| !e.is_empty()).collect();
        if names.is_empty() && !addresses.is_empty() {
            return addresses.iter().map(|a| hash(a, "")).collect();
        }
        if names.is_empty() {
            names.extend(name_key(&card.org));
        }
        let numbers = card.phones.iter().filter_map(|phone| phone_number(&phone.value));
        let mut by: Vec<String> = if addresses.is_empty() { numbers.collect() } else { addresses };
        if by.is_empty() {
            by.push(String::new());
        }
        by.iter().flat_map(|what| names.iter().map(|name| hash(what, name)).collect::<Vec<_>>()).collect()
    }

    /// Whether one there, that no card of the file was taken for yet, is `card`.
    pub(super) fn take(&mut self, card: &Card) -> bool {
        for key in self.traits(card) {
            let Some(places) = self.of.get_mut(&key) else { continue };
            while let Some(place) = places.pop() {
                if let Some(taken) = self.taken.get_mut(place).filter(|taken| !**taken) {
                    *taken = true;
                    return true;
                }
            }
        }
        false
    }
}
