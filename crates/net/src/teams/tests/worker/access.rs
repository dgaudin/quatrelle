// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests: who comes in to a Teams meeting and who presents, read and changed through the worker, by the
//! meeting's id or by its link. Nothing is sent that wasn't chosen; what is answered is what Graph says it
//! is after; a choice refused leaves the meeting there, and is said; and Graph's hostile answers.

use quatrelle_model::pim::teams::{Lobby, MeetingAccess, MeetingRef, Presenters, TeamsMeetingError, TeamsMeetingFields};
use serde_json::Value;

use super::meetings::{Meet, budget, signed};
use super::*;
use crate::fake_graph::outside::with_clients;
use crate::teams::meetings::{self, MEETING_QUEUE};

/// The meetings' scopes and presenters nobody chose, as the fake's organisation decides them.
const DECIDED: MeetingAccess = MeetingAccess { lobby: Some(Lobby::Organization), presenters: Some(Presenters::Everyone) };

fn lobby(lobby: Lobby) -> MeetingAccess {
    MeetingAccess { lobby: Some(lobby), presenters: None }
}

fn by_id(id: &str) -> MeetingRef {
    MeetingRef::Id { id: id.into() }
}

fn by_link(url: &str) -> MeetingRef {
    MeetingRef::Link { url: url.into() }
}

type Said = (u64, Option<MeetingAccess>, Option<TeamsMeetingError>);

/// What was said of who comes in, in order.
fn said(seen: &[model::Event]) -> Vec<Said> {
    let of = |e: &model::Event| match e {
        model::Event::MeetingAccess { ask, access, error } => Some((*ask, *access, error.clone())),
        _ => None,
    };
    seen.iter().filter_map(of).collect()
}

fn refused(status: u16, code: &str) -> Option<TeamsMeetingError> {
    Some(TeamsMeetingError::Refused { status, code: code.into() })
}

impl Meet {
    /// Asked, and what is said of it.
    fn access(&mut self, meeting: MeetingRef, set: Option<MeetingAccess>) -> Said {
        let before = said(&self.r.events()).len();
        let now = self.now();
        meetings::access(&mut self.r.w, 40, meeting, set, now);
        self.r.turns(Duration::from_secs(2));
        let all = said(&self.r.events());
        assert_eq!(all.len(), before + 1, "answered once: {all:?}");
        all[before].clone()
    }

    /// The bodies of the changes sent.
    fn patches(&self) -> Vec<Value> {
        self.writes().into_iter().filter(|w| w.0 == "updateMeeting").map(|w| w.2).collect()
    }
}

#[test]
fn a_meeting_is_read_then_changed_by_its_id() {
    let mut m = signed(teams_with(Vec::new()));
    let id = m.made(1, budget()).id;
    assert_eq!(m.access(by_id(&id), None), (40, Some(DECIDED), None));
    // Nothing chosen is a read, not a change.
    assert_eq!(m.access(by_id(&id), Some(MeetingAccess::default())), (40, Some(DECIDED), None));
    assert!(m.patches().is_empty());
    assert_eq!(m.access(by_id(&id), Some(lobby(Lobby::Trusted))), (40, Some(MeetingAccess { lobby: Some(Lobby::Trusted), ..DECIDED }), None));
    let presenters = MeetingAccess { lobby: None, presenters: Some(Presenters::OnlyMe) };
    let both = MeetingAccess { lobby: Some(Lobby::Trusted), presenters: Some(Presenters::OnlyMe) };
    assert_eq!(m.access(by_id(&id), Some(presenters)), (40, Some(both), None), "the other choice stays");
    let sent = [json!({"lobbyBypassSettings": {"scope": "organizationAndFederated"}}), json!({"allowedPresenters": "organizer"})];
    assert_eq!(m.patches(), sent, "each alone");
}

/// Whatever the organisation allows with people outside it, the meeting's own choice is the same.
#[test]
fn a_meeting_known_by_its_link_is_looked_for_then_changed() {
    for least in [false, true] {
        let mut m = signed(with_clients());
        if least {
            m.r.fake(|t| t.outside = std::mem::take(&mut t.outside).least_kind());
        }
        found_and_changed(&mut m);
    }
}

fn found_and_changed(m: &mut Meet) {
    let made = m.made(1, budget());
    m.made(2, TeamsMeetingFields { title: "Another".into(), ..budget() });
    assert_eq!(m.access(by_link(&made.join_url), None), (40, Some(DECIDED), None));
    assert_eq!(m.r.hits("readMeeting") + m.r.hits("updateMeeting"), 0, "the search says it already");
    assert_eq!(m.access(by_link(&made.join_url), Some(lobby(Lobby::Everyone))).1, Some(MeetingAccess { lobby: Some(Lobby::Everyone), ..DECIDED }));
    assert_eq!(m.r.fake(|t| t.outside.looked_for.clone()), [made.join_url.clone(), made.join_url.clone()], "whole, as it is");
    let lobbies: Vec<Option<String>> = m.r.fake(|t| t.meetings.iter().map(|m| m.lobby.clone()).collect());
    assert_eq!(lobbies, [Some("everyone".to_string()), None], "that one alone");
    // Someone else's meeting: not one of the user's, and nothing is changed.
    let theirs = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%27%20or%20%27%40thread.v2/0";
    assert_eq!(m.access(by_link(theirs), Some(lobby(Lobby::Everyone))), (40, None, refused(404, "NotFound")));
    assert_eq!(m.patches().len(), 1);
}

