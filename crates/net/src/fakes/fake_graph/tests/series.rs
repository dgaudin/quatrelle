// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A repeating event's occurrences against the fake Graph: one deleted here is deleted there,
//! and those the series has lost there are read as taken out.

use quatrelle_model::pim::{Pim, StoredEvent};

use super::*;

mod shared_copies;

/// 2026-11-02 09:00 UTC, a Monday: the weekly series' first occurrence.
const FIRST: i64 = 1_793_610_000;
const WEEK: i64 = 7 * 86_400;

/// The fake with a weekly series of six on Mondays at 09:00 UTC (`EV-weekly`), its occurrences
/// listed as Graph lists its instances: the third moved two hours later, the fifth lost already.
fn weekly() -> Data {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    let at = |t: i64| serde_json::json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    d.events.push(serde_json::json!({
        "id": "EV-weekly", "iCalUId": "weekly-1", "calendar": "CAL1", "subject": "Stand-up", "changeKey": "ck1",
        "start": at(FIRST), "end": at(FIRST + 1800),
        "recurrence": {"pattern": {"type": "weekly", "interval": 1, "daysOfWeek": ["monday"], "firstDayOfWeek": "sunday"},
            "range": {"type": "numbered", "startDate": "2026-11-02", "numberOfOccurrences": 6}},
    }));
    let instances = (0..6)
        .filter(|n| *n != 4)
        .map(|n| {
            let original = FIRST + n * WEEK;
            let start = if n == 2 { original + 2 * 3600 } else { original };
            serde_json::json!({"id": format!("EV-weekly-{}", n + 1), "start": at(start), "originalStart": quatrelle_model::dates::utc_stamp(original)})
        })
        .collect();
    d.instances.push(("EV-weekly".into(), instances));
    d.cancelled.push(("EV-weekly".into(), "OID.EV-weekly.2026-11-30".into()));
    d
}

/// One occurrence deleted here (the second), and one moved there (the third): each deleted on
/// the server, its instance found by when the series started it. The fifth, lost there already,
/// is read as taken out and asks for nothing more; read again, the series keeps all three out,
/// and nothing more is deleted.
#[test]
fn occurrences_deleted_here_are_deleted_on_graph_and_stay_out() {
    let server = serve(weekly());
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let first = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    assert!(first.errors.is_empty(), "{:?}", first.errors);
    let series = first.events.iter().find(|e| e.href == "EV-weekly").unwrap().clone();
    assert_eq!(series.event.exdates, [FIRST + 4 * WEEK], "lost there, out here");
    let mut changed = StoredEvent { dirty: true, ..series };
    changed.event.exdates.extend([FIRST + WEEK, FIRST + 2 * WEEK]);
    let pim = Pim { events: vec![changed], ..Default::default() };
    let second = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert!(second.errors.is_empty(), "{:?}", second.errors);
    {
        let d = server.data.lock().unwrap();
        let left: Vec<&str> = d.instances[0].1.iter().filter_map(|o| o["id"].as_str()).collect();
        assert_eq!(left, ["EV-weekly-1", "EV-weekly-4", "EV-weekly-6"]);
        let deletes: Vec<&String> = d.calls.iter().filter(|c| c.starts_with("DELETE")).collect();
        assert_eq!(deletes.len(), 2, "{deletes:?}");
    }
    let back = second.events.iter().find(|e| e.href == "EV-weekly").unwrap();
    let mut out = back.event.exdates.clone();
    out.sort_unstable();
    assert_eq!(out, [FIRST + WEEK, FIRST + 2 * WEEK, FIRST + 4 * WEEK]);
    // Read again: still out, and nothing more deleted.
    let third = crate::graph_pim::sync(&c, &Pim { events: vec![back.clone()], ..Default::default() }, FIRST).unwrap();
    assert_eq!(third.events.iter().find(|e| e.href == "EV-weekly").unwrap().event.exdates.len(), 3);
    assert_eq!(server.data.lock().unwrap().calls.iter().filter(|c| c.starts_with("DELETE")).count(), 2);
}

