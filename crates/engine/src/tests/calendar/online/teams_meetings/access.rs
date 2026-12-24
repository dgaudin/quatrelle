// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: who comes in to a Teams meeting directly, and who presents.

use quatrelle_model::pim::teams::{Lobby, MeetingAccess};

use super::*;

/// A choice isn't written yet: it is refused with the meeting, not made without a word.
#[test]
fn a_choice_that_cant_be_made_is_refused() {
    let mut s = signed_in("teams-access-refused");
    let add = |access: Value| {
        let calendar = quatrelle_model::pim::LOCAL;
        json!({"add": {"summary": "Offer", "start": "2026-12-28T10:00", "account": "sample", "calendar": calendar, "access": access}})
    };
    for bad in [json!({"lobby": "all"}), json!("everyone"), json!([])] {
        assert!(matches!(s.run("event.teamsMeeting", &add(bad.clone())), Err(CmdError::Params(_))), "{bad}");
    }
    assert!(matches!(s.run("event.teamsMeeting", &add(json!({"lobby": "everyone"}))), Err(CmdError::Disabled(_))));
    assert!(teams_jobs(&mut s).is_empty());
    for none in [json!(null), json!({}), json!({"lobby": null, "presenters": null})] {
        assert!(s.run("event.teamsMeeting", &add(none)).unwrap()["ask"].is_u64());
        let jobs = teams_jobs(&mut s);
        assert!(matches!(&jobs[..], [teams::Job::MeetingCreate { fields, .. }] if fields.access.is_unset()), "{jobs:?}");
    }
    done(s);
}

/// An appointment says nothing of who comes in: its meeting, made with a choice, isn't changed by a save that
/// changes nothing, and keeps the choice through one that does.
#[test]
fn a_save_leaves_who_comes_in_as_it_was_chosen() {
    let mut s = signed_in("teams-access-kept");
    let access = MeetingAccess { lobby: Some(Lobby::Trusted), presenters: None };
    let e = CalEvent { teams_meeting_id: Some("m1".into()), summary: "Budget".into(), start: NOW, end: NOW + 3600, ..CalEvent::default() };
    let sent = TeamsMeetingFields { access, ..TeamsMeetingFields::of(&e) };
    s.teams_meetings.sent.insert("m1".into(), sent.clone());
    s.teams_meeting_follow(Some(&e), &e);
    assert!(teams_jobs(&mut s).is_empty(), "nothing changed");
    let moved = CalEvent { start: NOW + 60, ..e.clone() };
    s.teams_meeting_follow(Some(&e), &moved);
    let after = TeamsMeetingFields { access, ..TeamsMeetingFields::of(&moved) };
    assert_eq!(teams_jobs(&mut s), [teams::Job::MeetingUpdate { id: "m1".into(), before: sent, after }]);
    done(s);
}
