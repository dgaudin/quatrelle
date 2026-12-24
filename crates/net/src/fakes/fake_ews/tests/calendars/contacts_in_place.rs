// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A contact Outlook made, with more than Quatrelle reads of it (its picture and a file, the
//! assistant's and the car's numbers, the organisation's own form of its address, its children, a
//! property of its own), marked, changed and moved here: the item stays the same item on
//! Exchange, with all of that, and only what changed here is written. A contact group is never
//! written as a person.

use quatrelle_model::pim::{CardBase, Pim, StoredCard};
use quatrelle_model::vcard::{ContactFlag, Typed};

use super::*;

mod groups;

/// The contact as Outlook keeps it.
const ANA: &str = "<t:Contact><t:Attachments>\
     <t:FileAttachment><t:AttachmentId Id=\"A1\"/><t:Name>ContactPicture.jpg</t:Name><t:ContentType>image/jpeg</t:ContentType><t:IsContactPhoto>true</t:IsContactPhoto><t:Content>/9j/AA==</t:Content></t:FileAttachment>\
     <t:FileAttachment><t:AttachmentId Id=\"A2\"/><t:Name>contrat.pdf</t:Name><t:ContentType>application/pdf</t:ContentType><t:Content>JVBERg==</t:Content></t:FileAttachment>\
     </t:Attachments><t:Body BodyType=\"Text\">Rencontrée au salon</t:Body>\
     <t:ExtendedProperty><t:ExtendedFieldURI PropertySetId=\"00020329-0000-0000-C000-000000000046\" PropertyName=\"Fidélité\" PropertyType=\"String\"/><t:Value>or</t:Value></t:ExtendedProperty>\
     <t:FileAs>Lima, Ana</t:FileAs><t:DisplayName>Ana Lima</t:DisplayName><t:GivenName>Ana</t:GivenName>\
     <t:EmailAddresses><t:Entry Key=\"EmailAddress1\">SMTP:ana@contoso.example</t:Entry>\
     <t:Entry Key=\"EmailAddress2\">/o=Contoso/ou=Exchange/cn=Recipients/cn=ana</t:Entry>\
     <t:Entry Key=\"EmailAddress3\">ana@home.example</t:Entry></t:EmailAddresses>\
     <t:PhysicalAddresses><t:Entry Key=\"Business\"><t:Street>1 rue du Port</t:Street><t:City>Nantes</t:City></t:Entry>\
     <t:Entry Key=\"Home\"><t:City>Vertou</t:City></t:Entry><t:Entry Key=\"Other\"><t:City>Brest</t:City></t:Entry></t:PhysicalAddresses>\
     <t:PhoneNumbers><t:Entry Key=\"BusinessPhone\">+33 2 40 00 00 01</t:Entry><t:Entry Key=\"AssistantPhone\">+33 2 40 00 00 02</t:Entry>\
     <t:Entry Key=\"CarPhone\">+33 6 00 00 00 03</t:Entry><t:Entry Key=\"MobilePhone\">+33 6 00 00 00 04</t:Entry></t:PhoneNumbers>\
     <t:Children><t:String>Léo</t:String></t:Children><t:Surname>Lima</t:Surname></t:Contact>";

/// What the item keeps that Quatrelle doesn't read, as it should still be there.
fn unread_kept(el: &El) {
    let files: Vec<&str> = el.child("Attachments").map(|a| a.kids.iter().filter_map(|f| f.text_of("Name")).collect()).unwrap_or_default();
    assert_eq!(files, ["ContactPicture.jpg", "contrat.pdf"], "its picture and its file stay");
    assert_eq!(el.child("Children").and_then(|c| c.text_of("String")), Some("Léo"));
    assert_eq!(el.text_of("FileAs"), Some("Lima, Ana"));
    let own = el.children("ExtendedProperty").any(|p| p.find("ExtendedFieldURI").and_then(|f| f.attr("PropertyName")) == Some("Fidélité"));
    assert!(own, "its own property stays");
    let entry = |list: &str, key: &str| {
        el.child(list).and_then(|l| l.children("Entry").find(|e| e.attr("Key") == Some(key))).map(|e| e.text.trim().to_string())
    };
    assert_eq!(entry("EmailAddresses", "EmailAddress2").as_deref(), Some("/o=Contoso/ou=Exchange/cn=Recipients/cn=ana"));
    assert_eq!(entry("PhoneNumbers", "AssistantPhone").as_deref(), Some("+33 2 40 00 00 02"));
    assert_eq!(entry("PhoneNumbers", "CarPhone").as_deref(), Some("+33 6 00 00 00 03"));
}

