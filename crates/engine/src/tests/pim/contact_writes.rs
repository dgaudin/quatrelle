// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a contact changed or moved where its server keeps it. How the server had it is
//! kept until it's sent (Exchange is sent only what changed); a move between the account's own
//! books keeps its item, and a sync answering late never takes the move back; an Exchange contact
//! never leaves for somewhere it would be made again; a contact group on Exchange isn't changed
//! here; on CardDAV the old copy of a moved card goes only once the new one is made.

use quatrelle_model::pim::{BookInfo, DavSync, StoredCard};
use quatrelle_model::vcard::Card;

use super::*;

mod groups;
mod photos;

/// An on-premises Exchange account with its Contacts and another book, each holding a contact
/// kept on the server, and a contact group.
fn exchange(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let p = s.pim_mut(&id);
    p.books = vec![
        BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() },
        BookInfo { id: "ews:book:F1".into(), name: "Clients".into(), ..Default::default() },
    ];
    for (book, uid, name) in [("ews:contacts", "C1", "Zoe Park"), ("ews:book:F1", "C2", "Ana Lima")] {
        let card = Card { uid: uid.into(), name: name.into(), ..Default::default() };
        p.cards.push(StoredCard { book: book.into(), href: format!("contact:{uid}"), etag: "k".into(), card, dirty: false });
    }
    let team = Card { uid: "G1".into(), name: "Team".into(), extra: vec!["KIND:group".into()], ..Default::default() };
    p.cards.push(StoredCard { book: "ews:contacts".into(), href: "contact:G1".into(), etag: "k".into(), card: team, dirty: false });
    (s, id)
}

fn card<'a>(s: &'a Session, id: &str, uid: &str) -> &'a StoredCard {
    s.pim[id].cards.iter().find(|c| c.card.uid == uid).unwrap()
}

/// What the server had is kept from the first change, not the next; once the sync has sent it,
/// it goes.
#[test]
fn a_contact_changed_keeps_how_its_server_had_it_until_sent() {
    let (mut s, id) = exchange("contact-base");
    let before = card(&s, &id, "C1").card.clone();
    s.run("contact.categorize", &json!({"uid": "C1", "category": "Golf"})).unwrap();
    s.run("contact.private", &json!({"uid": "C1"})).unwrap();
    let base = s.pim[&id].card_bases.get("contact:C1").expect("kept").clone();
    assert_eq!((base.book.as_str(), &base.card), ("ews:contacts", &before), "as the server had it, before either change");
    let sent = card(&s, &id, "C1").clone();
    s.apply_dav(&id, &DavSync { carddav_home: Some("ews".into()), pushed_cards: vec![StoredCard { dirty: false, ..sent }], ..Default::default() });
    assert!(!card(&s, &id, "C1").dirty && s.pim[&id].card_bases.is_empty(), "sent: nothing more kept");
    // Deleted: what's kept of it goes too.
    s.run("contact.private", &json!({"uid": "C2"})).unwrap();
    s.run("contact.delete", &json!({"uid": "C2"})).unwrap();
    assert!(s.pim[&id].card_bases.is_empty());
    done(s);
}

