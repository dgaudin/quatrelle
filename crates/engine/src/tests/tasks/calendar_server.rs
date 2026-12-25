// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks of an account whose calendar server (CalDAV) keeps lists of them: those kept here before
//! stay here until the user moves them, a change goes with what it was made from, and what the
//! server didn't take or no longer has is set aside, never lost.

use quatrelle_model::pim::tasks::{CH_ALL, CH_SUBJECT, TASKS_READ_AS};
use quatrelle_model::pim::{DavSync, StoredTask, Task, TaskListChange, TaskListInfo};

use super::*;
use crate::TaskListServer;

const HOME: &str = "https://cloud.studio.example/cal/";
const CHORES: &str = "https://cloud.studio.example/cal/chores/";
const WORK: &str = "https://cloud.studio.example/cal/work/";

fn listed() -> Vec<TaskListInfo> {
    let list = |id: &str, name: &str| TaskListInfo { id: id.into(), name: name.into(), state: "1".into(), ..Default::default() };
    vec![
        TaskListInfo { shared_kind: true, ..list(WORK, "Work") },
        TaskListInfo { read_only: true, ..list("https://cloud.studio.example/cal/team/", "Team") },
        TaskListInfo { color: Some(0x2a7d4f), ..list(CHORES, "Chores") },
    ]
}

fn server_task(list: &str, uid: &str, subject: &str) -> StoredTask {
    let task = Task { uid: uid.into(), subject: subject.into(), ..Default::default() };
    StoredTask { href: format!("{list}{uid}.ics"), etag: "e1".into(), list: list.into(), task, ..Default::default() }
}

fn sync(s: &mut Session, id: &str, sync: DavSync) {
    let sync = DavSync { caldav_home: Some(HOME.into()), checked: NOW, homes_checked: true, ..sync };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// An account with a task made here before its server's lists were read, then read.
fn account(name: &str) -> (Session, String, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let here = uid_of(&s.run("task.create", &json!({"account": id, "subject": "Kept here"})).unwrap());
    assert_eq!(s.task_list_server(&id), Some(TaskListServer::Here));
    sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(vec![server_task(CHORES, "a", "Paint")]), ..Default::default() });
    s.take_jobs();
    (s, id, here)
}

fn stored<'a>(s: &'a Session, id: &str, uid: &str) -> &'a StoredTask {
    s.pim[id].tasks.iter().find(|t| t.task.uid == uid).unwrap()
}

fn syncs(s: &mut Session) -> usize {
    s.take_jobs().iter().filter(|j| matches!(j, quatrelle_model::job::Job::SyncDav { .. })).count()
}

#[test]
fn tasks_kept_here_go_to_the_server_only_when_moved() {
    let (mut s, id, here) = account("dav-tasks-here");
    assert_eq!(s.task_list_server(&id), Some(TaskListServer::Dav));
    let t = stored(&s, &id, &here);
    assert!(!t.dirty && t.list.is_empty() && t.href.is_empty(), "the update sends nothing");
    // Shown in its own list, beside the server's, while it holds something.
    let ids = |s: &Session| s.task_lists().into_iter().map(|l| (l.id, l.here)).collect::<Vec<_>>();
    assert!(ids(&s).contains(&(id.clone(), true)));
    s.run("task.update", &json!({"uid": here, "notes": "Still here"})).unwrap();
    assert!(!stored(&s, &id, &here).dirty && syncs(&mut s) == 0, "changed here, kept here");
    // Moved by the user.
    s.run("task.move", &json!({"uid": here, "list": format!("{id}|list:{CHORES}")})).unwrap();
    let t = stored(&s, &id, &here);
    assert!(t.dirty && t.changed == CH_ALL && t.list == CHORES);
    assert_eq!(syncs(&mut s), 1);
    assert!(!ids(&s).iter().any(|(l, _)| *l == id), "nothing left there: no longer listed");
    // Not back: its lines would be lost. Nor to a list that can't be written.
    let team = format!("{id}|list:https://cloud.studio.example/cal/team/");
    for to in [id.as_str(), team.as_str()] {
        assert!(s.run("task.move", &json!({"uid": "a", "list": to})).is_err(), "{to}");
    }
    // A new one with no list named: the server's list of tasks alone, not a calendar's.
    let new = uid_of(&s.run("task.create", &json!({"account": id, "subject": "New"})).unwrap());
    assert_eq!(stored(&s, &id, &new).list, CHORES);
    // In its own list when named: here.
    s.pim_mut(&id).tasks.push(StoredTask { task: Task { uid: "k".into(), subject: "K".into(), ..Default::default() }, ..Default::default() });
    s.mail_stamp = s.mail_stamp.wrapping_add(1);
    let own = uid_of(&s.run("task.create", &json!({"list": id, "subject": "Mine"})).unwrap());
    assert!(!stored(&s, &id, &own).dirty);
    done(s);
}

