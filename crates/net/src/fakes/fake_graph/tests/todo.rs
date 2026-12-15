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