/// An Exchange contact's picture, which its card doesn't have (it's read by the address): set, or
/// taken away without having been read, it's a change to send; another field changed, it isn't.
/// Set, it stays in the card while the server has the item as sent, and is the address's at once.
#[test]
fn an_exchange_contacts_picture_is_sent_only_when_changed() {
    let (mut s, id) = exchange("contact-picture-exchange");
    s.pim_mut(&id).carddav_home = Some("ews".into());
    s.run("contact.update", &json!({"uid": "C1", "emails": ["zoe@park.example"]})).unwrap();
    let base = |s: &Session| s.pim[&id].card_bases.get("contact:C1").map(|b| b.card.photo.clone());
    assert_eq!((base(&s), card(&s, &id, "C1").card.photo.clone()), (Some(None), None), "nothing said of a picture");
    s.run("contact.update", &json!({"uid": "C1", "photo": ""})).unwrap();
    assert!(base(&s).flatten().is_some() && card(&s, &id, "C1").card.photo.is_none(), "taken away: unlike what the server may have");

    let uri = format!("data:image/png;base64,{}", quatrelle_model::vcard::base64_encode(b"\x89PNG\r\n\x1a\n-picture"));
    s.run("contact.update", &json!({"uid": "C1", "photo": uri})).unwrap();
    let set = card(&s, &id, "C1").card.photo.clone();
    assert!(set.is_some() && s.person_photo("zoe@park.example") == set.as_ref(), "shown at once");
    let sent = StoredCard { etag: "k2".into(), dirty: false, ..card(&s, &id, "C1").clone() };
    let read = StoredCard { card: Card { photo: None, note: "As the server writes it".into(), ..sent.card.clone() }, ..sent.clone() };
    let sync = |etag: &str, pushed: Vec<StoredCard>| DavSync {
        carddav_home: Some("ews".into()),
        pushed_cards: pushed,
        books: Some(vec![BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() }]),
        synced_books: vec!["ews:contacts".into()],
        cards: vec![StoredCard { etag: etag.into(), ..read.clone() }],
        ..Default::default()
    };
    s.apply_dav(&id, &sync("k2", vec![sent]));
    let after = card(&s, &id, "C1");
    assert_eq!((after.dirty, after.card.photo.clone(), after.card.note.as_str()), (false, set, "As the server writes it"), "kept");
    // Changed on the server since: its picture may be another, read again by the address.
    s.apply_dav(&id, &sync("k3", Vec::new()));
    assert!(card(&s, &id, "C1").card.photo.is_none());
    done(s);
}

/// Moved between the account's books: the same contact with its item, to move at the next sync;
/// a sync that was on its way with an earlier change doesn't take it back.
#[test]
fn a_contact_moved_on_exchange_keeps_its_item() {
    let (mut s, id) = exchange("contact-move-in-place");
    s.run("contact.categorize", &json!({"uid": "C1", "category": "Golf"})).unwrap();
    // The sync sending that change starts; the contact is moved meanwhile.
    let on_its_way = card(&s, &id, "C1").clone();
    s.run("contact.move", &json!({"uid": "C1", "book": "ews:book:F1"})).unwrap();
    let moved = card(&s, &id, "C1");
    assert_eq!((moved.href.as_str(), moved.book.as_str(), moved.dirty), ("contact:C1", "ews:book:F1", true));
    assert!(s.pim[&id].deleted.is_empty(), "nothing deleted: the item moves");
    assert_eq!(s.pim[&id].card_bases["contact:C1"].book, "ews:contacts", "where the server has it");
    // That sync answers: the change made, in the Contacts still.
    s.apply_dav(
        &id,
        &DavSync { carddav_home: Some("ews".into()), pushed_cards: vec![StoredCard { dirty: false, ..on_its_way }], ..Default::default() },
    );
    let after = card(&s, &id, "C1");
    assert_eq!((after.book.as_str(), after.dirty), ("ews:book:F1", true), "the move still to make");
    assert_eq!(s.pim[&id].card_bases["contact:C1"].book, "ews:contacts");
    // The next one moved it: under the item Exchange gave it there.
    let moved = StoredCard { href: "contact:C9".into(), dirty: false, ..card(&s, &id, "C1").clone() };
    let from = [("contact:C9".to_string(), "contact:C1".to_string())].into();
    s.apply_dav(&id, &DavSync { carddav_home: Some("ews".into()), pushed_cards: vec![moved], cards_from: from, ..Default::default() });
    let done_move = card(&s, &id, "C1");
    assert_eq!((done_move.href.as_str(), done_move.book.as_str(), done_move.dirty), ("contact:C9", "ews:book:F1", false));
    assert!(s.pim[&id].card_bases.is_empty() && s.pim[&id].deleted.is_empty());
    done(s);
}

