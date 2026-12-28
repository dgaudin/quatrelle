// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: People's address books made, renamed and deleted (here at once, on a server at
//! the next sync), a contact's marks kept where its server keeps them, a contact moved to
//! another book and forwarded as a card.

use quatrelle_model::job::Job;
use quatrelle_model::pim::{BookChange, BookInfo, DavSync, LOCAL, StoredCard, is_local_book};
use quatrelle_model::vcard::{Card, ContactFlag, MAX_CARD_CATEGORIES, MAX_CATEGORY_CHARS};

use super::*;

mod same_uid;

/// An on-premises Exchange account with its Contacts, another book of its own and an
/// organisation's shared one, each holding a contact kept on the server.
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
        BookInfo { id: "public:P1".into(), name: "Everyone".into(), read_only: true, ..Default::default() },
    ];
    for (book, uid, name) in [("ews:contacts", "C1", "Zoe Park"), ("ews:book:F1", "C2", "Ana Lima"), ("public:P1", "C3", "Front Desk")] {
        let card = Card { uid: uid.into(), name: name.into(), ..Default::default() };
        p.cards.push(StoredCard { book: book.into(), href: format!("contact:{uid}"), etag: "k".into(), card, dirty: false });
    }
    (s, id)
}

fn syncs_asked(s: &mut Session) -> usize {
    s.take_jobs().iter().filter(|j| matches!(j, Job::SyncDav { .. })).count()
}

/// On this computer (the sample's account keeps its books here): made, renamed and deleted at
/// once, nothing asked of a server; the account's own book never renamed or deleted.
#[test]
fn books_kept_here_change_at_once() {
    let mut s = sample_session("books-here");
    let made = s.run("book.create", &json!({"account": "sample", "name": "  Golf\nclub "})).unwrap();
    let book = made["book"].as_str().unwrap().to_string();
    assert!(is_local_book(&book) && book != LOCAL, "{book}");
    assert!(s.pim["sample"].books.iter().any(|b| b.id == book && b.name == "Golf club"), "on one line");
    assert!(s.run("book.create", &json!({"account": "sample", "name": "golf CLUB"})).is_err(), "a name taken");
    assert!(s.run("book.create", &json!({"account": "sample", "name": " \u{7} "})).is_err(), "no name");
    assert!(s.run("book.create", &json!({"account": "sample", "name": "x".repeat(300)})).is_err(), "too long");
    s.run("book.rename", &json!({"account": "sample", "book": book, "name": "Golf"})).unwrap();
    assert!(s.pim["sample"].books.iter().any(|b| b.id == book && b.name == "Golf"));
    for id in ["book.rename", "book.delete"] {
        let e = s.run(id, &json!({"account": "sample", "book": LOCAL, "name": "Mine"})).unwrap_err();
        assert!(e.to_string().contains("new contacts go to"), "{id}: {e}");
    }
    // A contact moved in, then the book deleted with it.
    let uid = s.pim["sample"].cards[0].card.uid.clone();
    s.run("contact.move", &json!({"uid": uid, "book": book})).unwrap();
    let moved = s.pim["sample"].cards.iter().find(|c| c.card.uid == uid).unwrap();
    assert!(moved.book == book && !moved.dirty, "kept here, never sent");
    let props = s.run("book.properties", &json!({"account": "sample", "book": book})).unwrap();
    assert_eq!((props["kept"].as_str(), props["contacts"].as_u64(), props["main"].as_bool()), (Some("here"), Some(1), Some(false)));
    let gone = s.run("book.delete", &json!({"account": "sample", "book": book})).unwrap();
    assert_eq!(gone["contacts"], 1);
    assert!(!s.pim["sample"].books.iter().any(|b| b.id == book) && s.find_person(&uid).is_none());
    assert_eq!(syncs_asked(&mut s), 0, "no server asked");
    done(s);
}

