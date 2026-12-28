// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: contact groups made, changed, copied and expanded. One whose card holds its
//! members is opened here, loops and all; one on Exchange keeps only what changed until it's
//! sent; one of a Microsoft 365 account stays on this computer; none is ever made or copied
//! without a member and unsaid.

use quatrelle_model::pim::{BookInfo, DavSync, LOCAL, StoredCard};
use quatrelle_model::vcard::{Card, GroupMember, member_changes};
use quatrelle_model::{Addressee, AddresseeKind, EmailAddress};

use super::*;
use crate::{Fetched, FieldId, GROUPS_BOOK};

mod seen;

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
    let (mut s, id) =
        session(name, json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}));
    let p = s.pim_mut(&id);
    p.carddav_home = Some("ews".into());
    p.books = vec![BookInfo { id: "ews:contacts".into(), name: "Contacts".into(), ..Default::default() }];
    let team = Card { uid: "G1".into(), name: "Team".into(), extra: vec!["KIND:group".into()], ..Default::default() };
    p.cards.push(StoredCard { book: "ews:contacts".into(), href: "contact:G1".into(), etag: "k1".into(), card: team, dirty: false });
    (s, id)
}

fn card<'a>(s: &'a Session, id: &str, uid: &str) -> &'a StoredCard {
    s.pim[id].cards.iter().find(|c| c.card.uid == uid).unwrap()
}

fn put(s: &mut Session, id: &str, uid: &str, name: &str, email: &str, extra: &[&str]) {
    let emails = if email.is_empty() { Vec::new() } else { vec![quatrelle_model::vcard::Typed { value: email.into(), kind: String::new() }] };
    let card = Card { uid: uid.into(), name: name.into(), emails, extra: extra.iter().map(|x| x.to_string()).collect(), ..Default::default() };
    s.pim_mut(id).cards.push(StoredCard { book: LOCAL.into(), href: String::new(), etag: String::new(), card, dirty: false });
}

/// What a field would put in the group's place.
fn expanded(s: &mut Session, who: &Addressee) -> (Vec<String>, bool, usize) {
    s.people_expand(None, who).unwrap();
    let home = s.expansion_home(None, who).unwrap();
    match s.expansion_now(&home, who) {
        Some(Fetched::Ready(x)) => (x.members.iter().map(|m| m.address.clone()).collect(), x.more, x.total),
        other => panic!("{other:?}"),
    }
}

/// Made, offered by its name, expanded, changed, its members read, deleted.
#[test]
fn a_group_on_this_computer_from_first_to_last() {
    let (mut s, id) = plain("group-here");
    put(&mut s, &id, "c-ana", "Ana Lima", "ana@studio.example", &[]);
    let made = s
        .run(
            "group.create",
            &json!({"name": " The\r\nteam ", "note": "Mondays", "members": [{"uid": "c-ana"}, "Bo Kim <bo@studio.example>", "ANA@studio.example"]}),
        )
        .unwrap();
    assert_eq!(made["members"], 2, "each address once");
    let uid = made["uid"].as_str().unwrap().to_string();
    assert_eq!(card(&s, &id, &uid).card.name, "The team");
    assert!(card(&s, &id, &uid).card.is_group() && !card(&s, &id, &uid).dirty);
    let who = s.kept_group(&uid).unwrap().who;
    assert!(s.address_book_now("all", "team").iter().any(|a| a.email == format!("group:{}", who.item_id)), "in the address book");
    let offered = s.people_suggest(FieldId { window: 9, name: "to" }, None, &quatrelle_model::addr::Accepts::RECIPIENTS, "tea");
    assert!(offered.iter().any(|x| x.who == who), "suggested: {offered:?}");
    assert_eq!(expanded(&mut s, &who), (vec!["ana@studio.example".into(), "bo@studio.example".into()], false, 2));
    // Changed: what isn't named stays.
    s.run("group.update", &json!({"uid": uid, "add": ["Li Wei <li@studio.example>"], "remove": ["BO@studio.example"]})).unwrap();
    assert_eq!(expanded(&mut s, &who).0, ["ana@studio.example", "li@studio.example"], "expanded anew");
    s.run("group.update", &json!({"uid": uid, "name": "Studio"})).unwrap();
    assert_eq!((card(&s, &id, &uid).card.name.as_str(), card(&s, &id, &uid).card.note.as_str()), ("Studio", "Mondays"));
    let m = s.run("group.members", &json!({"uid": uid})).unwrap();
    assert_eq!((m["state"].as_str(), m["members"].as_array().map(Vec::len)), (Some("ready"), Some(2)));
    s.run("contact.delete", &json!({"uid": uid})).unwrap();
    assert!(s.kept_groups(None).is_empty());
    assert!(s.people_expand(None, &who).is_err(), "gone: nothing to expand");
    done(s);
}

