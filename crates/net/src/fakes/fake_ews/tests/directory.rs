// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests over the fake EWS server: the directory searched with the account's contacts, each entry
//! with its kind, and a list (or a contact group) expanded into its members.

use quatrelle_model::{Addressee, AddresseeKind};

use super::*;

mod browsing;
mod offline;

fn client(server: &super::server::Server) -> crate::ews::Client {
    crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap()
}

fn person(name: &str, address: &str) -> (String, String) {
    (name.into(), address.into())
}

/// A name finds the people of the directory and the account's contact groups, each with its kind;
/// the directory is asked with the contacts; a distribution list and a contact group expand into
/// their members, and a list nobody has into none.
#[test]
fn the_directory_is_searched_with_contacts_and_a_list_expands() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.people = vec![
        person("Anne Dupont", "anne.dupont@contoso.example"),
        person("Marc Dupont", "marc.dupont@contoso.example"),
        person("Projets Reseaux", "reseaux@contoso.example"),
    ];
    d.mailbox_types = vec![("reseaux@contoso.example".into(), "PublicDL".into())];
    d.contact_groups = vec![("Dupont family".into(), "AAMk=".into())];
    d.list_members = vec![
        ("reseaux@contoso.example".into(), vec![person("Zoe Park", "zoe@contoso.example"), person("Remi Restout", "remi@contoso.example")]),
        ("AAMk=".into(), vec![person("Anne Dupont", "anne.dupont@contoso.example")]),
    ];
    let server = serve(d);
    let c = client(&server);

    let (people, more) = c.search_directory("dupont").unwrap();
    assert!(!more);
    assert_eq!(
        people,
        [
            Addressee::new("Anne Dupont", "anne.dupont@contoso.example", AddresseeKind::Person),
            Addressee::new("Marc Dupont", "marc.dupont@contoso.example", AddresseeKind::Person),
            Addressee { item_id: "AAMk=".into(), ..Addressee::new("Dupont family", "", AddresseeKind::ContactGroup) },
        ]
    );
    assert_eq!(server.data.lock().unwrap().scopes, ["ActiveDirectoryContacts"]);
    let (list, _) = c.search_directory("reseaux").unwrap();
    assert_eq!(list.iter().map(|p| p.kind).collect::<Vec<_>>(), [AddresseeKind::DistributionList], "a list says it's one");

    let (members, more, total) = c.expand_list("reseaux@contoso.example", None).unwrap();
    assert_eq!(members.iter().map(|m| m.address.as_str()).collect::<Vec<_>>(), ["zoe@contoso.example", "remi@contoso.example"]);
    assert_eq!((more, total), (false, 2));
    assert!(members.iter().all(|m| m.kind == AddresseeKind::Person));
    let (members, _, total) = c.expand_list("", Some("AAMk=")).unwrap();
    assert_eq!((members.len(), total), (1, 1));
    assert_eq!(members[0].address, "anne.dupont@contoso.example");
    assert_eq!(c.expand_list("nobody@contoso.example", None).unwrap(), (vec![], false, 0));
}

/// Issue #320: a distribution group opened as someone's calendar ("No mailbox with such guid") is
/// said to be one, with everyone in it (the groups inside it counted in, Bob once; groups inside
/// each other gone round once), and no calendar of its own, nor an error.
#[test]
fn a_group_opened_as_a_calendar_is_found_with_its_people() {
    use quatrelle_model::pim::{Pim, shared_calendar_id};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.people = vec![
        person("Bob Stone", "bob@contoso.example"),
        person("Everyone", "all@contoso.example"),
        person("Post production", "post@contoso.example"),
    ];
    d.mailbox_types = ["all", "post", "loop", "round"].map(|g| (format!("{g}@contoso.example"), "PublicDL".to_string())).to_vec();
    let list =
        |a: &str, m: &[&str]| (format!("{a}@contoso.example"), m.iter().map(|x| person(x, &format!("{x}@contoso.example"))).collect::<Vec<_>>());
    d.list_members =
        vec![list("post", &["bob", "carol"]), list("all", &["dan", "post", "bob"]), list("loop", &["round", "dan"]), list("round", &["loop"])];
    let server = serve(d);
    let c = client(&server);
    let shared = ["all@contoso.example", "loop@contoso.example"].map(String::from).to_vec();
    let pim = Pim { shared, ..Default::default() };
    let sync = crate::ews_pim::sync_calendars(&c, &pim, &[], 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let calendars = sync.calendars.clone().unwrap_or_default();
    assert!(!calendars.iter().any(|x| x.id == shared_calendar_id("all@contoso.example") || x.id == shared_calendar_id("loop@contoso.example")));
    let found: Vec<(&str, &str, Vec<&str>)> =
        sync.groups.iter().map(|g| (g.address.as_str(), g.name.as_str(), g.people.iter().map(String::as_str).collect())).collect();
    assert_eq!(
        found,
        [
            ("all@contoso.example", "Everyone", vec!["dan@contoso.example", "bob@contoso.example", "carol@contoso.example"]),
            ("loop@contoso.example", "", vec!["dan@contoso.example"]),
        ]
    );
    // Asked about once on the connection, not at every sync.
    let asked = |s: &super::server::Server| s.data.lock().unwrap().calls.iter().filter(|op| *op == "ExpandDL").count();
    let before = asked(&server);
    assert_eq!(crate::ews_pim::sync_calendars(&c, &pim, &[], 1_792_000_000).unwrap().groups.len(), 2);
    assert_eq!(asked(&server), before, "kept for the connection");
}
