// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a calendar or address book shared on a server that takes people one by one —
//! which folders of a CalDAV and a Microsoft 365 account can be, people named only as the server
//! found them, its own levels alone, nobody taken off who can't be, and the notice opened for
//! someone with an address only.

use quatrelle_model::job::{
    Job, Level, Permission, PermissionFolder, PermissionSet, Rights, Role, ShareAnswer, ShareInvitation, ShareInvitations, Sharees, Terms, Who,
};
use quatrelle_model::pim::{BookInfo, CalendarInfo};
use quatrelle_model::{Event, SyncStatus};

use super::*;
use crate::PermissionsRefusal as R;

pub(super) const CAL: &str = "https://cloud.studio.example/dav/cal/work/";
pub(super) const BOOK: &str = "https://cloud.studio.example/dav/card/main/";

pub(super) fn at(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

pub(super) fn person(id: &str, name: &str, address: &str) -> Who {
    Who::Principal { href: format!("principal:principals/{id}"), name: name.into(), address: address.into(), group: id.starts_with("groups/") }
}

fn user(address: &str) -> Who {
    Who::User { address: address.into(), name: String::new(), sid: String::new() }
}

pub(super) fn nextcloud(entries: Vec<Permission>) -> PermissionSet {
    PermissionSet {
        calendar: true,
        entries,
        terms: Some(Terms { levels: vec![Level::Editor, Level::Reviewer], find: true, ..Default::default() }),
        ..Default::default()
    }
}

/// An account of this address, connected, with `calendars` and `books`.
pub(super) fn account(name: &str, params: serde_json::Value, calendars: Vec<CalendarInfo>, books: Vec<BookInfo>) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &params).unwrap()["account"].as_str().unwrap().to_string();
    s.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: 1 } });
    let p = s.pim_mut(&id);
    p.calendars = calendars;
    p.books = books;
    s.take_jobs();
    (s, id)
}

pub(super) fn dav(name: &str) -> (Session, String) {
    let calendar = |id: &str, read_only| CalendarInfo { id: id.into(), name: "Work".into(), read_only, ..Default::default() };
    account(
        name,
        json!({"email": "zoe@studio.example", "password": "pw", "imap": {"host": "mail.studio.example", "port": 993, "security": "tls"}, "smtp": {"host": "mail.studio.example", "port": 465, "security": "tls"}}),
        vec![calendar(CAL, false), calendar("https://cloud.studio.example/dav/cal/ana/", true), calendar("local", false)],
        vec![BookInfo { id: BOOK.into(), name: "Main".into(), ..Default::default() }],
    )
}

pub(super) fn opened(s: &mut Session, account: &str, kind: &str, id: &str, set: PermissionSet) -> u64 {
    s.run("folder.permissions", &json!({"account": account, "kind": kind, "id": id})).unwrap();
    let Some(Job::FolderPermissions { ask, set: None, .. }) = s.take_jobs().pop() else { panic!("asked") };
    s.apply(Event::FolderPermissions { account: account.into(), ask, read: Some(set), wrote: false, error: None });
    ask
}