/// Groups that hold each other open once each; what can't be read is counted, never unsaid.
#[test]
fn groups_inside_groups_can_loop() {
    let (mut s, id) = plain("group-loop");
    put(&mut s, &id, "c1", "Ana", "ana@studio.example", &[]);
    put(&mut s, &id, "c2", "No address", "", &[]);
    put(&mut s, &id, "g1", "One", "", &["KIND:group", "MEMBER:urn:uuid:C1", "MEMBER:urn:uuid:g2", "MEMBER:urn:uuid:g1"]);
    put(&mut s, &id, "g2", "Two", "", &["KIND:group", "MEMBER:urn:uuid:g1", "MEMBER:mailto:bo@studio.example", "MEMBER:urn:uuid:c2"]);
    let who = s.kept_group("g1").unwrap().who;
    assert_eq!(expanded(&mut s, &who), (vec!["ana@studio.example".into(), "bo@studio.example".into()], false, 2));
    s.pim_mut(&id).cards.iter_mut().find(|c| c.card.uid == "g2").unwrap().card.extra.push("MEMBER:urn:uuid:elsewhere".into());
    s.save_pim(&id);
    assert_eq!(expanded(&mut s, &who), (vec!["ana@studio.example".into(), "bo@studio.example".into()], true, 3), "one more, said");
    // The rows of its window: a group in it is one line, taken out by its key.
    let rows = s.group_people("g1").unwrap().rows;
    assert_eq!(
        rows.iter().map(|r| (r.name.as_str(), r.address.as_str())).collect::<Vec<_>>(),
        [("Ana", "ana@studio.example"), ("Two", ""), ("One", "")]
    );
    // An empty name takes no one out, though a group in the group has no address.
    s.run("group.update", &json!({"uid": "g1", "remove": ["", " "]})).unwrap();
    assert_eq!(card(&s, &id, "g1").card.group_members().len(), 3);
    s.run("group.update", &json!({"uid": "g1", "remove": ["ana@studio.example", rows[2].key]})).unwrap();
    assert_eq!(card(&s, &id, "g1").card.group_members(), [GroupMember::Card("g2".into())]);
    done(s);
}

/// A great many groups each in the next, each with the same people: read within a bound.
#[test]
fn a_web_of_groups_is_read_within_a_bound() {
    let (mut s, id) = plain("group-web");
    let all: Vec<String> = (0..60).map(|i| format!("MEMBER:urn:uuid:g{i}")).collect();
    let people: Vec<String> = (0..1000).map(|i| format!("MEMBER:mailto:p{i}@studio.example")).collect();
    for i in 0..60 {
        let mut lines = vec!["KIND:group"];
        lines.extend(people.iter().chain(&all).map(String::as_str));
        put(&mut s, &id, &format!("g{i}"), "Web", "", &lines);
    }
    let who = s.kept_group("g0").unwrap().who;
    let (people, more, total) = expanded(&mut s, &who);
    assert_eq!((people.len(), more, total), (crate::MAX_SHOWN_MEMBERS, true, 1001), "past the bound: said");
    done(s);
}

