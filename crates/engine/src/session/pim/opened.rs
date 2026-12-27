// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Calendar and contacts files opened with Quatrelle (`.ics`, `.vcf`, `.csv`): a stranger's text.
//! What a file holds is read and said first ([`Session::file_events`], [`Session::file_cards`],
//! [`Session::file_csv`]); it is added only once the user says so. What is added invites nobody
//! (an event's guests and organizer stay in the file, so no server sends anything in the user's
//! name), replaces nothing (one already there is left as it is, and counted), and is bounded
//! ([`MAX_FILE_EVENTS`], [`MAX_FILE_CARDS`]). A CSV has no identifiers: a person is there
//! already by an address and a name, or a number and a name ([`csv`]).

use std::collections::HashSet;

use quatrelle_model::pim::{GROUPS_BOOK, is_local_book};

use super::*;

mod again;
mod csv;
mod known;
mod vcf;

pub use csv::ContactsCsv;
pub use vcf::{ContactsVcf, MAX_CONTACTS_FILE};

/// Why a contacts file isn't read, or written: said in the interface's language.
pub fn contacts_file_refusals() -> impl Iterator<Item = &'static str> {
    csv::REFUSALS.into_iter().chain(vcf::REFUSALS)
}

/// Events added from one calendar file, at most.
pub const MAX_FILE_EVENTS: usize = 500;
/// People added from one contacts file, at most.
pub const MAX_FILE_CARDS: usize = 2000;

/// Where what a file holds is to go: an account, and one of its calendars or address books by its
/// id. Each left out is chosen as for a new one: the account on screen, the first it can write in.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileInto<'a> {
    pub account: Option<&'a str>,
    pub place: Option<&'a str>,
}

/// What a file would add, and where.
#[derive(Debug)]
pub(crate) struct FromFile<T> {
    /// What would be added, in the file's order.
    pub items: Vec<T>,
    /// Those passed over because they can't be read as an event or a person.
    pub unreadable: usize,
    /// Those passed over because one with the same identifier is already there.
    pub already: usize,
    /// Those past the most one file adds.
    pub more: usize,
    /// CSV columns nobody recognized, left out of every card.
    pub ignored: Vec<String>,
    /// The account they go to, and its calendar or address book: its id, and its name.
    pub account: String,
    pub place: String,
    pub place_name: String,
}

impl<T> FromFile<T> {
    fn new(account: String, place: String, place_name: String) -> FromFile<T> {
        FromFile { items: Vec::new(), unreadable: 0, already: 0, more: 0, ignored: Vec::new(), account, place, place_name }
    }

    /// One of the file's: kept unless it was seen, or the file has given all it may.
    fn take(&mut self, item: T, seen: bool, most: usize) {
        if seen {
            self.already = self.already.saturating_add(1);
        } else if self.items.len() >= most {
            self.more = self.more.saturating_add(1);
        } else {
            self.items.push(item);
        }
    }
}

/// The cards of an account's own address books: having someone in one shared with the user takes
/// nobody out of a file.
fn own_cards(p: &Pim) -> impl Iterator<Item = &Card> {
    let shared: HashSet<&str> = p.books.iter().filter(|b| b.read_only).map(|b| b.id.as_str()).collect();
    p.cards.iter().filter(move |there| !shared.contains(there.book.as_str())).map(|there| &there.card)
}

/// Those of them that are people: a contact group is none.
fn own_people(p: &Pim) -> impl Iterator<Item = &Card> {
    own_cards(p).filter(|card| !card.is_group())
}

/// An event as a file gives it, made the user's own note of it: nobody is invited to it and
/// nobody else organizes it, and no line that names a guest is kept (an alarm that sends mail
/// names its own).
fn own_event(e: &mut CalEvent) {
    e.organizer = None;
    e.attendees.clear();
    e.no_responses = false;
    e.no_new_times = false;
    // A file's Webex, Talk or Teams meeting is not the user's.
    e.webex_id = None;
    e.talk_link = None;
    e.teams_meeting_id = None;
    let mut depth = 0usize;
    e.extra.retain(|line| {
        let name = line.split([':', ';']).next().unwrap_or_default().trim().to_ascii_uppercase();
        match name.as_str() {
            "BEGIN" => {
                depth = depth.saturating_add(1);
                false
            }
            "END" => {
                depth = depth.saturating_sub(1);
                false
            }
            "ATTENDEE" | "ORGANIZER" => false,
            _ => depth == 0,
        }
    });
}

/// The group Google Contacts has everyone in, which its `.vcf` gives each as a category (its CSV
/// says it is Google's own, with a star): it says nothing of the person. Only for a file: on a
/// card an address book's server has, what isn't shown would be taken off it there. (Nothing else
/// in such a file says it's Google's: the name alone does.)
fn without_googles_group(card: &mut Card) {
    let before = card.categories.len();
    card.categories.retain(|name| name != "myContacts");
    if card.categories.len() < before {
        // The line as it was written still has it.
        card.as_written.retain(|key, _| !key.starts_with("CATEGORIES"));
    }
}

