// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! UI tests: Tasks' ribbon. Home: a task followed up, marked private and important, categorized,
//! moved and deleted (always asked first); a flagged message answered, met about and taken off
//! the list; Folder: a task list made, renamed and deleted (always asked first); View: the list
//! arranged, the other way round, its groups folded; each tab fitting a narrow window.

use quatrelle_engine::TodoRef;

use super::main_ribbon::{click, size, texts};
use super::*;
use crate::RibbonTab;

mod repeating;

/// The sample's Tasks shown, on `tab`, its own list, a task in it picked.
fn tasks(name: &str, tab: RibbonTab) -> (MailApp, std::path::PathBuf, egui::Context, String) {
    let (mut a, dir) = app(name);
    let ctx = egui::Context::default();
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tab = tab;
    let uid = a.session.run("task.create", &json!({"subject": "Order the posters", "list": "sample"})).unwrap()["uid"].as_str().unwrap().to_string();
    a.ui.tasks.list = "sample".into();
    a.ui.tasks.selected = Some(uid.clone());
    (a, dir, ctx, uid)
}

/// A click on the ribbon's own `label` (not the same words drawn in the list or the task's form
/// beside it).
fn click_ribbon(ctx: &egui::Context, a: &mut MailApp, label: &str) {
    for _ in 0..4 {
        frame_sized(ctx, a, vec![], size());
    }
    let ribbon = a.ui.ribbon_rect.unwrap_or(egui::Rect::EVERYTHING);
    let at = frame_shapes(ctx, a, vec![], size())
        .into_iter()
        .find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == label && ribbon.contains(t.pos + t.galley.rect.center().to_vec2()) => {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label} is on the ribbon"));
    click_at(ctx, a, at, 1, size());
}

fn has(drawn: &[String], text: &str) -> bool {
    drawn.iter().any(|t| t == text)
}

/// For the tour: Tasks under each arrangement and with a group folded, and the dialogs of a
/// task list (new, rename, delete), of a task deleted and of its Custom follow-up, each drawn
/// once; back as before.
pub(in crate::tests) fn tour(a: &mut MailApp, ctx: &egui::Context) {
    let (module, tab, list, folded) = (a.session.module, a.ui.tab, a.ui.tasks.list.clone(), a.session.prefs.task_folded.clone());
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tasks.list = "todo".into();
    for arrange in ["categories", "start", "folder", "type", "importance", "due"] {
        a.run("task.view", json!({"list": "todo", "arrange": arrange}));
        frame(ctx, a, vec![]);
    }
    let _ = a.session.run("task.foldGroup", &json!({"list": "todo", "group": "no date", "folded": true}));
    frame(ctx, a, vec![]);
    let made = a.session.run("taskList.create", &json!({"account": "sample", "name": "Tour list"})).ok();
    let list_id = made.as_ref().and_then(|v| v["list"].as_str()).map(str::to_string);
    if let Some(l) = list_id.as_deref().and_then(|id| a.session.task_list(id)) {
        let task = a.session.tasks("", true).into_iter().next();
        let mut dialogs = vec![Dialog::new_task_list("sample"), Dialog::rename_task_list(&l), Dialog::delete_task_list(&a.session, &l)];
        if let Some(t) = task {
            dialogs.push(Dialog::ConfirmDeleteTask { uid: t.task.uid.clone(), subject: t.task.subject.clone() });
            dialogs.push(Dialog::FollowUp(Box::new(crate::dialogs::FollowUpForm::of_task(&a.session, &t.task.uid))));
        }
        for d in dialogs {
            a.ui.dialog = Some(d);
            frame(ctx, a, vec![]);
        }
        a.ui.dialog = None;
        let _ = a.session.run("taskList.delete", &json!({"list": l.id}));
    }
    (a.ui.tasks.list, a.session.prefs.task_folded, a.ui.tab) = (list, folded, tab);
    a.session.module = module;
}

