// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organisation's address book in the session: pages asked for as they're scrolled to, a
//! name searched, a card opened only for one of the organisation, what's kept on this computer
//! and what it serves.

use quatrelle_model::addr::directory::book::{Book, BookFile};
use quatrelle_model::addr::directory::{Colleague, ColleagueCard, DirectoryAsk, DirectoryNo, DirectorySaid, PAGE};
use quatrelle_model::{AccountConfig, Addressee, AddresseeKind};

use super::*;
use crate::CardState;

fn colleague(i: u32) -> Colleague {
    Colleague {
        name: format!("Person {i:05}"),
        address: format!("p{i}@contoso.example"),
        kind: AddresseeKind::Person,
        title: "Engineer".into(),
        ..Default::default()
    }
}

/// An Exchange account in an organisation.
fn organisation() -> (Session, String) {
    organisation_in(Store::memory())
}

/// The same, over what `store` keeps.
fn organisation_in(store: Store) -> (Session, String) {
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(1_000, 0));
    if let Some(org) = s.directory_account(None) {
        return (s, org);
    }
    let account = AccountConfig {
        name: "Riley Durand".into(),
        email: "riley@contoso.example".into(),
        username: "riley".into(),
        ews: Some("https://mail.contoso.example/EWS/Exchange.asmx".into()),
        ..Default::default()
    };
    s.add_account(account, None).unwrap();
    s.take_jobs();
    let org = s.directory_account(None).unwrap();
    (s, org)
}

fn asked(s: &mut Session) -> Vec<DirectoryAsk> {
    s.take_jobs().into_iter().filter_map(|j| if let Job::Directory { ask, .. } = j { Some(ask) } else { None }).collect()
}

fn says(s: &mut Session, ask: DirectoryAsk, answer: Result<DirectorySaid, DirectoryNo>) {
    let account = s.directory_account(None).unwrap();
    s.apply(Event::Directory { account, ask, answer });
}

fn page(offset: u32, total: u32) -> (DirectoryAsk, Result<DirectorySaid, DirectoryNo>) {
    let people = (offset..total.min(offset + PAGE)).map(colleague).collect();
    (DirectoryAsk::Page { offset }, Ok(DirectorySaid::Page { total, people }))
}

/// A page is asked when it's looked at, once; scrolled fast through 200,000 people, the pages
/// passed by aren't asked, only the last one wanted; an empty page is an answer.
#[test]
fn pages_are_asked_as_they_are_scrolled_to() {
    let (mut s, org) = organisation();
    let v = s.directory_view(&org, "", 0, 30);
    assert!(v.searching && v.rows.is_empty());
    for _ in 0..5 {
        s.directory_view(&org, "", 0, 30);
    }
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 0 }], "once, however often it's drawn");
    let (ask, answer) = page(0, 200_000);
    says(&mut s, ask, answer);
    let v = s.directory_view(&org, "", 0, 30);
    assert_eq!((v.total, v.rows[29].clone(), v.searching), (200_000, Some(colleague(29)), false));
    assert!(asked(&mut s).is_empty());
    for from in (500..100_000).step_by(700) {
        assert!(s.directory_view(&org, "", from, 30).rows.iter().all(Option::is_none));
    }
    s.directory_view(&org, "", 150_090, 30);
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 500 }]);
    let (ask, answer) = page(500, 200_000);
    says(&mut s, ask, answer);
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 150_000 }], "where it stopped, not what was passed by");
    // The server has no more there than it says: rows without anyone, and not asked again.
    says(&mut s, DirectoryAsk::Page { offset: 150_000 }, Ok(DirectorySaid::Page { total: 200_000, people: vec![] }));
    s.directory_view(&org, "", 150_010, 30);
    assert!(asked(&mut s).is_empty());
}