/// On Exchange: changed here at once and waiting for the next sync, which says what it did;
/// meanwhile a book deleted here isn't brought back by a sync that still lists it, nor a name
/// given here lost. Microsoft 365 makes none.
#[test]
fn books_on_a_server_wait_for_the_next_sync() {
    let (mut s, id) = exchange("books-ews");
    let r = s.run("book.create", &json!({"account": id, "name": "Suppliers"})).unwrap();
    assert_eq!(r["waiting"], true);
    assert_eq!(s.pim[&id].book_changes, [BookChange::Create { name: "Suppliers".into() }]);
    assert!(!s.pim[&id].books.iter().any(|b| b.name == "Suppliers"), "it shows once the server lists it");
    assert_eq!(syncs_asked(&mut s), 1);
    for (cmd, book, said) in [
        ("book.rename", "ews:contacts", "new contacts go to"),
        ("book.delete", "ews:contacts", "new contacts go to"),
        ("book.delete", "public:P1", "shared with you"),
        ("book.rename", "ews:book:NOPE", "no such address book"),
    ] {
        let e = s.run(cmd, &json!({"account": id, "book": book, "name": "X"})).unwrap_err();
        assert!(e.to_string().contains(said), "{cmd} {book}: {e}");
    }
    s.run("book.rename", &json!({"account": id, "book": "ews:book:F1", "name": "Customers"})).unwrap();
    s.run("book.rename", &json!({"account": id, "book": "ews:book:F1", "name": "Clients 2"})).unwrap();
    assert_eq!(s.pim[&id].book_changes.len(), 2, "the last name given is the one sent");
    // A sync that made Suppliers and still lists Clients under its old name.
    let listed = vec![
        BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() },
        BookInfo { id: "ews:book:F1".into(), name: "Clients".into(), ..Default::default() },
        BookInfo { id: "ews:book:F9".into(), name: "Suppliers".into(), ..Default::default() },
    ];
    let sync = DavSync {
        carddav_home: Some("ews".into()),
        books: Some(listed.clone()),
        book_changes_done: vec![BookChange::Create { name: "Suppliers".into() }],
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    assert_eq!(s.pim[&id].book_changes, [BookChange::Rename { book: "ews:book:F1".into(), name: "Clients 2".into() }]);
    let names: Vec<&str> = s.pim[&id].books.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["Contacts", "Clients 2", "Suppliers"], "the name given here kept while it waits");
    // Deleted here with its contact; a sync listing it still doesn't bring it back.
    s.run("book.delete", &json!({"account": id, "book": "ews:book:F1"})).unwrap();
    assert_eq!(s.pim[&id].book_changes, [BookChange::Delete { book: "ews:book:F1".into() }], "its rename dropped");
    assert!(s.find_person("C2").is_none());
    let again = DavSync {
        carddav_home: Some("ews".into()),
        books: Some(listed),
        cards: vec![StoredCard {
            book: "ews:book:F1".into(),
            href: "contact:C2".into(),
            card: Card { uid: "C2".into(), name: "Ana".into(), ..Default::default() },
            ..Default::default()
        }],
        synced_books: vec!["ews:book:F1".into()],
        ..Default::default()
    };
    s.apply_dav(&id, &again);
    assert!(!s.pim[&id].books.iter().any(|b| b.id == "ews:book:F1") && s.find_person("C2").is_none(), "not back while it waits");
    // Microsoft 365: refused, with why.
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.ews = None;
        a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
    }
    let e = s.run("book.create", &json!({"account": id, "name": "Other"})).unwrap_err();
    assert!(e.to_string().contains("Microsoft 365"), "{e}");
    done(s);
}

