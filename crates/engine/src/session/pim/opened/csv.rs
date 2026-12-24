// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts CSV opened as bytes, repeat-import identity, and the displayed people written back.

use std::collections::HashSet;

use quatrelle_model::vcard::csv;

use super::*;

/// The person's own name, without the address or number `Card::display` can fall back to.
fn person_name(card: &Card) -> String {
    let name = if card.name.trim().is_empty() { format!("{} {}", card.given.trim(), card.family.trim()) } else { card.name.clone() };
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    quatrelle_model::search::fold_word(&name).into_owned()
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

/// Conservative identities for one card. An address identifies a card on its own; without one,
/// a number and the folded name must agree. Name-only and number-only cards compare the exact
/// CSV projection instead, so two different people who share a name or a number stay distinct.
fn identity_keys(card: &Card) -> Vec<String> {
    let mut keys: Vec<String> = card
        .emails
        .iter()
        .map(|email| email.value.trim().to_lowercase())
        .filter(|email| !email.is_empty())
        .map(|email| format!("email:{email}"))
        .collect();
    if !keys.is_empty() {
        return keys;
    }
    let name = person_name(card);
    let phones: Vec<String> = card.phones.iter().filter_map(|phone| phone_number(&phone.value)).collect();
    if !name.is_empty() && !phones.is_empty() {
        keys = phones.into_iter().map(|phone| format!("phone-name:{phone}:{name}")).collect();
        return keys;
    }
    vec![format!("projection:{}", csv::write(std::slice::from_ref(card)))]
}

impl Session {
    /// What a contacts CSV would add to the default book of the account on screen. The bytes stay
    /// bytes until the model has detected their encoding; no UID is invented for identity.
    pub(crate) fn file_csv(&mut self, bytes: &[u8]) -> Result<FromFile<Card>, CmdError> {
        let account = self.pim_account(None)?;
        let p = self.pim_mut(&account);
        let book = p.default_book().ok_or_else(|| CmdError::Disabled("no address book to add to".into()))?;
        let mut held = FromFile::new(account.clone(), book.id.clone(), book.name.clone());
        let read = csv::read(bytes).ok_or_else(|| CmdError::Params("no contact columns could be read as CSV".into()))?;
        let csv::Read { cards, unread, ignored } = read;
        held.unreadable = unread;
        held.ignored = ignored;
        let mut seen: HashSet<String> = p.cards.iter().flat_map(|stored| identity_keys(&stored.card)).collect();
        let mut readable = 0usize;
        for card in cards {
            if people::check_card(&card).is_err() {
                held.unreadable = held.unreadable.saturating_add(1);
                continue;
            }
            // The same rows form the contribution on every reading: a repeat can't accept the
            // tail that the first one left past the cap just because the first rows are now known.
            let past = readable >= MAX_FILE_CARDS;
            readable = readable.saturating_add(1);
            if past {
                held.more = held.more.saturating_add(1);
                continue;
            }
            let keys = identity_keys(&card);
            let known = keys.iter().any(|key| seen.contains(key));
            // Only a card inside the file's contribution can identify a later row. An invalid
            // row or one past the cap adds no identity of its own.
            if !known {
                seen.extend(keys);
            }
            held.take(card, known, MAX_FILE_CARDS);
        }
        Ok(held)
    }

    /// The people matching `query`, optionally in exactly one account and book, as CSV bytes and
    /// their number. This is the same explicit, limited projection as `vcard::csv::write`, not a
    /// full vCard serialization. More than its card or output-byte cap is refused, never cut.
    pub fn contacts_csv(&self, query: &str, account: Option<&str>, book: Option<&str>) -> Result<(Vec<u8>, usize), CmdError> {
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
        if people.len() > csv::MAX_CARDS {
            return Err(CmdError::Params(format!("too many contacts to export as CSV: {} at most", csv::MAX_CARDS)));
        }
        let contacts = people.len();
        let cards: Vec<Card> = people.into_iter().map(|person| person.card).collect();
        let text = csv::write_bounded(&cards, csv::MAX_OUTPUT_BYTES)
            .ok_or_else(|| CmdError::Params(format!("contacts CSV export is too big: {} bytes at most", csv::MAX_OUTPUT_BYTES)))?;
        let bytes = text.into_bytes();
        Ok((bytes, contacts))
    }
}