#[test]
fn a_quote_in_a_link_stays_in_it() {
    let mut m = signed(teams_with(Vec::new()));
    let link = "https://teams.microsoft.com/l/meetup-join/x'%20or%20Subject%20eq%20'y";
    assert_eq!(m.access(by_link(link), None), (40, None, refused(404, "NotFound")));
    assert_eq!(m.r.fake(|t| t.outside.looked_for.clone()), [link]);
}

/// A choice goes with the meeting as it's made; nothing chosen, nothing is said of it.
#[test]
fn a_meeting_is_made_with_what_was_chosen() {
    let mut m = signed(teams_with(Vec::new()));
    m.made(1, budget());
    m.made(2, TeamsMeetingFields { access: lobby(Lobby::OnlyMe), ..budget() });
    let bodies: Vec<Value> = m.writes().into_iter().map(|w| w.2).collect();
    assert!(bodies[0].get("lobbyBypassSettings").is_none() && bodies[0].get("allowedPresenters").is_none(), "{}", bodies[0]);
    assert_eq!(bodies[1]["lobbyBypassSettings"], json!({"scope": "organizer"}));
    assert!(bodies[1].get("allowedPresenters").is_none());
    assert_eq!(said(&m.r.events()), [], "as chosen: nothing to say");
}

#[test]
fn a_choice_refused_as_the_meeting_is_made_leaves_the_meeting() {
    let mut m = signed(with_clients());
    m.r.fake(|t| t.outside.no_access = true);
    m.create(1, TeamsMeetingFields { access: lobby(Lobby::Everyone), ..budget() });
    m.r.turns(Duration::from_secs(2));
    // Why, then the meeting, in that order.
    let events = m.r.events();
    let of = |e: &&model::Event| matches!(e, model::Event::MeetingAccess { .. } | model::Event::MeetingCreated { .. });
    let last: Vec<&model::Event> = events.iter().filter(of).collect();
    assert!(
        matches!(
            last[..],
            [
                model::Event::MeetingAccess { ask: 1, access: None, error: Some(TeamsMeetingError::NotAllowed) },
                model::Event::MeetingCreated { ask: 1, meeting: Some(_), error: None }
            ]
        ),
        "{last:?}"
    );
    assert_eq!((m.r.hits("createMeeting"), m.r.fake(|t| t.meetings.len())), (2, 1));
    assert!(m.writes()[1].2.get("lobbyBypassSettings").is_none());
    // One there already stays as it is.
    let id = m.r.fake(|t| t.meetings[0].id.clone());
    assert_eq!(m.access(by_id(&id), Some(lobby(Lobby::Everyone))), (40, None, Some(TeamsMeetingError::NotAllowed)));
    assert_eq!(m.r.fake(|t| (t.meetings.len(), t.meetings[0].lobby.clone())), (1, None));
    assert!(m.r.w.settings.meetings, "the permission isn't what is missing");
}

/// A meeting that can't be made at all is refused once more, and its ask answered once.
#[test]
fn an_account_that_makes_no_meetings_is_told_so_once() {
    let mut m = signed(teams_with(Vec::new()));
    m.r.fake(|t| t.meeting_refusal = Some((403, "NotAllowedByPolicy")));
    m.create(1, TeamsMeetingFields { access: lobby(Lobby::Everyone), ..budget() });
    m.r.turns(Duration::from_secs(3));
    let made: Vec<model::Event> = m.r.events().into_iter().filter(|e| matches!(e, model::Event::MeetingCreated { .. })).collect();
    assert_eq!(made, [model::Event::MeetingCreated { ask: 1, meeting: None, error: Some(TeamsMeetingError::NotAllowed) }]);
    assert_eq!((m.r.hits("createMeeting"), said(&m.r.events()).len()), (2, 0));
}

/// A creation whose answer was lost isn't sent again, chosen or not: it would be two.
#[test]
fn a_lost_answer_never_makes_a_second_meeting() {
    let mut m = signed(teams_with(Vec::new()));
    m.r.fake(|t| t.answer_lost.insert("createMeeting".into(), 1));
    m.create(1, TeamsMeetingFields { access: lobby(Lobby::Everyone), ..budget() });
    m.r.turns(Duration::from_secs(5));
    assert_eq!((m.r.hits("createMeeting"), m.r.fake(|t| t.meetings.len())), (1, 1));
}

