// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Microsoft 365 account's Microsoft To Do lists, read through Graph: they show in My Tasks
//! beside the others once they were read (the sign-in allowed `Tasks.ReadWrite`), and a new task
//! list is made on To Do at the next sync. Before that, the account's lists stay on this computer.

use quatrelle_model::job::Job;
use quatrelle_model::pim::{DavSync, StoredTask, TODO_TASK_LIST, Task, TaskListChange, TaskListInfo};

use super::*;

/// A Microsoft 365 account (through Graph), its To Do not read yet.
fn graph_account(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s.run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    if let Some(a) = s.accounts.iter_mut().find(|a| a.config.id == id) {
        a.config.graph = Some("https://graph.example.org/v1.0".into());
    }
    s.take_jobs();
    (s, id)
}

/// What a Graph sync said: one To Do list besides the default one.
fn to_do_read(s: &mut Session, id: &str) {
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        task_lists: Some(vec![TaskListInfo { id: format!("{TODO_TASK_LIST}TL1"), name: "Errands".into(), ..Default::default() }]),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// What a Graph sync said: To Do read, its default list alone (no other list comes in — the common
/// case), with the tasks it holds.
fn to_do_default_only(s: &mut Session, id: &str, tasks: Vec<StoredTask>) {
    let sync = DavSync { caldav_home: Some("graph".into()), task_lists: Some(vec![]), tasks: Some(tasks), checked: NOW, ..Default::default() };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
}

/// An account whose To Do keeps only its default list still syncs its tasks with To Do: the
/// decision is the read itself, not how many lists came. A task made here while To Do wasn't
/// read goes once on the first read; a task read there and changed here goes back; a resync
/// doesn't throw either away.
#[test]
fn a_default_list_only_to_do_account_syncs_its_tasks() {
    let (mut s, id) = graph_account("todo-default-only");
    assert_eq!(s.task_list_server(&id), Some(crate::TaskListServer::Here), "To Do not read yet");
    // Made here while To Do wasn't read: never sent, kept on this computer.
    let made = s.run("task.create", &json!({"account": id, "subject": "Water the plants"})).unwrap()["uid"].as_str().unwrap().to_string();
    assert!(!s.pim[&id].tasks.iter().find(|t| t.task.uid == made).unwrap().dirty, "kept here while To Do wasn't read");

    // To Do read: its default list alone, one task on it.
    let read = StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        task: Task { uid: "server-1".into(), subject: "From the phone".into(), ..Default::default() },
        list: String::new(),
        dirty: false,
        ..Default::default()
    };
    to_do_default_only(&mut s, &id, vec![read]);
    assert_eq!(s.task_list_server(&id), Some(crate::TaskListServer::Graph), "To Do was read: the default list alone counts");
    assert!(s.pim[&id].tasks.iter().find(|t| t.task.uid == made).unwrap().dirty, "the task made here and never sent goes once");

    // A task read on To Do, changed here, is sent back.
    s.run("task.update", &json!({"uid": "server-1", "subject": "From the phone, edited"})).unwrap();
    let changed = s.pim[&id].tasks.iter().find(|t| t.task.uid == "server-1").unwrap();
    assert!(changed.dirty && changed.task.subject == "From the phone, edited", "changed here, to send");

    // A resync with the server's copy as it was keeps both changes.
    let again = StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        task: Task { uid: "server-1".into(), subject: "From the phone".into(), ..Default::default() },
        list: String::new(),
        dirty: false,
        ..Default::default()
    };
    to_do_default_only(&mut s, &id, vec![again]);
    let p = &s.pim[&id];
    assert!(p.tasks.iter().any(|t| t.task.uid == made && t.dirty), "the local task still waits to go");
    let changed = p.tasks.iter().find(|t| t.task.uid == "server-1").unwrap();
    assert!(changed.dirty && changed.task.subject == "From the phone, edited", "the change here isn't overwritten by the resync: {changed:?}");
}

/// A To Do list shared with the account (not owned by it, `isOwner: false`) is read but never
/// renamed or deleted from here.
#[test]
fn a_foreign_to_do_list_is_never_renamed_or_deleted_here() {
    let (mut s, id) = graph_account("todo-foreign");
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        task_lists: Some(vec![serde_json::from_value(json!({"id": format!("{TODO_TASK_LIST}TL9"), "name": "Shared", "foreign": true})).unwrap()]),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    let list = s.task_lists().iter().find(|l| l.name == "Shared").unwrap().id.clone();
    let err = s.run("taskList.rename", &json!({"list": list, "name": "Mine"})).unwrap_err();
    assert!(err.to_string().contains("someone else's tasks"), "{err}");
    assert!(s.run("taskList.delete", &json!({"list": list})).is_err(), "not deleted");
    assert!(s.pim[&id].task_list_changes.is_empty(), "nothing sent to the server");
}

