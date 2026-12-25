// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks that repeat, marked complete, skipped and stopped; the time one is due by; and tasks
//! with steps under them.

use quatrelle_model::pim::tasks::{TaskArrange, TaskView};
use quatrelle_model::pim::{StoredTask, Task};

use super::*;
use crate::TaskLine;

fn made(s: &mut Session, v: Value) -> String {
    uid_of(&s.run("task.create", &v).unwrap())
}

/// The tasks of that subject: the day due and whether each is done, the one to do first.
fn those(s: &Session, subject: &str) -> Vec<(Option<i64>, bool)> {
    let mut t: Vec<_> = s.tasks("", true).into_iter().filter(|t| t.task.subject == subject).map(|t| (t.task.due, t.task.is_complete())).collect();
    t.sort_by_key(|(due, done)| (*done, *due));
    t
}

#[test]
fn one_done_leaves_a_copy_and_goes_on_to_the_next() {
    let mut s = sample_session("task-repeats");
    let today = quatrelle_model::dates::today(&s.clock);
    let day = |n| quatrelle_model::dates::day_string(today + n);
    let uid = made(&mut s, json!({"subject": "Water", "due": day(-3), "repeat": "FREQ=WEEKLY;COUNT=3", "importance": "high"}));
    assert_eq!(those(&s, "Water"), [(Some(today - 3), false)]);
    let r = s.run("task.complete", &json!({"uid": uid})).unwrap();
    assert_eq!(r["next"].as_i64(), Some(today + 4));
    assert_eq!(those(&s, "Water"), [(Some(today + 4), false), (Some(today - 3), true)]);
    let copy = s.find_task(r["done"].as_str().unwrap()).unwrap().task;
    assert!(copy.rrule.is_none() && copy.importance == 1 && copy.completed == Some(today));
    // Ticked at 100 %, the same.
    s.run("task.update", &json!({"uid": uid, "percent": 100})).unwrap();
    assert_eq!(those(&s, "Water").len(), 3);
    // The third is the last: it stays, done.
    let r = s.run("task.complete", &json!({"uid": uid})).unwrap();
    assert!(r.get("next").is_none());
    assert_eq!(those(&s, "Water").iter().filter(|t| t.1).count(), 3);
    assert_eq!(those(&s, "Water").len(), 3);
    // Marked not complete again, then done once more: no other copy.
    s.run("task.complete", &json!({"uid": uid, "done": false})).unwrap();
    s.run("task.complete", &json!({"uid": uid})).unwrap();
    assert_eq!(those(&s, "Water").len(), 3);

    // Counted from the day it's done.
    let uid = made(&mut s, json!({"subject": "Filter", "due": day(-30), "repeat": "FREQ=DAILY;INTERVAL=10", "repeatFrom": "done"}));
    s.run("task.complete", &json!({"uid": uid})).unwrap();
    assert_eq!(those(&s, "Filter"), [(Some(today + 10), false), (Some(today - 30), true)]);
    // Skipped: no copy. Stopped: done like any other.
    s.run("task.skip", &json!({"uid": uid})).unwrap();
    assert_eq!(those(&s, "Filter").len(), 2);
    s.run("task.update", &json!({"uid": uid, "repeat": null})).unwrap();
    assert!(s.run("task.skip", &json!({"uid": uid})).is_err() && !s.task_can_skip(&uid));
    s.run("task.complete", &json!({"uid": uid})).unwrap();
    assert_eq!(those(&s, "Filter").iter().filter(|t| t.1).count(), 2);
    done(s);
}

#[test]
fn a_repeat_needs_a_rule_quatrelle_follows_and_a_day() {
    let mut s = sample_session("task-repeat-rules");
    let today = quatrelle_model::dates::today(&s.clock);
    for bad in [json!("FREQ=SECONDLY"), json!("every day"), json!(3), json!("X".repeat(9_000))] {
        assert!(s.run("task.create", &json!({"subject": "Bad", "repeat": bad})).is_err(), "{bad}");
    }
    let uid = made(&mut s, json!({"subject": "Undated", "repeat": "RRULE:FREQ=DAILY"}));
    assert_eq!(s.find_task(&uid).unwrap().task.due, Some(today));
    // A time due goes with its day.
    let uid = made(&mut s, json!({"subject": "Timed", "due": "2027-03-01T09:30"}));
    let t = s.find_task(&uid).unwrap().task;
    assert_eq!((t.due, t.due_time), (Some(days_from_civil(2027, 3, 1)), Some(570)));
    s.run("task.update", &json!({"uid": uid, "subject": "Timed still"})).unwrap();
    assert_eq!(s.find_task(&uid).unwrap().task.due_time, Some(570));
    s.run("task.update", &json!({"uid": uid, "due": null})).unwrap();
    assert_eq!(s.find_task(&uid).unwrap().task.due_time, None);
    done(s);
}

