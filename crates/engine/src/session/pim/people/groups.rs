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
//! ([`local_ref`]), and is expanded here ([`members`]). Two of those having one uid (an address
//! book copied from an account to another), each goes by its reference ([`card_ref`]) in it: a
//! message to one never goes to the other's people.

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

/// What's said of a group's reference from before others had its uid.
pub const SEVERAL_GROUPS: &str = "several contact groups go by this reference: choose the one you mean again";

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

impl KeptGroup {
    /// What names its card, and no other ([`card_ref`]).
    pub fn card(&self) -> String {
        card_ref(&self.account, &self.book, &self.uid)
    }
}

/// What's before each part of what names one of several groups of a uid, in its id: a uid has none.
const PART: char = '\u{1f}';

/// The id a group expanded here goes by: its card's uid, in the characters an item id has
/// (`None`: a uid too long for one).
fn local_ref(uid: &str) -> Option<String> {
    if uid.is_empty() || uid.starts_with(PART) { None } else { hexed(uid) }
}

/// [`local_ref`] of one of several groups having `uid`: with its account and its book (`None`: too
/// long for an id).
fn placed_ref(account: &str, book: &str, uid: &str) -> Option<String> {
    if uid.is_empty() { None } else { hexed(&format!("{PART}{account}{PART}{book}{PART}{uid}")) }
}

fn hexed(text: &str) -> Option<String> {
    let mut out = String::from(LOCAL_REF);
    for b in text.bytes() {
        out.push_str(&format!("{b:02x}"));
    }
    valid_item_id(&out).then_some(out)
}

/// What names the card of a group expanded here, by the id it goes by ([`local_ref`],
/// [`placed_ref`]): its uid, or its reference.
pub(crate) fn local_card(item_id: &str) -> Option<String> {
    let named = local_text(item_id)?;
    let Some(placed) = named.strip_prefix(PART) else { return Some(named::by_uid(&named).into_owned()) };
    let mut parts = placed.splitn(3, PART);
    Some(card_ref(parts.next()?, parts.next()?, parts.next()?))
}

fn local_text(item_id: &str) -> Option<String> {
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
        let shared = self.shared_groups();
        let mut out = Vec::new();
        for (a, p) in self.pim_in_order(None).into_iter().filter(|(a, _)| account.is_none_or(|x| x == *a)) {
            for c in &p.cards {
                if out.len() >= MAX_GROUPS {
                    return out;
                }
                out.extend(group_of(a, c, shared.contains(c.card.uid.as_str())));
            }
        }
        out
    }

    /// The uids that several groups expanded here have.
    fn shared_groups(&self) -> std::collections::HashSet<&str> {
        let (mut once, mut shared) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        for c in self.pim.values().flat_map(|p| &p.cards).filter(|c| c.card.is_group() && !on_its_server(c)) {
            if !once.insert(c.card.uid.as_str()) {
                shared.insert(c.card.uid.as_str());
            }
        }
        shared
    }

    /// The group that `named` ([`local_card`]) is, of `account` alone when given: one expanded
    /// here, else one sent to its server since. None when several have that uid.
    pub(crate) fn group_here(&self, account: Option<&str>, named: &str) -> Option<(&str, &StoredCard)> {
        let group = |a: &str, c: &StoredCard| c.card.is_group() && account.is_none_or(|x| x == a);
        self.stored_card_of(named, |a, c| group(a, c) && !on_its_server(c)).or_else(|| self.stored_card_of(named, group))
    }

    /// The groups offered while writing from `account`: its own, and the other accounts' that
    /// are expanded here (an Exchange group is its own account's server's to expand).
    pub(crate) fn groups_offered(&self, account: Option<&str>) -> Vec<KeptGroup> {
        let mut out = self.kept_groups(None);
        out.retain(|g| account == Some(g.account.as_str()) || local_card(&g.who.item_id).is_some());
        out
    }

    /// The contact group a card is, when it's one.
    pub fn kept_group(&self, who: &str) -> Option<KeptGroup> {
        let (a, c) = self.stored_card(who)?;
        let uid = c.card.uid.as_str();
        let twin = |x: &&StoredCard| x.card.uid == uid && x.card.is_group() && !on_its_server(x);
        let shared = c.card.is_group() && !on_its_server(c) && self.pim.values().flat_map(|p| &p.cards).filter(twin).nth(1).is_some();
        group_of(a, c, shared)
    }

    /// Why no contact group was found by `who`: nobody has that uid, several do, or it isn't one's.
    fn no_group(&self, who: &str) -> CmdError {
        if self.names_several(who) { self.no_contact(who) } else { CmdError::Params(format!("no contact group `{}`", named::said(who))) }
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
/// or one made of its uid, which other groups expanded here have too when `shared`.
fn group_of(account: &str, c: &StoredCard, shared: bool) -> Option<KeptGroup> {
    if !c.card.is_group() {
        return None;
    }
    let id = match c.href.strip_prefix("contact:") {
        Some(id) => Some(id.to_string()).filter(|id| valid_item_id(id)),
        // (Too long with its place: by its uid, which is then said to be several groups'.)
        None => if shared { placed_ref(account, &c.book, &c.card.uid) } else { None }.or_else(|| local_ref(&c.card.uid)),
    }?;
    let name = quatrelle_model::pim::plain_name(&c.card.display());
    let who = Addressee { item_id: id, ..Addressee::new(name, "", AddresseeKind::ContactGroup) };
    Some(KeptGroup { account: account.to_string(), book: c.book.clone(), uid: c.card.uid.clone(), who })
}
