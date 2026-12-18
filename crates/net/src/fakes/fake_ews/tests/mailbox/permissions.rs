// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A folder's permissions on Exchange: read, written whole and read again, as a server keeps
//! them (a named level given its rights, Custom's as written), refused, or kept otherwise than
//! asked; and the worker answering the job on the connection it belongs to.

use quatrelle_model::job::{Level, Permission, PermissionFolder, PermissionSet, Rights, Who, permission_gaps};

use super::*;
use crate::ews_sharing::{self, Target};

fn user(address: &str) -> Who {
    Who::User { address: address.into(), name: String::new(), sid: String::new() }
}

fn at(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

fn level_of(set: &PermissionSet, address: &str) -> Option<Level> {
    set.entries.iter().find(|p| p.who.address().is_some_and(|a| a.eq_ignore_ascii_case(address))).map(|p| p.level(set.calendar))
}

#[test]
fn a_folders_permissions_are_read_written_and_read_again() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.acl.unknown = vec!["NT User:S-1-5-21-404".into()];
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let mail = ews_sharing::target(&PermissionFolder::Mail { path: "INBOX".into() }, |p| (p == "INBOX").then(|| inbox.clone())).unwrap();

    // As the server has it at first: everyone and anonymous given nothing, an entry it can't name.
    let first = c.folder_permissions(&mail).unwrap();
    assert!(!first.calendar);
    assert_eq!(
        first.entries.iter().map(|p| (p.who.clone(), p.level(false))).collect::<Vec<_>>(),
        [(Who::Default, Level::None), (Who::Anonymous, Level::None)]
    );
    assert_eq!(first.unknown, ["NT User:S-1-5-21-404"]);

    // Written: a named level as its name alone, any other set right by right; read again, the
    // server gives the level's rights.
    let custom =
        Permission { rights: Rights { create_items: true, ..Level::Reviewer.rights().unwrap() }, ..at(user("bo@contoso.example"), Level::None) };
    let asked = vec![at(Who::Default, Level::None), at(Who::Anonymous, Level::None), at(user("anne@contoso.example"), Level::Editor), custom.clone()];
    c.set_folder_permissions(&mail, &asked).unwrap();
    let written = server.data.lock().unwrap().acl.written.last().cloned().unwrap();
    assert!(
        written.contains("<t:PermissionLevel>Editor</t:PermissionLevel>") && written.contains("<t:PermissionLevel>Custom</t:PermissionLevel>"),
        "{written}"
    );
    let again = c.folder_permissions(&mail).unwrap();
    assert_eq!(level_of(&again, "anne@contoso.example"), Some(Level::Editor));
    assert_eq!(again.get(&custom.who).map(|p| p.rights), Some(custom.rights));
    assert!(again.unknown.is_empty(), "the entries it couldn't name went with the write");
    assert!(permission_gaps(&asked, &first, &again).is_empty());

    // A calendar's, with its levels of availability: everyone sees when the user is busy.
    let calendar = ews_sharing::target(&PermissionFolder::Calendar { id: crate::ews_pim::CALENDAR.into() }, |_| None).unwrap();
    let set = c.folder_permissions(&calendar).unwrap();
    assert!(set.calendar);
    assert_eq!(set.get(&Who::Default).map(|p| p.level(true)), Some(Level::FreeBusyTimeOnly));
    let mut wanted = set.entries.clone();
    wanted.push(at(user("anne@contoso.example"), Level::FreeBusyTimeAndSubjectAndLocation));
    c.set_folder_permissions(&calendar, &wanted).unwrap();
    assert!(server.data.lock().unwrap().acl.written.last().unwrap().contains("<t:CalendarPermissionLevel>FreeBusyTimeAndSubjectAndLocation"));
    assert_eq!(level_of(&c.folder_permissions(&calendar).unwrap(), "anne@contoso.example"), Some(Level::FreeBusyTimeAndSubjectAndLocation));
}

