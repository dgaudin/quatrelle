// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: who comes in to a Teams meeting and who presents, read and changed through the worker. Not
//! written yet: each ask is answered once, so at once, and nothing is asked of Teams.

use quatrelle_model::pim::teams::{Lobby, MeetingAccess, MeetingRef, TeamsMeetingError};

use super::super::sync::run;
use super::*;

fn asks(w: &mut Worker) {
    let everyone = MeetingAccess { lobby: Some(Lobby::Everyone), presenters: None };
    w.job(Job::MeetingAccess { ask: 1, meeting: MeetingRef::Id { id: "MSpkYzE3".into() }, set: None });
    w.job(Job::MeetingAccess {
        ask: 2,
        meeting: MeetingRef::Link { url: "https://teams.microsoft.com/l/meetup-join/x".into() },
        set: Some(everyone),
    });
}

fn answers(seen: &[model::Event]) -> Vec<(u64, Option<TeamsMeetingError>)> {
    seen.iter()
        .filter_map(|e| match e {
            model::Event::MeetingAccess { ask, access: None, error } => Some((*ask, error.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn each_ask_is_answered_that_it_isnt_written_yet() {
    let mut r = run(teams_with(Vec::new()));
    asks(&mut r.w);
    r.turns(Duration::from_secs(2));
    let not_written = Some(TeamsMeetingError::Refused { status: 501, code: "NotImplemented".into() });
    assert_eq!(answers(&r.events()), [(1, not_written.clone()), (2, not_written)]);
    assert!(r.fake(|t| t.meeting_paths.is_empty() && t.meeting_writes.is_empty()));
}

#[test]
fn signed_out_the_asks_are_told_so() {
    let server = serve_teams(teams_with(Vec::new()));
    let (mut w, _, seen, _) = by_hand(&server, grant(Some(TENANT)));
    asks(&mut w);
    assert_eq!(answers(&teams_of(&seen)), [(1, Some(TeamsMeetingError::NotSignedIn)), (2, Some(TeamsMeetingError::NotSignedIn))]);
}
