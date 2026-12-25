// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the Tasks list under headings as it's arranged, the done ones last, headings
//! folded and kept so; and the message a task was made from, found again on this computer only.

use crate::{CATEGORY_HEADINGS_MAX, TASK_FOLDS_MAX, TASK_MESSAGE_GONE, TaskHeading, TaskLine};

use super::*;

/// The lines of the To-Do List as `task.lines` says them: a heading as `# text (count)`, with
/// `+` when folded; a row as its subject.
fn lines(s: &mut Session, list: &str) -> Vec<String> {
    let r = s.run("task.lines", &json!({"list": list, "completed": true})).unwrap();
    r["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| match l.get("heading") {
            Some(h) => format!("# {} ({}){}", h.as_str().unwrap(), l["count"], if l["folded"] == json!(true) { " +" } else { "" }),
            None => l["subject"].as_str().unwrap().to_string(),
        })
        .collect()
}

/// Every heading is followed by as many rows as it says, unless folded (none).
fn counts_agree(ls: &[TaskLine]) -> bool {
    let mut i = 0;
    while let Some(l) = ls.get(i) {
        if let TaskLine::Heading { count, folded, .. } = l {
            let rows = ls.iter().skip(i + 1).take_while(|l| matches!(l, TaskLine::Row(..))).count();
            if rows != if *folded { 0 } else { *count } {
                return false;
            }
        }
        i += 1;
    }
    true
}

fn headings(s: &mut Session, list: &str) -> Vec<String> {
    lines(s, list).into_iter().filter(|l| l.starts_with("# ")).collect()
}

/// By due date (the To-Do List's arrangement unless picked), the sample's tasks are under
/// Overdue, Today, This Week…, No Date, the done one last under Completed; Reverse Sort turns
/// the headings round, Completed staying last; by start date there are no headings but
/// Completed.
#[test]
fn tasks_are_listed_under_when_they_are_due_the_done_ones_last() {
    let mut s = sample_session("task-lines-due");
    s.run("task.view", &json!({"list": "todo", "view": "simple", "arrange": "due"})).unwrap();
    let ls = lines(&mut s, "todo");
    let at = |what: &str| ls.iter().position(|l| l.starts_with(what)).unwrap_or_else(|| panic!("{what} in {ls:?}"));
    assert!(at("# Overdue") < at("Approve the poster proof"), "{ls:?}");
    assert!(at("# Today") < at("Send the budget to Zoe") && at("Approve the poster proof") < at("# Today"), "{ls:?}");
    assert!(at("# No Date") < at("Fox turnarounds: side view"), "{ls:?}");
    assert_eq!(ls.iter().rfind(|l| l.starts_with("# ")).map(String::as_str), Some("# Completed (1)"), "{ls:?}");
    assert_eq!(ls.last().map(String::as_str), Some("Pay the print shop"), "{ls:?}");
    let (view, arrange) = s.task_view("todo");
    let rows = s.todo_view("todo", "", true, view, arrange);
    assert!(counts_agree(&s.task_lines("todo", &rows)));

    s.run("task.view", &json!({"list": "todo", "reverse": true})).unwrap();
    let hs = headings(&mut s, "todo");
    assert!(hs.first().is_some_and(|h| h.starts_with("# No Date")), "{hs:?}");
    assert_eq!(hs.last().map(String::as_str), Some("# Completed (1)"), "{hs:?}");

    s.run("task.view", &json!({"list": "todo", "arrange": "start"})).unwrap();
    assert_eq!(headings(&mut s, "todo"), ["# Completed (1)"]);
    done(s);
}

/// By categories a task in two is under both (twice, as Outlook lists it), one with none under
/// No category; by importance High comes first, Low last; by type the tasks apart from the
/// flagged messages.
#[test]
fn a_task_in_two_categories_is_under_both() {
    let mut s = sample_session("task-lines-categories");
    s.run("task.create", &json!({"subject": "Frame the prints", "categories": "Gallery, Work", "importance": "low"})).unwrap();
    s.run("task.view", &json!({"list": "todo", "view": "simple", "arrange": "categories"})).unwrap();
    let ls = lines(&mut s, "todo");
    assert_eq!(ls.iter().filter(|l| *l == "Frame the prints").count(), 2, "{ls:?}");
    let gallery = ls.iter().position(|l| l.starts_with("# Gallery (1)")).unwrap_or_else(|| panic!("{ls:?}"));
    let work = ls.iter().position(|l| l.starts_with("# Work (")).unwrap_or_else(|| panic!("{ls:?}"));
    assert!(gallery < work, "by name: {ls:?}");
    assert_eq!(ls.get(gallery + 1).map(String::as_str), Some("Frame the prints"));
    assert!(ls.iter().any(|l| l.starts_with("# No category")), "{ls:?}");

    s.run("task.view", &json!({"list": "todo", "arrange": "importance"})).unwrap();
    let hs = headings(&mut s, "todo");
    let at = |h: &str| hs.iter().position(|x| x.starts_with(h)).unwrap_or_else(|| panic!("{h} in {hs:?}"));
    assert!(at("# High Importance") < at("# Normal") && at("# Normal") < at("# Low Importance"), "{hs:?}");
    // Prioritized is by importance, whatever was picked.
    s.run("task.view", &json!({"list": "todo", "view": "prioritized", "arrange": "due"})).unwrap();
    assert!(headings(&mut s, "todo").first().is_some_and(|h| h.starts_with("# High Importance")));
    s.run("task.view", &json!({"list": "todo", "view": "simple", "arrange": "type"})).unwrap();
    assert!(headings(&mut s, "todo").first().is_some_and(|h| h.starts_with("# Tasks")));
    done(s);
}

