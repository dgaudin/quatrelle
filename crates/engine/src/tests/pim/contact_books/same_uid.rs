// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: two contacts under one uid, in two accounts (an address book copied from one
//! server to another) or in two address books of one. What's done to one is done to that one
//! alone, each account's taken in turn: whichever a look-up by uid would find first, one of the
//! two turns fails when the other's is taken.

use quatrelle_model::vcard::Typed;

use super::*;

mod every_order;
mod groups;
mod on_its_way;
mod sync;

/// The uid the contacts share.
const UID: &str = "ana-1";
/// The address book of each account's server.
const HOMES: [&str; 2] = ["https://dav.studio.example/card/ana/", "https://dav.lab.example/card/ana/"];

/// The book `n` (`a`, `b`) of the account `at`'s server.
fn book(at: usize, n: &str) -> String {
    format!("{}{n}/", HOMES[at])
}

/// Two accounts with an address book server each, two books in each (`a` and `b`): Ana is in the
/// first book of both under one uid, with an address of each account's.
fn twins(name: &str) -> (Session, [String; 2]) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let ids = ["ana@studio.example", "ana@lab.example"]
        .map(|email| s.run("account.add", &json!({"email": email, "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string());
    s.take_jobs();
    for (at, id) in ids.iter().enumerate() {
        let p = s.pim_mut(id);
        p.carddav_home = Some(HOMES[at].into());
        p.books = [("a", "Contacts"), ("b", "Clients")]
            .map(|(n, name)| BookInfo { id: book(at, n), name: name.into(), ctag: "c1".into(), ..Default::default() })
            .to_vec();
        p.cards = vec![stored(at, "a", UID, ["Ana at the studio", "Ana at the lab"][at])];
    }
    (s, ids)
}

/// A contact on the server of the account `at`, in its book `n`.
fn stored(at: usize, n: &str, uid: &str, name: &str) -> StoredCard {
    let emails = vec![Typed { value: format!("{}@{at}{n}.example", name.replace(' ', ".").to_lowercase()), kind: "work".into() }];
    let card = Card { uid: uid.into(), name: name.into(), emails, ..Default::default() };
    StoredCard { book: book(at, n), href: format!("{}{uid}.vcf", book(at, n)), etag: "e1".into(), card, dirty: false }
}

/// What a command takes for the contact shown as `name`, as `contact.list` gives it.
fn named(s: &mut Session, name: &str) -> String {
    let list = s.run("contact.list", &json!({})).unwrap();
    let row = list.as_array().unwrap().iter().find(|r| r["name"] == name).unwrap_or_else(|| panic!("{name} listed: {list}"));
    row["ref"].as_str().or(row["uid"].as_str()).unwrap().to_string()
}

fn cards<'a>(s: &'a Session, id: &str) -> &'a [StoredCard] {
    &s.pim[id].cards
}

const NAMES: [&str; 2] = ["Ana at the studio", "Ana at the lab"];

/// Changed, categorized, made private, flagged, given a picture, moved to another book, deleted:
/// each does it to the contact named, and the other account's stays as it was, its server told
/// nothing.
#[test]
fn what_is_done_to_one_of_two_contacts_leaves_the_other_alone() {
    let png = format!("data:image/png;base64,{}", quatrelle_model::vcard::base64_encode(b"\x89PNG\r\n\x1a\n"));
    for at in [0, 1] {
        let commands: [(&str, Value); 7] = [
            ("contact.update", json!({"note": "Mixes on Fridays"})),
            ("contact.update", json!({"photo": png})),
            ("contact.categorize", json!({"category": "Golf"})),
            ("contact.private", json!({"on": true})),
            ("contact.flag", json!({"due": "today"})),
            ("contact.move", json!({"book": book(at, "b")})),
            ("contact.delete", json!({})),
        ];
        for (n, (command, mut params)) in commands.into_iter().enumerate() {
            let (mut s, ids) = twins(&format!("twins-{at}-{n}"));
            let other = s.pim[&ids[1 - at]].clone();
            let before = cards(&s, &ids[at])[0].clone();
            params["ref"] = json!(named(&mut s, NAMES[at]));
            s.run(command, &params).unwrap_or_else(|e| panic!("{command} {params}: {e}"));
            assert_eq!(s.pim[&ids[1 - at]], other, "{command} on {}'s: the other account's is as it was", NAMES[at]);
            let mine = &s.pim[&ids[at]];
            match command {
                "contact.delete" => {
                    assert!(mine.cards.is_empty(), "{command}: {:?}", mine.cards);
                    assert_eq!(mine.deleted.iter().map(|t| t.href.as_str()).collect::<Vec<_>>(), [before.href.as_str()]);
                }
                "contact.flag" => {
                    let flagged: Vec<&String> = s.prefs.contact_flags.keys().collect();
                    assert!(flagged.len() == 1 && flagged[0].starts_with(ids[at].as_str()), "{flagged:?}");
                }
                _ => assert!(mine.cards.len() == 1 && mine.cards[0].dirty && mine.cards[0] != before, "{command}: {:?}", mine.cards),
            }
            let told: Vec<String> =
                s.take_jobs().into_iter().filter_map(|j| if let Job::SyncDav { account } = j { Some(account) } else { None }).collect();
            assert!(!told.contains(&ids[1 - at]), "{command}: the other's server told");
            done(s);
        }
    }
}

/// Forwarded, attached, saved as a PDF: the contact named, and in a list of people, each.
#[test]
fn each_of_two_contacts_is_forwarded_and_printed() {
    let (mut s, _) = twins("twins-print");
    let [first, second] = NAMES.map(|n| named(&mut s, n));
    for (name, who) in NAMES.iter().zip([&first, &second]) {
        assert_eq!(s.run("contact.forward", &json!({"ref": who})).unwrap()["attached"], format!("{name}.vcf"));
        let doc = format!("{:?}", s.printout("contact.exportPdf", &json!({"ref": who})).unwrap());
        assert!(doc.contains(name), "{name}: {doc}");
        let file = s.item_attachment(crate::ItemKind::Contact, who).unwrap();
        assert!(String::from_utf8_lossy(&file.data).contains(&format!("FN:{name}")), "{name}");
    }
    let doc = format!("{:?}", s.printout("people.exportPdf", &json!({"refs": [second, first]})).unwrap());
    let at = NAMES.map(|n| doc.find(n).unwrap_or_else(|| panic!("{n} in the list: {doc}")));
    assert!(at[1] < at[0], "both, in the order given");
    done(s);
}

/// A uid alone, two contacts having it: refused, saying which accounts have them, and nothing is
/// changed. A uid one contact alone has goes on being enough.
#[test]
fn a_uid_two_contacts_have_is_refused_naming_their_accounts() {
    let (mut s, ids) = twins("twins-refused");
    s.pim_mut(&ids[1]).cards.push(stored(1, "a", "bo-1", "Bo Berg"));
    let before = [s.pim[&ids[0]].clone(), s.pim[&ids[1]].clone()];
    let commands = [
        ("contact.update", json!({"note": "x"})),
        ("contact.delete", json!({})),
        ("contact.categorize", json!({"category": "Golf"})),
        ("contact.private", json!({})),
        ("contact.flag", json!({"due": "today"})),
        ("contact.move", json!({"book": book(0, "b")})),
        ("contact.move", json!({"book": book(1, "b"), "account": ids[1]})),
        ("contact.forward", json!({})),
        ("contact.photo", json!({})),
        ("contact.saveFile", json!({"index": 0, "path": "nowhere"})),
        ("contact.exportPdf", json!({"path": "nowhere"})),
        ("people.exportPdf", json!({"uids": [UID], "path": "nowhere"})),
        ("group.create", json!({"name": "Team", "members": [{"uid": UID}]})),
    ];
    for (command, mut params) in commands {
        params["uid"] = json!(UID);
        let e = s.run(command, &params).expect_err(command).to_string();
        assert!(e.contains("ana@studio.example") && e.contains("ana@lab.example"), "{command}: {e}");
        assert_eq!([&s.pim[&ids[0]], &s.pim[&ids[1]]], [&before[0], &before[1]], "{command}");
    }
    assert!(s.prefs.contact_flags.is_empty() && s.compose.is_none());
    s.run("contact.update", &json!({"uid": "bo-1", "note": "x"})).unwrap();
    s.run("contact.delete", &json!({"uid": "bo-1"})).unwrap();
    done(s);
}

/// `contact.list` says which is whose; a reference is good for as long as its contact is where it
/// says, and never becomes the other's.
#[test]
fn a_reference_is_never_anothers() {
    let (mut s, ids) = twins("twins-reference");
    let list = s.run("contact.list", &json!({})).unwrap();
    let rows: Vec<(&str, &str, &str)> =
        list.as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap(), r["account"].as_str().unwrap(), r["uid"].as_str().unwrap())).collect();
    let mut want = [(NAMES[0], ids[0].as_str(), UID), (NAMES[1], ids[1].as_str(), UID)];
    want.sort_unstable_by_key(|w| w.0);
    assert_eq!(rows, want);
    // Deleted, then again: the other's isn't.
    let first = named(&mut s, NAMES[0]);
    s.run("contact.delete", &json!({"ref": first})).unwrap();
    assert!(s.run("contact.delete", &json!({"ref": first})).is_err());
    assert_eq!(cards(&s, &ids[1]).len(), 1, "the other's stays");
    // One left: its uid alone is enough again, and it answers to nothing else.
    assert_eq!(s.contact_ref(UID).as_deref(), Some(named(&mut s, NAMES[1]).as_str()));
    // A card whose uid reads as the reference of one gone isn't taken for it, nor for one here, by
    // the look-ups (a command's `uid` is a uid: `a_uid_written_as_a_reference_names_its_own_contact`).
    for (n, uid) in [first.clone(), s.contact_ref(UID).unwrap()].into_iter().enumerate() {
        s.pim_mut(&ids[0]).cards.push(stored(0, "b", &uid, &format!("Mallory {n}")));
        let named = s.person_ref(&uid).map(|p| p.card.display());
        assert_eq!(named.as_deref(), [None, Some(NAMES[1])][n], "{uid}");
        let own = self::named(&mut s, &format!("Mallory {n}"));
        assert_eq!(s.person_ref(&own).map(|p| p.card.display()), Some(format!("Mallory {n}")), "by its own");
    }
    // One uid twice in one book, which no server allows: each can still be deleted, one at a time.
    s.pim_mut(&ids[1]).cards.push(stored(1, "a", UID, NAMES[1]));
    for left in [1, 0] {
        let who = named(&mut s, NAMES[1]);
        s.run("contact.delete", &json!({"ref": who})).unwrap();
        assert_eq!(cards(&s, &ids[1]).len(), left);
    }
    done(s);
}