#[test]
fn what_isnt_a_group_or_a_member_is_refused() {
    let (mut s, id) = plain("group-refused");
    put(&mut s, &id, "c1", "Ana", "ana@studio.example", &[]);
    put(&mut s, &id, "c2", "Bare", "", &[]);
    for params in [
        json!({"name": " \u{202E}\n"}),
        json!({"name": "x".repeat(256)}),
        json!({"name": "T", "note": "x".repeat(10_001)}),
        json!({"name": "T", "members": ["not an address"]}),
        json!({"name": "T", "members": [{"name": "Zoe", "email": "zo\u{202E}e@studio.example"}]}),
        json!({"name": "T", "members": [{"email": "a@studio.example\r\nEND:VCARD"}]}),
        json!({"name": "T", "members": [{"uid": "c2"}]}),
        json!({"name": "T", "members": (0..5001).map(|i| format!("p{i}@studio.example")).collect::<Vec<_>>()}),
        json!({"name": "T", "book": "nowhere"}),
    ] {
        assert!(s.run("group.create", &params).is_err(), "{}", params.to_string().chars().take(90).collect::<String>());
    }
    assert!(s.kept_groups(None).is_empty());
    assert!(s.run("group.update", &json!({"uid": "c1", "name": "X"})).is_err(), "a person");
    // One read cut from its server isn't written back.
    put(&mut s, &id, "big", "Big", "", &["KIND:group", "MEMBER:mailto:a@studio.example"]);
    s.pim_mut(&id).cards.iter_mut().for_each(|c| c.card.members_left_out = c.card.uid == "big");
    for (cmd, v) in [
        ("group.update", json!({"uid": "big", "name": "X"})),
        ("contact.update", json!({"uid": "big", "note": "X"})),
        ("group.copy", json!({"uid": "big", "book": LOCAL})),
    ] {
        assert!(s.run(cmd, &v).unwrap_err().to_string().contains("more members"), "{cmd}");
    }
    let who = s.kept_group("big").unwrap().who;
    assert!(expanded(&mut s, &who).1, "expanded in part, said");
    done(s);
}

/// On Exchange: only what changed waits to go, whatever the server's own members are; the
/// members known follow at once, and nothing of it is kept once sent.
#[test]
fn a_group_on_exchange_keeps_what_changed_until_sent() {
    let (mut s, id) = exchange("group-exchange");
    let who = s.kept_group("G1").unwrap().who;
    assert_eq!(s.run("group.members", &json!({"uid": "G1"})).unwrap()["state"], "loading");
    let person = |a: &str| Addressee::new("", a, AddresseeKind::Person);
    let answer = |s: &mut Session| {
        s.list_expanded(&id, String::new(), Some("G1".into()), vec![person("ana@contoso.example"), person("bo@contoso.example")], true, 3, None);
    };
    answer(&mut s);
    s.run("group.update", &json!({"uid": "G1", "remove": ["bo@contoso.example"], "add": ["Li <li@contoso.example>"]})).unwrap();
    let stored = card(&s, &id, "G1");
    assert!(stored.dirty);
    let (add, remove) = member_changes(&s.pim[&id].card_bases["contact:G1"].card, &stored.card);
    assert_eq!(
        (add.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), remove),
        (vec!["li@contoso.example"], vec!["bo@contoso.example".to_string()])
    );
    let want = (vec!["ana@contoso.example".to_string(), "li@contoso.example".into()], true, 3);
    assert_eq!(expanded(&mut s, &who), want, "at once, the one that can't be read still said");
    // Asked again before it's sent: the change is laid over the server's answer.
    s.forget_expansion(&id, "G1");
    s.people_expand(Some(&id), &who).unwrap();
    answer(&mut s);
    assert_eq!(expanded(&mut s, &who).0, want.0);
    // Put back and taken out again before it's sent: nothing more to send.
    s.run("group.update", &json!({"uid": "G1", "add": ["bo@contoso.example"], "remove": ["li@contoso.example"]})).unwrap();
    let (add, remove) = member_changes(&s.pim[&id].card_bases["contact:G1"].card, &card(&s, &id, "G1").card);
    assert!(add.is_empty() && remove == ["li@contoso.example"], "{add:?} {remove:?}");
    let sent = StoredCard { etag: "k2".into(), dirty: false, ..card(&s, &id, "G1").clone() };
    s.apply_dav(&id, &DavSync { carddav_home: Some("ews".into()), pushed_cards: vec![sent], ..Default::default() });
    let after = card(&s, &id, "G1");
    assert!(!after.dirty && after.card.group_members().is_empty() && after.card.is_group(), "the server says its members");
    assert!(s.pim[&id].card_bases.is_empty());
    assert!(s.expansion_now(&id, &who).is_none(), "asked again when wanted");
    done(s);
}

