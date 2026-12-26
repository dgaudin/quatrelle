// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: a calendar shared on a server that takes people one by one — on a Nextcloud, found
//! by its search, with who it is and the level said before the write, a public link said; the
//! levels a server gives alone; and the windows drawn for the tour.

use quatrelle_engine::model::job::{
    Level, Permission, PermissionFolder, PermissionSet, ShareAnswer, ShareInvitation, ShareInvitations, ShareReply, Sharees, Terms, Who,
};
use quatrelle_engine::model::pim::CalendarInfo;
use quatrelle_engine::model::{Event, SyncStatus};
use quatrelle_engine::{InvitationsView, PermissionsView};

use super::main_ribbon::{click, texts};
use super::*;
use crate::tests::pictures::raster::{Screen, save_under_each_other};
use crate::{Action, RibbonTab};

const CAL: &str = "https://cloud.studio.example/dav/cal/work/";

fn at(who: Who, level: Level) -> Permission {
    Permission { who, rights: level.rights().unwrap_or_default(), said: None, unreadable: false }
}

fn person(id: &str, name: &str, address: &str) -> Who {
    Who::Principal { href: format!("principal:principals/{id}"), name: name.into(), address: address.into(), group: id.starts_with("groups/") }
}

fn set(entries: Vec<Permission>) -> PermissionSet {
    let mut terms = Terms { levels: vec![Level::Editor, Level::Reviewer], find: true, public: true, ..Default::default() };
    if let Some(p) = entries.first() {
        terms.replies.insert(p.who.key(), ShareReply::Waiting);
    }
    PermissionSet { calendar: true, entries, terms: Some(terms), ..Default::default() }
}

fn found() -> Sharees {
    Sharees {
        people: vec![person("users/ana", "Ana Diaz", "ana@studio.example"), person("users/ana2", "Ana Diaz", ""), person("groups/team", "Team", "")],
        more: true,
    }
}

/// What the session holds while a window is open, and the window.
type Look = (String, Option<PermissionsView>, Option<InvitationsView>, Dialog);

/// The share window looking for someone, one picked, summed up; the permissions window with a
/// person who hasn't accepted; the calendars shared with the account: read, answered, some it
/// can't read, none held.
fn looks() -> Vec<Look> {
    let folder = PermissionFolder::Calendar { id: CAL.into() };
    let entries = vec![at(person("users/bo", "Bo", "bo@studio.example"), Level::Editor), at(person("groups/team", "Team", ""), Level::Reviewer)];
    let view = |finding: bool, found: Option<Sharees>| PermissionsView {
        account: "sample".into(),
        folder: folder.clone(),
        name: "Work".into(),
        ask: 1,
        read: Some(set(entries.clone())),
        loading: false,
        writing: false,
        error: None,
        asked: None,
        gaps: None,
        revision: 1,
        share: None,
        notice_opened: None,
        shared: false,
        found,
        finding,
        known: Vec::new(),
    };
    let ana = || person("users/ana", "Ana Diaz", "ana@studio.example");
    let mut out: Vec<Look> = Vec::new();
    for (name, v, picked, reviewing) in [
        ("finding", view(true, None), None, false),
        ("nobody", view(false, Some(Sharees::default())), None, false),
        ("picked", view(false, Some(found())), Some(ana()), false),
        ("summary", view(false, Some(found())), Some(ana()), true),
    ] {
        for share in [true, false] {
            let mut acts = Vec::new();
            crate::dialogs::open_permissions("sample", folder.clone(), "Work", share, &mut acts);
            let Some(Action::Dialog(mut dialog)) = acts.pop() else { continue };
            let mut wanted = entries.clone();
            wanted.push(at(ana(), Level::Reviewer));
            match &mut dialog {
                Dialog::Share(f) => (f.email, f.who, f.reviewing) = ("ana".into(), picked.clone(), reviewing),
                Dialog::Permissions(f) => (f.taken, f.entries, f.selected, f.reviewing) = (Some(1), wanted, Some(0), reviewing),
                _ => {}
            }
            out.push((format!("{name}-{}", if share { "share" } else { "permissions" }), Some(v.clone()), None, dialog));
        }
    }
    for (name, read, answered, error) in [
        ("reading", None, None, None),
        ("invited", Some(ShareInvitations { waiting: invited(), more: true, unread: 2, by_itself: false }), None, None),
        ("accepted", Some(ShareInvitations::default()), Some(true), None),
        ("by-itself", Some(ShareInvitations { by_itself: true, ..Default::default() }), None, None),
        ("failed", None, None, Some("HTTP 500")),
    ] {
        let answered = answered.and_then(|accept| Some(ShareAnswer { to: invited().pop()?, accept }));
        let loading = read.is_none() && error.is_none();
        let v = InvitationsView { account: "sample".into(), ask: 1, read, loading, answering: None, answered, error: error.map(str::to_string) };
        out.push((name.into(), None, Some(v), Dialog::Invitations));
    }
    out
}