/// Home: its groups and buttons; a task followed up for tomorrow (its due day and its start),
/// made private and important, categorized, moved to another list, deleted once asked; Respond
/// left to flagged messages.
#[test]
fn tasks_home_tab_acts_on_the_task_picked() {
    let (mut a, dir, ctx, uid) = tasks("ribbon-tasks-home", RibbonTab::Home);
    let drawn = texts(&ctx, &mut a);
    for shown in [
        "New task",
        "New email",
        "Delete",
        "Reply",
        "Reply all",
        "Forward",
        "Meeting",
        "Mark Complete",
        "Remove from List",
        "Follow up",
        "Simple List",
        "Move",
        "Categorize",
        "Private",
        "High Importance",
        "Low Importance",
        "Search people",
        "Respond",
        "Manage Task",
        "Follow up",
        "Current View",
        "Actions",
        "Tags",
        "Find",
    ] {
        assert!(has(&drawn, shown), "{shown} is on Home: {drawn:?}");
    }
    // The views' gallery, folded into its button: the view in place named on it.
    click_ribbon(&ctx, &mut a, "Simple List");
    click(&ctx, &mut a, "Detailed");
    assert_eq!(a.session.task_view("sample").0, quatrelle_engine::model::pim::tasks::TaskView::Detailed);
    assert!(has(&texts(&ctx, &mut a), "Detailed"), "named on the button");
    a.run("task.view", json!({"list": "sample", "view": "simple"}));
    let today = quatrelle_engine::model::dates::today(&a.session.clock);
    click_ribbon(&ctx, &mut a, "Follow up");
    click(&ctx, &mut a, "Tomorrow");
    let t = a.session.find_task(&uid).map(|r| r.task).unwrap();
    assert_eq!((t.start, t.due), (Some(today + 1), Some(today + 1)), "due tomorrow, starting then");
    click_ribbon(&ctx, &mut a, "Follow up");
    click(&ctx, &mut a, "No date");
    assert_eq!(a.session.find_task(&uid).map(|r| (r.task.start, r.task.due)), Some((None, None)));
    click_ribbon(&ctx, &mut a, "Follow up");
    click(&ctx, &mut a, "Custom…");
    assert!(matches!(&a.ui.dialog, Some(Dialog::FollowUp(f)) if f.task.as_deref() == Some(uid.as_str())));
    a.ui.dialog = None;
    click_ribbon(&ctx, &mut a, "Private");
    click_ribbon(&ctx, &mut a, "High Importance");
    let t = a.session.find_task(&uid).map(|r| r.task).unwrap();
    assert!(t.private && t.importance == 1);
    let category = a.session.prefs.categories.first().map(|c| c.name.clone()).unwrap();
    click_ribbon(&ctx, &mut a, "Categorize");
    click(&ctx, &mut a, &category);
    assert!(a.session.find_task(&uid).is_some_and(|r| r.task.categories.contains(&category)));
    // A task's buttons only: Reply asks nothing of a task.
    click_ribbon(&ctx, &mut a, "Reply");
    assert!(a.session.all_composes().next().is_none() && a.session.module == quatrelle_engine::Module::Tasks, "nothing to answer");
    // Moved to a list made here.
    a.run("taskList.create", json!({"account": "sample", "name": "Studio"}));
    click_ribbon(&ctx, &mut a, "Move");
    click(&ctx, &mut a, "Studio");
    let studio = a.session.pim["sample"].task_lists.iter().find(|l| l.name == "Studio").map(|l| l.id.clone()).unwrap();
    assert_eq!(a.session.find_task(&uid).map(|r| r.list), Some(studio.clone()));
    // Deleted only once asked.
    a.ui.tasks.list = format!("sample|list:{studio}");
    a.ui.tasks.selected = Some(uid.clone());
    click_ribbon(&ctx, &mut a, "Delete");
    assert!(matches!(&a.ui.dialog, Some(d @ Dialog::ConfirmDeleteTask { uid: u, .. }) if d.is_alert() && *u == uid));
    assert!(a.session.find_task(&uid).is_some(), "not yet");
    click(&ctx, &mut a, "Delete");
    assert!(a.session.find_task(&uid).is_none(), "deleted once asked");
    let _ = std::fs::remove_dir_all(dir);
}

