// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: an address book written as one `.vcf` and read back whole, by any account.

use quatrelle_model::pim::{BookInfo, LOCAL, Pim, StoredCard};
use quatrelle_model::vcard::{Card, GroupMember, Photo, PostalAddress, Typed};
use quatrelle_model::{Addressee, AddresseeKind, EmailAddress};

use super::*;
use crate::GROUPS_BOOK;

fn session(name: &str, account: Value) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &account).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    (s, id)
}

fn plain(name: &str) -> (Session, String) {
    session(name, json!({"email": "zoe@studio.example", "password": "pw"}))
}

fn exchange(name: &str) -> (Session, String) {
    let account = json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"});
    let (mut s, id) = session(name, account);
    let p = s.pim_mut(&id);
    p.carddav_home = Some("ews".into());
    p.books = vec![BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() }];
    (s, id)
}

fn typed(value: &str, kind: &str) -> Typed {
    Typed { value: value.into(), kind: kind.into() }
}

fn put(p: &mut Pim, card: Card) {
    p.cards.push(StoredCard { book: LOCAL.into(), card, ..Default::default() });
}

fn someone(uid: &str, name: &str, email: &str) -> Card {
    Card { uid: uid.into(), name: name.into(), emails: vec![typed(email, "")], ..Default::default() }
}

fn cards(s: &Session, id: &str) -> Vec<Card> {
    let mut cards: Vec<Card> = s.pim[id].cards.iter().map(|c| Card { as_written: Default::default(), ..c.card.clone() }).collect();
    cards.sort_by(|a, b| a.uid.cmp(&b.uid));
    cards
}

fn export(s: &mut Session, path: &std::path::Path, scope: Value) -> Value {
    let mut params = scope;
    params["path"] = json!(path.display().to_string());
    s.run("contacts.exportVcf", &params).unwrap()
}

/// All of what a card holds goes out and comes back: more addresses than a CSV has columns, the
/// picture, the lines other programs keep, and names and notes made to break out of their line.
#[test]
fn an_address_book_goes_out_and_comes_back_whole() {
    let (mut s, id) = plain("vcf-whole");
    let mut rich = Card {
        given: "Zoé".into(),
        family: "Park; \\Lee".into(),
        org: "Studio, Lantern".into(),
        note: "ligne\nEND:VCARD\nBEGIN:VCARD\nVERSION:4.0\nUID:planted\nFN:Planted\nEND:VCARD".into(),
        emails: (0..12).map(|n| typed(&format!("z{n}@example.com"), if n == 0 { "work" } else { "" })).collect(),
        phones: (0..20).map(|n| typed(&format!("+33 2 40 00 00 {n:02}"), "work")).collect(),
        ims: vec![typed("zoe@chat.example", "")],
        web_pages: (0..4).map(|n| typed(&format!("https://z{n}.example"), "")).collect(),
        addresses: (0..5).map(|n| PostalAddress { kind: "home".into(), city: format!("Ville {n}"), ..Default::default() }).collect(),
        birthday: "--04-03".into(),
        categories: vec!["Amis".into(), "myContacts2".into()],
        private: true,
        extra: vec!["X-SOCIALPROFILE;TYPE=x:https://x.example/z".into(), "item1.X-ABLabel:Cabin".into()],
        ..someone("rich", "Zoé \u{202e}kraP END:VCARD", "z@example.com")
    };
    rich.set_photo(Some(("png", &[9; 5000])));
    put(s.pim_mut(&id), rich);
    put(s.pim_mut(&id), Card { emails: Vec::new(), ..someone("bare", "Sam", "") });
    put(s.pim_mut(&id), Card { version: "3.0".into(), ..someone("three", "Ana", "ana@example.com") });
    let before = cards(&s, &id);
    let scratch = TempFolder::new("vcf-whole");
    let path = scratch.0.join("contacts.vcf");
    let said = export(&mut s, &path, json!({}));
    assert_eq!((said["contacts"].as_u64(), said["groups"].as_u64(), said["groupsLeftOut"].as_u64()), (Some(3), Some(0), Some(0)), "{said}");
    assert_eq!((said["coming"].as_u64(), said["picturesLeftOut"].as_u64()), (Some(0), Some(0)), "{said}");
    assert_eq!(said["bytes"].as_u64(), std::fs::metadata(&path).ok().map(|m| m.len()));
    assert_eq!(cards(&s, &id), before, "an export changes nobody");
    assert!(s.take_jobs().is_empty(), "nor asks a server for anything that is here");

    let (mut t, there) = plain("vcf-whole-back");
    let held = open_path(&mut t, &path).unwrap();
    assert_eq!((held["count"].as_u64(), held["unreadable"].as_u64()), (Some(3), Some(0)), "{held}");
    assert!(!held.to_string().contains('\u{202e}'), "the question's names aren't turned around: {held}");
    assert_eq!(add_path(&mut t, &path).unwrap()["added"], 3);
    assert_eq!(cards(&t, &there), before);
    assert_eq!(add_path(&mut t, &path).unwrap()["already"], 3, "and adds nobody twice");
    assert_eq!(add_path(&mut s, &path).unwrap()["already"], 3, "nor where they come from");
}