/// A server that repeats a page, or says ever more people, doesn't fill the memory.
#[test]
fn a_directory_without_end_is_bounded() {
    let (mut s, org) = organisation();
    for i in 0..500u32 {
        s.directory_view(&org, "", (i * PAGE) as usize, 30);
        let n = asked(&mut s).len();
        assert_eq!(n, 1);
        let people: Vec<Colleague> = (0..PAGE).map(|k| Colleague { address: format!("p{i}-{k}@contoso.example"), ..colleague(k) }).collect();
        says(&mut s, DirectoryAsk::Page { offset: i * PAGE }, Ok(DirectorySaid::Page { total: u32::MAX, people }));
    }
    let (_, kept) = (s.directory_view(&org, "", 0, usize::MAX).rows.len(), s.colleague_kept(&org, "p0-0@contoso.example"));
    assert_eq!(kept, None, "the people seen first went");
    assert!(s.colleague_kept(&org, "p499-0@contoso.example").is_some());
    s.directory_view(&org, "", 0, 30);
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 0 }], "a page let go of is asked again when it's looked at");
}

/// A name is searched as it's typed, one question at a time.
#[test]
fn a_name_typed_is_searched_once_it_settles() {
    let (mut s, org) = organisation();
    for q in ["a", "an", "ann", "ann "] {
        assert!(s.directory_view(&org, q, 0, 30).searching);
    }
    assert_eq!(asked(&mut s), [DirectoryAsk::Search { query: "an".into() }], "one letter alone waits");
    says(&mut s, DirectoryAsk::Search { query: "an".into() }, Ok(DirectorySaid::Found { people: vec![colleague(1)], more: true }));
    assert_eq!(asked(&mut s), [DirectoryAsk::Search { query: "ann".into() }]);
    says(&mut s, DirectoryAsk::Search { query: "ann".into() }, Ok(DirectorySaid::Found { people: vec![colleague(2)], more: false }));
    let v = s.directory_view(&org, "ann", 0, 30);
    assert_eq!((v.rows, v.more, v.searching), (vec![Some(colleague(2))], false, false));
    // One letter (a whole name, in some languages) is searched once nothing more is typed.
    assert!(s.directory_view(&org, "李", 0, 30).searching && asked(&mut s).is_empty());
    s.clock.now += 2;
    assert!(s.directory_view(&org, "李", 0, 30).searching);
    assert_eq!(asked(&mut s), [DirectoryAsk::Search { query: "李".into() }]);
}

/// A server that gives fewer people than a page asked for: those after are asked for from where
/// it stopped, none left out and no empty row; one that gives no more ends there.
#[test]
fn a_short_page_is_gone_on_with() {
    let (mut s, org) = organisation();
    let part = |from: u32, to: u32| Ok(DirectorySaid::Page { total: 250, people: (from..to).map(colleague).collect() });
    s.directory_view(&org, "", 0, 100);
    asked(&mut s);
    says(&mut s, DirectoryAsk::Page { offset: 0 }, part(0, 60));
    let v = s.directory_view(&org, "", 0, 100);
    assert_eq!((v.rows[59].clone(), v.rows[60].clone(), v.searching), (Some(colleague(59)), None, true), "on its way, not an empty row");
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 60 }]);
    says(&mut s, DirectoryAsk::Page { offset: 60 }, part(60, 100));
    let v = s.directory_view(&org, "", 0, 100);
    assert!((0..100).all(|i| v.rows[i as usize] == Some(colleague(i))) && !v.searching);
    s.directory_view(&org, "", 200, 100);
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 200 }]);
    says(&mut s, DirectoryAsk::Page { offset: 200 }, part(200, 210));
    s.directory_view(&org, "", 200, 100);
    assert_eq!(asked(&mut s), [DirectoryAsk::Page { offset: 210 }]);
    says(&mut s, DirectoryAsk::Page { offset: 210 }, part(0, 0));
    assert!(!s.directory_view(&org, "", 200, 100).searching);
    assert!(asked(&mut s).is_empty(), "it has no more");
}

/// Taken off this computer then asked for again while the first is on its way: the copy stays,
/// in memory and on the disk, whichever of the two answers comes first, or fails.
#[test]
fn a_copy_forgotten_then_asked_for_again_stays() {
    for first_fails in [false, true] {
        let store = Store::memory();
        let (mut s, org) = organisation_in(store.clone());
        s.run("directory.download", &json!({})).unwrap();
        s.run("directory.forget", &json!({})).unwrap();
        s.run("directory.download", &json!({})).unwrap();
        let ask = DirectoryAsk::Copy { known: None };
        assert_eq!(asked(&mut s), [ask.clone(), ask.clone()]);
        let good = || Ok(DirectorySaid::Book { book: copy(5, 1), fresh: true });
        let first = if first_fails { Err(DirectoryNo::Failed { why: "busy".into() }) } else { good() };
        // The network layer writes the file, then answers.
        let write = || store.save_account_doc(&org, "directory.json", &BookFile::from(copy(5, 1))).unwrap();
        if !first_fails {
            write();
        }
        says(&mut s, ask.clone(), first);
        write();
        says(&mut s, ask, good());
        let state = s.directory_copy(&org);
        assert_eq!((state.kept, state.taking, state.no), (Some((5, 5_000)), false, None), "{first_fails}");
        assert_eq!(store.snapshot(|f| f.contains("directory.json")).len(), 1, "{first_fails}: the file too");
    }
}