/// Copied to the other account's book, a contact made under a uid of its own; made again where it
/// is, one alone.
#[test]
fn a_contact_made_doesnt_take_anothers_place() {
    let (mut s, ids) = twins("twins-made");
    let card = Card { uid: UID.into(), name: "Ana again".into(), ..Default::default() };
    s.create_card_in(Some(&ids[0]), Some(&book(0, "b")), card.clone()).unwrap();
    assert_eq!(cards(&s, &ids[0]).len(), 2, "the one of the other book stays");
    s.create_card_in(Some(&ids[0]), Some(&book(0, "b")), card).unwrap();
    assert_eq!((cards(&s, &ids[0]).len(), cards(&s, &ids[1]).len()), (2, 1));
    done(s);
}

/// The flags saved before are still their contacts', and one taken off a contact stays on the
/// other of its account: they were kept by account and uid.
#[test]
fn flags_kept_before_are_read_and_part_with_their_contacts() {
    let (mut s, ids) = twins("twins-flags");
    s.pim_mut(&ids[0]).cards.push(stored(0, "b", UID, "Ana of the clients"));
    let saved = json!({"contactFlags": {format!("{}\u{1f}{UID}", ids[0]): {"due": "2026-12-04"}}});
    s.prefs = serde_json::from_value(saved).unwrap();
    let who = [NAMES[0], "Ana of the clients", NAMES[1]].map(|n| named(&mut s, n));
    let flagged = |s: &Session| who.clone().map(|w| s.contact_flag(&w).is_some());
    assert_eq!(flagged(&s), [true, true, false], "the account's, whichever it was");
    s.run("contact.flag", &json!({"ref": who[1], "on": false})).unwrap();
    assert_eq!(flagged(&s), [true, false, false]);
    // Kept with the preferences, and with the contact when it's alone again, or moves.
    s.prefs = serde_json::from_value(serde_json::to_value(&s.prefs).unwrap()).unwrap();
    assert_eq!(flagged(&s), [true, false, false]);
    s.run("contact.delete", &json!({"ref": who[1]})).unwrap();
    assert_eq!(flagged(&s), [true, false, false]);
    let moved = s.run("contact.move", &json!({"ref": who[0], "book": book(0, "b")})).unwrap();
    assert_eq!(moved["uid"], UID, "nobody of that uid there");
    assert_eq!(moved["ref"].as_str(), Some(named(&mut s, NAMES[0]).as_str()));
    assert!(s.contact_flag(moved["ref"].as_str().unwrap()).is_some());
    s.run("contact.flag", &json!({"ref": moved["ref"], "on": false})).unwrap();
    assert!(s.prefs.contact_flags.is_empty(), "{:?}", s.prefs.contact_flags);
    done(s);
}

