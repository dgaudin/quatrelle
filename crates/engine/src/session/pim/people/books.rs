// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Address books made, renamed and deleted (the Folder tab of People). One kept on this
//! computer changes at once; one on the account's server (CardDAV, on-premises Exchange) changes
//! here at once and waits in [`Pim::book_changes`] for the next sync to do the same there, which
//! reads the books again after (a new one shows then, as a new calendar does). Microsoft 365's
//! other contact folders aren't read here, so none is made there. The book new contacts go to
//! (the account's Contacts) is never renamed or deleted from here, nor one shared with the user.

use quatrelle_model::pim::{BOOK_NAME_CHARS, BookChange, BookDeleting, BookInfo, LOCAL_BOOK, MAX_BOOK_CHANGES, is_local_book, plain_name};
use quatrelle_model::vcard::ContactFlag;

use super::*;

/// Where an account keeps its address books.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookServer {
    /// On this computer alone (an account whose server keeps none).
    Here,
    CardDav,
    /// On-premises Exchange (EWS): contacts folders under its Contacts.
    Exchange,
    Microsoft365,
}

/// Why an address book can't be made, renamed or deleted here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookRefusal {
    NoAccount,
    /// Microsoft 365: only its Contacts is read here.
    Server,
    /// The CardDAV server's address books haven't been found yet.
    NotFound,
    /// The account's own (where new contacts go).
    Main,
    /// Shared with the user (an organisation's public folder, read-only).
    Shared,
    /// Not one of the account's.
    Unknown,
    /// Too many changes waiting for a sync.
    Waiting,
}

impl BookRefusal {
    pub fn reason(self) -> &'static str {
        match self {
            BookRefusal::NoAccount => "add an account first",
            BookRefusal::Server => "Microsoft 365's other contact folders aren't read by Quatrelle yet: only its Contacts",
            BookRefusal::NotFound => "the server's address books haven't been found yet: try again after the next sync",
            BookRefusal::Main => "the address book new contacts go to stays as it is",
            BookRefusal::Shared => "an address book shared with you can't be changed here",
            BookRefusal::Unknown => "no such address book in this account",
            BookRefusal::Waiting => "too many changes to address books are waiting: try again after the next sync",
        }
    }
}

/// The Contacts of an on-premises Exchange account and of a Microsoft 365 one, as the network
/// layer names them: each account's own.
const SERVERS_CONTACTS: [&str; 2] = ["ews:contacts", "graph:contacts"];

/// The flags kept here for an address book's contacts, by their uids.
pub(crate) type KeptFlags = (String, std::collections::BTreeMap<String, ContactFlag>);

/// An address book's name as typed: on one line, without control characters, at most
/// [`BOOK_NAME_CHARS`] characters.
fn typed_book_name(name: &str) -> Result<String, CmdError> {
    let out = plain_name(name);
    if out.is_empty() {
        return Err(CmdError::Params("an address book needs a name".into()));
    }
    if out.chars().count() > BOOK_NAME_CHARS {
        return Err(CmdError::Params(format!("an address book's name is at most {BOOK_NAME_CHARS} characters")));
    }
    Ok(out)
}

impl Session {
    /// Where `account` keeps its address books (`None`: no such account).
    pub fn book_server(&self, account: &str) -> Option<BookServer> {
        let a = self.account(account)?;
        Some(if a.config.ews.is_some() {
            BookServer::Exchange
        } else if a.config.graph.is_some() {
            BookServer::Microsoft365
        } else if self.pim.get(account).and_then(|p| p.carddav_home.as_deref()).is_some_and(|h| !h.is_empty()) {
            BookServer::CardDav
        } else {
            BookServer::Here
        })
    }

    /// The book new contacts of `account` go to: its first that isn't shared.
    pub fn main_book(&self, account: &str) -> Option<&BookInfo> {
        self.pim.get(account).and_then(|p| p.default_book())
    }

