// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! People: each account's address books, and the pictures the directory keeps of people.

use quatrelle_model::pim::HeldKind;
use quatrelle_model::search::fold_word;

use super::*;

mod books;
pub(crate) mod groups;
mod marks;
mod moving;
pub(crate) mod named;
pub(crate) mod photos;

pub use books::{BookRefusal, BookServer};
pub use groups::{GROUPS_BOOK, GroupChange, GroupNews, GroupPeople, GroupRow, KeptGroup, MAX_GROUP_NAME, MAX_GROUP_NOTE, SEVERAL_GROUPS};
pub use marks::{FlagChange, MAX_CONTACT_FLAGS};
pub use named::SEVERAL_CONTACTS;
use named::card_ref;

/// A person in an address book.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// What names them, and nobody else ([`card_ref`]).
    pub who: String,
    pub account: String,
    pub book: String,
    pub card: Card,
}

/// A person in an address book, where they are ([`Session::person_ref`]): what's drawn each
/// frame looks at the card there, never a copy of it (its picture too).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersonRef<'a> {
    pub account: &'a str,
    pub book: &'a str,
    pub card: &'a Card,
}

impl Session {
    /// Everyone in the address books matching a search, by name.
    pub fn people(&self, query: &str) -> Vec<Person> {
        let there = self.people_there(query).into_iter();
        there.map(|(a, c)| Person::at(a, c)).collect()
    }

    /// [`Session::people`] as they are in the address books, each with its account.
    pub(super) fn people_there(&self, query: &str) -> Vec<(&str, &StoredCard)> {
        // (In the accounts' order: two of one name stay in the same one from a run to the next.)
        let there = self.pim_in_order(None).into_iter();
        let mut out: Vec<(&str, &StoredCard)> =
            there.flat_map(|(a, p)| p.cards.iter().filter(|c| c.card.matches(query)).map(move |c| (a, c))).collect();
        // Accents aside, as a dictionary has them: Équipe among the E's, not after Zoe.
        out.sort_by_cached_key(|(_, c)| {
            let name = c.card.display();
            (fold_word(&name).into_owned(), name.to_lowercase())
        });
        out
    }

    /// The contact saved with this address (any case), the first by name when there are several:
    /// what a message's header names, looked up as it's drawn. Only addresses are compared, and
    /// only the one found copied (a search, every card's every field in lower case, every match
    /// copied and sorted, took 40 % of the window's time for a message's header, 27/10).
    pub fn person_by_email(&self, email: &str) -> Option<Person> {
        let email = email.trim();
        if email.is_empty() {
            return None;
        }
        // The books indexed by address (lower case), built once per PIM revision: a lookup, not
        // a scan of every card of every account at every image (with 30 favorites and 20 000
        // contacts, the bar searched them all 30 times per frame).
        let key = email.to_lowercase();
        let rev = self.pim_revision;
        {
            let g = self.people_index.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((r, index)) = g.as_ref()
                && *r == rev
            {
                return index.get(&key).cloned();
            }
        }
        let mut index: std::collections::HashMap<String, Person> = std::collections::HashMap::new();
        for (a, p) in self.pim_in_order(None) {
            for c in &p.cards {
                let person = Person::at(a, c);
                for e in &c.card.emails {
                    let k = e.value.trim().to_lowercase();
                    if k.is_empty() {
                        continue;
                    }
                    // The first by name when an address has several cards, the first account's
                    // when they have the same.
                    match index.get(&k) {
                        Some(old) if old.card.display().to_lowercase() <= person.card.display().to_lowercase() => {}
                        _ => {
                            index.insert(k, person.clone());
                        }
                    }
                }
            }
        }
        let mut g = self.people_index.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some((rev, index.clone()));
        g.as_ref().and_then(|(_, i)| i.get(&key)).cloned()
    }

    /// Whether this address is one of the To-Do bar's favorite people.
    pub fn is_favorite_person(&self, email: &str) -> bool {
        let email = email.trim();
        self.prefs.favorite_people.iter().any(|e| e.eq_ignore_ascii_case(email))
    }

