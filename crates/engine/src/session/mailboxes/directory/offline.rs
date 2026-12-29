// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's people kept on this computer: the copy of its address book the person
//! asked for ([`Book`], read and written by the network layer's threads, never here), and,
//! where there's none, those seen in it, each with the day they were, [`SEEN`] at most. Both feed
//! what's suggested as a name is typed, with or without the server.
//!
//! Kept in the account's folder, readable by the person only, and gone with the account.
//! A copy is taken only when the person asks, then looked at again once a day
//! ([`COPY_EVERY`]) as long as they keep it: the server says its number, and only a new one is
//! taken.

use quatrelle_model::addr::directory::book::{BOOK_DOC, Book};
use quatrelle_model::addr::directory::{Colleague, DirectoryAsk, DirectoryNo, DirectorySaid};
use quatrelle_model::search::fold_word;
use serde_json::json;

use super::browsing::{DirectoryView, cut};
use super::*;

/// The account's file of the people seen, and the largest one read.
pub(super) const SEEN_DOC: &str = "directory-seen.json";
const SEEN_BYTES: u64 = 4 << 20;
/// The most people seen kept: the oldest go first.
const SEEN: usize = 2_000;
/// Someone not seen for this long (seconds) isn't kept, nor suggested: half a year.
const SEEN_FOR: i64 = 180 * DAY;
const DAY: i64 = 86_400;
/// The most addresses whose answer is kept at hand.
const LOOKED: usize = 200;
/// The file is written this long after a change (seconds), not at each answer.
const SAVE_AFTER: i64 = 10;
/// The copy is compared with the server's this often (seconds).
pub const COPY_EVERY: i64 = 86_400;
/// A copy nobody answered for is given up after this long (seconds).
const COPY_GIVEN_UP: i64 = 3_600;

/// Someone the address book showed, and when.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SeenOne {
    #[serde(flatten)]
    who: Colleague,
    at: i64,
}

/// The file: the last seen last.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SeenDoc {
    /// The person keeps a copy of the whole address book ([`BOOK_DOC`]).
    copy: bool,
    people: Vec<SeenOne>,
}

/// What's kept of an account's address book.
#[derive(Default)]
pub(crate) struct Kept {
    /// The file was read.
    read: bool,
    doc: SeenDoc,
    /// Something changed, since when.
    changed: Option<i64>,
    copy: Option<Book>,
    /// The copy is being read from the disk.
    opening: bool,
    /// The copy is being taken, since when.
    copying: Option<i64>,
    /// The copies asked for and not answered: one taken off this computer on its way is among them.
    out: u32,
    /// When the copy was last compared with the server's.
    looked: i64,
    /// Why it couldn't be taken.
    no: Option<DirectoryNo>,
    /// The last search of the copy.
    last: std::cell::RefCell<Option<(String, Vec<Colleague>, bool)>>,
    /// Who was looked for by address, [`LOOKED`] at most: what's drawn asks at each frame, and the
    /// copy is read through each time.
    looked_for: std::cell::RefCell<HashMap<String, Option<(Colleague, i64)>>>,
}

/// What a person is told of the copy.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CopyState {
    /// How many people it has, and when it was taken (Unix seconds).
    pub kept: Option<(usize, i64)>,
    pub taking: bool,
    pub no: Option<DirectoryNo>,
}

impl Kept {
    pub(super) fn opening(&self) -> bool {
        self.opening
    }

    pub(super) fn copy(&self) -> Option<&Book> {
        self.copy.as_ref()
    }

    pub(super) fn knows(&self, address: &str) -> bool {
        self.person(address).is_some()
    }

    pub(super) fn person(&self, address: &str) -> Option<(Colleague, i64)> {
        let address = address.trim();
        if self.copy.is_none() && self.doc.people.is_empty() {
            return None;
        }
        let mut looked_for = self.looked_for.borrow_mut();
        if let Some(known) = looked_for.get(address) {
            return known.clone();
        }
        let copied = self.copy.as_ref().and_then(|b| b.by_address(address).map(|c| (c, b.taken())));
        let seen = || self.doc.people.iter().rev().find(|p| p.who.address.eq_ignore_ascii_case(address)).map(|p| (p.who.clone(), p.at));
        let found = copied.or_else(seen);
        if looked_for.len() >= LOOKED {
            looked_for.clear();
        }
        looked_for.insert(address.to_string(), found.clone());
        found
    }

