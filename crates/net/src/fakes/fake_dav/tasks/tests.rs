// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tasks synced with the in-memory CalDAV server: read, made, changed line by line, moved and
//! deleted; nothing sent that the user didn't put there, nothing lost to an answer cut or lost.

use quatrelle_model::pim::tasks::repeat::occurrence_uid;
use quatrelle_model::pim::tasks::{CH_ALL, TASKS_READ_AS, changed_fields};
use quatrelle_model::pim::{DavSync, Pim, StoredTask, Task, TaskListChange, TaskListInfo, TaskStatus, Tombstone};
use quatrelle_model::zone::Zone;

use super::super::tests::session;
use super::super::*;
use crate::dav::sync;

/// The server's only list of tasks, and the account as it was set up before tasks were synced.
fn home() -> (Server, Pim, String) {
    let server = serve();
    server.data.lock().unwrap().list(LIST, "Chores");
    let mut pim = Pim {
        caldav_home: Some(format!("{}/dav/cal/", server.base)),
        carddav_home: Some(String::new()),
        dav_checked: Some(i64::MAX),
        dav_homes_checked: true,
        ..Default::default()
    };
    pim.ensure_defaults();
    let list = format!("{}{LIST}", server.base);
    (server, pim, list)
}

fn item(uid: &str, lines: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20270101T000000Z\r\n{lines}END:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

fn synced(server: &Server, pim: &Pim) -> DavSync {
    sync(&session(server, PASSWORD), USER, "imap.example", pim, 1_800_000_000, Zone::UTC).unwrap()
}

/// What the engine does of a sync, as far as these tests go.
fn take(pim: &mut Pim, s: &DavSync) {
    pim.deleted.retain(|t| !s.deleted.contains(&t.href));
    pim.task_list_changes.retain(|c| !s.task_list_changes_done.contains(c));
    for x in &s.pushed_tasks {
        for t in pim.tasks.iter_mut().filter(|t| t.task.uid == x.task.uid) {
            pim.task_moves.remove(&t.href);
            (t.href, t.etag, t.dirty, t.changed) = (x.href.clone(), x.etag.clone(), false, 0);
        }
    }
    pim.tasks.retain(|t| t.href.is_empty() || !s.gone_tasks.contains(&t.href));
    for t in pim.tasks.iter_mut().filter(|t| s.tasks_set_aside.contains(&t.task.uid)) {
        (t.dirty, t.changed) = (false, 0);
        t.etag.clear();
    }
    if let Some(tasks) = &s.tasks {
        pim.tasks.retain(|t| t.dirty || t.href.is_empty() || pim.task_moves.contains_key(&t.href) || s.tasks_unread_lists.contains(&t.list));
        for t in tasks {
            if !pim.tasks.iter().any(|k| k.href == t.href) && !pim.deleted.iter().any(|d| d.href == t.href) {
                pim.tasks.push(t.clone());
            }
        }
        pim.tasks_read_as = TASKS_READ_AS;
    }
    if let Some(l) = &s.task_lists {
        pim.task_lists.clone_from(l);
    }
    if let Some(c) = &s.calendars {
        pim.calendars.clone_from(c);
    }
}

/// A sync, taken in; what it said.
fn go(server: &Server, pim: &mut Pim) -> DavSync {
    let s = synced(server, pim);
    take(pim, &s);
    s
}

fn change(pim: &mut Pim, uid: &str, with: impl FnOnce(&mut Task)) {
    let t = pim.tasks.iter_mut().find(|t| t.task.uid == uid).unwrap();
    let was = t.task.clone();
    with(&mut t.task);
    t.changed |= changed_fields(&was, &t.task);
    t.dirty = true;
    t.was.get_or_insert(Box::new(was));
}

fn subjects(pim: &Pim) -> Vec<&str> {
    let mut s: Vec<&str> = pim.tasks.iter().map(|t| t.task.subject.as_str()).collect();
    s.sort_unstable();
    s
}

fn data_of(server: &Server, path: &str) -> String {
    server.data.lock().unwrap().items.get(path).map(|(_, d)| d.clone()).unwrap_or_default()
}

/// The requests that change something, since the last look.
fn written(server: &Server) -> Vec<String> {
    let mut d = server.data.lock().unwrap();
    std::mem::take(&mut d.log).into_iter().filter(|l| !["PROPFIND", "REPORT", "OPTIONS", "GET"].iter().any(|m| l.starts_with(m))).collect()
}

#[test]
fn a_servers_tasks_are_read_and_those_kept_here_are_never_sent() {
    let (server, mut pim, list) = home();
    {
        let mut d = server.data.lock().unwrap();
        d.task_lists.get_mut(LIST).unwrap().color = "#ff7a00FF";
        d.put(&format!("{LIST}a.ics"), &item("a", "SUMMARY:Paint\r\nDUE;VALUE=DATE:20270110\r\n"));
        // The other calendar takes both.
        d.work_comps = vec!["VEVENT", "VTODO"];
        d.put(&format!("{CAL}b.ics"), &item("b", "SUMMARY:Call\r\n"));
        d.put(
            &format!("{CAL}e.ics"),
            &quatrelle_model::ical::write(
                &[quatrelle_model::ical::CalEvent {
                    uid: "e".into(),
                    summary: "Review".into(),
                    start: 1_800_000_000,
                    end: 1_800_003_600,
                    ..Default::default()
                }],
                None,
                0,
            ),
        );
    }
    // Tasks an earlier version kept on this computer, one of them in a list of its own, however
    // they're marked.
    pim.task_lists.push(TaskListInfo { id: "local:x".into(), name: "Mine".into(), ..Default::default() });
    for (uid, list, dirty) in [("k1", "", false), ("k2", "", true), ("k3", "local:x", true)] {
        pim.tasks.push(StoredTask {
            task: Task { uid: uid.into(), subject: format!("Here {uid}"), ..Default::default() },
            list: list.into(),
            dirty,
            changed: CH_ALL,
            ..Default::default()
        });
    }
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(written(&server), Vec::<String>::new(), "nothing goes by itself");
    assert_eq!(subjects(&pim), ["Call", "Here k1", "Here k2", "Here k3", "Paint"]);
    let lists = s.task_lists.clone().unwrap();
    let chores = lists.iter().find(|l| l.id == list).unwrap();
    assert_eq!((chores.name.as_str(), chores.color, chores.shared_kind), ("Chores", Some(0xff7a00), false));
    assert!(lists.iter().any(|l| l.name == "Work" && l.shared_kind));
    // The list of tasks isn't a calendar, and the appointment isn't a task.
    assert_eq!(s.calendars.as_ref().unwrap().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Work"]);
    assert_eq!(s.events.len(), 1);
    // Nothing changed: nothing read again.
    let again = go(&server, &mut pim);
    assert_eq!((again.tasks_unread_lists.len(), again.unchanged_calendars.len()), (2, 1));
    assert_eq!(subjects(&pim).len(), 5);
    assert!(server.data.lock().unwrap().log.iter().all(|l| !l.starts_with("REPORT")));
}

/// An account whose calendar was read by a version that left tasks out: read once more, though its
/// tag didn't move.
#[test]
fn a_calendar_read_before_tasks_were_is_read_for_them() {
    let (server, mut pim, _) = home();
    server.data.lock().unwrap().put(&format!("{CAL}b.ics"), &item("b", "SUMMARY:Call\r\nDUE:20270110T090000Z\r\n"));
    go(&server, &mut pim);
    assert_eq!(subjects(&pim), ["Call"], "a calendar that doesn't say what it takes");
    // As an older version leaves it: its tasks without their time, nothing said of how they were read.
    pim.tasks_read_as = 0;
    pim.tasks[0].task.due_time = None;
    go(&server, &mut pim);
    assert_eq!(pim.tasks[0].task.due_time, Some(9 * 60));
}

/// A server that writes its addresses one way as it lists them and another as it gives them: the
/// same items, read once, under the address it lists them by.
#[test]
fn an_address_written_two_ways_is_one_item() {
    let (server, mut pim, _) = home();
    {
        let mut d = server.data.lock().unwrap();
        d.odd.encoded = true;
        d.put(&format!("{CAL}b.ics"), &item("b", "SUMMARY:Call\r\n"));
        d.put(&format!("{LIST}a.ics"), &item("a", "SUMMARY:Paint\r\n"));
    }
    for _ in 0..2 {
        let s = go(&server, &mut pim);
        assert!(s.calendars.unwrap().iter().all(|c| !c.ctag.is_empty()) && pim.task_lists.iter().all(|l| !l.state.is_empty()), "read whole");
        assert!(pim.tasks.len() == 2 && pim.tasks.iter().all(|t| t.href.ends_with(".ics")), "{:?}", pim.tasks);
    }
}

#[test]
fn a_change_goes_line_by_line_and_the_rest_comes_back_as_it_was() {
    let (server, mut pim, _) = home();
    let odd = "X-VENDOR-SORT;X-P=\"a:b\":42\r\nATTENDEE;CN=Sam:mailto:sam@studio.example\r\nGEO:48.85;2.35\r\n";
    server.data.lock().unwrap().put(&format!("{LIST}a.ics"), &item("a", &format!("SUMMARY:Paint\r\nDESCRIPTION:Blue\r\n{odd}")));
    go(&server, &mut pim);
    change(&mut pim, "a", |t| t.due = Some(20_840));
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty() && s.tasks_set_aside.is_empty(), "{:?}", s.errors);
    let there = data_of(&server, &format!("{LIST}a.ics"));
    for l in odd.lines().chain(["SUMMARY:Paint", "DESCRIPTION:Blue", "DUE;VALUE=DATE:20270122"]) {
        assert!(there.contains(l), "{l} in {there}");
    }
    assert!(!pim.tasks[0].dirty && pim.tasks[0].task.due == Some(20_840));
    // Deleted here, then there.
    let t = pim.tasks.remove(0);
    pim.deleted.push(Tombstone { href: t.href, etag: t.etag, calendar: t.list, ..Default::default() });
    go(&server, &mut pim);
    assert!(server.data.lock().unwrap().items.is_empty() && pim.deleted.is_empty() && pim.tasks.is_empty());
}

/// Each side changed something since the last sync: both changes stay when they're not of the
/// same field; else the server's does, and what was here is set aside.
#[test]
fn changes_crossing_on_two_devices_are_merged_or_set_aside() {
    let (server, mut pim, _) = home();
    let path = format!("{LIST}a.ics");
    server.data.lock().unwrap().put(&path, &item("a", "SUMMARY:Paint\r\nDESCRIPTION:Blue\r\n"));
    go(&server, &mut pim);
    server.data.lock().unwrap().put(&path, &item("a", "SUMMARY:Paint\r\nDESCRIPTION:Red\r\n"));
    change(&mut pim, "a", |t| t.subject = "Paint the door".into());
    let s = go(&server, &mut pim);
    assert!(s.tasks_set_aside.is_empty() && s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!((pim.tasks[0].task.subject.as_str(), pim.tasks[0].task.notes.as_str()), ("Paint the door", "Red"));
    pim.tasks[0].was = None;
    // The same field now, and another beside it that still goes.
    server.data.lock().unwrap().put(&path, &item("a", "SUMMARY:Paint the wall\r\nDESCRIPTION:Red\r\n"));
    change(&mut pim, "a", |t| {
        t.subject = "Paint the roof".into();
        t.importance = 1;
    });
    let s = go(&server, &mut pim);
    assert_eq!(s.tasks_set_aside, ["a"]);
    assert_eq!((pim.tasks[0].task.subject.as_str(), pim.tasks[0].task.importance), ("Paint the wall", 1));
    assert!(data_of(&server, &path).contains("SUMMARY:Paint the wall"));
    // Gone there while it was being changed here.
    change(&mut pim, "a", |t| t.notes = "Green".into());
    server.data.lock().unwrap().items.clear();
    let s = go(&server, &mut pim);
    assert_eq!(s.gone_tasks.len(), 1);
    assert!(server.data.lock().unwrap().items.is_empty(), "not made again");
}

/// A listing cut midway, one of nothing at all, an item without its version or left out of what's
/// read, one that can't be read, a list the home forgets: no task goes for that.
#[test]
fn a_wrong_answer_makes_no_task_disappear() {
    let (server, mut pim, list) = home();
    let (a, b) = (format!("{LIST}a.ics"), format!("{LIST}b.ics"));
    {
        let mut d = server.data.lock().unwrap();
        d.put(&a, &item("a", "SUMMARY:Paint\r\n"));
        d.put(&b, &item("b", "SUMMARY:Sand\r\n"));
    }
    go(&server, &mut pim);
    let odd = |odd: Odd, what: &str, pim: &mut Pim| {
        {
            let mut d = server.data.lock().unwrap();
            d.odd = odd;
            d.put(&b, &item("b", "SUMMARY:Sand\r\n"));
        }
        for _ in 0..2 {
            go(&server, pim);
            assert_eq!(subjects(pim), ["Paint", "Sand"], "{what}");
            assert!(pim.task_lists.iter().any(|l| l.id == list && l.state.is_empty()), "{what}: read again next time");
        }
    };
    odd(Odd { cut: Some(LIST.into()), ..Default::default() }, "a listing cut midway", &mut pim);
    odd(Odd { empty: Some(LIST.into()), ..Default::default() }, "a listing of nothing", &mut pim);
    odd(Odd { untagged: vec![a.clone()], ..Default::default() }, "an item without its version", &mut pim);
    odd(Odd { unread: vec![b.clone()], ..Default::default() }, "an item asked for and not given", &mut pim);
    odd(Odd { hidden: vec![LIST.into()], ..Default::default() }, "a list the home forgets", &mut pim);
    server.data.lock().unwrap().odd = Odd::default();
    for broken in ["", "garbage", "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nSUMMARY:no uid\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"] {
        server.data.lock().unwrap().put(&b, broken);
        go(&server, &mut pim);
        assert_eq!(subjects(&pim), ["Paint", "Sand"], "{broken:?}");
    }
    // Then the server is itself again, one of them truly deleted.
    server.data.lock().unwrap().items.remove(&b);
    server.data.lock().unwrap().ctag += 1;
    go(&server, &mut pim);
    assert_eq!(subjects(&pim), ["Paint"]);
    // And the list itself.
    server.data.lock().unwrap().task_lists.clear();
    go(&server, &mut pim);
    assert!(pim.tasks.is_empty() && pim.task_lists.is_empty());
}

fn new_task(list: &str, uid: &str, subject: &str) -> StoredTask {
    StoredTask {
        task: Task { uid: uid.into(), subject: subject.into(), ..Default::default() },
        list: list.into(),
        dirty: true,
        changed: CH_ALL,
        ..Default::default()
    }
}

/// The answer to a store lost: the next sync finds what the first one did, and makes no other.
#[test]
fn a_lost_answer_makes_no_double() {
    let (server, mut pim, list) = home();
    go(&server, &mut pim);
    written(&server);
    pim.tasks.push(new_task(&list, "n1", "Buy paint"));
    server.data.lock().unwrap().cut_after_put = true;
    let s = go(&server, &mut pim);
    assert!(s.pushed_tasks.is_empty() && s.errors.len() == 1, "{:?}", s.errors);
    assert_eq!(subjects(&pim), ["Buy paint"], "shown once meanwhile");
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    assert_eq!(subjects(&pim), ["Buy paint"]);
    assert_eq!(written(&server), [format!("PUT {LIST}n1.ics"), format!("PUT {LIST}n1.ics")], "found there, not written over");
    assert_eq!(server.data.lock().unwrap().items.len(), 1);
    // A change, the same way.
    change(&mut pim, "n1", |t| t.notes = "Two pots".into());
    server.data.lock().unwrap().cut_after_put = true;
    go(&server, &mut pim);
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty() && s.tasks_set_aside.is_empty(), "{:?}", s.errors);
    assert_eq!(written(&server).len(), 1, "sent once");
    assert_eq!(pim.tasks[0].task.notes, "Two pots");
}

/// Moved to another list there: made in the new one before it goes from the old one, whatever
/// answer is lost on the way.
#[test]
fn a_task_moved_is_in_one_list_in_the_end() {
    const OTHER: &str = "/dav/cal/garden/";
    for lost in ["nothing", "the store", "the deletion"] {
        let (server, mut pim, list) = home();
        {
            let mut d = server.data.lock().unwrap();
            d.list(OTHER, "Garden");
            d.put(&format!("{LIST}a.ics"), &item("a", "SUMMARY:Weed\r\nX-KEPT:1\r\n"));
        }
        go(&server, &mut pim);
        let other = format!("{}{OTHER}", server.base);
        let href = pim.tasks[0].href.clone();
        pim.task_moves.insert(href, list.clone());
        pim.tasks[0].list = other.clone();
        change(&mut pim, "a", |t| t.importance = 1);
        match lost {
            "the store" => server.data.lock().unwrap().cut_after_put = true,
            "the deletion" => server.data.lock().unwrap().odd.refuse_delete = true,
            _ => {}
        }
        for _ in 0..3 {
            go(&server, &mut pim);
            assert_eq!(subjects(&pim), ["Weed"], "{lost}");
        }
        assert_eq!(pim.tasks[0].list, other, "{lost}");
        let d = server.data.lock().unwrap();
        assert_eq!(d.items.keys().collect::<Vec<_>>(), [&format!("{OTHER}a.ics")], "{lost}");
        assert!(d.items.values().all(|(_, v)| v.contains("X-KEPT:1") && v.contains("PRIORITY:1")), "{lost}");
    }
}

/// Two devices mark the same occurrence done, each offline: one next, one copy done.
#[test]
fn an_occurrence_done_on_two_devices_leaves_one_next() {
    let (server, mut one, list) = home();
    let path = format!("{LIST}w.ics");
    server.data.lock().unwrap().put(&path, &item("w", "SUMMARY:Water\r\nDUE;VALUE=DATE:20270104\r\nRRULE:FREQ=WEEKLY;COUNT=5\r\n"));
    go(&server, &mut one);
    let mut two = one.clone();
    let clock = quatrelle_model::dates::Clock::new(0, 0);
    for (pim, day) in [(&mut one, 20_822), (&mut two, 20_823)] {
        let t = pim.tasks[0].task.clone();
        let mut copy = new_task(&list, "", "");
        copy.task = t.done_copy(day);
        change(pim, "w", |x| *x = t.next_occurrence(day, &clock).unwrap());
        pim.tasks.push(copy);
    }
    for pim in [&mut one, &mut two] {
        let s = go(&server, pim);
        assert!(s.errors.is_empty() && s.tasks_set_aside.is_empty(), "{:?} {:?}", s.errors, s.tasks_set_aside);
    }
    go(&server, &mut one);
    for pim in [&one, &two] {
        assert_eq!(pim.tasks.len(), 2);
        let next = pim.tasks.iter().find(|t| t.task.uid == "w").unwrap();
        assert_eq!((next.task.due, next.task.rrule.as_deref()), (Some(20_829), Some("FREQ=WEEKLY;COUNT=4")));
        let done = pim.tasks.iter().find(|t| t.task.uid == occurrence_uid("w", 20_822)).unwrap();
        assert_eq!((done.task.status, done.task.completed), (TaskStatus::Completed, Some(20_822)), "the first one's");
    }
    assert_eq!(server.data.lock().unwrap().items.len(), 2);
    // A third, only its due day changed where another device went on to the next: the server's
    // stays whole.
    let mut three = one.clone();
    change(&mut three, "w", |t| t.due = Some(20_830));
    let after = item("w", "SUMMARY:Water\r\nDUE;VALUE=DATE:20270118\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\n");
    server.data.lock().unwrap().put(&path, &after);
    let s = go(&server, &mut three);
    assert_eq!((s.tasks_set_aside.as_slice(), data_of(&server, &path)), (["w".to_string()].as_slice(), after));
}

#[test]
fn lists_are_made_renamed_and_deleted_and_a_calendar_never_is() {
    let (server, mut pim, list) = home();
    server.data.lock().unwrap().work_comps = vec!["VEVENT", "VTODO"];
    go(&server, &mut pim);
    pim.task_list_changes.push(TaskListChange::Create { name: "Garden & co".into() });
    server.data.lock().unwrap().odd.cut_after_change = true;
    go(&server, &mut pim);
    assert_eq!(pim.task_list_changes.len(), 1, "not known to be done");
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty() && pim.task_list_changes.is_empty(), "{:?}", s.errors);
    assert_eq!(pim.task_lists.iter().filter(|l| l.name == "Garden & co").count(), 1, "made once");
    pim.task_list_changes.push(TaskListChange::Rename { list: list.clone(), name: "Jobs".into() });
    go(&server, &mut pim);
    assert!(pim.task_lists.iter().any(|l| l.id == list && l.name == "Jobs"));
    pim.task_list_changes.push(TaskListChange::Delete { list: list.clone() });
    pim.task_lists.retain(|l| l.id != list);
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty() && !server.data.lock().unwrap().task_lists.contains_key(LIST), "{:?}", s.errors);
    // The calendar that takes both, another site's, the home: never.
    written(&server);
    let work = format!("{}{CAL}", server.base);
    for to in
        [work.clone(), format!("{}/dav/cal/", server.base), format!("{}/dav/card/main/", server.base), "https://elsewhere.example/dav/cal/x/".into()]
    {
        pim.task_list_changes.push(TaskListChange::Rename { list: to.clone(), name: "Mine".into() });
        pim.task_list_changes.push(TaskListChange::Delete { list: to });
    }
    let s = go(&server, &mut pim);
    assert_eq!(s.errors.len(), 8, "{:?}", s.errors);
    assert_eq!((written(&server), pim.task_list_changes.len()), (Vec::new(), 0));
    // One that turned to hold appointments as well since it was read.
    server.data.lock().unwrap().list(LIST, "Chores");
    go(&server, &mut pim);
    server.data.lock().unwrap().task_lists.get_mut(LIST).unwrap().comps = vec!["VTODO", "VEVENT"];
    pim.task_list_changes.push(TaskListChange::Delete { list: list.clone() });
    pim.task_lists.retain(|l| l.id != list);
    written(&server);
    go(&server, &mut pim);
    assert_eq!(written(&server), Vec::<String>::new());
    assert!(pim.task_lists.iter().any(|l| l.id == list), "back as it is there");
}

