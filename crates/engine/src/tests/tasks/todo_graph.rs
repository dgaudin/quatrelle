// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A Microsoft 365 account's Microsoft To Do lists, read through Graph: they show in My Tasks
//! beside the others once they were read (the sign-in allowed `Tasks.ReadWrite`), and a new task
//! list is made on To Do at the next sync. Before that, the account's lists stay on this computer.

use quatrelle_model::job::Job;
use quatrelle_model::pim::{DavSync, TODO_TASK_LIST, TaskListChange, TaskListInfo};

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
        task_lists: Some(vec![TaskListInfo { id: format!("{TODO_TASK_LIST}TL1"), name: "Errands".into(), state: String::new() }]),
        checked: NOW,
        ..Default::default()
    };
    s.apply(Event::DavSynced { account: id.into(), sync: Box::new(sync) });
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