#[test]
fn what_the_server_refuses_or_keeps_is_what_comes_back() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.acl.sticky = vec![at(user("kept@contoso.example"), Level::Reviewer)];
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let t = Target { element: format!("<t:FolderId Id=\"{inbox}\"/>"), kind: "Folder", calendar: false };
    let before = c.folder_permissions(&t).unwrap();
    assert_eq!(level_of(&before, "kept@contoso.example"), Some(Level::Reviewer));

    // Taken off, the server keeps them all the same: the gap says so.
    let asked: Vec<Permission> = before.entries.iter().filter(|p| p.who.is_everyone()).cloned().collect();
    c.set_folder_permissions(&t, &asked).unwrap();
    let after = c.folder_permissions(&t).unwrap();
    let gaps = permission_gaps(&asked, &before, &after);
    assert_eq!(gaps, [quatrelle_model::job::PermissionGap::Kept { who: after.entries[2].who.clone(), level: Level::Reviewer }]);

    // Someone the server doesn't know: refused, nothing written.
    let mut unknown = asked.clone();
    unknown.push(at(user("ghost@nobody.example"), Level::Author));
    let e = c.set_folder_permissions(&t, &unknown).unwrap_err();
    assert!(e.to_string().contains("ErrorInvalidUserInfo"), "{e}");
    // A write refused outright.
    server.data.lock().unwrap().acl.refuse_writes = true;
    assert!(c.set_folder_permissions(&t, &asked).is_err());
    // An entry that can't be named isn't sent at all.
    let nameless = vec![at(Who::User { address: String::new(), name: "Someone".into(), sid: String::new() }, Level::Author)];
    let writes = server.data.lock().unwrap().acl.written.len();
    assert!(c.set_folder_permissions(&t, &nameless).is_err());
    assert_eq!(server.data.lock().unwrap().acl.written.len(), writes, "nothing went to the server");
    // A folder that isn't there.
    let gone = Target { element: "<t:FolderId Id=\"NOPE\"/>".into(), kind: "Folder", calendar: false };
    assert!(c.folder_permissions(&gone).is_err());
}

