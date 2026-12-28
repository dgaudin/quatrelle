// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! People's pictures read from their server, each kind on its own: a contact's, on their item
//! (Exchange, Microsoft 365), asked for by the item's id whether they have an address or not, and
//! again once the item changed; and the directory's, asked for by address, once. A contact shows
//! theirs, or else the directory's: taking theirs away never touches the other.
//!
//! What is hostile here: the pictures (a server's bytes, decoded only to be shown, within limits:
//! the interface's `look/portraits.rs`), and how many there are: [`HELD`] bytes are kept, the
//! first come let go past that and asked for again if they're shown again. An answer nobody waits
//! for (the picture was changed here meanwhile) is not taken.

use std::collections::VecDeque;
use std::sync::Mutex;

use quatrelle_model::pim::StoredCard;
use quatrelle_model::vcard::Photo;

use super::*;

/// What the servers' answers say of someone without a picture: any other error leaves it unknown.
pub(crate) const NO_PICTURE: [&str; 2] = ["no picture for this person", "this server keeps no pictures"];

/// The most bytes of pictures kept (as text, in base64).
const HELD: usize = 64 << 20;

/// Whose a picture kept is.
#[derive(Clone, PartialEq, Eq)]
enum Whose {
    /// The directory's, for an address.
    Address(String),
    /// A contact's own, by their account and their card's uid ([`own_key`]).
    Contact(String),
}

/// What a contact's own picture goes by here: their account and their card's uid, which is their
/// item's on its server.
pub(in crate::session::pim) fn own_key(account: &str, uid: &str) -> String {
    format!("{account}\u{1f}{uid}")
}

/// A contact's own picture, as far as its server said.
#[derive(Default)]
struct Own {
    /// `None`: none, or not answered yet.
    photo: Option<Photo>,
    /// The version of the item it was asked for at, or set here from (`None`: to be asked again).
    asked: Option<String>,
    /// Asked for, not answered yet.
    waiting: bool,
    /// Set or taken away here: what the server has isn't it until that's sent.
    here: bool,
    /// How many times in a row the asking failed: whether they have one isn't known.
    failed: u8,
}

/// A contact's own picture that may be on its server and isn't here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::session::pim) struct Awaited {
    /// How many times in a row the server gave none, though asked: once can be the connection's
    /// fault, more say it won't.
    pub failed: u8,
    /// Its bytes when it was here and was let go ([`HELD`]), nothing otherwise.
    pub let_go: usize,
}

/// Where each contact is: the account, and the place among its cards.
type Place = (String, usize);

/// The cards by uid (each that has it) and by address (lower case), for one state of the address
/// books.
struct Index {
    of: (u64, usize),
    uids: HashMap<String, Vec<Place>>,
    addresses: HashMap<String, Place>,
}

/// The pictures kept.
#[derive(Default)]
pub(crate) struct Photos {
    /// The directory's, by address in lower case (`None`: it has none), and those asked for.
    directory: HashMap<String, Option<Photo>>,
    asked: HashSet<String>,
    own: HashMap<String, Own>,
    /// Those kept, the first come first, and their bytes.
    order: VecDeque<(Whose, usize)>,
    held: usize,
    /// The contacts whose own picture was let go, and its bytes.
    let_go: HashMap<String, usize>,
    index: Mutex<Option<Index>>,
}

impl Photos {
    /// `photo` kept as `whose`'s, in place of the one there was; past [`HELD`], the first come go.
    fn keep(&mut self, whose: Whose, photo: Option<&Photo>) {
        if let Some(at) = self.order.iter().position(|(w, _)| *w == whose)
            && let Some((_, bytes)) = self.order.remove(at)
        {
            self.held = self.held.saturating_sub(bytes);
        }
        if let Whose::Contact(key) = &whose {
            self.let_go.remove(key);
        }
        let Some(photo) = photo else { return };
        let bytes = photo.base64.len();
        self.held = self.held.saturating_add(bytes);
        self.order.push_back((whose, bytes));
        while self.held > HELD && self.order.len() > 1 {
            let Some((old, bytes)) = self.order.pop_front() else { break };
            self.held = self.held.saturating_sub(bytes);
            match old {
                Whose::Address(a) => {
                    self.directory.remove(&a);
                    self.asked.remove(&a);
                }
                Whose::Contact(key) => {
                    self.own.remove(&key);
                    self.let_go.insert(key, bytes);
                }
            }
        }
    }