    /// The people seen, for the suggestions.
    pub(super) fn people(&self) -> impl Iterator<Item = Addressee> {
        self.doc.people.iter().map(|p| p.who.who())
    }

    /// Those last seen too long ago go (told apart by the day: this is asked often). Whether any did.
    fn expire(&mut self, now: i64) -> bool {
        let since = oldest(now);
        // The last seen last.
        if !self.doc.people.first().is_some_and(|p| p.at < since) {
            return false;
        }
        self.doc.people.retain(|p| p.at >= since);
        self.looked_for.borrow_mut().clear();
        self.changed.get_or_insert(now);
        true
    }

    /// Whether the copy is being taken: one nobody answered for in an hour isn't.
    fn is_copying(&self, now: i64) -> bool {
        self.copying.is_some_and(|since| now.saturating_sub(since) < COPY_GIVEN_UP)
    }

    /// A search of the copy, kept while the same is shown.
    pub(super) fn searched(&self, query: &str, max: usize) -> (Vec<Colleague>, bool) {
        let mut last = self.last.borrow_mut();
        if let Some((q, found, more)) = last.as_ref()
            && q == query
        {
            return (found.clone(), *more);
        }
        let (found, more) = self.copy.as_ref().map(|b| b.find(query, max)).unwrap_or_default();
        *last = Some((query.to_string(), found.clone(), more));
        (found, more)
    }

    /// The people seen that `query` finds, by name: what's shown when the server can't answer.
    pub(super) fn seen_view(&self, query: &str, from: usize, rows: usize) -> DirectoryView {
        let q = fold_word(query).into_owned();
        let fits = |c: &Colleague| {
            q.is_empty()
                || fold_word(&c.name).split(|x: char| !x.is_alphanumeric()).any(|w| w.starts_with(&q))
                || fold_word(&c.name).starts_with(&q)
                || c.address.to_lowercase().starts_with(&q)
        };
        let mut found: Vec<&SeenOne> = self.doc.people.iter().filter(|p| fits(&p.who)).collect();
        found.sort_by_cached_key(|p| fold_word(p.who.display()).into_owned());
        let latest = found.iter().map(|p| p.at).max();
        let list: Vec<Colleague> = found.into_iter().map(|p| p.who.clone()).collect();
        DirectoryView { total: list.len(), rows: cut(&list, from, rows), seen: latest, ..Default::default() }
    }

    /// People seen now, the last seen last. A manager's or a report's bare line (a name, an
    /// address) doesn't take the place of a fuller one.
    fn saw(&mut self, people: Vec<Colleague>, now: i64) {
        self.looked_for.borrow_mut().clear();
        let mut new: HashMap<String, Colleague> = people.into_iter().map(|c| (c.address.to_ascii_lowercase(), c)).collect();
        self.doc.people.retain(|p| {
            let key = p.who.address.to_ascii_lowercase();
            let bare = |c: &Colleague| Colleague { name: c.name.clone(), address: c.address.clone(), kind: c.kind, ..Default::default() } == *c;
            if new.get(&key).is_some_and(bare) {
                new.remove(&key);
            }
            !new.contains_key(&key)
        });
        self.doc.people.extend(new.into_values().map(|who| SeenOne { who, at: now }));
        let over = self.doc.people.len().saturating_sub(SEEN);
        self.doc.people.drain(..over);
    }
}

/// The day before which someone seen isn't kept.
fn oldest(now: i64) -> i64 {
    now.saturating_sub(now.rem_euclid(DAY)).saturating_sub(SEEN_FOR)
}