/// An Exchange contact isn't made again elsewhere (another account, a book kept here); a contact
/// group is moved but not changed.
#[test]
fn an_exchange_contact_never_leaves_to_be_made_again() {
    let (mut s, id) = exchange("contact-stays");
    s.pim_mut(&id).books.push(BookInfo { id: "local:L1".into(), name: "Here".into(), ..Default::default() });
    let other = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    s.pim_mut(&other).books.push(BookInfo { id: quatrelle_model::pim::LOCAL.into(), name: "Contacts".into(), ..Default::default() });
    for (account, book) in [(id.as_str(), "local:L1"), (other.as_str(), quatrelle_model::pim::LOCAL)] {
        let e = s.run("contact.move", &json!({"uid": "C1", "account": account, "book": book})).unwrap_err();
        assert!(e.to_string().contains("would be lost"), "{book}: {e}");
    }
    assert_eq!((card(&s, &id, "C1").book.as_str(), s.pim[&id].deleted.len()), ("ews:contacts", 0));
    for (cmd, params) in [
        ("contact.private", json!({"uid": "G1"})),
        ("contact.categorize", json!({"uid": "G1", "category": "Golf"})),
        ("contact.flag", json!({"uid": "G1", "due": "today"})),
        ("contact.update", json!({"uid": "G1", "name": "Team 2"})),
    ] {
        let e = s.run(cmd, &params).unwrap_err();
        assert!(e.to_string().contains("contact group"), "{cmd}: {e}");
    }
    assert!(!card(&s, &id, "G1").dirty && s.card_change_refused("G1").is_some());
    s.run("contact.move", &json!({"uid": "G1", "book": "ews:book:F1"})).unwrap();
    assert_eq!(card(&s, &id, "G1").book, "ews:book:F1", "moved as it is");
    done(s);
}

