// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People: the contact groups kept in the address books (Outlook's personal groups), offered by
//! name in a message's fields, its suggestions and the address book, by their item id
//! (`Team <group:ID>`), and expanded into their members when the message goes, as Outlook
//! expands a personal group ([`Session::people_expand`]).
//!
//! One on an Exchange server goes by its item's id there, and the server says who its members
//! are (one that doesn't resolve it by its name, as grommunio's `ResolveNames`, still has it
//! here). Every other one (on this computer, in a CardDAV address book, not sent to Exchange
//! yet) holds its members in its card: it goes by an id made of its card's uid
//! ([`local_ref`]), and is expanded here ([`members`]).

use quatrelle_model::addr::valid_item_id;
pub use quatrelle_model::pim::GROUPS_BOOK;
use quatrelle_model::search::fold_word;
use quatrelle_model::{Addressee, AddresseeKind};

use super::*;

mod editing;
mod members;
mod seen;

pub use editing::{GroupChange, MAX_GROUP_NAME, MAX_GROUP_NOTE};
pub(crate) use members::plain_member;
pub use members::{GroupPeople, GroupRow};
pub use seen::GroupNews;
pub(crate) use seen::SeenGroups;

/// Most groups offered for one name.
const MAX_FITTING: usize = 20;
/// Most groups looked at in an account (an address book of a few thousand has a few dozen).
const MAX_GROUPS: usize = 2000;

/// What the id of a group expanded here begins with: never an Exchange item's.
const LOCAL_REF: &str = "_card_";

/// A contact group kept here: whose, in which book, its card, and itself as a field's entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptGroup {
    pub account: String,
    pub book: String,
    pub uid: String,
    pub who: Addressee,
}

/// The id a group expanded here goes by: its card's uid, in the characters an item id has
/// (`None`: a uid too long for one).
fn local_ref(uid: &str) -> Option<String> {
    let mut out = String::from(LOCAL_REF);
    for b in uid.bytes() {
        out.push_str(&format!("{b:02x}"));
    }
    (!uid.is_empty() && valid_item_id(&out)).then_some(out)
}

/// The card's uid [`local_ref`] was made of.
pub(crate) fn local_uid(item_id: &str) -> Option<String> {
    let hex = item_id.trim().strip_prefix(LOCAL_REF).filter(|h| !h.is_empty() && h.len() % 2 == 0 && h.is_ascii())?;
    let bytes: Option<Vec<u8>> =
        (0..hex.len()).step_by(2).map(|i| hex.get(i..i.saturating_add(2)).and_then(|h| u8::from_str_radix(h, 16).ok())).collect();
    String::from_utf8(bytes?).ok()
}

/// Whether a card is a group its Exchange server has: the server says its members, and the card
/// holds only what changed here since.
fn on_its_server(c: &StoredCard) -> bool {
    c.href.starts_with("contact:")
}

impl Session {
    /// The contact groups kept in `account`'s address books (every account's when `None`), each
    /// with its item id: a field can take one and expand it.
    pub fn kept_groups(&self, account: Option<&str>) -> Vec<KeptGroup> {
        let mut out = Vec::new();
        for (a, p) in self.pim.iter().filter(|(a, _)| account.is_none_or(|x| x == a.as_str())) {
            for c in &p.cards {
                if out.len() >= MAX_GROUPS {
                    return out;
                }
                out.extend(group_of(a, c));
            }
        }
        out
    }

    /// The groups offered while writing from `account`: its own, and the other accounts' that
    /// are expanded here (an Exchange group is its own account's server's to expand).
    pub(crate) fn groups_offered(&self, account: Option<&str>) -> Vec<KeptGroup> {
        let mut out = self.kept_groups(None);
        out.retain(|g| account == Some(g.account.as_str()) || local_uid(&g.who.item_id).is_some());
        out
    }

    /// The contact group a card is, when it's one.
    pub fn kept_group(&self, uid: &str) -> Option<KeptGroup> {
        let (a, c) = self.stored_card(uid)?;
        group_of(a, c)
    }

    /// The first card with this uid, as [`Session::person_ref`] finds it, and its account.
    fn stored_card(&self, uid: &str) -> Option<(&str, &StoredCard)> {
        self.pim.iter().find_map(|(a, p)| p.cards.iter().find(|c| c.card.uid == uid).map(|c| (a.as_str(), c)))
    }

    /// The contact groups a name typed fits, writing from `account`: by its whole name, or the
    /// start of a word of it (case and accents aside, as the names here are matched).
    pub(crate) fn groups_named(&self, account: Option<&str>, token: &str) -> Vec<Addressee> {
        let typed = fold_word(token.trim());
        if typed.is_empty() {
            return Vec::new();
        }
        self.groups_offered(account)
            .into_iter()
            .filter(|g| {
                let name = fold_word(&g.who.name);
                name.contains(typed.as_ref())
            })
            .take(MAX_FITTING)
            .map(|g| g.who)
            .collect()
    }

    /// The contact groups whose name has `query` in it (every one for none), each as the address
    /// book lists it: its name, and its reference where an address would be (`group:ID`), which a
    /// field takes as the group. Only `book`'s (`(account, book)`) when given.
    pub(crate) fn groups_listed(&self, book: Option<(&str, &str)>, query: &str) -> Vec<EmailAddress> {
        let typed = fold_word(query.trim());
        self.kept_groups(book.map(|(a, _)| a))
            .into_iter()
            .filter(|g| book.is_none_or(|(_, b)| g.book == b))
            .filter(|g| typed.is_empty() || fold_word(&g.who.name).contains(typed.as_ref()))
            .map(|g| EmailAddress::new(g.who.name, quatrelle_model::addr::group_ref(&g.who.item_id)))
            .collect()
    }
}

/// A card of `account`'s as a contact group kept here: one with a usable item id, its server's
/// or one made of its uid.
fn group_of(account: &str, c: &StoredCard) -> Option<KeptGroup> {
    if !c.card.is_group() {
        return None;
    }
    let id = match c.href.strip_prefix("contact:") {
        Some(id) => Some(id.to_string()).filter(|id| valid_item_id(id)),
        None => local_ref(&c.card.uid),
    }?;
    let name = quatrelle_model::pim::plain_name(&c.card.display());
    let who = Addressee { item_id: id, ..Addressee::new(name, "", AddresseeKind::ContactGroup) };
    Some(KeptGroup { account: account.to_string(), book: c.book.clone(), uid: c.card.uid.clone(), who })
}