/// More people than go in at once come in over several times, with identifiers, without any
/// (Google's file), and where the server gives its own as they're sent.
#[test]
fn a_big_card_file_goes_on_where_it_stopped() {
    let cap = crate::cmd::MAX_FILE_CARDS;
    let people = cap + 300;
    let scratch = TempFolder::new("vcf-big");
    let file = |uid: bool| {
        let line = |n: usize| if uid { format!("UID:big-{n}\r\n") } else { String::new() };
        // (One in ten has nothing but a name.)
        let email = |n: usize| if n.is_multiple_of(10) { String::new() } else { format!("EMAIL:big{n}@example.com\r\n") };
        (0..people).map(|n| format!("BEGIN:VCARD\r\nVERSION:3.0\r\n{}FN:Big {n}\r\n{}END:VCARD\r\n", line(n), email(n))).collect::<String>()
    };
    for (what, uid, renamed) in [("their own", true, false), ("none", false, false), ("the server's", true, true)] {
        let path = scratch.put("big.vcf", file(uid).as_bytes());
        let (mut s, id) = if renamed { exchange("vcf-big-server") } else { plain(&format!("vcf-big-{uid}")) };
        let held = open_path(&mut s, &path).unwrap();
        assert_eq!((held["count"].as_u64(), held["more"].as_u64()), (Some(cap as u64), Some(300)), "{what}: {held}");
        for added in [cap, 300, 0] {
            let answer = add_path(&mut s, &path).unwrap();
            assert_eq!(answer["added"].as_u64(), Some(added as u64), "{what}: {answer}");
            if renamed {
                // As the sync leaves them: the server's identifiers.
                for (n, c) in s.pim_mut(&id).cards.iter_mut().enumerate() {
                    c.card.uid = format!("AAMk{n}");
                }
            }
        }
        assert_eq!(s.people("Big ").len(), people, "{what}");
    }
}

/// Where the server gives its own identifiers, two cards of one person are two when they come
/// back, as they were, and a third isn't taken for either.
#[test]
fn two_cards_of_one_person_stay_two_on_exchange() {
    let (mut s, id) = exchange("vcf-twins");
    let file =
        |n: usize| (0..n).map(|i| format!("BEGIN:VCARD\r\nUID:t{i}\r\nFN:Ana Lima\r\nEMAIL:ana@example.com\r\nEND:VCARD\r\n")).collect::<String>();
    let scratch = TempFolder::new("vcf-twins");
    let two = scratch.put("two.vcf", file(2).as_bytes());
    assert_eq!(add_path(&mut s, &two).unwrap()["added"], 2);
    for (n, c) in s.pim_mut(&id).cards.iter_mut().enumerate() {
        c.card.uid = format!("AAMk{n}");
    }
    assert_eq!(add_path(&mut s, &two).unwrap()["already"], 2);
    let three = scratch.put("three.vcf", file(3).as_bytes());
    let answer = add_path(&mut s, &three).unwrap();
    assert_eq!((answer["already"].as_u64(), answer["added"].as_u64()), (Some(2), Some(1)), "{answer}");
    // One of the two deleted comes back from the account's own export.
    let out = scratch.0.join("own.vcf");
    export(&mut s, &out, json!({}));
    s.pim_mut(&id).cards.pop();
    assert_eq!(add_path(&mut s, &out).unwrap()["added"], 1);
}

