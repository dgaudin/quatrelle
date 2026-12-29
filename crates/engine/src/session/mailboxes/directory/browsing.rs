// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book as its window lists it: a page asked when it's scrolled to, a
//! name searched as it's typed (one question at a time, the last one wanted next), someone's
//! card when it's opened. With a copy on this computer ([`super::offline`]) the list and the
//! search are the copy's; when the server can't answer, the people seen before, with their date.
//!
//! What's protected: the server is asked about what the person scrolls to, types or opens, and
//! about an address only when it's one of the organisation's ([`Session::in_organisation`]): a
//! stranger's address never leaves with the question. A manager's card, or a report's, is asked
//! for when it's opened, so two who manage each other go round nothing. What a server repeats is
//! kept once a page, and [`PAGES`] pages at most.

use quatrelle_model::addr::directory::book::BOOK_DOC;
use quatrelle_model::addr::directory::{Colleague, ColleagueCard, DirectoryAsk, DirectoryNo, DirectorySaid, PAGE};

use super::offline::{Kept, SEEN_DOC};
use super::*;

/// The most pages kept of an account's address book, and the most cards.
const PAGES: usize = 60;
const CARDS: usize = 200;
/// The most rows asked for at once of a view.
pub const VIEW_ROWS: usize = 300;
/// A question nobody answered is given up after this long, and a failure asked again (seconds).
const GIVEN_UP: i64 = 120;
/// Pages and cards older than this are asked again when they're wanted (seconds).
const FRESH: i64 = 900;
/// A single letter is searched once it's been alone this long (seconds): it's most often the first
/// of a name still being typed.
const PAUSE: i64 = 2;
/// The most people a search of the copy, or of the people seen, lists.
const FOUND: usize = 500;

/// Someone's card, as far as it's known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardState {
    Asked,
    Known(Box<ColleagueCard>),
    /// The address book has no one at that address.
    NoOne,
    No(DirectoryNo),
}

/// A page as far as the server gave it.
struct Page {
    people: Vec<Colleague>,
    at: i64,
    /// No more of it is to come: it's full, the list ends there, or the server gave nothing more.
    whole: bool,
}

/// An account's address book, as far as it was looked at.
#[derive(Default)]
pub(crate) struct Browsed {
    /// The pages answered, by the place each starts at, and the order they came in.
    pages: HashMap<u32, Page>,
    order: VecDeque<u32>,
    total: Option<u32>,
    /// What's typed, and since when.
    typed: Option<(String, i64)>,
    /// The last search answered.
    found: Option<(String, Vec<Colleague>, bool)>,
    /// The page or search asked, and when; and the one wanted after it.
    out: Option<(DirectoryAsk, i64)>,
    wanted: Option<DirectoryAsk>,
    /// Why the list, or a search, can't be had, and since when.
    list_no: Option<(DirectoryNo, i64)>,
    search_no: Option<(String, DirectoryNo, i64)>,
    cards: HashMap<String, (CardState, i64)>,
    card_order: VecDeque<String>,
    pub(super) kept: Kept,
}

/// What the address book's window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DirectoryView {
    /// How many rows there are in all.
    pub total: usize,
    /// The rows wanted, from the first one; `None`: on its way.
    pub rows: Vec<Option<Colleague>>,
    pub searching: bool,
    /// Others fit what was searched.
    pub more: bool,
    pub no: Option<DirectoryNo>,
    /// The rows come from this computer, as they were then (Unix seconds).
    pub copy: Option<i64>,
    pub seen: Option<i64>,
}

/// A name searched, as it's asked and compared.
fn searched(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_QUERY).collect()
}

impl Session {
    /// Whether an account's organisation has an address book to open: Exchange's. Microsoft
    /// 365's is listed too, to say what the permissions given don't cover.
    pub fn has_directory(&self, account: &str) -> bool {
        self.account(account).is_some_and(|a| a.config.ews.is_some() || a.config.graph.is_some())
    }

    /// Whether `address` is one of `account`'s organisation: its domain is the account's own, or
    /// the address book named it.
    pub fn in_organisation(&self, account: &str, address: &str) -> bool {
        let address = address.trim().to_lowercase();
        let Some(a) = self.account(account).filter(|a| a.config.ews.is_some()) else { return false };
        let domain = |x: &str| x.rsplit_once('@').map(|(_, d)| d.to_lowercase()).filter(|d| !d.is_empty());
        domain(&address).is_some_and(|d| domain(&a.config.email).as_ref() == Some(&d))
            || self.contacts.directory.browsed.get(account).is_some_and(|b| b.kept.knows(&address))
    }