/// One mailbox read by two accounts: each contact is there twice, by one item's id. The picture
/// asked for by one is its own, and one set on it here isn't the other's.
#[test]
fn a_picture_is_the_contacts_it_was_asked_for() {
    let mut s = Session::open(Some(temp("twins-photo")), quatrelle_model::dates::Clock::new(NOW, 0));
    let ids = ["ana@contoso.example", "bo@contoso.example"].map(|email| {
        let v = json!({"email": email, "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"});
        s.run("account.add", &v).unwrap()["account"].as_str().unwrap().to_string()
    });
    for (at, id) in ids.iter().enumerate() {
        let p = s.pim_mut(id);
        p.carddav_home = Some("ews".into());
        p.books = vec![BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() }];
        let card = Card { uid: "C1".into(), name: NAMES[at].into(), ..Default::default() };
        p.cards = vec![StoredCard { book: "ews:contacts".into(), href: "contact:C1".into(), etag: "k".into(), card, dirty: false }];
    }
    let who = NAMES.map(|n| named(&mut s, n));
    let shown = |s: &Session, at: usize| s.card_photo(s.person_ref(&who[at]).unwrap()).and_then(|p| p.bytes(1024));
    let came = |data: &[u8]| quatrelle_model::Event::Photo {
        email: String::new(),
        contact: Some("C1".into()),
        media: "image/jpeg".into(),
        data: data.to_vec(),
        error: None,
    };
    for at in [0, 1] {
        s.take_jobs();
        s.run("contact.photo", &json!({"ref": who[at]})).unwrap();
        let asked = s.take_jobs();
        if at == 0 {
            assert!(asked.iter().any(|j| matches!(j, Job::FetchPhoto { account, .. } if *account == ids[0])), "of its account: {asked:?}");
        }
        s.apply(came(&[0xFF, 0xD8, 0xFF, 1]));
        assert_eq!(shown(&s, at), Some(vec![0xFF, 0xD8, 0xFF, 1]), "{at}: not left waiting");
    }
    let own = format!("data:image/jpeg;base64,{}", quatrelle_model::vcard::base64_encode(&[0xFF, 0xD8, 0xFF, 2]));
    s.run("contact.update", &json!({"ref": who[1], "photo": own})).unwrap();
    assert_eq!((shown(&s, 0), shown(&s, 1)), (Some(vec![0xFF, 0xD8, 0xFF, 1]), Some(vec![0xFF, 0xD8, 0xFF, 2])));
    done(s);
}

