// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: one uid in two address books of an account, as a server allows (a card's UID is
//! its own in its address book alone, RFC 6352 §5.1). Both are kept through the syncs, and each is
//! sent, moved and deleted as itself.

use super::*;

/// The first account of [`twins`] alone, its server having Ana in both its books: read.
pub(super) fn both_books(name: &str) -> (Session, String) {
    let (mut s, [id, other]) = twins(name);
    s.pim_mut(&other).cards.clear();
    s.apply_dav(&id, &read(&s, &id, &[there("a"), there("b")]));
    s.take_jobs();
    (s, id)
}

/// Ana as the server has her in the book `n`.
pub(super) fn there(n: &str) -> StoredCard {
    stored(0, n, UID, if n == "a" { "Ana of the contacts" } else { "Ana of the clients" })
}

/// Both books read, with these cards.
pub(super) fn read(s: &Session, id: &str, cards: &[StoredCard]) -> DavSync {
    DavSync {
        carddav_home: Some(HOMES[0].into()),
        books: Some(s.pim[id].books.clone()),
        synced_books: vec![book(0, "a"), book(0, "b")],
        cards: cards.to_vec(),
        ..Default::default()
    }
}

pub(super) fn kept<'a>(s: &'a Session, id: &str, n: &str) -> &'a StoredCard {
    let all: Vec<&StoredCard> = cards(s, id).iter().filter(|c| c.book == book(0, n)).collect();
    assert_eq!(all.len(), 1, "in {n}: {:?}", cards(s, id));
    all[0]
}

/// Each stays in its book: the last one read took the other's place, which was no longer shown.
#[test]
fn a_uid_in_two_books_of_an_account_is_two_contacts() {
    let (mut s, id) = both_books("two-books");
    assert_eq!((kept(&s, &id, "a"), kept(&s, &id, "b")), (&there("a"), &there("b")));
    // Changed on the server in one, unchanged in the other.
    let mut newer = there("a");
    (newer.etag, newer.card.note) = ("e2".into(), "Theirs".into());
    let sync = DavSync { kept: vec![there("b").href], ..read(&s, &id, std::slice::from_ref(&newer)) };
    s.apply_dav(&id, &sync);
    assert_eq!((kept(&s, &id, "a"), kept(&s, &id, "b")), (&newer, &there("b")));
    // Gone from one: gone from that one.
    let sync = DavSync { kept: vec![there("b").href], ..read(&s, &id, &[]) };
    s.apply_dav(&id, &sync);
    assert_eq!(cards(&s, &id), [there("b")]);
    // Moved there by another program: once, where it is now.
    s.apply_dav(&id, &read(&s, &id, &[there("a")]));
    assert_eq!(cards(&s, &id), [there("a")]);
    done(s);
}

/// Changed in one book, sent, deleted: the other's item is never written, nor deleted.
#[test]
fn one_of_two_books_contacts_is_sent_and_deleted_alone() {
    for n in ["a", "b"] {
        let other = if n == "a" { "b" } else { "a" };
        let (mut s, id) = both_books(&format!("two-books-sent-{n}"));
        let who = named(&mut s, &there(n).card.name);
        s.run("contact.flag", &json!({"ref": who, "due": "today"})).unwrap();
        s.run("contact.update", &json!({"ref": who, "note": "Mine"})).unwrap();
        assert!(kept(&s, &id, n).dirty && kept(&s, &id, other) == &there(other));
        let mut sent = kept(&s, &id, n).clone();
        (sent.etag, sent.dirty) = ("e2".into(), false);
        s.apply_dav(&id, &DavSync { pushed_cards: vec![sent.clone()], ..Default::default() });
        assert_eq!((kept(&s, &id, n), kept(&s, &id, other)), (&sent, &there(other)));
        let who = named(&mut s, &there(n).card.name);
        let theirs = named(&mut s, &there(other).card.name);
        assert!(s.contact_flag(&who).is_some() && s.contact_flag(&theirs).is_none(), "flagged alone");
        s.run("contact.delete", &json!({"ref": who})).unwrap();
        assert_eq!(cards(&s, &id), [there(other)]);
        assert_eq!(s.pim[&id].deleted.iter().map(|t| t.href.as_str()).collect::<Vec<_>>(), [sent.href.as_str()]);
        assert!(s.contact_flag(&theirs).is_none());
        done(s);
    }
}

