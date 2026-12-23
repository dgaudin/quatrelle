// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The people: those the directory finds for a new conversation, and the names of those who wrote and
//! aren't members of their space any more, many at once.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::time::Duration;

use quatrelle_model::pim::teams::{PEOPLE_FOUND, PEOPLE_QUERY_CHARS, Person};
use quatrelle_model::pim::webex::assumed::PEOPLE_AT_ONCE;
use quatrelle_model::pim::webex::{Event, MAX_NAMES, webex_address_ok, webex_id_ok};

use super::api::reading::{Asked, at_once};
use super::store::short;
use super::store::spaces::Named;
use super::worker::{Turn, Worker};
use super::{read, sync};

/// The most people whose name waits to be asked for.
const WANTED: usize = 1_000;

/// What `people` keeps between turns.
#[derive(Default)]
pub(super) struct People {
    /// The people met, by their ids: kept in the copy.
    names: BTreeMap<String, Named>,
    wanted: BTreeSet<String>,
    /// Those asked for since the worker started: once each.
    asked: HashSet<String>,
    /// The search the person waits for: its number, and what for.
    search: Option<(u64, String)>,
}

impl People {
    pub(super) fn name(&self, id: &str) -> Option<&Named> {
        self.names.get(id)
    }
}

/// The names the copy has.
pub(super) fn begin(w: &mut Worker) {
    w.people.names = w.copy.people();
}

/// People met, with their names: kept.
pub(super) fn met(w: &mut Worker, people: impl IntoIterator<Item = (String, Named)>) {
    let mut changed = false;
    for (id, named) in people {
        let known = w.people.names.get(&id);
        let new = (!named.name.is_empty() || !named.address.is_empty()) && known != Some(&named);
        if new && (known.is_some() || w.people.names.len() < MAX_NAMES) {
            w.people.names.insert(id, named);
            changed = true;
        }
    }
    if changed && let Err(e) = w.copy.put_people(&w.people.names) {
        log::warn!("webex: the copy couldn't be written: {}", short(&e));
    }
}

/// The names of `people` are to be asked for, those that weren't yet.
pub(super) fn want(w: &mut Worker, people: Vec<String>) {
    let p = &mut w.people;
    for id in people {
        if p.wanted.len() < WANTED && webex_id_ok(&id) && !p.asked.contains(&id) && !p.names.contains_key(&id) {
            p.wanted.insert(id);
        }
    }
}

/// Someone is looked for: answered by [`Event::People`] with the same `ask`.
pub(super) fn search(w: &mut Worker, ask: u64, query: String) {
    let none = |ask: u64, failed: bool| Event::People { ask, people: Vec::new(), failed };
    if let Some((before, _)) = w.people.search.take() {
        // Nobody waits for that one any more.
        w.emit(none(before, true));
    }
    // An address is taken whole, or not at all.
    let most = if webex_address_ok(query.trim()) { usize::MAX } else { PEOPLE_QUERY_CHARS };
    let query: String = query.trim().chars().take(most).collect();
    if query.is_empty() {
        w.emit(none(ask, false));
    } else if w.offline || w.theirs == Some(false) || w.blocked().is_some() {
        w.emit(none(ask, true));
    } else {
        w.people.search = Some((ask, query));
    }
}

/// The search the person waits for.
pub(super) fn turn(w: &mut Worker) -> Turn {
    let Some((ask, query)) = w.people.search.take() else { return Turn::Idle(None) };
    sync::spent(w);
    let found = w.ask(|api| api.people(&if webex_address_ok(&query) { Asked::At(&query) } else { Asked::Named(&query) }));
    let (failed, items) = match found {
        Ok(rows) => (false, rows.items),
        Err(_) => (true, Vec::new()),
    };
    let mut seen = HashSet::from([w.me.id.clone()]);
    let people: Vec<Person> =
        items.iter().filter_map(|v| read::person_of(v, &w.me.org)).filter(|p| seen.insert(p.id.clone())).take(PEOPLE_FOUND).collect();
    met(w, people.iter().map(|p| (p.id.clone(), Named { name: p.name.clone(), address: p.address.clone() })));
    w.emit(Event::People { ask, people, failed });
    Turn::Worked
}

/// The names that aren't known, many at once: once the first copy is over, which says most of them.
pub(super) fn names_turn(w: &mut Worker) -> Turn {
    if w.people.wanted.is_empty() || sync::copying(w) {
        return Turn::Idle(None);
    }
    if let Some(wait) = sync::spare(w) {
        return Turn::Idle(Some(wait.max(Duration::from_secs(1))));
    }
    sync::spent(w);
    let mut ids: Vec<String> = w.people.wanted.iter().take(PEOPLE_AT_ONCE).cloned().collect();
    ids.truncate(at_once(&ids));
    let found = w.ask(|api| api.people(&Asked::Of(&ids)));
    if found.is_err() && w.blocked().is_some() {
        return Turn::Worked;
    }
    // Found or not, they aren't asked for again.
    for id in &ids {
        w.people.wanted.remove(id);
        w.people.asked.insert(id.clone());
    }
    let items = found.map(|rows| rows.items).unwrap_or_default();
    let people: Vec<Person> = items.iter().filter_map(|v| read::person_of(v, &w.me.org)).filter(|p| ids.contains(&p.id)).collect();
    met(w, people.iter().map(|p| (p.id.clone(), Named { name: p.name.clone(), address: p.address.clone() })));
    if !people.is_empty() {
        sync::named(w, &ids);
    }
    Turn::Worked
}