/// With an account kept from AI agents, theirs is never touched by one: not by its reference, nor
/// by a uid both have, which names the other's alone for an agent, and says nothing of it.
#[test]
fn an_agent_never_reaches_the_contact_of_an_account_kept_from_it() {
    let (mut s, ids) = twins("twins-agent");
    s.pim_mut(&ids[1]).cards.push(stored(1, "a", "bo-1", "Bo Berg"));
    let hidden = named(&mut s, NAMES[1]);
    s.prefs.agents_run = true;
    s.prefs.agents_hidden = vec![ids[1].clone()];
    let e = s.agent_may_run("contact.categorize", &json!({"ref": hidden, "category": "Golf"})).unwrap_err();
    assert!(e.contains("kept from AI agents"), "{e}");
    let before = s.pim[&ids[1]].clone();
    for (key, who) in [("ref", hidden.as_str()), ("uid", "bo-1")] {
        let e = s.run_for_agent("contact.categorize", &json!({key: who, "category": "Golf"})).unwrap_err().to_string();
        assert!(e.contains("no contact") && !e.contains("lab.example"), "{e}");
        assert!(s.run_for_agent("contact.photo", &json!({key: who})).is_err());
    }
    s.run_for_agent("contact.categorize", &json!({"uid": UID, "category": "Golf"})).unwrap();
    assert_eq!(s.pim[&ids[1]], before);
    assert_eq!(cards(&s, &ids[0])[0].card.categories, ["Golf"]);
    done(s);
}