/// The copy of one account forgotten leaves the people seen in another's, suggested still.
#[test]
fn forgetting_a_copy_leaves_the_others_people() {
    let (mut s, org) = organisation();
    let mut other = s.account(&org).unwrap().config.clone();
    (other.id, other.email) = (String::new(), "ann@fabrikam.example".into());
    s.add_account(other, None).unwrap();
    let other = s.accounts.iter().find(|a| a.config.email.contains("fabrikam")).unwrap().config.id.clone();
    let sam = Colleague { name: "Sam Reed".into(), address: "sam@fabrikam.example".into(), ..Default::default() };
    for (account, who) in [(&org, colleague(1)), (&other, sam)] {
        let ask = DirectoryAsk::Search { query: "xx".into() };
        s.apply(Event::Directory { account: account.clone(), ask, answer: Ok(DirectorySaid::Found { people: vec![who], more: false }) });
    }
    s.run("directory.forget", &json!({"account": org})).unwrap();
    let field = crate::FieldId { window: 1, name: "to" };
    let mut offered = |q: &str| s.people_suggest(field, None, &quatrelle_model::addr::Accepts::RECIPIENTS, q).len();
    assert_eq!((offered("person"), offered("sam")), (0, 1));
}

/// The people seen go half a year after they were last, whether Quatrelle ran meanwhile or not;
/// a day in the future is today.
#[test]
fn the_people_seen_go_after_a_while() {
    const DAY: i64 = 86_400;
    let store = Store::memory();
    let (mut s, org) = organisation_in(store.clone());
    s.clock.now = 1_000 * DAY;
    let found = |i| Ok(DirectorySaid::Found { people: vec![colleague(i)], more: false });
    says(&mut s, DirectoryAsk::Search { query: "old".into() }, found(1));
    s.clock.now += 100 * DAY;
    says(&mut s, DirectoryAsk::Search { query: "new".into() }, found(2));
    s.clock.now += 11;
    s.tick();
    s.clock.now += 100 * DAY;
    s.tick();
    let known = |s: &Session| [1, 2].map(|i| s.colleague_kept(&org, &format!("p{i}@contoso.example")).is_some());
    assert_eq!(known(&s), [false, true]);
    let field = crate::FieldId { window: 1, name: "to" };
    let accepts = quatrelle_model::addr::Accepts::RECIPIENTS;
    assert_eq!(s.people_suggest(field, Some(&org), &accepts, "person").len(), 1, "nor suggested");
    s.clock.now += 11;
    s.tick();
    drop(s);
    let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(1_300 * DAY, 0));
    assert!(s.people_suggest(field, Some(&org), &accepts, "person").is_empty());
}

