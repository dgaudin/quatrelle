// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Microsoft To Do through Microsoft Graph: which of its lists are task lists here, and which
//! is the default one (the account's own).

use quatrelle_model::pim::{Pim, TODO_TASK_LIST};

use super::*;

/// To Do's own Tasks list is the account's own list (an empty task list), wherever Graph lists it;
/// its Flagged email list, whose tasks are the flagged messages the To-Do Bar lists from the mail,
/// isn't a task list here, and none of its tasks comes in.
#[test]
fn the_tasks_list_is_the_default_and_flagged_mail_isnt_a_list() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    for (id, name) in [("TL-G", "Groceries"), ("TL-F", "Flagged email"), ("TL-T", "Tasks")] {
        d.task_lists.push((id.into(), name.into()));
    }
    d.well_known_lists = vec![("TL-F".into(), "flaggedEmails".into()), ("TL-T".into(), "defaultList".into())];
    for (id, list, subject) in [("T1", "TL-G", "Milk"), ("T2", "TL-F", "Re: the budget"), ("T3", "TL-T", "Call the bank")] {
        d.tasks.push(json!({"id": id, "list": list, "title": subject, "status": "notStarted", "importance": "normal"}));
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let lists = sync.task_lists.clone().unwrap();
    assert_eq!(
        lists.iter().map(|l| (l.id.clone(), l.name.clone())).collect::<Vec<_>>(),
        [(format!("{TODO_TASK_LIST}TL-G"), "Groceries".to_string())],
        "only the other lists: the default one is the account's own"
    );
    let tasks = sync.tasks.as_ref().unwrap();
    let mut by_subject: Vec<(&str, &str)> = tasks.iter().map(|t| (t.task.subject.as_str(), t.list.as_str())).collect();
    by_subject.sort_unstable();
    assert_eq!(by_subject, [("Call the bank", ""), ("Milk", format!("{TODO_TASK_LIST}TL-G").as_str())]);
}

/// A reminder set in another app comes in the zone it was set in, as To Do's requests ask for no
/// zone: it goes off at that moment, not as many hours away as the zone is from UTC. One in UTC,
/// or in a zone not known, is read as UTC.
#[test]
fn a_reminder_is_read_in_its_own_zone() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL".into(), "defaultList".into())];
    for (id, zone) in [("T1", "Pacific Standard Time"), ("T2", "Europe/Berlin"), ("T3", "UTC"), ("T4", "Nowhere Standard Time")] {
        d.tasks.push(json!({
            "id": id, "list": "TL", "title": id, "status": "notStarted", "importance": "normal",
            "isReminderOn": true, "reminderDateTime": {"dateTime": "2026-10-20T09:00:00.0000000", "timeZone": zone},
        }));
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let tasks = sync.tasks.as_ref().unwrap();
    let reminder = |id: &str| tasks.iter().find(|t| t.task.subject == id).and_then(|t| t.task.reminder);
    let utc = |s: &str| quatrelle_jmap::utc_date(s).unwrap();
    assert_eq!(reminder("T1"), Some(utc("2026-10-20T16:00:00Z")), "09:00 in California, summer time");
    assert_eq!(reminder("T2"), Some(utc("2026-10-20T07:00:00Z")));
    assert_eq!(reminder("T3"), Some(utc("2026-10-20T09:00:00Z")));
    assert_eq!(reminder("T4"), Some(utc("2026-10-20T09:00:00Z")));
}

/// A task changed here that was deleted on To Do meanwhile (the web, a phone) is gone, not an
/// error repeated at every sync: the PATCH's 404 says so, and a conflict copy is kept.
#[test]
fn a_task_gone_on_the_server_is_gone_not_an_error() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let changed = StoredTask {
        href: "graph-task:TL1/T-GONE".into(),
        etag: "e1".into(),
        list: String::new(),
        task: Task { uid: "gone-1".into(), subject: "Deleted elsewhere".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![changed], ..Default::default() }, 1_792_000_000).unwrap();
    assert_eq!(sync.gone_tasks, ["graph-task:TL1/T-GONE"], "the PATCH's 404 says the task is gone");
    assert!(sync.errors.is_empty(), "no error to repeat at every sync: {:?}", sync.errors);
    assert!(server.data.lock().unwrap().calls.iter().any(|c| c.starts_with("PATCH /me/todo/lists/TL1/tasks/T-GONE")));
}