/// A flagged message picked in the To-Do List: Reply answers it (in Mail, as Mail does), Meeting
/// invites those it went to, Follow up moves its flag, Remove from List takes the flag off.
#[test]
fn tasks_home_tab_answers_a_flagged_message() {
    let (mut a, dir, ctx, _) = tasks("ribbon-tasks-mail", RibbonTab::Home);
    a.run("view.module", json!({"name": "mail"}));
    frame(&ctx, &mut a, vec![]);
    let m = (*a.session.list[1]).clone();
    a.run("list.select", json!({"key": m.key.to_id()}));
    a.run("mail.flag", json!({"due": "today"}));
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tasks.list = "todo".into();
    a.ui.tasks.selected = Some(m.key.to_id());
    assert!(matches!(crate::tasks::picked(&a.session, &mut a.ui), Some(TodoRef::Mail(_))));
    let today = quatrelle_engine::model::dates::today(&a.session.clock);
    click_ribbon(&ctx, &mut a, "Follow up");
    click(&ctx, &mut a, "Tomorrow");
    let due = a.session.todo("", false).into_iter().find(|r| r.uid() == m.key.to_id()).and_then(|r| r.due());
    assert_eq!(due, Some(today + 1), "its flag moved");
    click_ribbon(&ctx, &mut a, "Meeting");
    let guests = match a.ui.dialog.take() {
        Some(Dialog::Event(f)) => Some((f.summary.clone(), f.guests.clone())),
        _ => a.ui.event_windows.pop().map(|(_, f)| (f.summary.clone(), f.guests.clone())),
    };
    assert!(guests.as_ref().is_some_and(|(s, g)| *s == m.subject && g.contains(&m.from.email)), "{guests:?}");
    a.run("view.module", json!({"name": "tasks"}));
    click_ribbon(&ctx, &mut a, "Reply");
    assert_eq!(a.session.module, quatrelle_engine::Module::Mail, "answered in Mail");
    let answered = a.session.all_composes().any(|c| c.source.as_ref() == Some(&m.key));
    assert!(answered, "a reply to the flagged message");
    a.run("compose.close", json!({"save": false}));
    a.run("view.module", json!({"name": "tasks"}));
    a.ui.tasks.selected = Some(m.key.to_id());
    click_ribbon(&ctx, &mut a, "Remove from List");
    assert!(a.session.todo("", true).iter().all(|r| r.uid() != m.key.to_id()), "its flag taken off");
    assert!(a.session.message_by_id(&m.key.to_id()).is_some(), "the message stays");
    let _ = std::fs::remove_dir_all(dir);
}

/// Folder: a task list made (its name asked), renamed, deleted after the question saying what
/// goes with it; the account's own list never offered; someone else's tasks greyed.
#[test]
fn tasks_folder_tab_makes_renames_and_deletes_lists() {
    let (mut a, dir, ctx, uid) = tasks("ribbon-tasks-folder", RibbonTab::Folder);
    let drawn = texts(&ctx, &mut a);
    for shown in ["New task list", "Rename task list", "Delete task list", "Task list", "Open shared tasks", "Task lists", "Share"] {
        assert!(has(&drawn, shown), "{shown} is on Folder: {drawn:?}");
    }
    click_ribbon(&ctx, &mut a, "New task list");
    assert!(matches!(&a.ui.dialog, Some(Dialog::TaskListChange(f)) if f.ask == crate::pim_dialogs::TaskListAsk::New && f.account == "sample"));
    if let Some(Dialog::TaskListChange(f)) = &mut a.ui.dialog {
        f.name = "Errands".into();
    }
    click(&ctx, &mut a, "Create");
    assert!(a.ui.dialog.is_none(), "done, closed");
    let list = a.session.task_lists().into_iter().find(|l| l.name == "Errands").map(|l| l.id).expect("made");
    a.run("task.move", json!({"uid": uid, "list": list}));
    click_ribbon(&ctx, &mut a, "Rename task list");
    click(&ctx, &mut a, "Errands");
    assert!(matches!(&a.ui.dialog, Some(Dialog::TaskListChange(f)) if f.name == "Errands"));
    if let Some(Dialog::TaskListChange(f)) = &mut a.ui.dialog {
        f.name = "Shopping".into();
    }
    click(&ctx, &mut a, "Rename");
    assert_eq!(a.session.task_list(&list).map(|l| l.name), Some("Shopping".into()));
    click_ribbon(&ctx, &mut a, "Delete task list");
    click(&ctx, &mut a, "Shopping");
    assert!(
        matches!(&a.ui.dialog, Some(d @ Dialog::TaskListChange(f)) if d.is_alert() && matches!(f.ask, crate::pim_dialogs::TaskListAsk::Delete { tasks: 1, .. }))
    );
    assert!(a.session.task_list(&list).is_some(), "not yet");
    click(&ctx, &mut a, "Delete");
    assert!(a.session.task_list(&list).is_none() && a.session.find_task(&uid).is_none(), "gone with its task");
    // The account's own list is never offered.
    assert!(a.session.task_list_change("sample").is_err());
    let _ = std::fs::remove_dir_all(dir);
}

