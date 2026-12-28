// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Address books made, renamed and deleted here ([`BookChange`]), kept with the account's
//! calendars and address books until a sync does the same on its server; and the books kept on
//! this computer alone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BookInfo, LOCAL, StoredCard, Tombstone};
use crate::vcard::{Card, ContactFlag};

mod sent;

pub use sent::{SentCards, card_print};

/// What's put before the id of an address book made on this computer, besides the account's
/// first one ([`LOCAL`]).
pub const LOCAL_BOOK: &str = "local:";

/// The most changes to address books waiting at once (one more is refused until a sync).
pub const MAX_BOOK_CHANGES: usize = 32;

/// The longest name of an address book, in characters.
pub const BOOK_NAME_CHARS: usize = 255;

/// Whether an address book is kept on this computer alone (its cards never go to a server).
pub fn is_local_book(id: &str) -> bool {
    id == LOCAL || id.strip_prefix(LOCAL_BOOK).is_some_and(|rest| !rest.is_empty())
}

/// A change to an account's address books made here, done on its server by the next sync, which
/// says so ([`super::DavSync::book_changes_done`]); the books are then read again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "camelCase")]
pub enum BookChange {
    /// A new address book called `name` (CardDAV: a collection in the account's home; Exchange:
    /// a contacts folder under its Contacts).
    Create { name: String },
    /// One renamed (`book`: its id, as the account lists it).
    Rename { book: String, name: String },
    /// One deleted with its contacts (Exchange: into Deleted Items).
    Delete { book: String },
}

impl BookChange {
    /// The address book it changes (none for one to make).
    pub fn book(&self) -> Option<&str> {
        match self {
            BookChange::Create { .. } => None,
            BookChange::Rename { book, .. } | BookChange::Delete { book } => Some(book),
        }
    }
}

/// A contact changed here that its server has, as the server last had it: the book its item is
/// in there, and its card ([`super::Pim::card_bases`]). Exchange is sent only what changed since,
/// field by field, so what Quatrelle doesn't read of the item stays (its picture, its files, the
/// fields it has no place for); a book changed since is the item moved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardBase {
    pub book: String,
    pub card: Card,
}

/// An address book deleted here that its server hasn't deleted yet ([`super::Pim::books_deleting`]):
/// what only this computer has of it, put back if the server refuses — its entry, its contacts
/// changed here and not sent yet, and the flags kept here for its contacts (by uid).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookDeleting {
    pub book: BookInfo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsent: Vec<StoredCard>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub flags: BTreeMap<String, ContactFlag>,
}

/// The most contacts moved out of a server's book at once whose copy isn't made yet
/// ([`super::Pim::moves_out`]): past it, the oldest is let go of (its original comes back
/// where it was, nothing lost).
pub const MAX_MOVES_OUT: usize = 2_000;

/// A contact moved from a server's address book to another account's: the original, on its
/// server, is deleted (`was`) only once the copy is made there, as the account `to` gives it
/// the item of the card `uid` (a copy refused there, or a sync that fails, leaves the original
/// where it was). Meanwhile it isn't read back where it was.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardMoveOut {
    pub was: Tombstone,
    pub to: String,
    pub uid: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_books_are_told_apart() {
        assert!(is_local_book(LOCAL) && is_local_book("local:x1"));
        assert!(!is_local_book("local:") && !is_local_book("ews:contacts") && !is_local_book("https://dav.example/card/main/"));
    }
}
