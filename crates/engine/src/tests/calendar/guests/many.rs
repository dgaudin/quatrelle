// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting is saved with all its guests, past 200 too. They were cut to 200 in
//! each list, and the rest taken off the meeting on the server as it was saved again. A list
//! longer than a server's lists are read with (500 each) is refused, not cut, unless it is the
//! list the meeting has: the form sends its lists whole at each save (adapted from upstream
//! 9243904a).

use super::*;

#[test]
fn a_meeting_keeps_every_guest() {
    let mut s = sample_session("many-guests");
    let list = |n: usize| (0..n).map(|i| format!("guest{i}@example.org")).collect::<Vec<_>>().join(", ");
    for key in ["attendees", "optional"] {
        let p = json!({"summary": "All hands", "start": "2026-10-22T09:00", "end": "2026-10-22T10:00", key: list(300)});
        let uid = s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
        assert_eq!(s.find_event(&uid).unwrap().1.event.attendees.len(), 300, "{key}");
        let p = json!({"uid": uid, key: list(450)});
        s.run("event.update", &p).unwrap();
        assert_eq!(s.find_event(&uid).unwrap().1.event.attendees.len(), 450, "{key}");
        let p = json!({"summary": "Everyone", "start": "2026-10-22T09:00", "end": "2026-10-22T10:00", key: list(501)});
        assert!(matches!(s.run("event.create", &p), Err(CmdError::Params(_))), "{key}");
    }
    done(s);
}

/// A meeting that has more guests in a list than one is given with (brought by a calendar server,
/// a file): saved with that very list, as the form sends it whatever was changed, it keeps them
/// all; a list changed so is refused.
#[test]
fn a_meeting_with_a_long_list_is_saved_with_it() {
    let mut s = sample_session("long-list");
    let list = |n: usize| (0..n).map(|i| format!("guest{i}@example.org")).collect::<Vec<_>>();
    let p = json!({"summary": "All hands", "start": "2026-10-22T09:00", "end": "2026-10-22T10:00", "attendees": "first@example.org"});
    let uid = s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string();
    let guests: Vec<quatrelle_model::ical::Attendee> = list(600)
        .into_iter()
        .map(|email| quatrelle_model::ical::Attendee { email, partstat: "NEEDS-ACTION".into(), rsvp: true, ..Default::default() })
        .collect();
    for e in s.pim.values_mut().flat_map(|p| p.events.iter_mut()).filter(|e| e.event.uid == uid) {
        e.event.attendees.clone_from(&guests);
    }
    let p = json!({"uid": uid, "summary": "All hands, moved", "attendees": list(600).join(", ")});
    s.run("event.update", &p).unwrap();
    let (_, e) = s.find_event(&uid).unwrap();
    assert_eq!((e.event.summary.as_str(), e.event.attendees.len()), ("All hands, moved", 600));
    let mut other = list(600);
    other[599] = "someone@example.org".into();
    let p = json!({"uid": uid, "attendees": other.join(", ")});
    assert!(matches!(s.run("event.update", &p), Err(CmdError::Params(_))));
    done(s);
}
