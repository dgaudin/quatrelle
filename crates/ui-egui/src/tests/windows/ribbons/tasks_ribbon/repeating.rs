// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks that repeat, their steps and a calendar server's lists, as the window shows them: in the
//! list, in the task's form and in its Recurrence dialog.

use quatrelle_engine::model::Event as Came;
use quatrelle_engine::model::pim::{DavSync, StoredTask, Task, TaskListInfo};

use super::*;
use crate::tests::pictures::raster::{Screen, save_under_each_other};

const HOME: &str = "https://cloud.studio.example/cal/";

/// The sample's window with an account on a calendar server beside it: its three lists, one read
/// alone, a task with steps, one late with a time, and one kept on this computer.
fn server(name: &str) -> (MailApp, std::path::PathBuf, egui::Context) {
    let (mut a, dir) = app(name);
    let s = &mut a.session;
    let id = s.run("account.add", &json!({"email": "zoe@studio.example", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.run("task.create", &json!({"account": id, "subject": "Call the framer"})).unwrap();
    let today = quatrelle_engine::model::dates::today(&s.clock);
    let list = |name: &str, color, read_only| TaskListInfo {
        id: format!("{HOME}{}/", name.to_lowercase()),
        name: name.into(),
        color: Some(color),
        read_only,
        ..Default::default()
    };
    let task = |uid: &str, subject: &str, parent: &str, due: Option<i64>| Task {
        uid: uid.into(),
        subject: subject.into(),
        parent: parent.into(),
        due,
        ..Default::default()
    };
    let tasks = vec![
        Task { rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()), due_time: Some(17 * 60 + 30), ..task("plants", "Water the plants", "", Some(today - 1)) },
        Task { rrule: Some("FREQ=MONTHLY;INTERVAL=3".into()), after_done: true, ..task("filter", "Change the filter", "", Some(today + 1)) },
        task("move", "Prepare the exhibition with the longest name anyone gave to an exhibition", "", Some(today + 1)),
        task("boxes", "Order the boxes", "move", Some(today + 1)),
        task("labels", "Print the labels", "boxes", None),
    ];
    let stored = |task: Task| {
        let list = format!("{HOME}chores/");
        StoredTask { href: format!("{list}{}.ics", task.uid), etag: "1".into(), list, task, ..Default::default() }
    };
    let sync = DavSync {
        caldav_home: Some(HOME.into()),
        checked: NOW,
        homes_checked: true,
        task_lists: Some(vec![list("Chores", 0x2a_7d4f, false), list("Studio", 0xc0_5621, false), list("Team", 0x6b_46c1, true)]),
        tasks: Some(tasks.into_iter().map(stored).collect()),
        ..Default::default()
    };
    s.apply(Came::DavSynced { account: id.clone(), sync: Box::new(sync) });
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tasks.list = format!("{id}|list:{HOME}chores/");
    (a, dir, egui::Context::default())
}

fn left_of(shapes: &[egui::Shape], text: &str) -> f32 {
    shapes
        .iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos.x),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{text} is drawn"))
}

#[test]
fn a_servers_lists_steps_and_repeats_are_shown() {
    let (mut a, dir, ctx) = server("tasks-server-lists");
    let drawn = texts(&ctx, &mut a);
    for text in ["Chores", "Studio", "Team", "zoe@studio.example, on this computer"] {
        assert!(has(&drawn, text), "{text}: {drawn:?}");
    }
    assert!(drawn.iter().any(|t| t.ends_with(" 17:30")), "the time it's due by: {drawn:?}");
    // A step a little further in than its task, its own step further still.
    let shapes = frame_shapes(&ctx, &mut a, vec![], size());
    let (boxes, labels) = (left_of(&shapes, "Order the boxes"), left_of(&shapes, "Print the labels"));
    assert!(left_of(&shapes, "Water the plants") < boxes && boxes < labels);
    // The form: how it repeats in words, and the task it's a step of.
    a.ui.tasks.selected = Some("filter".into());
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "Again 3 months after it's done") && has(&drawn, "Skip occurrence"), "{drawn:?}");
    a.ui.tasks.selected = Some("labels".into());
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "Doesn't repeat") && has(&drawn, "Step of") && !has(&drawn, "Skip occurrence"), "{drawn:?}");
    assert_eq!(drawn.iter().filter(|t| *t == "Order the boxes").count(), 2, "in the list, and as what it's a step of");
    let _ = std::fs::remove_dir_all(dir);
}