/// Moved to the book that has the other: under a uid of its own, or it would be stored over the
/// one there.
#[test]
fn a_contact_moved_beside_the_other_doesnt_take_its_place() {
    let (mut s, id) = both_books("two-books-moved");
    let who = named(&mut s, "Ana of the contacts");
    let moved = s.run("contact.move", &json!({"ref": who, "book": book(0, "b")})).unwrap();
    assert_ne!(moved["uid"], UID);
    let all = cards(&s, &id);
    assert!(all.len() == 2 && all.iter().all(|c| c.book == book(0, "b")) && all.contains(&there("b")), "{all:?}");
    let mine = all.iter().find(|c| c.dirty).unwrap().clone();
    assert_eq!((mine.href.as_str(), mine.card.uid.as_str()), (there("a").href.as_str(), moved["uid"].as_str().unwrap()));
    // Made there by the sync, which read the old one before it went: it goes, the other stays.
    let made = StoredCard { href: format!("{}{}.vcf", book(0, "b"), mine.card.uid), etag: "e9".into(), dirty: false, ..mine };
    let from = [(made.href.clone(), there("a").href)].into();
    let sync = DavSync { pushed_cards: vec![made.clone()], cards_from: from, ..read(&s, &id, &[there("a"), there("b"), made.clone()]) };
    s.apply_dav(&id, &sync);
    let mut all = cards(&s, &id).to_vec();
    all.sort_by_key(|c| c.href != made.href);
    assert_eq!(all, [made, there("b")]);
    assert_eq!(s.pim[&id].deleted.iter().map(|t| t.href.clone()).collect::<Vec<_>>(), [there("a").href]);
    done(s);
}

/// Both changed here, the server's copy of one winning over: the other's change still goes.
#[test]
fn a_change_the_server_won_over_leaves_the_others_to_send() {
    let (mut s, id) = both_books("two-books-aside");
    for n in ["a", "b"] {
        let who = named(&mut s, &there(n).card.name);
        s.run("contact.update", &json!({"ref": who, "note": "Mine"})).unwrap();
    }
    let mut theirs = there("a");
    (theirs.etag, theirs.card.note) = ("e2".into(), "Theirs".into());
    let sync = DavSync {
        cards_set_aside: vec![(book(0, "a"), UID.into())],
        kept: vec![there("b").href],
        errors: vec!["Ana of the clients: 503".into()],
        ..read(&s, &id, std::slice::from_ref(&theirs))
    };
    s.apply_dav(&id, &sync);
    assert_eq!(kept(&s, &id, "a"), &theirs);
    assert!(kept(&s, &id, "b").dirty && kept(&s, &id, "b").card.note == "Mine", "{:?}", kept(&s, &id, "b"));
    done(s);
}

/// A book deleted here that its server kept comes back with what was changed in it, and the other
/// book's contact stays.
#[test]
fn a_book_put_back_leaves_the_other_books_contact() {
    let (mut s, id) = both_books("two-books-back");
    let who = named(&mut s, "Ana of the clients");
    s.run("contact.update", &json!({"ref": who, "note": "Mine"})).unwrap();
    s.run("contact.flag", &json!({"ref": who, "due": "today"})).unwrap();
    s.run("book.delete", &json!({"account": id, "book": book(0, "b")})).unwrap();
    assert_eq!(cards(&s, &id), [there("a")]);
    let refused = BookChange::Delete { book: book(0, "b") };
    s.apply_dav(&id, &DavSync { book_changes_refused: vec![refused], ..Default::default() });
    assert_eq!(kept(&s, &id, "a"), &there("a"));
    assert_eq!(kept(&s, &id, "b").card.note, "Mine");
    let theirs = named(&mut s, "Ana of the contacts");
    assert!(s.contact_flag(&who).is_some() && s.contact_flag(&theirs).is_none());
    done(s);
}

/// Deleted here, changed on the server since: it's kept there, comes back here as it is there, and
/// that is said by its name. The other of its uid isn't touched.
#[test]
fn one_deleted_here_and_changed_there_is_back_and_said() {
    use quatrelle_model::pim::notices::warnings::Said;
    let (mut s, id) = both_books("kept-there");
    let who = named(&mut s, "Ana of the contacts");
    s.run("contact.delete", &json!({"ref": who})).unwrap();
    assert_eq!(cards(&s, &id), [there("b")]);
    let waits = s.pim[&id].deleted[0].clone();
    assert_eq!((waits.href.as_str(), waits.card), (there("a").href.as_str(), Some(quatrelle_model::pim::books::card_print(&there("a").card))));
    let mut newer = there("a");
    (newer.etag, newer.card.note) = ("e2".into(), "Theirs".into());
    let mut sync = DavSync { deleted: vec![waits.href], ..read(&s, &id, &[newer.clone(), there("b")]) };
    sync.warn(Said::KeptThere, "Ana of the contacts", "", "");
    s.apply_dav(&id, &sync);
    assert_eq!((kept(&s, &id, "a"), kept(&s, &id, "b")), (&newer, &there("b")));
    assert!(s.pim[&id].deleted.is_empty(), "not asked again");
    let said: Vec<String> = s.notices.iter().map(|n| n.text.clone()).collect();
    assert!(said.iter().any(|t| t.starts_with("Ana of the contacts: deleted here, but changed on the server since")), "{said:?}");
    done(s);
}
