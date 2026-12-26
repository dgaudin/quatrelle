// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: what a session learns of a server that answers otherwise than Exchange documents (a
//! grommunio server, among others), so the next request is asked the way it's answered. Seen
//! once, it holds until the session ends: a server doesn't change its ways under a session.

use super::*;

/// What this session learnt of the server.
#[derive(Clone, Debug, Default)]
pub(crate) struct Learnt {
    /// Whether the server searches by the words of a `QueryString` (Exchange's own index): `None`
    /// until a search tells, `Some(false)` for one that ignores them and lists every message of
    /// the folders asked.
    words: Cell<Option<bool>>,
    /// A search by fields leaves the recipients out: the server refused them.
    narrow_search: Cell<bool>,
    /// Contact groups are read whole (`GetItem`): the server doesn't expand one by its id.
    groups_read_whole: Cell<bool>,
    /// The server says a contact group's members neither way.
    group_members_unknown: Cell<bool>,
    /// The server doesn't give the first lines of the messages it lists.
    no_previews: Cell<bool>,
    /// Operations the server doesn't offer (it doesn't know the request), by name.
    not_offered: RefCell<Vec<String>>,
    /// The server sends its notifications only when an answer of them ends.
    streams_held: Cell<bool>,
    /// Colleagues' X.500 names as the server's Autodiscover gave them (`None`: it gave none), by
    /// address.
    legacy_dns: RefCell<HashMap<String, Option<String>>>,
}

impl Learnt {
    pub(crate) fn narrow_search(&self) -> bool {
        self.narrow_search.get()
    }

    pub(crate) fn note_narrow_search(&self) {
        self.narrow_search.set(true);
    }

    pub(crate) fn groups_read_whole(&self) -> bool {
        self.groups_read_whole.get()
    }

    pub(crate) fn note_groups_read_whole(&self) {
        self.groups_read_whole.set(true);
    }

    pub(crate) fn no_previews(&self) -> bool {
        self.no_previews.get()
    }

    pub(crate) fn note_no_previews(&self) {
        self.no_previews.set(true);
    }

    pub(crate) fn group_members_unknown(&self) -> bool {
        self.group_members_unknown.get()
    }

    pub(crate) fn note_group_members_unknown(&self) {
        self.group_members_unknown.set(true);
    }
}

impl Learnt {
    /// The most operations remembered as not offered (there are only so many optional ones).
    const MAX_NOT_OFFERED: usize = 32;

    pub(crate) fn streams_held(&self) -> bool {
        self.streams_held.get()
    }

    pub(crate) fn note_streams_held(&self) {
        self.streams_held.set(true);
    }

    pub(crate) fn legacy_dn(&self, address: &str) -> Option<Option<String>> {
        self.legacy_dns.borrow().get(address).cloned()
    }

    pub(crate) fn keep_legacy_dn(&self, address: &str, dn: Option<String>) {
        let mut all = self.legacy_dns.borrow_mut();
        if all.len() < 500 {
            all.insert(address.to_string(), dn);
        }
    }

    pub(crate) fn note_not_offered(&self, op: &str) {
        let mut list = self.not_offered.borrow_mut();
        if !list.iter().any(|o| o == op) && list.len() < Self::MAX_NOT_OFFERED {
            list.push(op.to_string());
        }
    }
}

impl Client {
    /// Whether the server offers an operation, as far as this session knows (a server that
    /// doesn't know a request is never asked it again).
    pub(crate) fn offers(&self, op: &str) -> bool {
        !self.learnt.not_offered.borrow().iter().any(|o| o == op)
    }

    /// Whether the server searches by words, as far as this session knows.
    pub(crate) fn words_searched(&self) -> Option<bool> {
        self.learnt.words.get()
    }

    /// What a search told of the server's searching by words, said once in the log.
    pub(crate) fn note_words_heeded(&self, heeded: bool) {
        if self.learnt.words.replace(Some(heeded)).is_none() && !heeded {
            log::info!("ews: the server lists every message for a search by words: searched by the subject and the addresses this session");
        }
    }
}