/// A sync error is told once per account per session: a server that refuses every sync isn't
/// noticed again at each one.
#[test]
fn a_sync_error_is_said_once_per_account_per_session() {
    let (mut s, id) = graph_account("dav-error-once");
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        errors: vec!["Microsoft To Do: sign in again to allow Quatrelle to sync Microsoft To Do tasks (HTTP 403)".into()],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync.clone()) });
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    let said = s.notices.iter().filter(|n| n.template == "calendars, contacts and tasks: {error}").count();
    assert_eq!(said, 1, "said once, not at every sync: {:?}", s.notices.iter().map(|n| &n.template).collect::<Vec<_>>());
}

/// To Do's lists show in My Tasks once they were read, and a list made here goes to To Do at the
/// next sync; before To Do was allowed, the account's lists stay on this computer.
#[test]
fn a_to_do_list_shows_once_read_and_a_new_one_is_made_there() {
    let (mut s, id) = graph_account("todo-graph");
    // To Do not allowed yet: the account keeps its lists here.
    assert_eq!(s.task_list_server(&id), Some(crate::TaskListServer::Here));
    assert!(s.run("taskList.create", &json!({"account": id, "name": "Local"})).is_ok());
    assert!(s.pim[&id].task_list_changes.is_empty(), "kept here at once");
    s.pim_mut(&id).task_lists.clear();

    to_do_read(&mut s, &id);
    assert_eq!(s.task_list_server(&id), Some(crate::TaskListServer::Graph), "To Do's lists were read");
    assert!(s.task_lists().iter().any(|l| l.name == "Errands" && l.list.as_deref() == Some(&format!("{TODO_TASK_LIST}TL1"))), "in My Tasks");
    s.run("taskList.create", &json!({"account": id, "name": "Groceries"})).unwrap();
    assert_eq!(s.pim[&id].task_list_changes, [TaskListChange::Create { name: "Groceries".into() }], "made on To Do at the next sync");
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::SyncDav { account } if *account == id)), "a sync asked for");
}

/// A cache written before the To Do read was remembered as its own flag: an account whose cache
/// already holds a To Do list (or a To Do task) was read on To Do — it stays on To Do when reopened.
#[test]
fn an_old_cache_with_a_to_do_list_is_read_as_to_do() {
    let store = temp("todo-old-cache");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "graph": "https://graph.example.org/v1.0"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    // A cache as an older Quatrelle wrote it: a To Do list, no `todo_read` flag.
    let p = s.pim_mut(&id);
    p.task_lists = vec![TaskListInfo { id: format!("{TODO_TASK_LIST}TL1"), name: "Errands".into(), ..Default::default() }];
    s.write_pim(&id);
    drop(s);
    let s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    assert_eq!(s.task_list_server(&id), Some(crate::TaskListServer::Graph), "the cache's To Do list says To Do was read");
}

/// A field the read cut isn't editable here (the write would send the server the truncated
/// copy); the other fields stay editable.
#[test]
fn a_cut_field_is_refused_and_the_others_stay_editable() {
    use quatrelle_model::pim::tasks::{CH_SUBJECT, TaskCut};
    let (mut s, id) = graph_account("todo-cut");
    to_do_read(&mut s, &id);
    // A task read with its notes cut (longer than the bound on the server).
    let read = StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        task: Task { uid: "cut-1".into(), subject: "Long notes".into(), notes: "cut".into(), ..Default::default() },
        list: String::new(),
        dirty: false,
        cut: TaskCut { notes: true, ..Default::default() },
        ..Default::default()
    };
    to_do_default_only(&mut s, &id, vec![read]);
    // Editing the notes here is refused, with the reason.
    let err = s.run("task.update", &json!({"uid": "cut-1", "notes": "new notes"})).unwrap_err();
    assert!(err.to_string().contains("Microsoft To Do"), "{err}");
    // Editing the title goes, and only the title is marked changed for the PATCH.
    s.run("task.update", &json!({"uid": "cut-1", "subject": "Renamed"})).unwrap();
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == "cut-1").unwrap();
    assert!(t.dirty && t.changed == CH_SUBJECT, "changed: {:x}", t.changed);
}