/// One made for Exchange and not sent yet is expanded here; once there, its old reference says
/// so rather than send to no one or to part.
#[test]
fn a_group_not_sent_to_exchange_yet_is_expanded_here() {
    let (mut s, id) = exchange("group-exchange-new");
    let uid = s.run("group.create", &json!({"name": "New", "members": ["ana@contoso.example"]})).unwrap()["uid"].as_str().unwrap().to_string();
    assert!(card(&s, &id, &uid).dirty && s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { .. })));
    let who = s.kept_group(&uid).unwrap().who;
    assert_eq!(expanded(&mut s, &who).0, ["ana@contoso.example"]);
    let sent = StoredCard { href: "contact:G7".into(), etag: "k".into(), dirty: false, ..card(&s, &id, &uid).clone() };
    let mut sync = DavSync { carddav_home: Some("ews".into()), ..Default::default() };
    sync.card_stored(card(&s, &id, &uid), sent);
    s.apply_dav(&id, &sync);
    assert_eq!(s.kept_group(&uid).unwrap().who.item_id, "G7");
    s.people_expand(Some(&id), &who).unwrap();
    assert!(matches!(s.expansion_now(&id, &who), Some(Fetched::Failed(_))));
    done(s);
}

/// Made by a server that kept only some of its members: the others are still here, to send at the
/// next sync, and the group is there once, though the server knows it by an id of its own.
#[test]
fn members_a_new_group_was_made_without_stay_to_send() {
    let (mut s, id) = exchange("group-exchange-partly");
    let uid = s.run("group.create", &json!({"name": "New", "members": ["ana@contoso.example", "bo@contoso.example"]})).unwrap()["uid"]
        .as_str()
        .unwrap()
        .to_string();
    let mut there = StoredCard { href: "contact:G7".into(), etag: "k".into(), dirty: false, ..card(&s, &id, &uid).clone() };
    there.card.remove_members(|m| matches!(m, GroupMember::Address(a) if a.email.starts_with("bo")));
    let mut listed = there.clone();
    listed.card.uid = "G7".into();
    listed.card.remove_members(|_| true);
    let read = DavSync {
        carddav_home: Some("ews".into()),
        books: Some(s.pim[&id].books.clone()),
        synced_books: vec!["ews:contacts".into()],
        ..Default::default()
    };
    let mut sync = DavSync { cards: vec![listed], ..read.clone() };
    sync.card_stored(card(&s, &id, &uid), there);
    s.apply_dav(&id, &sync);
    let left: Vec<&StoredCard> = s.pim[&id].cards.iter().filter(|c| c.href == "contact:G7").collect();
    assert!(left.len() == 1 && left[0].dirty, "{left:?}");
    let (add, remove) = member_changes(&s.pim[&id].card_bases["contact:G7"].card, &left[0].card);
    assert_eq!((add.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), remove.len()), (vec!["bo@contoso.example"], 0));
    // Sent again and not kept: the server's group is back, a copy of this one kept.
    let uid = left[0].card.uid.clone();
    let theirs = StoredCard { card: Card { extra: vec!["KIND:group".into()], ..left[0].card.clone() }, dirty: false, ..left[0].clone() };
    let sync = DavSync { cards: vec![theirs], cards_set_aside: vec![("ews:contacts".into(), uid)], ..read };
    s.apply_dav(&id, &sync);
    let left: Vec<&StoredCard> = s.pim[&id].cards.iter().filter(|c| c.href == "contact:G7").collect();
    assert!(left.len() == 1 && !left[0].dirty && left[0].card.group_members().is_empty(), "{left:?}");
    done(s);
}