    /// Whether an address book can be made in `account` (`book` none), or `book` renamed or
    /// deleted. Decided here alone: the ribbon greys what this refuses, with its reason.
    pub fn book_change(&self, account: &str, book: Option<&str>) -> Result<BookServer, BookRefusal> {
        let server = self.book_server(account).ok_or(BookRefusal::NoAccount)?;
        if server == BookServer::Microsoft365 {
            return Err(BookRefusal::Server);
        }
        let p = self.pim.get(account);
        if server == BookServer::CardDav && p.is_none_or(|p| p.carddav_home.as_deref().is_none_or(str::is_empty)) {
            return Err(BookRefusal::NotFound);
        }
        let waiting = p.map_or(0, |p| p.book_changes.len());
        if server != BookServer::Here && waiting >= MAX_BOOK_CHANGES {
            return Err(BookRefusal::Waiting);
        }
        let Some(book) = book else { return Ok(server) };
        let info = p.and_then(|p| p.books.iter().find(|b| b.id == book)).ok_or(BookRefusal::Unknown)?;
        if info.read_only {
            return Err(BookRefusal::Shared);
        }
        if self.main_book(account).is_some_and(|m| m.id == book) || book == LOCAL || SERVERS_CONTACTS.contains(&book) {
            return Err(BookRefusal::Main);
        }
        // A book of another kind than the account's (one kept here on an account that has found
        // its server since) is changed here, as it lives here.
        Ok(if is_local_book(book) { BookServer::Here } else { server })
    }

    /// Make an address book called `name` in `account`: here at once when the account keeps them
    /// here, else on its server at the next sync, which brings it in.
    pub fn create_book(&mut self, account: &str, name: &str) -> CmdResult {
        let server = self.book_change(account, None).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let name = typed_book_name(name)?;
        let p = self.pim_mut(account);
        let taken = p.books.iter().any(|b| b.name.eq_ignore_ascii_case(&name))
            || p.book_changes.iter().any(|c| matches!(c, BookChange::Create { name: n } if n.eq_ignore_ascii_case(&name)));
        if taken {
            return Err(CmdError::Params(format!("there's an address book called {name} already")));
        }
        if server == BookServer::Here {
            let id = format!("{LOCAL_BOOK}{}", self.new_uid());
            let p = self.pim_mut(account);
            p.books.push(BookInfo { id: id.clone(), name: name.clone(), read_only: false, ctag: String::new() });
            self.after_pim_change(account, false);
            return Ok(serde_json::json!({"account": account, "book": id, "name": name}));
        }
        p.book_changes.push(BookChange::Create { name: name.clone() });
        self.after_pim_change(account, true);
        Ok(serde_json::json!({"account": account, "name": name, "waiting": true}))
    }

    /// Rename one of the account's address books: here at once, on its server at the next sync.
    pub fn rename_book(&mut self, account: &str, book: &str, name: &str) -> CmdResult {
        let server = self.book_change(account, Some(book)).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let name = typed_book_name(name)?;
        let p = self.pim_mut(account);
        if p.books.iter().any(|b| b.id != book && b.name.eq_ignore_ascii_case(&name)) {
            return Err(CmdError::Params(format!("there's an address book called {name} already")));
        }
        let was = p.books.iter().find(|b| b.id == book).map(|b| b.name.clone()).unwrap_or_default();
        if was == name {
            return Ok(serde_json::json!({"account": account, "book": book, "name": name}));
        }
        if let Some(b) = p.books.iter_mut().find(|b| b.id == book) {
            b.name.clone_from(&name);
        }
        let remote = server != BookServer::Here;
        if remote {
            // The last name given is the one sent.
            p.book_changes.retain(|c| !matches!(c, BookChange::Rename { book: b, .. } if b == book));
            p.book_changes.push(BookChange::Rename { book: book.to_string(), name: name.clone() });
        }
        self.after_pim_change(account, remote);
        Ok(serde_json::json!({"account": account, "book": book, "name": name}))
    }

    /// Delete one of the account's address books with its contacts: here at once, on its server
    /// at the next sync (Exchange: into Deleted Items). The interface always asks first. What only
    /// this computer has of it (contacts changed here and not sent, the flags kept here) is kept
    /// until the server has deleted it, and put back if it refuses ([`Pim::books_deleting`]).
    pub fn delete_book(&mut self, account: &str, book: &str) -> CmdResult {
        let server = self.book_change(account, Some(book)).map_err(|r| CmdError::Disabled(r.reason().into()))?;
        let gone: Vec<String> =
            self.pim.get(account).map(|p| p.cards.iter().filter(|c| c.book == book).map(|c| c.card.uid.clone()).collect()).unwrap_or_default();
        let flags: std::collections::BTreeMap<String, ContactFlag> =
            gone.iter().filter_map(|uid| Some((uid.clone(), self.take_kept_flag(account, book, uid)?))).collect();
        let remote = server != BookServer::Here;
        let p = self.pim_mut(account);
        if remote && let Some(info) = p.books.iter().find(|b| b.id == book).cloned() {
            let unsent: Vec<StoredCard> = p.cards.iter().filter(|c| c.book == book && (c.dirty || c.href.is_empty())).cloned().collect();
            p.books_deleting.retain(|d| d.book.id != book);
            p.books_deleting.push(BookDeleting { book: info, unsent, flags });
        }
        p.books.retain(|b| b.id != book);
        // The server deletes them with it: none goes on its own.
        p.cards.retain(|c| c.book != book);
        if remote {
            p.book_changes.retain(|c| c.book() != Some(book));
            p.book_changes.push(BookChange::Delete { book: book.to_string() });
        }
        if self.prefs.address_book == format!("book:{account}:{book}") {
            self.prefs.address_book = "all".into();
        }
        self.after_pim_change(account, remote);
        Ok(serde_json::json!({"account": account, "book": book, "contacts": gone.len()}))
    }

