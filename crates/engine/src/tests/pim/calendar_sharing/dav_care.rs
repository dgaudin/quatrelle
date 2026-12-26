// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what sharing on a CalDAV server must not leave unsaid or offer in vain — a task
//! list that is a calendar too, a list that isn't one's own, people found by several searches, a
//! public link made meanwhile, and a server known not to share.

use quatrelle_model::job::PUBLIC_LINK_APPEARED;
use quatrelle_model::pim::TaskListInfo;

use super::by_person::{account, at, dav, nextcloud, opened, person};
use super::*;
use quatrelle_model::Event;
use quatrelle_model::job::{Job, Level, PermissionFolder, Sharees};

const PERSONAL: &str = "https://cloud.studio.example/dav/cal/personal/";
const ERRANDS: &str = "https://cloud.studio.example/dav/cal/errands/";

fn list(id: &str, name: &str) -> TaskListInfo {
    TaskListInfo { id: id.into(), name: name.into(), ..Default::default() }
}

/// What a write would do, without `confirm`.
fn summed(s: &mut Session) -> serde_json::Value {
    let bo = json!({"entries": [{"who": {"kind": "principal", "href": "principal:principals/users/bo"}, "level": "reviewer"}]});
    s.run("folder.setPermissions", &bo).unwrap()
}

/// Nextcloud's "Personal" is one collection of appointments and tasks: shared as a list, its
/// appointments go too, and the summary names the calendar; the calendar's side says its tasks do.
/// A list of tasks alone says nothing.
#[test]
fn a_task_list_that_is_a_calendar_says_its_appointments_go_too() {
    let (mut s, id) = dav("share-dav-both");
    let p = s.pim_mut(&id);
    p.calendars.push(CalendarInfo { id: PERSONAL.into(), name: "Personal".into(), ..Default::default() });
    p.task_lists = vec![TaskListInfo { shared_kind: true, ..list(PERSONAL, "Personal") }, list(ERRANDS, "Errands")];
    let bo = || Sharees { people: vec![person("users/bo", "Bo", "")], more: false };
    for (kind, collection, along) in [
        ("tasks", PERSONAL, Some("appointments")),
        ("calendar", PERSONAL, Some("tasks")),
        ("tasks", ERRANDS, None),
        ("calendar", super::by_person::CAL, None),
    ] {
        let ask = opened(&mut s, &id, kind, collection, nextcloud(vec![]));
        s.run("folder.findPeople", &json!({"text": "bo"})).unwrap();
        s.apply(Event::Sharees { account: id.clone(), ask, found: bo(), error: None });
        s.take_jobs();
        let said = summed(&mut s);
        assert_eq!(said["alsoShared"]["what"].as_str(), along, "{kind} {collection}: {said}");
        if along.is_some() {
            assert_eq!(said["alsoShared"]["of"], "Personal", "{said}");
        }
        assert!(s.take_jobs().is_empty(), "nothing written");
    }
    done(s);
}

#[test]
fn a_list_that_isnt_mine_isnt_offered() {
    let (mut s, id) = dav("share-dav-lists");
    s.pim_mut(&id).task_lists = vec![
        TaskListInfo { read_only: true, ..list(PERSONAL, "Ana's") },
        TaskListInfo { foreign: true, ..list(ERRANDS, "Bo's") },
        list("https://cloud.studio.example/dav/cal/mine/", "Mine"),
    ];
    let why = |s: &Session, list: &str| s.permissions_refused(&id, &PermissionFolder::Tasks { id: list.into() });
    assert_eq!(why(&s, PERSONAL), Some(crate::PermissionsRefusal::NotOwn), "read only");
    assert_eq!(why(&s, ERRANDS), Some(crate::PermissionsRefusal::NotOwn), "someone else's");
    assert_eq!(why(&s, "https://cloud.studio.example/dav/cal/mine/"), None);
    done(s);
}

