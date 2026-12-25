// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks that repeat over EWS: their repeat read and written, and one marked complete done once on
//! the server, whether the server makes the next one or not, and whoever did it first.

use super::*;
use quatrelle_model::dates::days_from_civil;
use quatrelle_model::pim::tasks::{CH_REPEAT, CH_STATUS, CH_SUBJECT, TASKS_READ_AS};
use quatrelle_model::pim::{DavSync, Pim, StoredTask, Task, TaskStatus};

const RENT: &str = "<t:Task><t:ItemClass>IPM.Task</t:ItemClass><t:Subject>Rent</t:Subject><t:ReminderIsSet>false</t:ReminderIsSet>\
    <t:DueDate>2026-10-27T00:00:00Z</t:DueDate><t:PercentComplete>0</t:PercentComplete>\
    <t:Recurrence><t:WeeklyRecurrence><t:Interval>1</t:Interval><t:DaysOfWeek>Tuesday</t:DaysOfWeek></t:WeeklyRecurrence>\
    <t:NoEndRecurrence><t:StartDate>2026-10-27</t:StartDate></t:NoEndRecurrence></t:Recurrence><t:Status>NotStarted</t:Status></t:Task>";

fn server(leaves_series_done: bool) -> (Server, crate::ews::Client, i64) {
    let mut d = Data { leaves_series_done, ..Data::default() };
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.folder("Calendar", None, Some("calendar"), "IPF.Appointment");
    d.folder("Contacts", None, Some("contacts"), "IPF.Contact");
    let tasks = d.folder("Tasks", None, Some("tasks"), "IPF.Task");
    d.pim.push(("T1".into(), tasks, parse(RENT).kids[0].clone()));
    let server = serve(d);
    let c = crate::ews::Client::connect(&server.url, &format!("{DOMAIN}\\{USER}"), PASSWORD, "riley@contoso.example").unwrap();
    (server, c, days_from_civil(2026, 10, 27))
}

fn read(c: &crate::ews::Client, pim: &Pim) -> DavSync {
    let sync = crate::ews_pim::sync(c, pim, 1_792_000_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    sync
}

fn rent(c: &crate::ews::Client) -> StoredTask {
    read(c, &Pim::default()).tasks.unwrap().into_iter().find(|s| s.href == "task:T1").unwrap()
}

/// The task marked complete here, as the engine keeps it until it's sent.
fn ticked(t: &StoredTask, on: i64) -> StoredTask {
    let mut done = StoredTask { was: Some(Box::new(t.task.clone())), dirty: true, changed: CH_STATUS, ..t.clone() };
    done.task.set_complete(true, on);
    done
}

fn holds(t: &StoredTask) -> Pim {
    Pim { tasks: vec![t.clone()], tasks_read_as: TASKS_READ_AS, ..Default::default() }
}

/// What the server holds: each task's first day, whether it's done, whether it repeats.
fn there(c: &crate::ews::Client) -> Vec<(i64, bool, bool)> {
    let mut all: Vec<_> = read(c, &Pim::default())
        .tasks
        .unwrap()
        .iter()
        .map(|s| (s.task.first_day().unwrap(), s.task.status == TaskStatus::Completed, s.task.rrule.is_some()))
        .collect();
    all.sort_unstable();
    all
}

#[test]
fn a_repeating_task_done_here_leaves_one_done_and_one_next() {
    for leaves_series_done in [false, true] {
        let (_server, c, day) = server(leaves_series_done);
        let t = rent(&c);
        assert_eq!(t.task.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=TU"));
        let sync = read(&c, &holds(&ticked(&t, day)));
        assert_eq!(sync.pushed_tasks.len(), 1);
        // The same sync brings the next one, not the one done under its id.
        let now = sync.tasks.unwrap().into_iter().find(|s| s.href == "task:T1").unwrap();
        assert_eq!((now.task.due, now.task.is_complete()), (Some(day + 7), false), "leaves it done: {leaves_series_done}");
        assert_eq!(there(&c), [(day, true, false), (day + 7, false, true)], "leaves it done: {leaves_series_done}");
    }
}

#[test]
fn a_task_two_devices_marked_complete_goes_on_once() {
    for leaves_series_done in [false, true] {
        let (_server, c, day) = server(leaves_series_done);
        let mine = ticked(&rent(&c), day);
        read(&c, &holds(&mine));
        // Another device, which marked the same one before it heard: or this one, its answer lost.
        let sync = read(&c, &holds(&mine));
        assert_eq!(sync.pushed_tasks.len(), 1, "nothing left to send again");
        assert_eq!(there(&c), [(day, true, false), (day + 7, false, true)], "leaves it done: {leaves_series_done}");
        let now = sync.tasks.unwrap().into_iter().find(|s| s.href == "task:T1").unwrap();
        assert_eq!((now.task.due, now.task.is_complete()), (Some(day + 7), false));
    }
}

/// A subject changed here, on a copy the series has gone past: the subject alone.
#[test]
fn a_change_to_a_repeating_task_never_puts_it_back_on_an_earlier_day() {
    let (_server, c, day) = server(false);
    let before = rent(&c);
    read(&c, &holds(&ticked(&before, day)));
    let mut renamed = StoredTask { dirty: true, changed: CH_SUBJECT, was: Some(Box::new(before.task.clone())), ..before };
    renamed.task.subject = "Rent and charges".into();
    read(&c, &holds(&renamed));
    let now = rent(&c);
    assert_eq!((now.task.subject.as_str(), now.task.due), ("Rent and charges", Some(day + 7)));
}

#[test]
fn a_repeat_is_made_changed_and_taken_off() {
    let (_server, c, day) = server(false);
    let made = Task {
        uid: "filter".into(),
        subject: "Filter".into(),
        due: Some(day),
        rrule: Some("FREQ=MONTHLY;INTERVAL=3".into()),
        after_done: true,
        ..Default::default()
    };
    let pim = Pim { tasks: vec![StoredTask { task: made, dirty: true, ..Default::default() }], ..Default::default() };
    let sync = read(&c, &pim);
    let made = sync.tasks.unwrap().into_iter().find(|s| s.task.subject == "Filter").unwrap();
    assert_eq!((made.task.rrule.as_deref(), made.task.after_done), (Some("FREQ=MONTHLY;INTERVAL=3"), true));

    let mut t = rent(&c);
    let was = Some(Box::new(t.task.clone()));
    t = StoredTask { dirty: true, changed: CH_REPEAT, was, ..t };
    t.task.rrule = Some("FREQ=DAILY;INTERVAL=2".into());
    read(&c, &holds(&t));
    assert_eq!(rent(&c).task.rrule.as_deref(), Some("FREQ=DAILY;INTERVAL=2"));
    t.task.rrule = None;
    read(&c, &holds(&t));
    assert_eq!((rent(&c).task.rrule, rent(&c).task.due), (None, Some(day)));
}

/// Tasks an earlier version kept, without how they repeat: read whole once, though nothing
/// changed on the server.
#[test]
fn tasks_kept_by_an_earlier_version_are_read_whole_once() {
    let (_server, c, _) = server(false);
    let first = read(&c, &Pim::default());
    let mut kept = first.tasks.unwrap();
    kept.iter_mut().for_each(|t| t.task.rrule = None);
    let mut pim = Pim { tasks: kept, tasks_state: first.tasks_state, ..Default::default() };
    let rule = |pim: &Pim| read(&c, pim).tasks.unwrap()[0].task.rrule.clone();
    assert!(rule(&pim).is_some());
    pim.tasks_read_as = TASKS_READ_AS;
    assert!(rule(&pim).is_none(), "only what changed is read after");
}
