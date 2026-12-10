// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The link of an appointment's Talk meeting: kept in its own file, never sent, found by Join.

use super::*;

const LINK: &str = "https://cloud.example.org/call/abcd1234";

fn talk_event(link: &str) -> CalEvent {
    CalEvent { uid: "t1".into(), start: 1_792_000_000, end: 1_792_003_600, talk_link: Some(link.into()), ..Default::default() }
}

#[test]
fn talk_link_round_trips() {
    let out = write(&[talk_event(LINK)], None, 1_791_979_200);
    assert!(out.contains(&format!("X-QUATRELLE-TALK-LINK:{LINK}")), "{out}");
    let back = parse(&out, 0);
    let e = back.events.first().expect("one event");
    assert_eq!(e.talk_link.as_deref(), Some(LINK));
    assert!(e.extra.is_empty(), "{:?}", e.extra);
}

#[test]
fn an_invitation_leaves_the_talk_link_out() {
    for m in ["REQUEST", "REPLY", "CANCEL"] {
        let out = write(&[talk_event(LINK)], Some(m), 1_791_979_200);
        assert!(!out.contains("X-QUATRELLE-TALK-LINK"), "{m}: {out}");
    }
}

#[test]
fn a_junk_talk_link_is_not_read() {
    for junk in ["http://cloud.example.org/call/abcd1234", "https://cloud.example.org/call/a/../b", "javascript:alert(1)", "https://x.example/", ""] {
        let ics = format!("BEGIN:VEVENT\r\nUID:j\r\nDTSTART:20261016T140000Z\r\nX-QUATRELLE-TALK-LINK:{junk}\r\nEND:VEVENT\r\n");
        let cal = parse(&ics, 0);
        let e = cal.events.first().expect("one event");
        assert_eq!(e.talk_link, None, "{junk}");
    }
}

#[test]
fn a_strangers_invitation_brings_no_talk_link() {
    for organizer in ["ORGANIZER:mailto:boss@elsewhere.example\r\n", "ORGANIZER:\r\n", ""] {
        let ics = format!(
            "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:j\r\nDTSTART:20261016T140000Z\r\n{organizer}X-QUATRELLE-TALK-LINK:{LINK}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
        );
        assert_eq!(parse(&ics, 0).events.first().expect("one event").talk_link, None, "{organizer:?}");
    }
    let file = format!(
        "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:j\r\nDTSTART:20261016T140000Z\r\nX-QUATRELLE-TALK-LINK:{LINK}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    );
    assert_eq!(parse(&file, 0).events.first().and_then(|e| e.talk_link.as_deref()), Some(LINK), "a file without a method is the user's own");
}

#[test]
fn join_finds_a_talk_link_in_the_notes() {
    let e = CalEvent { description: format!("Agenda\n{LINK}\nBye"), ..Default::default() };
    assert_eq!(e.join_link().as_deref(), Some(LINK));
    assert!(is_meeting_link(LINK));
    assert!(!is_meeting_link("https://cloud.example.org/apps/files/"));
}
