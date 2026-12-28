// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact group made and changed on Exchange: only what changed here is written, the members
//! Quatrelle can't read and those others added stay, a change made elsewhere meanwhile isn't
//! written over, and what the server refuses or doesn't keep is said.

use quatrelle_model::EmailAddress;
use quatrelle_model::pim::{BookInfo, DavSync};
use quatrelle_model::vcard::Card;

use super::*;

/// A group as Outlook keeps it: two people, a public folder and a member kept as a MAPI entry,
/// neither with an internet address.
const TEAM: &str = "<t:DistributionList><t:Body BodyType=\"Text\">Lundi</t:Body><t:DisplayName>Équipe</t:DisplayName><t:Members>\
     <t:Member Key=\"m0\"><t:Mailbox><t:Name>Ana</t:Name><t:EmailAddress>ana@contoso.example</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType><t:MailboxType>Mailbox</t:MailboxType></t:Mailbox></t:Member>\
     <t:Member Key=\"m1\"><t:Mailbox><t:Name>Archives</t:Name><t:RoutingType>EX</t:RoutingType><t:MailboxType>PublicFolder</t:MailboxType></t:Mailbox></t:Member>\
     <t:Member Key=\"m2\"><t:Mailbox><t:Name>Vieux</t:Name><t:EmailAddress>/o=Contoso/cn=vieux</t:EmailAddress><t:RoutingType>MAPIPDL</t:RoutingType></t:Mailbox></t:Member>\
     <t:Member Key=\"m3\"><t:Mailbox><t:Name>Bo</t:Name><t:EmailAddress>bo@contoso.example</t:EmailAddress><t:RoutingType>SMTP</t:RoutingType><t:MailboxType>OneOff</t:MailboxType></t:Mailbox></t:Member>\
     </t:Members></t:DistributionList>";

fn el(xml: &str) -> El {
    parse(xml).kids[0].clone()
}

fn mailbox(group: &str) -> Data {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.pim.push(("G1".into(), contacts, el(group)));
    d
}