/// A card whose uid is written as another contact's reference: its uid names itself, never the
/// other, whatever it comes by, a server or a file, and it isn't changed for it.
#[test]
fn a_uid_written_as_a_reference_names_its_own_contact() {
    for by in ["sync", "file"] {
        let (mut s, ids) = twins(&format!("twins-written-{by}"));
        let victim = named(&mut s, NAMES[0]);
        let forged = stored(0, "b", &victim, "Mallory");
        if by == "sync" {
            let sync = DavSync {
                carddav_home: Some(HOMES[0].into()),
                books: Some(s.pim[&ids[0]].books.clone()),
                synced_books: vec![book(0, "b")],
                cards: vec![forged],
                ..Default::default()
            };
            s.apply_dav(&ids[0], &sync);
        } else {
            let path = std::env::temp_dir().join(format!("quatrelle-twins-written-{}.vcf", std::process::id()));
            std::fs::write(&path, quatrelle_model::vcard::write(&forged.card)).unwrap();
            let added = s.run("file.add", &json!({"path": path.display().to_string(), "account": ids[0], "place": book(0, "b")}));
            let _ = std::fs::remove_file(&path);
            added.unwrap();
        }
        let before = s.pim[&ids[0]].cards.iter().find(|c| c.card.name == NAMES[0]).unwrap().clone();
        let there = |s: &Session| s.pim[&ids[0]].cards.iter().find(|c| c.card.name == "Mallory").cloned();
        assert_eq!(there(&s).unwrap().card.uid, victim, "{by}: its uid as it came");
        s.run("contact.categorize", &json!({"uid": victim, "category": "Golf"})).unwrap();
        assert_eq!(there(&s).unwrap().card.categories, ["Golf"], "{by}");
        s.run("contact.delete", &json!({"uid": victim})).unwrap();
        assert!(there(&s).is_none(), "{by}");
        assert_eq!(s.pim[&ids[0]].cards, [before], "{by}: the other as it was");
        done(s);
    }
}

/// On a CardDAV server a picture is in its card: one set on a contact is never shown, nor written
/// to a file, as that of the other its account has under its uid.
#[test]
fn a_picture_set_on_one_isnt_the_others() {
    let (mut s, ids) = twins("twins-picture");
    s.pim_mut(&ids[0]).cards.push(stored(0, "b", UID, "Ana of the clients"));
    let jpeg = [0xFF, 0xD8, 0xFF, 7];
    let who = named(&mut s, NAMES[0]);
    s.update_card_picture(&who, true, |c| c.set_photo(Some(("jpeg", &jpeg)))).unwrap();
    let other = named(&mut s, "Ana of the clients");
    let shown = |s: &Session, who: &str| s.card_photo(s.person_ref(who).unwrap()).and_then(|p| p.bytes(1024));
    assert_eq!((shown(&s, &who), shown(&s, &other)), (Some(jpeg.to_vec()), None));
    let mut file = Vec::new();
    s.write_contacts_vcf("Ana of the clients", Some(&ids[0]), Some(&book(0, "b")), &mut file).unwrap();
    let text = String::from_utf8(file).unwrap();
    assert!(text.contains("FN:Ana of the clients") && !text.contains("PHOTO"), "{text}");
    done(s);
}

/// A list of people an agent prints, a uid of it being that of a contact it's kept from too: the
/// one it may see is printed.
#[test]
fn an_agent_prints_the_one_it_may_see() {
    let (mut s, ids) = twins("twins-agent-print");
    s.prefs.agents_hidden = vec![ids[1].clone()];
    let path = std::env::temp_dir().join(format!("quatrelle-twins-{}.pdf", std::process::id()));
    let printed = s.run_for_agent("people.exportPdf", &json!({"uids": [UID], "path": path.display().to_string()}));
    let _ = std::fs::remove_file(&path);
    printed.unwrap();
    done(s);
}

/// What a command takes: a `ref` is a reference alone, and one that isn't its `uid`'s is refused.
#[test]
fn a_ref_is_a_reference_and_agrees_with_the_uid() {
    let (mut s, ids) = twins("twins-params");
    s.pim_mut(&ids[0]).cards.push(stored(0, "a", "bo-1", "Bo Berg"));
    let who = named(&mut s, NAMES[0]);
    for bad in [json!({"ref": "bo-1"}), json!({"ref": who, "uid": "bo-1"}), json!({"ref": "", "uid": "bo-1"}), json!({}), json!({"uid": 5})] {
        assert!(matches!(s.run("contact.delete", &bad), Err(crate::CmdError::Params(_))), "{bad}");
    }
    assert!(s.printout("people.exportPdf", &json!({"refs": [who, "bo-1"]})).is_err(), "nor is one left out of a list without a word");
    assert_eq!(cards(&s, &ids[0]).len(), 2);
    s.run("contact.delete", &json!({"ref": who, "uid": UID})).unwrap();
    assert_eq!((cards(&s, &ids[0]).len(), cards(&s, &ids[1]).len()), (1, 1));
    done(s);
}