    /// A contact's picture set here, or taken away (`photo`), the item being at version `etag`.
    pub(crate) fn set_here(&mut self, account: &str, uid: &str, etag: String, photo: Option<Photo>) {
        let key = own_key(account, uid);
        self.keep(Whose::Contact(key.clone()), photo.as_ref());
        self.own.insert(key, Own { photo, asked: Some(etag), waiting: false, here: true, failed: 0 });
    }

    fn own(&self, account: &str, uid: &str) -> Option<&Own> {
        self.own.get(&own_key(account, uid))
    }

    fn directorys(&self, address: &str) -> Option<&Photo> {
        self.directory.get(&address.trim().to_ascii_lowercase()).and_then(Option::as_ref)
    }

    fn directory_known(&self, address: &str) -> bool {
        let address = address.trim().to_ascii_lowercase();
        self.directory.contains_key(&address) || self.asked.contains(&address)
    }

    /// Whether the server is still to be asked for this contact's own picture: never yet, or the
    /// item changed since.
    fn to_ask(&self, account: &str, c: &StoredCard) -> bool {
        item_id(c).is_some() && self.own(account, &c.card.uid).is_none_or(|o| !o.waiting && o.asked.as_ref() != Some(&c.etag) && !(o.here && c.dirty))
    }
}

/// The id of a contact's item on Exchange or Microsoft 365.
fn item_id(c: &StoredCard) -> Option<&str> {
    c.href.strip_prefix("contact:").filter(|id| !id.is_empty())
}

/// The address a card's directory picture is looked up by: its first.
fn address(card: &Card) -> &str {
    card.emails.first().map(|e| e.value.trim()).unwrap_or_default()
}

/// Whether an account's server keeps pictures of people.
fn keeps_pictures(a: &AccountState) -> bool {
    a.config.ews.is_some() || a.config.graph.is_some()
}

impl Session {
    /// The card `find` names in the index of the address books, built once for each state of
    /// theirs: a look-up for each person drawn, not a walk through every contact.
    fn indexed(&self, find: impl Fn(&Index) -> Option<Place>, is: impl Fn(&StoredCard) -> bool) -> Option<(&str, &StoredCard)> {
        let of = (self.pim_revision, self.pim.values().map(|p| p.cards.len()).sum());
        let place = {
            let mut index = self.photos.index.lock().unwrap_or_else(|e| e.into_inner());
            if index.as_ref().is_none_or(|i| i.of != of) {
                *index = Some(self.photo_index(of));
            }
            find(index.as_ref()?)?
        };
        let (account, p) = self.pim.get_key_value(&place.0)?;
        // (Changed in place since: looked for.)
        let c = p.cards.get(place.1).filter(|c| is(c)).or_else(|| p.cards.iter().find(|c| is(c)))?;
        Some((account, c))
    }

    fn photo_index(&self, of: (u64, usize)) -> Index {
        let mut index = Index { of, uids: HashMap::new(), addresses: HashMap::new() };
        let mut names: HashMap<String, String> = HashMap::new();
        for (account, p) in self.pim_in_order(None) {
            for (i, c) in p.cards.iter().enumerate() {
                index.uids.entry(c.card.uid.clone()).or_default().push((account.to_string(), i));
                if c.card.emails.is_empty() {
                    continue;
                }
                // The first by name when an address has several cards, as `person_by_email`.
                let name = c.card.display().to_lowercase();
                for e in &c.card.emails {
                    let a = e.value.trim().to_ascii_lowercase();
                    if !a.is_empty() && names.get(&a).is_none_or(|n| name < *n) {
                        names.insert(a.clone(), name.clone());
                        index.addresses.insert(a, (account.to_string(), i));
                    }
                }
            }
        }
        index
    }