fn client(url: &str) -> crate::ews::Client {
    crate::ews::Client::connect(url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap()
}

/// The group read, and changed as the engine records it: what was added in the card alone, what
/// was taken out in its base alone.
fn changed(first: &DavSync, name: &str, note: &str, add: &[&str], remove: &[&str]) -> Pim {
    let read = first.cards.iter().find(|k| k.href == "contact:G1").expect("read").clone();
    let people = |l: &[&str]| l.iter().map(|a| EmailAddress::new("", *a)).collect::<Vec<_>>();
    let mut base = read.card.clone();
    base.add_members(&people(remove));
    let mut card = Card { name: name.into(), note: note.into(), ..read.card.clone() };
    card.add_members(&people(add));
    let mut pim = Pim { books: first.books.clone().unwrap(), ..Default::default() };
    pim.card_bases.insert(read.href.clone(), CardBase { book: read.book.clone(), card: base });
    pim.cards.push(StoredCard { card, dirty: true, ..read });
    pim
}

/// The names of the group's members on the server.
fn names(server: &crate::fakes::fake_ews::Server) -> Vec<String> {
    let data = server.data.lock().unwrap();
    let (_, _, el) = data.pim.iter().find(|(_, _, el)| el.name == "DistributionList").expect("there");
    let members = el.child("Members").map(|l| l.kids.clone()).unwrap_or_default();
    members.iter().filter_map(|m| m.child("Mailbox")?.text_of("Name").map(str::to_string)).collect()
}

fn field(server: &crate::fakes::fake_ews::Server, name: &str) -> String {
    let data = server.data.lock().unwrap();
    data.pim.iter().find(|(id, _, _)| id == "G1").and_then(|(_, _, el)| el.text_of(name)).unwrap_or_default().to_string()
}

#[test]
fn only_what_changed_in_a_group_is_written() {
    let server = serve(mailbox(TEAM));
    let c = client(&server.url);
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let pim = changed(&first, "Équipe 2", "Mardi", &["li@contoso.example", "ana@contoso.example"], &["bo@contoso.example", "nobody@contoso.example"]);
    let second = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert!(second.errors.is_empty() && second.cards_set_aside.is_empty(), "{:?}", second.errors);
    assert_eq!(
        names(&server),
        ["Ana", "Archives", "Vieux", "li@contoso.example"],
        "those that can't be read stay; one there already isn't added twice"
    );
    assert_eq!((field(&server, "DisplayName"), field(&server, "Body")), ("Équipe 2".into(), "Mardi".into()));
    assert_eq!(second.pushed_cards.iter().map(|k| (k.href.as_str(), k.dirty)).collect::<Vec<_>>(), [("contact:G1", false)]);
}

/// Changed elsewhere between its reading and its writing: read again, both changes there. Its
/// name and note changed on both sides: the server's stay, said.
#[test]
fn a_change_made_elsewhere_meanwhile_isnt_written_over() {
    let server = serve(mailbox(TEAM));
    let c = client(&server.url);
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let theirs = TEAM.replace("Équipe<", "Atelier<").replace("Lundi", "Jeudi").replace(
        "</t:Members>",
        "<t:Member Key=\"m9\"><t:Mailbox><t:Name>Eva</t:Name><t:EmailAddress>eva@contoso.example</t:EmailAddress></t:Mailbox></t:Member></t:Members>",
    );
    server.data.lock().unwrap().changed_since.push(("G1".into(), el(&theirs)));
    let pim = changed(&first, "Équipe 2", "Mardi", &["li@contoso.example"], &["bo@contoso.example"]);
    let second = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    assert_eq!(names(&server), ["Ana", "Archives", "Vieux", "Eva", "li@contoso.example"]);
    assert_eq!((field(&server, "DisplayName"), field(&server, "Body")), ("Atelier".into(), "Jeudi".into()));
    assert_eq!(second.errors.len(), 2, "said: {:?}", second.errors);
    // Changing again and again: left for the next sync, nothing written.
    let twice = [("G1".to_string(), el(&theirs)), ("G1".to_string(), el(&theirs))];
    server.data.lock().unwrap().changed_since.extend(twice);
    let pim = changed(&first, "Équipe", "Lundi", &["zed@contoso.example"], &[]);
    let third = crate::ews_pim::sync(&c, &pim, 1_792_000_200).unwrap();
    assert!(third.pushed_cards.is_empty() && third.cards_set_aside.is_empty() && third.errors.len() == 1, "still to send: {:?}", third.errors);
}

/// Made with its members, and never as a person.
#[test]
fn a_group_is_made_with_its_members() {
    let server = serve(mailbox("<t:Contact><t:DisplayName>Ana</t:DisplayName></t:Contact>"));
    let c = client(&server.url);
    let mut card = Card { uid: "new".into(), name: "Studio <1>".into(), note: "A & B".into(), categories: vec!["Golf".into()], ..Default::default() };
    card.mark_group();
    card.add_members(&[EmailAddress::new("Li \"L\" <Wei>", "li@contoso.example"), EmailAddress::new("", "bo@contoso.example")]);
    let pim = Pim {
        books: vec![BookInfo { id: crate::ews_pim::CONTACTS.into(), ..Default::default() }],
        cards: vec![StoredCard { book: crate::ews_pim::CONTACTS.into(), card, dirty: true, ..Default::default() }],
        ..Default::default()
    };
    let made = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(made.errors.is_empty(), "{:?}", made.errors);
    assert_eq!(names(&server), ["Li 'L' <Wei>", "bo@contoso.example"]);
    let back = made.cards.iter().find(|k| k.href == made.pushed_cards[0].href).expect("read back");
    assert!(back.card.is_group() && back.card.name == "Studio <1>" && back.card.note == "A & B", "{:?}", back.card);
}

fn new_group(members: &[&str]) -> Pim {
    let mut card = Card { uid: "new".into(), name: "Studio".into(), ..Default::default() };
    card.mark_group();
    card.add_members(&members.iter().map(|a| EmailAddress::new("", *a)).collect::<Vec<_>>());
    Pim {
        books: vec![BookInfo { id: crate::ews_pim::CONTACTS.into(), ..Default::default() }],
        cards: vec![StoredCard { book: crate::ews_pim::CONTACTS.into(), card, dirty: true, ..Default::default() }],
        ..Default::default()
    }
}

/// Made by a server that didn't take its members with it: said, and handed back as the server has
/// it, so those typed are still here to send. Sent by the next sync, one by one; not kept even so,
/// the change is set aside, which keeps a copy of it.
#[test]
fn members_a_new_group_was_made_without_are_sent_again() {
    for drops in [false, true] {
        let mut d = mailbox("<t:Contact><t:DisplayName>Ana</t:DisplayName></t:Contact>");
        d.makes_groups_empty = true;
        d.drops_members = drops;
        let server = serve(d);
        let c = client(&server.url);
        let mut pim = new_group(&["li@contoso.example", "bo@contoso.example"]);
        let made = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
        assert_eq!(made.errors.len(), 1, "{:?}", made.errors);
        let there = made.pushed_cards[0].clone();
        assert!(there.card.is_group() && there.card.group_members().is_empty(), "as the server has it: {:?}", there.card);
        // As the engine keeps it: every member in the card, the server's in its base.
        pim.cards[0].href.clone_from(&there.href);
        pim.card_bases.insert(there.href.clone(), CardBase { book: there.book, card: there.card });
        let again = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
        if drops {
            assert_eq!(
                (again.errors.len(), again.cards_set_aside.as_slice()),
                (1, &[("ews:contacts".to_string(), "new".to_string())][..]),
                "{:?}",
                again.errors
            );
        } else {
            assert!(again.errors.is_empty() && again.cards_set_aside.is_empty(), "{:?}", again.errors);
            assert_eq!(names(&server), ["li@contoso.example", "bo@contoso.example"]);
        }
    }
}

/// A server that says nothing of a group's members, read or expanded, is taken at its word: its
/// new groups aren't said to miss anyone, nor its changes refused.
#[test]
fn a_server_that_doesnt_say_the_members_isnt_doubted() {
    let mut d = mailbox(TEAM);
    d.unsaid_members = true;
    d.grommunio.refuses_expand_by_id = true;
    let server = serve(d);
    let c = client(&server.url);
    let made = crate::ews_pim::sync(&c, &new_group(&["li@contoso.example"]), 1_792_000_000).unwrap();
    assert!(made.errors.is_empty() && made.pushed_cards.len() == 1, "{:?}", made.errors);
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_100).unwrap();
    let second = crate::ews_pim::sync(&c, &changed(&first, "Équipe", "Lundi", &["zed@contoso.example"], &[]), 1_792_000_200).unwrap();
    assert!(second.errors.is_empty() && second.cards_set_aside.is_empty(), "{:?}", second.errors);
}