/// A member's name can't pass for another's address, nor hide what it is; one without a usable
/// address is counted.
#[test]
fn members_a_server_gives_dont_deceive() {
    let (mut s, id) = exchange("group-hostile");
    let who = s.kept_group("G1").unwrap().who;
    s.people_expand(Some(&id), &who).unwrap();
    let m = |n: &str, a: &str| Addressee::new(n, a, AddresseeKind::Person);
    let members =
        vec![m("ana@contoso.example", "evil@other.example"), m("A\u{202E}na\r\n", "ana@contoso.example"), m("X", "x\u{200B}y@contoso.example")];
    s.list_expanded(&id, String::new(), Some("G1".into()), members, false, 3, None);
    let Some(Fetched::Ready(x)) = s.expansion_now(&id, &who) else { panic!() };
    let got: Vec<_> = x.members.iter().map(|m| (m.name.as_str(), m.address.as_str())).collect();
    assert_eq!((got, x.more), (vec![("", "evil@other.example"), ("Ana", "ana@contoso.example")], true));
    done(s);
}

/// Microsoft 365: on this computer, kept through a sync, never sent there.
#[test]
fn a_microsoft_365_accounts_group_stays_on_this_computer() {
    let (mut s, id) = plain("group-graph");
    s.accounts.iter_mut().for_each(|a| a.config.graph = Some(Default::default()));
    let p = s.pim_mut(&id);
    p.carddav_home = Some("graph".into());
    p.books = vec![BookInfo { id: "graph:contacts".into(), name: "Contacts".into(), ..Default::default() }];
    let made = s.run("group.create", &json!({"name": "Team", "members": ["ana@studio.example"], "book": "graph:contacts"})).unwrap();
    assert_eq!(made["book"], GROUPS_BOOK);
    let uid = made["uid"].as_str().unwrap().to_string();
    assert!(!card(&s, &id, &uid).dirty);
    assert_eq!(s.main_book(&id).unwrap().id, "graph:contacts", "new contacts still go to the server's");
    s.pim_mut(&id).books.reverse();
    assert_eq!(s.main_book(&id).unwrap().id, "graph:contacts", "wherever the groups' book stands");
    for cmd in ["contact.move", "group.copy"] {
        assert!(s.run(cmd, &json!({"uid": uid, "book": "graph:contacts"})).unwrap_err().to_string().contains("Microsoft 365"), "{cmd}");
    }
    s.apply_dav(
        &id,
        &DavSync {
            carddav_home: Some("graph".into()),
            books: Some(vec![BookInfo { id: "graph:contacts".into(), name: "Contacts".into(), ..Default::default() }]),
            synced_books: vec!["graph:contacts".into()],
            ..Default::default()
        },
    );
    assert!(s.kept_group(&uid).is_some_and(|g| g.book == GROUPS_BOOK) && s.pim[&id].books.iter().any(|b| b.id == GROUPS_BOOK));
    done(s);
}