    /// The contact `who` names ([`Session::stored_card`], which walks through every contact).
    fn card_of(&self, who: &str) -> Option<(&str, &StoredCard)> {
        // (An agent isn't told of every account's.)
        if self.for_agent() {
            return self.stored_card(who);
        }
        let (account, uid) = (named::account_of_ref(who), named::uid_of(who));
        let theirs = |i: &Index| match (i.uids.get(uid)?.as_slice(), &account) {
            ([one], None) => Some(one.clone()),
            (several, Some(account)) => several.iter().find(|(a, _)| a == account).cloned(),
            _ => None,
        };
        let found = self.indexed(theirs, |c| c.card.uid == uid)?;
        // (Two of its account's books having that uid: the one of the book named.)
        if account.is_none() || card_ref(found.0, &found.1.book, uid) == who { Some(found) } else { self.stored_card(who) }
    }

    fn card_at(&self, email: &str) -> Option<(&str, &StoredCard)> {
        let key = email.trim().to_ascii_lowercase();
        self.indexed(|i| i.addresses.get(&key).cloned(), |c| c.card.emails.iter().any(|e| e.value.trim().eq_ignore_ascii_case(&key)))
    }

    /// The picture to show for a contact: their own (in the card, or read from its server), or
    /// else the one the directory keeps for their address.
    pub fn card_photo<'a>(&'a self, p: PersonRef<'a>) -> Option<&'a Photo> {
        self.own_photo(p.account, p.book, p.card).or_else(|| self.card_directory_photo(p.card))
    }

    /// Whether a contact's own picture may be on its server and isn't here yet: never asked for,
    /// not answered, or the asking failed.
    pub(in crate::session::pim) fn own_photo_awaited(&self, account: &str, c: &StoredCard) -> Option<Awaited> {
        if c.card.photo.is_some() || !self.account(account).is_some_and(keeps_pictures) {
            return None;
        }
        let key = own_key(account, &c.card.uid);
        let own = self.photos.own.get(&key);
        let failed = own.map_or(0, |o| o.failed);
        let awaited = self.photos.to_ask(account, c) || failed > 0 || own.is_some_and(|o| o.waiting);
        let let_go = self.photos.let_go.get(&key).copied().unwrap_or_default();
        awaited.then_some(Awaited { failed, let_go })
    }

    /// The most bytes of pictures kept at once.
    pub(in crate::session::pim) fn photos_held_at_most() -> usize {
        HELD
    }

    /// Have the own pictures of `contacts` ([`own_key`]) go last, when others come and there's no
    /// room: those an export has already, while it asks for the rest.
    pub(in crate::session::pim) fn keep_photos_of(&mut self, contacts: &HashSet<String>) {
        let (kept, first): (VecDeque<_>, VecDeque<_>) =
            std::mem::take(&mut self.photos.order).into_iter().partition(|(whose, _)| matches!(whose, Whose::Contact(key) if contacts.contains(key)));
        self.photos.order = first.into_iter().chain(kept).collect();
    }

    /// [`Session::fetch_card_photo`], again when the last asking failed: for what is worth asking
    /// twice, not for each time they're drawn.
    pub(in crate::session::pim) fn ask_own_photo(&mut self, who: &str) {
        let key = self.card_of(who).map(|(account, c)| own_key(account, &c.card.uid));
        if let Some(own) = key.and_then(|key| self.photos.own.get_mut(&key)).filter(|own| own.failed > 0) {
            own.asked = None;
        }
        // (Said by what comes, or by its not coming.)
        let _ = self.fetch_card_photo(who);
    }

    /// The own picture of the contact `card` of `book` in `account`: in the card, or read from its
    /// server.
    pub(in crate::session::pim) fn own_photo<'a>(&'a self, account: &str, book: &str, card: &'a Card) -> Option<&'a Photo> {
        let read = || self.photos.own(account, &card.uid).filter(|_| !quatrelle_model::pim::is_local_book(book));
        card.photo.as_ref().or_else(|| read()?.photo.as_ref())
    }

    /// The picture the directory keeps for a contact's address, whether they have their own or not.
    pub fn card_directory_photo(&self, card: &Card) -> Option<&Photo> {
        self.photos.directorys(address(card))
    }

    /// Whether there's nothing (more) to ask for to show a contact's picture: theirs is here, or
    /// it was asked for, and the directory's too when they have none of their own.
    pub fn card_photo_known(&self, who: &str) -> bool {
        let Some((account, c)) = self.card_of(who) else { return true };
        self.photo_known(account, c, address(&c.card))
    }