/// A heading folded away leaves its rows out and says how many it holds; it's kept for its
/// arrangement (another shows its rows) and written with the settings; Collapse all and Expand
/// all do every heading; a heading the list hasn't is refused, junk too.
#[test]
fn a_folded_heading_stays_folded_for_its_arrangement() {
    let mut s = sample_session("task-lines-fold");
    s.run("task.view", &json!({"list": "todo", "view": "simple", "arrange": "due"})).unwrap();
    let r = s.run("task.foldGroup", &json!({"list": "todo", "group": "overdue"})).unwrap();
    assert_eq!(r["folded"], json!(true));
    let ls = lines(&mut s, "todo");
    assert!(ls.iter().any(|l| l.starts_with("# Overdue (") && l.ends_with(" +")), "{ls:?}");
    assert!(!ls.iter().any(|l| l == "Approve the poster proof"), "folded away: {ls:?}");
    // Kept with the settings, as the next run reads them.
    let saved = serde_json::to_value(&s.prefs).unwrap();
    let read: crate::Prefs = serde_json::from_value(saved).unwrap();
    assert_eq!(read.task_folded, s.prefs.task_folded);
    // Another arrangement has its own.
    s.run("task.view", &json!({"list": "todo", "arrange": "importance"})).unwrap();
    assert!(lines(&mut s, "todo").iter().any(|l| l == "Approve the poster proof"));
    s.run("task.view", &json!({"list": "todo", "arrange": "due"})).unwrap();
    s.run("task.foldGroup", &json!({"list": "todo", "group": "overdue", "folded": false})).unwrap();
    assert!(lines(&mut s, "todo").iter().any(|l| l == "Approve the poster proof"));

    s.run("task.foldAll", &json!({"list": "todo"})).unwrap();
    assert!(lines(&mut s, "todo").iter().all(|l| l.starts_with("# ") && l.ends_with(" +")));
    s.run("task.foldAll", &json!({"list": "todo", "folded": false})).unwrap();
    assert!(s.prefs.task_folded.is_empty());

    for bad in
        [json!({"group": "nowhere"}), json!({"group": 7}), json!({"group": "overdue", "folded": "yes"}), json!({"list": "x", "group": "today"})]
    {
        assert!(s.run("task.foldGroup", &bad).is_err(), "{bad}");
    }
    assert!(s.prefs.task_folded.is_empty());
    // A damaged or hostile settings file keeps so many folded headings.
    let many: Vec<String> = (0..10_000).map(|i| format!("due\u{1}g{i}")).collect();
    let read: crate::Prefs = serde_json::from_value(json!({"taskFolded": many})).unwrap();
    assert!(read.task_folded.len() <= TASK_FOLDS_MAX);
    done(s);
}