#[test]
fn a_change_goes_with_what_it_was_made_from() {
    let (mut s, id, _) = account("dav-tasks-change");
    s.run("task.update", &json!({"uid": "a", "subject": "Paint it"})).unwrap();
    s.run("task.update", &json!({"uid": "a", "subject": "Paint it red"})).unwrap();
    let t = stored(&s, &id, "a").clone();
    assert!(t.dirty && t.changed == CH_SUBJECT);
    assert_eq!(t.was.as_ref().map(|w| w.subject.as_str()), Some("Paint"), "as the server had it");
    // Sent, and changed again meanwhile: the second change waits, made from the first.
    s.run("task.update", &json!({"uid": "a", "notes": "Two coats"})).unwrap();
    let pushed = StoredTask { etag: "e2".into(), dirty: false, changed: 0, was: None, ..t };
    let read = StoredTask { etag: "e2".into(), ..pushed.clone() };
    sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(vec![read]), pushed_tasks: vec![pushed], ..Default::default() });
    let t = stored(&s, &id, "a");
    assert!(t.dirty && t.changed == quatrelle_model::pim::tasks::CH_NOTES && t.etag == "e2");
    assert_eq!(t.was.as_ref().map(|w| (w.subject.as_str(), w.notes.as_str())), Some(("Paint it red", "")));
    // The server's version won: it takes the place of this one, a copy kept.
    let theirs =
        StoredTask { etag: "e3".into(), task: Task { notes: "One coat".into(), ..read_of("a", "Paint it red") }, ..server_task(CHORES, "a", "") };
    sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(vec![theirs]), tasks_set_aside: vec!["a".into()], ..Default::default() });
    assert_eq!(stored(&s, &id, "a").task.notes, "One coat");
    assert!(s.account("sync-issues").is_some(), "a copy is in Sync Issues");
    done(s);
}

fn read_of(uid: &str, subject: &str) -> Task {
    Task { uid: uid.into(), subject: subject.into(), ..Default::default() }
}

/// An unread list, a uid of the user's own taken by a stranger's task, a server that says nothing
/// of tasks: what's here stays, and stays what it is.
#[test]
fn what_a_sync_doesnt_say_changes_nothing() {
    let (mut s, id, here) = account("dav-tasks-unread");
    sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(vec![]), tasks_unread_lists: vec![CHORES.into()], ..Default::default() });
    assert_eq!(s.tasks("", true).len(), 2);
    sync(&mut s, &id, DavSync::default());
    assert_eq!((s.tasks("", true).len(), s.pim[&id].task_lists.len()), (2, 3));
    // A shared list's task named like the user's own.
    let double = StoredTask { task: read_of(&here, "Not yours"), ..server_task(WORK, "x", "") };
    sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(vec![double, server_task(CHORES, "a", "Paint")]), ..Default::default() });
    assert_eq!(s.tasks("", true).len(), 3);
    s.run("task.complete", &json!({"uid": here})).unwrap();
    let t = s.tasks("", true).into_iter().find(|t| t.task.subject == "Not yours").unwrap();
    assert!(!t.task.is_complete() && t.task.uid == format!("{WORK}x.ics"));
    done(s);
}