/// Copied or moved to another account, its members go by their addresses, all of them or the
/// group doesn't go.
#[test]
fn a_group_goes_elsewhere_whole_or_not_at_all() {
    let (mut s, id) = plain("group-copy");
    let other = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.pim_mut(&other);
    put(&mut s, &id, "c1", "Ana", "ana@studio.example", &[]);
    put(&mut s, &id, "g1", "One", "", &["KIND:group", "MEMBER:urn:uuid:c1", "MEMBER:mailto:bo@studio.example"]);
    let made = s.run("group.copy", &json!({"uid": "g1", "account": other, "book": LOCAL})).unwrap();
    let copy = card(&s, &other, made["uid"].as_str().unwrap());
    assert!(copy.card.group_members().iter().all(|m| matches!(m, GroupMember::Address(_))) && copy.card.group_members().len() == 2);
    assert_ne!(copy.card.uid, "g1");
    // One member that isn't here: neither copied nor moved out, and said.
    s.pim_mut(&id).cards.iter_mut().find(|c| c.card.uid == "g1").unwrap().card.extra.push("MEMBER:tel:+33-1".into());
    for cmd in ["group.copy", "contact.move"] {
        assert!(s.run(cmd, &json!({"uid": "g1", "account": other, "book": LOCAL})).unwrap_err().to_string().contains("left out"), "{cmd}");
    }
    let here = s.run("group.copy", &json!({"uid": "g1", "book": LOCAL})).unwrap();
    assert_eq!(card(&s, &id, here["uid"].as_str().unwrap()).card.group_members().len(), 3, "within its account, as it is");
    s.pim_mut(&id).cards.iter_mut().find(|c| c.card.uid == "g1").unwrap().card.extra.pop();
    let moved = s.run("contact.move", &json!({"uid": "g1", "account": other, "book": LOCAL})).unwrap();
    assert_eq!(card(&s, &other, moved["uid"].as_str().unwrap()).card.group_members().len(), 2);
    done(s);
}

/// Within an account too, a group goes to its Exchange server with every member or stays: there it
/// has their addresses alone. One with more members than are read here goes nowhere: the others
/// would go with the copy it leaves.
#[test]
fn a_group_moved_within_its_account_loses_no_one() {
    let (mut s, id) = exchange("group-move-within");
    let books = [LOCAL, "ews:contacts"].map(|b| BookInfo { id: b.into(), name: b.into(), ..Default::default() });
    s.pim_mut(&id).books = books.to_vec();
    put(&mut s, &id, "c1", "Ana", "ana@studio.example", &[]);
    put(&mut s, &id, "c2", "No address", "", &[]);
    put(&mut s, &id, "g1", "One", "", &["KIND:group", "MEMBER:urn:uuid:c1", "MEMBER:urn:uuid:c2"]);
    let went = s.run("contact.move", &json!({"uid": "g1", "book": "ews:contacts"}));
    assert!(went.unwrap_err().to_string().contains("left out"));
    assert_eq!(card(&s, &id, "g1").card.group_members().len(), 2, "where it was, whole");
    s.pim_mut(&id).cards.iter_mut().find(|c| c.card.uid == "g1").unwrap().card.extra.pop();
    s.run("contact.move", &json!({"uid": "g1", "book": "ews:contacts"})).unwrap();
    assert_eq!(card(&s, &id, "g1").card.group_members(), [GroupMember::Address(EmailAddress::new("Ana", "ana@studio.example"))]);
    done(s);
    let (mut s, id) = plain("group-move-many");
    let books = [LOCAL, "/dav/book/"].map(|b| BookInfo { id: b.into(), name: b.into(), ..Default::default() });
    s.pim_mut(&id).books = books.to_vec();
    put(&mut s, &id, "big", "Many", "", &["KIND:group", "MEMBER:mailto:bo@studio.example"]);
    let c = s.pim_mut(&id).cards.iter_mut().find(|c| c.card.uid == "big").unwrap();
    (c.book, c.href, c.card.members_left_out) = ("/dav/book/".into(), "/dav/book/big.vcf".into(), true);
    assert!(s.run("contact.move", &json!({"uid": "big", "book": LOCAL})).unwrap_err().to_string().contains("more members"));
    assert!(s.pim[&id].deleted.is_empty());
    done(s);
}

/// What an AI agent asks of a group waits for the person's word.
#[test]
fn an_agent_asks_before_a_group_changes() {
    for id in ["group.create", "group.update", "group.copy", "contact.delete"] {
        assert!(crate::cmd::registry().get(id).is_some_and(|c| c.asks.is_some()), "{id}");
    }
}
