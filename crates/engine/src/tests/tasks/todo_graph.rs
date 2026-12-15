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