/// CardDAV: a card moved is made in its new book first; the copy in the old one is deleted only
/// once the server has the new one (it has no Deleted Items to take it back from).
#[test]
fn a_card_moved_on_carddav_is_deleted_where_it_was_only_once_made() {
    let mut s = Session::open(Some(temp("card-move-dav")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let (a, b) = ("https://dav.studio.example/card/zoe/a/", "https://dav.studio.example/card/zoe/b/");
    let p = s.pim_mut(&id);
    p.carddav_home = Some("https://dav.studio.example/card/zoe/".into());
    p.books =
        vec![BookInfo { id: a.into(), name: "A".into(), ..Default::default() }, BookInfo { id: b.into(), name: "B".into(), ..Default::default() }];
    let ana = Card { uid: "ana".into(), name: "Ana".into(), ..Default::default() };
    p.cards.push(StoredCard { book: a.into(), href: format!("{a}ana.vcf"), etag: "e1".into(), card: ana, dirty: false });
    s.run("contact.move", &json!({"uid": "ana", "book": b})).unwrap();
    assert!(s.pim[&id].deleted.is_empty(), "not deleted before it's made");
    // A sync where the card couldn't be made: still nothing deleted.
    s.apply_dav(
        &id,
        &DavSync { carddav_home: Some("https://dav.studio.example/card/zoe/".into()), errors: vec!["b: 507".into()], ..Default::default() },
    );
    assert!(s.pim[&id].deleted.is_empty() && card(&s, &id, "ana").dirty);
    // Made in B: the copy in A goes at the next sync.
    let made = StoredCard { href: format!("{b}ana.vcf"), etag: "e2".into(), dirty: false, ..card(&s, &id, "ana").clone() };
    let from = [(made.href.clone(), format!("{a}ana.vcf"))].into();
    let home = Some("https://dav.studio.example/card/zoe/".into());
    s.apply_dav(&id, &DavSync { carddav_home: home, pushed_cards: vec![made], cards_from: from, ..Default::default() });
    let p = &s.pim[&id];
    assert_eq!(p.deleted.iter().map(|t| (t.href.as_str(), t.etag.as_str())).collect::<Vec<_>>(), [(format!("{a}ana.vcf").as_str(), "e1")]);
    assert_eq!(card(&s, &id, "ana").href, format!("{b}ana.vcf"));
    done(s);
}

/// A CardDAV book deleted here: off the books at once, but what only this computer has of it
/// (a contact changed here, one never sent, a flag kept here) is kept until the server has
/// deleted it; refused, all of it comes back; done, nothing more is kept.
#[test]
fn a_book_deleted_here_comes_back_whole_when_its_server_refuses() {
    use quatrelle_model::pim::BookChange;
    let mut s = Session::open(Some(temp("book-delete-refused")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let (home, main, a) =
        ("https://dav.studio.example/card/zoe/", "https://dav.studio.example/card/zoe/main/", "https://dav.studio.example/card/zoe/a/");
    let p = s.pim_mut(&id);
    p.carddav_home = Some(home.into());
    p.books = vec![
        BookInfo { id: main.into(), name: "Main".into(), ..Default::default() },
        BookInfo { id: a.into(), name: "A".into(), ctag: "c1".into(), ..Default::default() },
    ];
    let card = |uid: &str, href: &str, dirty: bool| StoredCard {
        book: a.into(),
        href: href.into(),
        etag: "e".into(),
        card: Card { uid: uid.into(), name: uid.to_uppercase(), ..Default::default() },
        dirty,
    };
    p.cards = vec![card("kept", &format!("{a}kept.vcf"), false), card("changed", &format!("{a}changed.vcf"), true), card("new", "", true)];
    s.run("contact.flag", &json!({"uid": "kept", "due": "2026-12-04"})).unwrap();
    s.run("book.delete", &json!({"account": id, "book": a})).unwrap();
    assert!(s.find_person("kept").is_none() && s.find_person("new").is_none() && s.contact_flag("kept").is_none(), "gone from here");
    let waiting = &s.pim[&id].books_deleting;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].unsent.iter().map(|c| c.card.uid.as_str()).collect::<Vec<_>>(), ["changed", "new"]);
    assert!(waiting[0].flags.contains_key("kept"));
    // The server refuses: the book comes back, as it has it, and what only this computer had.
    let server_copy = StoredCard {
        dirty: false,
        card: Card { uid: "changed".into(), name: "Old".into(), ..Default::default() },
        ..card("changed", &format!("{a}changed.vcf"), false)
    };
    let refused = DavSync {
        carddav_home: Some(home.into()),
        books: Some(vec![
            BookInfo { id: main.into(), name: "Main".into(), ..Default::default() },
            BookInfo { id: a.into(), name: "A".into(), ctag: "c2".into(), ..Default::default() },
        ]),
        cards: vec![card("kept", &format!("{a}kept.vcf"), false), server_copy],
        synced_books: vec![a.into()],
        book_changes_refused: vec![BookChange::Delete { book: a.into() }],
        errors: vec!["address books: the server refused the change (HTTP 403)".into()],
        ..Default::default()
    };
    s.apply_dav(&id, &refused);
    let p = &s.pim[&id];
    assert!(p.books.iter().any(|b| b.id == a) && p.book_changes.is_empty() && p.books_deleting.is_empty());
    assert!(s.find_person("kept").is_some() && s.find_person("new").is_some_and(|x| x.book == a));
    let changed = p.cards.iter().filter(|c| c.card.uid == "changed").collect::<Vec<_>>();
    assert!(changed.len() == 1 && changed[0].dirty && changed[0].card.name == "CHANGED", "the change made here, still to send");
    assert_eq!(s.contact_flag("kept").map(|f| f.due), Some("2026-12-04".into()), "its flag back");
    // Deleted again, and done this time: nothing more kept.
    s.run("book.delete", &json!({"account": id, "book": a})).unwrap();
    let done_sync = DavSync {
        carddav_home: Some(home.into()),
        books: Some(vec![BookInfo { id: main.into(), name: "Main".into(), ..Default::default() }]),
        book_changes_done: vec![BookChange::Delete { book: a.into() }],
        ..Default::default()
    };
    s.apply_dav(&id, &done_sync);
    assert!(s.pim[&id].books_deleting.is_empty() && s.contact_flag("kept").is_none() && s.find_person("new").is_none());
    done(s);
}

/// A contact deleted takes the flag kept here for it along; at the limit, those of contacts gone
/// make room. A contact made here in a book the server no longer lists goes to its main book.
#[test]
fn flags_go_with_their_contacts_and_a_new_contact_finds_a_book() {
    use quatrelle_model::vcard::ContactFlag;
    let mut s = sample_session("flags-go");
    let uid = s.pim["sample"].cards[0].card.uid.clone();
    s.run("contact.flag", &json!({"uid": uid, "due": "2026-12-04"})).unwrap();
    s.run("contact.delete", &json!({"uid": uid})).unwrap();
    assert!(s.prefs.contact_flags.is_empty(), "gone with it");
    for i in 0..crate::session::pim::MAX_CONTACT_FLAGS {
        s.prefs.contact_flags.insert(format!("sample\u{1f}gone{i}"), ContactFlag::default());
    }
    let other = s.pim["sample"].cards[0].card.uid.clone();
    s.run("contact.flag", &json!({"uid": other, "due": "today"})).unwrap();
    assert_eq!(s.prefs.contact_flags.len(), 1, "room made");
    done(s);
    let mut s = Session::open(Some(temp("unsent-refiled")), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let (home, main, gone) =
        ("https://dav.studio.example/card/zoe/", "https://dav.studio.example/card/zoe/main/", "https://dav.studio.example/card/zoe/old/");
    let p = s.pim_mut(&id);
    p.carddav_home = Some(home.into());
    p.books = vec![
        BookInfo { id: main.into(), name: "Main".into(), ..Default::default() },
        BookInfo { id: gone.into(), name: "Old".into(), ..Default::default() },
    ];
    let card = Card { uid: "new".into(), name: "New".into(), ..Default::default() };
    p.cards.push(StoredCard { book: gone.into(), card, dirty: true, ..Default::default() });
    let listed = vec![BookInfo { id: main.into(), name: "Main".into(), ..Default::default() }];
    s.apply_dav(&id, &DavSync { carddav_home: Some(home.into()), books: Some(listed), ..Default::default() });
    let p = &s.pim[&id];
    assert_eq!(p.cards.iter().find(|c| c.card.uid == "new").map(|c| (c.book.as_str(), c.dirty)), Some((main, true)));
    done(s);
}

/// A contact moved from a CardDAV book to another account's server: the original isn't deleted
/// before the copy is made there (a copy refused there was the contact lost), nor read back where
/// it was meanwhile; once made, it goes. A copy deleted before it was made lets the original stay.
#[test]
fn a_card_moved_to_another_account_is_deleted_where_it_was_only_once_made_there() {
    let mut s = Session::open(Some(temp("card-move-out")), quatrelle_model::dates::Clock::new(NOW, 0));
    let add = |s: &mut Session, email: &str| {
        s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string()
    };
    let (zoe, ana) = (add(&mut s, "zoe@studio.example"), add(&mut s, "ana@lab.example"));
    s.take_jobs();
    let (home_z, book_z) = ("https://dav.studio.example/card/zoe/", "https://dav.studio.example/card/zoe/a/");
    let (home_a, book_a) = ("https://dav.lab.example/card/ana/", "https://dav.lab.example/card/ana/b/");
    let p = s.pim_mut(&zoe);
    p.carddav_home = Some(home_z.into());
    p.books = vec![BookInfo { id: book_z.into(), name: "A".into(), ..Default::default() }];
    let original = |uid: &str| StoredCard {
        book: book_z.into(),
        href: format!("{book_z}{uid}.vcf"),
        etag: "e1".into(),
        card: Card { uid: uid.into(), name: uid.into(), ..Default::default() },
        dirty: false,
    };
    p.cards = vec![original("bo"), original("cy")];
    let p = s.pim_mut(&ana);
    p.carddav_home = Some(home_a.into());
    p.books = vec![BookInfo { id: book_a.into(), name: "B".into(), ..Default::default() }];
    let moved = s.run("contact.move", &json!({"uid": "bo", "account": ana, "book": book_a})).unwrap();
    let new_uid = moved["uid"].as_str().unwrap().to_string();
    assert!(s.pim[&zoe].deleted.is_empty(), "not deleted before the copy is made");
    assert_eq!(s.pim[&zoe].moves_out.len(), 1);
    // Zoe's server read again: the original isn't brought back meanwhile.
    s.apply_dav(
        &zoe,
        &DavSync {
            carddav_home: Some(home_z.into()),
            synced_books: vec![book_z.into()],
            cards: vec![original("bo"), original("cy")],
            ..Default::default()
        },
    );
    assert!(!s.pim[&zoe].cards.iter().any(|c| c.card.uid == "bo"), "not read back where it was");
    // Ana's server refused the copy: still nothing deleted.
    s.apply_dav(&ana, &DavSync { carddav_home: Some(home_a.into()), errors: vec!["B: 507".into()], ..Default::default() });
    assert!(s.pim[&zoe].deleted.is_empty() && s.pim[&zoe].moves_out.len() == 1);
    // Made there: the original goes, at Zoe's next sync.
    s.take_jobs();
    let copy = s.pim[&ana].cards.iter().find(|c| c.card.uid == new_uid).cloned().unwrap();
    let made = StoredCard { href: format!("{book_a}{new_uid}.vcf"), etag: "e9".into(), dirty: false, ..copy };
    let from = [(made.href.clone(), String::new())].into();
    s.apply_dav(&ana, &DavSync { carddav_home: Some(home_a.into()), pushed_cards: vec![made], cards_from: from, ..Default::default() });
    let p = &s.pim[&zoe];
    assert_eq!(p.deleted.iter().map(|t| t.href.as_str()).collect::<Vec<_>>(), [format!("{book_z}bo.vcf").as_str()]);
    assert!(p.moves_out.is_empty());
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { account } if *account == zoe)), "Zoe's server told");
    // Another moved, its copy deleted before it was made: the original stays, read back.
    let moved = s.run("contact.move", &json!({"uid": "cy", "account": ana, "book": book_a})).unwrap();
    s.run("contact.delete", &json!({"uid": moved["uid"]})).unwrap();
    s.apply_dav(&ana, &DavSync { carddav_home: Some(home_a.into()), ..Default::default() });
    assert!(s.pim[&zoe].moves_out.is_empty() && !s.pim[&zoe].deleted.iter().any(|t| t.href.ends_with("cy.vcf")), "never deleted");
    s.apply_dav(
        &zoe,
        &DavSync {
            carddav_home: Some(home_z.into()),
            books: Some(vec![BookInfo { id: book_z.into(), name: "A".into(), ..Default::default() }]),
            synced_books: vec![book_z.into()],
            cards: vec![original("cy")],
            ..Default::default()
        },
    );
    assert!(s.pim[&zoe].cards.iter().any(|c| c.card.uid == "cy"), "back where it was");
    done(s);
}

