// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a contact deleted or moved here while a sync is sending it, its account's other
//! book having one of the same uid. The answer is that contact's alone: the other one keeps its
//! item, its change to send, and is never deleted; and what the sync made on the server of a
//! contact no longer here goes too.

use super::sync::{both_books, kept, read, there};
use super::*;

/// What a sync says of the contacts it sent: each as it was here, and as the server has it now.
fn sent(pairs: &[(&StoredCard, &StoredCard)]) -> DavSync {
    let mut sync = DavSync::default();
    pairs.iter().for_each(|(was, now)| sync.card_stored(was, (*now).clone()));
    sync
}

/// `was` stored at `href` under `etag`.
fn stored_as(was: &StoredCard, href: &str, etag: &str) -> StoredCard {
    StoredCard { href: href.into(), etag: etag.into(), dirty: false, ..was.clone() }
}

fn to_delete(s: &Session, id: &str) -> Vec<(String, String)> {
    s.pim[id].deleted.iter().map(|t| (t.href.clone(), t.etag.clone())).collect()
}

/// Changes Ana's note in the book `n`: her card, to send.
fn noted(s: &mut Session, id: &str, n: &str) -> StoredCard {
    let who = named(s, &there(n).card.name);
    s.run("contact.update", &json!({"ref": who, "note": format!("Mine, {n}")})).unwrap();
    kept(s, id, n).clone()
}

fn delete(s: &mut Session, name: &str) {
    let who = named(s, name);
    s.run("contact.delete", &json!({"ref": who})).unwrap();
}

/// Both sent by one sync, one deleted before its answer: the deletion goes with the version just
/// stored, and the other is stored as itself.
#[test]
fn both_sent_and_one_deleted_meanwhile() {
    for (gone, stays) in [("a", "b"), ("b", "a")] {
        let (mut s, id) = both_books(&format!("way-both-{gone}"));
        let cards = [noted(&mut s, &id, "a"), noted(&mut s, &id, "b")];
        let now = [stored_as(&cards[0], &cards[0].href, "e2-a"), stored_as(&cards[1], &cards[1].href, "e2-b")];
        delete(&mut s, &there(gone).card.name);
        s.apply_dav(&id, &sent(&[(&cards[0], &now[0]), (&cards[1], &now[1])]));
        assert_eq!(to_delete(&s, &id), [(there(gone).href, format!("e2-{gone}"))], "{gone} deleted");
        assert_eq!(cards_of(&s, &id), [&now[usize::from(stays == "b")]], "{gone} deleted: the other as it was stored");
        done(s);
    }
}

fn cards_of<'a>(s: &'a Session, id: &str) -> Vec<&'a StoredCard> {
    s.pim[id].cards.iter().collect()
}

/// One sent, the other changed right after, the first deleted before the answer: the other still
/// has its own item and its change to send.
#[test]
fn one_sent_and_deleted_while_the_other_changes() {
    for (gone, stays) in [("a", "b"), ("b", "a")] {
        let (mut s, id) = both_books(&format!("way-one-{gone}"));
        let first = noted(&mut s, &id, gone);
        let other = noted(&mut s, &id, stays);
        delete(&mut s, &there(gone).card.name);
        s.apply_dav(&id, &sent(&[(&first, &stored_as(&first, &first.href, "e2"))]));
        assert_eq!(to_delete(&s, &id), [(there(gone).href, "e2".to_string())]);
        assert_eq!(cards_of(&s, &id), [&other]);
        assert!(s.pim[&id].card_bases.contains_key(&other.href), "how the server had it, still kept");
        done(s);
    }
}

/// A move on its way, the contact deleted before the answer: what the sync made in the new book
/// goes too, with the one it came from; the other contact of its uid isn't touched.
#[test]
fn one_moved_and_deleted_meanwhile_is_deleted_where_it_went() {
    let (mut s, id) = both_books("way-moved");
    let third = BookInfo { id: book(0, "c"), name: "Golf".into(), ..Default::default() };
    s.pim_mut(&id).books.push(third);
    let who = named(&mut s, "Ana of the contacts");
    s.run("contact.move", &json!({"ref": who, "book": book(0, "c")})).unwrap();
    let on_its_way = kept(&s, &id, "c").clone();
    let other = noted(&mut s, &id, "b");
    delete(&mut s, "Ana of the contacts");
    let made = stored_as(&on_its_way, &format!("{}{UID}.vcf", book(0, "c")), "e9");
    s.apply_dav(&id, &sent(&[(&on_its_way, &made)]));
    let mut going = to_delete(&s, &id);
    going.sort_unstable();
    assert_eq!(going, [(there("a").href, "e1".to_string()), (made.href.clone(), "e9".to_string())]);
    assert_eq!(cards_of(&s, &id), [&other]);
    // Read by a sync before they go: neither comes back.
    s.apply_dav(&id, &read(&s, &id, &[there("a"), there("b"), made]));
    assert_eq!(cards_of(&s, &id), [&other]);
    done(s);
}