    /// Add a person to the To-Do bar's People part, or take them off (`on`: whether to add; the
    /// opposite of how they stand when not given). Kept on this computer, as Outlook keeps its
    /// favorite people.
    pub fn favorite_person(&mut self, email: &str, on: Option<bool>) -> CmdResult {
        let email = email.trim();
        if email.is_empty() || !email.contains('@') {
            return Err(CmdError::Params("`email` is an address".into()));
        }
        let present = self.prefs.favorite_people.iter().position(|e| e.eq_ignore_ascii_case(email));
        let on = on.unwrap_or(present.is_none());
        if on {
            if present.is_none() {
                // Bounded as every list from outside is: a preferences file isn't trusted.
                if self.prefs.favorite_people.len() >= 200 {
                    self.prefs.favorite_people.remove(0);
                }
                self.prefs.favorite_people.push(email.to_string());
            }
        } else if let Some(at) = present {
            self.prefs.favorite_people.remove(at);
        }
        Ok(serde_json::json!({"email": email, "on": on, "count": self.prefs.favorite_people.len()}))
    }

    /// How many people were copied out of the address books ([`Session::find_person`]; debug
    /// stats).
    pub fn person_copies(&self) -> u64 {
        self.person_copies.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether a contact's picture is kept with its card (upstream issue #307): one on this
    /// computer, in a CardDAV address book, which takes the whole card, or in an Exchange
    /// account's contacts (EWS), as the file Outlook keeps it in; not in a Microsoft 365 account's
    /// (Graph), sent field by field without one, where a picture set here would be gone at the
    /// next sync. `who`: the contact's uid or reference; `None`, a new one in `account`
    /// (or the account shown).
    pub fn keeps_contact_picture(&self, account: Option<&str>, who: Option<&str>) -> bool {
        let (account, here) = match who.and_then(|u| self.person_ref(u)) {
            Some(p) => (Some(p.account.to_string()), p.book == quatrelle_model::pim::LOCAL),
            None => (self.pim_account(account).ok(), false),
        };
        here || account.and_then(|a| self.pim.get(&a)).is_none_or(|p| !matches!(p.carddav_home.as_deref(), Some("graph")))
    }

    /// Add someone; returns their uid.
    pub fn create_card(&mut self, account: Option<&str>, card: Card) -> CmdResult {
        self.create_card_in(account, None, card)
    }

    /// [`Session::create_card`], in the address book `book` (where new contacts go when none).
    pub(crate) fn create_card_in(&mut self, account: Option<&str>, book: Option<&str>, mut card: Card) -> CmdResult {
        let account = self.pim_account(account)?;
        check_card(&card)?;
        if card.uid.trim().is_empty() {
            card.uid = self.new_uid();
        }
        let book = self.book_for(&account, &card, book)?;
        let p = self.pim_mut(&account);
        let uid = card.uid.clone();
        p.cards.retain(|c| c.card.uid != uid || c.book != book);
        let remote = !quatrelle_model::pim::is_local_book(&book);
        p.cards.push(StoredCard { book: book.clone(), href: String::new(), etag: String::new(), card, dirty: remote });
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"uid": uid, "account": account, "book": book, "ref": card_ref(&account, &book, &uid)}))
    }

    /// Whether a person is in an address book that can't be changed here (an organisation's
    /// shared contacts).
    pub fn person_read_only(&self, who: &str) -> bool {
        self.person_ref(who).is_some_and(|p| self.pim.get(p.account).is_some_and(|x| x.books.iter().any(|b| b.id == p.book && b.read_only)))
    }

    /// Why a contact can't be changed here (`None`: it can): one in an address book shared with
    /// the user, a group too big to be read whole, or an Exchange contact group: only its name, note
    /// and members are changed here ([`Session::update_group`]).
    pub fn card_change_refused(&self, who: &str) -> Option<&'static str> {
        let p = self.person_ref(who)?;
        if self.person_read_only(who) {
            return Some("this contact is in a shared address book that can't be changed here");
        }
        if p.card.members_left_out {
            return self.group_change_refused(who);
        }
        (p.card.is_group() && self.book_server(p.account) == Some(BookServer::Exchange) && !quatrelle_model::pim::is_local_book(p.book))
            .then_some("on Exchange, only a contact group's name, members and note are changed here")
    }

    /// Change a contact. One its server has keeps, until it's sent, how the server last had it
    /// ([`Pim::card_bases`]): Exchange is then sent only what changed.
    pub fn update_card(&mut self, who: &str, change: impl FnOnce(&mut Card)) -> CmdResult {
        self.update_card_picture(who, false, change)
    }

    /// [`Session::update_card`], `picture` when its picture is set or taken away. An Exchange
    /// contact's picture isn't in its card (it comes by its item's id, [`Session::card_photo`]):
    /// how the server had it then says there may be one, so taking it away is a change to send.
    pub(crate) fn update_card_picture(&mut self, who: &str, picture: bool, change: impl FnOnce(&mut Card)) -> CmdResult {
        let (account, at) = self.card_place(who).ok_or_else(|| self.no_contact(who))?;
        if let Some(why) = self.card_change_refused(who) {
            return Err(CmdError::Disabled(why.into()));
        }
        let p = self.pim_mut(&account);
        let home = p.carddav_home.as_deref();
        let Some(c) = p.cards.get_mut(at) else { return Err(named::nobody(who)) };
        let uid = c.card.uid.clone();
        let mut card = c.card.clone();
        change(&mut card);
        check_card(&card)?;
        let remote = !quatrelle_model::pim::is_local_book(&c.book);
        // As the server has it, kept from the first change not yet sent (one changed already by a
        // version that didn't keep that is weighed against the server's when it's sent).
        if remote && !c.dirty && !c.href.is_empty() {
            p.card_bases.insert(c.href.clone(), quatrelle_model::pim::CardBase { book: c.book.clone(), card: c.card.clone() });
        }
        let pictured = picture && remote && home == Some("ews");
        if pictured
            && let Some(base) = p.card_bases.get_mut(&c.href)
            && base.card.photo.is_none()
        {
            base.card.photo = Some(quatrelle_model::vcard::Photo::default());
        }
        c.card = card;
        c.dirty |= remote;
        if pictured {
            let (etag, photo) = (c.etag.clone(), c.card.photo.clone());
            self.photos.set_here(&account, &uid, etag, photo);
        }
        self.after_pim_change(&account, remote);
        if pictured && !self.card_photo_known(who) {
            // Taken away: the directory's shows instead, once it's here.
            let _ = self.fetch_card_photo(who);
        }
        Ok(serde_json::json!({"uid": uid}))
    }

    pub fn delete_card(&mut self, who: &str) -> CmdResult {
        let (account, at) = self.card_place(who).ok_or_else(|| self.no_contact(who))?;
        if self.person_read_only(who) {
            return Err(CmdError::Disabled("this contact is in a shared address book that can't be changed here".into()));
        }
        let (book, uid) =
            self.pim.get(&account).and_then(|p| p.cards.get(at)).map(|c| (c.book.clone(), c.card.uid.clone())).ok_or_else(|| named::nobody(who))?;
        // Its flag kept here goes with it.
        self.take_kept_flag(&account, &book, &uid);
        let p = self.pim_mut(&account);
        if at >= p.cards.len() {
            return Err(named::nobody(who));
        }
        let c = p.cards.remove(at);
        let remote = !c.href.is_empty();
        if remote {
            p.card_bases.remove(&c.href);
            p.deleted.push(Tombstone { href: c.href, etag: c.etag, ..Default::default() });
        } else if !quatrelle_model::pim::is_local_book(&c.book) {
            // Held until a sync that may be making it says where (see `Pim::held`).
            deleting::hold_other(&mut p.held, HeldKind::Card, &uid);
        }
        self.forget_gone_photos();
        self.after_pim_change(&account, remote);
        Ok(serde_json::json!({"deleted": uid}))
    }
}

/// Whether an account's contacts are an Exchange server's, through EWS.
fn on_exchange(p: &quatrelle_model::pim::Pim) -> bool {
    p.carddav_home.as_deref() == Some("ews")
}

pub(super) fn check_card(c: &Card) -> Result<(), CmdError> {
    if c.display().trim().is_empty() {
        return Err(CmdError::Params("give the contact a name or an address".into()));
    }
    for e in &c.emails {
        if !addr::is_valid_email(e.value.trim()) {
            return Err(CmdError::Params(format!("`{}` is not an email address", e.value)));
        }
    }
    Ok(())
}
