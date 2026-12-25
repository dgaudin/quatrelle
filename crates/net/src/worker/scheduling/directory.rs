// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's worker: its organisation's address book, listed a page at a time (MAPI over
//! HTTP, [`crate::exchange::mapi::nspi`]), searched, and someone's card opened (EWS). What the
//! server can't do is said as that ([`DirectoryNo`]), never as an empty list.

use std::panic::{AssertUnwindSafe, catch_unwind};

use quatrelle_model::addr::directory::book::{BOOK_DOC, Book, BookFile, MAX_FILE};
use quatrelle_model::addr::directory::{DirectoryAsk, DirectoryNo, DirectorySaid};

use super::*;
use crate::exchange::mapi::Fail;
use crate::exchange::oab;

/// Now, in Unix seconds.
fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_secs()).unwrap_or(0)
}

/// Read the copy of an account's address book kept on this computer, on a thread of its own
/// (hundreds of thousands of people): answered whether the account is connected or not.
pub(in crate::worker) fn open_copy(store: &Store, sink: &Sink, account: String) {
    let (store, told) = (store.clone(), sink.clone());
    let who = account.clone();
    let opening = move || {
        let read = catch_unwind(AssertUnwindSafe(|| store.load_account_doc_within::<BookFile>(&account, BOOK_DOC, MAX_FILE).map(Book::from)));
        let said = match read {
            Ok(Ok(book)) if !book.is_empty() => DirectorySaid::Book { book, fresh: false },
            Ok(Err(e)) => {
                log::warn!("{account}: the copy of the address book couldn't be read: {e}");
                DirectorySaid::NoBook
            }
            _ => DirectorySaid::NoBook,
        };
        told.emit(Event::Directory { account, ask: DirectoryAsk::Open, answer: Ok(said) });
    };
    if let Err(e) = std::thread::Builder::new().name("address-book".into()).spawn(opening) {
        log::warn!("the copy of the address book: {e}");
        sink.emit(Event::Directory { account: who, ask: DirectoryAsk::Open, answer: Ok(DirectorySaid::NoBook) });
    }
}

impl Worker {
    /// What the address book says to `ask`, answered with [`Event::Directory`].
    pub(in crate::worker) fn directory(&mut self, ask: DirectoryAsk) {
        if let DirectoryAsk::Copy { known } = ask {
            return self.copy_directory(known);
        }
        let answer = self.directory_said(&ask).map_err(|no| no.unwrap_or_else(|e| self.directory_failed(e)));
        if let Err(no) = &answer {
            log::info!("{}: the address book: {no:?}", self.id());
        }
        self.sink.emit(Event::Directory { account: self.id(), ask, answer });
    }

    /// An error of the network's or the sign-in's: said, the connection let go of when it's lost.
    fn directory_failed(&mut self, e: NetError) -> DirectoryNo {
        let why = e.to_string();
        if e.is_fatal() || e.is_refused_sign_in() {
            self.conn = None;
        }
        DirectoryNo::Failed { why }
    }

    fn directory_said(&mut self, ask: &DirectoryAsk) -> std::result::Result<DirectorySaid, std::result::Result<DirectoryNo, NetError>> {
        if self.acc.graph.is_some() {
            return Err(Ok(DirectoryNo::NotPermitted));
        }
        if self.conn.is_none() {
            self.connect().map_err(Err)?;
        }
        let Some(Conn::Ews(c)) = self.conn.as_ref() else { return Err(Ok(DirectoryNo::NotPermitted)) };
        match ask {
            DirectoryAsk::Page { offset } => match self.address_book.page(c, *offset) {
                Ok((total, people)) => Ok(DirectorySaid::Page { total, people }),
                Err(_) if self.address_book.is_off() => Err(Ok(DirectoryNo::NotBrowsable)),
                Err(Fail::Net(e)) => Err(Err(e)),
                Err(why) => Err(Ok(DirectoryNo::Failed { why: why.to_string() })),
            },
            DirectoryAsk::Search { query } => {
                let (mut people, mut more) = c.search_colleagues(query).map_err(Err)?;
                // A server that resolves whole addresses only: the names beginning so.
                if people.is_empty()
                    && !query.contains('@')
                    && !self.address_book.is_off()
                    && let Ok(found) = self.address_book.beginning(c, query)
                {
                    (people, more) = found;
                    people.retain(|p| !p.address.is_empty());
                }
                Ok(DirectorySaid::Found { people, more })
            }
            DirectoryAsk::Card { address } => c.colleague_card(address).map(|card| DirectorySaid::Card { card: card.map(Box::new) }).map_err(Err),
            // Taken and read by threads of their own ([`Worker::copy_directory`], [`open_copy`]).
            DirectoryAsk::Copy { .. } | DirectoryAsk::Open => Err(Ok(DirectoryNo::NoCopy)),
        }
    }

    /// Take a copy of the whole address book, on a connection and a thread of its own: it can last
    /// minutes, and mail being sent doesn't wait for it. Kept only while the account is.
    fn copy_directory(&mut self, known: Option<u32>) {
        let ask = DirectoryAsk::Copy { known };
        if self.conn.is_none()
            && self.acc.ews.is_some()
            && let Err(e) = self.connect()
        {
            let answer = Err(self.directory_failed(e));
            return self.sink.emit(Event::Directory { account: self.id(), ask, answer });
        }
        let Some(Conn::Ews(c)) = self.conn.as_ref() else {
            return self.sink.emit(Event::Directory { account: self.id(), ask, answer: Err(DirectoryNo::NoCopy) });
        };
        let (c, store, sink, account, removals) = (c.sibling(), self.store.clone(), self.sink.clone(), self.id(), self.removals);
        let (told, asked) = ((sink.clone(), account.clone()), ask.clone());
        let taking = move || {
            let taken =
                catch_unwind(AssertUnwindSafe(|| oab::take(&c, known, now()))).unwrap_or(Err(oab::No::File("reading it failed unexpectedly")));
            let answer = match taken {
                Ok(None) => Ok(DirectorySaid::SameBook),
                Ok(Some(file)) => match store.while_kept(&account, removals, || store.save_account_doc(&account, BOOK_DOC, &file)) {
                    Some(Ok(())) => {
                        let book = Book::from(file);
                        log::info!("{account}: the address book: a copy of {} people", book.len());
                        Ok(DirectorySaid::Book { book, fresh: true })
                    }
                    Some(Err(e)) => Err(DirectoryNo::Failed { why: e.to_string() }),
                    // The account is gone.
                    None => return,
                },
                Err(oab::No::Offered(why)) => {
                    log::info!("{account}: no copy of the address book: {why}");
                    Err(DirectoryNo::NoCopy)
                }
                Err(oab::No::File(why)) => Err(DirectoryNo::Failed { why: format!("the server's file can't be read: {why}") }),
                Err(oab::No::Net(e)) => Err(DirectoryNo::Failed { why: e.to_string() }),
            };
            sink.emit(Event::Directory { account, ask, answer });
        };
        if let Err(e) = std::thread::Builder::new().name(format!("address-book-{}", self.acc.id)).spawn(taking) {
            let (sink, account) = told;
            sink.emit(Event::Directory { account, ask: asked, answer: Err(DirectoryNo::Failed { why: e.to_string() }) });
        }
    }
}