/// View: an arrangement picked (kept for the list), Reverse sort, and Expand/Collapse folding
/// every group then opening them again.
#[test]
fn tasks_view_tab_arranges_reverses_and_folds() {
    let (mut a, dir, ctx, _) = tasks("ribbon-tasks-view", RibbonTab::View);
    a.run("task.create", json!({"subject": "Book the hall", "list": "sample", "importance": "high"}));
    let drawn = texts(&ctx, &mut a);
    for shown in
        ["Categories", "Start date", "Due date", "Folder", "Type", "Importance", "Reverse sort", "Expand/Collapse", "Arrangement", "Close all items"]
    {
        assert!(has(&drawn, shown), "{shown} is on View: {drawn:?}");
    }
    click_ribbon(&ctx, &mut a, "Importance");
    assert_eq!(a.session.task_view("sample").1, quatrelle_engine::model::pim::tasks::TaskArrange::Importance);
    click_ribbon(&ctx, &mut a, "Reverse sort");
    assert!(a.session.task_reversed("sample"));
    click_ribbon(&ctx, &mut a, "Expand/Collapse");
    click(&ctx, &mut a, "Collapse every group");
    assert!(!a.session.prefs.task_folded.is_empty(), "kept for the arrangement");
    assert!(!has(&texts(&ctx, &mut a), "Book the hall"), "folded away");
    click_ribbon(&ctx, &mut a, "Expand/Collapse");
    click(&ctx, &mut a, "Expand every group");
    assert!(a.session.prefs.task_folded.is_empty());
    assert!(has(&texts(&ctx, &mut a), "Book the hall"), "back");
    let _ = std::fs::remove_dir_all(dir);
}