fn item<'a>(data: &'a Data, name: &str) -> (&'a str, &'a str, &'a El) {
    let found = data.pim.iter().filter(|(_, _, el)| el.text_of("DisplayName") == Some(name)).collect::<Vec<_>>();
    assert_eq!(found.len(), 1, "one item, never made again beside it");
    let (id, folder, el) = found[0];
    (id, folder, el)
}

#[test]
fn a_contact_marked_changed_and_moved_keeps_what_quatrelle_doesnt_read() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let clients = d.folder("Clients", Some(&contacts), None, "IPF.Contact");
    d.pim.push(("C1".into(), contacts.clone(), parse(ANA).kids[0].clone()));
    let team = "<t:DistributionList><t:DisplayName>Équipe</t:DisplayName><t:Members><t:Member><t:Mailbox><t:EmailAddress>ana@contoso.example</t:EmailAddress></t:Mailbox></t:Member></t:Members></t:DistributionList>";
    d.pim.push(("G1".into(), contacts.clone(), parse(team).kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let read_group = first.cards.iter().find(|k| k.href == "contact:G1").expect("the group is read");
    assert!(read_group.card.is_group() && read_group.card.name == "Équipe", "read as a group: {:?}", read_group.card);
    let ana = first.cards.iter().find(|k| k.href == "contact:C1").expect("read").clone();
    assert!(!ana.card.is_group());
    let books = first.books.clone().unwrap();
    let clients_book = format!("{}{clients}", crate::ews_pim::BOOK);
    assert!(books.iter().any(|b| b.id == clients_book));

    // Marked private, put in a category and flagged, as the engine records it: the card changed,
    // and how the server had it.
    let changed = |base: &StoredCard, card: quatrelle_model::vcard::Card, book: &str| {
        let mut pim = Pim { books: books.clone(), ..Default::default() };
        pim.card_bases.insert(base.href.clone(), CardBase { book: base.book.clone(), card: base.card.clone() });
        pim.cards.push(StoredCard { book: book.into(), card, dirty: true, ..base.clone() });
        pim
    };
    let mut marked = ana.card.clone();
    marked.private = true;
    marked.categories = vec!["Golf".into()];
    marked.flag = Some(ContactFlag { due: "2026-12-04".into(), done: false });
    let second = crate::ews_pim::sync(&c, &changed(&ana, marked.clone(), crate::ews_pim::CONTACTS), 1_792_000_100).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    {
        let data = server.data.lock().unwrap();
        let (id, folder, el) = item(&data, "Ana Lima");
        unread_kept(el);
        assert_eq!((id, folder), ("C1", contacts.as_str()));
        assert_eq!(el.text_of("Sensitivity"), Some("Private"));
        assert_eq!(el.child("Categories").and_then(|c| c.text_of("String")), Some("Golf"));
        assert_eq!(el.text_of("Body"), Some("Rencontrée au salon"), "its notes untouched");
        let mut set = el.children("ExtendedProperty").filter_map(|p| p.text_of("Value")).collect::<Vec<_>>();
        set.sort_unstable();
        assert_eq!(set, ["2", "2026-12-04T00:00:00Z", "2026-12-04T00:00:00Z", "6", "or"], "the flag, and its own property");
    }
    assert_eq!(second.pushed_cards.iter().map(|k| k.href.as_str()).collect::<Vec<_>>(), ["contact:C1"], "the same item");
    let back = second.cards.iter().find(|k| k.href == "contact:C1").expect("read back");
    assert_eq!((back.card.private, back.card.categories.clone()), (true, vec!["Golf".to_string()]));

    // Changed from the form: a number taken off and one added, a city, the third address, a
    // nickname and an instant-messaging address. Only those entries are written.
    let was = StoredCard { card: back.card.clone(), ..ana.clone() };
    let mut edited = back.card.clone();
    edited.phones.retain(|p| p.value != "+33 6 00 00 00 04");
    edited.phones.push(Typed { value: "+33 2 40 00 00 09".into(), kind: "home".into() });
    if let Some(a) = edited.addresses.iter_mut().find(|a| a.kind == "work") {
        a.city = "Saint-Nazaire".into();
    }
    if let Some(e) = edited.emails.get_mut(1) {
        e.value = "ana@perso.example".into();
    }
    edited.nickname = "Nana".into();
    edited.ims = vec![Typed { value: "sip:ana@contoso.example".into(), kind: String::new() }];
    let third = crate::ews_pim::sync(&c, &changed(&was, edited, crate::ews_pim::CONTACTS), 1_792_000_200).unwrap();
    assert!(third.errors.is_empty(), "{:?}", third.errors);
    {
        let data = server.data.lock().unwrap();
        let (id, _, el) = item(&data, "Ana Lima");
        assert_eq!(id, "C1");
        unread_kept(el);
        let entry = |list: &str, key: &str| {
            el.child(list).and_then(|l| l.children("Entry").find(|e| e.attr("Key") == Some(key))).map(|e| e.text.trim().to_string())
        };
        assert_eq!(entry("PhoneNumbers", "MobilePhone"), None, "taken off");
        assert_eq!(entry("PhoneNumbers", "HomePhone").as_deref(), Some("+33 2 40 00 00 09"));
        assert_eq!(entry("PhoneNumbers", "BusinessPhone").as_deref(), Some("+33 2 40 00 00 01"));
        assert_eq!(entry("EmailAddresses", "EmailAddress1").as_deref(), Some("SMTP:ana@contoso.example"), "left as it was written");
        assert_eq!(entry("EmailAddresses", "EmailAddress3").as_deref(), Some("ana@perso.example"));
        let business = el.child("PhysicalAddresses").and_then(|l| l.children("Entry").find(|e| e.attr("Key") == Some("Business")));
        assert_eq!(business.and_then(|b| b.text_of("City")), Some("Saint-Nazaire"));
        assert_eq!(business.and_then(|b| b.text_of("Street")), Some("1 rue du Port"));
        assert_eq!(el.text_of("Nickname"), Some("Nana"));
        assert_eq!(el.child("ImAddresses").and_then(|l| l.text_of("Entry")), Some("sip:ana@contoso.example"));
        assert_eq!(el.text_of("Sensitivity"), Some("Private"), "what didn't change stays");
    }
    let read = third.cards.iter().find(|k| k.href == "contact:C1").expect("read back");
    let im = read.card.ims.first().map(|t| t.value.as_str());
    assert_eq!((read.card.nickname.as_str(), im), ("Nana", Some("sip:ana@contoso.example")), "read back by their names");

    // Moved to Clients: the item itself goes there, under the id Exchange gives it; nothing in
    // Deleted Items, nothing made.
    let fourth = crate::ews_pim::sync(&c, &changed(read, read.card.clone(), &clients_book), 1_792_000_300).unwrap();
    assert!(fourth.errors.is_empty(), "{:?}", fourth.errors);
    let moved = fourth.pushed_cards.first().expect("moved");
    assert!(moved.book == clients_book && moved.href != "contact:C1", "{moved:?}");
    {
        let data = server.data.lock().unwrap();
        let (id, folder, el) = item(&data, "Ana Lima");
        assert_eq!((format!("contact:{id}"), folder), (moved.href.clone(), clients.as_str()));
        unread_kept(el);
        assert_eq!(el.text_of("Nickname"), Some("Nana"));
    }
    assert!(fourth.cards.iter().any(|k| k.href == moved.href && k.book == clients_book), "read in its new book");

    // The group: its name changed alone, never a person's marks put on it; moved as it is.
    let group = first.cards.iter().find(|k| k.href == "contact:G1").expect("read").clone();
    let mut renamed = group.card.clone();
    renamed.name = "Équipe 2".into();
    renamed.private = true;
    let fifth = crate::ews_pim::sync(&c, &changed(&group, renamed, crate::ews_pim::CONTACTS), 1_792_000_400).unwrap();
    assert!(fifth.errors.is_empty(), "{:?}", fifth.errors);
    let renamed_back = crate::ews_pim::sync(
        &c,
        &{
            let theirs = fifth.cards.iter().find(|k| k.href == "contact:G1").expect("read back");
            assert_eq!(theirs.card.name, "Équipe 2");
            changed(theirs, group.card.clone(), crate::ews_pim::CONTACTS)
        },
        1_792_000_450,
    )
    .unwrap();
    assert!(renamed_back.errors.is_empty(), "{:?}", renamed_back.errors);
    let moved_group = crate::ews_pim::sync(&c, &changed(&group, group.card.clone(), &clients_book), 1_792_000_500).unwrap();
    assert!(moved_group.errors.is_empty(), "{:?}", moved_group.errors);
    let data = server.data.lock().unwrap();
    let (_, folder, el) = item(&data, "Équipe");
    assert_eq!((el.name.as_str(), folder), ("DistributionList", clients.as_str()));
    assert!(el.child("Members").is_some() && el.child("Sensitivity").is_none(), "its members kept, nothing of a person's put on it");
}

/// A sync that made a contact, then failed reading the calendar (a laptop going to sleep): what it
/// did is said all the same, so the next sync doesn't make the contact a second time. One that did
/// nothing fails as it did.
#[test]
fn a_sync_failing_after_it_sent_says_what_it_did() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let calendar = d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.refused_folders.push(calendar.clone());
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let card = quatrelle_model::vcard::Card { uid: "new".into(), name: "Bruno Costa".into(), ..Default::default() };
    let mut pim = Pim::default();
    pim.cards.push(StoredCard { book: crate::ews_pim::CONTACTS.into(), card, dirty: true, ..Default::default() });
    let first = crate::ews_pim::sync(&c, &pim, 1_792_000_000).expect("what it did, said");
    assert!(first.partial && first.books.is_none() && first.calendars.is_none(), "nothing read taken as read");
    assert_eq!(first.pushed_cards.len(), 1, "{:?}", first.errors);
    assert!(!first.errors.is_empty());
    // As the engine keeps it then: made, nothing more to send.
    pim.cards = first.pushed_cards.clone();
    assert!(crate::ews_pim::sync(&c, &pim, 1_792_000_100).is_err(), "nothing done: the failure, as before");
    let data = server.data.lock().unwrap();
    assert_eq!(data.pim.iter().filter(|(_, f, el)| *f == contacts && el.text_of("DisplayName") == Some("Bruno Costa")).count(), 1, "made once");
}