    fn photo_known(&self, account: &str, c: &StoredCard, email: &str) -> bool {
        if c.card.photo.is_some() {
            return true;
        }
        if self.photos.to_ask(account, c) && self.account(account).is_some_and(keeps_pictures) {
            return false;
        }
        self.photos.own(account, &c.card.uid).is_some_and(|o| o.waiting || o.photo.is_some())
            || !self.directory_possible(email)
            || self.photos.directory_known(email)
    }

    /// Ask for a contact's picture: their own, by their item's id, of the account they're in; or
    /// the directory's, once they're known to have none.
    pub fn fetch_card_photo(&mut self, who: &str) -> CmdResult {
        let Some((account, c)) = self.card_of(who) else { return Err(self.no_contact(who)) };
        let email = address(&c.card).to_ascii_lowercase();
        if self.photo_known(account, c, &email) {
            return Ok(serde_json::json!({"known": true, "picture": self.card_photo(PersonRef { account, book: &c.book, card: &c.card }).is_some()}));
        }
        if self.photos.to_ask(account, c)
            && let Some(id) = item_id(c).map(str::to_string)
        {
            let (key, account, etag) = (own_key(account, &c.card.uid), account.to_string(), c.etag.clone());
            let own = self.photos.own.entry(key).or_default();
            // (The one it had shows until the answer.)
            own.asked = Some(etag);
            own.waiting = true;
            own.here = false;
            self.jobs.push(Job::FetchPhoto { account, email, contact: Some(id) });
            return Ok(serde_json::json!({"asked": true}));
        }
        self.fetch_directory_photo(None, &email)
    }

    /// The picture kept for an address: that of the contact who has it, or the directory's.
    pub fn person_photo(&self, email: &str) -> Option<&Photo> {
        self.card_at(email).and_then(|(account, c)| self.own_photo(account, &c.book, &c.card)).or_else(|| self.photos.directorys(email))
    }

    /// Whether a picture was asked for (and answered, or none to have): the window stops asking
    /// once it has.
    pub fn person_photo_known(&self, email: &str) -> bool {
        match self.card_at(email) {
            Some((account, c)) if item_id(c).is_some() || c.card.photo.is_some() => self.photo_known(account, c, email),
            _ => self.photos.directory_known(email),
        }
    }

    /// Whether some account is one that keeps pictures of people (Exchange, Microsoft 365).
    pub fn pictures_possible(&self) -> bool {
        self.accounts.iter().any(keeps_pictures)
    }

    /// Whether a picture of that address can be had: one their contact item carries (an Exchange
    /// address book's), or one the directory keeps for a colleague's address.
    pub fn photo_possible_for(&self, email: &str) -> bool {
        let email = email.trim();
        !email.is_empty()
            && self.pictures_possible()
            && (self.directory_possible(email) || self.card_at(email).is_some_and(|(account, c)| self.photos.to_ask(account, c)))
    }

    /// Whether a directory can know that address: it only knows its own people, so an outsider's
    /// isn't asked for.
    fn directory_possible(&self, email: &str) -> bool {
        self.photo_account(email).is_some()
    }

    /// The account whose directory has the people of that address's domain.
    fn photo_account(&self, email: &str) -> Option<&AccountState> {
        let (_, domain) = email.trim().rsplit_once('@').filter(|(_, d)| !d.is_empty())?;
        self.accounts.iter().find(|a| keeps_pictures(a) && a.config.email.rsplit_once('@').is_some_and(|(_, d)| d.eq_ignore_ascii_case(domain)))
    }

    /// Ask for the picture of whoever has that address, once: the contact's own first (Outlook's
    /// contacts keep one), then the directory's (Exchange, Microsoft 365). One there isn't, or a
    /// server that keeps none, is remembered as such.
    pub fn fetch_person_photo(&mut self, account: Option<&str>, email: &str) -> CmdResult {
        let email = email.trim().to_ascii_lowercase();
        if email.is_empty() || !email.contains('@') {
            return Err(CmdError::Params("an email address is needed".into()));
        }
        if self.person_photo_known(&email) {
            return Ok(serde_json::json!({"known": true, "picture": self.person_photo(&email).is_some()}));
        }
        let theirs = self
            .card_at(&email)
            .filter(|(a, c)| account.is_none_or(|wanted| wanted == *a) && self.photos.to_ask(a, c) && self.account(a).is_some_and(keeps_pictures))
            .map(|(account, c)| card_ref(account, &c.book, &c.card.uid));
        match theirs {
            Some(who) => self.fetch_card_photo(&who),
            None => self.fetch_directory_photo(account, &email),
        }
    }