impl Session {
    /// The account's address book a file's people go in, `wanted` or where new contacts go: never
    /// one shared with the user, nor the one made for contact groups alone.
    fn file_book(&mut self, account: &str, wanted: Option<&str>) -> Result<(String, String), CmdError> {
        let p = self.pim_mut(account);
        let book = match wanted {
            Some(id) => p
                .books
                .iter()
                .find(|b| b.id == id && !b.read_only && b.id != GROUPS_BOOK)
                .ok_or_else(|| CmdError::Params(format!("no address book `{id}` to add to in account `{account}`")))?,
            None => p.default_book().ok_or_else(|| CmdError::Disabled("no address book to add to".into()))?,
        };
        Ok((book.id.clone(), book.name.clone()))
    }

    /// What a calendar file's text would add, and to which calendar.
    pub(crate) fn file_events(&mut self, text: &str, into: FileInto<'_>) -> Result<FromFile<CalEvent>, CmdError> {
        let account = self.pim_account(into.account)?;
        let offset = i64::from(self.clock.offset);
        // (It has a calendar of its own from here on, if it had none.)
        self.pim_mut(&account);
        let none = || CmdError::Disabled("no calendar to add to".into());
        let p = self.pim.get(&account).ok_or_else(none)?;
        let mut open = p.calendars.iter().filter(|c| !c.read_only && !self.calendar_removed(&account, &c.id));
        let cal = match into.place {
            Some(id) => open.find(|c| c.id == id).ok_or_else(|| CmdError::Params(format!("no calendar `{id}` to add to in account `{account}`")))?,
            None => open.next().ok_or_else(none)?,
        };
        let mut held = FromFile::new(account.clone(), cal.id.clone(), cal.name.clone());
        // An occurrence changed in a series shares the series' identifier: both are the file's.
        let there: HashSet<&str> = p.events.iter().map(|e| e.event.uid.as_str()).collect();
        let mut seen: HashSet<(String, Option<i64>)> = HashSet::new();
        for mut e in ical::parse(text, offset).events {
            if check_event(&e).is_err() {
                held.unreadable = held.unreadable.saturating_add(1);
                continue;
            }
            let uid = e.uid.trim().to_string();
            let known = !uid.is_empty() && (there.contains(uid.as_str()) || !seen.insert((uid, e.recurrence_id)));
            own_event(&mut e);
            held.take(e, known, MAX_FILE_EVENTS);
        }
        Ok(held)
    }

    /// Add what [`Session::file_events`] read; saved, and sent to the calendar's server, once.
    /// Answers how many went in and when the first one starts.
    pub(crate) fn add_file_events(&mut self, held: FromFile<CalEvent>) -> (usize, Option<i64>) {
        let FromFile { items, account, place, .. } = held;
        let remote = place != LOCAL;
        let first = items.first().map(|e| e.start);
        let n = items.len();
        for mut event in items {
            if event.uid.trim().is_empty() {
                event.uid = self.new_uid();
            }
            self.pim_mut(&account).events.push(StoredEvent {
                calendar: place.clone(),
                href: String::new(),
                etag: String::new(),
                event,
                dirty: remote,
                notify: false,
                respond: None,
                changed_too: false,
                teams_meeting_taken_off: false,
                talk_link_taken_off: false,
                was: None,
                guests_wait: Default::default(),
                proposed: None,
                reply: Default::default(),
            });
        }
        if n > 0 {
            self.after_pim_change(&account, remote);
        }
        (n, first)
    }

    /// Add what [`Session::file_cards`] read; saved, and sent to the address book's server, once.
    /// A contact group goes with them, or where the account keeps its own (on this computer for
    /// Microsoft 365).
    pub(crate) fn add_file_cards(&mut self, held: FromFile<Card>) -> usize {
        let FromFile { mut items, account, place, .. } = held;
        self.own_uids(&account, &mut items);
        let n = items.len();
        let mut remote = false;
        for mut card in items {
            if card.uid.trim().is_empty() {
                card.uid = self.new_uid();
            }
            let book = if card.is_group() { self.book_for(&account, &card, Some(&place)).unwrap_or_else(|_| place.clone()) } else { place.clone() };
            let dirty = !is_local_book(&book);
            remote |= dirty;
            self.pim_mut(&account).cards.push(StoredCard { book, href: String::new(), etag: String::new(), card, dirty });
        }
        if n > 0 {
            self.after_pim_change(&account, remote);
        }
        n
    }

    /// How many contacts, contact groups among them, an export of `query` and of one address book
    /// would have (`None`: there's no such book).
    pub fn contacts_to_export(&self, query: &str, account: Option<&str>, book: Option<&str>) -> Option<usize> {
        self.shown_people(query, account, book).ok().map(|people| people.len())
    }

    /// The people the address books show for `query`, by name, optionally those of exactly one
    /// account and book, as they are there: an address book with its pictures isn't copied to be
    /// written to a file.
    fn shown_people(&self, query: &str, account: Option<&str>, book: Option<&str>) -> Result<Vec<(&str, &StoredCard)>, CmdError> {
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
        Ok(self.people_there(query).into_iter().filter(|(a, c)| scope.is_none_or(|(account, book)| *a == account && c.book == book)).collect())
    }
}