    /// The account whose organisation `address` is in, `preferred` first.
    pub fn colleague_account(&self, preferred: Option<&str>, address: &str) -> Option<String> {
        let ids = preferred.into_iter().chain(self.accounts.iter().map(|a| a.config.id.as_str()));
        ids.into_iter().find(|id| self.in_organisation(id, address)).map(str::to_string)
    }

    /// The rows from the `from`th (`rows` of them) of `account`'s address book, or of what
    /// `query` finds in it; what isn't known yet is asked for.
    pub fn directory_view(&mut self, account: &str, query: &str, from: usize, rows: usize) -> DirectoryView {
        let rows = rows.min(VIEW_ROWS);
        let query = searched(query);
        if self.account(account).is_some_and(|a| a.config.graph.is_some()) {
            return DirectoryView { no: Some(DirectoryNo::NotPermitted), ..Default::default() };
        }
        if !self.has_directory(account) {
            return DirectoryView::default();
        }
        self.open_kept(account);
        let now = self.clock.now;
        let Some(b) = self.contacts.directory.browsed.get(account) else { return DirectoryView::default() };
        if b.kept.opening() {
            return DirectoryView { searching: true, ..Default::default() };
        }
        if let Some(copy) = b.kept.copy() {
            let taken = Some(copy.taken());
            if query.is_empty() {
                let shown = (from..from.saturating_add(rows).min(copy.len())).map(|i| copy.get(i)).collect();
                return DirectoryView { total: copy.len(), rows: shown, copy: taken, ..Default::default() };
            }
            let (found, more) = b.kept.searched(&query, FOUND);
            return DirectoryView { total: found.len(), rows: cut(&found, from, rows), more, copy: taken, ..Default::default() };
        }
        let view = if query.is_empty() { self.pages_view(account, from, rows, now) } else { self.search_view(account, &query, from, rows, now) };
        self.ask_browsed(account);
        view
    }

    /// The list by pages: those the rows are on are asked for when they aren't there.
    fn pages_view(&mut self, account: &str, from: usize, rows: usize, now: i64) -> DirectoryView {
        let b = self.contacts.directory.browsed.entry(account.to_string()).or_default();
        if let Some((no, at)) = &b.list_no
            && (!no.may_pass() || now.saturating_sub(*at) < RETRY_AFTER)
        {
            let mut view = b.kept.seen_view("", from, rows);
            view.no = Some(no.clone());
            return view;
        }
        let total = b.total.map(|t| usize::try_from(t).unwrap_or(usize::MAX));
        let end = from.saturating_add(rows).min(total.unwrap_or(usize::MAX)).max(from);
        let page = usize::try_from(PAGE).unwrap_or(1).max(1);
        let mut shown = Vec::new();
        let mut missing = None;
        for i in from..end {
            let start = u32::try_from(i.checked_div(page).unwrap_or(0).saturating_mul(page)).unwrap_or(u32::MAX);
            // One a little old is shown while it's asked again.
            let kept = b.pages.get(&start);
            let place = i.checked_rem(page).unwrap_or(0);
            if missing.is_none() {
                missing = match kept.filter(|p| now.saturating_sub(p.at) < FRESH) {
                    None => Some(start),
                    // A server may give fewer than a page: the rest is asked for from there.
                    Some(p) if !p.whole && place >= p.people.len() => Some(start.saturating_add(u32::try_from(p.people.len()).unwrap_or(PAGE))),
                    Some(_) => None,
                };
            }
            shown.push(kept.and_then(|p| p.people.get(place).cloned().or_else(|| p.whole.then(Colleague::default))));
        }
        // The last place scrolled to is the one wanted; what was passed by isn't asked.
        b.wanted = missing.map(|offset| DirectoryAsk::Page { offset });
        DirectoryView {
            total: total.unwrap_or(0),
            searching: missing.is_some(),
            rows: if total.is_none() { Vec::new() } else { shown },
            ..Default::default()
        }
    }