/// A list the server lets be read alone: nothing is made, changed or moved there, and nothing
/// waits to be sent.
#[test]
fn a_list_read_alone_is_never_changed() {
    let (mut s, id, here) = account("dav-tasks-read-only");
    let team = "https://cloud.studio.example/cal/team/";
    let tasks = vec![server_task(team, "t", "Theirs"), server_task(CHORES, "a", "Paint")];
    sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(tasks), ..Default::default() });
    s.take_jobs();
    for (cmd, params) in [
        ("task.create", json!({"account": id, "list": team, "subject": "Mine"})),
        ("task.update", json!({"uid": "t", "subject": "Mine"})),
        ("task.complete", json!({"uid": "t"})),
        ("task.delete", json!({"uid": "t"})),
        ("task.move", json!({"uid": here, "list": team})),
        ("task.move", json!({"uid": "t", "list": CHORES})),
    ] {
        assert!(s.run(cmd, &params).is_err(), "{cmd} {params}");
    }
    assert!(syncs(&mut s) == 0 && s.pim[&id].tasks.iter().all(|t| !t.dirty) && s.pim[&id].deleted.is_empty());
    done(s);
}

#[test]
fn an_occurrence_done_goes_as_a_copy_and_a_change() {
    let (mut s, id, _) = account("dav-tasks-repeat");
    s.run("task.update", &json!({"uid": "a", "due": "2026-11-02", "repeat": "FREQ=WEEKLY"})).unwrap();
    let r = s.run("task.complete", &json!({"uid": "a"})).unwrap();
    let copy = stored(&s, &id, r["done"].as_str().unwrap());
    assert!(copy.dirty && copy.list == CHORES && copy.href.is_empty() && copy.changed == CH_ALL);
    let next = stored(&s, &id, "a");
    assert!(next.dirty && !next.task.is_complete() && next.task.due == Some(days_from_civil(2026, 11, 9)));
    done(s);
}

/// Its lists: made on the server, one that is a calendar too or can only be read left alone.
#[test]
fn the_servers_lists_are_changed_there() {
    let (mut s, id, _) = account("dav-tasks-lists");
    let made = s.run("taskList.create", &json!({"account": id, "name": "Garden"})).unwrap();
    assert_eq!(made["waiting"], true);
    assert_eq!(s.pim[&id].task_list_changes, [TaskListChange::Create { name: "Garden".into() }]);
    let at = |list: &str| format!("{id}|list:{list}");
    s.run("taskList.rename", &json!({"list": at(CHORES), "name": "Jobs"})).unwrap();
    for (list, said) in [(at(WORK), "calendar"), (at("https://cloud.studio.example/cal/team/"), "read"), (id.clone(), "own")] {
        for cmd in ["taskList.rename", "taskList.delete"] {
            let e = s.run(cmd, &json!({"list": list, "name": "Mine"})).unwrap_err().to_string();
            assert!(e.contains(said), "{cmd} {list}: {e}");
        }
    }
    // A task there is read alone.
    let team = server_task("https://cloud.studio.example/cal/team/", "t", "Theirs");
    s.pim_mut(&id).tasks.push(team);
    for (cmd, more) in [
        ("task.complete", json!({"uid": "t"})),
        ("task.delete", json!({"uid": "t"})),
        ("task.update", json!({"uid": "t", "subject": "Mine"})),
        ("task.create", json!({"subject": "x", "list": at("https://cloud.studio.example/cal/team/")})),
        ("task.move", json!({"uid": "t", "list": at(CHORES)})),
    ] {
        let e = s.run(cmd, &more).unwrap_err().to_string();
        assert!(e.contains("read"), "{cmd}: {e}");
    }
    done(s);
}

