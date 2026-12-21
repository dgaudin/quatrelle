// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A contact's picture changed here, kept on the server as Outlook keeps it: the file
//! `ContactPicture.jpg` attached to the contact, marked its picture. The contact stays the same
//! item with all it has, on Exchange and on grommunio (which lists files only when they're
//! named, and doesn't say which is the picture).

use quatrelle_model::pim::{CardBase, DavSync, Pim, StoredCard};
use quatrelle_model::vcard::{Card, Photo};

use super::*;

const NOW: i64 = 1_792_000_000;

/// A contact with a picture and a file, one with a file alone, as Outlook made them.
fn mailbox(grommunio: Grommunio) -> Data {
    let mut d = Data { grommunio, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let file = "<t:FileAttachment><t:AttachmentId Id=\"#2\"/><t:Name>contrat.pdf</t:Name><t:ContentType>application/pdf</t:ContentType><t:IsContactPhoto>false</t:IsContactPhoto><t:Content>JVBERg==</t:Content></t:FileAttachment>";
    let picture = "<t:FileAttachment><t:AttachmentId Id=\"A1\"/><t:Name>ContactPicture.jpg</t:Name><t:ContentType>image/jpeg</t:ContentType><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>/9j/AA==</t:Content></t:FileAttachment>";
    for (id, name, files) in [("C1", "Ana Lima", format!("{picture}{}", file.replace('#', "A"))), ("C2", "Bruno Costa", file.replace('#', "B"))] {
        let el = format!(
            "<t:Contact><t:Attachments>{files}</t:Attachments><t:FileAs>{name}, FileAs</t:FileAs><t:DisplayName>{name}</t:DisplayName></t:Contact>"
        );
        d.pim.push((id.into(), contacts.clone(), parse(&el).kids[0].clone()));
    }
    d
}

fn client(server: &Server) -> crate::ews::Client {
    crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap()
}

/// The files of a contact on the server: each one's name, whether it's marked the picture, and
/// its bytes in base64; and what the contact says of having one (PidLidHasPicture).
fn files(server: &Server, name: &str) -> (Vec<(String, bool, String)>, Option<String>) {
    let data = server.data.lock().unwrap();
    let found: Vec<_> = data.pim.iter().filter(|(_, _, el)| el.text_of("DisplayName") == Some(name)).collect();
    assert_eq!(found.len(), 1, "one item, never made again beside it");
    let el = &found[0].2;
    assert!(name == "Sam Reed" || el.text_of("FileAs") == Some(&format!("{name}, FileAs")), "the same item");
    let text = |a: &El, k: &str| a.text_of(k).unwrap_or_default().trim().to_string();
    let list =
        el.child("Attachments").map(|l| l.kids.iter().map(|a| (text(a, "Name"), text(a, "IsContactPhoto") == "true", text(a, "Content"))).collect());
    let has = el
        .children("ExtendedProperty")
        .find(|p| p.child("ExtendedFieldURI").and_then(|f| f.attr("PropertyId")) == Some("32789"))
        .and_then(|p| p.text_of("Value"))
        .map(str::to_string);
    (list.unwrap_or_default(), has)
}

fn photo(base64: &str) -> Option<Photo> {
    Some(Photo { media: "image/jpeg".into(), base64: base64.into() })
}

/// A sync with `read`'s picture changed here from `was` to `now`, as the engine records it.
fn changed(c: &crate::ews::Client, read: &StoredCard, was: Option<Photo>, now: Option<Photo>) -> DavSync {
    let mut pim = Pim::default();
    let base = Card { photo: was, ..read.card.clone() };
    pim.card_bases.insert(read.href.clone(), CardBase { book: read.book.clone(), card: base });
    pim.cards.push(StoredCard { card: Card { photo: now, ..read.card.clone() }, dirty: true, ..read.clone() });
    crate::ews_pim::sync(c, &pim, NOW).unwrap()
}

#[test]
fn a_contacts_picture_is_changed_on_the_server_the_contact_kept() {
    let contract = ("contrat.pdf".to_string(), false, "JVBERg==".to_string());
    let picture = |b64: &str| ("ContactPicture.jpg".to_string(), true, b64.to_string());
    for gromox in [Grommunio::default(), Grommunio::all()] {
        let server = serve(mailbox(gromox));
        let c = client(&server);
        let first = crate::ews_pim::sync(&c, &Pim::default(), NOW).unwrap();
        let read = |href: &str| first.cards.iter().find(|k| k.href == href).expect("read").clone();
        let (ana, bruno) = (read("contact:C1"), read("contact:C2"));

        // Added.
        let done = changed(&c, &bruno, Some(Photo::default()), photo("/9j/Qg=="));
        assert!(done.errors.is_empty(), "{:?}", done.errors);
        assert_eq!(files(&server, "Bruno Costa"), (vec![contract.clone(), picture("/9j/Qg==")], Some("true".into())));
        assert_eq!(done.pushed_cards.iter().map(|k| k.href.as_str()).collect::<Vec<_>>(), ["contact:C2"], "the same item");
        assert_eq!(c.contact_photo("C2").unwrap().1, [0xff, 0xd8, 0xff, 0x42], "read back");

        // Changed: the one before goes, the other file stays.
        let done = changed(&c, &ana, Some(Photo::default()), photo("/9j/QQ=="));
        assert!(done.errors.is_empty(), "{:?}", done.errors);
        assert_eq!(files(&server, "Ana Lima"), (vec![contract.clone(), picture("/9j/QQ==")], Some("true".into())));

        // Another field changed, the picture not: it isn't touched.
        let mut renamed = ana.clone();
        renamed.card.nickname = "Nana".into();
        let mut pim = Pim::default();
        pim.card_bases.insert(ana.href.clone(), CardBase { book: ana.book.clone(), card: ana.card.clone() });
        pim.cards.push(StoredCard { dirty: true, ..renamed });
        assert!(crate::ews_pim::sync(&c, &pim, NOW).unwrap().errors.is_empty());
        assert_eq!(files(&server, "Ana Lima").0, [contract.clone(), picture("/9j/QQ==")]);

        // Taken away; and once more, with none left there.
        for _ in 0..2 {
            let done = changed(&c, &ana, Some(Photo::default()), None);
            assert!(done.errors.is_empty(), "{:?}", done.errors);
            assert_eq!(files(&server, "Ana Lima"), (vec![contract.clone()], Some("false".into())));
        }
        assert!(matches!(c.contact_photo("C1"), Err(crate::NetError::No(_))));

        // A new contact is made with its picture.
        let mut pim = Pim::default();
        let card = Card { uid: "new".into(), name: "Sam Reed".into(), photo: photo("/9j/Uw=="), ..Default::default() };
        pim.cards.push(StoredCard { book: crate::ews_pim::CONTACTS.into(), card, dirty: true, ..Default::default() });
        let done = crate::ews_pim::sync(&c, &pim, NOW).unwrap();
        assert!(done.errors.is_empty(), "{:?}", done.errors);
        assert_eq!(files(&server, "Sam Reed"), (vec![picture("/9j/Uw==")], Some("true".into())));
    }
}

/// A picture the server refuses: said, the one before still there, the contact still to send. A
/// new contact is made all the same, once, and handed back without it: only the picture is left.
#[test]
fn a_refused_picture_takes_nothing_away() {
    let server = serve(mailbox(Grommunio::default()));
    let c = client(&server);
    let first = crate::ews_pim::sync(&c, &Pim::default(), NOW).unwrap();
    let ana = first.cards.iter().find(|k| k.href == "contact:C1").expect("read").clone();
    server.data.lock().unwrap().refuses_attachments = true;
    let done = changed(&c, &ana, Some(Photo::default()), photo("/9j/QQ=="));
    assert_eq!(done.errors.len(), 1, "{:?}", done.errors);
    assert!(done.pushed_cards.is_empty());
    assert_eq!(files(&server, "Ana Lima").0.iter().map(|f| f.2.as_str()).collect::<Vec<_>>(), ["/9j/AA==", "JVBERg=="]);

    let mut pim = Pim::default();
    let card = Card { uid: "new".into(), name: "Sam Reed".into(), photo: photo("/9j/Uw=="), ..Default::default() };
    pim.cards.push(StoredCard { book: crate::ews_pim::CONTACTS.into(), card, dirty: true, ..Default::default() });
    let done = crate::ews_pim::sync(&c, &pim, NOW).unwrap();
    assert_eq!(done.errors.len(), 1, "{:?}", done.errors);
    let made = done.pushed_cards.first().expect("made");
    assert!(made.href.starts_with("contact:") && made.card.photo.is_none(), "{made:?}");
    assert_eq!(files(&server, "Sam Reed").0, []);
}

/// The picture is the file the server marks, whatever its name: it was looked for as an attribute
/// of the file, where Exchange says it in an element of its own.
#[test]
fn the_picture_is_the_file_marked_so() {
    let mut d = mailbox(Grommunio::default());
    let two = "<t:Attachments><t:FileAttachment><t:AttachmentId Id=\"X1\"/><t:Name>ContactPicture of the house.jpg</t:Name><t:IsContactPhoto>false</t:IsContactPhoto><t:Content>/9j/AQ==</t:Content></t:FileAttachment>\
               <t:FileAttachment><t:AttachmentId Id=\"X2\"/><t:Name>portrait.jpg</t:Name><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>/9j/Ag==</t:Content></t:FileAttachment></t:Attachments>";
    for (_, _, el) in d.pim.iter_mut().filter(|(id, _, _)| id == "C1") {
        el.kids.retain(|k| k.name != "Attachments");
        el.kids.push(parse(two).kids[0].clone());
    }
    let server = serve(d);
    assert_eq!(client(&server).contact_photo("C1").unwrap().1, [0xff, 0xd8, 0xff, 2]);
}