/// Exchange gives a contact moved another item: deleted here meanwhile, it's that one that goes.
#[test]
fn a_contact_exchange_moved_is_deleted_by_its_new_item() {
    let (mut s, id) = exchange("way-exchange");
    s.run("contact.move", &json!({"uid": "C1", "book": "ews:book:F1"})).unwrap();
    let on_its_way = s.pim[&id].cards.iter().find(|c| c.card.uid == "C1").unwrap().clone();
    s.run("contact.delete", &json!({"uid": "C1"})).unwrap();
    s.apply_dav(&id, &sent(&[(&on_its_way, &stored_as(&on_its_way, "contact:C9", "k9"))]));
    assert!(to_delete(&s, &id).contains(&("contact:C9".to_string(), "k9".to_string())), "{:?}", to_delete(&s, &id));
    done(s);
}

/// Moved again before the answer to its first move, to the book that has the other: under a uid of
/// its own then, it's still the contact the answer is about. What that move made on the server
/// isn't left there.
#[test]
fn one_moved_twice_meanwhile_leaves_nothing_behind() {
    let (mut s, id) = both_books("way-twice");
    s.pim_mut(&id).books.push(BookInfo { id: book(0, "c"), name: "Golf".into(), ..Default::default() });
    for to in ["c", "a"] {
        let who = named(&mut s, "Ana of the clients");
        s.run("contact.move", &json!({"ref": who, "book": book(0, to)})).unwrap();
    }
    let mine = s.pim[&id].cards.iter().find(|c| c.dirty).unwrap().clone();
    assert!(mine.book == book(0, "a") && mine.card.uid != UID);
    // The answer to the first move, as it was sent.
    let first = StoredCard { book: book(0, "c"), card: Card { uid: UID.into(), ..mine.card.clone() }, ..mine.clone() };
    let made = stored_as(&first, &format!("{}{UID}.vcf", book(0, "c")), "e9");
    s.apply_dav(&id, &sent(&[(&first, &made)]));
    assert_eq!(kept_dirty(&s, &id), (made.href.clone(), book(0, "a")), "to move from where it is now");
    assert_eq!(to_delete(&s, &id), [(there("b").href, "e1".to_string())]);
    // Then made in its last book: the one between goes.
    let mine = s.pim[&id].cards.iter().find(|c| c.dirty).unwrap().clone();
    let last = stored_as(&mine, &format!("{}{}.vcf", book(0, "a"), mine.card.uid), "e10");
    s.apply_dav(&id, &sent(&[(&mine, &last)]));
    assert_eq!(to_delete(&s, &id), [(there("b").href, "e1".to_string()), (made.href, "e9".to_string())]);
    assert_eq!(cards_of(&s, &id).len(), 2);
    done(s);
}

fn kept_dirty(s: &Session, id: &str) -> (String, String) {
    s.pim[id].cards.iter().find(|c| c.dirty).map(|c| (c.href.clone(), c.book.clone())).unwrap()
}

/// Two never sent yet, one uid, a book each: the one deleted while the sync makes it is deleted
/// there, whichever the sync says first, and the other takes its own item.
#[test]
fn two_new_ones_and_one_deleted_meanwhile() {
    for (gone, stays) in [("a", "b"), ("b", "a")] {
        let (mut s, id) = both_books(&format!("way-new-{gone}"));
        for c in &mut s.pim_mut(&id).cards {
            (c.href, c.etag, c.dirty) = (String::new(), String::new(), true);
        }
        let cards = [kept(&s, &id, "a").clone(), kept(&s, &id, "b").clone()];
        let now = [stored_as(&cards[0], &there("a").href, "n-a"), stored_as(&cards[1], &there("b").href, "n-b")];
        delete(&mut s, &there(gone).card.name);
        s.apply_dav(&id, &sent(&[(&cards[0], &now[0]), (&cards[1], &now[1])]));
        assert_eq!(to_delete(&s, &id), [(there(gone).href, format!("n-{gone}"))], "{gone} deleted");
        assert_eq!(cards_of(&s, &id), [&now[usize::from(stays == "b")]]);
        done(s);
    }
}

