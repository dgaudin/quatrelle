// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A share through a worker, on a CalDAV server whose mail server is out of reach and on
//! Microsoft 365: only what changes is sent, nothing is asked twice, a lost answer is settled by
//! reading again, and a refusal midway says how far it went and takes nobody's access away.

use quatrelle_model::job::{Level, PermissionSet, Who};
use quatrelle_model::pim::{CalendarInfo, PIM_DOC, Pim};
use quatrelle_model::{Security, ServerConfig};

use super::*;
use crate::fakes::fake_dav::{self, CAL};
use crate::fakes::fake_graph::{self, sharing::entry};

fn at(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

fn user(address: &str) -> Who {
    Who::User { address: address.into(), name: String::new(), sid: String::new() }
}

fn worker(acc: AccountConfig, password: &str, calendar: &str, name: &str) -> (Worker, Pool) {
    let store = crate::fake::tests_store(name);
    let pim = Pim {
        calendars: vec![CalendarInfo { id: calendar.into(), name: "Work".into(), ..Default::default() }],
        caldav_home: calendar.strip_suffix("work/").map(str::to_string),
        ..Default::default()
    };
    store.save_account_doc("a1", PIM_DOC, &pim).unwrap();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    (Worker::new(acc, Auth::shared(password.to_string().into()), store, pool.sink.clone(), SyncOptions::default()), pool)
}

fn on_dav(s: &fake_dav::Server, name: &str) -> (Worker, Pool, String) {
    let nowhere = ServerConfig { host: "127.0.0.1".into(), port: 1, security: Security::None };
    let acc = AccountConfig { id: "a1".into(), email: fake_dav::USER.into(), imap: nowhere.clone(), smtp: nowhere, ..Default::default() };
    let url = format!("{}{CAL}", s.base);
    let (w, pool) = worker(acc, fake_dav::PASSWORD, &url, name);
    (w, pool, url)
}

fn on_graph(s: &fake_graph::Server, name: &str) -> (Worker, Pool) {
    let acc = AccountConfig { id: "a1".into(), email: "riley@contoso.example".into(), graph: Some(s.base.clone()), ..Default::default() };
    let (mut w, pool) = worker(acc, fake_graph::TOKEN, "c1", name);
    w.connect().unwrap();
    (w, pool)
}

type Said = (Option<PermissionSet>, bool, Option<String>);

fn ask(w: &mut Worker, pool: &Pool, id: &str, set: Option<Vec<Permission>>, seen: Option<PermissionSet>) -> Said {
    w.handle(Job::FolderPermissions { account: "a1".into(), ask: 7, folder: PermissionFolder::Calendar { id: id.into() }, set, seen });
    loop {
        if let Event::FolderPermissions { read, wrote, error, .. } = pool.wait(std::time::Duration::from_secs(5)).expect("an answer") {
            return (read, wrote, error);
        }
    }
}

#[test]
fn a_share_on_caldav_is_sent_once_and_read_again() {
    let s = fake_dav::serve();
    s.data.lock().unwrap().shares_as_nextcloud();
    let (mut w, pool, url) = on_dav(&s, "share-dav");
    let (read, wrote, error) = ask(&mut w, &pool, &url, None, None);
    let seen = read.unwrap();
    assert!(!wrote && error.is_none() && seen.entries.is_empty(), "{error:?}");
    w.handle(Job::FindSharees { account: "a1".into(), ask: 8, folder: PermissionFolder::Calendar { id: url.clone() }, text: "ana".into() });
    let ana = loop {
        if let Event::Sharees { ask: 8, found, error, .. } = pool.wait(std::time::Duration::from_secs(5)).expect("an answer") {
            assert!(error.is_none(), "{error:?}");
            break found.people.into_iter().next().unwrap();
        }
    };
    // Its answer lost: done all the same, as the server says, and asked once.
    s.data.lock().unwrap().shares.lose_answer = true;
    let (read, wrote, error) = ask(&mut w, &pool, &url, Some(vec![at(ana.clone(), Level::Editor)]), Some(seen.clone()));
    let now = read.unwrap();
    assert!(wrote && error.is_none(), "{error:?}");
    assert_eq!(now.get(&ana).map(|p| p.level(true)), Some(Level::Editor));
    assert_eq!(s.data.lock().unwrap().shares.posted.len(), 1);
    // Written against what was seen before Ana was there: nothing sent, what's there now shown.
    let (read, wrote, error) = ask(&mut w, &pool, &url, Some(vec![]), Some(seen));
    assert!(!wrote && error.is_some_and(|e| e.contains(PERMISSIONS_CHANGED)) && read.as_ref() == Some(&now));
    // Never without what was seen.
    assert!(!ask(&mut w, &pool, &url, Some(vec![]), None).1);
    assert_eq!(s.data.lock().unwrap().shares.posted.len(), 1);
    // Refused: said, and Ana keeps what she has.
    s.data.lock().unwrap().shares.refuse = Some("403 Forbidden");
    let (read, wrote, error) = ask(&mut w, &pool, &url, Some(vec![]), Some(now.clone()));
    assert!(!wrote && error.is_some_and(|e| e.contains("403")) && read == Some(now));
    // Another address than one of the account's calendars has nothing sent to it.
    let asked = s.data.lock().unwrap().log.len();
    assert!(ask(&mut w, &pool, &format!("{}/dav/cal/other/", s.base), None, None).2.is_some());
    assert_eq!(s.data.lock().unwrap().log.len(), asked);
}

#[test]
fn a_microsoft_365_calendar_is_shared_person_by_person() {
    let mut d = fake_graph::Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.sharing.with.insert(
        "c1".into(),
        vec![
            entry("", "My Organization", "freeBusyRead"),
            entry("bo@contoso.example", "Bo", "read"),
            entry("cy@contoso.example", "Cy", "delegateWithPrivateEventAccess"),
            entry("dee@contoso.example", "Dee", "custom"),
        ],
    );
    let s = fake_graph::serve(d);
    let (mut w, pool) = on_graph(&s, "share-graph");
    let seen = ask(&mut w, &pool, "c1", None, None).0.unwrap();
    assert_eq!(seen.entries.len(), 4);
    let calls = |s: &fake_graph::Server| -> Vec<String> {
        let d = s.data.lock().unwrap();
        d.calls
            .iter()
            .filter(|c| c.contains("calendarPermissions") && !c.starts_with("GET"))
            .map(|c| c.replace("%2F", "/").replace("%40", "@"))
            .collect()
    };
    // Ana added (her answer lost), Bo changed, the others as they were: two requests, no more.
    s.data.lock().unwrap().sharing.lose_answer = true;
    let mut set = seen.entries.clone();
    set[1].rights = Level::Editor.rights().unwrap();
    set.push(at(user("ana@contoso.example"), Level::FreeBusyTimeAndSubjectAndLocation));
    let (read, wrote, error) = ask(&mut w, &pool, "c1", Some(set), Some(seen));
    let now = read.unwrap();
    assert!(wrote && error.is_none(), "{error:?}");
    assert_eq!(calls(&s), ["PATCH /me/calendars/c1/calendarPermissions/id/bo@contoso.example", "POST /me/calendars/c1/calendarPermissions"]);
    let level = |set: &PermissionSet, who: &str| set.get(&user(who)).map(|p| p.level(true));
    assert_eq!(level(&now, "ana@contoso.example"), Some(Level::FreeBusyTimeAndSubjectAndLocation));
    assert_eq!((level(&now, "bo@contoso.example"), level(&now, "cy@contoso.example")), (Some(Level::Editor), Some(Level::DelegateWithPrivate)));
    // Bo taken off, then a level refused: how far it went is what the server lists.
    s.data.lock().unwrap().sharing.refuse_role = Some("read");
    let mut set = now.entries.clone();
    set.retain(|p| p.who.address() != Some("bo@contoso.example"));
    if let Some(ana) = set.iter_mut().find(|p| p.who.address() == Some("ana@contoso.example")) {
        ana.rights = Level::Reviewer.rights().unwrap();
    }
    let (read, wrote, error) = ask(&mut w, &pool, "c1", Some(set), Some(now));
    let now = read.unwrap();
    assert!(!wrote && error.is_some(), "said");
    assert_eq!((level(&now, "bo@contoso.example"), level(&now, "ana@contoso.example")), (None, Some(Level::FreeBusyTimeAndSubjectAndLocation)));
    // Its contacts aren't shared this way.
    w.handle(Job::FolderPermissions {
        account: "a1".into(),
        ask: 9,
        folder: PermissionFolder::Contacts { id: "graph:contacts".into() },
        set: None,
        seen: None,
    });
    let said = loop {
        if let Event::FolderPermissions { ask: 9, error, .. } = pool.wait(std::time::Duration::from_secs(5)).expect("an answer") {
            break error.unwrap();
        }
    };
    assert!(said.contains("calendars only"), "{said}");
}

/// A public link made between the reading and the write: nothing is sent, and it's what's said.
#[test]
fn a_public_link_made_meanwhile_stops_the_write() {
    let s = fake_dav::serve();
    s.data.lock().unwrap().shares.dialect = Some(crate::dav::Dialect::CalendarServer);
    let (mut w, pool, url) = on_dav(&s, "share-link");
    let seen = ask(&mut w, &pool, &url, None, None).0.unwrap();
    s.data.lock().unwrap().shares.public.push(CAL.into());
    let wanted = vec![at(user("ana@studio.example"), Level::Reviewer)];
    let (read, wrote, error) = ask(&mut w, &pool, &url, Some(wanted.clone()), Some(seen));
    assert!(s.data.lock().unwrap().shares.posted.is_empty(), "nothing sent");
    assert!(!wrote && error.as_deref() == Some(quatrelle_model::job::PUBLIC_LINK_APPEARED), "{error:?}");
    // Shown with its link, then confirmed: written.
    let now = read.unwrap();
    assert!(now.is_public());
    assert!(ask(&mut w, &pool, &url, Some(wanted), Some(now)).1);
}
