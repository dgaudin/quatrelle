// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks that repeat over EWS: their repeat read and written, and one marked complete done once on
//! the server, whether the server makes the next one or not, and whoever did it first.

use super::*;
use quatrelle_model::dates::days_from_civil;
use quatrelle_model::pim::tasks::{CH_PARENT, CH_REPEAT, CH_STATUS, CH_SUBJECT, TASKS_READ_AS};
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
        // Under the series' own id: the answer named the copy the server made.
        assert_eq!(sync.pushed_tasks.iter().map(|p| p.href.as_str()).collect::<Vec<_>>(), ["task:T1"], "leaves it done: {leaves_series_done}");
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

/// One whose end the server counts may be the last: still complete there, with its repeat, it's
/// left so and said, never opened again.
#[test]
fn a_series_with_an_end_is_never_opened_again() {
    let (server, c, day) = server(true);
    if let Some((_, _, el)) = server.data.lock().unwrap().pim.first_mut() {
        let r = RENT.replace(
            "<t:NoEndRecurrence><t:StartDate>2026-10-27</t:StartDate></t:NoEndRecurrence>",
            "<t:NumberedRecurrence><t:StartDate>2026-09-29</t:StartDate><t:NumberOfOccurrences>5</t:NumberOfOccurrences></t:NumberedRecurrence>",
        );
        *el = parse(&r).kids[0].clone();
    }
    let t = rent(&c);
    let sync = crate::ews_pim::sync(&c, &holds(&ticked(&t, day)), 1_792_000_000).unwrap();
    assert_eq!(there(&c), [(day, true, true)]);
    assert!(sync.errors.len() == 1 && sync.errors[0].starts_with("Rent: "), "{:?}", sync.errors);
    // Said once: complete there already, there's nothing more to send.
    assert_eq!(sync.pushed_tasks.len(), 1);
}

/// Its days changed: Exchange makes a task of its own there and moves the series on. Both are
/// read, neither made here.
#[test]
fn a_repeating_tasks_days_changed_brings_what_the_server_made() {
    let (_server, c, day) = server(false);
    let t = rent(&c);
    let mut moved = StoredTask { was: Some(Box::new(t.task.clone())), dirty: true, changed: quatrelle_model::pim::tasks::CH_DUE, ..t };
    moved.task.due = Some(day + 1);
    let sync = read(&c, &holds(&moved));
    assert_eq!(sync.pushed_tasks[0].href, "task:T1");
    let mut now: Vec<_> = sync.tasks.unwrap().iter().map(|s| (s.task.due.unwrap(), s.task.rrule.is_some(), s.href == "task:T1")).collect();
    now.sort_unstable();
    assert_eq!(now, [(day + 1, false, false), (day + 7, true, true)]);
}

/// A server that takes a repeat and doesn't keep it: said, as it's made, changed or done.
#[test]
fn a_repeat_the_server_drops_is_said() {
    let (server, c, day) = server(true);
    let t = rent(&c);
    server.data.lock().unwrap().drops_repeats = true;
    let made = Task { uid: "n".into(), subject: "New".into(), due: Some(day), rrule: Some("FREQ=DAILY".into()), ..Default::default() };
    let mut changed = StoredTask { was: Some(Box::new(t.task.clone())), dirty: true, changed: CH_REPEAT, ..t.clone() };
    changed.task.rrule = Some("FREQ=DAILY".into());
    let mut done = ticked(&changed, day);
    done.changed |= CH_REPEAT;
    for s in [StoredTask { task: made, dirty: true, ..Default::default() }, changed, done] {
        let what = s.task.clone();
        let sync = crate::ews_pim::sync(&c, &holds(&s), 1_792_000_000).unwrap();
        assert!(sync.errors.iter().any(|e| e.starts_with(&what.subject) && e.contains("repeat")), "{what:?}: {:?}", sync.errors);
        assert_eq!(sync.pushed_tasks.len(), 1);
    }
}

/// One field changed here, another there: both stay, of a task that doesn't repeat too.
#[test]
fn a_field_changed_elsewhere_isnt_written_over() {
    let (server, c, _) = server(false);
    let plain = RENT.split("<t:Recurrence>").next().unwrap().to_string() + "<t:Status>NotStarted</t:Status></t:Task>";
    for x in [RENT, plain.as_str()] {
        server.data.lock().unwrap().pim[0].2 = parse(x).kids[0].clone();
        let mut t = rent(&c);
        t = StoredTask { was: Some(Box::new(t.task.clone())), dirty: true, changed: CH_SUBJECT, ..t };
        t.task.subject = "Rent, mine".into();
        let theirs = x.replace("<t:ReminderIsSet>", "<t:Body BodyType=\"Text\">Theirs</t:Body><t:Importance>High</t:Importance><t:ReminderIsSet>");
        server.data.lock().unwrap().pim[0].2 = parse(&theirs).kids[0].clone();
        read(&c, &holds(&t));
        let now = rent(&c).task;
        assert_eq!((now.subject.as_str(), now.notes.as_str(), now.importance), ("Rent, mine", "Theirs", 1));
    }
}

/// A step taken from under its task: Exchange keeps no such link, so nothing is sent. The task is read again
/// all the same: told as sent and named by no change, it left the list here until it next changed there.
#[test]
fn a_task_changed_only_in_what_the_server_doesnt_keep_stays() {
    let (server, c, _) = server(false);
    let plain = RENT.split("<t:Recurrence>").next().unwrap().to_string() + "<t:Status>NotStarted</t:Status></t:Task>";
    server.data.lock().unwrap().pim[0].2 = parse(&plain).kids[0].clone();
    let first = read(&c, &Pim::default());
    let t = first.tasks.unwrap().remove(0);
    let mut pim = holds(&StoredTask { was: Some(Box::new(t.task.clone())), dirty: true, changed: CH_PARENT, ..t });
    pim.tasks_state = first.tasks_state;
    let out = read(&c, &pim);
    assert_eq!(out.pushed_tasks.len(), 1);
    assert!(out.tasks.unwrap().iter().any(|s| s.href == "task:T1"));
}