/// A To Do task that wasn't read whole (files, steps, links, or a field cut) is refused a move to
/// another To Do list — the server's copy would lose what Quatrelle doesn't read.
#[test]
fn a_task_not_read_whole_is_refused_a_move_between_to_do_lists() {
    use quatrelle_model::pim::tasks::TaskCut;
    let (mut s, id) = graph_account("todo-move-refused");
    // Two To Do lists besides the default one.
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        task_lists: Some(vec![
            TaskListInfo { id: format!("{TODO_TASK_LIST}TL1"), name: "Errands".into(), ..Default::default() },
            TaskListInfo { id: format!("{TODO_TASK_LIST}TL2"), name: "Groceries".into(), ..Default::default() },
        ]),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    // A task on To Do with an attachment (unreadable), in Errands.
    let p = s.pim_mut(&id);
    p.tasks.push(StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        list: format!("{TODO_TASK_LIST}TL1"),
        task: Task { uid: "uncut-1".into(), subject: "With a file".into(), ..Default::default() },
        dirty: false,
        cut: TaskCut { unreadable: true, ..Default::default() },
        ..Default::default()
    });
    let groceries = s.task_lists().iter().find(|l| l.name == "Groceries").unwrap().id.clone();
    let why = s.task_move_refused("uncut-1", &groceries).expect("refused");
    assert!(why.contains("Microsoft To Do"), "{why}");
    assert!(s.run("task.move", &json!({"uid": "uncut-1", "list": groceries})).is_err(), "the move isn't made");
    assert!(s.pim[&id].task_moves.is_empty(), "nothing sent to the server");
    // A whole task moves fine.
    let p = s.pim_mut(&id);
    p.tasks.push(StoredTask {
        href: "graph-task:TL1/T2".into(),
        etag: "e1".into(),
        list: format!("{TODO_TASK_LIST}TL1"),
        task: Task { uid: "whole-1".into(), subject: "Whole".into(), ..Default::default() },
        dirty: false,
        ..Default::default()
    });
    assert!(s.task_move_refused("whole-1", &groceries).is_none());
    s.run("task.move", &json!({"uid": "whole-1", "list": groceries})).unwrap();
    assert_eq!(s.pim[&id].task_moves.len(), 1, "the move waits for the server");
}

/// Sync errors are told once per account per session, bounded: past 32 distinct ones, the oldest
/// fall out and are told again. (A sync carries at most 3 of them.)
#[test]
fn sync_errors_are_told_once_bounded() {
    let (mut s, id) = graph_account("dav-errors-bounded");
    let mut n = 0;
    let mut sync = |s: &mut Session, id: &str, count: usize| {
        let errors: Vec<String> = (0..count)
            .map(|_| {
                n += 1;
                format!("error {n}")
            })
            .collect();
        s.apply(Event::DavSynced {
            account: id.into(),
            sync: Box::new(DavSync { caldav_home: Some("graph".into()), errors, checked: NOW, ..Default::default() }),
        });
    };
    let said = |s: &Session| s.notices.iter().filter(|n| n.template == "calendars, contacts and tasks: {error}").count();
    // 12 syncs of 3 fresh errors each: 36 distinct, told up to the cap.
    for _ in 0..12 {
        sync(&mut s, &id, 3);
    }
    assert_eq!(said(&s), 36, "each said once when fresh: {}", said(&s));
    // Past the cap, the oldest were forgotten: the very first error is said again…
    s.apply(Event::DavSynced {
        account: id.clone(),
        sync: Box::new(DavSync {
            caldav_home: Some("graph".into()),
            errors: vec!["error 1".into(), "error 36".into()],
            checked: NOW,
            ..Default::default()
        }),
    });
    assert_eq!(said(&s), 37, "the evicted oldest is said again, the recent one isn't: {}", said(&s));
}

/// On the first To Do read, the local never-sent tasks go once — but not those of a list kept on
/// this computer (`local:`), which never syncs.
#[test]
fn a_local_lists_task_is_never_sent_on_the_first_to_do_read() {
    let (mut s, id) = graph_account("todo-local-list");
    assert_eq!(s.task_list_server(&id), Some(crate::TaskListServer::Here));
    // A list kept here, and a task in it.
    let p = s.pim_mut(&id);
    p.task_lists.push(TaskListInfo { id: "local:1".into(), name: "Here".into(), ..Default::default() });
    p.tasks.push(StoredTask {
        list: "local:1".into(),
        task: Task { uid: "local-task".into(), subject: "Kept here".into(), ..Default::default() },
        dirty: false,
        ..Default::default()
    });
    // And one in the account's own list, never sent.
    let made = s.run("task.create", &json!({"account": id, "subject": "To send"})).unwrap()["uid"].as_str().unwrap().to_string();
    to_do_default_only(&mut s, &id, vec![]);
    let p = &s.pim[&id];
    assert!(!p.tasks.iter().any(|t| t.task.uid == "local-task" && t.dirty), "a local list's task never syncs");
    assert!(p.tasks.iter().any(|t| t.task.uid == made && t.dirty), "the account's own never-sent task goes once");
}

