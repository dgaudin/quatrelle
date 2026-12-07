// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Contacts on a server that gives a contact's categories only when named, and its postal
//! addresses only part by part (grommunio), beside Exchange, which gives them whole either way:
//! read with them, the account's own and a public address book's, and changed from what the
//! server has.

use quatrelle_model::pim::Pim;

use super::*;

/// A contact as the server keeps it: a category, a business address and a home one.
const CAMILLE: &str = "<t:Contact><t:ItemClass>IPM.Contact</t:ItemClass><t:Categories><t:String>Clients</t:String></t:Categories>\
     <t:DisplayName>Camille Martin</t:DisplayName><t:GivenName>Camille</t:GivenName>\
     <t:EmailAddresses><t:Entry Key=\"EmailAddress1\">camille@contoso.example</t:Entry></t:EmailAddresses>\
     <t:PhysicalAddresses><t:Entry Key=\"Business\"><t:Street>1 rue du Port</t:Street><t:City>Nantes</t:City>\
     <t:PostalCode>44000</t:PostalCode></t:Entry><t:Entry Key=\"Home\"><t:City>Vertou</t:City></t:Entry></t:PhysicalAddresses>\
     <t:Surname>Martin</t:Surname></t:Contact>";

/// The fake's folders, with the contact in the Contacts folder as `C1` and in a public address
/// book as `P1`.
fn with_camille(d: &mut Data) {
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let contacts = d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    let root = d.folder("IPM_SUBTREE", None, Some("publicfoldersroot"), "IPF.Note");
    let book = d.folder("Company contacts", Some(&root), None, "IPF.Contact");
    let el = crate::ews::parse(CAMILLE).kids[0].clone();
    d.pim.push(("C1".into(), contacts, el.clone()));
    d.pim.push(("P1".into(), book, el));
}

/// The addresses of a card, as (kind, street, city).
fn addresses(card: &quatrelle_model::vcard::Card) -> Vec<(String, String, String)> {
    card.addresses.iter().map(|a| (a.kind.clone(), a.street.clone(), a.city.clone())).collect()
}

/// Read with its category and both its addresses, the account's own and the public one; a
/// category added here goes beside the server's, and an address taken off here goes there.
#[test]
fn a_contacts_categories_and_addresses_are_read_and_changed_from_the_servers() {
    for grommunio in [false, true] {
        let server = served(grommunio, with_camille);
        let c = signed_in(&server);
        let sync = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        let both =
            [("work".to_string(), "1 rue du Port".to_string(), "Nantes".to_string()), ("home".to_string(), String::new(), "Vertou".to_string())];
        for href in ["contact:C1", "public:P1"] {
            let read = sync.cards.iter().find(|k| k.href == href).unwrap_or_else(|| panic!("{href} read: {:?}", sync.cards));
            assert_eq!(read.card.categories, ["Clients"], "grommunio {grommunio}: {href}'s category read");
            assert_eq!(addresses(&read.card), both, "grommunio {grommunio}: {href}'s addresses read");
        }

        let mut changed = sync.cards.iter().find(|k| k.href == "contact:C1").cloned().unwrap();
        changed.card.categories.push("Fournisseurs".into());
        changed.card.addresses.retain(|a| a.kind != "home");
        changed.dirty = true;
        let sync = crate::ews_pim::sync(&c, &Pim { cards: vec![changed], ..Default::default() }, 1_792_000_000).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        let data = server.data.lock().unwrap();
        let kept = data.pim.iter().find(|(id, _, _)| id == "C1").map(|(_, _, el)| el.clone()).unwrap();
        let categories: Vec<&str> = kept.child("Categories").map(|l| l.children("String").map(|s| s.text.as_str()).collect()).unwrap_or_default();
        assert_eq!(categories, ["Clients", "Fournisseurs"], "grommunio {grommunio}: the server's category kept");
        let keys: Vec<&str> =
            kept.child("PhysicalAddresses").map(|l| l.children("Entry").filter_map(|e| e.attr("Key")).collect()).unwrap_or_default();
        assert_eq!(keys, ["Business"], "grommunio {grommunio}: the home address taken off there");
    }
}
