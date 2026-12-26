// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: task lists made, renamed and deleted (here at once, on Exchange at the next
//! sync), a task moved to another list, followed up as a flag is, categorized, and a list shown
//! the other way round.

use quatrelle_model::job::Job;
use quatrelle_model::pim::tasks::{TaskArrange, TaskView};
use quatrelle_model::pim::{DavSync, StoredTask, Task, TaskListChange, TaskListInfo, is_local_task_list};

use super::*;

/// An on-premises Exchange account with a task in its Tasks and another list, Errands, holding
/// one: both kept on the server.
fn exchange(name: &str) -> (Session, String) {
    let mut s = Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0));
    let id = s
        .run("account.add", &json!({"email": "zoe@contoso.example", "password": "pw", "ews": "https://mail.contoso.example/EWS/Exchange.asmx"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    let p = s.pim_mut(&id);
    p.task_lists = vec![TaskListInfo { id: "ews:tasks:F1".into(), name: "Errands".into(), state: "s1".into(), ..Default::default() }];
    for (list, uid, subject) in [("", "task:T1", "Call the bank"), ("ews:tasks:F1", "task:T2", "Buy stamps")] {
        let task = Task { uid: uid.into(), subject: subject.into(), ..Default::default() };
        p.tasks.push(StoredTask { href: uid.into(), etag: "k".into(), list: list.into(), task, dirty: false, ..Default::default() });
    }
    s.mail_stamp = s.mail_stamp.wrapping_add(1); // as the sync that read them does
    (s, id)
}

fn syncs_asked(s: &mut Session) -> usize {
    s.take_jobs().iter().filter(|j| matches!(j, Job::SyncDav { .. })).count()
}

fn subjects(s: &Session, list: &str) -> Vec<String> {
    s.todo_for(list, "", true).iter().map(|r| r.subject().to_string()).collect()
}

/// On this computer (the sample's account keeps its tasks here): a list made, a task typed in
/// it, moved out and back (the same task, nothing sent), renamed and deleted with its task; the
/// account's own list and the To-Do List never renamed or deleted.
#[test]
fn task_lists_kept_here_change_at_once() {
    let mut s = sample_session("task-lists-here");
    let made = s.run("taskList.create", &json!({"account": "sample", "name": "  Home\nchores "})).unwrap();
    let list = made["list"].as_str().unwrap().to_string();
    assert!(list.starts_with("sample|list:local:"), "{list}");
    let own = s.task_list(&list).and_then(|l| l.list).unwrap();
    assert!(is_local_task_list(&own));
    assert_eq!(s.task_list(&list).map(|l| l.name), Some("Home chores".into()), "on one line");
    for bad in ["home CHORES", " \u{7} ", &"x".repeat(300)] {
        assert!(s.run("taskList.create", &json!({"account": "sample", "name": bad})).is_err(), "{bad:?}");
    }
    let uid = s.run("task.create", &json!({"subject": "Paint the fence", "list": list})).unwrap()["uid"].as_str().unwrap().to_string();
    assert_eq!(subjects(&s, &list), ["Paint the fence"]);
    assert!(!subjects(&s, "sample").contains(&"Paint the fence".to_string()), "not in the account's own list");
    assert!(s.todo("", false).iter().any(|r| r.uid() == uid), "the To-Do List holds every list");
    // Moved to the account's own list and back: the same task, kept here.
    let moved = s.run("task.move", &json!({"uid": uid, "list": "sample"})).unwrap();
    assert_eq!(moved["uid"].as_str(), Some(uid.as_str()));
    assert!(subjects(&s, "sample").contains(&"Paint the fence".to_string()));
    assert!(s.run("task.move", &json!({"uid": uid, "list": "sample"})).is_err(), "there already");
    assert!(s.run("task.move", &json!({"uid": uid, "list": "todo"})).is_err(), "the To-Do List isn't a list of its own");
    s.run("task.move", &json!({"uid": uid, "list": list})).unwrap();
    s.run("taskList.rename", &json!({"list": list, "name": "House"})).unwrap();
    assert_eq!(s.task_list(&list).map(|l| l.name), Some("House".into()));
    for (cmd, id, said) in
        [("taskList.rename", "sample", "own task list"), ("taskList.delete", "sample", "own task list"), ("taskList.delete", "todo", "To-Do List")]
    {
        let e = s.run(cmd, &json!({"list": id, "name": "Mine"})).unwrap_err();
        assert!(e.to_string().contains(said), "{cmd} {id}: {e}");
    }
    s.run("task.view", &json!({"list": list, "view": "detailed"})).unwrap();
    s.prefs.views.current.insert(format!("tasks:{list}"), crate::ViewRef::Own("Mine".into()));
    let gone = s.run("taskList.delete", &json!({"list": list})).unwrap();
    assert_eq!(gone["tasks"], 1);
    assert!(s.task_list(&list).is_none() && s.find_task(&uid).is_none(), "gone with its task");
    assert!(!s.prefs.task_views.contains_key(&list), "its view forgotten");
    assert!(!s.prefs.views.current.contains_key(&format!("tasks:{list}")), "and the one shown");
    assert_eq!(syncs_asked(&mut s), 0, "no server asked");
    done(s);
}

/// On Exchange: changed here at once and waiting for the next sync, which says what it did;
/// meanwhile a list deleted here isn't brought back by a sync that still lists it, nor a name
/// given here lost; a task moved keeps its item, moved at the next sync.
#[test]
fn task_lists_on_exchange_wait_for_the_next_sync() {
    let (mut s, id) = exchange("task-lists-ews");
    let errands = format!("{id}|list:ews:tasks:F1");
    assert_eq!(subjects(&s, &errands), ["Buy stamps"]);
    assert_eq!(subjects(&s, &id), ["Call the bank"]);
    let r = s.run("taskList.create", &json!({"account": id, "name": "Garden"})).unwrap();
    assert_eq!(r["waiting"], true);
    assert_eq!(s.pim[&id].task_list_changes, [TaskListChange::Create { name: "Garden".into() }]);
    assert_eq!(syncs_asked(&mut s), 1);
    s.run("taskList.rename", &json!({"list": errands, "name": "Shopping"})).unwrap();
    s.run("taskList.rename", &json!({"list": errands, "name": "Shops"})).unwrap();
    assert_eq!(s.pim[&id].task_list_changes.len(), 2, "the last name given is the one sent");
    // A sync that made Garden and still lists Errands under its old name.
    let listed = vec![
        TaskListInfo { id: "ews:tasks:F1".into(), name: "Errands".into(), state: "s2".into(), ..Default::default() },
        TaskListInfo { id: "ews:tasks:F9".into(), name: "Garden".into(), ..Default::default() },
    ];
    let server = s.pim[&id].tasks.clone();
    let sync = DavSync {
        tasks: Some(server.clone()),
        task_lists: Some(listed.clone()),
        task_list_changes_done: vec![TaskListChange::Create { name: "Garden".into() }],
        ..Default::default()
    };
    s.apply_dav(&id, &sync);
    s.mail_stamp = s.mail_stamp.wrapping_add(1);
    assert_eq!(s.pim[&id].task_list_changes, [TaskListChange::Rename { list: "ews:tasks:F1".into(), name: "Shops".into() }]);
    let names: Vec<String> = s.task_lists().iter().filter(|l| l.list.is_some()).map(|l| l.name.clone()).collect();
    assert_eq!(names, ["Garden", "Shops"], "by name, the name given here kept while it waits");
    assert_eq!(s.pim[&id].task_lists[0].state, "s2", "the state it was read up to kept");
    // Moved to Errands: the same task with its item, moved there at the next sync
    // (`a_task_moved_on_exchange_keeps_its_item`).
    let moved = s.run("task.move", &json!({"uid": "task:T1", "list": errands})).unwrap();
    let new_uid = moved["uid"].as_str().unwrap().to_string();
    assert_eq!(new_uid, "task:T1");
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == new_uid).unwrap();
    assert!(!t.dirty && t.href == "task:T1" && t.list == "ews:tasks:F1" && t.task.subject == "Call the bank");
    assert!(s.pim[&id].deleted.is_empty() && s.pim[&id].task_moves.get("task:T1").is_some_and(String::is_empty));
    assert_eq!(syncs_asked(&mut s), 1);
    // Deleted here with its tasks; a sync listing it still doesn't bring it back. The task moved
    // into it, still in the Tasks on the server, is deleted there.
    s.run("taskList.delete", &json!({"list": errands})).unwrap();
    assert_eq!(s.pim[&id].task_list_changes, [TaskListChange::Delete { list: "ews:tasks:F1".into() }], "its rename dropped");
    assert!(s.find_task("task:T2").is_none() && s.find_task(&new_uid).is_none());
    assert!(s.pim[&id].deleted.iter().any(|d| d.href == "task:T1" && d.calendar.is_empty()) && s.pim[&id].task_moves.is_empty());
    s.apply_dav(&id, &DavSync { tasks: Some(server), task_lists: Some(listed), ..Default::default() });
    s.mail_stamp = s.mail_stamp.wrapping_add(1);
    assert!(s.find_task("task:T2").is_none() && s.task_list(&errands).is_none(), "not back while it waits");
    // A list gone from the server: a task made here in it, never sent, goes to the account's
    // own list.
    let garden = format!("{id}|list:ews:tasks:F9");
    let typed = s.run("task.create", &json!({"subject": "Rake leaves", "list": garden})).unwrap()["uid"].as_str().unwrap().to_string();
    s.apply_dav(&id, &DavSync { tasks: Some(Vec::new()), task_lists: Some(Vec::new()), ..Default::default() });
    s.mail_stamp = s.mail_stamp.wrapping_add(1);
    let kept = s.find_task(&typed).unwrap();
    assert!(kept.list.is_empty(), "to the account's own list");
    assert!(subjects(&s, &id).contains(&"Rake leaves".to_string()));
    done(s);
}

/// Follow Up on a task, as on a flag: its due day (and its start) from the same presets, or
/// none; a category put on and taken off it (or on a flagged message, by its key), bounded; a
/// list shown the other way round, a new arrangement back in its natural order.
#[test]
fn a_task_is_followed_up_categorized_and_listed_the_other_way() {
    let mut s = sample_session("task-follow-up");
    let today = quatrelle_model::dates::today(&s.clock);
    let uid = s.run("task.create", &json!({"subject": "Send the quote"})).unwrap()["uid"].as_str().unwrap().to_string();
    s.run("task.update", &json!({"uid": uid, "due": "tomorrow", "start": "tomorrow"})).unwrap();
    let t = s.find_task(&uid).unwrap().task;
    assert_eq!((t.start, t.due), (Some(today + 1), Some(today + 1)));
    s.run("task.update", &json!({"uid": uid, "due": "none", "start": "NONE"})).unwrap();
    assert_eq!(s.find_task(&uid).map(|t| (t.task.start, t.task.due)), Some((None, None)));
    assert!(s.run("task.update", &json!({"uid": uid, "due": "someday"})).is_err());
    // Categorized, and the other way.
    let r = s.run("task.categorize", &json!({"uid": uid, "category": "Work"})).unwrap();
    assert_eq!(r["on"], true);
    s.run("task.categorize", &json!({"uid": uid, "category": "Clients", "on": true})).unwrap();
    s.run("task.categorize", &json!({"uid": uid, "category": "work"})).unwrap();
    assert_eq!(s.find_task(&uid).unwrap().task.categories, ["Clients"]);
    for bad in ["", " \u{1} ", &"c".repeat(101)] {
        assert!(s.run("task.categorize", &json!({"uid": uid, "category": bad})).is_err(), "{bad:?}");
    }
    for n in 0..19 {
        s.run("task.categorize", &json!({"uid": uid, "category": format!("C{n}"), "on": true})).unwrap();
    }
    assert!(s.run("task.categorize", &json!({"uid": uid, "category": "One more", "on": true})).is_err(), "20 at most");
    // A flagged message of the To-Do List, by its key: the message is categorized.
    let k = key_of(&s, "Character turnarounds");
    s.run("list.select", &k).unwrap();
    s.run("mail.flag", &json!({"due": "today"})).unwrap();
    let key = k["key"].as_str().unwrap().to_string();
    s.selection.clear();
    s.run("task.categorize", &json!({"uid": key, "category": "Work"})).unwrap();
    let m = s.message_by_id(&key).unwrap();
    assert!(s.categories_of(&m).iter().any(|c| c.name == "Work"), "the flagged message, not the selection");
    assert!(s.run("task.categorize", &json!({"uid": key, "category": "No such one"})).is_err());
    // The other way round, then a new arrangement back in its natural order.
    for (subject, due) in [("Alpha", 1), ("Beta", 2), ("Gamma", 3)] {
        s.run("task.create", &json!({"subject": subject, "due": quatrelle_model::dates::day_string(today + due)})).unwrap();
    }
    let order = |s: &Session| -> Vec<String> {
        s.todo_view("sample", "", false, TaskView::SimpleList, TaskArrange::DueDate)
            .iter()
            .map(|r| r.subject().to_string())
            .filter(|n| ["Alpha", "Beta", "Gamma"].contains(&n.as_str()))
            .collect()
    };
    assert_eq!(order(&s), ["Alpha", "Beta", "Gamma"]);
    let r = s.run("task.view", &json!({"list": "sample", "reverse": true})).unwrap();
    assert_eq!(r["reverse"], true);
    assert_eq!(order(&s), ["Gamma", "Beta", "Alpha"]);
    assert!(s.run("task.view", &json!({"list": "sample", "reverse": "yes"})).is_err());
    s.run("task.view", &json!({"list": "sample", "arrange": "importance"})).unwrap();
    assert!(!s.task_reversed("sample"), "a new arrangement starts in its natural order");
    done(s);
}

/// The lists shown the other way round, read back from a settings file: so many, so long, at
/// most (a damaged or hostile file may have more).
#[test]
fn reversed_lists_read_from_disk_are_capped() {
    let mut many: Vec<String> = (0..600).map(|i| format!("sample|list:local:{i}")).collect();
    many.push(String::new());
    many.push("x".repeat(2000));
    let p: crate::Prefs = serde_json::from_value(json!({"taskReversed": many})).unwrap();
    assert_eq!(p.task_reversed.len(), 500);
    assert!(p.task_reversed.iter().all(|l| !l.is_empty() && l.len() <= 1024));
}

/// Moved between the mailbox's lists: the same task with its item, which the next sync moves
/// (nothing deleted, nothing made again); a sync on its way with an earlier change doesn't take
/// the move back; moved back before it went, nothing to move. To another account, refused.
#[test]
fn a_task_moved_on_exchange_keeps_its_item() {
    let (mut s, id) = exchange("task-move-in-place");
    let errands = format!("{id}|list:ews:tasks:F1");
    let own = id.clone();
    s.run("task.update", &json!({"uid": "task:T1", "importance": "high"})).unwrap();
    let on_its_way = s.pim[&id].tasks.iter().find(|t| t.href == "task:T1").unwrap().clone();
    s.run("task.move", &json!({"uid": "task:T1", "list": errands})).unwrap();
    let p = &s.pim[&id];
    assert!(p.deleted.is_empty(), "nothing deleted");
    assert_eq!(p.tasks.iter().filter(|t| t.task.subject == "Call the bank").count(), 1, "nothing made again");
    assert_eq!(p.task_moves.get("task:T1").map(String::as_str), Some(""), "where the server has it");
    // That sync answers: the change made, in the Tasks still; the move still to make.
    s.apply_dav(&id, &DavSync { pushed_tasks: vec![StoredTask { dirty: false, ..on_its_way }], ..Default::default() });
    let t = s.pim[&id].tasks.iter().find(|t| t.href == "task:T1").unwrap();
    assert_eq!((t.list.as_str(), t.dirty), ("ews:tasks:F1", false));
    assert_eq!(s.pim[&id].task_moves.get("task:T1").map(String::as_str), Some(""));
    // A read of the Tasks that still has it there doesn't bring it back to the Tasks.
    let still = StoredTask { list: String::new(), ..t.clone() };
    let stamps = s.pim[&id].tasks.iter().find(|t| t.href == "task:T2").unwrap().clone();
    s.apply_dav(&id, &DavSync { tasks: Some(vec![still, stamps]), ..Default::default() });
    assert_eq!(s.pim[&id].tasks.iter().find(|t| t.href == "task:T1").map(|t| t.list.as_str()), Some("ews:tasks:F1"));
    // The next sync moved it, under the item Exchange gave it there.
    let moved = StoredTask { href: "task:T9".into(), dirty: false, ..s.pim[&id].tasks.iter().find(|t| t.href == "task:T1").unwrap().clone() };
    s.apply_dav(&id, &DavSync { pushed_tasks: vec![moved], ..Default::default() });
    let t = s.pim[&id].tasks.iter().find(|t| t.task.uid == "task:T1").unwrap();
    assert_eq!((t.href.as_str(), t.list.as_str()), ("task:T9", "ews:tasks:F1"));
    assert!(s.pim[&id].task_moves.is_empty() && s.pim[&id].deleted.is_empty());
    // Moved out and back before a sync: nothing to move.
    s.run("task.move", &json!({"uid": "task:T2", "list": own})).unwrap();
    s.run("task.move", &json!({"uid": "task:T2", "list": errands})).unwrap();
    assert!(s.pim[&id].task_moves.is_empty());
    // To another account: refused, with why.
    let other = s.run("account.add", &json!({"email": "zoe@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    let e = s.run("task.move", &json!({"uid": "task:T2", "list": other})).unwrap_err();
    assert!(e.to_string().contains("would be lost"), "{e}");
    done(s);
}

/// A move answered in the same sync as a read of the list it went to that still names it by the
/// item it left (a server's read of that list by its changes, as kept before the move): the task
/// is shown once, under its new item; the old one isn't taken for another task.
#[test]
fn a_task_moved_and_read_in_one_sync_is_shown_once() {
    let (mut s, id) = exchange("task-move-once");
    let errands = format!("{id}|list:ews:tasks:F1");
    s.run("task.move", &json!({"uid": "task:T1", "list": errands})).unwrap();
    let t = s.pim[&id].tasks.iter().find(|t| t.href == "task:T1").unwrap().clone();
    let moved = StoredTask { href: "task:T9".into(), etag: "k9".into(), dirty: false, ..t.clone() };
    let stamps = s.pim[&id].tasks.iter().find(|t| t.href == "task:T2").unwrap().clone();
    let read = vec![StoredTask { dirty: false, ..t }, moved.clone(), stamps];
    s.apply_dav(&id, &DavSync { pushed_tasks: vec![moved], tasks: Some(read), ..Default::default() });
    let p = &s.pim[&id];
    let listed: Vec<&str> = p.tasks.iter().filter(|t| t.task.subject == "Call the bank").map(|t| t.href.as_str()).collect();
    assert_eq!(listed, ["task:T9"], "once, under its new item");
    assert_eq!(subjects(&s, &errands).iter().filter(|x| *x == "Call the bank").count(), 1);
    assert!(s.pim[&id].task_moves.is_empty());
    done(s);
}

/// Exchange moves a repeating task on by itself, at a change of its days too: skipping one isn't
/// offered there, and says why.
#[test]
fn an_exchange_tasks_occurrence_isnt_skipped_from_here() {
    let (mut s, id) = exchange("task-skip-exchange");
    let today = quatrelle_model::dates::today(&s.clock);
    for t in &mut s.pim_mut(&id).tasks {
        (t.task.rrule, t.task.due) = (Some("FREQ=WEEKLY".into()), Some(today));
    }
    for uid in ["task:T1", "task:T2"] {
        let said = s.run("task.skip", &json!({"uid": uid})).unwrap_err();
        assert!(said.to_string().contains("Outlook"), "{said}");
        assert!(!s.task_can_skip(uid) && !s.task_keeps(uid).skip);
        assert!(s.pim_mut(&id).tasks.iter().all(|t| !t.dirty && t.task.due == Some(today)));
    }
    done(s);
}