#[test]
fn an_accounts_own_calendars_and_books_can_be_shared_where_its_server_shares() {
    let (s, id) = dav("share-dav-which");
    let calendar = |id: &str| PermissionFolder::Calendar { id: id.into() };
    assert_eq!(s.permissions_refused(&id, &calendar(CAL)), None);
    assert_eq!(s.permissions_refused(&id, &PermissionFolder::Contacts { id: BOOK.into() }), None);
    assert_eq!(s.permissions_refused(&id, &calendar("https://cloud.studio.example/dav/cal/ana/")), Some(R::NotOwn), "someone's, read only");
    assert_eq!(s.permissions_refused(&id, &calendar("https://elsewhere.example/cal/")), Some(R::NoFolder), "not one of the account's");
    assert_eq!(s.permissions_refused(&id, &PermissionFolder::Mail { path: "INBOX".into() }), Some(R::NotExchange));
    done(s);

    let own = |id: &str, not_own| CalendarInfo { id: id.into(), name: "C".into(), not_own, ..Default::default() };
    let (mut s, id) = account(
        "share-graph-which",
        json!({"email": "zoe@contoso.example", "password": "pw", "graph": "https://graph.example/v1.0"}),
        vec![own("c1", false), own("c2", true)],
        vec![BookInfo { id: "graph:contacts".into(), name: "Contacts".into(), ..Default::default() }],
    );
    assert_eq!(s.permissions_refused(&id, &calendar("c1")), None);
    assert_eq!(s.permissions_refused(&id, &calendar("c2")), Some(R::NotOwn));
    assert_eq!(s.permissions_refused(&id, &PermissionFolder::Contacts { id: "graph:contacts".into() }), Some(R::Graph));
    s.apply(Event::Status { account: id.clone(), status: SyncStatus::Offline });
    assert_eq!(s.permissions_refused(&id, &calendar("c1")), Some(R::Offline));
    done(s);
}

/// On a Nextcloud, only someone its search found is added, as it named them: not an address or
/// an id made up, nor a name put on one; and at one of its levels.
#[test]
fn only_someone_the_server_found_is_added() {
    let (mut s, id) = dav("share-dav-found");
    let share = |who: &str, level: &str, confirm: bool| json!({"calendar": CAL, "email": who, "level": level, "subject": "Work", "body": "It's yours to see.", "confirm": confirm});
    assert!(matches!(s.run("folder.findPeople", &json!({"text": "ana"})), Err(CmdError::Disabled(_))), "nothing open");
    let ask = opened(&mut s, &id, "calendar", CAL, nextcloud(vec![]));
    assert!(s.run("calendar.share", &share("ana@studio.example", "reviewer", true)).is_err(), "not looked for");
    assert!(s.run("folder.findPeople", &json!({"text": " \u{202e} "})).is_err());
    s.run("folder.findPeople", &json!({"text": " a\u{202e}na\n"})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::FindSharees { text, .. }] if text == "ana"));
    assert!(s.run("folder.findPeople", &json!({"text": "bo"})).is_err(), "one at a time");
    let people = vec![
        person("users/ana", "Ana Diaz", "ana@studio.example"),
        person("groups/team", "Team", ""),
        person("users/ana2", "Ana Diaz", "both@studio.example"),
        person("users/ana3", "Ana Diaz", "both@studio.example"),
    ];
    // A late answer to another window is dropped.
    s.apply(Event::Sharees {
        account: id.clone(),
        ask: ask + 9,
        found: Sharees { people: vec![person("users/eve", "Ana Diaz", "ana@studio.example")], more: false },
        error: None,
    });
    assert!(s.permissions.as_ref().unwrap().finding);
    s.apply(Event::Sharees { account: id.clone(), ask, found: Sharees { people, more: false }, error: None });

    assert!(s.run("calendar.share", &share("both@studio.example", "reviewer", false)).is_err(), "two people of that address");
    assert!(s.run("calendar.share", &share("ana@studio.example", "freeBusyTimeOnly", false)).is_err(), "a level it doesn't have");
    let forged = json!({"entries": [{"who": {"kind": "principal", "href": "principal:principals/users/eve", "name": "Ana Diaz"}, "level": "reviewer"}], "confirm": true});
    assert!(s.run("folder.setPermissions", &forged).is_err());
    let owner = json!({"entries": [{"who": {"kind": "principal", "href": "principal:principals/users/ana"}, "level": "owner"}], "confirm": true});
    assert!(s.run("folder.setPermissions", &owner).is_err(), "a level this server doesn't give");
    let address = json!({"entries": [{"who": {"kind": "user", "address": "ana@studio.example"}, "level": "reviewer"}], "confirm": true});
    assert!(s.run("folder.setPermissions", &address).is_err());
    // Someone found, under a name the command made up: the server's is what's shown.
    let renamed =
        json!({"entries": [{"who": {"kind": "principal", "href": "principal:principals/users/ana", "name": "Nobody"}, "level": "reviewer"}]});
    let summary = s.run("folder.setPermissions", &renamed).unwrap();
    assert_eq!(summary["changes"][0]["who"]["name"], "Ana Diaz", "{summary}");
    assert_eq!(summary["changes"][0]["who"]["address"], "ana@studio.example");
    assert!(s.take_jobs().is_empty(), "nothing written without confirm");

    // Shared with Ana: her notice opens once the server lists her; a group has none.
    s.run("calendar.share", &share("ana@studio.example", "reviewer", true)).unwrap();
    let Some(Job::FolderPermissions { set: Some(set), seen: Some(_), .. }) = s.take_jobs().pop() else { panic!("written") };
    s.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(nextcloud(set)), wrote: true, error: None });
    let v = s.permissions.as_ref().unwrap();
    assert!(v.shared && v.notice_opened.is_some());
    assert_eq!(s.compose.as_ref().map(|c| c.to.as_str()), Some("ana@studio.example"));
    s.compose = None;
    s.run("calendar.share", &share("principal:principals/groups/team", "editor", true)).unwrap();
    let Some(Job::FolderPermissions { set: Some(set), .. }) = s.take_jobs().pop() else { panic!("written") };
    assert_eq!(set.len(), 2, "Ana as she was, and the group");
    s.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(nextcloud(set)), wrote: true, error: None });
    let v = s.permissions.as_ref().unwrap();
    assert!(v.shared && v.notice_opened.is_none() && s.compose.is_none());
    done(s);
}