    /// What an address book is: its name, account, where it's kept, how many contacts this
    /// computer has of it, and whether it can be changed here.
    pub fn book_properties(&self, account: &str, book: &str) -> CmdResult {
        let a = self.account(account).ok_or_else(|| CmdError::Params(format!("no account `{account}`")))?;
        let p = self.pim.get(account);
        let info = p.and_then(|p| p.books.iter().find(|b| b.id == book)).ok_or_else(|| CmdError::Params(format!("no address book `{book}`")))?;
        let contacts = p.map_or(0, |p| p.cards.iter().filter(|c| c.book == book).count());
        let kept = match (is_local_book(book), self.book_server(account)) {
            (true, _) | (_, Some(BookServer::Here) | None) => "here",
            (false, Some(BookServer::CardDav)) => "carddav",
            (false, Some(BookServer::Exchange)) => "exchange",
            (false, Some(BookServer::Microsoft365)) => "microsoft365",
        };
        let change = self.book_change(account, Some(book)).err().map(BookRefusal::reason);
        Ok(serde_json::json!({
            "account": account, "email": a.config.email, "book": book, "name": info.name, "kept": kept, "contacts": contacts,
            "shared": info.read_only, "main": self.main_book(account).is_some_and(|m| m.id == book), "whyNot": change,
        }))
    }

    /// The book changes a sync did (or that its server refused for good): no longer waiting. A
    /// book deleted here that its server refused to delete comes back, with what only this
    /// computer had of it: read whole again, its contacts changed here, and its flags kept here
    /// (handed back, for [`Session::put_flags_back`]). The books it read are taken as their server
    /// has them, less those deleted here still waiting to go, and with the names given here still
    /// waiting.
    pub(crate) fn books_after_sync(p: &mut Pim, sync: &quatrelle_model::pim::DavSync) -> Vec<KeptFlags> {
        p.book_changes.retain(|c| !sync.book_changes_done.contains(c) && !sync.book_changes_refused.contains(c));
        let mut flags = Vec::new();
        for c in &sync.book_changes_refused {
            let BookChange::Delete { book } = c else { continue };
            let Some(at) = p.books_deleting.iter().position(|d| d.book.id == *book) else { continue };
            let mut kept = p.books_deleting.remove(at);
            if !p.books.iter().any(|b| b.id == kept.book.id) {
                kept.book.ctag.clear();
                p.books.push(kept.book);
            }
            for card in kept.unsent {
                p.cards.retain(|c| c.card.uid != card.card.uid || c.book != card.book);
                p.cards.push(card);
            }
            flags.push((book.clone(), kept.flags));
        }
        let deleting: Vec<String> =
            p.book_changes.iter().filter_map(|c| if let BookChange::Delete { book } = c { Some(book.clone()) } else { None }).collect();
        // Deleted on the server (or no longer waiting to be): nothing more to keep of it.
        p.books_deleting.retain(|d| deleting.contains(&d.book.id));
        p.books.retain(|b| !deleting.contains(&b.id));
        p.cards.retain(|c| !deleting.contains(&c.book));
        for c in &p.book_changes {
            if let BookChange::Rename { book, name } = c
                && let Some(b) = p.books.iter_mut().find(|b| b.id == *book)
            {
                b.name.clone_from(name);
            }
        }
        flags
    }

    /// The flags kept here for contacts of a book that came back (its deletion refused).
    pub(crate) fn put_flags_back(&mut self, account: &str, flags: Vec<KeptFlags>) {
        for (book, flags) in flags {
            for (uid, f) in flags {
                self.keep_flag(account, &book, &uid, f);
            }
        }
    }
}