#[test]
fn the_worker_answers_on_the_connection_each_folder_belongs_to() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-permissions");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));

    // A calendar's, read, written then read again.
    let calendar = PermissionFolder::Calendar { id: crate::ews_pim::CALENDAR.into() };
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 6, folder: calendar.clone(), set: None, seen: None });
    let seen = until(&pool, "the calendar's permissions", |e| matches!(e, Event::FolderPermissions { ask: 6, .. }));
    let Some(Event::FolderPermissions { read: Some(shown), .. }) = seen.last().cloned() else { panic!("{seen:?}") };
    let set = vec![at(Who::Default, Level::FreeBusyTimeOnly), at(Who::Anonymous, Level::None), at(user("anne@contoso.example"), Level::Reviewer)];
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 7, folder: calendar, set: Some(set), seen: Some(shown) });
    let seen = until(&pool, "the calendar's permissions", |e| matches!(e, Event::FolderPermissions { ask: 7, .. }));
    let Some(Event::FolderPermissions { read: Some(read), wrote, error, .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(*wrote && error.is_none(), "{error:?}");
    assert_eq!(level_of(read, "anne@contoso.example"), Some(Level::Reviewer));

    // A mail folder's, by its path (the main connection knows its id).
    pool.submit(Job::FolderPermissions {
        account: "a1".into(),
        ask: 8,
        folder: PermissionFolder::Mail { path: "INBOX".into() },
        set: None,
        seen: None,
    });
    let seen = until(&pool, "the Inbox's permissions", |e| matches!(e, Event::FolderPermissions { ask: 8, .. }));
    let Some(Event::FolderPermissions { read: Some(read), wrote: false, error: None, .. }) = seen.last() else { panic!("{seen:?}") };
    assert!(!read.calendar && read.get(&Who::Default).is_some());

    // The Contacts and the Tasks, by their names; a folder not of the mailbox refused, with why.
    for (ask, folder) in
        [(9, PermissionFolder::Contacts { id: crate::ews_pim::CONTACTS.into() }), (10, PermissionFolder::Tasks { id: String::new() })]
    {
        pool.submit(Job::FolderPermissions { account: "a1".into(), ask, folder, set: None, seen: None });
        let seen = until(&pool, "permissions", |e| matches!(e, Event::FolderPermissions { ask: a, .. } if *a == ask));
        assert!(matches!(seen.last(), Some(Event::FolderPermissions { read: Some(_), error: None, .. })), "{seen:?}");
    }
    pool.submit(Job::FolderPermissions {
        account: "a1".into(),
        ask: 11,
        folder: PermissionFolder::Calendar { id: "shared:anne@contoso.example".into() },
        set: None,
        seen: None,
    });
    let seen = until(&pool, "a refusal", |e| matches!(e, Event::FolderPermissions { ask: 11, .. }));
    assert!(matches!(seen.last(), Some(Event::FolderPermissions { read: None, wrote: false, error: Some(_), .. })), "{seen:?}");

    // An account not connected is answered at once.
    pool.submit(Job::FolderPermissions {
        account: "nobody".into(),
        ask: 12,
        folder: PermissionFolder::Mail { path: "INBOX".into() },
        set: None,
        seen: None,
    });
    let seen = until(&pool, "offline", |e| matches!(e, Event::FolderPermissions { ask: 12, .. }));
    assert!(matches!(seen.last(), Some(Event::FolderPermissions { error: Some(e), .. }) if e.contains("offline")), "{seen:?}");
}

/// Someone given rights from Outlook between the read the person was shown the changes against
/// and the write: read again just before writing, the server's set isn't that one, so nothing
/// is written (the write took them off, unseen), and what it has now comes back with why. Shown
/// again and confirmed, the write goes, the person given rights since kept.
#[test]
fn a_write_takes_off_nobody_given_rights_since_the_read() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    let server = serve(d);
    let store = crate::fake::tests_store("ews-permissions-changed");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account = AccountConfig {
        id: "a1".into(),
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let calendar = || PermissionFolder::Calendar { id: crate::ews_pim::CALENDAR.into() };
    let answer = |pool: &crate::worker::Pool, ask: u64| {
        let seen = until(pool, "the calendar's permissions", |e| matches!(e, Event::FolderPermissions { ask: a, .. } if *a == ask));
        match seen.last().cloned() {
            Some(Event::FolderPermissions { read, wrote, error, .. }) => (read, wrote, error),
            other => panic!("{other:?}"),
        }
    };
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 1, folder: calendar(), set: None, seen: None });
    let (Some(first), ..) = answer(&pool, 1) else { panic!("read") };
    let start = vec![at(Who::Default, Level::FreeBusyTimeOnly), at(Who::Anonymous, Level::None)];
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 2, folder: calendar(), set: Some(start), seen: Some(first) });
    let (Some(shown), true, None) = answer(&pool, 2) else { panic!("written") };
    // From Outlook, meanwhile: Bo is given Reviewer.
    for (_, set) in server.data.lock().unwrap().acl.sets.iter_mut() {
        set.push(at(user("bo@contoso.example"), Level::Reviewer));
    }
    let writes = server.data.lock().unwrap().acl.written.len();
    // The person, shown `shown`, adds Anne.
    let mut wanted = shown.entries.clone();
    wanted.push(at(user("anne@contoso.example"), Level::Reviewer));
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 3, folder: calendar(), set: Some(wanted.clone()), seen: Some(shown) });
    let (now, wrote, error) = answer(&pool, 3);
    assert!(!wrote && error.as_deref() == Some(quatrelle_model::job::PERMISSIONS_CHANGED), "{error:?}");
    assert_eq!(server.data.lock().unwrap().acl.written.len(), writes, "nothing written");
    let now = now.expect("what the server has now");
    assert_eq!(level_of(&now, "bo@contoso.example"), Some(Level::Reviewer), "Bo kept");
    assert_eq!(level_of(&now, "anne@contoso.example"), None);
    // Shown again, the person confirms: written, Bo kept.
    let mut wanted = now.entries.clone();
    wanted.push(at(user("anne@contoso.example"), Level::Reviewer));
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 4, folder: calendar(), set: Some(wanted), seen: Some(now) });
    let (Some(after), true, None) = answer(&pool, 4) else { panic!("written") };
    assert_eq!(level_of(&after, "bo@contoso.example"), Some(Level::Reviewer));
    assert_eq!(level_of(&after, "anne@contoso.example"), Some(Level::Reviewer));
    // A write without the set it was shown against isn't made.
    pool.submit(Job::FolderPermissions { account: "a1".into(), ask: 5, folder: calendar(), set: Some(Vec::new()), seen: None });
    let (_, wrote, error) = answer(&pool, 5);
    assert!(!wrote && error.is_some());
    assert_eq!(level_of(&c_read(&server), "bo@contoso.example"), Some(Level::Reviewer), "nobody taken off");
}

/// The calendar's set as the fake server keeps it.
fn c_read(server: &Server) -> PermissionSet {
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    let t = ews_sharing::target(&PermissionFolder::Calendar { id: crate::ews_pim::CALENDAR.into() }, |_| None).unwrap();
    c.folder_permissions(&t).unwrap()
}