/// The list's rows, each with how deep it is.
fn rows(s: &Session, list: &str) -> Vec<(String, u8)> {
    let shown = s.todo_view(list, "", true, TaskView::SimpleList, TaskArrange::DueDate);
    let row = |l| if let TaskLine::Row(i, depth) = l { shown.get(i).map(|r| (r.subject().to_string(), depth)) } else { None };
    s.task_lines(list, &shown).into_iter().filter_map(row).collect()
}

#[test]
fn steps_show_under_their_task() {
    let mut s = sample_session("task-steps");
    let list = s.run("taskList.create", &json!({"account": "sample", "name": "Move"})).unwrap()["list"].as_str().unwrap().to_string();
    let house = made(&mut s, json!({"subject": "House", "list": list, "due": "2027-01-10"}));
    let boxes = made(&mut s, json!({"subject": "Boxes", "parent": house, "due": "2030-01-10"}));
    let tape = made(&mut s, json!({"subject": "Tape", "parent": boxes}));
    made(&mut s, json!({"subject": "Alone", "list": list, "due": "2027-01-11"}));
    let as_rows = |v: &[(&str, u8)]| v.iter().map(|(n, d)| (n.to_string(), *d)).collect::<Vec<_>>();
    assert_eq!(rows(&s, &list), as_rows(&[("House", 0), ("Boxes", 1), ("Tape", 2), ("Alone", 0)]));
    // Never a step of itself, of its own step, or of a task elsewhere.
    let elsewhere = made(&mut s, json!({"subject": "Elsewhere", "list": "sample"}));
    for parent in [&house, &tape, &elsewhere, &"nobody".to_string()] {
        assert!(s.run("task.update", &json!({"uid": house, "parent": parent})).is_err(), "{parent}");
    }
    // Done, a step leaves its task; the task done leaves its steps to do.
    s.run("task.complete", &json!({"uid": tape})).unwrap();
    assert_eq!(rows(&s, &list), as_rows(&[("House", 0), ("Boxes", 1), ("Alone", 0), ("Tape", 0)]));
    s.run("task.complete", &json!({"uid": tape, "done": false})).unwrap();
    // Moved with its steps; a step moved alone is a task like any other.
    s.run("task.move", &json!({"uid": house, "list": "sample"})).unwrap();
    assert_eq!(rows(&s, &list), as_rows(&[("Alone", 0)]));
    assert!(rows(&s, "sample").contains(&("Tape".to_string(), 2)));
    s.run("task.move", &json!({"uid": boxes, "list": list})).unwrap();
    assert_eq!(rows(&s, &list), as_rows(&[("Alone", 0), ("Boxes", 0), ("Tape", 1)]));
    s.run("task.delete", &json!({"uid": boxes})).unwrap();
    assert_eq!(rows(&s, &list), as_rows(&[("Alone", 0), ("Tape", 0)]), "a step whose task is gone stays");
    done(s);
}

/// What a server says of steps: loops, a chain of thousands, itself. Every task shows, once.
#[test]
fn hostile_steps_hide_nothing() {
    let mut s = sample_session("task-steps-hostile");
    let list = s.run("taskList.create", &json!({"account": "sample", "name": "Odd"})).unwrap()["list"].as_str().unwrap().to_string();
    let own = s.task_list(&list).and_then(|l| l.list).unwrap();
    let mut pairs: Vec<(String, String)> =
        [("a", "b"), ("b", "c"), ("c", "a"), ("d", "a"), ("e", "e"), ("f", "nobody")].map(|(a, b)| (a.into(), b.into())).into();
    pairs.push(("n0".into(), String::new()));
    pairs.extend((1..5_000).map(|n| (format!("n{n}"), format!("n{}", n - 1))));
    let n = pairs.len();
    for (uid, parent) in pairs {
        let task = Task { subject: uid.clone(), uid, parent, ..Default::default() };
        s.pim_mut("sample").tasks.push(StoredTask { task, list: own.clone(), ..Default::default() });
    }
    let began = std::time::Instant::now();
    let shown = rows(&s, &list);
    assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
    let mut names: Vec<&str> = shown.iter().map(|r| r.0.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!((shown.len(), names.len()), (n, n));
    assert!(shown.iter().all(|r| r.1 <= crate::STEP_DEPTH_MAX));
    s.run("task.move", &json!({"uid": "a", "list": "sample"})).unwrap();
    done(s);
}