    fn fetch_directory_photo(&mut self, account: Option<&str>, email: &str) -> CmdResult {
        let chosen = match account {
            Some(id) => self.account(id).filter(|a| keeps_pictures(a)),
            None => self.photo_account(email).or_else(|| self.accounts.iter().find(|a| keeps_pictures(a))),
        };
        let Some(account) = chosen.map(|a| a.config.id.clone()) else {
            return Err(CmdError::Disabled("no Exchange account to ask for pictures".into()));
        };
        self.photos.asked.insert(email.to_string());
        self.jobs.push(Job::FetchPhoto { account, email: email.to_string(), contact: None });
        Ok(serde_json::json!({"asked": true}))
    }

    /// The answer to a picture asked for: a contact's own (`contact`: their item's id), or the
    /// directory's for `email`.
    pub(crate) fn photo_came(&mut self, email: &str, contact: Option<&str>, photo: Option<Photo>, error: Option<&str>) {
        let failed = error.is_some_and(|e| !NO_PICTURE.iter().any(|none| e.contains(none)));
        let Some(id) = contact else {
            let email = email.trim().to_ascii_lowercase();
            self.photos.keep(Whose::Address(email.clone()), photo.as_ref());
            self.photos.directory.insert(email, photo);
            return;
        };
        // (Two accounts can read one address book: the same item is each one's.)
        let theirs: Vec<(String, String, String)> = self
            .pim
            .iter()
            .flat_map(|(a, p)| p.cards.iter().map(move |c| (a, c)))
            .filter(|(_, c)| item_id(c) == Some(id))
            .map(|(a, c)| (own_key(a, &c.card.uid), card_ref(a, &c.book, &c.card.uid), c.etag.clone()))
            .collect();
        for (key, who, etag) in theirs {
            // Changed here since it was asked for: not the picture any more.
            if self.photos.own.get(&key).is_some_and(|o| !o.waiting) {
                continue;
            }
            self.photos.keep(Whose::Contact(key.clone()), photo.as_ref());
            let before = self.photos.own.remove(&key).unwrap_or_default();
            let (asked, failed) = (before.asked.or(Some(etag)), if failed { before.failed.saturating_add(1) } else { 0 });
            self.photos.own.insert(key, Own { photo: photo.clone(), asked, waiting: false, here: false, failed });
            // None of their own: the directory's.
            if !self.card_photo_known(&who) {
                let _ = self.fetch_card_photo(&who);
            }
        }
    }

    /// The pictures of contacts who are no longer in the address books let go.
    pub(crate) fn forget_gone_photos(&mut self) {
        if self.photos.own.is_empty() {
            return;
        }
        let here: HashSet<String> = self.pim.iter().flat_map(|(a, p)| p.cards.iter().map(move |c| own_key(a, &c.card.uid))).collect();
        self.photos.own.retain(|key, _| here.contains(key));
        self.photos.let_go.retain(|key, _| here.contains(key));
        self.photos.order.retain(|(w, _)| if let Whose::Contact(key) = w { here.contains(key) } else { true });
        self.photos.held = self.photos.order.iter().map(|(_, bytes)| *bytes).fold(0, usize::saturating_add);
    }

    /// The picture an Exchange contact has on its server, when it isn't in the card and has been
    /// read: what the contact's form shows, to change or take away (never the directory's, which
    /// isn't the contact's to take away).
    pub fn contact_server_photo(&self, who: &str) -> Option<&Photo> {
        let (account, c) = self.card_of(who)?;
        if c.card.photo.is_some() || !self.pim.get(account).is_some_and(on_exchange) {
            return None;
        }
        self.own_photo(account, &c.book, &c.card)
    }
}