/// A server that kept only the first of a contact's instant-messaging addresses: the card holds
/// that one, is no longer to send, and a notice names it.
#[test]
fn a_contacts_addresses_its_server_left_out_go_and_are_said() {
    let (mut s, id) = exchange("contact-ims-kept");
    let ims = quatrelle_model::vcard::plain_links(["sip:zoe@contoso.example", "xmpp:zoe@chat.contoso.example"]);
    if let Some(c) = s.pim_mut(&id).cards.iter_mut().find(|c| c.card.uid == "C1") {
        c.card.ims.clone_from(&ims);
        c.dirty = true;
    }
    let sent = card(&s, &id, "C1").clone();
    let theirs = StoredCard { dirty: false, card: Card { ims: ims[..1].to_vec(), ..sent.card.clone() }, ..sent };
    let sync = DavSync { carddav_home: Some("ews".into()), pushed_cards: vec![theirs], ims_kept_first: vec!["C1".into()], ..Default::default() };
    s.apply_dav(&id, &sync);
    let k = card(&s, &id, "C1");
    assert_eq!((&k.card.ims[..], k.dirty), (&ims[..1], false));
    assert!(s.notices.iter().any(|n| n.text == "Zoe Park: the server kept only the first IM address"), "{:?}", s.notices);
    // Another sync saying nothing of it: no notice again, the card as it is.
    let notices = s.notices.len();
    s.apply_dav(&id, &DavSync { carddav_home: Some("ews".into()), ..Default::default() });
    assert_eq!((s.notices.len(), card(&s, &id, "C1").card.ims.len()), (notices, 1));
    done(s);
}

