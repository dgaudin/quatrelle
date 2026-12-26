// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: the sharing buttons of each module's ribbon — a folder's, calendar's, address book's
//! or task list's permissions, a calendar or contacts shared, someone else's contacts or tasks
//! opened — greyed with why off Exchange; on an Exchange account the permissions read, edited,
//! summed up and written only on the second click, a share's notice opened as a draft once the
//! server has it; and the windows drawn at each step for the tour.

use quatrelle_engine::PermissionsView;
use quatrelle_engine::model::job::{Level, Permission, PermissionFolder, PermissionGap, PermissionSet, Who};
use quatrelle_engine::model::pim::CalendarInfo;
use quatrelle_engine::model::{Event, SyncStatus};

use super::main_ribbon::{click, texts};
use super::*;
use crate::{Action, RibbonTab};

fn user(address: &str) -> Who {
    Who::User { address: address.into(), name: String::new(), sid: String::new() }
}

fn at(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

fn calendar_set() -> PermissionSet {
    PermissionSet { calendar: true, entries: vec![at(Who::Default, Level::FreeBusyTimeOnly), at(Who::Anonymous, Level::None)], ..Default::default() }
}

/// A window on a calendar's permissions in one state, for the tour.
fn view(read: Option<PermissionSet>, loading: bool, gaps: Option<Vec<PermissionGap>>) -> PermissionsView {
    PermissionsView {
        account: "sample".into(),
        folder: PermissionFolder::Calendar { id: "ews:calendar".into() },
        name: "Calendar".into(),
        ask: 1,
        read,
        loading,
        writing: false,
        error: None,
        asked: None,
        gaps,
        revision: 1,
        share: None,
        notice_opened: None,
        shared: false,
        found: None,
        finding: false,
        known: Vec::new(),
    }
}

/// For the tour: the permissions window reading, listing (a person picked, everyone given more
/// than the usual), summing up, after a write that didn't do all, unknown; the share window
/// choosing and summing up; the open-shared windows for contacts and tasks. Back as before.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let before = a.session.permissions.clone();
    let mut set = calendar_set();
    set.entries.push(Permission { said: Some(Level::Reviewer), ..at(user("ana@contoso.example"), Level::Author) });
    set.entries[0] = at(Who::Default, Level::Reviewer);
    set.unknown = vec!["NT User:S-1-5-21-404".into()];
    let gaps = vec![
        PermissionGap::Other { who: user("ana@contoso.example"), asked: Level::Editor, got: Level::Author },
        PermissionGap::Kept { who: user("bo@contoso.example"), level: Level::Reviewer },
        PermissionGap::Missing { who: Who::Default, asked: Level::None },
        PermissionGap::Extra { who: user("cy@contoso.example"), level: Level::Contributor },
    ];
    let folder = PermissionFolder::Calendar { id: "ews:calendar".into() };
    for (v, pick, review) in [
        (view(None, true, None), None, false),
        (view(Some(set.clone()), false, None), Some(0), false),
        (view(Some(set.clone()), false, None), Some(2), false),
        (view(Some(set.clone()), false, Some(gaps)), None, false),
        (view(Some(set.clone()), false, None), None, true),
        (PermissionsView { error: Some("the server refused: ErrorAccessDenied".into()), ..view(None, false, None) }, None, false),
    ] {
        a.session.permissions = Some(v);
        let mut acts = Vec::new();
        crate::dialogs::open_permissions("sample", folder.clone(), "Calendar", false, &mut acts);
        if let Some(Action::Dialog(Dialog::Permissions(mut f))) = acts.pop() {
            f.taken = Some(1);
            f.entries = set.entries.clone();
            f.entries.push(at(user("new@contoso.example"), Level::Reviewer));
            f.selected = pick;
            f.reviewing = review;
            f.book = pick == Some(2);
            a.ui.dialog = Some(Dialog::Permissions(f));
            frame(ctx, a, vec![]);
        }
    }
    a.session.permissions = Some(view(Some(set), false, None));
    for (step, email) in [(false, "anne@contoso.example"), (true, "anne@contoso.example"), (false, "")] {
        let mut acts = Vec::new();
        crate::dialogs::open_permissions("sample", folder.clone(), "Calendar", true, &mut acts);
        if let Some(Action::Dialog(Dialog::Share(mut f))) = acts.pop() {
            f.email = email.into();
            f.reviewing = step;
            a.ui.dialog = Some(Dialog::Share(f));
            frame(ctx, a, vec![]);
        }
    }
    for what in [crate::dialogs::OpenWhat::Contacts, crate::dialogs::OpenWhat::Tasks] {
        a.ui.dialog = Some(Dialog::open_shared(what));
        frame(ctx, a, vec![]);
    }
    a.ui.dialog = None;
    a.session.permissions = before;
}

