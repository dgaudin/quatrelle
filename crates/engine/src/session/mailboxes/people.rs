// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The session: what an address is. Exchange's directory cannot tell a room from a person in
//! its answers, so the room lists (already loaded for the Room Finder) are the source of truth
//! for "this address is a room": they are asked as soon as an account is online, and again
//! once a day, quietly, without disturbing a Room Finder that is open.
//!
//! The directory's answers are kept in an index by address (a contact group, which has none, by
//! its item id), filled only by what the directory answered, never by a suggestion: it tells an
//! address's kind and feeds the suggestions ([`suggest`]). It is bounded by its own order
//! ([`INDEX_MAX`], the oldest out first), not by the answers kept: an entry the directory no
//! longer has may be suggested until newer ones push it out, the account goes or Quatrelle starts
//! again (the index isn't kept on disk). Check Names (Ctrl+K) still asks the server.
//!
//! What a field's names wait on, the choices they offer and what they came to are kept here by
//! field ([`FieldId`]); Check Names itself is `writing/names.rs`.

use std::collections::VecDeque;

use quatrelle_model::addr::{group_ref, parse_group_ref, valid_item_id};
use quatrelle_model::scheduling::Room;
use quatrelle_model::{Addressee, AddresseeKind};

use super::*;
use crate::session::scheduling::Fetched;

mod expand;
mod suggest;
pub use expand::{Expansion, MAX_SHOWN_MEMBERS, MAX_TOTAL};
use suggest::Cached;
pub use suggest::{FIELD_NAMES, FieldId, MAX_SUGGESTIONS, Source, Suggestion};

/// Most entries the directory index holds (the oldest go first).
pub const INDEX_MAX: usize = 30_000;

/// The room lists are asked again after this long (seconds).
pub const ROOMS_EVERY: i64 = 86_400;

/// A failed ask is tried again after this long (seconds).
pub const ROOMS_RETRY: i64 = 600;

/// What the session knows of the people and places addresses stand for.
#[derive(Default)]
pub(crate) struct People {
    /// Each account's rooms: the address (lower case) → the name.
    pub(crate) rooms: HashMap<String, HashMap<String, String>>,
    /// Which of them are equipment (a projector: invited, but no place), by account.
    pub(crate) equipment: HashMap<String, HashSet<String>>,
    /// When each account's room lists were last asked or answered, and whether that failed.
    pub(crate) rooms_asked: HashMap<String, (i64, bool)>,
    /// The accounts whose room set comes from the server's lists (a failed ask leaves it as it
    /// is), not from the calendar alone.
    pub(crate) rooms_from_server: HashSet<String>,
    /// The accounts with an ask out, and when it went: one at a time, whoever asks (an ask
    /// unanswered for [`ROOMS_RETRY`] is given up).
    pub(crate) rooms_out: HashMap<String, i64>,
    /// What the directory answered, by address in lower case (a contact group by
    /// `group:<item id>`), and the order the entries came in.
    pub(crate) index: HashMap<String, Indexed>,
    pub(crate) index_order: VecDeque<String>,
    /// Each list's members, by (account, the list's address in lower case or `group:<item id>`),
    /// and when each ask still out went.
    pub(crate) expansions: HashMap<(String, String), Fetched<Expansion>>,
    pub(crate) expansions_out: HashMap<(String, String), i64>,
    /// Who each contact group held when its people were last shown, by account, read when first
    /// needed (`pim/people/groups/seen.rs`).
    pub(crate) seen_groups: HashMap<String, crate::session::pim::people::groups::SeenGroups>,
    /// Each field's last suggestions, worked out again only when its text or the book changes.
    suggest_cache: HashMap<FieldId, Cached>,
    /// Suggestion passes run, and the entries they looked at.
    passes: u64,
    scanned: u64,
    /// Names fields wait on the directory for (Check Names, [`Session::people_resolve`]).
    pub(crate) pending: Vec<NameCheck>,
    /// Names several people fit, for the one meant to be chosen.
    pub(crate) choices: Vec<NameChoice>,
    /// What each field's names came to, until the field takes them; the field recorded to
    /// longest ago first.
    pub(crate) outcomes: Vec<(FieldId, Vec<(String, Outcome)>)>,
    /// Names looked up here (`local_names`), counted for the tests of bounded work.
    pub(crate) lookups: u64,
}

/// An entry of the directory index, with its name folded as search folds it (lower case, accents
/// gone: matched on every key typed).
pub(crate) struct Indexed {
    pub(crate) who: Addressee,
    pub(crate) name_folded: String,
    /// The accounts whose directory answered with them.
    pub(crate) accounts: Vec<String>,
}

/// An entry's place in the index: its address in lower case, or a contact group's reference.
fn index_key(a: &Addressee) -> Option<String> {
    let address = a.address.trim().to_ascii_lowercase();
    if !address.is_empty() {
        Some(address)
    } else if a.kind == AddresseeKind::ContactGroup && valid_item_id(&a.item_id) {
        Some(group_ref(&a.item_id))
    } else {
        None
    }
}