/// Someone whose rights came as something Quatrelle doesn't know, a delegate, "My Organization":
/// left as they are when another is added, never taken off or raised past what the server allows.
#[test]
fn those_a_change_doesnt_name_stay_as_they_are() {
    let own = CalendarInfo { id: "c1".into(), name: "Calendar".into(), ..Default::default() };
    let (mut s, id) = account(
        "share-graph-stay",
        json!({"email": "zoe@contoso.example", "password": "pw", "graph": "https://graph.example/v1.0"}),
        vec![own],
        vec![],
    );
    let odd =
        Permission { rights: Rights { role: Role::Unknown, ..Default::default() }, unreadable: true, ..at(user("odd@contoso.example"), Level::None) };
    let mut terms = Terms { levels: vec![Level::Editor, Level::Reviewer, Level::FreeBusyTimeOnly], ..Default::default() };
    terms.fixed.insert(user("boss@contoso.example").key());
    terms.own_levels.insert(user("out@fabrikam.example").key(), vec![Level::FreeBusyTimeOnly]);
    terms.own_levels.insert(Who::Default.key(), vec![Level::Reviewer, Level::FreeBusyTimeOnly, Level::None]);
    let entries = vec![
        at(Who::Default, Level::FreeBusyTimeOnly),
        odd,
        at(user("del@contoso.example"), Level::Delegate),
        at(user("boss@contoso.example"), Level::Reviewer),
        at(user("out@fabrikam.example"), Level::FreeBusyTimeOnly),
    ];
    let set = PermissionSet { calendar: true, entries: entries.clone(), terms: Some(terms), ..Default::default() };
    opened(&mut s, &id, "calendar", "c1", set);
    let write = |s: &mut Session, entries: &[Permission]| s.run("folder.setPermissions", &json!({"entries": entries, "confirm": true}));
    let with = |who: usize, level: Level| {
        let mut e = entries.clone();
        e[who].rights = level.rights().unwrap();
        e
    };
    assert!(write(&mut s, &with(4, Level::Editor)).is_err(), "Graph allows them less");
    assert!(write(&mut s, &with(3, Level::DelegateWithPrivate)).is_err(), "a delegate is made in Outlook");
    let without_boss: Vec<Permission> = entries.iter().filter(|p| p.who.address() != Some("boss@contoso.example")).cloned().collect();
    assert!(write(&mut s, &without_boss).is_err(), "one that can't be taken off");
    let own_address = [entries.clone(), vec![at(user("zoe@contoso.example"), Level::Reviewer)]].concat();
    assert!(write(&mut s, &own_address).is_err());
    assert!(s.take_jobs().is_empty(), "nothing written");
    // Everyone given everything: warned about.
    let wide = s.run("folder.setPermissions", &json!({"entries": with(0, Level::Reviewer)})).unwrap();
    assert_eq!(wide["widened"], json!([{"kind": "default"}]), "{wide}");
    // Ana added, the rest given back as they came.
    let mut more = entries.clone();
    more.push(at(user("ana@contoso.example"), Level::Reviewer));
    let said = write(&mut s, &more).unwrap();
    assert_eq!(said["changes"].as_array().map(Vec::len), Some(1), "{said}");
    done(s);
}

