// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Which contact is meant. A card's uid is its own in its address book alone (RFC 6352 §5.1): an
//! address book copied from one server to another, by a `.vcf` file or by its owner's move, has
//! the same contacts under the same uids, and so can two books of one account. What names one
//! contact, and no other, is its reference ([`card_ref`]): its account, its book and its uid in
//! one text. The window names contacts so, and `contact.list` gives it as `ref`.
//!
//! Every command and look-up that takes a contact's uid takes its reference as well. A uid alone
//! is enough while one contact has it; two having it, nothing is guessed: nothing is found, and
//! what's refused says where they are ([`Session::no_contact`]).
//!
//! What is hostile here: a uid, which whoever wrote the card chose. One made to read as another
//! contact's reference is never taken for it: what begins as a reference is one, and names what is
//! at that place or nobody; that card itself goes by its own reference.

use quatrelle_model::mailto::percent_decode_bytes;
use quatrelle_model::pim::plain_name;

use super::*;

/// What a contact's reference begins with.
const REF: &str = "quatrelle-card:";
/// What's said of a uid that several contacts have, before where they are.
pub const SEVERAL_CONTACTS: &str = "several contacts go by this identifier, name the one meant by its ref, as contact.list gives it";
/// The most places said of a uid several contacts have.
const PLACES: usize = 10;

/// The reference of the card `uid` of the address book `book` of `account`: the account and the
/// book percent-encoded, then the uid as it is.
pub(crate) fn card_ref(account: &str, book: &str, uid: &str) -> String {
    let mut out =
        String::with_capacity(REF.len().saturating_add(account.len()).saturating_add(book.len()).saturating_add(uid.len()).saturating_add(32));
    out.push_str(REF);
    for part in [account, book] {
        for b in part.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'@') {
                out.push(char::from(b));
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out.push('/');
    }
    out.push_str(uid);
    out
}

/// A contact as a command names it.
enum Name<'a> {
    /// By its uid alone.
    Uid(&'a str),
    /// By its reference: its account, its book, its uid.
    Place(String, String, &'a str),
    /// By what begins as a reference and isn't one.
    Nothing,
}

impl<'a> Name<'a> {
    fn of(who: &'a str) -> Name<'a> {
        let Some(rest) = who.strip_prefix(REF) else { return Name::Uid(who) };
        let mut parts = rest.splitn(3, '/');
        let mut decoded = || String::from_utf8(percent_decode_bytes(parts.next()?)).ok();
        let (account, book) = (decoded(), decoded());
        match (account, book, parts.next()) {
            (Some(account), Some(book), Some(uid)) => Name::Place(account, book, uid),
            _ => Name::Nothing,
        }
    }

    fn uid(&self) -> &'a str {
        match self {
            Name::Uid(uid) | Name::Place(_, _, uid) => uid,
            Name::Nothing => "",
        }
    }

    /// Whether `account` can have it.
    fn in_account(&self, account: &str) -> bool {
        match self {
            Name::Uid(_) => true,
            Name::Place(a, _, _) => a == account,
            Name::Nothing => false,
        }
    }

    /// Whether it's `c`, a card of an account it can be in.
    fn is(&self, c: &StoredCard) -> bool {
        match self {
            Name::Uid(uid) => c.card.uid == *uid,
            Name::Place(_, book, uid) => c.card.uid == *uid && c.book == *book,
            Name::Nothing => false,
        }
    }
}

/// The account a contact's reference names.
pub(crate) fn account_of_ref(who: &str) -> Option<String> {
    if let Name::Place(account, _, _) = Name::of(who) { Some(account) } else { None }
}

/// The uid of the contact named by its uid or its reference.
pub(super) fn uid_of(who: &str) -> &str {
    Name::of(who).uid()
}

/// The refusal of `who`, which names nobody here (any more): its uid said, not where it was.
pub(super) fn nobody(who: &str) -> CmdError {
    CmdError::Params(format!("no contact `{}`", said(who)))
}

/// `who` as it's said: a reference by its uid.
pub(super) fn said(who: &str) -> &str {
    if let Name::Place(_, _, uid) = Name::of(who) { uid } else { who }
}

impl PersonRef<'_> {
    /// What names them, and nobody else ([`card_ref`]).
    pub fn who(&self) -> String {
        card_ref(self.account, self.book, &self.card.uid)
    }
}

impl Person {
    /// Someone in an address book, copied.
    pub(super) fn at(account: &str, c: &StoredCard) -> Person {
        Person { who: card_ref(account, &c.book, &c.card.uid), account: account.to_string(), book: c.book.clone(), card: c.card.clone() }
    }

    /// Them, as what looks at someone where they are takes them.
    pub fn there(&self) -> PersonRef<'_> {
        PersonRef { account: &self.account, book: &self.book, card: &self.card }
    }
}

