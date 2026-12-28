// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contact groups on CardDAV: written as vCard 4 has them where the address book takes vCard 4,
//! the way vCard 3's clients name them elsewhere, every member that can't be read kept, and a
//! change made on the server meanwhile not written over.

use quatrelle_model::EmailAddress;
use quatrelle_model::pim::{Pim, StoredCard};
use quatrelle_model::vcard::{self, Card, Typed};
use quatrelle_model::zone::Zone;

use super::*;
use crate::dav::{Dav, sync};

/// A session for the fake server's account, trusting the server.
fn session(server: &Server, password: &str) -> Dav {
    let acc = quatrelle_model::AccountConfig { email: USER.into(), ..Default::default() };
    Dav::new(USER, password, quatrelle_model::addr::trust::Trust::of(&acc, &[&server.base]))
}

/// The address book as read once, with Zoe in it.
fn read(server: &Server) -> Pim {
    let zoe = Card {
        uid: "zoe-1".into(),
        name: "Zoe".into(),
        emails: vec![Typed { value: "zoe@studio.example".into(), kind: String::new() }],
        ..Default::default()
    };
    server.data.lock().unwrap().put(&format!("{BOOK}zoe.vcf"), &vcard::write(&zoe));
    let mut pim = Pim {
        carddav_home: Some(format!("{}/dav/card/", server.base)),
        caldav_home: Some(String::new()),
        dav_checked: Some(100),
        ..Default::default()
    };
    let out = sync(&session(server, PASSWORD), USER, "imap.example", &pim, 100, Zone::UTC).unwrap();
    (pim.books, pim.cards) = (out.books.unwrap(), out.cards);
    pim
}

fn team(server: &Server) -> StoredCard {
    let mut card = Card { uid: "team".into(), name: "Team".into(), ..Default::default() };
    card.mark_group();
    card.add_members(&[EmailAddress::new("Zoe", "ZOE@studio.example"), EmailAddress::new("Bo", "bo@studio.example")]);
    StoredCard { book: format!("{}{BOOK}", server.base), card, dirty: true, ..Default::default() }
}

fn there(server: &Server, name: &str) -> String {
    server.data.lock().unwrap().items[&format!("{BOOK}{name}.vcf")].1.clone()
}

#[test]
fn a_new_group_is_written_as_its_server_takes_one() {
    for (versions, four) in [(vec!["3.0", "4.0"], true), (vec!["3.0"], false), (vec![], false)] {
        let server = serve();
        server.data.lock().unwrap().card_versions = versions.iter().map(|v| v.to_string()).collect();
        let mut pim = read(&server);
        pim.cards.push(team(&server));
        let dav = session(&server, PASSWORD);
        let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!(out.pushed_cards.iter().map(|c| &c.card).collect::<Vec<_>>(), [&team(&server).card], "kept here as made");
        let text = there(&server, "team");
        if four {
            assert!(text.contains("VERSION:4.0") && text.contains("\r\nKIND:group") && text.contains(":mailto:bo@studio.example"), "{text}");
        } else {
            assert!(text.contains("VERSION:3.0") && text.contains("X-ADDRESSBOOKSERVER-KIND:group"), "{text}");
            assert!(text.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:zoe-1") && !text.contains("\r\nMEMBER"), "{text}");
        }
        // Changed after: in the same form.
        let mut stored = out.pushed_cards[0].clone();
        stored.card.add_member(&EmailAddress::new("Li", "li@studio.example"));
        stored.dirty = true;
        pim.cards = vec![pim.cards[0].clone(), stored];
        let out = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        let text = there(&server, "team");
        assert_eq!((text.contains("VERSION:4.0"), text.contains("li@studio.example")), (four, true), "{text}");
    }
}

/// A group another client made: a member added here, the others' lines as they were, those that
/// can't be read included; a vCard 4 stays one though the server doesn't say it takes them.
#[test]
fn a_group_changed_here_keeps_what_isnt_read() {
    let older = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:g\r\nN:Amis;;;;\r\nFN:Amis\r\nX-ADDRESSBOOKSERVER-KIND:group\r\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:zoe-1\r\n\
                 X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:nowhere\r\nX-OTHER:kept\r\nEND:VCARD\r\n";
    let newer = "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:g\r\nFN:Amis\r\nKIND:group\r\nMEMBER:tel:+33-1\r\nMEMBER:urn:uuid:nowhere\r\nX-OTHER:kept\r\nEND:VCARD\r\n";
    for (text, kept) in [
        (older, ["X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:zoe-1", "X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:nowhere", "VERSION:3.0"]),
        (newer, ["MEMBER:tel:+33-1", "MEMBER:urn:uuid:nowhere", "VERSION:4.0"]),
    ] {
        let server = serve();
        server.data.lock().unwrap().put(&format!("{BOOK}g.vcf"), text);
        let mut pim = read(&server);
        let g = pim.cards.iter_mut().find(|c| c.card.uid == "g").unwrap();
        assert!(g.card.is_group());
        g.card.add_member(&EmailAddress::new("Bo", "bo@studio.example"));
        g.dirty = true;
        let dav = session(&server, PASSWORD);
        let out = sync(&dav, USER, "imap.example", &pim, 200, Zone::UTC).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        let after = there(&server, "g");
        assert!(kept.iter().all(|k| after.contains(k)) && after.contains("X-OTHER:kept") && after.contains("mailto:bo@studio.example"), "{after}");
        // Changed there meanwhile: the server's stays, the change here set aside.
        server.data.lock().unwrap().put(&format!("{BOOK}g.vcf"), &text.replace("FN:Amis", "FN:Atelier"));
        let out = sync(&dav, USER, "imap.example", &pim, 300, Zone::UTC).unwrap();
        assert_eq!(out.cards_set_aside.iter().map(|(_, uid)| uid.as_str()).collect::<Vec<_>>(), ["g"]);
        assert!(there(&server, "g").contains("FN:Atelier"));
    }
}