/// Categories come from the server: a row goes under twenty at most, a list has so many
/// category headings (the rest under Other categories), and a heading's text is cut short and
/// rid of control characters.
#[test]
fn category_headings_are_bounded() {
    let mut s = sample_session("task-lines-bounds");
    let account = s.accounts[0].config.id.clone();
    let p = s.pim_mut(&account);
    let task = |uid: String, categories: Vec<String>| quatrelle_model::pim::StoredTask {
        task: quatrelle_model::pim::Task { uid: uid.clone(), subject: uid, categories, ..Default::default() },
        ..Default::default()
    };
    p.tasks.push(task("many".into(), (0..1_000).map(|i| format!("c{i:04}")).collect()));
    for i in 0..CATEGORY_HEADINGS_MAX + 50 {
        p.tasks.push(task(format!("t{i}"), vec![format!("own {i:04}")]));
    }
    p.tasks.push(task("odd".into(), vec![format!("Bad\u{7}\r\nname{}", "x".repeat(500))]));
    s.mail_stamp = s.mail_stamp.wrapping_add(1);
    s.run("task.view", &json!({"list": "todo", "view": "simple", "arrange": "categories"})).unwrap();
    let rows = s.todo_view("todo", "", true, quatrelle_model::pim::tasks::TaskView::SimpleList, quatrelle_model::pim::tasks::TaskArrange::Categories);
    let ls = s.task_lines("todo", &rows);
    assert!(counts_agree(&ls));
    let named: Vec<&str> = ls
        .iter()
        .filter_map(|l| match l {
            TaskLine::Heading { heading: TaskHeading::Category(n), .. } => Some(n.as_str()),
            _ => None,
        })
        .collect();
    assert!(named.len() <= CATEGORY_HEADINGS_MAX, "{}", named.len());
    assert!(named.iter().filter(|n| n.starts_with('c')).count() <= 20, "one row under twenty at most");
    assert!(named.iter().all(|n| n.chars().count() <= 100 && !n.chars().any(char::is_control)));
    assert!(ls.iter().any(|l| matches!(l, TaskLine::Heading { heading: TaskHeading::Fixed("Other categories"), .. })));
    // Every heading of the window's own is one the catalogs have.
    let due: Vec<&str> = (-2..30).map(|d| quatrelle_model::pim::tasks::due_group_for(Some(NOW / 86_400 + d), false, NOW / 86_400).label()).collect();
    for arrange in ["due", "importance", "categories", "folder", "type"] {
        s.run("task.view", &json!({"list": "todo", "arrange": arrange})).unwrap();
        let (view, arrange) = s.task_view("todo");
        let rows = s.todo_view("todo", "", true, view, arrange);
        for l in s.task_lines("todo", &rows) {
            if let TaskLine::Heading { heading: TaskHeading::Fixed(w), .. } = l {
                assert!(crate::TASK_HEADINGS.contains(&w) || due.contains(&w) || w == "Completed" || w == "No Date", "{w}");
            }
        }
    }
    done(s);
}

/// Made from a message, a task kept here links to it: Open the message opens it in a window of
/// its own, found by its Message-ID wherever it's filed on this computer. One not there says
/// so and nothing is fetched; an id that can't be one links nothing; an Exchange account's task
/// keeps no link, nor one moved there.
#[test]
fn a_task_opens_the_message_it_was_made_from() {
    let mut s = sample_session("task-message");
    // The sample's own: made from the print shop's message.
    let proof = "task-proof@sample.quatrelle";
    let task = s.find_task(proof).unwrap();
    assert_eq!(task.task.message_id(), Some("sample-2@studio.example"));
    let r = s.run("task.openMessage", &json!({"uid": proof})).unwrap();
    let key = quatrelle_model::MessageKey::from_id(r["key"].as_str().unwrap()).unwrap();
    assert_eq!(s.summary(&key).map(|m| m.subject.clone()).as_deref(), Some("Your proof for the festival poster is ready"));
    assert_eq!(s.windows.len(), 1);
    assert!(s.take_jobs().is_empty(), "nothing fetched");

    let made = s.run("task.create", &json!({"subject": "Answer Riley", "message": "<sample-7@studio.example>"})).unwrap();
    let uid = uid_of(&made);
    assert_eq!(
        s.run("task.list", &json!({})).unwrap()["tasks"].as_array().unwrap().iter().find(|t| t["uid"] == json!(uid)).unwrap()["message"],
        json!("sample-7@studio.example")
    );
    assert!(s.run("task.openMessage", &json!({"uid": uid})).is_ok());

    let gone = uid_of(&s.run("task.create", &json!({"subject": "Gone", "message": "nowhere@studio.example"})).unwrap());
    match s.run("task.openMessage", &json!({"uid": gone})) {
        Err(CmdError::Disabled(e)) => assert_eq!(e, TASK_MESSAGE_GONE),
        other => panic!("{other:?}"),
    }
    assert!(s.take_jobs().is_empty(), "never looked for on a server");
    // Nothing to link: made all the same, without a link.
    let long = "x".repeat(5_000);
    for bad in ["a\r\nb", "", "<>", long.as_str()] {
        let r = s.run("task.create", &json!({"subject": "Odd", "message": bad})).unwrap();
        assert!(s.find_task(&uid_of(&r)).unwrap().task.message.is_empty(), "{bad:?}");
    }
    assert!(s.run("task.create", &json!({"subject": "Odd", "message": 7})).is_err());
    let plain = uid_of(&s.run("task.create", &json!({"subject": "Plain"})).unwrap());
    assert!(matches!(s.run("task.openMessage", &json!({"uid": plain})), Err(CmdError::Params(_))));
    done(s);

    // An Exchange account keeps none: made there, or moved there from a list kept here.
    let mut s = sample_session("task-message-ews");
    let ews = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let r = s.run("task.create", &json!({"subject": "Call back", "account": ews, "message": "m1@contoso.example"})).unwrap();
    assert!(s.find_task(&uid_of(&r)).unwrap().task.message.is_empty());
    let r = s.run("task.move", &json!({"uid": proof, "list": ews})).unwrap();
    let moved = s.find_task(r["uid"].as_str().unwrap_or(proof)).unwrap();
    assert_eq!((moved.account.as_str(), moved.task.message.as_str()), (ews.as_str(), ""));
    done(s);
}
