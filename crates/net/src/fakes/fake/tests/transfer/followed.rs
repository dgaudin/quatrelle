// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A flagged message sent to another account keeps its days, its title and its reminder: on the
//! server that has a place for them, on this computer otherwise, and that is said.

use super::session::Played;
use super::*;
use crate::fakes::fake_ews::FollowUp;

const START: &str = "2026-10-20T00:00:00Z";
const DUE: &str = "2026-10-23T00:00:00Z";
const RINGS: &str = "2026-10-22T07:30:00Z";
const TITLE: &str = "Call Zoe back";
const HERE_ONLY: &str = "1 messages keep the title or reminder of their follow-up on this computer only: Microsoft 365 has no place for them";

fn at(s: &str) -> i64 {
    quatrelle_jmap::utc_date(s).unwrap()
}

fn as_exchange_keeps_it() -> FollowUp {
    let local = |s: &str| Some(quatrelle_jmap::utc_date_string(crate::system_zone().to_utc(at(s))));
    FollowUp {
        start: Some(START.into()),
        due: Some(DUE.into()),
        common_start: local(START),
        common_end: local(DUE),
        reminder_set: true,
        reminder_time: Some(RINGS.into()),
        reminder_signal: Some(RINGS.into()),
        title: Some(TITLE.into()),
        ..Default::default()
    }
}

/// The one message of `a1`'s Inbox moved to Work of `a2`, listed there.
fn moved(p: &mut Played, store: &Store, from: &Peer) -> Summary {
    p.send_all("a1", "mail.move");
    p.until("gone there", |_, _| from.held(store, "INBOX").is_empty());
    p.until("listed there", |_, _| keys(store, "a2", "Work").len() == 1);
    store.load_folder("a2", "Work").unwrap().messages.remove(0)
}

/// What the session shows of a message's follow-up: its days, its reminder, its title.
fn shown(p: &Played, m: &Summary) -> (Option<i64>, Option<i64>, Option<i64>, Option<String>) {
    let s = &p.session;
    (s.follow_up_start(m), s.follow_up_due_any(m), s.follow_up_reminder(m), s.follow_up_title(m).map(str::to_string))
}

fn all_of_it() -> (Option<i64>, Option<i64>, Option<i64>, Option<String>) {
    (Some(at(START) / 86_400), Some(at(DUE) / 86_400), Some(at(RINGS)), Some(TITLE.into()))
}

#[test]
fn a_follow_up_goes_from_exchange_to_microsoft_365() {
    let store = store("followed-ews-graph");
    let (from, to) = (Peer::new(Kind::Ews, "a1"), Peer::new(Kind::Graph, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "one"), true);
    if let Server::Ews(s) = &from.server {
        let i = &mut s.data.lock().unwrap().items[0];
        (i.flagged, i.follow_up) = (true, as_exchange_keeps_it());
    }
    let mut p = Played::open(&store, &[&from, &to]);
    let m = moved(&mut p, &store, &from);
    let Server::Graph(s) = &to.server else { return };
    let there = s.data.lock().unwrap().messages.iter().find(|m| m.flagged).cloned().expect("flagged there");
    let day = |d: &Option<String>| d.as_deref().map(|d| d[..19].to_string());
    assert_eq!((day(&there.start).as_deref(), day(&there.due).as_deref()), (Some("2026-10-20T00:00:00"), Some("2026-10-23T00:00:00")));
    assert_eq!(shown(&p, &m), all_of_it());
    assert!(p.session.notices.iter().any(|n| n.text == HERE_ONLY), "{:?}", p.session.notices);
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

#[test]
fn a_follow_up_goes_from_microsoft_365_to_exchange() {
    let store = store("followed-graph-ews");
    let (from, to) = (Peer::new(Kind::Graph, "a1"), Peer::new(Kind::Ews, "a2"));
    from.deliver(&store, "INBOX", &mail("one", "one"), true);
    if let Server::Graph(s) = &from.server {
        let m = &mut s.data.lock().unwrap().messages[0];
        (m.flagged, m.start, m.due) = (true, Some("2026-10-20T00:00:00".into()), Some("2026-10-23T00:00:00".into()));
    }
    let mut p = Played::open(&store, &[&from, &to]);
    // What Microsoft 365 has no place for, given here.
    let id = store.load_folder("a1", "INBOX").unwrap().messages[0].follow_up_id();
    p.session.prefs.follow_up_title.insert(id.clone(), TITLE.into());
    p.session.prefs.follow_up_reminder.insert(id.clone(), at(RINGS));
    let m = moved(&mut p, &store, &from);
    let Server::Ews(s) = &to.server else { return };
    let there = s.data.lock().unwrap().items.iter().find(|i| i.flagged).cloned().expect("flagged there");
    assert_eq!(there.follow_up, as_exchange_keeps_it());
    assert_eq!(shown(&p, &m), all_of_it());
    // Exchange has them now: taken off there, they don't come back from here.
    assert!(!p.session.prefs.follow_up_title.contains_key(&id) && !p.session.prefs.follow_up_reminder.contains_key(&id));
    assert!(p.session.notices.iter().all(|n| !n.text.contains("on this computer only")), "{:?}", p.session.notices);
    drop(p);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Marked complete, it stays so, with the day it was done.
#[test]
fn a_follow_up_marked_complete_stays_so() {
    for (one, other) in [(Kind::Ews, Kind::Graph), (Kind::Graph, Kind::Ews)] {
        let what = format!("{one:?} to {other:?}");
        let store = store(&format!("followed-done-{one:?}"));
        let (from, to) = (Peer::new(one, "a1"), Peer::new(other, "a2"));
        from.deliver(&store, "INBOX", &mail("one", "one"), true);
        match &from.server {
            Server::Ews(s) => {
                let i = &mut s.data.lock().unwrap().items[0];
                (i.complete, i.complete_time) = (true, Some("2026-10-14T10:00:00Z".into()));
            }
            Server::Graph(s) => s.data.lock().unwrap().messages[0].complete = Some("2026-10-14T10:00:00".into()),
            _ => {}
        }
        let mut p = Played::open(&store, &[&from, &to]);
        let was = store.load_folder("a1", "INBOX").unwrap().messages.remove(0);
        let done = p.session.follow_up_done(&was);
        assert!(done.is_some(), "{what}");
        let m = moved(&mut p, &store, &from);
        assert!(m.flags.follow_up_complete() && !m.flags.flagged, "{what}: {:?}", m.flags);
        if other == Kind::Ews {
            assert_eq!(p.session.follow_up_done(&m), done, "{what}");
        }
        drop(p);
        let _ = std::fs::remove_dir_all(store.root());
    }
}
