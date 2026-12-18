// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The mail an invitation's answer goes in carries its calendar inline beside the text, as iMIP
//! says (RFC 6047 section 2.4), so Exchange takes it as a meeting's answer and not as a file.

use super::*;

#[test]
fn an_invitation_mails_its_calendar_inline() {
    let mut s = sample_session("invite-inline");
    let event = CalEvent {
        uid: "inline@example.com".into(),
        summary: "Planning".into(),
        start: NOW + 86_400,
        end: NOW + 86_400 + 3600,
        organizer: Some(Attendee { email: "ana@example.org".into(), name: "Ana".into(), ..Default::default() }),
        attendees: vec![me("NEEDS-ACTION")],
        ..Default::default()
    };
    deliver(&mut s, 1, ("Ana", "ana@example.org"), "REQUEST", &[event], NOW);
    s.take_jobs();
    s.run("invite.respond", &json!({"answer": "accepted"})).unwrap();
    let (method, raw) = sent_calendar(&s, "Sent", "Accepted: Planning");
    assert_eq!(method, "REPLY");
    assert!(raw.contains("Content-Type: multipart/alternative"), "{raw}");
    assert!(raw.contains("text/calendar; charset=\"utf-8\"; method=\"REPLY\""), "{raw}");
    assert!(!raw.contains("invite.ics") && !raw.contains("Content-Disposition"), "{raw}");
    assert!(raw.contains("METHOD:REPLY"), "{raw}");
}