impl Session {
    /// What's kept of an account's address book, read the first time it's wanted: the people
    /// seen here, the copy by the network layer ([`DirectoryAsk::Open`]).
    pub(crate) fn open_kept(&mut self, account: &str) {
        if !self.account(account).is_some_and(|a| a.config.ews.is_some()) {
            return;
        }
        let now = self.clock.now;
        let kept = &mut self.contacts.directory.browsed.entry(account.to_string()).or_default().kept;
        if kept.read {
            return;
        }
        kept.read = true;
        let read = self.store.as_ref().map(|s| s.load_account_doc_within::<SeenDoc>(account, SEEN_DOC, SEEN_BYTES));
        let mut doc = match read {
            Some(Ok(doc)) => doc,
            Some(Err(e)) => {
                log::warn!("{account}: the people seen in the address book couldn't be read: {e}");
                SeenDoc::default()
            }
            None => SeenDoc::default(),
        };
        // The file may have been changed: read as a server's answer is.
        let over = doc.people.len().saturating_sub(SEEN);
        doc.people.drain(..over);
        doc.people = doc
            .people
            .into_iter()
            .map(|p| SeenOne { who: p.who.cleaned(), at: p.at.min(now) })
            .filter(|p| !p.who.address.is_empty() && p.at >= oldest(now))
            .collect();
        kept.opening = doc.copy;
        kept.doc = doc;
        let people: Vec<Addressee> = kept.people().collect();
        if kept.opening {
            self.jobs.push(Job::Directory { account: account.to_string(), ask: DirectoryAsk::Open });
        }
        self.index_directory(account, &people);
        self.contacts.changed();
    }

    /// [`Session::open_kept`] for every account: a name being typed may be anyone's.
    pub(crate) fn open_all_kept(&mut self) {
        let unread: Vec<String> = self
            .accounts
            .iter()
            .filter(|a| a.config.ews.is_some() && !self.contacts.directory.browsed.get(&a.config.id).is_some_and(|b| b.kept.read))
            .map(|a| a.config.id.clone())
            .collect();
        for id in unread {
            self.open_kept(&id);
        }
    }

    /// The copies kept, for the suggestions: `account`'s alone when it's one that has one, or when
    /// `only` its people are offered. None for an agent, which the whole organisation would be given
    /// to a few at a time, unasked.
    pub(crate) fn copies(&self, account: Option<&str>, only: bool) -> Vec<&Book> {
        if self.for_agent() {
            return Vec::new();
        }
        let of = |id: &str| self.contacts.directory.browsed.get(id).and_then(|b| b.kept.copy());
        match account.and_then(of) {
            Some(book) => vec![book],
            None if only => Vec::new(),
            None => self.accounts.iter().filter_map(|a| of(&a.config.id)).collect(),
        }
    }

    /// People the address book showed: kept with the day, suggested from now on.
    pub(super) fn saw(&mut self, account: &str, people: Vec<Colleague>) {
        if people.is_empty() {
            return;
        }
        self.open_kept(account);
        let who: Vec<Addressee> = people.iter().map(Colleague::who).collect();
        self.index_directory(account, &who);
        let now = self.clock.now;
        let Some(b) = self.contacts.directory.browsed.get_mut(account) else { return };
        b.kept.saw(people, now);
        b.kept.changed.get_or_insert(now);
    }

    /// What an account's window says of the copy.
    pub fn directory_copy(&self, account: &str) -> CopyState {
        let Some(k) = self.contacts.directory.browsed.get(account).map(|b| &b.kept) else { return CopyState::default() };
        CopyState { kept: k.copy.as_ref().map(|b| (b.len(), b.taken())), taking: k.is_copying(self.clock.now), no: k.no.clone() }
    }

    /// Take a copy of the address book, to keep on this computer.
    pub fn take_copy(&mut self, account: &str) -> CmdResult {
        if !self.account(account).is_some_and(|a| a.config.ews.is_some()) {
            return Err(CmdError::Failed("only an Exchange account's address book can be copied".into()));
        }
        self.open_kept(account);
        self.look_for_copy(account);
        Ok(json!({"taking": true}))
    }

    /// Ask the server for its copy, unless it's the one there is.
    fn look_for_copy(&mut self, account: &str) {
        let now = self.clock.now;
        let Some(k) = self.contacts.directory.browsed.get_mut(account).map(|b| &mut b.kept) else { return };
        if k.is_copying(now) {
            return;
        }
        // One given up isn't waited for any more.
        k.out = if k.copying.is_some() { 1 } else { k.out.saturating_add(1) };
        (k.copying, k.looked, k.no) = (Some(now), now, None);
        let known = k.copy.as_ref().map(Book::seq);
        self.jobs.push(Job::Directory { account: account.to_string(), ask: DirectoryAsk::Copy { known } });
    }