impl Session {
    /// The contacts `who` names, among those `of` takes, each with its account and its place
    /// there: one at most by a reference (the first, were its book to have that uid twice: a server
    /// allows it once, and one that can't be told from it must still be deleted); by a uid, all
    /// those that have it, two at most when `two` are enough to tell.
    fn named<'a>(&'a self, who: &str, of: impl Fn(&str, &StoredCard) -> bool, two: bool) -> Vec<(&'a str, usize, &'a StoredCard)> {
        let name = Name::of(who);
        let mut out = Vec::new();
        // An account kept from agents is, for them, as if it weren't there.
        for (a, p) in self.pim.iter().filter(|(a, _)| name.in_account(a) && !(self.for_agent() && !self.agent_sees(a))) {
            for (i, c) in p.cards.iter().enumerate().filter(|(_, c)| name.is(c)).filter(|(_, c)| of(a, c)) {
                out.push((a.as_str(), i, c));
                if matches!(name, Name::Place(..)) || two && out.len() > 1 {
                    return out;
                }
            }
        }
        out
    }

    /// The contact `who` names, by a uid it alone has or by its reference: its account, and its
    /// place among that account's cards.
    pub(in crate::session::pim) fn card_place(&self, who: &str) -> Option<(String, usize)> {
        match self.named(who, |_, _| true, true).as_slice() {
            [(a, i, _)] => Some((a.to_string(), *i)),
            _ => None,
        }
    }

    /// The card of the contact `who` names ([`Session::card_place`]), and its account.
    pub(in crate::session::pim) fn stored_card(&self, who: &str) -> Option<(&str, &StoredCard)> {
        self.stored_card_of(who, |_, _| true)
    }

    /// [`Session::stored_card`], among those `of` takes alone.
    pub(super) fn stored_card_of(&self, who: &str, of: impl Fn(&str, &StoredCard) -> bool) -> Option<(&str, &StoredCard)> {
        match self.named(who, of, true).as_slice() {
            [(a, _, c)] => Some((*a, *c)),
            _ => None,
        }
    }

    /// Someone in the address books, by their card's uid or their reference, where they are:
    /// nothing copied. `None` too for a uid that two contacts have ([`Session::no_contact`]).
    pub fn person_ref(&self, who: &str) -> Option<PersonRef<'_>> {
        self.stored_card(who).map(|(account, c)| PersonRef { account, book: &c.book, card: &c.card })
    }

    /// A copy of someone in the address books, by their card's uid or their reference, to change or
    /// to keep ([`Session::person_ref`] to look at them).
    pub fn find_person(&self, who: &str) -> Option<Person> {
        let (account, c) = self.stored_card(who)?;
        self.person_copies.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some(Person::at(account, c))
    }

    /// The reference of the contact a uid, or a reference, names.
    pub fn contact_ref(&self, who: &str) -> Option<String> {
        self.person_ref(who).map(|p| p.who())
    }

    /// Whether `who` is a uid several contacts have: which is meant can't be told.
    pub(crate) fn names_several(&self, who: &str) -> bool {
        self.named(who, |_, _| true, true).len() > 1
    }

    /// The first of `whos` that is a uid several contacts have.
    pub(crate) fn several_named<'a>(&self, whos: &'a [String]) -> Option<&'a str> {
        let uids: HashSet<&str> = whos.iter().map(String::as_str).filter(|w| matches!(Name::of(w), Name::Uid(_))).collect();
        let mut once = HashSet::new();
        let mut several = HashSet::new();
        for uid in self.pim.values().flat_map(|p| &p.cards).map(|c| c.card.uid.as_str()).filter(|uid| uids.contains(uid)) {
            if !once.insert(uid) {
                several.insert(uid);
            }
        }
        whos.iter().map(String::as_str).find(|w| several.contains(w))
    }

    /// Why nobody was found by `who`: no contact has it, or several do, each said where it is.
    pub(crate) fn no_contact(&self, who: &str) -> CmdError {
        let mut there = self.named(who, |_, _| true, false);
        if there.len() < 2 {
            return nobody(who);
        }
        let rank = |account: &str| self.accounts.iter().position(|a| a.config.id == account).unwrap_or(usize::MAX);
        there.sort_by(|(a, i, _), (b, j, _)| (rank(a), a, i).cmp(&(rank(b), b, j)));
        let places: Vec<String> = there
            .iter()
            .take(PLACES)
            .map(|(account, _, c)| {
                let whose = self.account(account).map(|a| a.config.email.as_str()).filter(|e| !e.is_empty()).unwrap_or(account);
                let book = self.pim.get(*account).and_then(|p| p.books.iter().find(|b| b.id == c.book)).map(|b| plain_name(&b.name));
                match book.filter(|b| !b.is_empty()) {
                    Some(book) => format!("{book} ({whose})"),
                    None => whose.to_string(),
                }
            })
            .collect();
        CmdError::Params(format!("{SEVERAL_CONTACTS}: {}", places.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_says_where_and_who_whatever_they_hold() {
        for (account, book, uid) in [
            ("work", "https://dav.studio.example/card/ana/a/", "ana-1"),
            ("a/b%2F", "", "u/1/%41"),
            ("é", "\u{1f}/\n", ""),
            ("work", "local", "quatrelle-card:work/local/ana-1"),
        ] {
            let who = card_ref(account, book, uid);
            let Name::Place(a, b, u) = Name::of(&who) else { panic!("{who}") };
            assert_eq!((a.as_str(), b.as_str(), u), (account, book, uid), "{who}");
            assert_eq!((account_of_ref(&who).as_deref(), uid_of(&who)), (Some(account), uid));
        }
        assert!(matches!(Name::of("ana-1"), Name::Uid("ana-1")));
        for odd in ["quatrelle-card:", "quatrelle-card:work", "quatrelle-card:work/local", "quatrelle-card:%FF/local/ana-1"] {
            assert!(matches!(Name::of(odd), Name::Nothing), "{odd}");
        }
    }
}