/// The sample's mailbox (not Exchange): every sharing button drawn, greyed, opening nothing.
#[test]
fn sharing_buttons_are_greyed_off_exchange() {
    let (mut a, dir) = app("ribbon-sharing-off");
    let ctx = egui::Context::default();
    for (module, tab, labels) in [
        ("mail", RibbonTab::Folder, &["Folder permissions"][..]),
        ("calendar", RibbonTab::Home, &["Share calendar", "Calendar permissions"][..]),
        ("calendar", RibbonTab::Folder, &["Calendar permissions"][..]),
        ("people", RibbonTab::Home, &["Share contacts", "Open shared contacts"][..]),
        ("people", RibbonTab::Folder, &["Share contacts", "Open shared contacts", "Address book permissions"][..]),
        ("tasks", RibbonTab::Folder, &["Open shared tasks", "Task list permissions"][..]),
    ] {
        a.run("view.module", json!({"name": module}));
        if module == "mail" {
            a.run("list.open", json!({"key": "sample:1:1:INBOX"}));
        }
        a.ui.tab = tab;
        let drawn = texts(&ctx, &mut a);
        for label in labels {
            assert!(drawn.iter().any(|t| t == label), "{label} on {module}'s {tab:?}: {drawn:?}");
            click(&ctx, &mut a, label);
            assert!(a.ui.dialog.is_none() && a.session.permissions.is_none(), "{label} greyed: {:?}", a.ui.dialog.is_some());
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// An Exchange account's calendar shared from Calendar › Home: the permissions read, the person
/// and what they see chosen, the summary, then the write; the notice opens as a draft once the
/// server lists them, and nothing is sent.
#[test]
fn a_calendar_is_shared_from_the_ribbon_on_exchange() {
    let (mut a, dir) = app("ribbon-sharing-ews");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: NOW } });
    a.session.pim_mut(&id).calendars = vec![CalendarInfo { id: "ews:calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }];
    a.session.take_jobs();
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = RibbonTab::Home;
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Share calendar");
    assert!(matches!(&a.ui.dialog, Some(Dialog::Share(f)) if f.account == id), "the share window");
    let ask = a.session.permissions.as_ref().map(|v| v.ask).expect("its permissions asked for");
    a.session.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(calendar_set()), wrote: false, error: None });
    if let Some(Dialog::Share(f)) = &mut a.ui.dialog {
        f.email = "anne@contoso.example".into();
        f.level = Level::Reviewer;
    }
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Continue");
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.starts_with("Added: anne@contoso.example")), "the summary: {drawn:?}");
    assert!(a.session.permissions.as_ref().is_some_and(|v| !v.writing), "nothing written yet");
    click(&ctx, &mut a, "Share");
    let v = a.session.permissions.clone().unwrap();
    assert!(v.writing && v.asked.as_ref().is_some_and(|s| s.iter().any(|p| p.who.address() == Some("anne@contoso.example"))));
    // The permissions changed since they were read: nothing was written; the window goes back
    // to its form, saying so (not that the server refused), and no notice opens.
    let changed = quatrelle_engine::model::job::PERMISSIONS_CHANGED.to_string();
    let mut now = calendar_set();
    now.entries.push(at(user("cy@contoso.example"), Level::Reviewer));
    a.session.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(now), wrote: false, error: Some(changed.clone()) });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == &changed), "said: {drawn:?}");
    assert!(!drawn.iter().any(|t| t.starts_with("The server didn't give") || t.starts_with("The server said")), "{drawn:?}");
    assert!(matches!(&a.ui.dialog, Some(Dialog::Share(f)) if !f.asked && !f.reviewing), "back to the form");
    assert!(!a.session.all_composes().any(|c| c.to == "anne@contoso.example"), "no notice");
    click(&ctx, &mut a, "Continue");
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Share");
    let v = a.session.permissions.clone().unwrap();
    assert!(v.writing, "confirmed again");
    // The server lists Anne as asked: the notice opens as a draft to her, the window closes.
    let got = PermissionSet { calendar: true, entries: v.asked.clone().unwrap(), ..Default::default() };
    a.session.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(got), wrote: true, error: None });
    texts(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "closed once the notice is open");
    assert!(a.session.all_composes().any(|c| c.to == "anne@contoso.example" && c.subject.contains("Calendar")), "the notice, a draft");
    let _ = std::fs::remove_dir_all(dir);
}

/// The permissions window on an Exchange folder: a person's level changed in it, then the
/// summary, then written only on the second click, the set the one read with that change.
#[test]
fn a_folders_permissions_are_written_on_the_second_click() {
    let (mut a, dir) = app("ribbon-permissions-ews");
    let ctx = egui::Context::default();
    let id = a
        .session
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    a.session.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: NOW } });
    a.session.pim_mut(&id).calendars = vec![CalendarInfo { id: "ews:calendar".into(), name: "Calendar".into(), main: true, ..Default::default() }];
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = RibbonTab::Folder;
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Calendar permissions");
    let ask = a.session.permissions.as_ref().map(|v| v.ask).expect("asked for");
    let mut read = calendar_set();
    read.entries.push(at(user("bo@contoso.example"), Level::Editor));
    a.session.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(read), wrote: false, error: None });
    texts(&ctx, &mut a);
    // Bo given less: the window's own copy changes, nothing goes yet.
    if let Some(Dialog::Permissions(f)) = &mut a.ui.dialog {
        let bo = f.entries.iter_mut().find(|p| p.who.address() == Some("bo@contoso.example")).unwrap();
        bo.rights = Level::Reviewer.rights().unwrap();
    }
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Review the changes");
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.starts_with("Changed: bo@contoso.example")), "{drawn:?}");
    assert!(!a.session.permissions.as_ref().unwrap().writing);
    click(&ctx, &mut a, "Write to the server");
    let v = a.session.permissions.clone().unwrap();
    assert!(v.writing);
    let asked = v.asked.unwrap();
    assert_eq!(asked.len(), 3, "the set read, with the change alone");
    assert_eq!(asked.iter().find(|p| p.who.address() == Some("bo@contoso.example")).map(|p| p.level(true)), Some(Level::Reviewer));
    let _ = std::fs::remove_dir_all(dir);
}