    /// Take the copy, and the people seen, off this computer.
    pub fn forget_copy(&mut self, account: &str) -> CmdResult {
        if self.account(account).is_none() {
            return Err(CmdError::Params(format!("no account `{account}`")));
        }
        let b = self.contacts.directory.browsed.entry(account.to_string()).or_default();
        // One on its way isn't kept when it comes ([`Session::apply_copy`]).
        b.kept = Kept { read: true, out: b.kept.out, ..Default::default() };
        if let Some(store) = &self.store {
            for doc in [BOOK_DOC, SEEN_DOC] {
                store.remove_account_doc(account, doc).map_err(|e| CmdError::Failed(e.to_string()))?;
            }
        }
        self.clear_directory_index();
        self.reindex_seen();
        self.contacts.changed();
        Ok(json!({"kept": false}))
    }

    pub(super) fn apply_copy(&mut self, account: &str, ask: &DirectoryAsk, answer: Result<DirectorySaid, DirectoryNo>) {
        let Some(k) = self.contacts.directory.browsed.get_mut(account).map(|b| &mut b.kept) else { return };
        let taken = matches!(ask, DirectoryAsk::Copy { .. });
        // Taken off this computer meanwhile: what comes goes too, unless it was asked for again.
        let unwanted = if taken { k.copying.is_none() && k.copy.is_none() } else { !std::mem::take(&mut k.opening) };
        if taken {
            k.out = k.out.saturating_sub(1);
        }
        if unwanted {
            if matches!(answer, Ok(DirectorySaid::Book { fresh: true, .. }))
                && let Some(store) = &self.store
                && let Err(e) = store.remove_account_doc(account, BOOK_DOC)
            {
                log::warn!("{account}: a copy of the address book nobody wants any more stays: {e}");
            }
            return;
        }
        if taken {
            // Two were asked for: the first one good is taken, and only the last one's failure said.
            if !matches!(answer, Ok(DirectorySaid::Book { .. })) && (k.copying.is_none() || k.out > 0) {
                return;
            }
            k.copying = None;
        }
        match answer {
            Ok(DirectorySaid::Book { book, .. }) => {
                if k.looked == 0 {
                    k.looked = book.taken();
                }
                k.copy = Some(book);
                k.doc.copy = true;
                *k.last.borrow_mut() = None;
                k.looked_for.borrow_mut().clear();
                k.changed = Some(0);
            }
            Ok(DirectorySaid::NoBook) => {
                k.doc.copy = false;
                k.changed = Some(0);
            }
            Ok(_) => {}
            Err(no) => k.no = Some(no),
        }
        self.keep_seen_due();
    }

    /// The people seen saved when it's time, and the copies compared with the server's once a
    /// day. Called often: cheap when nothing is due.
    pub(crate) fn directory_due(&mut self) {
        let now = self.clock.now;
        let aged = self.contacts.directory.browsed.values_mut().map(|b| b.kept.expire(now)).filter(|gone| *gone).count();
        if aged > 0 {
            self.clear_directory_index();
            self.reindex_seen();
            self.contacts.changed();
        }
        self.keep_seen_due();
        let due: Vec<String> = self
            .accounts
            .iter()
            .filter(|a| matches!(a.status, SyncStatus::Online { .. }))
            .filter(|a| {
                let kept = self.contacts.directory.browsed.get(&a.config.id).map(|b| &b.kept);
                kept.is_some_and(|k| k.copy.is_some() && !k.is_copying(now) && now.saturating_sub(k.looked) >= COPY_EVERY)
            })
            .map(|a| a.config.id.clone())
            .collect();
        for id in due {
            self.look_for_copy(&id);
        }
    }

    fn keep_seen_due(&mut self) {
        let now = self.clock.now;
        let Some(store) = &self.store else { return };
        for (account, b) in &mut self.contacts.directory.browsed {
            if b.kept.changed.is_some_and(|since| now.saturating_sub(since) >= SAVE_AFTER) {
                b.kept.changed = None;
                if let Err(e) = store.save_account_doc(account, SEEN_DOC, &b.kept.doc) {
                    log::warn!("{account}: the people seen in the address book couldn't be kept: {e}");
                }
            }
        }
    }
}
