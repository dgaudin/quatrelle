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
        changed: quatrelle_model::pim::tasks::CH_STATUS,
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
            dirty: false, // a move alone doesn't mark the task dirty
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
    // The message names the lists, never their raw ids.
    let e = sync.errors.iter().find(|e| e.contains("kept in")).expect("said: kept in both");
    assert!(e.contains("Groceries") && e.contains("Tasks"), "{e}");
    assert!(!e.contains("TL1") && !e.contains("TL2"), "raw ids in the message: {e}");
    let data = server.data.lock().unwrap();
    assert!(data.tasks.iter().any(|t| t["list"] == "TL2" && t["title"] == "Milk"), "in the new list");
    assert!(data.tasks.iter().any(|t| t["list"] == "TL1" && t["id"] == "T9"), "kept in the old one too, never lost");
}

/// A task moved out of a list that is gone from To Do by the time of the sync (deleted here
/// after the move, or on another device): its copy here is made in the new list, never left
/// nowhere.
#[test]
fn a_task_moved_out_of_a_list_gone_since_is_made_in_the_new_one() {
    use quatrelle_model::pim::{StoredTask, Task, TaskCut, TaskListChange};
    for (deleted_here, unreadable) in [(true, false), (false, false), (true, true)] {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        d.task_lists.push(("TL1".into(), "Tasks".into()));
        d.task_lists.push(("TL2".into(), "Groceries".into()));
        if deleted_here {
            d.task_lists.push(("TL3".into(), "Garden".into()));
            d.tasks.push(json!({"id": "T9", "list": "TL3", "title": "Prune the roses", "status": "notStarted", "importance": "normal"}));
        }
        d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
        let server = serve(d);
        let pim = Pim {
            tasks: vec![StoredTask {
                href: "graph-task:TL3/T9".into(),
                etag: "e1".into(),
                list: "graph:todo:TL2".into(),
                task: Task { uid: "moved-2".into(), subject: "Prune the roses".into(), ..Default::default() },
                cut: TaskCut { unreadable, ..Default::default() },
                ..Default::default()
            }],
            task_moves: [("graph-task:TL3/T9".to_string(), "graph:todo:TL3".to_string())].into_iter().collect(),
            task_list_changes: if deleted_here { vec![TaskListChange::Delete { list: "graph:todo:TL3".into() }] } else { Vec::new() },
            ..Default::default()
        };
        let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
        let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
        let data = server.data.lock().unwrap();
        assert!(
            data.tasks.iter().any(|t| t["list"] == "TL2" && t["title"] == "Prune the roses"),
            "deleted here: {deleted_here}; nowhere on the server: {:?} {:?}",
            data.calls,
            sync.errors
        );
        assert_eq!(sync.pushed_tasks.len(), 1, "{:?}", sync.errors);
        assert!(sync.pushed_tasks[0].href.starts_with("graph-task:TL2/"), "{}", sync.pushed_tasks[0].href);
        assert!(sync.errors.iter().all(|e| !e.contains("TL3")), "raw ids in a message: {:?}", sync.errors);
        // A copy the read cut is all there is: made all the same, and said.
        assert_eq!(sync.errors.iter().any(|e| e.contains("Prune the roses") && e.contains("Groceries")), unreadable, "{:?}", sync.errors);
    }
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
    assert!(
        calls.iter().any(|c| c.starts_with("GET /me/todo/lists/TL1/tasks?$top=100&$expand=checklistItems,linkedResources")),
        "the tasks too, with the steps and links asked for: {calls:?}"
    );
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

/// A task that wasn't read whole — it has attachments, checklist items or linked resources, or a
/// field the read cut — is never moved on the server: no POST into the new list, no DELETE from
/// the old one, so nothing Quatrelle doesn't read is lost.
#[test]
fn a_task_not_read_whole_is_never_moved_on_the_server() {
    use quatrelle_model::pim::tasks::CH_ALL;
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.task_lists.push(("TL2".into(), "Groceries".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    // On the server: one task with an attachment, one with steps, one whose rule can't be read.
    d.tasks.push(json!({"id": "TA", "list": "TL1", "title": "With a file", "status": "notStarted", "importance": "normal", "hasAttachments": true}));
    d.tasks.push(json!({"id": "TS", "list": "TL1", "title": "With steps", "status": "notStarted", "importance": "normal", "checklistItems": [{"id": "s1", "displayName": "Step", "isChecked": false}]}));
    d.tasks.push(json!({"id": "TR", "list": "TL1", "title": "Repeats", "status": "notStarted", "importance": "normal",
        "recurrence": {"pattern": {"type": "aTypeGraphNeverSends"}, "range": {"type": "noEnd"}}}));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    // Read once: the flags land on the tasks.
    let first = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let mut cuts = std::collections::HashMap::new();
    for t in first.tasks.as_ref().unwrap() {
        cuts.insert(t.href.clone(), t.cut);
    }
    assert_eq!(cuts.len(), 3);
    assert!(cuts.values().all(|c| !c.is_empty()), "each task was cut or has something unread: {cuts:?}");
    assert!(cuts["graph-task:TL1/TA"].unreadable && cuts["graph-task:TL1/TS"].unreadable, "attachment and steps: unreadable");
    assert!(cuts["graph-task:TL1/TR"].recurrence, "an unreadable rule: recurrence cut");

    // Each moved here to Groceries (a move alone: not dirty), with the cut flags as the read left them.
    let mut tasks = Vec::new();
    let mut moves = std::collections::BTreeMap::new();
    for (href, cut) in &cuts {
        let id = href.rsplit('/').next().unwrap();
        tasks.push(StoredTask {
            href: href.clone(),
            etag: "e".into(),
            list: "graph:todo:TL2".into(),
            task: Task { uid: format!("u-{id}"), subject: format!("Task {id}"), ..Default::default() },
            dirty: false,
            changed: CH_ALL,
            cut: *cut,
            ..Default::default()
        });
        moves.insert(href.clone(), String::new());
    }
    let pim = Pim { tasks, task_moves: moves, ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_100).unwrap();
    let data = server.data.lock().unwrap();
    assert!(sync.pushed_tasks.is_empty(), "nothing moved: {:?}", sync.pushed_tasks);
    assert!(!data.calls.iter().any(|c| c.starts_with("POST /me/todo/lists/TL2/tasks")), "no POST into the new list: {:?}", data.calls);
    assert!(!data.calls.iter().any(|c| c.starts_with("DELETE ")), "nothing deleted from the old list: {:?}", data.calls);
    for id in ["TA", "TS", "TR"] {
        assert!(data.tasks.iter().any(|t| t["list"] == "TL1" && t["id"] == *id), "{id} still in the old list, never lost");
    }
    assert_eq!(sync.errors.len(), 3, "each said, naming the lists: {:?}", sync.errors);
    assert!(
        sync.errors.iter().all(|e| e.contains("not moved from Tasks to Groceries") && !e.contains("TL1") && !e.contains("TL2")),
        "{:?}",
        sync.errors
    );
}

/// A PATCH sends only the fields changed here since the read: a task read on To Do, its title
/// changed here, is PATCHed with the title alone — a change made meanwhile on a phone to
/// another field isn't overwritten.
#[test]
fn a_patch_sends_only_the_fields_changed_here() {
    use quatrelle_model::pim::tasks::CH_SUBJECT;
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.tasks.push(json!({
        "id": "T1", "list": "TL1", "@odata.etag": "old", "title": "From Outlook",
        "body": {"contentType": "text", "content": "Book a room"},
        "status": "notStarted", "importance": "normal", "categories": ["Work"],
        "lastModifiedDateTime": "2026-10-17T12:00:00Z"
    }));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    // Read once, then changed here: only the title.
    let first = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    let read = first.tasks.as_ref().unwrap().iter().find(|t| t.href == "graph-task:TL1/T1").unwrap().clone();
    let changed = StoredTask {
        task: Task { subject: "Edited here".into(), notes: "DIFFERENT NOTES".into(), ..read.task.clone() },
        dirty: true,
        changed: CH_SUBJECT,
        ..read
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![changed], ..Default::default() }, 1_792_000_100).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_tasks.len(), 1);
    assert_eq!(sync.pushed_tasks[0].changed, 0, "the sent fields are on the server now");
    let data = server.data.lock().unwrap();
    let t1 = data.tasks.iter().find(|t| t["id"] == "T1").unwrap();
    assert_eq!(t1["title"], "Edited here", "the changed field went");
    assert_eq!(t1["body"]["content"], "Book a room", "the notes were NOT sent: the phone's change isn't overwritten");
    assert_eq!(t1["categories"], json!(["Work"]), "the categories were NOT sent either");
    assert_eq!(t1["status"], "notStarted");
}

/// No idempotency key at Graph: a create whose answer didn't come (the connection closed) may
/// have made the task — the error says a duplicate can appear.
#[test]
fn a_create_whose_answer_didnt_come_says_a_duplicate_can_appear() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data { tasks_post_cut: 1, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let local = StoredTask {
        list: String::new(),
        task: Task { uid: "local-1".into(), subject: "Typed here".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![local], ..Default::default() }, 1_792_000_000).unwrap();
    assert!(sync.pushed_tasks.is_empty(), "no answer: nothing acknowledged");
    assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
    assert!(sync.errors[0].contains("may have been made") && sync.errors[0].contains("duplicate"), "{:?}", sync.errors);
    // The server did make it: the next sync reads it back, no second copy is pushed.
    assert!(server.data.lock().unwrap().tasks.iter().any(|t| t["title"] == "Typed here"), "the task was made despite the cut answer");
}

/// A task the server made with an id past the bound (600 bytes) is refused: no href is built from it.
#[test]
fn a_task_made_with_an_over_long_id_is_refused() {
    use quatrelle_model::pim::{Pim, StoredTask, Task};
    let mut d = Data { huge_task_id: true, ..Default::default() };
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let local = StoredTask {
        list: String::new(),
        task: Task { uid: "local-1".into(), subject: "Typed here".into(), ..Default::default() },
        dirty: true,
        ..Default::default()
    };
    let sync = crate::graph_pim::sync(&c, &Pim { tasks: vec![local], ..Default::default() }, 1_792_000_000).unwrap();
    assert!(sync.pushed_tasks.is_empty(), "no href built from an over-long id");
    assert!(sync.errors.iter().any(|e| e.contains("over-long id")), "{:?}", sync.errors);
}

/// A 403 while the account is signed in without To Do's permission (the organisation took it
/// away) keeps the list change waiting for the next sign-in, rather than dropping it.
#[test]
fn a_403_without_the_tasks_permission_keeps_the_list_change_waiting() {
    use quatrelle_model::pim::{Pim, TaskListChange};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.task_lists.push(("TL2".into(), "Errands".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.forbid.push("PATCH /me/todo/lists/TL2".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let changes = vec![TaskListChange::Rename { list: "graph:todo:TL2".into(), name: "New name".into() }];
    let pim = Pim { task_list_changes: changes.clone(), ..Default::default() };
    // Signed in without the permission: the 403 keeps the change in the queue.
    let sync = crate::graph_pim::sync_as(&c, &pim, 1_792_000_000, true).unwrap();
    assert!(sync.task_list_changes_done.is_empty(), "kept waiting: {:?}", sync.task_list_changes_done);
    assert!(sync.errors.iter().any(|e| e.contains("HTTP 403")), "{:?}", sync.errors);
    // Signed in with it: the same 403 is refused for good, out of the queue.
    let sync = crate::graph_pim::sync_as(&c, &pim, 1_792_000_000, false).unwrap();
    assert_eq!(sync.task_list_changes_done, changes, "{:?}", sync.task_list_changes_done);
}

/// Past 64 lists, the first 64 are synced and the bound is said once.
#[test]
fn past_64_lists_the_first_64_are_synced_and_it_is_said_once() {
    use quatrelle_model::pim::Pim;
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TLD".into(), "Tasks".into()));
    d.well_known_lists = vec![("TLD".into(), "defaultList".into())];
    for n in 0..70 {
        d.task_lists.push((format!("TL{n}"), format!("List {n}")));
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    // 64 raw lists were synced; the default one is the account's own (empty id), so 63 are listed.
    assert_eq!(sync.task_lists.as_ref().map(Vec::len), Some(63), "the first 64 lists synced (the default one included)");
    assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
    assert!(sync.errors[0].contains("more than 64 lists") && sync.errors[0].contains("first 64"), "{:?}", sync.errors);
}

/// A list To Do refuses to read (a list shared, then no longer; a server error) is said and named
/// as unread, its tasks kept as they are; the other lists are read all the same.
#[test]
fn a_list_refused_doesnt_keep_the_others_from_being_read() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    for (id, name) in [("TL-G", "Groceries"), ("TL-T", "Tasks")] {
        d.task_lists.push((id.into(), name.into()));
    }
    d.well_known_lists = vec![("TL-T".into(), "defaultList".into())];
    for (id, list, subject) in [("T1", "TL-G", "Milk"), ("T2", "TL-T", "Call the bank")] {
        d.tasks.push(json!({"id": id, "list": list, "title": subject, "status": "notStarted", "importance": "normal"}));
    }
    d.forbid = vec!["GET /me/todo/lists/TL-G/tasks".into()];
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
    assert_eq!(sync.errors.len(), 1, "the refusal is said: {:?}", sync.errors);
    let tasks = sync.tasks.as_ref().expect("the lists read are read");
    assert_eq!(tasks.iter().map(|t| t.task.subject.as_str()).collect::<Vec<_>>(), ["Call the bank"]);
    assert_eq!(sync.tasks_unread_lists, [format!("{TODO_TASK_LIST}TL-G")], "the list refused keeps its tasks");
}

/// A task moved here to another list is made there from the server's copy as it is now, the
/// fields changed here on top: a change made elsewhere since the read (a phone) and the notes'
/// formatting aren't lost to the copy here. One that has steps since isn't moved, and is said.
#[test]
fn a_move_keeps_what_changed_on_the_server_since_the_read() {
    use quatrelle_model::pim::tasks::CH_SUBJECT;
    use quatrelle_model::pim::{StoredTask, Task};
    for steps in [false, true] {
        let mut d = Data::default();
        d.folder("Inbox", None, Some("inbox"));
        for (id, name) in [("TL1", "Tasks"), ("TL2", "Errands"), ("TL3", "Garden")] {
            d.task_lists.push((id.into(), name.into()));
        }
        d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
        // As To Do has it now: its notes formatted, a category set on a phone since the read.
        let mut there = json!({
            "id": "T9", "list": "TL3", "title": "Prune", "status": "notStarted", "importance": "normal",
            "body": {"contentType": "html", "content": "<p>Cut <b>low</b></p>"}, "categories": ["Red"],
        });
        if steps {
            there["checklistItems"] = json!([{"id": "C1", "displayName": "Gloves"}]);
        }
        d.tasks.push(there);
        let server = serve(d);
        // Read before the phone's change, renamed and moved here.
        let pim = Pim {
            tasks: vec![StoredTask {
                href: "graph-task:TL3/T9".into(),
                etag: "e1".into(),
                list: "graph:todo:TL2".into(),
                task: Task { uid: "moved-3".into(), subject: "Prune the roses".into(), notes: "Cut low".into(), ..Default::default() },
                changed: CH_SUBJECT,
                ..Default::default()
            }],
            task_moves: [("graph-task:TL3/T9".to_string(), "graph:todo:TL3".to_string())].into_iter().collect(),
            ..Default::default()
        };
        let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
        let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
        let data = server.data.lock().unwrap();
        let made = data.tasks.iter().find(|t| t["list"] == "TL2");
        if steps {
            assert!(made.is_none(), "not moved: its steps would be lost");
            assert!(data.tasks.iter().any(|t| t["list"] == "TL3"), "left where it was");
            assert!(sync.errors.iter().any(|e| e.contains("Prune the roses") && e.contains("steps")), "{:?}", sync.errors);
            continue;
        }
        let made = made.unwrap_or_else(|| panic!("moved: {:?} {:?}", data.calls, sync.errors));
        assert_eq!(made["title"], "Prune the roses", "the change made here goes");
        assert_eq!(made["categories"], json!(["Red"]), "the change made there stays: {made}");
        assert_eq!(made["body"]["content"], "<p>Cut <b>low</b></p>", "the notes as formatted there: {made}");
        assert!(!data.tasks.iter().any(|t| t["list"] == "TL3"), "gone from the old list");
    }
}

/// A repeating task marked complete here is so on To Do once: done or gone on to another day
/// there meanwhile, its status isn't sent. A repeat changed here is written, one taken off too,
/// and one To Do has no pattern for is said.
#[test]
fn a_repeating_task_is_done_once_and_its_repeat_is_written() {
    use quatrelle_model::pim::StoredTask;
    use quatrelle_model::pim::tasks::{CH_REPEAT, CH_STATUS, CH_SUBJECT};
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.task_lists.push(("TL1".into(), "Tasks".into()));
    d.well_known_lists = vec![("TL1".into(), "defaultList".into())];
    d.tasks.push(json!({
        "id": "T1", "list": "TL1", "title": "Rent", "status": "notStarted", "importance": "normal",
        "dueDateTime": {"dateTime": "2026-10-27T00:00:00.0000000", "timeZone": "UTC"},
        "recurrence": {"pattern": {"type": "daily", "interval": 2}, "range": {"type": "noEnd", "startDate": "2026-10-27"}},
    }));
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = |t: Option<&StoredTask>| {
        crate::graph_pim::sync(&c, &Pim { tasks: t.cloned().into_iter().collect(), ..Default::default() }, 1_792_000_000).unwrap()
    };
    let read = sync(None).tasks.unwrap().remove(0);
    assert_eq!(read.task.rrule.as_deref(), Some("FREQ=DAILY;INTERVAL=2"));
    let changed = |bits: u32, f: &dyn Fn(&mut StoredTask)| {
        let mut t = StoredTask { dirty: true, changed: bits, was: Some(Box::new(read.task.clone())), ..read.clone() };
        f(&mut t);
        t
    };
    let field = |name: &str| server.data.lock().unwrap().tasks[0].get(name).cloned().unwrap_or_default();

    let s = sync(Some(&changed(CH_REPEAT, &|t| t.task.rrule = Some("FREQ=DAILY;INTERVAL=5".into()))));
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(field("recurrence")["pattern"]["interval"], 5);
    let s = sync(Some(&changed(CH_REPEAT, &|t| t.task.after_done = true)));
    assert!(s.errors.iter().any(|e| e.contains("from the day it was done")), "{:?}", s.errors);
    assert_eq!(field("recurrence")["pattern"]["interval"], 5, "left as it was");
    sync(Some(&changed(CH_REPEAT, &|t| t.task.rrule = None)));
    assert!(field("recurrence").is_null());

    // Gone on to its next day by another device: not done again.
    let due = read.task.due.unwrap();
    let ticked = changed(CH_STATUS | CH_SUBJECT, &|t| {
        t.task.set_complete(true, due);
        t.task.subject = "Rent and charges".into();
    });
    server.data.lock().unwrap().tasks[0]["dueDateTime"]["dateTime"] = json!("2026-10-29T00:00:00.0000000");
    sync(Some(&ticked));
    assert_eq!((field("status"), field("title")), (json!("notStarted"), json!("Rent and charges")));
    server.data.lock().unwrap().tasks[0]["dueDateTime"]["dateTime"] = json!("2026-10-27T00:00:00.0000000");
    sync(Some(&ticked));
    assert_eq!(field("status"), "completed");
}