/// Refused, or answered as done and not kept: said, the server's group comes back, and the
/// change isn't sent again and again. Gone meanwhile: not made again without its members.
#[test]
fn what_the_server_doesnt_take_is_said() {
    let as_item = "<t:Item><t:ItemClass>IPM.DistList</t:ItemClass><t:Subject>Équipe</t:Subject></t:Item>";
    for (group, drops) in [(TEAM, true), (as_item, false)] {
        let mut d = mailbox(group);
        d.drops_members = drops;
        let server = serve(d);
        let c = client(&server.url);
        let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
        let second = crate::ews_pim::sync(&c, &changed(&first, "Autre", "", &["li@contoso.example"], &[]), 1_792_000_100).unwrap();
        assert_eq!(
            (second.errors.len(), second.cards_set_aside.as_slice()),
            (1, &[("ews:contacts".to_string(), "G1".to_string())][..]),
            "{:?}",
            second.errors
        );
        assert!(second.cards.iter().any(|k| k.href == "contact:G1" && k.card.name == "Équipe"), "the server's back");
        assert!(second.pushed_cards.is_empty());
        // Nothing says who is in it: no one is taken out.
        if !drops {
            let third = crate::ews_pim::sync(&c, &changed(&first, "Équipe", "", &[], &["bo@contoso.example"]), 1_792_000_200).unwrap();
            assert_eq!(third.errors.len(), 1, "{:?}", third.errors);
        }
    }
    let server = serve(mailbox(TEAM));
    let c = client(&server.url);
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    server.data.lock().unwrap().pim.clear();
    let gone = crate::ews_pim::sync(&c, &changed(&first, "Équipe", "", &["li@contoso.example"], &[]), 1_792_000_100).unwrap();
    assert_eq!(gone.gone_cards, ["contact:G1"]);
    assert!(server.data.lock().unwrap().pim.is_empty(), "not made again with one member");
}