/// For the tour: every window of [`looks`].
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let before = a.session.permissions.clone();
    for (_, permissions, invitations, dialog) in looks() {
        (a.session.permissions, a.session.invitations, a.ui.dialog) = (permissions, invitations, Some(dialog));
        frame(ctx, a, vec![]);
    }
    (a.session.permissions, a.session.invitations, a.ui.dialog) = (before, None, None);
}

fn invited() -> Vec<ShareInvitation> {
    let one = |uid: &str, from: &str, calendar: &str, write| ShareInvitation {
        uid: uid.into(),
        host: format!("/cal/{uid}/work/"),
        to: "mailto:zoe@studio.example".into(),
        from: from.into(),
        address: format!("{uid}@studio.example"),
        calendar: calendar.into(),
        write,
    };
    vec![one("ana", "Ana Diaz", "Work", true), one("bo", "", "", false)]
}

/// Calendar › Home › Open calendar: the calendars others share, who and what said in full, one
/// accepted with a click; closed, they're forgotten.
#[test]
fn a_calendar_shared_with_me_is_accepted_from_the_ribbon() {
    let (mut a, dir) = app("ribbon-sharing-invited");
    let ctx = egui::Context::default();
    let id =
        a.session.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: NOW } });
    a.session.pim_mut(&id).caldav_home = Some("https://cloud.studio.example/dav/cal/".into());
    a.session.take_jobs();
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = RibbonTab::Home;
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Open calendar");
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Calendars shared with me…");
    let ask = a.session.invitations.as_ref().map(|v| v.ask).expect("asked for");
    let read = |waiting| Some(ShareInvitations { waiting, ..Default::default() });
    a.session.apply(Event::ShareInvitations { account: id.clone(), ask, read: read(invited()), done: false, error: None });
    let drawn = texts(&ctx, &mut a);
    for said in [
        "Ana Diaz <ana@studio.example> shares the calendar “Work” with you",
        "You could read it and change it.",
        "bo@studio.example shares a calendar with you",
        "Once accepted, a calendar's name says who it's from, and the reminders of its appointments ring here like those of your own.",
    ] {
        assert!(drawn.iter().any(|t| t == said), "{said}: {drawn:?}");
    }
    click(&ctx, &mut a, "Accept");
    let v = a.session.invitations.clone().expect("open still");
    assert!(v.answering.as_ref().is_some_and(|x| x.accept && x.to.uid == "bo"), "the last one drawn: {v:?}");
    a.session.apply(Event::ShareInvitations { account: id, ask, read: read(vec![]), done: true, error: None });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.starts_with("Accepted:")), "{drawn:?}");
    click(&ctx, &mut a, "Close");
    assert!(a.ui.dialog.is_none() && a.session.invitations.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_calendar_is_shared_with_someone_the_server_finds() {
    let (mut a, dir) = app("ribbon-sharing-nextcloud");
    let ctx = egui::Context::default();
    let id =
        a.session.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: NOW } });
    a.session.pim_mut(&id).calendars = vec![CalendarInfo { id: CAL.into(), name: "Work".into(), ..Default::default() }];
    a.session.take_jobs();
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = RibbonTab::Home;
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Share calendar");
    let ask = a.session.permissions.as_ref().map(|v| v.ask).expect("asked for");
    a.session.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(set(vec![])), wrote: false, error: None });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t.starts_with("There's a public link")), "{drawn:?}");
    assert!(!drawn.iter().any(|t| t.starts_with("Availability only")), "a level it doesn't have: {drawn:?}");
    if let Some(Dialog::Share(f)) = &mut a.ui.dialog {
        f.email = "ana".into();
    }
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Find");
    assert!(a.session.permissions.as_ref().is_some_and(|v| v.finding));
    a.session.apply(Event::Sharees { account: id.clone(), ask, found: found(), error: None });
    // Two people of one name are told apart; nobody is taken by what was typed alone.
    let drawn = texts(&ctx, &mut a);
    for who in ["Ana Diaz [ana] <ana@studio.example>", "Ana Diaz [ana2]", "Team [team] (group)"] {
        assert!(drawn.iter().any(|t| t == who), "{who}: {drawn:?}");
    }
    click(&ctx, &mut a, "Continue");
    assert!(matches!(&a.ui.dialog, Some(Dialog::Share(f)) if !f.reviewing), "nobody picked yet");
    click(&ctx, &mut a, "Ana Diaz [ana] <ana@studio.example>");
    texts(&ctx, &mut a);
    // Another search, and whoever was picked isn't any more.
    click(&ctx, &mut a, "Find");
    a.session.apply(Event::Sharees { account: id.clone(), ask, found: Sharees::default(), error: None });
    texts(&ctx, &mut a);
    assert!(matches!(&a.ui.dialog, Some(Dialog::Share(f)) if f.who.is_none()), "picked among those listed alone");
    click(&ctx, &mut a, "Find");
    a.session.apply(Event::Sharees { account: id.clone(), ask, found: found(), error: None });
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Ana Diaz [ana] <ana@studio.example>");
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Continue");
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "Added: Ana Diaz [ana] <ana@studio.example>, Reviewer"), "whom and at which level: {drawn:?}");
    assert!(a.session.permissions.as_ref().is_some_and(|v| !v.writing), "nothing written yet");
    click(&ctx, &mut a, "Share");
    let asked = a.session.permissions.as_ref().and_then(|v| v.asked.clone()).expect("written");
    a.session.apply(Event::FolderPermissions { account: id, ask, read: Some(set(asked)), wrote: true, error: None });
    texts(&ctx, &mut a);
    assert!(a.ui.dialog.is_none(), "closed once the notice is open");
    assert!(a.session.all_composes().any(|c| c.to == "ana@studio.example" && c.body.contains("beside your own")), "the notice, a draft");
    let _ = std::fs::remove_dir_all(dir);
}