/// A change made while a PATCH is in flight isn't lost to its acknowledgement: the fields
/// changed since the copy that was sent stay marked, and the task stays to send.
#[test]
fn a_change_made_during_a_send_is_sent_next() {
    use quatrelle_model::pim::tasks::{CH_NOTES, CH_SUBJECT};
    let (mut s, id) = graph_account("todo-change-during-send");
    to_do_read(&mut s, &id);
    let read = StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        task: Task { uid: "t-1".into(), subject: "Title".into(), ..Default::default() },
        list: String::new(),
        ..Default::default()
    };
    to_do_default_only(&mut s, &id, vec![read]);
    s.run("task.update", &json!({"uid": "t-1", "subject": "Renamed"})).unwrap();
    // The copy the sync sends: the subject changed.
    let sent = s.pim[&id].tasks.iter().find(|t| t.task.uid == "t-1").unwrap().clone();
    // The notes change while it goes.
    s.run("task.update", &json!({"uid": "t-1", "notes": "More"})).unwrap();
    let acknowledged = StoredTask { dirty: false, changed: 0, etag: "e2".into(), ..sent };
    let sync = DavSync { caldav_home: Some("graph".into()), pushed_tasks: vec![acknowledged], checked: NOW, ..Default::default() };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == "t-1").unwrap();
    assert!(t.dirty && t.changed & CH_NOTES != 0, "the notes still go: dirty {} changed {:x}", t.dirty, t.changed);
    assert_eq!(t.changed & CH_SUBJECT, 0, "the subject went: {:x}", t.changed);
}

/// A cache written before the changed-fields bits: a task waiting to be sent has none, and one
/// sent with none is acknowledged without a PATCH, its change lost. Read as all fields changed.
#[test]
fn an_old_cache_task_waiting_to_go_is_sent() {
    use quatrelle_model::pim::tasks::CH_ALL;
    let store = temp("todo-old-cache-changed");
    let mut s = Session::open(Some(store.clone()), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "graph": "https://graph.example.org/v1.0"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let p = s.pim_mut(&id);
    p.tasks.push(StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        task: Task { uid: "old-1".into(), subject: "Edited offline".into(), ..Default::default() },
        list: String::new(),
        dirty: true,
        changed: 0,
        ..Default::default()
    });
    s.write_pim(&id);
    drop(s);
    let s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW, 0));
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == "old-1").unwrap();
    assert_eq!(t.changed, CH_ALL, "every field is taken for changed");
}

/// A change moves more fields than it names: a start after the due day moves the due day, a
/// status the completion. The PATCH carries every field that differs, not the named one alone.
#[test]
fn a_change_marks_every_field_it_moved() {
    use quatrelle_model::pim::tasks::{CH_DUE, CH_START, CH_STATUS};
    let (mut s, id) = graph_account("todo-moved-fields");
    to_do_read(&mut s, &id);
    let read = StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        task: Task { uid: "t-1".into(), subject: "Title".into(), start: Some(19_000), due: Some(19_010), ..Default::default() },
        list: String::new(),
        ..Default::default()
    };
    to_do_default_only(&mut s, &id, vec![read]);
    s.run("task.update", &json!({"uid": "t-1", "start": "2022-01-30"})).unwrap();
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == "t-1").unwrap();
    assert!(t.task.due >= t.task.start, "the due day follows: {:?}", t.task);
    assert!(t.changed & CH_START != 0 && t.changed & CH_DUE != 0, "start and due both go: {:x}", t.changed);
    s.run("task.update", &json!({"uid": "t-1", "percent": 100})).unwrap();
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == "t-1").unwrap();
    assert!(t.changed & CH_STATUS != 0, "the status goes with the percent: {:x}", t.changed);
}

