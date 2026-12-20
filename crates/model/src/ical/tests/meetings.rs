// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The id of a Teams meeting rides on the event in its own file and never in an invitation; its
//! conference is written with its label.

use super::*;
use crate::pim::teams::{TEAMS_CONFERENCE_LABEL, TEAMS_MEETING_ID_MAX, valid_teams_meeting_id};

const ID: &str = "MSpkYzE3Njc0Yy04MWQ5";

fn teams_event(id: &str) -> CalEvent {
    CalEvent {
        uid: "u1".into(),
        summary: "Budget".into(),
        start: 1_795_165_200,
        end: 1_795_168_800,
        teams_meeting_id: Some(id.into()),
        ..Default::default()
    }
}

/// A calendar text with this event line, with or without a method.
fn text_with(method: &str, line: &str) -> String {
    format!("BEGIN:VCALENDAR\r\n{method}BEGIN:VEVENT\r\nUID:j\r\nDTSTART:20261016T140000Z\r\n{line}END:VEVENT\r\nEND:VCALENDAR\r\n")
}

#[test]
fn the_teams_id_round_trips_in_the_events_own_file() {
    let text = write(&[teams_event(ID)], None, 0);
    assert!(text.contains(&format!("X-QUATRELLE-TEAMS-ID:{ID}\r\n")), "{text}");
    let back = parse(&text, 0);
    let e = back.events.first().expect("one event");
    assert_eq!(e.teams_meeting_id.as_deref(), Some(ID));
    assert!(e.extra.is_empty(), "{:?}", e.extra);
}

#[test]
fn an_invitation_never_carries_or_brings_the_teams_id() {
    for m in ["REQUEST", "REPLY", "CANCEL"] {
        let out = write(&[teams_event(ID)], Some(m), 0);
        assert!(!out.contains("X-QUATRELLE-TEAMS-ID"), "{m}: {out}");
    }
    let ics = text_with("METHOD:REQUEST\r\n", &format!("X-QUATRELLE-TEAMS-ID:{ID}\r\n"));
    let cal = parse(&ics, 0);
    let e = cal.events.first().expect("one event");
    assert_eq!(e.teams_meeting_id, None);
    assert!(e.extra.iter().all(|x| !x.contains("TEAMS-ID")), "{:?}", e.extra);
    let own = text_with("", &format!("X-QUATRELLE-TEAMS-ID:{ID}\r\n"));
    assert_eq!(parse(&own, 0).events.first().and_then(|e| e.teams_meeting_id.as_deref()), Some(ID), "a file without a method is the user's own");
}

#[test]
fn an_implausible_teams_id_is_dropped_when_read() {
    for junk in ["a b".to_string(), "x".repeat(TEAMS_MEETING_ID_MAX + 1), "a?b".to_string(), String::new()] {
        let cal = parse(&text_with("", &format!("X-QUATRELLE-TEAMS-ID:{junk}\r\n")), 0);
        let e = cal.events.first().expect("one event");
        assert_eq!(e.teams_meeting_id, None, "{junk}");
        assert!(e.extra.iter().all(|x| !x.contains("TEAMS-ID")), "{junk}: {:?}", e.extra);
    }
    assert!(valid_teams_meeting_id("a/b+c="));
    let cal = parse(&text_with("", "X-QUATRELLE-TEAMS-ID:a/b+c=\r\n"), 0);
    assert_eq!(cal.events.first().and_then(|e| e.teams_meeting_id.as_deref()), Some("a/b+c="));
    // The longest kept.
    let longest = "x".repeat(TEAMS_MEETING_ID_MAX);
    let cal = parse(&text_with("", &format!("X-QUATRELLE-TEAMS-ID:{longest}\r\n")), 0);
    assert_eq!(cal.events.first().and_then(|e| e.teams_meeting_id.as_deref()), Some(longest.as_str()));
}

/// An id that can't be one is never written, not even in the event's own file.
#[test]
fn an_implausible_teams_id_is_never_written() {
    for junk in ["a b", "a?b", ""] {
        let text = write(&[teams_event(junk)], None, 0);
        assert!(!text.contains("X-QUATRELLE-TEAMS-ID"), "{junk:?}: {text}");
    }
}

#[test]
fn the_conference_of_a_teams_meeting_is_written_with_its_label() {
    let link = "https://teams.microsoft.com/meet/1";
    let e = CalEvent { conference: Conference::new(link, TEAMS_CONFERENCE_LABEL), ..teams_event(ID) };
    let text = write(&[e], None, 0);
    let unfolded = text.replace("\r\n ", "");
    assert!(unfolded.contains(&format!("CONFERENCE;VALUE=URI;FEATURE=AUDIO,VIDEO;LABEL=Microsoft Teams:{link}\r\n")), "{unfolded}");
}

/// A Teams meeting that Exchange Online makes is the server's business: nothing of it is written in
/// a calendar text, and it is not read back from one.
#[test]
fn the_online_mark_is_never_written_in_icalendar() {
    let e = CalEvent { teams_online: true, ..teams_event(ID) };
    let text = write(&[e], None, 0);
    assert!(!text.to_ascii_lowercase().contains("online"), "{text}");
    assert!(!parse(&text, 0).events.iter().any(|e| e.teams_online));
}

/// What moves a meeting for its guests: its start, its end, all day, its rule or its added days;
/// not its title, place or notes.
#[test]
fn moved_for_guests_by_time_and_repetition_alone() {
    let base = CalEvent { uid: "m".into(), start: 1000, end: 4600, rrule: Some("FREQ=WEEKLY".into()), ..Default::default() };
    let cases: [(&str, CalEvent, bool); 8] = [
        ("place alone", CalEvent { location: "Room 2".into(), summary: "New".into(), ..base.clone() }, false),
        ("start", CalEvent { start: 1800, ..base.clone() }, true),
        ("end alone", CalEvent { end: 5000, ..base.clone() }, true),
        ("all day", CalEvent { all_day: true, ..base.clone() }, true),
        ("rule", CalEvent { rrule: Some("FREQ=DAILY".into()), ..base.clone() }, true),
        ("rule off", CalEvent { rrule: None, ..base.clone() }, true),
        ("added days", CalEvent { rdates: vec![9000], ..base.clone() }, true),
        ("same", base.clone(), false),
    ];
    for (what, new, moved) in cases {
        assert_eq!(moved_for_guests(&base, &new), moved, "{what}");
    }
}

/// Asking again leaves the user's own place (any case, `mailto:` or not) and a delegating
/// guest's alone.
#[test]
fn ask_guests_again_spares_the_users_place_and_delegators() {
    let at = |email: &str, partstat: &str| Attendee { email: email.into(), partstat: partstat.into(), ..Default::default() };
    let mut e = CalEvent {
        attendees: vec![
            at("MailTo:Me@X.example", "ACCEPTED"),
            at("zoe@x.example", "ACCEPTED"),
            at("sam@x.example", "DELEGATED"),
            at("MAILTO:bob@x.example", "DECLINED"),
        ],
        ..Default::default()
    };
    ask_guests_again(&mut e, &["me@x.example".to_string()]);
    let got: Vec<(&str, bool)> = e.attendees.iter().map(|a| (a.partstat.as_str(), a.rsvp)).collect();
    assert_eq!(got, [("ACCEPTED", false), ("NEEDS-ACTION", true), ("DELEGATED", false), ("NEEDS-ACTION", true)]);
}