/// A change to task lists the server refuses for good (a 403, a list that isn't a To Do one) is
/// said once and leaves the queue: it isn't asked again at every sync, and a refused deletion
/// doesn't keep its list hidden here for ever.
#[test]
fn a_refused_list_change_is_said_once_and_leaves_the_queue() {
    use quatrelle_model::pim::{Pim, TaskListChange};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.task_lists.push(("TL2".into(), "Errands".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.forbid.push("PATCH /me/todo/lists/TL2".into());
    d.forbid.push("DELETE /me/todo/lists/TL9".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let changes = vec![
        TaskListChange::Rename { list: "graph:todo:TL2".into(), name: "New name".into() },
        TaskListChange::Rename { list: "ews:tasks:F1".into(), name: "Not To Do".into() },
        TaskListChange::Delete { list: "graph:todo:TL9".into() },
    ];
    let pim = Pim { task_list_changes: changes.clone(), ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert_eq!(sync.task_list_changes_done, changes, "refused for good: done, not asked again at every sync");
    assert_eq!(sync.errors.len(), 3, "each refusal said once: {:?}", sync.errors);
    assert!(sync.errors.iter().any(|e| e.contains("HTTP 403")), "{:?}", sync.errors);
    assert!(sync.errors.iter().any(|e| e.contains("not a Microsoft To Do list")), "{:?}", sync.errors);
}

/// A task moved here to another of the account's To Do lists is moved on the server: made in the
/// new list, then deleted from the old one — and a DELETE the server refuses leaves it in both,
/// said so, never lost.
#[test]
fn a_task_moved_to_another_to_do_list_moves_on_the_server() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let moved = |d: &mut Data| {
        d.folder("Inbox", None, Some("inbox"));
        d.task_lists.push(("TL1".into(), "Tasks".into()));
        d.task_lists.push(("TL2".into(), "Groceries".into()));
        d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
        d.tasks.push(json!({"id": "T9", "list": "TL1", "title": "Milk", "status": "notStarted", "importance": "normal"}));
    };
    let pim_of = || Pim {
        tasks: vec![StoredTask {
            href: "graph-task:TL1/T9".into(),
            etag: "e1".into(),
            list: "graph:todo:TL2".into(),
            task: Task { uid: "moved-1".into(), subject: "Milk".into(), ..Default::default() },
            dirty: true,
            ..Default::default()
        }],
        task_moves: [("graph-task:TL1/T9".to_string(), String::new())].into_iter().collect(),
        ..Default::default()
    };

    // The move goes through: the task is in the new list only, and its item here follows.
    let mut d = Data::default();
    moved(&mut d);
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &pim_of(), 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_tasks.len(), 1);
    assert!(sync.pushed_tasks[0].href.starts_with("graph-task:TL2/"), "its item follows the new list: {}", sync.pushed_tasks[0].href);
    assert_eq!(sync.pushed_tasks[0].list, "graph:todo:TL2");
    {
        let data = server.data.lock().unwrap();
        assert!(data.tasks.iter().any(|t| t["list"] == "TL2" && t["title"] == "Milk"), "made in the new list");
        assert!(!data.tasks.iter().any(|t| t["list"] == "TL1" && t["id"] == "T9"), "deleted from the old one");
        assert!(data.calls.iter().any(|c| c.starts_with("POST /me/todo/lists/TL2/tasks")));
        assert!(data.calls.iter().any(|c| c.starts_with("DELETE /me/todo/lists/TL1/tasks/T9")));
    }
    assert!(sync.tasks.as_ref().unwrap().iter().any(|t| t.list == "graph:todo:TL2" && t.task.subject == "Milk"), "read back in the new list");

    // The DELETE is refused: the task stays in both lists on the server, said so.
    let mut d = Data::default();
    moved(&mut d);
    d.forbid.push("DELETE /me/todo/lists/TL1/tasks/T9".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &pim_of(), 1_792_000_000).unwrap();
    assert_eq!(sync.pushed_tasks.len(), 1, "the POST went through");
    assert!(sync.pushed_tasks[0].href.starts_with("graph-task:TL2/"));
    assert!(sync.errors.iter().any(|e| e.contains("kept in") && e.contains("TL1")), "said: kept in both: {:?}", sync.errors);
    let data = server.data.lock().unwrap();
    assert!(data.tasks.iter().any(|t| t["list"] == "TL2" && t["title"] == "Milk"), "in the new list");
    assert!(data.tasks.iter().any(|t| t["list"] == "TL1" && t["id"] == "T9"), "kept in the old one too, never lost");
}

/// Without a default list (deleted, or never made), no task is POSTed to
/// `/me/todo/lists//tasks`: the want of one is said once instead.
#[test]
fn without_a_default_list_no_task_is_posted_to_an_empty_list() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into())); // no well-known list: no defaultList
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let local = StoredTask {
        list: String::new(),
        task: Task { uid: "local-1".into(), subject: "Typed here".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![local], ..Default::default() }, 1_792_000_000).unwrap();
    assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
    assert!(sync.errors[0].contains("no default list"), "{:?}", sync.errors);
    assert!(
        !server.data.lock().unwrap().calls.iter().any(|c| c.contains("/me/todo/lists//tasks")),
        "no POST to an empty list: {:?}",
        server.data.lock().unwrap().calls
    );
}

/// What To Do listings are asked with (`?$top=100`, so a server that pages by ten doesn't cap
/// the read at the page count's worth), a list not owned by the account (`isOwner: false`) comes
/// as foreign with its name on one line, and a task whose id is past the bound is dropped.
#[test]
fn to_do_listings_ask_for_a_page_size_and_foreign_lists_and_long_ids_are_handled() {
    use quatrelle_model::pim::Pim;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.task_lists.push(("TL2".into(), "Shared\nlist".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.not_owned.push("TL2".into());
    d.tasks.push(json!({"id": "x".repeat(600), "list": "TL1", "title": "Huge id", "status": "notStarted", "importance": "normal"}));
    d.tasks.push(json!({"id": "T1", "list": "TL1", "title": "Kept", "status": "notStarted", "importance": "normal"}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let calls = &server.data.lock().unwrap().calls;
    assert!(calls.iter().any(|c| c == "GET /me/todo/lists?$top=100"), "the lists asked with a page size: {calls:?}");
    assert!(calls.iter().any(|c| c == "GET /me/todo/lists/TL1/tasks?$top=100"), "the tasks too: {calls:?}");
    // The shared list is foreign, its name on one line.
    let lists = serde_json::to_value(&sync.task_lists).unwrap();
    let shared = lists.as_array().unwrap().iter().find(|l| l["id"] == "graph:todo:TL2").unwrap();
    assert_eq!(shared["foreign"], true, "{lists}");
    assert_eq!(shared["name"], "Shared list", "the name cleaned: {lists}");
    // The task with an over-long id is dropped, the other read.
    let tasks = sync.tasks.as_ref().unwrap();
    assert!(tasks.iter().all(|t| t.task.subject != "Huge id"), "an id past the bound names nothing");
    assert!(tasks.iter().any(|t| t.task.subject == "Kept"));
}