impl Session {
    /// Replace an account's room set with these rooms (`from_server`: the server's lists gave
    /// them); what the book answers changed.
    pub(crate) fn set_room_set(&mut self, account: &str, rooms: &[Room], from_server: bool) {
        let set: HashMap<String, String> =
            rooms.iter().map(|r| (r.email.trim().to_ascii_lowercase(), r.name.clone())).filter(|(e, _)| !e.is_empty()).collect();
        self.people.rooms.insert(account.to_string(), set);
        let equipment: HashSet<String> = rooms.iter().filter(|r| r.equipment).map(|r| r.email.trim().to_ascii_lowercase()).collect();
        self.people.equipment.insert(account.to_string(), equipment);
        if from_server {
            self.people.rooms_from_server.insert(account.to_string());
        } else {
            self.people.rooms_from_server.remove(account);
        }
        self.contacts.changed();
    }

    /// An account is gone: so are its rooms.
    pub(crate) fn forget_rooms(&mut self, account: &str) {
        self.people.rooms.remove(account);
        self.people.equipment.remove(account);
        self.people.rooms_asked.remove(account);
        self.people.rooms_from_server.remove(account);
        self.people.rooms_out.remove(account);
        self.rooms.remove(account);
        // Its rooms, and the shared mailboxes it opened, are no longer suggested.
        self.contacts.changed();
    }

    /// Ask the server for an account's room lists, unless an ask is already out.
    pub(crate) fn ask_rooms(&mut self, account: &str) {
        let now = self.clock.now;
        if self.people.rooms_out.get(account).is_some_and(|&at| now.saturating_sub(at) < ROOMS_RETRY) {
            return;
        }
        self.people.rooms_out.insert(account.to_string(), now);
        self.jobs.push(Job::GetRooms { account: account.to_string() });
    }

    /// The name of a room, when the address is one of an account's rooms.
    pub fn room_name(&self, account: &str, email: &str) -> Option<&str> {
        let email = email.trim().to_ascii_lowercase();
        self.people.rooms.get(account)?.get(&email).map(String::as_str)
    }

    /// Whether an address is equipment the server listed (a projector, a car: invited with
    /// `CUTYPE=RESOURCE`, its name no place); `account` narrows it to that account's.
    pub fn is_equipment(&self, account: Option<&str>, email: &str) -> bool {
        let email = email.trim().to_ascii_lowercase();
        match account {
            Some(a) => self.people.equipment.get(a).is_some_and(|e| e.contains(&email)),
            None => self.people.equipment.values().any(|e| e.contains(&email)),
        }
    }

    /// What an address stands for: a room (the room lists), a shared mailbox opened by an
    /// account, what the directory said it is, a person written to or heard from, or nothing
    /// known. `account` narrows the rooms to those of one account.
    pub fn addressee_kind(&self, account: Option<&str>, email: &str) -> AddresseeKind {
        self.kind_lower(account, &email.trim().to_ascii_lowercase())
    }

    /// [`Session::addressee_kind`] of an address already trimmed and in lower case.
    pub(crate) fn kind_lower(&self, account: Option<&str>, email: &str) -> AddresseeKind {
        let is_room = match account {
            Some(a) => self.people.rooms.get(a).is_some_and(|r| r.contains_key(email)),
            None => self.people.rooms.values().any(|r| r.contains_key(email)),
        };
        if is_room {
            AddresseeKind::Room
        } else if self.accounts.iter().any(|a| a.config.shared_mailboxes.iter().any(|m| m.eq_ignore_ascii_case(email))) {
            AddresseeKind::SharedMailbox
        } else if let Some(kind) = self.people.index.get(email).map(|e| e.who.kind).filter(|k| *k != AddresseeKind::Unknown) {
            kind
        } else if self.known_contact(email).is_some() {
            AddresseeKind::Person
        } else {
            AddresseeKind::Unknown
        }
    }

    /// What the directory answered for an address (a contact group: for its `group:<item id>`,
    /// whose item id keeps its case).
    pub fn directory_known(&self, email: &str) -> Option<&Addressee> {
        let key = email.trim();
        let key = if parse_group_ref(key).is_some() { key.to_string() } else { key.to_ascii_lowercase() };
        self.people.index.get(&key).map(|e| &e.who)
    }

    /// Keep what `account`'s directory answered in the index (only answers fill it, never
    /// suggestions): an entry known already is brought up to date, a new one goes in last, and past
    /// [`INDEX_MAX`] the oldest go.
    pub(crate) fn index_directory(&mut self, account: &str, people: &[Addressee]) {
        let p = &mut self.people;
        for a in people {
            let Some(key) = index_key(a) else { continue };
            let mut accounts = p.index.get_mut(&key).map(|e| std::mem::take(&mut e.accounts)).unwrap_or_default();
            if !accounts.iter().any(|x| x == account) {
                accounts.push(account.to_string());
            }
            let entry = Indexed { who: a.clone(), name_folded: quatrelle_model::search::fold_word(&a.name).into_owned(), accounts };
            if p.index.insert(key.clone(), entry).is_none() {
                p.index_order.push_back(key);
            }
            while p.index.len() > INDEX_MAX {
                let Some(old) = p.index_order.pop_front() else { break };
                p.index.remove(&old);
            }
        }
    }

    /// A window closed: its fields' last suggestions go.
    pub(crate) fn forget_window_suggestions(&mut self, window: u64) {
        self.people.suggest_cache.retain(|f, _| f.window != window);
    }

    /// One field closed: its last suggestions go.
    pub(crate) fn forget_field_suggestions(&mut self, field: FieldId) {
        self.people.suggest_cache.remove(&field);
    }

    /// An account is gone: what its directory answered goes too (whole: which of the accounts said
    /// an entry's name last isn't kept).
    pub(crate) fn clear_directory_index(&mut self) {
        self.people.index.clear();
        self.people.index_order.clear();
    }
}