    fn search_view(&mut self, account: &str, query: &str, from: usize, rows: usize, now: i64) -> DirectoryView {
        let b = self.contacts.directory.browsed.entry(account.to_string()).or_default();
        if b.typed.as_ref().is_none_or(|(q, _)| q != query) {
            b.typed = Some((query.to_string(), now));
        }
        if let Some((q, found, more)) = &b.found
            && q == query
        {
            b.wanted = None;
            return DirectoryView { total: found.len(), rows: cut(found, from, rows), more: *more, ..Default::default() };
        }
        if let Some((q, no, at)) = &b.search_no
            && q == query
            && now.saturating_sub(*at) < RETRY_AFTER
        {
            let no = no.clone();
            b.wanted = None;
            return DirectoryView { no: Some(no), ..b.kept.seen_view(query, from, rows) };
        }
        let alone = b.typed.as_ref().map_or(0, |(_, since)| now.saturating_sub(*since));
        let settled = query.chars().nth(1).is_some() || alone >= PAUSE;
        b.wanted = settled.then(|| DirectoryAsk::Search { query: query.to_string() });
        DirectoryView { searching: true, ..Default::default() }
    }

    /// The person comes back to the list, or changes what they look for: what failed, but may not
    /// again, is asked again at once. What the server can't do stays as it is.
    pub fn directory_again(&mut self, account: &str) {
        let Some(b) = self.contacts.directory.browsed.get_mut(account) else { return };
        b.list_no.take_if(|(no, _)| no.may_pass());
        b.search_no.take_if(|(_, no, _)| no.may_pass());
    }

    /// The question wanted, asked when none is out.
    fn ask_browsed(&mut self, account: &str) {
        let now = self.clock.now;
        let Some(b) = self.contacts.directory.browsed.get_mut(account) else { return };
        if b.out.as_ref().is_some_and(|(_, at)| now.saturating_sub(*at) < GIVEN_UP) {
            return;
        }
        let Some(ask) = b.wanted.take() else { return };
        b.out = Some((ask.clone(), now));
        self.jobs.push(Job::Directory { account: account.to_string(), ask });
    }

    /// Someone's card, asked of the server unless it was a moment ago (`again`: a failure is
    /// asked again). Refused for an address that isn't the organisation's.
    pub fn open_card(&mut self, account: &str, address: &str) -> Result<CardState, CmdError> {
        self.open_kept(account);
        let key = address.trim().to_lowercase();
        if !self.in_organisation(account, &key) {
            return Err(CmdError::Failed("that address isn't in this organisation's address book".into()));
        }
        let now = self.clock.now;
        let b = self.contacts.directory.browsed.entry(account.to_string()).or_default();
        if let Some((state, at)) = b.cards.get(&key) {
            let age = now.saturating_sub(*at);
            let stands = match state {
                CardState::Asked => age < GIVEN_UP,
                CardState::Known(_) | CardState::NoOne => age < FRESH,
                CardState::No(_) => false,
            };
            if stands {
                return Ok(state.clone());
            }
        }
        b.card(&key, CardState::Asked, now);
        self.jobs.push(Job::Directory { account: account.to_string(), ask: DirectoryAsk::Card { address: key } });
        Ok(CardState::Asked)
    }

    /// Someone's card as far as it's known: nothing is asked.
    pub fn card_known(&self, account: &str, address: &str) -> Option<&CardState> {
        self.contacts.directory.browsed.get(account)?.cards.get(&address.trim().to_lowercase()).map(|(s, _)| s)
    }

    /// Someone's line as it's kept on this computer (the copy, the people seen), and since when.
    pub fn colleague_kept(&self, account: &str, address: &str) -> Option<(Colleague, i64)> {
        self.contacts.directory.browsed.get(account)?.kept.person(address)
    }