/// A contact group given as another element than Exchange's `DistributionList`: grommunio gives
/// one Outlook made as an `Item` of class `IPM.DistList`, its name in `Subject`; a server could
/// give it as a `Contact` of that class. Either way it's read as a group by its class, with its
/// name, and never written as a person: a change made to it here (by a cache that read it as a
/// nameless person) is said, nothing goes to the server, and the card goes back to what the
/// server has, rather than keeping the change refused as if it were sent.
#[test]
fn a_group_given_as_another_element_is_known_by_its_class() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let as_item = "<t:Item><t:ItemClass>IPM.DistList</t:ItemClass><t:Subject>Groupe essais</t:Subject>\
                   <t:Sensitivity>Normal</t:Sensitivity></t:Item>";
    let as_contact = "<t:Contact><t:ItemClass>IPM.DistList</t:ItemClass><t:Subject>Liste clients</t:Subject>\
                      <t:DisplayName>Liste clients</t:DisplayName></t:Contact>";
    d.pim.push(("G2".into(), contacts.clone(), parse(as_item).kids[0].clone()));
    d.pim.push(("G3".into(), contacts.clone(), parse(as_contact).kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    for (href, name) in [("contact:G2", "Groupe essais"), ("contact:G3", "Liste clients")] {
        let read = first.cards.iter().find(|k| k.href == href).expect("read");
        assert!(read.card.is_group() && read.card.name == name, "read as a group: {:?}", read.card);
    }
    let before = |id: &str| format!("{:?}", server.data.lock().unwrap().pim.iter().find(|(i, _, _)| i == id).map(|(_, _, el)| el.clone()));
    let (item_was, contact_was) = (before("G2"), before("G3"));
    let books = first.books.clone().unwrap();
    for href in ["contact:G2", "contact:G3"] {
        let read = first.cards.iter().find(|k| k.href == href).expect("read").clone();
        // As a cache from before had it: a person without a name, renamed and marked private.
        let base = quatrelle_model::vcard::Card { name: String::new(), extra: Vec::new(), ..read.card.clone() };
        let mut renamed = base.clone();
        renamed.name = "Groupe renommé".into();
        renamed.private = true;
        let mut pim = Pim { books: books.clone(), ..Default::default() };
        pim.card_bases.insert(read.href.clone(), CardBase { book: read.book.clone(), card: base });
        pim.cards.push(StoredCard { card: renamed, dirty: true, ..read.clone() });
        let after = crate::ews_pim::sync(&c, &pim, 1_792_000_100).unwrap();
        assert_eq!(after.errors.len(), 1, "said: {:?}", after.errors);
        assert!(after.errors[0].contains("contact group"), "{:?}", after.errors);
        let back = after.pushed_cards.iter().find(|k| k.href == href).expect("handed back");
        assert!(back.card.is_group() && back.card.name == read.card.name && !back.card.private, "the server's, not the change: {:?}", back.card);
        assert_eq!(back.card.uid, read.card.uid);
    }
    assert_eq!((before("G2"), before("G3")), (item_was, contact_was), "nothing written on the server");
}