/// Someone's name is what they chose, and so may their address be: a long one, or one that looks
/// like another person's line, never hides what the server calls them.
#[test]
fn what_the_server_calls_someone_is_always_shown() {
    use crate::dialogs::principal_text;
    assert_eq!(principal_text(&person("users/eve", "Ana Diaz", "ana@studio.example")), "Ana Diaz [eve] <ana@studio.example>");
    assert_eq!(principal_text(&person("users/ana", "", "")), "ana");
    let long = principal_text(&person("users/eve", &"A".repeat(200), "ana@studio.example"));
    assert!(long.find("[eve]").is_some_and(|at| at < 64), "{long}");
}

/// Nextcloud's "Personal", shared from the tasks: the permissions window and its summary say the
/// calendar's appointments go too, before anything is written; from the calendar, its tasks. A
/// list that's someone else's isn't offered.
#[test]
fn a_task_list_that_is_a_calendar_says_so_before_the_write() {
    use quatrelle_engine::model::pim::TaskListInfo;
    let (mut a, dir) = app("ribbon-sharing-both");
    let ctx = egui::Context::default();
    let id =
        a.session.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    a.session.apply(Event::Status { account: id.clone(), status: SyncStatus::Online { at: NOW } });
    let p = a.session.pim_mut(&id);
    p.calendars = vec![CalendarInfo { id: CAL.into(), name: "Personal".into(), ..Default::default() }];
    let ana = "https://cloud.studio.example/dav/cal/ana/";
    p.task_lists = vec![
        TaskListInfo { id: CAL.into(), name: "Personal".into(), shared_kind: true, ..Default::default() },
        TaskListInfo { id: ana.into(), name: "Of Ana".into(), read_only: true, ..Default::default() },
    ];
    a.session.take_jobs();
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tab = RibbonTab::Folder;
    texts(&ctx, &mut a);
    // One list alone can be: the button opens its window at once.
    click(&ctx, &mut a, "Task list permissions");
    let bo = person("users/bo", "Bo", "");
    let v = a.session.permissions.clone().expect("the only list that's one's own");
    assert_eq!(v.folder, PermissionFolder::Tasks { id: CAL.into() });
    let read = PermissionSet { calendar: false, ..set(vec![at(bo.clone(), Level::Editor)]) };
    a.session.apply(Event::FolderPermissions { account: id.clone(), ask: v.ask, read: Some(read), wrote: false, error: None });
    let warned = "This list is also the calendar “Personal”: its appointments are shared with the same people.";
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == warned), "in the window: {drawn:?}");
    if let Some(Dialog::Permissions(f)) = &mut a.ui.dialog {
        f.entries = vec![at(bo, Level::Reviewer)];
        f.reviewing = true;
    }
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == warned) && drawn.iter().any(|t| t == "Write to the server"), "in the summary: {drawn:?}");
    a.ui.dialog = None;
    a.run("view.module", json!({"name": "calendar"}));
    a.ui.tab = RibbonTab::Home;
    texts(&ctx, &mut a);
    click(&ctx, &mut a, "Share calendar");
    let ask = a.session.permissions.as_ref().map(|v| v.ask).expect("asked for");
    a.session.apply(Event::FolderPermissions { account: id, ask, read: Some(set(vec![])), wrote: false, error: None });
    let drawn = texts(&ctx, &mut a);
    assert!(drawn.iter().any(|t| t == "This calendar also holds the task list “Personal”: its tasks are shared with the same people."), "{drawn:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The share window (someone looked for, then the summary), the permissions, and the calendars
/// shared with the account: light and dark, right to left, in a narrow window; saved to look at,
/// in the folder `QUATRELLE_SHARING_LOOK` (those `QUATRELLE_SHARING_ONLY` names alone).
#[test]
#[ignore = "writes pictures to look at"]
fn save_them_to_look_at() {
    let Some(folder) = std::env::var_os("QUATRELLE_SHARING_LOOK").map(std::path::PathBuf::from) else { return };
    let only = std::env::var("QUATRELLE_SHARING_ONLY").unwrap_or_default();
    for (name, dark, language, (w, h)) in [
        ("light", false, "en", (1100.0, 700.0)),
        ("dark", true, "fr", (1100.0, 700.0)),
        ("rtl", false, "he", (1100.0, 700.0)),
        ("narrow", false, "de", (560.0, 640.0)),
    ] {
        let (mut a, dir) = app(&format!("sharing-look-{name}"));
        let ctx = egui::Context::default();
        a.ui.dark = Some(dark);
        a.ui.language = language.into();
        // The calendar's collection holds tasks too.
        let tasks = quatrelle_engine::model::pim::TaskListInfo { id: CAL.into(), name: "Work".into(), shared_kind: true, ..Default::default() };
        a.session.pim_mut("sample").task_lists.push(tasks);
        let mut screen = Screen::new(egui::vec2(w, h), 1.0);
        for (what, permissions, invitations, dialog) in looks().into_iter().filter(|(what, ..)| format!("{name}-{what}").contains(&only)) {
            (a.session.permissions, a.session.invitations, a.ui.dialog) = (permissions, invitations, Some(dialog));
            for _ in 0..12 {
                screen.frame(&ctx, |ui| a.ui(ui));
            }
            let out = screen.frame(&ctx, |ui| a.ui(ui));
            let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
            save_under_each_other(&[screen.pixels(&ctx, out, whole)], &folder.join(format!("{name}-{what}.png")));
        }
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
