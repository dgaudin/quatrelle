// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The account's other task lists on Exchange: its plain task folders under the Tasks read as
//! lists (each by its changes), a task made in one going there, and lists made, renamed and
//! deleted here done on the server first.

use quatrelle_model::pim::{Pim, StoredTask, Task, TaskListChange};

use super::*;

#[test]
fn other_task_lists_are_read_written_made_renamed_and_deleted() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Deleted Items", None, Some("deleteditems"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let tasks = d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    let errands = d.folder("Errands", Some(&tasks), None, "IPF.Task");
    let other = d.folder("Exchange's own", Some(&tasks), None, "IPF.Task.Other");
    let task = |subject: &str| {
        parse(&format!(
            "<t:Task><t:ItemClass>IPM.Task</t:ItemClass><t:Subject>{subject}</t:Subject><t:PercentComplete>0</t:PercentComplete>\
             <t:Status>NotStarted</t:Status></t:Task>"
        ))
        .kids[0]
            .clone()
    };
    d.pim.push(("T1".into(), tasks.clone(), task("Call the bank")));
    d.pim.push(("T2".into(), errands.clone(), task("Buy stamps")));
    d.pim.push(("T3".into(), other, task("Not a list of the user's")));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "zoe@contoso.example").unwrap();
    let list_id = format!("{}{errands}", crate::ews_pim::TASK_LIST);

    // Read: the Tasks, then the plain folder of tasks under it; Exchange's own kind left out.
    let first = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let lists = first.task_lists.clone().unwrap();
    assert_eq!(lists.iter().map(|l| (l.id.as_str(), l.name.as_str())).collect::<Vec<_>>(), [(list_id.as_str(), "Errands")]);
    assert!(!lists[0].state.is_empty(), "its state kept, to read it by its changes next time");
    let read = first.tasks.clone().unwrap();
    let list_of = |subject: &str| read.iter().find(|t| t.task.subject == subject).map(|t| t.list.clone());
    assert_eq!(list_of("Call the bank"), Some(String::new()), "the account's own");
    assert_eq!(list_of("Buy stamps"), Some(list_id.clone()));
    assert_eq!(list_of("Not a list of the user's"), None);

    // A task typed in Errands goes to its folder; read again by the changes, those kept stay.
    let mut pim = Pim {
        tasks: read.clone(),
        task_lists: lists.clone(),
        tasks_state: first.tasks_state.clone(),
        tasks_read_as: quatrelle_model::pim::tasks::TASKS_READ_AS,
        ..Default::default()
    };
    let typed = Task { uid: "t-local".into(), subject: "Post the parcel".into(), ..Default::default() };
    pim.tasks.push(StoredTask { task: typed, list: list_id.clone(), dirty: true, ..Default::default() });
    let second = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    let made = second.pushed_tasks.first().map(|t| t.href.trim_start_matches("task:").to_string()).unwrap();
    {
        let data = server.data.lock().unwrap();
        assert_eq!(data.pim.iter().find(|(id, _, _)| *id == made).map(|(_, f, _)| f.clone()), Some(errands.clone()), "made in Errands");
    }
    let now = second.tasks.clone().unwrap();
    assert!(now.iter().any(|t| t.task.subject == "Post the parcel" && t.list == list_id));
    assert!(now.iter().any(|t| t.task.subject == "Buy stamps" && t.list == list_id), "kept, unchanged there");

    // Made, renamed and deleted here: done on the server first; the Tasks itself never.
    let changes = Pim {
        task_list_changes: vec![
            TaskListChange::Create { name: "Garden".into() },
            TaskListChange::Rename { list: list_id.clone(), name: "Shops".into() },
            TaskListChange::Rename { list: "".into(), name: "Mine".into() },
        ],
        ..Default::default()
    };
    let third = crate::ews_pim::sync(&c, &changes, 1_792_000_000).unwrap();
    assert_eq!(third.task_list_changes_done.len(), 3, "done, or refused for good");
    assert!(third.errors.iter().any(|e| e.contains("only the account's other task lists")), "{:?}", third.errors);
    let names: Vec<String> = third.task_lists.clone().unwrap().iter().map(|l| l.name.clone()).collect();
    assert!(names.contains(&"Garden".to_string()) && names.contains(&"Shops".to_string()), "{names:?}");
    let gone = Pim { task_list_changes: vec![TaskListChange::Delete { list: list_id.clone() }], ..Default::default() };
    let fourth = crate::ews_pim::sync(&c, &gone, 1_792_000_000).unwrap();
    assert!(fourth.errors.is_empty(), "{:?}", fourth.errors);
    assert!(!fourth.task_lists.unwrap().iter().any(|l| l.id == list_id), "gone from the lists");
    let data = server.data.lock().unwrap();
    let bin = data.folders.iter().find(|f| f.known.as_deref() == Some("deleteditems")).map(|f| f.id.clone());
    assert_eq!(data.folders.iter().find(|f| f.id == errands).map(|f| Some(f.parent.clone())), Some(bin), "into Deleted Items");
}