/// Nor one that failed in a way that doesn't say nothing was made.
#[test]
fn a_creation_that_failed_unclearly_isnt_sent_again() {
    for status in [404, 409, 500, 504] {
        let mut m = signed(teams_with(Vec::new()));
        m.r.fake(|t| t.meeting_refusal = Some((status, "Unclear")));
        m.create(1, TeamsMeetingFields { access: lobby(Lobby::Everyone), ..budget() });
        m.r.turns(Duration::from_secs(3));
        assert_eq!(m.r.hits("createMeeting"), 1, "{status}");
    }
}

/// A change Graph answers nothing to is read, not taken for made as asked.
#[test]
fn a_change_answered_with_nothing_is_read() {
    let mut m = signed(teams_with(Vec::new()));
    let id = m.made(1, budget()).id;
    m.r.fake(|t| t.meeting_answer = Some(Value::Null));
    let trusted = MeetingAccess { lobby: Some(Lobby::Trusted), ..DECIDED };
    assert_eq!(m.access(by_id(&id), Some(lobby(Lobby::Trusted))), (40, Some(trusted), None));
    assert_eq!((m.r.hits("updateMeeting"), m.r.hits("readMeeting")), (1, 1));
}

#[test]
fn what_graph_says_is_answered_not_what_was_asked() {
    let mut m = signed(teams_with(Vec::new()));
    let over = |scope: &str| Some(json!({"lobbyBypassSettings": {"scope": scope}}));
    // Another choice than the one asked for, as it's made and as it's changed.
    m.r.fake(|t| t.meeting_answer = over("everyone"));
    m.create(1, TeamsMeetingFields { access: lobby(Lobby::OnlyMe), ..budget() });
    m.r.turns(Duration::from_secs(1));
    let everyone = MeetingAccess { lobby: Some(Lobby::Everyone), ..DECIDED };
    assert_eq!(said(&m.r.events()), [(1, Some(everyone), None)]);
    let id = m.r.fake(|t| t.meetings[0].id.clone());
    m.r.fake(|t| t.meeting_answer = over("everyone"));
    assert_eq!(m.access(by_id(&id), Some(lobby(Lobby::OnlyMe))), (40, Some(everyone), None));
    // A word not offered here is none, never a guess.
    m.r.fake(|t| t.meeting_answer = over("invited"));
    assert_eq!(m.access(by_id(&id), None).1, Some(MeetingAccess { lobby: None, ..DECIDED }));
    // Another meeting's answer says nothing of this one.
    m.r.fake(|t| t.meeting_answer = Some(json!({"id": "MSpvdGhlcg=="})));
    assert_eq!(m.access(by_id(&id), Some(lobby(Lobby::Trusted))), (40, None, Some(TeamsMeetingError::Untrusted)));
}

#[test]
fn an_id_or_a_link_that_cant_be_one_asks_nothing() {
    let mut m = signed(teams_with(Vec::new()));
    let before = m.r.all_hits();
    let untrusted = (40, None, Some(TeamsMeetingError::Untrusted));
    let now = m.now();
    for (n, bad) in [by_id("a?b"), by_id(""), by_link("https://teams.microsoft.com.evil.example/meet/1"), by_link("")].into_iter().enumerate() {
        meetings::access(&mut m.r.w, 40, bad, Some(lobby(Lobby::Everyone)), now);
        assert_eq!(said(&m.r.events()).get(n), Some(&untrusted));
    }
    assert!(!meetings::waiting(&m.r.w));
    assert_eq!(m.r.all_hits(), before);
}

#[test]
fn an_ask_that_cant_go_is_answered_at_once() {
    // Signed out.
    let server = serve_teams(teams_with(Vec::new()));
    let (mut w, _, seen, _) = by_hand(&server, grant(Some(TENANT)));
    w.job(Job::MeetingAccess { ask: 1, meeting: by_id("MSpkYzE3"), set: None });
    assert_eq!(said(&teams_of(&seen)), [(1, None, Some(TeamsMeetingError::NotSignedIn))]);
    // Too many at once; then Teams stopped while they wait.
    let mut m = signed(teams_with(Vec::new()));
    let now = m.now();
    for _ in 0..=MEETING_QUEUE {
        meetings::access(&mut m.r.w, 2, by_id("MSpkYzE3"), None, now);
    }
    assert_eq!(said(&m.r.events()), [(2, None, Some(TeamsMeetingError::Offline))]);
    m.r.w.job(Job::Stop);
    let all = said(&m.r.events());
    assert_eq!(all.len(), MEETING_QUEUE + 1);
    assert_eq!(all.last(), Some(&(2, None, Some(TeamsMeetingError::NotSignedIn))));
}

/// The meetings' permission missing: said, and let go, as for a meeting to make.
#[test]
fn the_permission_missing_is_said() {
    let mut m = signed(teams_with(Vec::new()));
    let id = m.made(1, budget()).id;
    m.r.w.settings.meetings = false;
    assert_eq!(m.access(by_id(&id), Some(lobby(Lobby::Trusted))), (40, None, Some(TeamsMeetingError::Consent)));
    assert!(m.patches().is_empty());
}
