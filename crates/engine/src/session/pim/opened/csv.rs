// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV opened as bytes, repeat-import identity, and the displayed people written back.

use quatrelle_model::vcard::csv;

use super::known::Known;
use super::*;

/// Why a file isn't read as contacts, or some aren't written ([`csv::MAX_CARDS`],
/// [`csv::MAX_OUTPUT_BYTES`]): said in the interface's language.
const NOT_CONTACTS: &str = "none of its columns is a contact's, or it is too big to be read";
const TOO_MANY: &str = "a CSV file holds 50,000 contacts at most";
const TOO_BIG: &str = "these contacts make a CSV file of more than 16 MB: choose an address book, or search for some";
pub(super) const REFUSALS: [&str; 3] = [NOT_CONTACTS, TOO_MANY, TOO_BIG];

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

impl Session {
    /// What a contacts CSV would add to the default book of the account on screen. The bytes stay
    /// bytes until the model has detected their encoding; no UID is invented for identity.
    pub(crate) fn file_csv(&mut self, bytes: &[u8]) -> Result<FromFile<Card>, CmdError> {
        let account = self.pim_account(None)?;
        let today = self.clock.now.saturating_add(i64::from(self.clock.offset)).div_euclid(86_400);
        let (year, month, day) = quatrelle_model::dates::civil_from_days(today);
        let today = u32::try_from(year).ok().map(|year| (year, month, day));
        let p = self.pim_mut(&account);
        let book = p.default_book().ok_or_else(|| CmdError::Disabled("no address book to add to".into()))?;
        let mut held = FromFile::new(account.clone(), book.id.clone(), book.name.clone());
        let read = csv::read_on(bytes, today).ok_or_else(|| CmdError::Params(NOT_CONTACTS.into()))?;
        let csv::Read { cards, unread, ignored } = read;
        held.unreadable = unread;
        held.ignored = ignored;
        let mut known = Known::of(own_people(p));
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
        let mut people = self.shown_people(query, account, book)?;
        let found = people.len();
        people.retain(|(_, there)| !there.card.is_group());
        let groups = found.saturating_sub(people.len());
        if people.len() > csv::MAX_CARDS {
            return Err(CmdError::Params(TOO_MANY.into()));
        }
        let contacts = people.len();
        let cards = || people.iter().map(|(_, there)| &there.card);
        let text = csv::write_bounded(cards(), csv::MAX_OUTPUT_BYTES).ok_or_else(|| CmdError::Params(TOO_BIG.into()))?;
        // (An Exchange contact's picture isn't in its card.)
        let incomplete = cards().filter(|card| !csv::whole(card) || self.own_photo(card).is_some()).count();
        Ok(ContactsCsv { bytes: text.into_bytes(), contacts, incomplete, groups })
    }
}