/// Refused for itself alone, or changed there before it could be deleted: said, the server's kept.
#[test]
fn what_the_server_refuses_comes_back_as_it_has_it() {
    let (server, mut pim, list) = home();
    let path = format!("{LIST}a.ics");
    server.data.lock().unwrap().put(&path, &item("a", "SUMMARY:Paint\r\n"));
    go(&server, &mut pim);
    server.data.lock().unwrap().forbidden = vec![path.clone()];
    change(&mut pim, "a", |t| t.subject = "Mine".into());
    let s = go(&server, &mut pim);
    assert_eq!((s.tasks_set_aside.len(), s.errors.len()), (1, 1));
    assert_eq!(subjects(&pim), ["Paint"]);
    let gone = |pim: &mut Pim| {
        let t = pim.tasks.remove(0);
        pim.deleted.push(Tombstone { href: t.href, etag: t.etag, calendar: list.clone(), ..Default::default() });
    };
    gone(&mut pim);
    go(&server, &mut pim);
    assert_eq!((subjects(&pim), pim.deleted.len()), (vec!["Paint"], 0));
    // Changed there while it was deleted here.
    let mut d = server.data.lock().unwrap();
    d.forbidden.clear();
    d.put(&path, &item("a", "SUMMARY:Paint it red\r\n"));
    // The deletion on the condition nothing changed: the fake server doesn't check it by itself.
    d.odd.stale_deletes = true;
    drop(d);
    gone(&mut pim);
    go(&server, &mut pim);
    assert_eq!((subjects(&pim), pim.deleted.len()), (vec!["Paint it red"], 0));
}

/// Two tasks of the account with one uid, a uid with a path in it, a task its own step: each kept
/// apart, nothing written outside its list.
#[test]
fn odd_uids_stay_in_their_place() {
    let (server, mut pim, list) = home();
    go(&server, &mut pim);
    written(&server);
    pim.tasks.push(new_task(&list, "../../card/main/x", "Odd"));
    let s = go(&server, &mut pim);
    assert!(s.errors.is_empty(), "{:?}", s.errors);
    let put = written(&server);
    assert!(put.len() == 1 && put[0].starts_with(&format!("PUT {LIST}")) && !put[0].contains("/main/"), "{put:?}");
    // Its name taken by something else: said, that one left alone.
    let other = item("someone-else", "SUMMARY:Other\r\n");
    server.data.lock().unwrap().put(&format!("{LIST}mine.ics"), &other);
    pim.tasks.push(new_task(&list, "mine", "Mine"));
    let s = go(&server, &mut pim);
    assert!(s.errors.len() == 1 && s.pushed_tasks.is_empty(), "{:?}", s.errors);
    assert_eq!(data_of(&server, &format!("{LIST}mine.ics")), other);
    assert!(pim.tasks.iter().any(|t| t.task.subject == "Mine" && t.dirty), "still here, to send");
}