/// A cache an older version changed: what it did to a server's task goes now, what it kept here
/// stays, and all is read once more.
#[test]
fn an_older_versions_changes_are_not_lost() {
    let store = temp("dav-tasks-older");
    let id = {
        let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
        let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
        sync(&mut s, &id, DavSync { task_lists: Some(listed()), tasks: Some(vec![server_task(CHORES, "a", "Paint")]), ..Default::default() });
        assert_eq!(s.pim[&id].tasks_read_as, TASKS_READ_AS);
        let p = s.pim_mut(&id);
        // As it saves: its own fields only, changed and not marked to send.
        p.tasks_read_as = 0;
        p.tasks[0].task.subject = "Paint it".into();
        p.tasks[0].changed = CH_SUBJECT;
        p.tasks.push(StoredTask { task: read_of("h", "Here"), changed: CH_ALL, ..Default::default() });
        s.save_pim(&id);
        id
    };
    let s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert!(stored(&s, &id, "a").dirty && !stored(&s, &id, "h").dirty);
    done(s);
}

/// A task sent by mail (`VTODO`, asked for or published, beside a meeting or alone) makes no task
/// as it comes, is read, or as its meeting is answered: nothing a stranger mails puts itself among
/// the user's things to do.
#[test]
fn a_task_received_by_mail_doesnt_come_in_by_itself() {
    let mut s = sample_session("dav-tasks-mailed");
    let id = "sample".to_string();
    s.pim_mut(&id).task_lists = listed();
    s.pim_mut(&id).tasks.push(server_task(CHORES, "a", "Paint"));
    let mut answered = 0;
    let before = s.pim[&id].tasks.clone();
    let todo = "BEGIN:VTODO\r\nUID:stranger\r\nDTSTAMP:20270101T000000Z\r\nORGANIZER:mailto:mallory@elsewhere.example\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:zoe@studio.example\r\nSUMMARY:Pay me\r\nDUE:20270110T090000Z\r\nEND:VTODO\r\n";
    let event = "BEGIN:VEVENT\r\nUID:meet\r\nDTSTAMP:20270101T000000Z\r\nORGANIZER:mailto:mallory@elsewhere.example\r\nATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:zoe@studio.example\r\nDTSTART:20270110T090000Z\r\nDTEND:20270110T100000Z\r\nSUMMARY:Meet\r\nEND:VEVENT\r\n";
    for (n, (method, parts)) in
        [("REQUEST", vec![todo]), ("PUBLISH", vec![todo]), ("REQUEST", vec![event, todo]), ("ADD", vec![todo])].into_iter().enumerate()
    {
        let ics = format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:{method}\r\n{}END:VCALENDAR\r\n", parts.concat());
        let raw = format!(
            "From: Mallory <mallory@elsewhere.example>\r\nTo: zoe@studio.example\r\nSubject: Do it {n}\r\nMessage-ID: <v{n}@x.example>\r\nMIME-Version: 1.0\r\nContent-Type: text/calendar; method={method}; charset=utf-8\r\n\r\n{ics}"
        );
        let store = s.store.clone().unwrap();
        let mut state = store.load_folder(&id, "INBOX").unwrap();
        let uid = 9500 + u32::try_from(n).unwrap();
        let key = quatrelle_model::MessageKey { account: id.clone(), folder: "INBOX".into(), validity: state.validity, uid };
        state.messages.insert(0, quatrelle_mime::summary_from_full(raw.as_bytes(), key.clone(), quatrelle_model::Flags::default(), 0, NOW));
        store.save_folder(&id, "INBOX", &state).unwrap();
        store.write_body(&key, raw.as_bytes()).unwrap();
        s.forget_echoes(&id);
        s.apply(Event::FolderChanged { account: id.clone(), folder: "INBOX".into() });
        s.run("folder.open", &json!({"account": id, "folder": "INBOX"})).unwrap();
        s.run("list.open", &json!({"key": key.to_id()})).unwrap();
        answered += usize::from(s.run("invite.respond", &json!({"answer": "accepted"})).is_ok());
        let _ = s.run("invite.apply", &json!({}));
        assert_eq!(s.pim[&id].tasks, before, "{method}");
    }
    assert_eq!(answered, 1, "the meeting alone is one to answer");
    done(s);
}
