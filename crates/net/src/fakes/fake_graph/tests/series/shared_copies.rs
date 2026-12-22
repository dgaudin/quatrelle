// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A meeting in the user's calendar and in a colleague's opened here (Graph): an occurrence
//! changed in the user's calendar goes to the user's series, never asked of the colleague's; a
//! change the server refuses for want of rights is said once and given up.

use quatrelle_model::pim::shared_calendar_id;

use super::*;

const ANA: &str = "ana@contoso.example";

/// The weekly series in the user's calendar and in Ana's (which the user may only read), with a
/// review of Ana's own.
fn with_anas() -> Data {
    let mut d = weekly();
    d.others = vec![(ANA.into(), false)];
    let mut hers = d.events[0].clone();
    hers["id"] = serde_json::json!("A1");
    hers["calendar"] = serde_json::json!(format!("user:{ANA}"));
    d.events.push(hers);
    let at = |t: i64| serde_json::json!({"dateTime": quatrelle_model::dates::utc_date_time(t), "timeZone": "UTC"});
    d.events.push(serde_json::json!({"id": "A2", "iCalUId": "review-1", "calendar": format!("user:{ANA}"), "subject": "Ana's review",
        "start": at(FIRST + 3600), "end": at(FIRST + 7200)}));
    d
}

/// The second Monday moved here, in the user's calendar, Ana's series listed first: the instance
/// of the user's series changes, nothing of Ana's is asked for.
#[test]
fn an_occurrence_changed_here_goes_to_ones_own_series_through_graph() {
    let server = serve(with_anas());
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let pim = Pim { shared: vec![ANA.into()], ..Default::default() };
    let read = crate::graph_pim::sync(&c, &pim, FIRST - 86_400).unwrap();
    assert!(read.errors.is_empty(), "{:?}", read.errors);
    let ana = shared_calendar_id(ANA);
    let hers = read.events.iter().find(|e| e.calendar == ana && e.event.uid == "weekly-1").cloned().expect("Ana's copy read");
    let mine = read.events.iter().find(|e| e.href == "EV-weekly").cloned().unwrap();
    let second = FIRST + WEEK;
    let moved = StoredEvent {
        href: String::new(),
        etag: String::new(),
        dirty: true,
        event: quatrelle_model::ical::CalEvent {
            recurrence_id: Some(second),
            rrule: None,
            exdates: Vec::new(),
            summary: "Stand-up (moved)".into(),
            start: second + 1800,
            end: second + 3600,
            ..mine.event.clone()
        },
        ..mine.clone()
    };
    let pim = Pim { events: vec![hers, mine, moved], ..pim };
    let sync = crate::graph_pim::sync(&c, &pim, FIRST - 86_000).unwrap();
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
    let d = server.data.lock().unwrap();
    assert!(!d.calls.iter().any(|c| c.contains("/users/") && !c.starts_with("GET")), "nothing asked of Ana's: {:?}", d.calls);
    let two = d.instances[0].1.iter().find(|o| o["id"] == "EV-weekly-2").unwrap();
    assert_eq!(two["subject"].as_str(), Some("Stand-up (moved)"));
}

/// A change to Ana's review (the user may only read her calendar, the server refuses it): said
/// once and given up, her review read again as the server has it.
#[test]
fn a_change_refused_for_want_of_rights_is_given_up_through_graph() {
    let server = serve(with_anas());
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let pim = Pim { shared: vec![ANA.into()], ..Default::default() };
    let read = crate::graph_pim::sync(&c, &pim, FIRST - 86_400).unwrap();
    let mut review = read.events.iter().find(|e| e.event.uid == "review-1").cloned().expect("Ana's review read");
    review.event.summary = "Ana's review (moved)".into();
    review.dirty = true;
    let refused = quatrelle_model::pim::RefusedChange::of(&review);
    assert_eq!(refused.calendar, quatrelle_model::pim::shared_calendar_id(ANA));
    let sync = crate::graph_pim::sync(&c, &Pim { events: vec![review], ..pim }, FIRST - 86_000).unwrap();
    assert_eq!(sync.refused_changes, [refused], "given up, Ana's copy");
    assert_eq!(sync.errors.len(), 1, "said once: {:?}", sync.errors);
    assert!(sync.errors[0].contains("ErrorAccessDenied") && sync.errors[0].contains("the server's copy is kept"), "{:?}", sync.errors);
    let back = sync.events.iter().find(|e| e.event.uid == "review-1").map(|e| e.event.summary.as_str());
    assert_eq!(back, Some("Ana's review"), "read again as the server has it");
}
