// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: the same meeting in several of the user's calendars (they invited their own other
//! accounts), each with its reminder: the one dismissed is the one shown, and it's gone for good.

use super::*;

/// The meeting of [`exchange`], in a second account too.
fn in_two_accounts(name: &str) -> (Session, [String; 2]) {
    let (mut s, first) = exchange(name, vec![person("zoe@example.org")], None);
    let p = json!({"email": "zoe@example.org", "password": "pw", "ews": "https://mail.example.org/EWS/Exchange.asmx"});
    let second = s.run("account.add", &p).unwrap()["account"].as_str().unwrap().to_string();
    let (calendars, events) = (s.pim[&first].calendars.clone(), s.pim[&first].events.clone());
    let p = s.pim_mut(&second);
    (p.calendars, p.events) = (calendars, events);
    s.take_jobs();
    (s, [first, second])
}

fn rings(s: &Session) -> Vec<String> {
    s.due_reminders(NOW + 3000).into_iter().filter(|r| r.uid == "m-1").map(|r| r.account).collect()
}

/// Dismissed in one account, it's that one's reminder which goes, and that one's server which is
/// told: it was the first account's each time, and the other's stayed on the screen for good.
#[test]
fn a_meeting_in_two_accounts_is_dismissed_in_the_one_shown() {
    let (mut s, [first, second]) = in_two_accounts("reminders-two-accounts");
    s.clock.now = NOW + 3000;
    assert_eq!(rings(&s), [first.clone(), second.clone()]);
    let key = |a: &str| format!("{a}|m-1|{}", NOW + 3600);
    s.run("reminders.dismiss", &json!({"key": key(&second)})).unwrap();
    assert_eq!(rings(&s), std::slice::from_ref(&first));
    assert_eq!((stored(&s, &second).event.reminder, stored(&s, &second).dirty), (None, true));
    assert_eq!((stored(&s, &first).event.reminder, stored(&s, &first).dirty), (Some(15), false), "the other's is untouched");
    s.run("reminders.dismiss", &json!({"key": key(&first)})).unwrap();
    assert!(rings(&s).is_empty());
    done(s);
}

/// Every reminder dismissed at once: none is left, now or when Quatrelle opens again.
#[test]
fn dismissing_all_leaves_none_of_a_meeting_in_two_accounts() {
    let (mut s, _) = in_two_accounts("reminders-two-accounts-all");
    s.clock.now = NOW + 3000;
    s.run("reminders.dismiss", &json!({})).unwrap();
    assert!(rings(&s).is_empty());
    let store = s.store.clone().unwrap();
    drop(s);
    let s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW + 3000, 0));
    assert!(rings(&s).is_empty());
    done(s);
}

/// Twice in one account, in a calendar of the user's and in one that can't be changed: dismissed
/// once, neither rings, now or when Quatrelle opens again.
#[test]
fn a_meeting_in_two_calendars_of_an_account_is_dismissed_once() {
    for read_only_first in [false, true] {
        let (mut s, id) = exchange("reminders-two-calendars", Vec::new(), None);
        s.clock.now = NOW + 3000;
        let p = s.pim_mut(&id);
        p.calendars.push(CalendarInfo { id: "ews:team".into(), name: "Team".into(), read_only: true, ..Default::default() });
        let copy = StoredEvent { calendar: "ews:team".into(), href: "I2".into(), ..p.events[0].clone() };
        p.events.insert(usize::from(!read_only_first), copy);
        assert_eq!(rings(&s).len(), 1, "one reminder is shown for both");
        s.run("reminders.dismiss", &json!({"key": format!("{id}|m-1|{}", NOW + 3600)})).unwrap();
        assert!(rings(&s).is_empty());
        let mine = s.pim[&id].events.iter().find(|e| e.calendar == "ews:calendar").unwrap();
        assert_eq!(mine.event.reminder, None, "off on the one that can be changed");
        assert!(!s.pim[&id].events.iter().any(|e| e.calendar == "ews:team" && e.dirty), "the other is left alone");
        // (The answers are kept with the app's settings.)
        let (store, prefs) = (s.store.clone().unwrap(), s.prefs.clone());
        drop(s);
        let mut s = Session::open(Some(store), quatrelle_model::dates::Clock::new(NOW + 3000, 0));
        s.prefs = prefs;
        assert!(rings(&s).is_empty(), "read only first: {read_only_first}");
        done(s);
    }
}