/// A calendar shared with the owner is answered only as the server listed it, once, and the
/// calendars are read again after; nothing is asked of a server before the person does.
#[test]
fn a_calendar_shared_with_me_is_answered_as_it_was_listed() {
    let (mut s, id) = dav("share-dav-invited");
    assert_eq!(s.invited_account(), None, "no calendars' home found yet");
    assert!(s.run("calendar.invitations", &json!({})).is_err() && s.take_jobs().is_empty());
    s.pim_mut(&id).caldav_home = Some("https://cloud.studio.example/dav/cal/".into());
    assert_eq!(s.invited_account(), Some(id.as_str()));
    assert!(s.run("calendar.answerInvitation", &json!({"id": "u1", "accept": true})).is_err(), "none read");
    s.run("calendar.invitations", &json!({})).unwrap();
    let Some(Job::ShareInvitations { ask, answer: None, .. }) = s.take_jobs().pop() else { panic!("asked") };
    let to = ShareInvitation {
        uid: "u1".into(),
        host: "/cal/ana/".into(),
        address: "ana@studio.example".into(),
        calendar: "Work".into(),
        ..Default::default()
    };
    let listed = |waiting: Vec<ShareInvitation>| Some(ShareInvitations { waiting, ..Default::default() });
    // A late answer to another window is dropped.
    s.apply(Event::ShareInvitations { account: id.clone(), ask: ask + 1, read: listed(vec![]), done: false, error: None });
    assert!(s.invitations.as_ref().is_some_and(|v| v.loading));
    s.apply(Event::ShareInvitations { account: id.clone(), ask, read: listed(vec![to.clone()]), done: false, error: None });
    assert!(s.take_jobs().is_empty(), "reading them syncs nothing");
    for junk in [json!({"id": "u2", "accept": true}), json!({"id": "u1"}), json!({"id": "u1", "accept": "yes"})] {
        assert!(s.run("calendar.answerInvitation", &junk).is_err(), "{junk}");
    }
    s.run("calendar.answerInvitation", &json!({"id": "u1", "accept": true})).unwrap();
    assert!(s.run("calendar.answerInvitation", &json!({"id": "u1", "accept": false})).is_err(), "one at a time");
    assert_eq!(s.take_jobs(), [Job::ShareInvitations { account: id.clone(), ask, answer: Some(ShareAnswer { to, accept: true }) }]);
    s.apply(Event::ShareInvitations { account: id.clone(), ask, read: listed(vec![]), done: true, error: None });
    assert_eq!(s.take_jobs(), [Job::SyncDav { account: id.clone() }]);
    assert!(s.invitations.as_ref().is_some_and(|v| v.answering.is_none() && v.answered.as_ref().is_some_and(|a| a.accept)));
    s.run("calendar.closeInvitations", &json!({})).unwrap();
    assert!(s.invitations.is_none());
    done(s);
}