/// A move the server can't make because the task wasn't read whole is told once, then dropped
/// from the queue: left there it made the same error at every sync.
#[test]
fn a_move_refused_for_a_cut_task_is_dropped_from_the_queue() {
    use quatrelle_model::pim::tasks::TaskCut;
    let (mut s, id) = graph_account("todo-move-cut-dropped");
    to_do_read(&mut s, &id);
    let there = format!("{TODO_TASK_LIST}TL1");
    let p = s.pim_mut(&id);
    p.tasks.push(StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        list: String::new(),
        task: Task { uid: "cut-1".into(), subject: "With a file".into(), ..Default::default() },
        dirty: true,
        cut: TaskCut { unreadable: true, ..Default::default() },
        ..Default::default()
    });
    p.task_moves.insert("graph-task:TL1/T1".into(), there);
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        errors: vec!["With a file: not moved: the read cut it or didn't read all of it".into()],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    assert!(s.pim[&id].task_moves.is_empty(), "the refused move isn't asked again at every sync");
}

/// Microsoft To Do keeps neither Private nor how far along a task is (it reads 100 % for a task
/// completed, 0 % for any other): a change of either is refused (taken, it was undone by the next
/// read without a word), but to 0 or 100 %; and a To Do task never moves to a list kept on this
/// computer (it stayed on the server in its old list). A task of a list kept here keeps both.
#[test]
fn what_to_do_doesnt_keep_is_refused() {
    let (mut s, id) = graph_account("todo-not-kept");
    to_do_read(&mut s, &id);
    let p = s.pim_mut(&id);
    p.task_lists.push(TaskListInfo { id: "local:1".into(), name: "Here".into(), ..Default::default() });
    p.tasks.push(StoredTask {
        href: "graph-task:TL1/T1".into(),
        etag: "e1".into(),
        list: format!("{TODO_TASK_LIST}TL1"),
        task: Task { uid: "todo-1".into(), subject: "On To Do".into(), ..Default::default() },
        dirty: false,
        ..Default::default()
    });
    p.tasks.push(StoredTask {
        list: "local:1".into(),
        task: Task { uid: "local-1".into(), subject: "Kept here".into(), ..Default::default() },
        ..Default::default()
    });
    for change in [json!({"uid": "todo-1", "private": true}), json!({"uid": "todo-1", "percent": 50})] {
        let err = s.run("task.update", &change).unwrap_err();
        assert!(matches!(err, CmdError::Disabled(_)), "{change}: {err}");
    }
    assert!(!s.pim[&id].tasks.iter().any(|t| t.task.uid == "todo-1" && t.dirty), "nothing to send");
    // What To Do keeps still changes, and a value left as it is isn't a change.
    s.run("task.update", &json!({"uid": "todo-1", "status": "Completed", "private": false})).unwrap();
    s.run("task.update", &json!({"uid": "todo-1", "percent": 0})).unwrap();
    let here = s.task_lists().iter().find(|l| l.name == "Here").unwrap().id.clone();
    assert!(s.task_move_refused("todo-1", &here).is_some(), "To Do to a list kept here");
    assert!(s.run("task.move", &json!({"uid": "todo-1", "list": here})).is_err());
    assert!(s.pim[&id].task_moves.is_empty(), "no move waits for the server");
    s.run("task.update", &json!({"uid": "local-1", "private": true, "percent": 50})).unwrap();
    let local = s.pim[&id].tasks.iter().find(|t| t.task.uid == "local-1").unwrap();
    assert!(local.task.private && local.task.percent == 50);
}

/// A list the read left out (refused, over its bound) keeps its tasks as they were; a list read
/// without a task that was there loses it.
#[test]
fn a_list_left_unread_keeps_its_tasks() {
    let (mut s, id) = graph_account("todo-list-unread");
    to_do_read(&mut s, &id);
    let p = s.pim_mut(&id);
    for (href, list, uid) in [("graph-task:TL1/T1", format!("{TODO_TASK_LIST}TL1"), "in-errands"), ("graph-task:TLD/T2", String::new(), "in-default")]
    {
        p.tasks.push(StoredTask {
            href: href.into(),
            etag: "e1".into(),
            list,
            task: Task { uid: uid.into(), subject: uid.into(), ..Default::default() },
            dirty: false,
            ..Default::default()
        });
    }
    let sync = DavSync {
        caldav_home: Some("graph".into()),
        task_lists: Some(vec![TaskListInfo { id: format!("{TODO_TASK_LIST}TL1"), name: "Errands".into(), ..Default::default() }]),
        tasks: Some(vec![]),
        tasks_unread_lists: vec![format!("{TODO_TASK_LIST}TL1")],
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(sync) });
    let kept: Vec<&str> = s.pim[&id].tasks.iter().map(|t| t.task.uid.as_str()).collect();
    assert!(kept.contains(&"in-errands"), "the list left unread keeps its task: {kept:?}");
    assert!(!kept.contains(&"in-default"), "the list read without it loses it: {kept:?}");
}
