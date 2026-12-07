// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks on a server that gives a task's categories, importance and reminder only when they're
//! named (grommunio's `AllProperties` leaves them out), beside Exchange, which gives them either
//! way: read with them, and written back without taking them off the server.

use quatrelle_model::pim::{Pim, TaskStatus};

use super::*;

/// The task as the server keeps it: a category, a reminder, a high importance.
const REPORT: &str = "<t:Task><t:ItemClass>IPM.Task</t:ItemClass><t:Subject>Rapport annuel</t:Subject>\
     <t:Categories><t:String>Projets</t:String></t:Categories><t:Importance>High</t:Importance>\
     <t:ReminderDueBy>2026-12-09T08:15:00Z</t:ReminderDueBy><t:ReminderIsSet>true</t:ReminderIsSet>\
     <t:DueDate>2026-12-10T00:00:00Z</t:DueDate><t:PercentComplete>0</t:PercentComplete><t:Status>NotStarted</t:Status></t:Task>";

/// The fake's folders, with the task in the Tasks folder as `T1`.
fn with_report(d: &mut Data) {
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let tasks = d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    d.pim.push(("T1".into(), tasks, crate::ews::parse(REPORT).kids[0].clone()));
}

/// Renamed, then ticked here: read with its category, reminder and importance, and still with
/// them on the server once written back (no `DeleteItemField` of its categories, no reminder put
/// off by a rename); ticked, only its reminder goes, as Outlook puts it off.
#[test]
fn a_task_changed_here_keeps_its_categories_reminder_and_importance() {
    for grommunio in [false, true] {
        let server = served(grommunio, with_report);
        let c = signed_in(&server);
        let sync = crate::ews_pim::sync(&c, &Pim::default(), 1_792_000_000).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        let read = sync.tasks.unwrap().into_iter().find(|s| s.href == "task:T1").unwrap();
        let t = &read.task;
        assert_eq!(t.categories, ["Projets"], "grommunio {grommunio}: its category read");
        assert_eq!(t.importance, 1, "grommunio {grommunio}: its importance read");
        assert_eq!(t.reminder, quatrelle_jmap::utc_date("2026-12-09T08:15:00Z"), "grommunio {grommunio}: its reminder read");
        let on_server = || server.data.lock().unwrap().pim.iter().find(|(id, _, _)| id == "T1").map(|(_, _, el)| el.clone()).unwrap();
        let last_update = || server.data.lock().unwrap().updates.last().cloned().unwrap_or_default();

        let mut renamed = read.clone();
        renamed.task.subject = "Rapport annuel 2026".into();
        renamed.dirty = true;
        let sync = crate::ews_pim::sync(&c, &Pim { tasks: vec![renamed.clone()], ..Default::default() }, 1_792_000_000).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        let update = last_update();
        assert!(!update.contains("<t:DeleteItemField><t:FieldURI FieldURI=\"item:Categories\">"), "grommunio {grommunio}: {update}");
        assert!(!update.contains("<t:ReminderIsSet>false"), "grommunio {grommunio}: {update}");
        let kept = on_server();
        assert_eq!(kept.text_of("Subject"), Some("Rapport annuel 2026"));
        assert_eq!(kept.child("Categories").and_then(|c| c.text_of("String")), Some("Projets"), "grommunio {grommunio}");
        assert_eq!((kept.text_of("Importance"), kept.text_of("ReminderIsSet")), (Some("High"), Some("true")), "grommunio {grommunio}");
        assert_eq!(kept.text_of("ReminderDueBy"), Some("2026-12-09T08:15:00Z"), "grommunio {grommunio}");

        let mut done = renamed;
        done.task.set_complete(true, quatrelle_model::dates::days_from_civil(2026, 12, 8));
        let sync = crate::ews_pim::sync(&c, &Pim { tasks: vec![done], ..Default::default() }, 1_792_000_000).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        let kept = on_server();
        assert_eq!(kept.text_of("Status"), Some(TaskStatus::Completed.name()));
        assert_eq!(kept.child("Categories").and_then(|c| c.text_of("String")), Some("Projets"), "grommunio {grommunio}");
        assert_eq!((kept.text_of("Importance"), kept.text_of("ReminderIsSet")), (Some("High"), Some("false")), "grommunio {grommunio}");
    }
}

/// A task made here with a reminder: on the server with its reminder's time, also where the
/// server keeps only that it has one when the task is made (grommunio), and reads back so.
#[test]
fn a_task_made_here_keeps_its_reminders_time() {
    use quatrelle_model::pim::{StoredTask, Task};
    for grommunio in [false, true] {
        let server = served(grommunio, with_report);
        let c = signed_in(&server);
        let at = quatrelle_jmap::utc_date("2026-12-11T07:30:00Z");
        let new = Task { uid: "t-new".into(), subject: "Appeler le fournisseur".into(), reminder: at, ..Default::default() };
        let pim = Pim { tasks: vec![StoredTask { task: new, dirty: true, ..Default::default() }], ..Default::default() };
        let sync = crate::ews_pim::sync(&c, &pim, 1_792_000_000).unwrap();
        assert!(sync.errors.is_empty(), "{:?}", sync.errors);
        let made = sync.pushed_tasks.first().map(|s| s.href.clone()).unwrap_or_default();
        let id = made.strip_prefix("task:").unwrap_or_default().to_string();
        let kept = server.data.lock().unwrap().pim.iter().find(|(i, _, _)| *i == id).map(|(_, _, el)| el.clone());
        let kept = kept.unwrap_or_else(|| panic!("grommunio {grommunio}: {made} made"));
        assert_eq!(kept.text_of("ReminderIsSet"), Some("true"), "grommunio {grommunio}");
        assert_eq!(kept.text_of("ReminderDueBy"), Some("2026-12-11T07:30:00Z"), "grommunio {grommunio}: its reminder's time kept");
        let read = sync.tasks.unwrap().into_iter().find(|s| s.href == made).map(|s| s.task.reminder);
        assert_eq!(read, Some(at), "grommunio {grommunio}: read back with it");
    }
}
