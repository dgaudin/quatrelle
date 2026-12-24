// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People of other organisations for a new conversation: those the copy has met, looked for among its members
//! without the network, and the address typed when it is a whole one of someone else's.
//!
//! * The people met ([`Met`]) are read from the copy a slice of [`SLICE`] conversations at a time, between two
//!   requests, when a search begins and they were last read more than [`FRESH`] ago: it waits for them. They
//!   are the members Graph says are of another organisation ([`member_person`]), each as the most recent
//!   conversation they are in has them.
//! * They are given with the directory's ([`with_others`]): whoever has the address typed first, then the
//!   colleagues, then the others met, and the directory's guests last. A guest is another identity of
//!   someone outside: writing to it, one writes where they may never look.
//! * An address is only read here ([`typed_person`]): nobody is asked whether anyone has it. Asking Graph
//!   would send them a request.
//!
//! What is hostile here: a member's name, address and organisation (another organisation's word), and how many
//! there are: [`MET_MAX`] are kept, the most recent, and [`PEOPLE_FOUND`] given in all. Someone named as a
//! colleague comes after them, unless their own address was typed.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use quatrelle_model::pim::teams::{Chat, Member, PEOPLE_FOUND, Person, Reached, member_person, own_domains, person_key, typed_person};
use quatrelle_model::search::{fold_word, words};

use crate::teams::store::chat_hash;
use crate::teams::sync::is_strangers;
use crate::teams::worker::Worker;

/// The most people met kept in memory, those of the most recent conversations.
const MET_MAX: usize = 5_000;
/// The conversations read from the copy in one go.
const SLICE: usize = 100;
/// How long those read are gone by before they are read again.
const FRESH: Duration = Duration::from_secs(60);
/// The places kept for the people met beside a directory that would fill them all.
const PLACES: usize = 10;

/// Someone met, and when their most recent conversation was last active.
struct Entry {
    person: Person,
    at: i64,
}

/// The people of other organisations the copy's conversations have.
#[derive(Default)]
pub(super) struct Met {
    /// By [`person_key`].
    people: HashMap<String, Entry>,
    /// When they were last read, all of them.
    read: Option<Instant>,
    reading: Option<Reading>,
}

/// The copy being read: what is left of it, and whom it gave.
struct Reading {
    /// Every conversation's hash but those being read: what isn't among them is what the copy reads.
    others: HashSet<String>,
    left: Vec<String>,
    people: HashMap<String, Entry>,
}

/// One slice more of the copy read, when the people met weren't since [`FRESH`]. Whether they are known: all of it
/// is read.
pub(super) fn read(w: &mut Worker, now: Instant) -> bool {
    let Some(copy) = &w.copy else { return true };
    let met = &mut w.people.met;
    let old = met.read.is_none_or(|at| now.saturating_duration_since(at) >= FRESH);
    if met.reading.is_none() && !old {
        return true;
    }
    let reading = met.reading.get_or_insert_with(|| {
        let all = copy.hashes().unwrap_or_else(|_| {
            log::warn!("teams: the people met couldn't be looked for in the copy");
            HashSet::new()
        });
        Reading { left: all.iter().cloned().collect(), others: all, people: HashMap::new() }
    });
    let slice = reading.left.split_off(reading.left.len().saturating_sub(SLICE));
    for hash in &slice {
        reading.others.remove(hash);
    }
    for record in copy.absent(&reading.others) {
        // Whoever isn't accepted yet is who they say they are, and no more: not offered as someone met.
        if !is_strangers(&record, &w.settings.object_id, &w.settings.tenant_id) {
            note(&mut reading.people, &record.chat, &w.settings.object_id, &w.settings.tenant_id);
        }
        // One made meanwhile is read once too.
        reading.others.insert(chat_hash(&record.chat.id));
    }
    reading.others.extend(slice);
    if reading.left.is_empty() {
        met.people = std::mem::take(&mut reading.people);
        (met.reading, met.read) = (None, Some(now));
        log::info!("teams: {} people of other organisations met", met.people.len());
    }
    met.reading.is_none()
}

/// The people of `chat` too, once it is made here.
pub(super) fn learn(w: &mut Worker, chat: &Chat) {
    note(&mut w.people.met.people, chat, &w.settings.object_id, &w.settings.tenant_id);
}

