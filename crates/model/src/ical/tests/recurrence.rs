// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Recurrence rules that match nothing end, and one with a frequency RFC 5545 does not have
//! is no rule: the event still occurs at its start.

use super::*;

/// A rule nothing ever matches ends too, window or none (it went on for ever before: the
/// calendar froze on an invitation that had one).
#[test]
fn a_rule_nothing_matches_ends() {
    let mk = |rrule: &str, start: i64| CalEvent { uid: "r".into(), start, end: start + 3600, rrule: Some(rrule.into()), ..Default::default() };
    let mon = at(2026, 10, 5, 9, 0); // a Monday
    for never in
        ["FREQ=DAILY;BYSETPOS=2", "FREQ=WEEKLY;BYDAY=MO;BYSETPOS=2", "FREQ=DAILY;BYMONTH=2;BYMONTHDAY=30", "FREQ=DAILY;INTERVAL=1000000;BYSETPOS=5"]
    {
        assert_eq!(starts(&mk(never, mon), i64::MAX), Vec::<i64>::new(), "{never}");
        assert_eq!(starts(&mk(never, mon), mon + 400 * 86_400), Vec::<i64>::new(), "{never}");
    }
}

/// A rule with a frequency RFC 5545 doesn't have (`FREQ=FORTNIGHTLY`, typed as a rule of its own)
/// is no rule: the event still occurs at its start, as one with no `FREQ` at all does, rather
/// than not at all.
#[test]
fn an_unknown_frequency_is_no_rule() {
    let start = at(2026, 10, 5, 9, 0);
    for rule in ["FREQ=FORTNIGHTLY", "FREQ=;COUNT=3", "COUNT=3", "FREQ=DAILYX;INTERVAL=2"] {
        let e = CalEvent { uid: "u".into(), start, end: start + 1800, rrule: Some(rule.into()), ..Default::default() };
        assert_eq!(starts(&e, i64::MAX), vec![start], "{rule}");
        assert_eq!(occurrences(std::slice::from_ref(&e), start - 86_400, start + 86_400).len(), 1, "{rule}");
    }
    let daily = CalEvent { uid: "d".into(), start, end: start + 1800, rrule: Some("freq=daily;count=3".into()), ..Default::default() };
    assert_eq!(starts(&daily, i64::MAX).len(), 3, "a known one in any case");
}

/// A cancelled meeting is left out, unless the caller keeps it: a series called off then has its
/// occurrences, and an occurrence called off alone takes its place in its series whether it's
/// kept or not.
#[test]
fn cancelled_events_are_left_out_unless_kept() {
    let mon = at(2026, 10, 5, 9, 0);
    let series = CalEvent { uid: "s".into(), start: mon, end: mon + 3600, rrule: Some("FREQ=DAILY;COUNT=3".into()), ..Default::default() };
    let off_alone = CalEvent {
        recurrence_id: Some(mon + 86_400),
        start: mon + 86_400,
        end: mon + 86_400 + 3600,
        rrule: None,
        status: "CANCELLED".into(),
        ..series.clone()
    };
    let single = CalEvent { uid: "one".into(), start: mon + 7200, end: mon + 9000, status: "CANCELLED".into(), ..Default::default() };
    let events = [series.clone(), off_alone, single];
    let starts_of = |o: Vec<Occurrence>| o.iter().map(|o| (o.event, o.start)).collect::<Vec<_>>();
    let window = (mon - 86_400, mon + 10 * 86_400);
    assert_eq!(starts_of(occurrences(&events, window.0, window.1)), [(0, mon), (0, mon + 2 * 86_400)], "the cancelled ones left out");
    assert_eq!(
        starts_of(occurrences_keeping(&events, window.0, window.1, &|_| true)),
        [(0, mon), (2, mon + 7200), (1, mon + 86_400), (0, mon + 2 * 86_400)],
        "kept: in their places"
    );
    assert_eq!(starts_of(occurrences_keeping(&events, window.0, window.1, &|e| e.uid == "one")), [(0, mon), (2, mon + 7200), (0, mon + 2 * 86_400)]);
    let called_off = CalEvent { status: "CANCELLED".into(), ..series };
    assert!(occurrences(std::slice::from_ref(&called_off), window.0, window.1).is_empty());
    assert_eq!(occurrences_keeping(&[called_off], window.0, window.1, &|_| true).len(), 3, "a series called off, kept");
}
