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