/// Categories, private and a flag: on the card where its server keeps them (sent with it), a
/// flag on this computer where it keeps none; a stranger's sizes bounded; Microsoft 365 keeps no
/// private mark.
#[test]
fn a_contacts_marks_are_kept_where_its_server_keeps_them() {
    let (mut s, id) = exchange("contact-marks");
    s.run("contact.categorize", &json!({"uid": "C1", "category": "Golf"})).unwrap();
    s.run("contact.categorize", &json!({"uid": "C1", "category": "golf", "on": true})).unwrap();
    s.run("contact.private", &json!({"uid": "C1"})).unwrap();
    s.run("contact.flag", &json!({"uid": "C1", "due": "tomorrow"})).unwrap();
    let k = s.pim[&id].cards.iter().find(|c| c.card.uid == "C1").unwrap().clone();
    assert!(k.dirty, "to go to the server");
    assert_eq!((k.card.categories.clone(), k.card.private), (vec!["Golf".to_string()], true));
    let (y, m, d) = quatrelle_model::dates::civil_from_days(quatrelle_model::dates::today(&s.clock) + 1);
    assert_eq!(k.card.flag, Some(ContactFlag { due: format!("{y:04}-{m:02}-{d:02}"), done: false }));
    assert!(s.prefs.contact_flags.is_empty(), "Exchange keeps it on the item");
    s.run("contact.flag", &json!({"uid": "C1", "complete": true})).unwrap();
    assert!(s.contact_flag("C1").is_some_and(|f| f.done));
    s.run("contact.flag", &json!({"uid": "C1", "on": false})).unwrap();
    assert_eq!(s.contact_flag("C1"), None);
    s.run("contact.categorize", &json!({"uid": "C1", "category": "Golf", "on": false})).unwrap();
    assert!(s.find_person("C1").unwrap().card.categories.is_empty());
    // Bounds.
    s.run("contact.categorize", &json!({"uid": "C1", "category": "é".repeat(500)})).unwrap();
    assert_eq!(s.find_person("C1").unwrap().card.categories[0].chars().count(), MAX_CATEGORY_CHARS);
    for i in 1..MAX_CARD_CATEGORIES {
        s.run("contact.categorize", &json!({"uid": "C1", "category": format!("c{i}")})).unwrap();
    }
    assert!(s.run("contact.categorize", &json!({"uid": "C1", "category": "one too many"})).is_err());
    assert!(s.run("contact.flag", &json!({"uid": "C1", "due": "someday"})).is_err());
    assert!(s.run("contact.flag", &json!({"uid": "C3", "due": "today"})).is_err(), "a shared book's contact isn't changed");
    // Microsoft 365: no private mark for a contact.
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.ews = None;
        a.config.graph = Some("https://graph.microsoft.com/v1.0".into());
    }
    let e = s.run("contact.private", &json!({"uid": "C1"})).unwrap_err();
    assert!(e.to_string().contains("Microsoft 365"), "{e}");
    done(s);
    // A book kept here: the flag on this computer, the card left as it was.
    let mut s = sample_session("contact-marks-here");
    let uid = s.pim["sample"].cards[0].card.uid.clone();
    let before = s.pim["sample"].cards[0].card.clone();
    s.run("contact.flag", &json!({"uid": uid, "due": "2026-12-04"})).unwrap();
    assert_eq!(s.find_person(&uid).unwrap().card, before);
    assert_eq!(s.contact_flag(&uid), Some(ContactFlag { due: "2026-12-04".into(), done: false }));
    s.run("contact.private", &json!({"uid": uid, "on": true})).unwrap();
    assert!(s.find_person(&uid).unwrap().card.private);
    done(s);
}

/// Moved within the account: the same contact, its item moved there at the next sync
/// (`contact_writes`); never out of a shared book. Forwarded: its card on a new message, nothing
/// sent.
#[test]
fn a_contact_moves_and_is_forwarded_as_a_card() {
    let (mut s, id) = exchange("contact-move");
    s.run("contact.move", &json!({"uid": "C1", "book": "ews:book:F1"})).unwrap();
    let p = &s.pim[&id];
    assert!(p.deleted.is_empty(), "not deleted where it was: moved");
    let moved = p.cards.iter().find(|c| c.card.uid == "C1").unwrap();
    assert!(moved.book == "ews:book:F1" && moved.dirty && moved.href == "contact:C1");
    assert_eq!(p.cards.iter().filter(|c| c.card.uid == "C1").count(), 1);
    let e = s.run("contact.move", &json!({"uid": "C3", "book": "ews:contacts"})).unwrap_err();
    assert!(e.to_string().contains("shared with you"), "{e}");
    assert!(s.run("contact.move", &json!({"uid": "C1", "book": "public:P1"})).is_err());
    assert!(s.run("contact.move", &json!({"uid": "C1", "book": "ews:book:F1"})).is_err(), "there already");
    // Forwarded: a card file named after them, Quatrelle's own left out.
    s.run("contact.flag", &json!({"uid": "C2", "due": "today"})).unwrap();
    let r = s.run("contact.forward", &json!({"uid": "C2"})).unwrap();
    assert_eq!(r["attached"], "Ana Lima.vcf");
    let c = s.compose.as_ref().expect("a message is being written");
    assert_eq!(c.subject, "Ana Lima");
    let a = &c.attachments[0];
    let text = String::from_utf8(a.data.clone()).unwrap();
    assert!(a.mime == "text/vcard" && text.contains("FN:Ana Lima") && !text.contains("X-QUATRELLE"), "{text}");
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::Send { .. })), "nothing sent");
    done(s);
}