/// The user's own copy, in a calendar they can change, and one they can't. Its reminder dismissed,
/// then set again: it rings, for all that the other copy's had to be noted here.
#[test]
fn a_reminder_set_again_rings_though_a_copy_cant_be_changed() {
    let (mut s, id) = exchange("reminders-set-again", Vec::new(), None);
    s.clock.now = NOW + 3000;
    let p = s.pim_mut(&id);
    p.calendars.push(CalendarInfo { id: "ews:team".into(), name: "Team".into(), read_only: true, ..Default::default() });
    let copy = StoredEvent { calendar: "ews:team".into(), href: "I2".into(), ..p.events[0].clone() };
    p.events.push(copy);
    let key = format!("{id}|m-1|{}", NOW + 3600);
    s.run("reminders.dismiss", &json!({"key": key})).unwrap();
    assert!(rings(&s).is_empty());
    // Changed otherwise, it stays dismissed.
    s.run("event.update", &json!({"uid": "m-1", "summary": "Sync, moved room"})).unwrap();
    assert!(rings(&s).is_empty());
    s.run("event.update", &json!({"uid": "m-1", "reminder": 15})).unwrap();
    assert_eq!(rings(&s), [id], "asked for again");
    s.run("reminders.dismiss", &json!({"key": key})).unwrap();
    assert!(rings(&s).is_empty(), "and dismissed again");
    done(s);
}

/// A copy in a calendar taken off the list didn't ring: dismissing the other's leaves it as it is,
/// and its server isn't told anything.
#[test]
fn a_copy_in_a_calendar_taken_off_the_list_is_left_alone() {
    let (mut s, id) = exchange("reminders-off-the-list", Vec::new(), None);
    s.clock.now = NOW + 3000;
    let p = s.pim_mut(&id);
    p.calendars.push(CalendarInfo { id: "ews:old".into(), name: "Old".into(), ..Default::default() });
    let copy = StoredEvent { calendar: "ews:old".into(), href: "I2".into(), ..p.events[0].clone() };
    p.events.push(copy);
    s.prefs.removed_calendars.insert(Session::calendar_key(&id, "ews:old"));
    s.run("reminders.dismiss", &json!({"key": format!("{id}|m-1|{}", NOW + 3600)})).unwrap();
    assert!(rings(&s).is_empty());
    let of = |c: &str| s.pim[&id].events.iter().find(|e| e.calendar == c).map(|e| (e.event.reminder, e.dirty)).unwrap();
    assert_eq!((of("ews:calendar"), of("ews:old")), ((None, true), (Some(15), false)));
    done(s);
}

/// A task whose id another program made with a `|` in it: its reminder is taken off it, as any
/// other's. The same task in two accounts: the one dismissed is the one shown.
#[test]
fn a_tasks_reminder_goes_whatever_its_id() {
    let (mut s, ids) = in_two_accounts("reminders-task-ids");
    s.clock.now = NOW + 3000;
    for id in &ids {
        let task = quatrelle_model::pim::Task { uid: "a|b".into(), subject: "Call".into(), reminder: Some(NOW + 60), ..Default::default() };
        s.pim_mut(id).tasks.push(quatrelle_model::pim::StoredTask { task, ..Default::default() });
    }
    let due = |s: &Session| -> Vec<String> { s.due_reminders(NOW + 3000).into_iter().filter(|r| r.task).map(|r| r.account).collect() };
    assert_eq!(due(&s), ids);
    let kept = |s: &Session| [&ids[0], &ids[1]].map(|id| s.pim[id].tasks[0].task.reminder);
    s.run("reminders.dismiss", &json!({"key": format!("{}|a|b|{}", ids[1], NOW + 60)})).unwrap();
    assert_eq!((due(&s), kept(&s)), (ids[..1].to_vec(), [Some(NOW + 60), None]), "off on that account's task itself");
    s.run("reminders.dismiss", &json!({"key": format!("{}|a|b|{}", ids[0], NOW + 60)})).unwrap();
    assert_eq!((due(&s), kept(&s)), (Vec::new(), [None, None]));
    done(s);
}

/// A daily meeting, yesterday's and today's reminders dismissed, tomorrow's put off. Another
/// reminder chosen for all of them, today's rings; yesterday's is over, tomorrow's comes when asked.
#[test]
fn another_reminder_for_a_series_rings_for_what_is_to_come() {
    const DAY: i64 = 86_400;
    let (mut s, id) = exchange("reminders-series-changed", Vec::new(), Some("FREQ=DAILY"));
    s.pim_mut(&id).events[0].event.start -= DAY;
    s.pim_mut(&id).events[0].event.end -= DAY;
    s.clock.now = NOW + 3000;
    let key = |day: i64| format!("{id}|m-1|{}", NOW + 3600 + day * DAY);
    s.run("reminders.dismiss", &json!({})).unwrap();
    s.snooze_reminder(&key(1), NOW + 2 * DAY);
    assert!(rings(&s).is_empty() && s.prefs.reminders.len() == 3, "{:?}", s.prefs.reminders);
    s.run("event.update", &json!({"uid": "m-1", "reminder": 30})).unwrap();
    let due: Vec<String> = s.due_reminders(NOW + 3000).into_iter().map(|r| r.key).collect();
    assert_eq!(due, [key(0)]);
    assert_eq!(s.prefs.reminders.get(&key(1)), Some(&(NOW + 2 * DAY)));
    done(s);
}
