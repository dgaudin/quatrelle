// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV opened as bytes, repeat-import identity, and the displayed people written back.

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};

use quatrelle_model::vcard::csv;

use super::*;

/// Why a file isn't read as contacts, or some aren't written ([`csv::MAX_CARDS`],
/// [`csv::MAX_OUTPUT_BYTES`]): said in the interface's language.
const NOT_CONTACTS: &str = "none of its columns is a contact's, or it is too big to be read";
const TOO_MANY: &str = "a CSV file holds 50,000 contacts at most";
const TOO_BIG: &str = "these contacts make a CSV file of more than 16 MB: choose an address book, or search for some";
pub const CONTACTS_CSV_REFUSALS: [&str; 3] = [NOT_CONTACTS, TOO_MANY, TOO_BIG];

/// Contacts written as a CSV ([`Session::contacts_csv`]).
#[derive(Debug)]
pub struct ContactsCsv {
    pub bytes: Vec<u8>,
    /// How many contacts are in it.
    pub contacts: usize,
    /// Those of them with something no column holds: only a `.vcf` has it.
    pub incomplete: usize,
    /// The contact groups left out.
    pub groups: usize,
}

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
struct Known {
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
            let rest = csv::line(&Card { categories: Vec::new(), ..unnamed });
            if names.is_empty() {
                names.push(String::new());
            }
            lines.extend(names.iter().map(|name| hash(&rest, name)));
        }
        Who { addresses, numbers, lines }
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
    fn seen(&mut self, card: &Card) -> bool {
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

impl Session {
    /// What a contacts CSV would add to the default book of the account on screen. The bytes stay
    /// bytes until the model has detected their encoding; no UID is invented for identity.
    pub(crate) fn file_csv(&mut self, bytes: &[u8]) -> Result<FromFile<Card>, CmdError> {
        let account = self.pim_account(None)?;
        let p = self.pim_mut(&account);
        let book = p.default_book().ok_or_else(|| CmdError::Disabled("no address book to add to".into()))?;
        let mut held = FromFile::new(account.clone(), book.id.clone(), book.name.clone());
        let read = csv::read(bytes).ok_or_else(|| CmdError::Params(NOT_CONTACTS.into()))?;
        let csv::Read { cards, unread, ignored } = read;
        held.unreadable = unread;
        held.ignored = ignored;
        // Those of an address book shared with the user aren't theirs: having someone there takes
        // nobody out of the file. A contact group is no person.
        let shared: HashSet<&str> = p.books.iter().filter(|b| b.read_only).map(|b| b.id.as_str()).collect();
        let mut known = Known::default();
        for there in p.cards.iter().filter(|there| !shared.contains(there.book.as_str()) && !there.card.is_group()) {
            known.add(known.who(&there.card));
        }
        for card in cards {
            if people::check_card(&card).is_err() {
                held.unreadable = held.unreadable.saturating_add(1);
                continue;
            }
            let seen = known.seen(&card);
            held.take(card, seen, MAX_FILE_CARDS);
        }
        Ok(held)
    }

    /// The people matching `query`, optionally in exactly one account and book, as a CSV. It holds
    /// what its columns can and no more: the answer says how many contacts have something else, and
    /// how many contact groups, which are no person, were left out. More than its card or
    /// output-byte cap is refused, never cut.
    pub fn contacts_csv(&self, query: &str, account: Option<&str>, book: Option<&str>) -> Result<ContactsCsv, CmdError> {
        let scope = match (account, book) {
            (Some(account), Some(book)) => Some((account, book)),
            (None, None) => None,
            _ => return Err(CmdError::Params("`account` and `book` must be given together".into())),
        };
        if let Some((account, book)) = scope {
            if self.account(account).is_none() {
                return Err(CmdError::Params(format!("no account `{account}`")));
            }
            let found = self.pim.get(account).is_some_and(|p| p.books.iter().any(|b| b.id.as_str() == book));
            if !found {
                return Err(CmdError::Params(format!("no address book `{book}` in account `{account}`")));
            }
        }
        let mut people = self.people(query);
        if let Some((account, book)) = scope {
            people.retain(|person| person.account == account && person.book == book);
        }
        let found = people.len();
        people.retain(|person| !person.card.is_group());
        let groups = found.saturating_sub(people.len());
        if people.len() > csv::MAX_CARDS {
            return Err(CmdError::Params(TOO_MANY.into()));
        }
        let contacts = people.len();
        let cards: Vec<Card> = people.into_iter().map(|person| person.card).collect();
        let text = csv::write_bounded(&cards, csv::MAX_OUTPUT_BYTES).ok_or_else(|| CmdError::Params(TOO_BIG.into()))?;
        let incomplete = cards.iter().filter(|card| !csv::whole(card)).count();
        Ok(ContactsCsv { bytes: text.into_bytes(), contacts, incomplete, groups })
    }
}
