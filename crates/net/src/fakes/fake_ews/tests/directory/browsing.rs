// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests over the fake EWS server: the organisation's address book listed a page at a time
//! through MAPI, searched, and someone's card with their manager and reports; what a server
//! doesn't offer said as that; hostile answers.

use quatrelle_model::addr::directory::{Colleague, DirectoryAsk, DirectoryNo, DirectorySaid, PAGE, PhoneKind};

use super::*;
use crate::exchange::mapi::nspi::{Book, table};

fn colleague(i: u32) -> Colleague {
    Colleague {
        name: format!("Person {i:05}"),
        address: format!("p{i}@contoso.example"),
        kind: if i == 3 { AddresseeKind::Room } else { AddresseeKind::Person },
        title: "Engineer".into(),
        department: "Research".into(),
        office: if i.is_multiple_of(2) { "B12".into() } else { String::new() },
        phone: "+1 555 0100".into(),
        ..Default::default()
    }
}

fn with_book(count: u32) -> Data {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.mapi.book.offered = true;
    d.mapi.book.people = (0..count).map(colleague).collect();
    d
}

/// The account's worker running over the fake server, and its folder.
pub(super) fn running(server: &super::super::server::Server, name: &str) -> (crate::worker::Pool, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("quatrelle-ews-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut pool = crate::worker::Pool::new(Store::open(&dir).unwrap(), Arc::new(crate::worker::MemoryCredentials::default()));
    let email = format!("{name}@contoso.example");
    let account = AccountConfig {
        id: "a1".into(),
        email: email.clone(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    // Autodiscover asked at the fake, not at the address's domain.
    crate::ews::TEST_BASES.lock().unwrap().push((email.clone(), vec![server.url.clone()]));
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "listed", |e| matches!(e, Event::Folders { .. }));
    (pool, dir)
}

/// What the worker answers.
pub(super) fn say(pool: &mut crate::worker::Pool, asked: DirectoryAsk) -> Result<DirectorySaid, DirectoryNo> {
    pool.submit(Job::Directory { account: "a1".into(), ask: asked.clone() });
    match until(pool, "the address book", |e| matches!(e, Event::Directory { ask, .. } if *ask == asked)).pop() {
        Some(Event::Directory { answer, .. }) => answer,
        other => panic!("{other:?}"),
    }
}

fn asked(server: &super::super::server::Server) -> Vec<String> {
    let d = server.data.lock().unwrap();
    assert!(d.mapi.wrongs.is_empty(), "{:?}", d.mapi.wrongs);
    d.mapi.book.asked.clone()
}

/// A page is the rows at its place, every column read (one a person doesn't have is empty), in
/// one session for all of them; past the end there's no one; and the session is told it's over.
#[test]
fn the_address_book_is_listed_a_page_at_a_time() {
    let server = serve(with_book(250));
    let c = client(&server);
    let mut book = Book::default();
    let (total, first) = book.page(&c, 0).unwrap();
    assert_eq!((total, first.len()), (250, PAGE as usize));
    assert_eq!(first[..4], [0, 1, 2, 3].map(colleague));
    let (_, last) = book.page(&c, 200).unwrap();
    assert_eq!(last, (200..250).map(colleague).collect::<Vec<_>>());
    assert_eq!(book.page(&c, 5_000).unwrap(), (250, vec![]), "the empty rows a server answers past the end aren't people");
    book.close();
    assert_eq!(asked(&server), ["Bind", "QueryRows 0", "QueryRows 200", "QueryRows 250", "Unbind"]);
}

/// A name's beginning is found in the table, for a server that resolves whole addresses only.
#[test]
fn a_name_is_looked_for_in_the_table_where_names_are_not_resolved() {
    let mut d = with_book(250);
    d.grommunio.resolves_whole_addresses_only = true;
    let server = serve(d);
    let c = client(&server);
    let mut book = Book::default();
    let (found, more) = book.beginning(&c, "person 0012").unwrap();
    assert_eq!(
        (found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(","), more),
        ((120..130).map(|i| format!("Person {i:05}")).collect::<Vec<_>>().join(","), false)
    );
    assert_eq!(book.beginning(&c, "person").unwrap(), ((0..PAGE).map(colleague).collect(), true));
    assert_eq!(book.beginning(&c, "zoe").unwrap(), (vec![], false));
}

/// A server that doesn't offer it, or refuses it, is told so and not asked again; one that's busy,
/// or forgot the session, is.
#[test]
fn a_server_that_cannot_be_browsed_is_not_asked_again() {
    let mut d = with_book(5);
    d.mapi.book.offered = false;
    let server = serve(d);
    let c = client(&server);
    let mut book = Book::default();
    assert!(book.page(&c, 0).is_err() && book.is_off());
    assert!(book.page(&c, 0).is_err());
    assert_eq!(server.data.lock().unwrap().mapi.hits, 0, "nothing was asked where nothing is named");

    let mut d = with_book(5);
    d.mapi.book.refused = Some(("Bind", 0x8007_0005));
    let server = serve(d);
    let c = client(&server);
    let mut book = Book::default();
    let hits = || server.data.lock().unwrap().mapi.hits;
    assert!(book.page(&c, 0).is_err() && book.is_off());
    let before = hits();
    assert!(book.page(&c, 0).is_err());
    assert_eq!(hits(), before);

    // An answer that can't be read, or an error that isn't a refusal, says nothing of the next.
    let mut d = with_book(5);
    d.mapi.book.cut_at = Some(60);
    let server = serve(d);
    let c = client(&server);
    let mut book = Book::default();
    assert!(book.page(&c, 0).is_err() && !book.is_off());
    server.data.lock().unwrap().mapi.book.cut_at = None;
    server.data.lock().unwrap().mapi.book.refused = Some(("QueryRows", 0x8007_000E));
    assert!(book.page(&c, 0).is_err() && !book.is_off(), "out of memory, this once");
    server.data.lock().unwrap().mapi.book.refused = None;
    assert_eq!(book.page(&c, 0).unwrap().1.len(), 5);

    let mut d = with_book(150);
    d.mapi.book.forgets_after = Some(1);
    let server = serve(d);
    let c = client(&server);
    let mut book = Book::default();
    book.page(&c, 0).unwrap();
    assert_eq!(book.page(&c, 100).unwrap().1.len(), 50, "a session let go of is opened again");
    assert!(!book.is_off());
}

/// The password goes to the account's own server, whatever host Autodiscover names for the book.
#[test]
fn the_address_book_is_asked_only_where_the_account_is() {
    let elsewhere = serve(with_book(5));
    let mut d = with_book(5);
    d.mapi.script.said_host = Some(elsewhere.url.split("/EWS").next().unwrap().to_string());
    let server = serve(d);
    let c = client(&server);
    assert_eq!(Book::default().page(&c, 0).unwrap().0, 5);
    assert_eq!(elsewhere.data.lock().unwrap().mapi.hits, 0);
    assert_eq!(asked(&server), ["Bind", "QueryRows 0"]);
}

/// Trapped names, a total out of all proportion, the same page without end, an answer cut
/// anywhere: read plain and bounded, or refused.
#[test]
fn hostile_rows_are_read_plain_and_bounded() {
    let mut d = with_book(2);
    d.mapi.book.said_total = Some(u32::MAX);
    d.mapi.book.repeats = true;
    d.mapi.book.people[0] =
        Colleague { name: "Ann\u{202E}\r\nLee".into(), address: "ann\u{200B}@contoso.example".into(), title: "x".repeat(3000), ..Default::default() };
    let server = serve(d);
    let c = client(&server);
    let mut book = Book::default();
    let (total, people) = book.page(&c, 0).unwrap();
    assert_eq!(total, quatrelle_model::addr::directory::MAX_PEOPLE);
    assert_eq!((people[0].name.as_str(), people[0].address.as_str(), people[0].title.chars().count()), ("Ann Lee", "", 200));
    assert_eq!(book.page(&c, 400_000).unwrap().1.len(), 2, "the same page again is only a page");

    let good = super::super::super::route::mapi::nspi::rows(0, 9, &[0x3001_001F, 0x3900_0003], &[Some(&colleague(0)), None]);
    assert_eq!(table::rows(&good).unwrap().1[0].name, "Person 00000");
    for cut in 0..good.len() {
        assert!(table::rows(&good[..cut]).is_err(), "cut at {cut}");
    }
    for at in 0..good.len() {
        let mut bad = good.clone();
        bad[at] = 0xFF;
        if let Ok((_, people)) = table::rows(&bad) {
            assert!(people.len() <= 1000);
        }
    }
    let nobody = vec![None; 101];
    let rows = |n: usize| super::super::super::route::mapi::nspi::rows(0, 9, &[0x3900_0003], &nobody[..n]);
    assert_eq!(table::rows(&rows(100)).unwrap().1.len(), 100);
    assert!(table::rows(&rows(101)).is_err(), "more rows than asked for");
}

/// The worker answers each question; what isn't offered is said as that.
#[test]
fn the_worker_lists_searches_and_opens_a_card() {
    let mut d = with_book(120);
    d.people = vec![person("Ann Lee", "ann@contoso.example"), person("Bo Lee", "bo@contoso.example")];
    d.details = vec![(
        "ann@contoso.example".into(),
        "<t:DisplayName>Ann Lee</t:DisplayName><t:CompanyName>Contoso</t:CompanyName>\
         <t:PhysicalAddresses><t:Entry Key=\"Business\"><t:Street>1 High St</t:Street><t:City>Town</t:City><t:CountryOrRegion>Utopia</t:CountryOrRegion><t:PostalCode>123</t:PostalCode></t:Entry></t:PhysicalAddresses>\
         <t:PhoneNumbers><t:Entry Key=\"AssistantPhone\">+1 555 0199</t:Entry><t:Entry Key=\"BusinessPhone\">+1 555 0101</t:Entry><t:Entry Key=\"MobilePhone\">+1 555 0102</t:Entry></t:PhoneNumbers>\
         <t:AssistantName>Cy</t:AssistantName><t:Department>Research</t:Department><t:JobTitle>Engineer\u{202E}</t:JobTitle><t:OfficeLocation>B12</t:OfficeLocation>\
         <t:ManagerMailbox><t:Mailbox><t:Name>Bo Lee</t:Name><t:EmailAddress>bo@contoso.example</t:EmailAddress><t:MailboxType>Mailbox</t:MailboxType></t:Mailbox></t:ManagerMailbox>\
         <t:DirectReports><t:Mailbox><t:Name>Ann Lee</t:Name><t:EmailAddress>ann@contoso.example</t:EmailAddress></t:Mailbox>\
         <t:Mailbox><t:Name>Di</t:Name><t:EmailAddress>di@contoso.example</t:EmailAddress></t:Mailbox><t:Mailbox><t:Name>Di</t:Name><t:EmailAddress>DI@contoso.example</t:EmailAddress></t:Mailbox></t:DirectReports>"
            .into(),
    )];
    let server = serve(d);
    let c = client(&server);
    let (found, more) = c.search_colleagues("lee").unwrap();
    assert!(!more);
    assert_eq!(found.len(), 2);
    assert_eq!((found[0].title.as_str(), found[0].phone.as_str(), found[0].mobile.as_str()), ("Engineer", "+1 555 0101", "+1 555 0102"));
    assert_eq!(server.data.lock().unwrap().scopes, ["ActiveDirectory"], "the account's own contacts aren't the organisation's");
    let card = c.colleague_card("ann@contoso.example").unwrap().unwrap();
    assert_eq!(card.manager.as_ref().unwrap().address, "bo@contoso.example");
    assert_eq!(card.reports.iter().map(|r| r.address.as_str()).collect::<Vec<_>>(), ["di@contoso.example"], "each once, and not oneself");
    assert_eq!(card.phones[0], (PhoneKind::Assistant, "+1 555 0199".into()));
    assert_eq!((card.postal.as_str(), card.assistant.as_str()), ("1 High St\n123 Town\nUtopia", "Cy"));
    assert_eq!(c.colleague_card("nobody@contoso.example").unwrap(), None);
    assert_eq!(c.colleague_card("not an address").unwrap(), None);
    let shapes = server.data.lock().unwrap().shapes.clone();
    assert_eq!(shapes, ["Default", "AllProperties", "AllProperties"], "all that's kept of someone for their card alone");
    assert_eq!(server.data.lock().unwrap().scopes.len(), 3, "one card asks one question: neither the manager nor the reports");

    let (mut pool, dir) = running(&server, "book");
    let mut say = |ask: DirectoryAsk| say(&mut pool, ask);
    assert!(matches!(say(DirectoryAsk::Page { offset: 100 }), Ok(DirectorySaid::Page { total: 120, people }) if people.len() == 20));
    assert!(matches!(say(DirectoryAsk::Search { query: "bo".into() }), Ok(DirectorySaid::Found { people, more: false }) if people.len() == 1));
    assert!(matches!(say(DirectoryAsk::Card { address: "bo@contoso.example".into() }), Ok(DirectorySaid::Card { card: Some(_) })));
    server.data.lock().unwrap().mapi.book.refused = Some(("QueryRows", 0x8004_0102));
    assert_eq!(say(DirectoryAsk::Page { offset: 0 }), Err(DirectoryNo::NotBrowsable));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A card with more phones and reports than anyone has, one of them themself, and an address
/// that isn't one: cut, and said to be.
#[test]
fn a_card_without_end_is_cut() {
    let many = |n: usize| {
        (0..n).map(|i| format!("<Mailbox><Name>P{i}</Name><EmailAddress>p{i}@contoso.example</EmailAddress></Mailbox>")).collect::<String>()
    };
    let phones: String = (0..500).map(|i| format!("<Entry Key=\"OtherTelephone\">{i}</Entry>")).collect();
    let xml = format!(
        "<R><Resolution><Mailbox><Name>P0</Name><EmailAddress>p0@contoso.example</EmailAddress></Mailbox><Contact><PhoneNumbers>{phones}</PhoneNumbers>\
         <ManagerMailbox><Mailbox><Name>P0</Name><EmailAddress>P0@contoso.example</EmailAddress></Mailbox></ManagerMailbox>\
         <DirectReports><Mailbox><Name>X</Name><EmailAddress>x@contoso.example&gt;,evil@example.org</EmailAddress></Mailbox>{}</DirectReports></Contact></Resolution></R>",
        many(1_000)
    );
    let card = crate::ews::card_of(&crate::ews::parse(&xml), "p0@contoso.example").unwrap();
    assert_eq!((card.phones.len(), card.reports.len(), card.more_reports), (20, 198, true), "themself and the one without an address left out");
    assert_eq!(card.manager, None, "their own manager");
}