/// Upstream issue #307: a contact's picture added, changed and taken away, as `contact.create`
/// and `contact.update` take it (a picture as a `data:` URI; `""`, to take it away). One `PHOTO`
/// at a time, in the card's own vCard form (3.0's `ENCODING=b`, else a `data:` URI with its comma
/// escaped, as RFC 6350's erratum 3845 writes it). Not a picture, not base64, or too big:
/// refused, the card left as it was. An Exchange account's contacts don't keep one: refused,
/// rather than shown until the next sync takes it away; taking one away still works.
#[test]
fn a_contacts_picture_is_added_changed_and_taken_away() {
    let mut s = sample_session("contact-picture");
    let png: &[u8] = b"\x89PNG-picture";
    let png_b64 = quatrelle_model::vcard::base64_encode(png);
    let uri = |kind: &str, b64: &str| format!("data:image/{kind};base64,{b64}");
    let made = s.run("contact.create", &json!({"name": "Pat Lee", "emails": ["pat@x.example"], "photo": uri("png", &png_b64)})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let photo = |s: &Session| s.find_person(&uid).unwrap().card.photo.clone();
    let lines = |s: &Session| -> Vec<String> {
        quatrelle_model::vcard::write(&s.find_person(&uid).unwrap().card)
            .replace("\r\n ", "")
            .lines()
            .filter(|l| l.to_ascii_uppercase().starts_with("PHOTO"))
            .map(str::to_string)
            .collect()
    };
    assert_eq!(photo(&s).and_then(|p| p.bytes(1 << 20)).as_deref(), Some(png));
    assert_eq!(lines(&s), [format!("PHOTO:data:image/png;base64\\,{png_b64}")]);

    // Changed: the new one in its place, never two.
    let jpeg: &[u8] = b"\xff\xd8\xff\xe0 another";
    let jpeg_b64 = quatrelle_model::vcard::base64_encode(jpeg);
    s.run("contact.update", &json!({"uid": uid, "photo": uri("jpeg", &jpeg_b64)})).unwrap();
    assert_eq!(photo(&s).and_then(|p| p.bytes(1 << 20)).as_deref(), Some(jpeg));
    assert_eq!(lines(&s).len(), 1);
    // Taken away.
    s.run("contact.update", &json!({"uid": uid, "photo": ""})).unwrap();
    assert!(photo(&s).is_none() && lines(&s).is_empty());

    // A vCard 3.0 card (as Google's CardDAV keeps them) takes 3.0's form.
    s.pim_mut("sample").cards.iter_mut().find(|c| c.card.uid == uid).unwrap().card.version = "3.0".into();
    s.run("contact.update", &json!({"uid": uid, "photo": uri("png", &png_b64)})).unwrap();
    assert_eq!(lines(&s), [format!("PHOTO;ENCODING=b;TYPE=PNG:{png_b64}")]);
    assert_eq!(photo(&s).and_then(|p| p.bytes(1 << 20)).as_deref(), Some(png));

    // Refused, and the card left as it was.
    let big = quatrelle_model::vcard::base64_encode(&vec![0u8; 600 * 1024]);
    for bad in
        [uri("svg+xml", &png_b64), "data:text/plain;base64,aGk=".into(), uri("png", "@@@"), uri("png", &big), "https://pics.example/p.jpg".into()]
    {
        let e = s.run("contact.update", &json!({"uid": uid, "photo": bad})).unwrap_err().to_string();
        assert!(e.contains("picture"), "{e}");
    }
    assert_eq!(lines(&s), [format!("PHOTO;ENCODING=b;TYPE=PNG:{png_b64}")]);

    // A Microsoft 365 account's contacts (sent to Graph field by field) don't keep one.
    assert!(s.keeps_contact_picture(None, Some(&uid)) && s.keeps_contact_picture(Some("sample"), None));
    let p = s.pim_mut("sample");
    p.carddav_home = Some("graph".into());
    if let Some(c) = p.cards.iter_mut().find(|c| c.card.uid == uid) {
        c.book = "contacts".into();
    }
    assert!(!s.keeps_contact_picture(None, Some(&uid)) && !s.keeps_contact_picture(Some("sample"), None));
    let e = s.run("contact.update", &json!({"uid": uid, "photo": uri("png", &png_b64)})).unwrap_err().to_string();
    assert!(e.contains("Microsoft 365"), "{e}");
    let e = s.run("contact.create", &json!({"name": "Sam", "photo": uri("png", &png_b64)})).unwrap_err().to_string();
    assert!(e.contains("Microsoft 365"), "{e}");
    s.run("contact.update", &json!({"uid": uid, "photo": ""})).unwrap();
    assert!(lines(&s).is_empty());
    done(s);
}

/// A contact's picture is checked by its bytes as well as the kind it says: bytes that aren't a
/// PNG, JPEG, GIF or WebP picture, or that are another kind than the one said, are refused
/// before anything is written (the card goes to its server, and other programs decode it).
#[test]
fn a_contacts_picture_is_checked_by_its_bytes() {
    let mut s = sample_session("contact-picture-bytes");
    let b64 = quatrelle_model::vcard::base64_encode;
    let uri = |kind: &str, bytes: &[u8]| format!("data:image/{kind};base64,{}", b64(bytes));
    let made = s.run("contact.create", &json!({"name": "Pat Lee", "emails": ["pat@x.example"]})).unwrap();
    let uid = made["uid"].as_str().unwrap().to_string();
    let png: &[u8] = b"\x89PNG\r\n\x1a\n-picture";
    let jpeg: &[u8] = b"\xff\xd8\xff\xe0-picture";
    let gif: &[u8] = b"GIF89a-picture";
    let webp: &[u8] = b"RIFF\x10\0\0\0WEBPVP8 -picture";
    for (kind, bytes) in [("png", png), ("jpeg", jpeg), ("gif", gif), ("webp", webp)] {
        s.run("contact.update", &json!({"uid": uid, "photo": uri(kind, bytes)})).unwrap_or_else(|e| panic!("{kind}: {e}"));
    }
    for (kind, bytes) in [
        ("png", &b"hi"[..]),
        ("png", jpeg),
        ("jpeg", png),
        ("gif", webp),
        ("webp", gif),
        ("webp", &b"RIFF\x10\0\0\0WAVEfmt "[..]),
        ("jpeg", &b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>"[..]),
    ] {
        let e = s.run("contact.update", &json!({"uid": uid, "photo": uri(kind, bytes)})).unwrap_err();
        assert!(matches!(e, CmdError::Params(_)), "{kind} {bytes:?}: {e}");
        assert!(e.to_string().contains("picture"), "{e}");
        let e = s.run("contact.create", &json!({"name": "Sam", "photo": uri(kind, bytes)})).unwrap_err();
        assert!(matches!(e, CmdError::Params(_)), "{kind} {bytes:?}: {e}");
    }
    let kept = s.find_person(&uid).unwrap().card.photo.clone().and_then(|p| p.bytes(1 << 20));
    assert_eq!(kept.as_deref(), Some(webp), "the last good one kept");
    done(s);
}