/// The dialog: opened from the form, a repeat counted from the day it was done, then taken off.
#[test]
fn a_repeat_is_set_in_its_dialog() {
    let (mut a, dir, ctx) = server("tasks-repeat-dialog");
    a.ui.tasks.selected = Some("labels".into());
    let task = |a: &MailApp| a.session.task_ref("labels").unwrap().task.clone();
    for label in ["Doesn't repeat", "Count from the day it was done", "Monthly", "OK"] {
        click(&ctx, &mut a, label);
    }
    assert_eq!((task(&a).rrule.as_deref(), task(&a).after_done), (Some("FREQ=MONTHLY;INTERVAL=1"), true));
    assert!(has(&texts(&ctx, &mut a), "Again a month after it's done"));
    click(&ctx, &mut a, "Again a month after it's done");
    click(&ctx, &mut a, "Remove Recurrence");
    assert_eq!(task(&a).rrule, None);
    // One on a day its rule doesn't fall on goes on to the first it does.
    a.session.run("task.update", &json!({"uid": "labels", "due": "2026-10-28T09:15"})).unwrap();
    a.session.run("task.update", &json!({"uid": "labels", "repeat": "FREQ=WEEKLY;BYDAY=FR"})).unwrap();
    click(&ctx, &mut a, "Every week on Friday");
    click(&ctx, &mut a, "OK");
    let t = task(&a);
    assert_eq!((t.due, t.due_time), (Some(quatrelle_engine::model::dates::days_from_civil(2026, 10, 30)), Some(9 * 60 + 15)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_screen_reader_is_told_of_every_row() {
    let (mut a, dir, ctx) = server("tasks-spoken");
    ctx.enable_accesskit();
    a.ui.tasks.selected = Some("filter".into());
    for view in ["simple", "detailed"] {
        let list = a.ui.tasks.list.clone();
        a.run("task.view", json!({"list": list, "view": view}));
        for _ in 0..3 {
            frame(&ctx, &mut a, vec![]);
        }
        let unnamed = crate::tests::access::unnamed(&ctx, &mut a);
        assert!(unnamed.is_empty(), "{view}: {unnamed:?}");
    }
    let row = |uid: &str| {
        let today = quatrelle_engine::model::dates::today(&a.session.clock);
        crate::tasks::spoken(&a.session, &a.session.find_todo(uid, true).unwrap(), today)
    };
    let plants = row("plants");
    assert!(plants.starts_with("Water the plants, Overdue: due ") && plants.contains(" 17:30, Every week on Monday"), "{plants}");
    assert!(row("labels").ends_with("Step of Order the boxes"));
    let _ = std::fs::remove_dir_all(dir);
}

/// The list and the form, light and dark, right to left, and in a narrow window, with the dialog:
/// saved to look at, in the folder `QUATRELLE_TASKS_LOOK`.
#[test]
#[ignore = "writes pictures to look at"]
fn save_them_to_look_at() {
    let Some(folder) = std::env::var_os("QUATRELLE_TASKS_LOOK").map(std::path::PathBuf::from) else { return };
    for (name, dark, language, (w, h), dialog, view) in [
        ("light", false, "en", (1280.0, 760.0), false, "simple"),
        ("dark", true, "fr", (1280.0, 760.0), true, "simple"),
        ("rtl", false, "he", (1280.0, 760.0), false, "simple"),
        ("narrow", false, "fr", (820.0, 640.0), false, "simple"),
        ("detailed", false, "en", (1500.0, 640.0), false, "detailed"),
    ] {
        let (mut a, dir, ctx) = server("tasks-look");
        a.ui.dark = Some(dark);
        a.ui.language = language.into();
        a.ui.tasks.selected = Some("filter".into());
        let list = a.ui.tasks.list.clone();
        a.run("task.view", json!({"list": list, "view": view}));
        let mut screen = Screen::new(egui::vec2(w, h), 1.0);
        for _ in 0..6 {
            screen.frame(&ctx, |ui| a.ui(ui));
        }
        if dialog {
            a.ui.tasks.open_repeat(&a.session, &ctx);
            for _ in 0..3 {
                screen.frame(&ctx, |ui| a.ui(ui));
            }
        }
        let out = screen.frame(&ctx, |ui| a.ui(ui));
        let whole = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
        save_under_each_other(&[screen.pixels(&ctx, out, whole)], &folder.join(format!("{name}.png")));
        crate::i18n::set_current(crate::i18n::Lang::EN);
        let _ = std::fs::remove_dir_all(dir);
    }
}