/// The members of `chat` of other organisations than `ours` (`me`: the user) among the `people`, each by the
/// most recent conversation; past [`MET_MAX`], the least recent go.
fn note(people: &mut HashMap<String, Entry>, chat: &Chat, me: &str, ours: &str) {
    let at = chat.last_activity.or(chat.updated).unwrap_or(i64::MIN);
    let members = chat.members.iter().filter(|m| !m.user_id.eq_ignore_ascii_case(me));
    for person in members.filter_map(|m| member_person(m, ours)).filter(Person::outside) {
        let key = person_key(&person);
        if people.get(&key).is_none_or(|had| had.at <= at) {
            people.insert(key, Entry { person, at });
        }
    }
    if people.len() > MET_MAX {
        let mut kept: Vec<(String, Entry)> = people.drain().collect();
        kept.sort_unstable_by(|(a, x), (b, y)| y.at.cmp(&x.at).then_with(|| a.cmp(b)));
        kept.truncate(MET_MAX);
        people.extend(kept);
    }
}

/// The words of a text as a search reads them.
fn folded(text: &str) -> Vec<String> {
    words(text).map(|w| fold_word(&w).into_owned()).collect()
}

/// Whether what is typed (its words, and all of it in small letters) finds someone: an address begun as
/// theirs is, or every word the beginning of one of their name or of their address.
fn finds(typed: &[String], whole: &str, p: &Person) -> bool {
    let address = p.address.to_lowercase();
    if address.starts_with(whole) {
        return true;
    }
    if typed.is_empty() || whole.contains('@') {
        return false;
    }
    let name = folded(&p.name);
    let domain = address.split_once('@').map(|(_, d)| d).unwrap_or_default();
    let theirs = |word: &String| {
        let begins = |of: &str| of.starts_with(word.as_str());
        name.iter().any(|n| begins(n)) || begins(domain) || address.split(|c: char| !c.is_alphanumeric()).any(begins)
    };
    typed.iter().all(theirs)
}

impl Met {
    /// The people met what is typed finds, the most recent first, at most [`PEOPLE_FOUND`].
    fn found(&self, query: &str) -> Vec<Person> {
        let (typed, whole) = (folded(query), query.trim().to_lowercase());
        if whole.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<&Entry> = self.people.values().filter(|e| finds(&typed, &whole, &e.person)).collect();
        found.sort_unstable_by(|a, b| b.at.cmp(&a.at).then_with(|| a.person.id.cmp(&b.person.id)));
        found.into_iter().take(PEOPLE_FOUND).map(|e| e.person.clone()).collect()
    }
}

/// The people found for what is typed: the `directory`'s, and those of other organisations nobody was asked
/// for, the people met and whoever the address typed names, unless someone who isn't a guest is there at
/// that address already.
pub(super) fn with_others(w: &Worker, query: &str, directory: Vec<Person>) -> Vec<Person> {
    let there = |p: &Person| p.address.eq_ignore_ascii_case(query.trim());
    let (first, mut met): (Vec<Person>, Vec<Person>) = w.people.met.found(query).into_iter().partition(there);
    let (guests, mut colleagues): (Vec<Person>, Vec<Person>) = directory.into_iter().partition(|p| p.guest);
    let typed = typed_person(query, &own_domains(&w.settings)).filter(|_| first.is_empty() && !colleagues.iter().any(there));
    let mut out: Vec<Person> = typed.into_iter().chain(first).collect();
    let room = PEOPLE_FOUND.saturating_sub(out.len());
    colleagues.truncate(room.saturating_sub(met.len().min(PLACES)));
    out.append(&mut colleagues);
    out.append(&mut met);
    out.extend(guests);
    out.truncate(PEOPLE_FOUND);
    out
}

/// Whether a conversation's member is this person, `ours` being the user's organisation: by their id; one
/// known by an address alone, by it, when the member is of another organisation. A guest at that address
/// isn't them: theirs is another conversation.
fn is(m: &Member, p: &Person, ours: &str) -> bool {
    match p.reached() {
        Some(Reached::Typed { address }) => {
            m.address.trim().eq_ignore_ascii_case(address.as_str()) && member_person(m, ours).is_some_and(|q| q.outside())
        }
        _ => m.user_id.eq_ignore_ascii_case(&p.id),
    }
}

/// Whether the members of `chat` are the user (`me`) and exactly these people.
pub(super) fn of_these(chat: &Chat, people: &[Person], me: &str, ours: &str) -> bool {
    let (mine, others): (Vec<&Member>, Vec<&Member>) = chat.members.iter().partition(|m| m.user_id.eq_ignore_ascii_case(me));
    !mine.is_empty() && people.iter().all(|p| others.iter().any(|m| is(m, p, ours))) && others.iter().all(|m| people.iter().any(|p| is(m, p, ours)))
}

#[cfg(test)]
mod tests;