    /// The address book answered.
    pub(crate) fn apply_browsed(&mut self, account: String, ask: DirectoryAsk, answer: Result<DirectorySaid, DirectoryNo>) {
        if self.account(&account).is_none() {
            return;
        }
        let now = self.clock.now;
        let b = self.contacts.directory.browsed.entry(account.clone()).or_default();
        if b.out.as_ref().is_some_and(|(out, _)| *out == ask) {
            b.out = None;
        }
        // Wanted again while it was on its way: this is it.
        b.wanted.take_if(|w| *w == ask);
        if let Err(no) = &answer {
            log::info!("{account}: the address book: {no:?}");
        }
        let mut seen: Vec<Colleague> = Vec::new();
        match (ask, answer) {
            (DirectoryAsk::Page { offset }, Ok(DirectorySaid::Page { total, people })) => {
                seen.extend(people.iter().filter(|p| !p.address.is_empty()).cloned());
                (b.total, b.list_no) = (Some(total), None);
                b.page(offset, total, people, now);
                while b.order.len() > PAGES {
                    if let Some(old) = b.order.pop_front() {
                        b.pages.remove(&old);
                    }
                }
            }
            (DirectoryAsk::Page { .. }, Err(no)) => b.list_no = Some((no, now)),
            (DirectoryAsk::Search { query }, Ok(DirectorySaid::Found { people, more })) => {
                seen.clone_from(&people);
                b.found = Some((query, people, more));
            }
            (DirectoryAsk::Search { query }, Err(no)) => b.search_no = Some((query, no, now)),
            (DirectoryAsk::Card { address }, Ok(DirectorySaid::Card { card })) => {
                let state = match card {
                    Some(card) => {
                        seen.push(card.who.clone());
                        let around = card.manager.iter().chain(&card.reports).filter(|a| !a.address.is_empty());
                        seen.extend(around.map(|a| Colleague {
                            name: a.name.clone(),
                            address: a.address.clone(),
                            kind: a.kind,
                            ..Default::default()
                        }));
                        CardState::Known(card)
                    }
                    None => CardState::NoOne,
                };
                b.card(&address, state, now);
            }
            (DirectoryAsk::Card { address }, Err(no)) => b.card(&address, CardState::No(no), now),
            (ask @ (DirectoryAsk::Copy { .. } | DirectoryAsk::Open), answer) => self.apply_copy(&account, &ask, answer),
            (_, Ok(_)) => log::warn!("{account}: the address book answered something else than what was asked"),
        }
        self.saw(&account, seen);
        self.contacts.changed();
        self.ask_browsed(&account);
    }

    /// An account is gone: so is its address book.
    pub(crate) fn forget_browsed(&mut self, account: &str) {
        self.contacts.directory.browsed.remove(account);
        // Nor does it stay in the data file, which may.
        if let Some(store) = &self.store {
            for doc in [BOOK_DOC, SEEN_DOC] {
                if let Err(e) = store.remove_account_doc(account, doc) {
                    log::warn!("{account}: {doc}: {e}");
                }
            }
        }
        self.reindex_seen();
    }

    /// The index of people was emptied: those the address books showed come back to it.
    pub(super) fn reindex_seen(&mut self) {
        let seen: Vec<(String, Vec<Addressee>)> =
            self.contacts.directory.browsed.iter().map(|(account, b)| (account.clone(), b.kept.people().collect())).collect();
        for (account, people) in seen {
            self.index_directory(&account, &people);
        }
    }
}

impl Browsed {
    /// People answered from the `offset`th on: a page's beginning, or what comes after what a
    /// shorter answer gave of it.
    fn page(&mut self, offset: u32, total: u32, mut people: Vec<Colleague>, now: i64) {
        let into = offset.checked_rem(PAGE).unwrap_or(0);
        let start = offset.saturating_sub(into);
        let size = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        let nothing = people.is_empty();
        people.truncate(size(PAGE.saturating_sub(into)));
        let full = size(total.saturating_sub(start).min(PAGE));
        if into > 0 {
            // Let go of meanwhile, it's asked for again from its beginning.
            if let Some(p) = self.pages.get_mut(&start).filter(|p| p.people.len() == size(into)) {
                p.people.append(&mut people);
                p.whole = nothing || p.people.len() >= full;
            }
            return;
        }
        let whole = nothing || people.len() >= full;
        if self.pages.insert(start, Page { people, at: now, whole }).is_none() {
            self.order.push_back(start);
        }
    }

    fn card(&mut self, address: &str, state: CardState, now: i64) {
        if self.cards.insert(address.to_string(), (state, now)).is_none() {
            self.card_order.push_back(address.to_string());
        }
        while self.card_order.len() > CARDS {
            if let Some(old) = self.card_order.pop_front() {
                self.cards.remove(&old);
            }
        }
    }
}

/// `rows` of a list, from the `from`th.
pub(super) fn cut(list: &[Colleague], from: usize, rows: usize) -> Vec<Option<Colleague>> {
    list.iter().skip(from).take(rows).cloned().map(Some).collect()
}