/// Moved to another account while its change was being sent: what waits to be deleted once the copy
/// is made there is the version just stored.
#[test]
fn one_moved_to_another_account_meanwhile_goes_with_the_version_stored() {
    let (mut s, id) = both_books("way-out");
    let other = s.accounts.iter().map(|a| a.config.id.clone()).find(|a| *a != id).unwrap();
    let first = noted(&mut s, &id, "a");
    let who = named(&mut s, "Ana of the contacts");
    s.run("contact.move", &json!({"ref": who, "account": other, "book": book(1, "a")})).unwrap();
    s.apply_dav(&id, &sent(&[(&first, &stored_as(&first, &first.href, "e2"))]));
    let waiting: Vec<(&str, &str)> = s.pim[&id].moves_out.iter().map(|m| (m.was.href.as_str(), m.was.etag.as_str())).collect();
    assert_eq!(waiting, [(first.href.as_str(), "e2")]);
    assert_eq!(cards_of(&s, &id), [&there("b")]);
    done(s);
}

/// One changed where it is and deleted before the answer, the other never sent yet: the answer isn't
/// that one's, which is still to be made.
#[test]
fn one_sent_and_deleted_while_the_other_is_new() {
    let (mut s, id) = both_books("way-beside-new");
    let first = noted(&mut s, &id, "a");
    for c in s.pim_mut(&id).cards.iter_mut().filter(|c| c.book == book(0, "b")) {
        (c.href, c.etag, c.dirty) = (String::new(), String::new(), true);
    }
    let other = kept(&s, &id, "b").clone();
    delete(&mut s, "Ana of the contacts");
    s.apply_dav(&id, &sent(&[(&first, &stored_as(&first, &first.href, "e2"))]));
    assert_eq!(cards_of(&s, &id), [&other]);
    assert_eq!(to_delete(&s, &id), [(there("a").href, "e2".to_string())]);
    done(s);
}

/// One whose change the server's copy won over, deleted before that's known: the other's change
/// still goes.
#[test]
fn one_set_aside_and_deleted_leaves_the_others_change() {
    let (mut s, id) = both_books("way-aside");
    noted(&mut s, &id, "a");
    let other = noted(&mut s, &id, "b");
    delete(&mut s, "Ana of the contacts");
    let mut theirs = there("a");
    theirs.etag = "e2".into();
    let mut sync = DavSync { kept: vec![there("b").href], ..read(&s, &id, &[theirs]) };
    sync.cards_set_aside = vec![(book(0, "a"), UID.into())];
    s.apply_dav(&id, &sync);
    assert_eq!(cards_of(&s, &id), [&other]);
    done(s);
}

/// One never sent, on its way, moved to the book that has the other: what the sync makes of it
/// under its first uid is deleted, and it's made in its new book under its own.
#[test]
fn a_new_one_moved_beside_the_other_meanwhile_is_made_once() {
    let (mut s, id) = both_books("way-new-moved");
    for c in s.pim_mut(&id).cards.iter_mut().filter(|c| c.book == book(0, "a")) {
        (c.href, c.etag, c.dirty) = (String::new(), String::new(), true);
    }
    let on_its_way = kept(&s, &id, "a").clone();
    let who = named(&mut s, "Ana of the contacts");
    s.run("contact.move", &json!({"ref": who, "book": book(0, "b")})).unwrap();
    let mine = s.pim[&id].cards.iter().find(|c| c.dirty).unwrap().clone();
    s.apply_dav(&id, &sent(&[(&on_its_way, &stored_as(&on_its_way, &there("a").href, "n1"))]));
    assert_eq!(to_delete(&s, &id), [(there("a").href, "n1".to_string())]);
    assert_eq!(cards_of(&s, &id).into_iter().find(|c| c.dirty), Some(&mine));
    assert!(cards_of(&s, &id).contains(&&there("b")));
    done(s);
}