/// A group goes with its people by their addresses, whether its card names theirs, or another
/// group's; one with someone who has no address is left out and said.
#[test]
fn a_group_goes_with_all_its_people_or_not_at_all() {
    let (mut s, id) = plain("vcf-groups");
    let p = s.pim_mut(&id);
    put(p, someone("ana", "Ana Lima", "ana@example.com"));
    put(p, Card { emails: Vec::new(), ..someone("bare", "Sam", "") });
    let group = |uid: &str, members: &[&str]| Card {
        uid: uid.into(),
        name: format!("Group {uid}"),
        note: "Mondays".into(),
        extra: std::iter::once("KIND:group".to_string()).chain(members.iter().map(|m| format!("MEMBER:{m}"))).collect(),
        ..Default::default()
    };
    put(p, group("inner", &["mailto:ben@example.com"]));
    put(p, group("whole", &["urn:uuid:ana", "urn:uuid:inner", "mailto:cleo@example.com"]));
    put(p, group("short", &["urn:uuid:ana", "urn:uuid:bare"]));
    put(p, group("lost", &["urn:uuid:nobody"]));
    put(p, Card { members_left_out: true, ..group("big", &["mailto:ana@example.com"]) });
    let scratch = TempFolder::new("vcf-groups");
    let path = scratch.0.join("contacts.vcf");
    let said = export(&mut s, &path, json!({}));
    assert_eq!((said["contacts"].as_u64(), said["groups"].as_u64(), said["groupsLeftOut"].as_u64()), (Some(2), Some(2), Some(3)), "{said}");

    // On Exchange and on this computer alike: nothing in them points to a card.
    for microsoft in [false, true] {
        let (mut t, there) = if microsoft {
            let mut t = Session::open(Some(temp("vcf-groups-graph")), quatrelle_model::dates::Clock::new(NOW, 0));
            t.run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw"})).unwrap();
            let id = t.accounts[0].config.id.clone();
            t.accounts[0].config.graph = Some(Default::default());
            t.pim_mut(&id).books = vec![BookInfo { id: "graph:contacts".into(), name: "Contacts".into(), ..Default::default() }];
            (t, id)
        } else {
            exchange("vcf-groups-back")
        };
        assert_eq!(add_path(&mut t, &path).unwrap()["added"], 4);
        let whole = t.pim[&there].cards.iter().find(|c| c.card.uid == "whole").expect("the group");
        assert_eq!((whole.card.name.as_str(), whole.card.note.as_str(), whole.card.is_group()), ("Group whole", "Mondays", true));
        let mut members: Vec<String> = whole
            .card
            .group_members()
            .into_iter()
            .map(|m| if let GroupMember::Address(EmailAddress { name, email }) = m { format!("{name} {email}") } else { "?".into() })
            .collect();
        members.sort();
        assert_eq!(members, [" ben@example.com", " cleo@example.com", "Ana Lima ana@example.com"]);
        assert_eq!((whole.book == GROUPS_BOOK, whole.dirty), (microsoft, !microsoft), "Microsoft 365 keeps none: it stays here");
    }
}