/// Ana found, then Bo: both are written, each as the server named them last; another window
/// knows neither.
#[test]
fn people_of_several_searches_can_all_be_added() {
    let (mut s, id) = dav("share-dav-several");
    let cal = super::by_person::CAL;
    let mut ask = opened(&mut s, &id, "calendar", cal, nextcloud(vec![]));
    let find = |s: &mut Session, ask, text: &str, who| {
        s.run("folder.findPeople", &json!({"text": text})).unwrap();
        s.apply(Event::Sharees { account: id.clone(), ask, found: Sharees { people: vec![who], more: false }, error: None });
        s.take_jobs();
    };
    find(&mut s, ask, "ana", person("users/ana", "Ana", ""));
    find(&mut s, ask, "ana", person("users/ana", "Ana Diaz", "ana@studio.example"));
    find(&mut s, ask, "bo", person("users/bo", "Bo", ""));
    let both = json!({"entries": [
        {"who": {"kind": "principal", "href": "principal:principals/users/ana"}, "level": "reviewer"},
        {"who": {"kind": "principal", "href": "principal:principals/users/bo"}, "level": "editor"}], "confirm": true});
    s.run("folder.setPermissions", &both).unwrap();
    let Some(Job::FolderPermissions { set: Some(set), .. }) = s.take_jobs().pop() else { panic!("written") };
    assert_eq!(
        set,
        vec![at(person("users/ana", "Ana Diaz", "ana@studio.example"), Level::Reviewer), at(person("users/bo", "Bo", ""), Level::Editor)]
    );
    ask = opened(&mut s, &id, "calendar", cal, nextcloud(vec![]));
    assert!(s.run("folder.setPermissions", &both).is_err(), "nobody looked for in this window ({ask})");
    done(s);
}

/// A public link made between the reading and the write: nothing written, nothing said to be a
/// gap, and the link is what's said.
#[test]
fn a_public_link_made_meanwhile_is_said_and_stops_the_write() {
    let (mut s, id) = dav("share-dav-link");
    let ask = opened(&mut s, &id, "calendar", super::by_person::CAL, nextcloud(vec![at(person("users/bo", "Bo", ""), Level::Reviewer)]));
    s.run("folder.setPermissions", &json!({"entries": [], "confirm": true})).unwrap();
    let mut now = nextcloud(vec![at(person("users/bo", "Bo", ""), Level::Reviewer)]);
    now.terms.as_mut().unwrap().public = true;
    s.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(now), wrote: false, error: Some(PUBLIC_LINK_APPEARED.into()) });
    let v = s.permissions.as_ref().unwrap();
    assert!(v.gaps.is_none() && v.asked.is_none(), "no gap from a write that wasn't made: {v:?}");
    assert_eq!(v.error.as_deref(), Some(PUBLIC_LINK_APPEARED));
    done(s);
}

/// Google's calendars, and those of a server that has answered it shares nothing, aren't offered;
/// its address books, which weren't asked about, still are.
#[test]
fn where_the_server_is_known_not_to_share_nothing_is_offered() {
    let (s, id) = account(
        "share-dav-google",
        json!({"email": "zoe@gmail.com", "password": "pw", "imap": {"host": "imap.gmail.com", "port": 993, "security": "tls"}, "smtp": {"host": "smtp.gmail.com", "port": 465, "security": "tls"}}),
        vec![
            CalendarInfo { id: "https://apidata.googleusercontent.com/caldav/v2/zoe/events/".into(), name: "Zoe".into(), ..Default::default() },
            CalendarInfo { id: super::by_person::CAL.into(), name: "Work".into(), ..Default::default() },
        ],
        vec![],
    );
    let google = PermissionFolder::Calendar { id: "https://apidata.googleusercontent.com/caldav/v2/zoe/events/".into() };
    let doesnt = Some("this server doesn't offer sharing in a way Quatrelle knows");
    assert_eq!(s.permissions_refused(&id, &google).map(|r| r.reason()), doesnt);
    let elsewhere = PermissionFolder::Calendar { id: super::by_person::CAL.into() };
    assert_eq!(s.permissions_refused(&id, &elsewhere), None, "its mail at Google, its calendars elsewhere");
    done(s);

    let (mut s, id) = dav("share-dav-none");
    let work = PermissionFolder::Calendar { id: super::by_person::CAL.into() };
    s.run("folder.permissions", &json!({"account": id, "kind": "calendar", "id": super::by_person::CAL})).unwrap();
    let Some(Job::FolderPermissions { ask, .. }) = s.take_jobs().pop() else { panic!("asked") };
    let said = |why: &str| Event::FolderPermissions { account: id.clone(), ask, read: None, wrote: false, error: Some(why.into()) };
    s.apply(said("the server refused: HTTP 500"));
    assert_eq!(s.permissions_refused(&id, &work), None, "a failure isn't a no");
    s.apply(said("the server refused: this server doesn't offer sharing in a way Quatrelle knows"));
    assert_eq!(s.permissions_refused(&id, &work).map(|r| r.reason()), doesnt);
    assert_eq!(s.permissions_refused(&id, &PermissionFolder::Contacts { id: super::by_person::BOOK.into() }), None);
    // Read again and shared since: offered as before.
    s.run("folder.rereadPermissions", &json!({})).unwrap();
    s.apply(Event::FolderPermissions { account: id.clone(), ask, read: Some(nextcloud(vec![])), wrote: false, error: None });
    assert_eq!(s.permissions_refused(&id, &work), None);
    done(s);
}