/// An account removed, its data file kept: neither the copy of its organisation's address book
/// nor the people seen stay in that file, which can be opened again or given to someone.
#[test]
fn a_data_file_kept_has_no_address_book() {
    let dir = std::env::temp_dir().join(format!("quatrelle-engine-directory-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open_packed(dir.join("app"), dir.join("Files")).unwrap();
    let (mut s, org) = organisation_in(store.clone());
    store.save_account_doc(&org, "directory.json", &BookFile::from(copy(5, 1))).unwrap();
    store.save_account_doc(&org, "directory-seen.json", &json!({"copy": true})).unwrap();
    store.save_account_doc(&org, "other.json", &json!({"kept": true})).unwrap();
    let kept = s.remove_account(&org).unwrap()["dataFile"].as_str().expect("a data file kept").to_string();
    let other = Store::open_packed(dir.join("other"), dir.join("Other Files")).unwrap();
    other.import_data_file("again", std::path::Path::new(&kept)).unwrap();
    let doc = |name: &str| other.load_account_doc::<Value>("again", name).unwrap();
    assert_eq!(doc("other.json"), json!({"kept": true}));
    assert_eq!((doc("directory.json"), doc("directory-seen.json")), (Value::Null, Value::Null));
    let _ = std::fs::remove_dir_all(&dir);
}

/// What suggests people to an agent leaves the copy out, and what the user is offered in the
/// same field is still theirs; the directory's server is asked for an agent only by what asks first.
#[test]
fn an_agent_is_not_given_the_copy() {
    let (mut s, org) = organisation();
    says(&mut s, DirectoryAsk::Search { query: "xx".into() }, Ok(DirectorySaid::Found { people: vec![], more: false }));
    s.run("directory.download", &json!({})).unwrap();
    says(&mut s, DirectoryAsk::Copy { known: None }, Ok(DirectorySaid::Book { book: copy(50, 1), fresh: true }));
    asked(&mut s);
    let typed = json!({"window": 1, "field": "to", "text": "person"});
    let n = |r: crate::CmdResult| r.unwrap().as_array().unwrap().len();
    for _ in 0..2 {
        assert_eq!(n(s.run("people.suggest", &typed)), 8);
        assert_eq!(n(s.run_for_agent("people.suggest", &typed)), 0);
        assert_eq!(n(s.run_for_agent("contacts.suggest", &json!({"query": "person"}))), 0);
    }
    assert!(s.registry().get("contacts.directory").unwrap().asks.is_some());
    let book = json!({"source": format!("directory:{org}"), "query": "person"});
    assert!(s.run_for_agent("contact.addressBook", &book).is_err());
    assert!(s.take_jobs().iter().all(|j| !matches!(j, Job::SearchDirectory { .. })));
}

/// Nor who was seen in the address book's window, though the user is offered them.
#[test]
fn an_agent_is_not_given_who_was_seen() {
    let (mut s, org) = organisation();
    s.directory_view(&org, "", 0, 30);
    asked(&mut s);
    let (ask, answer) = page(0, 40);
    says(&mut s, ask, answer);
    let typed = json!({"window": 1, "field": "to", "text": "person"});
    let n = |r: crate::CmdResult| r.unwrap().as_array().unwrap().len();
    assert_eq!(n(s.run("people.suggest", &typed)), 8);
    assert_eq!(n(s.run_for_agent("people.suggest", &typed)), 0);
    assert_eq!(n(s.run_for_agent("contacts.suggest", &json!({"query": "person"}))), 0);
}

/// What a server can't do is said as that, and not asked again; what failed is, a minute later.
/// The people seen before are shown meanwhile, with their day.
#[test]
fn what_a_server_cannot_do_is_said() {
    let (mut s, org) = organisation();
    s.clock.now = 1_000;
    s.directory_view(&org, "zoe", 0, 30);
    let zoe = Colleague { name: "Zoé Park".into(), ..colleague(7) };
    says(&mut s, DirectoryAsk::Search { query: "zoe".into() }, Ok(DirectorySaid::Found { people: vec![zoe.clone()], more: false }));
    s.directory_view(&org, "", 0, 30);
    says(&mut s, DirectoryAsk::Page { offset: 0 }, Err(DirectoryNo::NotBrowsable));
    asked(&mut s);
    s.clock.now = 9_000;
    let v = s.directory_view(&org, "", 0, 30);
    assert_eq!((v.no, v.rows, v.seen), (Some(DirectoryNo::NotBrowsable), vec![Some(zoe.clone())], Some(1_000)));
    assert!(asked(&mut s).is_empty(), "not asked again");
    s.directory_view(&org, "par", 0, 30);
    says(&mut s, DirectoryAsk::Search { query: "par".into() }, Err(DirectoryNo::Failed { why: "offline".into() }));
    let v = s.directory_view(&org, "par", 0, 30);
    assert_eq!((v.no, v.rows), (Some(DirectoryNo::Failed { why: "offline".into() }), vec![Some(zoe)]));
    asked(&mut s);
    s.directory_again(&org);
    s.directory_view(&org, "par", 0, 30);
    assert_eq!(asked(&mut s), [DirectoryAsk::Search { query: "par".into() }], "at the person's next gesture");
    says(&mut s, DirectoryAsk::Search { query: "par".into() }, Err(DirectoryNo::Failed { why: "offline".into() }));
    s.directory_again(&org);
    assert!(s.directory_view(&org, "", 0, 30).no == Some(DirectoryNo::NotBrowsable) && asked(&mut s).is_empty(), "what it can't do isn't");
    s.clock.now += 61;
    s.directory_view(&org, "par", 0, 30);
    assert_eq!(asked(&mut s), [DirectoryAsk::Search { query: "par".into() }]);
}

/// A Microsoft 365 account's permissions don't cover the address book: said, nothing asked.
#[test]
fn a_microsoft_365_account_says_what_its_permissions_do_not_cover() {
    let (mut s, org) = organisation();
    let mut m = s.account(&org).unwrap().config.clone();
    (m.id, m.email, m.ews, m.graph) = (String::new(), "ann@fabrikam.example".into(), None, Some("https://graph.microsoft.com".into()));
    s.add_account(m, None).unwrap();
    s.take_jobs();
    let m365 = s.accounts.iter().find(|a| a.config.graph.is_some()).unwrap().config.id.clone();
    assert_eq!(s.directory_view(&m365, "", 0, 30).no, Some(DirectoryNo::NotPermitted));
    assert_eq!(s.directory_view(&m365, "ann", 0, 30).no, Some(DirectoryNo::NotPermitted));
    assert!(!s.in_organisation(&m365, "bo@fabrikam.example"));
    assert!(asked(&mut s).is_empty());
}

/// A stranger's address is never sent to the directory; a colleague's is, when their card is
/// opened. Two who manage each other are each asked about once, when they're opened.
#[test]
fn only_a_colleagues_card_is_asked_for() {
    let (mut s, org) = organisation();
    for stranger in ["eve@evil.example", "eve@contoso.example.evil.example", "eve", "", "eve@"] {
        assert!(s.run("directory.card", &json!({"address": stranger})).is_err());
        assert!(s.run("directory.card", &json!({"address": stranger, "account": org})).is_err());
    }
    assert!(asked(&mut s).is_empty());
    let ann = DirectoryAsk::Card { address: "ann@contoso.example".into() };
    assert_eq!(s.run("directory.card", &json!({"address": "Ann@Contoso.example"})).unwrap()["state"], "loading");
    s.run("directory.card", &json!({"address": "ann@contoso.example"})).unwrap();
    assert_eq!(asked(&mut s), std::slice::from_ref(&ann));
    let card = |who: &str, manager: &str| {
        let c = ColleagueCard {
            who: Colleague { name: who.into(), address: format!("{who}@contoso.example"), ..Default::default() },
            manager: Some(Addressee::new(manager, format!("{manager}@fabrikam.example"), AddresseeKind::Person)),
            ..Default::default()
        };
        Ok(DirectorySaid::Card { card: Some(Box::new(c)) })
    };
    says(&mut s, ann, card("ann", "bo"));
    assert!(asked(&mut s).is_empty(), "the manager isn't asked about before they're opened");
    let out = s.run("directory.card", &json!({"address": "ann@contoso.example"})).unwrap();
    assert_eq!((out["state"].as_str(), out["card"]["manager"]["email"].as_str()), (Some("ready"), Some("bo@fabrikam.example")));
    // The address book named them: theirs opens too, though their domain is another.
    s.run("directory.card", &json!({"address": "bo@fabrikam.example"})).unwrap();
    assert_eq!(asked(&mut s), [DirectoryAsk::Card { address: "bo@fabrikam.example".into() }]);
    says(&mut s, DirectoryAsk::Card { address: "bo@fabrikam.example".into() }, Err(DirectoryNo::Failed { why: "busy".into() }));
    assert_eq!(s.card_known(&org, "bo@fabrikam.example"), Some(&CardState::No(DirectoryNo::Failed { why: "busy".into() })));
    s.run("directory.card", &json!({"address": "bo@fabrikam.example"})).unwrap();
    assert_eq!(asked(&mut s).len(), 1, "asked again at the person's word");
}

fn copy(people: u32, seq: u32) -> Book {
    let mut f = BookFile::new(seq, 5_000);
    (0..people).for_each(|i| assert!(f.push(&colleague(i))));
    f.into()
}

/// A copy is taken when the person asks, then serves the list, the search and what's typed with
/// nothing asked; looked at again after a day; and taken off this computer at their word, even
/// on its way.
#[test]
fn a_copy_serves_without_the_server() {
    let (mut s, org) = organisation();
    s.clock.now = 5_000;
    s.run("directory.download", &json!({"account": org})).unwrap();
    s.run("directory.download", &json!({"account": org})).unwrap();
    let ask = DirectoryAsk::Copy { known: None };
    assert_eq!(asked(&mut s), std::slice::from_ref(&ask));
    assert!(s.directory_copy(&org).taking);
    says(&mut s, ask, Ok(DirectorySaid::Book { book: copy(1_000, 3), fresh: true }));
    assert_eq!(s.directory_copy(&org).kept, Some((1_000, 5_000)));
    let v = s.directory_view(&org, "", 990, 30);
    assert_eq!((v.total, v.rows.len(), v.copy), (1_000, 10, Some(5_000)));
    assert_eq!(s.directory_view(&org, "p17@", 0, 30).rows, [Some(colleague(17))]);
    let field = crate::FieldId { window: 1, name: "to" };
    let offered = s.people_suggest(field, Some(&org), &quatrelle_model::addr::Accepts::RECIPIENTS, "p17@");
    assert_eq!(offered[0].who.address, "p17@contoso.example");
    assert!(asked(&mut s).is_empty());

    s.apply(Event::Status { account: org.clone(), status: SyncStatus::Online { at: 5_000 } });
    s.tick();
    assert!(asked(&mut s).is_empty(), "not a day old");
    s.clock.now += 86_401;
    s.tick();
    s.tick();
    assert_eq!(asked(&mut s), [DirectoryAsk::Copy { known: Some(3) }]);
    s.run("directory.forget", &json!({"account": org})).unwrap();
    says(&mut s, DirectoryAsk::Copy { known: Some(3) }, Ok(DirectorySaid::Book { book: copy(10, 4), fresh: true }));
    assert_eq!(s.directory_copy(&org), crate::CopyState::default(), "one that comes after isn't kept");
    assert!(s.people_suggest(field, Some(&org), &quatrelle_model::addr::Accepts::RECIPIENTS, "p17@").is_empty());
}

/// The people seen are kept with their day, serve what's typed after a restart, and go with the
/// account; a copy kept is opened again.
#[test]
fn the_people_seen_are_kept_and_go_with_the_account() {
    let store = Store::memory();
    let (mut s, org) = organisation_in(store.clone());
    s.clock.now = 1_000;
    s.directory_view(&org, "per", 0, 30);
    says(&mut s, DirectoryAsk::Search { query: "per".into() }, Ok(DirectorySaid::Found { people: vec![colleague(1), colleague(2)], more: false }));
    s.clock.now = 1_011;
    s.tick();
    drop(s);
    let (mut s, org) = organisation_in(store.clone());
    s.take_jobs();
    let field = crate::FieldId { window: 1, name: "to" };
    assert_eq!(s.people_suggest(field, Some(&org), &quatrelle_model::addr::Accepts::RECIPIENTS, "person 00002")[0].who.address, "p2@contoso.example");
    assert_eq!(s.colleague_kept(&org, "P2@contoso.example"), Some((colleague(2), 1_000)));
    assert!(asked(&mut s).is_empty(), "no copy, none opened");
    s.run("directory.download", &json!({})).unwrap();
    s.take_jobs();
    says(&mut s, DirectoryAsk::Copy { known: None }, Ok(DirectorySaid::Book { book: copy(5, 1), fresh: true }));
    drop(s);
    let (mut s, org) = organisation_in(store.clone());
    s.take_jobs();
    assert!(s.directory_view(&org, "", 0, 30).searching);
    assert_eq!(asked(&mut s), [DirectoryAsk::Open]);
    says(&mut s, DirectoryAsk::Open, Ok(DirectorySaid::Book { book: copy(5, 1), fresh: false }));
    assert_eq!(s.directory_view(&org, "", 0, 30).total, 5);
    let files = || store.snapshot(|f| f.contains("directory")).len();
    assert!(files() > 0);
    s.remove_account(&org).unwrap();
    assert_eq!(files(), 0);
}