/// An occurrence taken out here that the server has no instance of (gone already, unlisted) is
/// done, not an error at every sync; nothing else of the series is deleted.
#[test]
fn an_occurrence_already_gone_on_graph_is_done() {
    let mut d = weekly();
    d.instances[0].1.retain(|o| o["id"] != "EV-weekly-2");
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    let mut changed = StoredEvent { dirty: true, ..read.events.iter().find(|e| e.href == "EV-weekly").unwrap().clone() };
    changed.event.exdates.push(FIRST + WEEK);
    let sync = crate::graph_pim::sync(&c, &Pim { events: vec![changed], ..Default::default() }, FIRST - 86_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    assert_eq!(sync.pushed_events.len(), 1);
    let d = server.data.lock().unwrap();
    assert!(!d.calls.iter().any(|c| c.starts_with("DELETE")), "{:?}", d.calls);
    assert_eq!(d.instances[0].1.len(), 4);
}

/// Changed occurrences on Graph: an occurrence changed in Outlook (the fourth, an hour later in Room 2) is
/// read as that occurrence of the series, by when the series started it, with the series' uid;
/// an occurrence changed here (the second, moved and renamed) changes its instance there, not a
/// new event beside the series, and comes back as the series' changed occurrence. One changed
/// here that the series there has lost is left to the server's copy.
#[test]
fn changed_occurrences_go_both_ways_through_graph() {
    let mut d = weekly();
    let at = |t: i64| serde_json::json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    let fourth = FIRST + 3 * WEEK;
    let changed = d.instances[0].1.iter_mut().find(|o| o["id"] == "EV-weekly-4").unwrap();
    for (k, v) in [
        ("type", serde_json::json!("exception")),
        ("iCalUId", serde_json::json!("its-own")),
        ("subject", serde_json::json!("Stand-up (Room 2)")),
        ("start", at(fourth + 3600)),
        ("end", at(fourth + 5400)),
        ("changeKey", serde_json::json!("ck-4")),
    ] {
        changed[k] = v;
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    let parts: Vec<&StoredEvent> = read.events.iter().filter(|e| e.event.uid == "weekly-1").collect();
    assert_eq!(parts.len(), 2, "{parts:?}");
    let four = parts.iter().find(|e| e.event.recurrence_id.is_some()).unwrap();
    assert_eq!((four.event.recurrence_id, four.event.start, four.href.as_str()), (Some(fourth), fourth + 3600, "EV-weekly-4"));
    assert_eq!((four.event.summary.as_str(), four.event.rrule.as_deref()), ("Stand-up (Room 2)", None));
    // The second changed here.
    let series = read.events.iter().find(|e| e.href == "EV-weekly").unwrap().clone();
    let second = FIRST + WEEK;
    let mut moved = StoredEvent { href: String::new(), etag: String::new(), dirty: true, ..series.clone() };
    moved.event = quatrelle_model::ical::CalEvent {
        recurrence_id: Some(second),
        rrule: None,
        exdates: Vec::new(),
        summary: "Stand-up (moved)".into(),
        start: second + 1800,
        end: second + 3600,
        ..series.event.clone()
    };
    // And one the series there has lost (the fifth).
    let lost = StoredEvent {
        event: quatrelle_model::ical::CalEvent { recurrence_id: Some(FIRST + 4 * WEEK), start: FIRST + 4 * WEEK, ..moved.event.clone() },
        ..moved.clone()
    };
    let refused = quatrelle_model::pim::RefusedChange::of(&lost);
    let pim = Pim { events: vec![series, moved, lost], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert!(sync.errors.len() == 1 && sync.errors[0].contains("the server's copy is kept"), "said once: {:?}", sync.errors);
    assert_eq!((refused.uid.as_str(), refused.recurrence_id), ("weekly-1", Some(FIRST + 4 * WEEK)));
    assert_eq!(sync.refused_changes, [refused], "the lost one left to the server's copy");
    {
        let d = server.data.lock().unwrap();
        assert!(!d.calls.iter().any(|c| c.starts_with("POST /me/calendars")), "no new event: {:?}", d.calls);
        assert_eq!(d.events.len(), 1);
        let two = d.instances[0].1.iter().find(|o| o["id"] == "EV-weekly-2").unwrap();
        assert_eq!((two["subject"].as_str(), two["type"].as_str()), (Some("Stand-up (moved)"), Some("exception")));
    }
    let stored = sync.pushed_events.iter().find(|e| e.event.recurrence_id == Some(second)).unwrap();
    assert_eq!(stored.href, "EV-weekly-2");
    let back = sync.events.iter().find(|e| e.event.uid == "weekly-1" && e.event.recurrence_id == Some(second)).unwrap();
    assert_eq!((back.event.summary.as_str(), back.event.start), ("Stand-up (moved)", second + 1800));
}

/// An occurrence of an accepted series that its organizer moved waits for the user's answer again:
/// read with its own answer (`responseStatus`), never the series'.
#[test]
fn a_moved_occurrence_shows_its_own_answer_through_graph() {
    let mut d = weekly();
    let organizer = serde_json::json!({"emailAddress": {"name": "Ana Lima", "address": "ana@contoso.example"}});
    d.events[0]["organizer"] = organizer.clone();
    d.events[0]["responseStatus"] = serde_json::json!({"response": "accepted"});
    let fourth = FIRST + 3 * WEEK;
    let at = |t: i64| serde_json::json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    let moved = d.instances[0].1.iter_mut().find(|o| o["id"] == "EV-weekly-4").unwrap();
    for (k, v) in [
        ("type", serde_json::json!("exception")),
        ("subject", serde_json::json!("Stand-up")),
        ("start", at(fourth + 3600)),
        ("end", at(fourth + 5400)),
        ("organizer", organizer),
        ("responseStatus", serde_json::json!({"response": "notResponded"})),
    ] {
        moved[k] = v;
    }
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let read = crate::graph_pim::sync(&c, &Pim::default(), FIRST - 86_400).unwrap();
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    let answer = |at: Option<i64>| read.events.iter().find(|e| e.event.recurrence_id == at).map(|e| e.event.my_answer.clone());
    assert_eq!(answer(None).as_deref(), Some("ACCEPTED"), "the series");
    assert_eq!(answer(Some(fourth)).as_deref(), Some("NEEDS-ACTION"), "the moved occurrence");
}

/// Review 1.8, Z1-1: a series the server fails on (HTTP 500 to its master asked with its changed
/// occurrences) is said and left as listed, the rest read; what the sync sent is said all the
/// same, so an appointment made here isn't made twice. Failing once it sent (the contacts not
/// read), what it did is said still, nothing read (`partial`); nothing done, the failure.
#[test]
fn a_series_the_server_fails_on_loses_nothing_sent() {
    let mut d = weekly();
    d.series_refused = Some(500);
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let new = |uid: &str, at: i64| StoredEvent {
        calendar: "CAL1".into(),
        dirty: true,
        event: quatrelle_model::ical::CalEvent { uid: uid.into(), summary: "Review".into(), start: at, end: at + 3600, ..Default::default() },
        ..Default::default()
    };
    let made = || server.data.lock().unwrap().calls.iter().filter(|c| c.starts_with("POST /me/calendars/")).count();
    let pim = Pim { events: vec![new("made-here", FIRST + 3600)], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_400).unwrap();
    assert_eq!(sync.pushed_events.len(), 1, "{:?}", sync.errors);
    assert!(sync.errors.iter().any(|e| e.contains("Stand-up")), "the series said: {:?}", sync.errors);
    assert!(!sync.partial && sync.events.iter().any(|e| e.href == "EV-weekly"), "the rest read");
    // As the engine keeps it: sent, nothing made twice.
    crate::graph_pim::sync(&c, &Pim { events: sync.pushed_events.clone(), ..Default::default() }, FIRST - 86_000).unwrap();
    assert_eq!(made(), 1);
    // Failing once it sent: what it sent is said, nothing read.
    server.data.lock().unwrap().forbid.push("GET /me/contacts".into());
    let pim = Pim { events: vec![new("made-later", FIRST + 7200)], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 85_000).unwrap();
    assert!(sync.partial && sync.calendars.is_none() && sync.events.is_empty(), "nothing read");
    assert_eq!((sync.pushed_events.len(), sync.errors.is_empty()), (1, false), "{:?}", sync.errors);
    assert_eq!(made(), 2);
    // Nothing sent: the failure, as it was.
    assert!(crate::graph_pim::sync(&c, &Pim::default(), FIRST - 84_000).is_err());
}