/// Each of Tasks' tabs fits a window 1320 and 1100 points wide, its last groups drawn compact.
#[test]
fn the_tasks_tabs_fit_a_narrow_window() {
    let (mut a, dir, ctx, _) = tasks("ribbon-tasks-fit", RibbonTab::Home);
    for tab in [RibbonTab::Home, RibbonTab::Folder, RibbonTab::View] {
        a.ui.tab = tab;
        for width in [1320.0, 1100.0] {
            for _ in 0..3 {
                frame_sized(&ctx, &mut a, vec![], egui::vec2(width, 800.0));
            }
            let f = crate::RibbonGroups::of(&a.ui, quatrelle_engine::Module::Tasks, tab).cloned().unwrap_or_default();
            assert!(f.overflow <= 0.5, "{tab:?} at {width} px: {} px past the window", f.overflow);
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// The list drawn under the headings the engine gives it: arranged by categories, a task in
/// two is drawn under both; a click on a heading folds it away, kept with the settings, and
/// brings it back. The task made from a message has Open the message in its form, which opens
/// the message in a window of its own.
#[test]
fn the_task_list_is_drawn_under_its_headings() {
    let (mut a, dir, ctx, _) = tasks("tasks-lines-ui", RibbonTab::Home);
    a.run("task.create", json!({"subject": "Frame the prints", "list": "sample", "categories": "Gallery, Work"}));
    a.run("task.view", json!({"list": "sample", "view": "simple", "arrange": "categories"}));
    let drawn = texts(&ctx, &mut a);
    assert_eq!(drawn.iter().filter(|t| *t == "Frame the prints").count(), 2, "under both: {drawn:?}");
    assert!(has(&drawn, "Gallery  1") && has(&drawn, "Work  2") && drawn.iter().any(|t| t.starts_with("No category  ")), "{drawn:?}");
    click(&ctx, &mut a, "Gallery  1");
    assert_eq!(a.session.prefs.task_folded.len(), 1, "kept with the settings");
    assert_eq!(texts(&ctx, &mut a).iter().filter(|t| *t == "Frame the prints").count(), 1, "folded away under Gallery");
    click(&ctx, &mut a, "Gallery  1");
    assert!(a.session.prefs.task_folded.is_empty());

    a.ui.tasks.selected = Some("task-proof@sample.quatrelle".into());
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "Open the message"), "in its form: {drawn:?}");
    click(&ctx, &mut a, "Open the message");
    assert_eq!(a.session.windows.len(), 1, "the print shop's message, in its own window");
    let _ = std::fs::remove_dir_all(dir);
}

/// New Task by its key, or by Ctrl+N, while a task is written on beside the list: what's typed there
/// is saved first, a new task's own subject too. Changed elsewhere in the same text meanwhile, the
/// form stays, and says so.
#[test]
fn a_new_task_by_its_key_keeps_whats_typed() {
    let (mut a, dir, ctx, uid) = tasks("tasks-new-keeps", RibbonTab::Home);
    let new_task = || vec![key(Key::K, Modifiers::COMMAND | Modifiers::SHIFT)];
    let write_notes = |a: &mut MailApp, text: &str| {
        for _ in 0..3 {
            frame_sized(&ctx, a, vec![], size());
        }
        // The notes' box, beside the list (the rail has a name like its own).
        let boxes = frame_shapes(&ctx, a, vec![], size()).into_iter().filter_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == "Notes" => Some(t.pos + t.galley.rect.center().to_vec2()),
            _ => None,
        });
        let at = boxes.max_by(|a, b| a.x.total_cmp(&b.x)).expect("the notes' box");
        click_at(&ctx, a, at, 1, size());
        frame_sized(&ctx, a, vec![Event::Text(text.into())], size());
    };
    let notes = |a: &MailApp, uid: &str| a.session.task_ref(uid).unwrap().task.notes.clone();
    write_notes(&mut a, "Glossy paper");
    assert_eq!(notes(&a, &uid), "", "still being typed");
    frame_sized(&ctx, &mut a, new_task(), size());
    assert_eq!((notes(&a, &uid).as_str(), a.ui.tasks.draft.as_deref()), ("Glossy paper", Some("")));
    for n in 0..2 {
        frame_sized(&ctx, &mut a, vec![], size());
        frame_sized(&ctx, &mut a, vec![Event::Text(format!("Hang them {n}"))], size());
        let again = if n == 0 { new_task() } else { vec![key(Key::N, Modifiers::COMMAND)] };
        frame_sized(&ctx, &mut a, again, size());
        assert!(a.session.tasks("", true).iter().any(|t| t.task.subject == format!("Hang them {n}")), "made");
        assert_eq!(a.ui.tasks.draft.as_deref(), Some(""), "and another begins");
    }
    frame_sized(&ctx, &mut a, vec![key(Key::Escape, Modifiers::NONE)], size());
    let other = a.session.run("task.create", &json!({"subject": "Buy frames", "list": "sample"})).unwrap()["uid"].as_str().unwrap().to_string();
    a.ui.tasks.selected = Some(other.clone());
    write_notes(&mut a, "Black ones");
    a.session.run("task.update", &json!({"uid": other, "notes": "White ones"})).unwrap();
    frame_sized(&ctx, &mut a, new_task(), size());
    assert!(a.ui.tasks.draft.is_none() && a.ui.tasks.selected.as_ref() == Some(&other), "the form stays");
    let drawn = texts(&ctx, &mut a);
    assert!(has(&drawn, "Black ones") && drawn.iter().any(|t| t.starts_with("It was changed since you opened it")), "{drawn:?}");
    assert_eq!(notes(&a, &other), "White ones");
    let _ = std::fs::remove_dir_all(dir);
}