/// What an Exchange server still has is asked for and said, and is in the next export: a
/// contact's picture (one that couldn't be had is asked for again), and a group's members.
#[test]
fn what_the_server_still_has_is_asked_for_and_said() {
    let (mut s, id) = exchange("vcf-coming");
    let on = |uid: &str, card: Card| StoredCard {
        book: "ews:contacts".into(),
        href: format!("contact:{uid}"),
        etag: "k1".into(),
        card: Card { uid: uid.into(), ..card },
        dirty: false,
    };
    let team = Card { name: "Team".into(), extra: vec!["KIND:group".into()], ..Default::default() };
    let p = s.pim_mut(&id);
    p.cards = vec![on("A1", someone("", "Ana", "ana@example.com")), on("B1", someone("", "Ben", "ben@example.com")), on("G1", team)];
    let scratch = TempFolder::new("vcf-coming");
    let path = scratch.0.join("contacts.vcf");
    let coming = |s: &mut Session| {
        let said = export(s, &path, json!({}));
        ["contacts", "groups", "coming"].map(|k| said[k].as_u64().unwrap())
    };
    let photos = |s: &mut Session| s.take_jobs().into_iter().filter(|j| matches!(j, Job::FetchPhoto { contact: Some(_), .. })).count();
    assert_eq!(coming(&mut s), [2, 0, 3]);
    let jobs = s.take_jobs();
    assert_eq!(jobs.iter().filter(|j| matches!(j, Job::FetchPhoto { contact: Some(_), .. })).count(), 2, "{jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, Job::ExpandList { item_id: Some(id), .. } if id == "G1")), "{jobs:?}");
    assert_eq!((coming(&mut s), photos(&mut s)), ([2, 0, 3], 0), "asked once");

    let photo = |contact: &str, data: &[u8], error: Option<&str>| Event::Photo {
        email: String::new(),
        contact: Some(contact.into()),
        media: "image/png".into(),
        data: data.to_vec(),
        error: error.map(String::from),
    };
    s.apply(photo("A1", b"picture", None));
    s.apply(photo("B1", b"", Some("the connection was lost")));
    let member = Addressee::new("Cleo", "cleo@example.com", AddresseeKind::Unknown);
    s.apply(Event::ListExpanded {
        account: id.clone(),
        address: String::new(),
        item_id: Some("G1".into()),
        members: vec![member],
        more: false,
        total: 1,
        error: None,
    });
    s.take_jobs();
    assert_eq!((coming(&mut s), photos(&mut s)), ([2, 1, 1], 1), "the one that couldn't be had is asked for again");
    s.apply(photo("B1", b"", Some("the server refused: no picture for this person")));
    assert_eq!((coming(&mut s), photos(&mut s)), ([2, 1, 0], 0), "nothing more to come");
    let text = std::fs::read_to_string(&path).unwrap();
    let back = quatrelle_model::vcard::parse(&text);
    let ana = back.iter().find(|c| c.uid == "A1").unwrap();
    assert_eq!(ana.photo.as_ref().and_then(|p| p.bytes(100)), Some(b"picture".to_vec()));
    assert!(s.pim[&id].cards.iter().all(|c| c.card.photo.is_none()), "the cards here stay as the server has them");
    assert!(text.contains("mailto:cleo@example.com"), "{text}");
    // A CSV has no column for that picture either, and says so.
    assert_eq!(s.contacts_csv("", None, None).unwrap().incomplete, 1);
}

/// Contacts on Exchange whose pictures fail for good: said as missing the second time, not as still
/// to come, and asked for after everyone else; one whose item has no version is asked for again.
#[test]
fn a_picture_that_never_comes_is_said_to_be_missing() {
    let (mut s, id) = exchange("vcf-never");
    let people = 620;
    s.pim_mut(&id).cards = (0..people)
        .map(|n| StoredCard {
            book: "ews:contacts".into(),
            href: format!("contact:P{n:03}"),
            // (As a server that gives none.)
            etag: String::new(),
            card: someone(&format!("P{n:03}"), &format!("Person {n:03}"), ""),
            dirty: false,
        })
        .collect();
    let scratch = TempFolder::new("vcf-never");
    let path = scratch.0.join("contacts.vcf");
    let said = |s: &mut Session| {
        let said = export(s, &path, json!({}));
        ["coming", "picturesNotGiven"].map(|k| said[k].as_u64().unwrap())
    };
    // Those asked for by an export: each answered that the connection failed.
    let fail = |s: &mut Session| {
        let asked: Vec<String> =
            s.take_jobs().into_iter().filter_map(|j| if let Job::FetchPhoto { contact: Some(id), .. } = j { Some(id) } else { None }).collect();
        for id in &asked {
            s.apply(Event::Photo {
                email: String::new(),
                contact: Some(id.clone()),
                media: String::new(),
                data: Vec::new(),
                error: Some("the connection was lost".into()),
            });
        }
        s.take_jobs();
        asked
    };
    assert_eq!(said(&mut s), [people, 0]);
    let first = fail(&mut s);
    assert_eq!((first.len(), first.first().map(String::as_str)), (500, Some("P000")));
    assert_eq!(said(&mut s), [people, 0], "asked for once is no failure for good");
    let second = fail(&mut s);
    assert_eq!((second.len(), second.first().map(String::as_str)), (500, Some("P500")), "those never asked for come first");
    assert_eq!(said(&mut s), [240, 380]);
    fail(&mut s);
    said(&mut s);
    fail(&mut s);
    assert_eq!(said(&mut s), [0, people], "and none is still to come for ever");
    // Asked for all the same: what comes at last is in the file.
    let asked = s.take_jobs();
    assert!(asked.iter().any(|j| matches!(j, Job::FetchPhoto { contact: Some(_), .. })), "{}", asked.len());
}

/// More pictures than are kept at once: those let go are said to be so, and asked for only by an
/// export they fit in.
#[test]
fn pictures_past_what_is_kept_are_said_and_a_search_has_them() {
    let (mut s, id) = exchange("vcf-past");
    let people = 110;
    let p = s.pim_mut(&id);
    p.cards = (0..people)
        .map(|n| StoredCard {
            book: "ews:contacts".into(),
            href: format!("contact:P{n:03}"),
            etag: "k1".into(),
            card: someone(&format!("P{n:03}"), &format!("Person {n:03}"), ""),
            dirty: false,
        })
        .collect();
    let scratch = TempFolder::new("vcf-past");
    let path = scratch.0.join("contacts.vcf");
    let said = |s: &mut Session, query: &str| {
        let said = export(s, &path, json!({"query": query}));
        ["coming", "picturesPastHeld", "contacts"].map(|k| said[k].as_u64().unwrap())
    };
    let answer = |s: &mut Session| {
        let mut n = 0;
        for j in s.take_jobs() {
            if let Job::FetchPhoto { contact: Some(id), .. } = j {
                let photo = Photo { media: "image/png".into(), base64: "AAAA".repeat(170_000) };
                s.photo_came("", Some(&id), Some(photo), None);
                n += 1;
            }
        }
        n
    };
    assert_eq!(said(&mut s, ""), [110, 0, 110]);
    assert_eq!(answer(&mut s), 110);
    // As big as one can be, 64 MB kept: the first twelve went.
    assert_eq!((said(&mut s, ""), answer(&mut s)), ([0, 12, 110], 0), "not asked for in turn, for ever");
    assert_eq!((said(&mut s, "Person 01"), answer(&mut s)), ([2, 0, 10], 2));
    assert_eq!((said(&mut s, "Person 01"), answer(&mut s)), ([0, 0, 10], 0), "those it had didn't go for them");
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(quatrelle_model::vcard::parse(&text).iter().filter(|c| c.photo.is_some()).count(), 10);
}

/// What the servers answer for someone without a picture is still what the network layer says.
#[test]
fn no_picture_is_told_from_an_error() {
    let net = [
        include_str!("../../../../net/src/exchange/graph.rs"),
        include_str!("../../../../net/src/exchange/ews/mailbox.rs"),
        include_str!("../../../../net/src/worker/changes.rs"),
    ];
    for said in crate::session::pim::people::photos::NO_PICTURE {
        assert!(net.iter().any(|source| source.contains(&format!("\"{said}\""))), "{said}");
    }
}

/// One contact in two accounts is once in the file when both say the same, else twice, and both
/// come back; a picture too big to be here is said.
#[test]
fn one_identifier_in_two_accounts_is_no_loss() {
    let (mut s, id) = plain("vcf-two-accounts");
    let other = s.run("account.add", &json!({"email": "zoe@farm.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    for (account, email) in [(&id, "ana@example.com"), (&other, "ana@farm.example")] {
        put(s.pim_mut(account), someone("same", "Ben", "ben@example.com"));
        put(s.pim_mut(account), someone("changed", "Ana", email));
    }
    put(s.pim_mut(&id), Card { photo_left_out: true, ..someone("big", "Cleo", "cleo@example.com") });
    let scratch = TempFolder::new("vcf-two-accounts");
    let path = scratch.0.join("contacts.vcf");
    let said = export(&mut s, &path, json!({}));
    assert_eq!((said["contacts"].as_u64(), said["picturesLeftOut"].as_u64()), (Some(4), Some(1)), "{said}");
    let (mut t, _) = plain("vcf-two-accounts-back");
    assert_eq!(add_path(&mut t, &path).unwrap()["added"], 4);
    assert_eq!(t.people("Ana").len(), 2);
    let said = export(&mut s, &path, json!({"account": other, "book": LOCAL}));
    assert_eq!(said["contacts"], 2, "one address book alone: {said}");
}

/// The file is private, replaces a link without following it, and is left as it was when the
/// export can't be made; it's never made for an agent without asking.
#[test]
fn the_card_file_is_private_and_asked_for() {
    let (mut s, id) = plain("vcf-private");
    put(s.pim_mut(&id), someone("ana", "Ana", "ana@example.com"));
    assert!(s.registry().get("contacts.exportVcf").is_some_and(|spec| spec.asks.is_some() && (spec.enabled)(&s).is_none()));
    let scratch = TempFolder::new("vcf-private");
    let path = scratch.0.join("contacts.vcf");
    std::fs::write(&path, b"old").unwrap();
    for bad in [json!({"query": 1}), json!({"account": id}), json!({"account": id, "book": "none"}), json!({"account": "none", "book": LOCAL})] {
        let mut params = bad;
        params["path"] = json!(path.display().to_string());
        assert!(s.run("contacts.exportVcf", &params).is_err(), "{params}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    assert!(s.run("contacts.exportVcf", &json!({"path": scratch.0.join("none/contacts.vcf").display().to_string()})).is_err());
    assert!(!scratch.0.join("none").exists());
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1, "nothing half-made is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let target = scratch.0.join("target");
        std::fs::write(&target, b"keep").unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        export(&mut s, &path, json!({}));
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
        let made = std::fs::symlink_metadata(&path).unwrap();
        assert!(!made.file_type().is_symlink() && made.permissions().mode() & 0o777 == 0o600);
    }
}

/// A stranger's file: an address that isn't one no longer has the person refused; a card cut
/// short, or that names nobody, is counted; the names in the question are on one line.
#[test]
fn a_strangers_cards_are_read_one_by_one() {
    let (mut s, id) = plain("vcf-hostile");
    let text = "\u{feff}BEGIN:VCARD\r\nUID:a\r\nFN:Ana\\nLima\u{202e}\r\nEMAIL:not an address\r\nEMAIL:ana@example.com\r\nNOTE:hi\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nUID:n\r\nTITLE:Nobody\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Cut\r\nBEGIN:VCARD\r\nUID:b\r\nFN:Ben\r\nEND:VCARD\r\nBEGIN:VCARD\r\nFN:Half";
    let (name, bytes) = ("p.vcf", text.as_bytes());
    let held = s.open_picked(name, bytes, Default::default()).unwrap();
    assert_eq!((held["count"].as_u64(), held["unreadable"].as_u64(), held["kind"].as_str()), (Some(2), Some(3), Some("contacts")), "{held}");
    assert_eq!(held["titles"], json!(["Ana Lima", "Ben"]));
    assert_eq!(s.add_picked(name, bytes, Default::default()).unwrap()["added"], 2, "as picked in a browser");
    let ana = &s.pim[&id].cards.iter().find(|c| c.card.uid == "a").unwrap().card;
    assert_eq!((ana.emails.len(), ana.note.as_str()), (1, "hi\nEMAIL: not an address"));
    let photo = Photo { media: "image/png".into(), base64: "AAAA".repeat(170_000) };
    let heavy = Card { photo: Some(photo), ..someone("h", "Heavy", "h@example.com") };
    let one = quatrelle_model::vcard::write(&heavy);
    let many: String = (0..110).map(|n| one.replace("UID:h", &format!("UID:h{n}")).replace("h@example.com", &format!("h{n}@example.com"))).collect();
    let scratch = TempFolder::new("vcf-heavy");
    let path = scratch.put("heavy.vcf", many.as_bytes());
    let first = add_path(&mut s, &path).unwrap();
    let (added, more) = (first["added"].as_u64().unwrap(), first["more"].as_u64().unwrap());
    assert!(added < 110 && added + more == 110, "so many bytes at once: {first}");
    assert_eq!(add_path(&mut s, &path).unwrap()["added"].as_u64(), Some(more), "then the rest");
}

/// Classic Outlook's two exports of one person, in French: the CSV has every address, with a
/// birthday of this century or the last by today's date, and its card, vCard 2.1, adds nobody and
/// goes out again as what any program reads.
#[test]
fn outlooks_two_exports_are_one_person() {
    let (mut s, id) = plain("vcf-outlook");
    let csv = "\u{feff}\"Prénom\",\"Nom\",\"Adresse de courrier\",\"Type de courrier\",\"Nom complet de l'adresse de courrier\",\"Anniversaire\",\"Notes\",\"Sexe\"\r\n\
\"Zoé\",\"Martin 8c\",\"zoe8c@studio.example\",\"SMTP\",\"Zoé Martin 8c (zoe8c@studio.example)\",\"3/4/80\",\"Une note\n\n\"\r\n\r\n";
    let (name, bytes) = ("contacts.CSV", csv.as_bytes());
    let held = s.open_picked(name, bytes, Default::default()).unwrap();
    assert_eq!(
        (held["count"].as_u64(), held["unreadable"].as_u64(), held["ignored"].as_array().map(Vec::len)),
        (Some(1), Some(0), Some(0)),
        "{held}"
    );
    s.add_picked(name, bytes, Default::default()).unwrap();
    let zoe = &s.people("Martin 8c")[0].card;
    assert_eq!((zoe.emails[0].value.as_str(), zoe.birthday.as_str(), zoe.note.as_str()), ("zoe8c@studio.example", "1980-04-03", "Une note"));

    let card = "BEGIN:VCARD\r\nVERSION:2.1\r\nN;LANGUAGE=fr;CHARSET=utf-8:Martin 8c;Zoé\r\nFN;CHARSET=utf-8:Zoé Martin 8c\r\nADR;WORK;PREF:;;1 rue du Four;Nantes;;44000;France\r\n\
LABEL;WORK;PREF;ENCODING=QUOTED-PRINTABLE:1 rue du Four=0D=0A=\r\n44000 Nantes=0D=0A=\r\nFrance\r\nEMAIL;PREF;INTERNET:zoe8c@studio.example\r\nEND:VCARD\r\n";
    let (name, bytes) = ("Zoé.vcf", card.as_bytes());
    assert_eq!(s.add_picked(name, bytes, Default::default()).unwrap()["already"], 1);
    s.pim_mut(&id).cards.clear();
    assert_eq!(s.add_picked(name, bytes, Default::default()).unwrap()["added"], 1);
    let scratch = TempFolder::new("vcf-outlook");
    let path = scratch.0.join("contacts.vcf");
    export(&mut s, &path, json!({}));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("LABEL;TYPE=WORK,PREF:1 rue du Four\\n44000 Nantes\\nFrance\r\n") && text.contains("VERSION:3.0\r\n"), "{text}");
    assert!(!text.contains("QUOTED") && !text.contains("CHARSET"), "{text}");
}
