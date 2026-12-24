// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: who comes in to a Teams meeting directly, and who presents: sent with a meeting to make only
//! when chosen, asked of the user's own meetings only, and the answers kept for their window; and the
//! conversation of the meeting an appointment joins.

use quatrelle_model::pim::teams::{ChatKind, ChatRow, Lobby, MeetingAccess, MeetingRef, Presenters};

use super::follow::{calendars, is_disabled, is_params};
use super::*;
use crate::TEAMS_MEETING_ASKS_MAX;

const EVERYONE: MeetingAccess = MeetingAccess { lobby: Some(Lobby::Everyone), presenters: None };
const TRUSTED: MeetingAccess = MeetingAccess { lobby: Some(Lobby::Trusted), presenters: Some(Presenters::OnlyMe) };
/// The mailbox's calendar.
const MAILBOX: &str = "AAMkAGI2";

/// Who comes in to the meeting `m`, asked.
fn ask(s: &mut Session, m: Value) -> crate::CmdResult {
    s.run("event.teamsMeeting", &json!({ "access": m }))
}

/// An answer to `ask`.
fn answer(s: &mut Session, ask: u64, access: Option<MeetingAccess>, error: Option<TeamsMeetingError>) {
    teams(s, teams::Event::MeetingAccess { ask, access, error });
}

/// Teams signed in, and an appointment of the user's own holding the meeting `m1`.
fn holding(name: &str) -> Session {
    let mut s = signed_in(name);
    appointment(&mut s, "", "");
    s.take_jobs();
    s
}

/// A choice goes with the meeting to make; what isn't one of the lists is refused, and nothing chosen says
/// nothing.
#[test]
fn a_choice_goes_with_the_meeting_to_make() {
    let mut s = signed_in("teams-access-add");
    let add = |access: Value| {
        let calendar = quatrelle_model::pim::LOCAL;
        json!({"add": {"summary": "Offer", "start": "2026-12-28T10:00", "account": "sample", "calendar": calendar, "access": access}})
    };
    for bad in [json!({"lobby": "all"}), json!({"presenters": "trusted"}), json!("everyone"), json!([])] {
        assert!(is_params(s.run("event.teamsMeeting", &add(bad.clone()))), "{bad}");
    }
    assert!(teams_jobs(&mut s).is_empty());
    for (access, sent) in [
        (json!({"lobby": "everyone"}), EVERYONE),
        (json!({"lobby": "trusted", "presenters": "onlyMe"}), TRUSTED),
        (json!(null), MeetingAccess::default()),
        (json!({}), MeetingAccess::default()),
        (json!({"lobby": null, "presenters": null}), MeetingAccess::default()),
    ] {
        assert!(s.run("event.teamsMeeting", &add(access)).unwrap()["ask"].is_u64());
        let jobs = teams_jobs(&mut s);
        assert!(matches!(&jobs[..], [teams::Job::MeetingCreate { fields, .. }] if fields.access == sent), "{jobs:?}");
    }
    done(s);
}

/// The default for the meetings to come is the window's to propose: a command that says nothing sends nothing.
#[test]
fn the_default_is_never_sent_unsaid() {
    let mut s = signed_in("teams-access-default");
    s.run("calendar.teamsMeetingAccess", &json!({"lobby": "everyone"})).unwrap();
    assert_eq!(s.prefs.teams_meeting_access, EVERYONE);
    let calendar = quatrelle_model::pim::LOCAL;
    s.run("event.teamsMeeting", &json!({"add": {"summary": "Offer", "start": "2026-12-28T10:00", "account": "sample", "calendar": calendar}}))
        .unwrap();
    let jobs = teams_jobs(&mut s);
    assert!(matches!(&jobs[..], [teams::Job::MeetingCreate { fields, .. }] if fields.access.is_unset()), "{jobs:?}");
    done(s);
}

/// Exchange Online makes a mailbox's meeting later: a choice can't go with it, and is refused, not let go.
#[test]
fn a_choice_isnt_let_go_in_a_mailbox() {
    let mut s = signed_in("teams-access-mailbox-add");
    calendars(&mut s, "graph", &[(MAILBOX, false)]);
    let add =
        |access: Value| json!({"add": {"summary": "Offer", "start": "2026-12-28T10:00", "account": "sample", "calendar": MAILBOX, "access": access}});
    assert!(is_disabled(s.run("event.teamsMeeting", &add(json!({"lobby": "everyone"})))));
    assert_eq!(s.run("event.teamsMeeting", &add(json!({}))), Ok(json!({"path": "mailbox"})));
    assert!(teams_jobs(&mut s).is_empty());
    done(s);
}

#[test]
fn a_meeting_there_is_read_then_changed() {
    let mut s = holding("teams-access-there");
    let read = ask(&mut s, json!({"meeting": "m1"})).unwrap()["ask"].as_u64().unwrap();
    let set = ask(&mut s, json!({"meeting": "m1", "lobby": "trusted", "presenters": "onlyMe"})).unwrap()["ask"].as_u64().unwrap();
    let meeting = MeetingRef::Id { id: "m1".into() };
    assert_eq!(
        teams_jobs(&mut s),
        [
            teams::Job::MeetingAccess { ask: read, meeting: meeting.clone(), set: None },
            teams::Job::MeetingAccess { ask: set, meeting, set: Some(TRUSTED) }
        ]
    );
    assert_eq!(s.teams_meeting_take_access(read), None, "not in yet");
    answer(&mut s, read, Some(EVERYONE), None);
    answer(&mut s, set, None, Some(TeamsMeetingError::NotAllowed));
    // Said twice, or never asked: passed over.
    answer(&mut s, read, Some(TRUSTED), None);
    answer(&mut s, 9999, Some(TRUSTED), None);
    assert_eq!(s.teams_meeting_take_access(9999), None);
    assert_eq!(s.teams_meeting_take_access(read), Some(Ok(EVERYONE)));
    assert_eq!(s.teams_meeting_take_access(read), None, "once");
    assert_eq!(s.teams_meeting_take_access(set), Some(Err(TeamsMeetingError::NotAllowed)));
    assert!(s.teams_meetings.access.is_empty());
    done(s);
}

/// Only a meeting of the user's own: not one an invitation carries, nor one an agent names.
#[test]
fn only_the_users_own_meetings_are_asked_about() {
    let mut s = signed_in("teams-access-own");
    let uid = appointment(&mut s, "", "");
    for (m, set) in [("m2", false), ("m2", true)] {
        let mut p = json!({ "meeting": m });
        if set {
            p["lobby"] = json!("everyone");
        }
        assert!(is_params(ask(&mut s, p)), "{m}");
    }
    self::set(&mut s, &uid, |e| e.organizer = Some(stranger()));
    assert!(is_params(ask(&mut s, json!({"meeting": "m1", "lobby": "everyone"}))), "a stranger's event may carry any id");
    assert!(teams_jobs(&mut s).is_empty());
    // One made in this run and not saved yet.
    s.teams_meetings.sent.insert("m9".into(), fields());
    assert!(ask(&mut s, json!({"meeting": "m9"})).is_ok());
    done(s);
}

/// By its link: the user's own appointment that Exchange Online made a meeting of, in the mailbox Teams is
/// signed in to.
#[test]
fn a_link_is_asked_about_only_in_the_mailbox_teams_is_signed_in_to() {
    let mut s = signed_in("teams-access-link");
    calendars(&mut s, "graph", &[(MAILBOX, false)]);
    let uid = appointment(&mut s, LINK, "");
    set(&mut s, &uid, |e| e.teams_meeting_id = None);
    s.take_jobs();
    s.prefs.teams.address = s.account("sample").unwrap().config.email.to_uppercase();
    assert!(s.teams_is_signed_in_as("sample"));
    let everyone = json!({"joinUrl": LINK, "lobby": "everyone"});
    assert!(is_params(ask(&mut s, everyone.clone())), "a link in the notes of any appointment isn't enough");
    set(&mut s, &uid, |e| e.teams_online = true);
    assert!(is_params(ask(&mut s, json!({"joinUrl": OTHER_LINK, "lobby": "everyone"}))), "another meeting");
    s.prefs.teams.address = "someone@contoso.example".into();
    assert!(!s.teams_is_signed_in_as("sample"));
    assert!(is_params(ask(&mut s, everyone.clone())), "another account");
    s.prefs.teams.address = String::new();
    assert!(!s.teams_is_signed_in_as("sample"));
    s.prefs.teams.address = s.account("sample").unwrap().config.email.clone();
    let mine = super::follow::event(&s, &uid).organizer;
    set(&mut s, &uid, |e| e.organizer = Some(stranger()));
    assert!(is_params(ask(&mut s, everyone.clone())), "someone else's meeting");
    set(&mut s, &uid, |e| e.organizer = mine);
    assert!(teams_jobs(&mut s).is_empty());
    assert!(ask(&mut s, everyone).is_ok());
    let jobs = teams_jobs(&mut s);
    assert!(
        matches!(&jobs[..], [teams::Job::MeetingAccess { meeting: MeetingRef::Link { url }, set: Some(EVERYONE), .. }] if url == LINK),
        "{jobs:?}"
    );
    done(s);
}

/// Teams unable to, nothing is asked; stopped while an ask waits, its window hears it.
#[test]
fn an_ask_is_answered_when_teams_stops() {
    let mut s = holding("teams-access-stopped");
    s.prefs.teams.meetings = false;
    assert!(is_disabled(ask(&mut s, json!({"meeting": "m1"}))));
    s.prefs.teams.meetings = true;
    let waiting = ask(&mut s, json!({"meeting": "m1"})).unwrap()["ask"].as_u64().unwrap();
    s.teams_meetings_stopped();
    assert_eq!(s.teams_meeting_take_access(waiting), Some(Err(TeamsMeetingError::NotSignedIn)));
    // The permission said missing is known at once.
    let refused = ask(&mut s, json!({"meeting": "m1"})).unwrap()["ask"].as_u64().unwrap();
    answer(&mut s, refused, None, Some(TeamsMeetingError::Consent));
    assert!(!s.prefs.teams.meetings);
    done(s);
}

/// The asks are bounded; an answer whose window closed makes room, one on its way doesn't.
#[test]
fn the_asks_are_bounded() {
    let mut s = holding("teams-access-bound");
    let asks: Vec<u64> = (0..TEAMS_MEETING_ASKS_MAX).map(|_| ask(&mut s, json!({"meeting": "m1"})).unwrap()["ask"].as_u64().unwrap()).collect();
    assert!(is_disabled(ask(&mut s, json!({"meeting": "m1"}))));
    answer(&mut s, asks[3], Some(EVERYONE), None);
    assert!(ask(&mut s, json!({"meeting": "m1"})).is_ok());
    assert_eq!(s.teams_meetings.access.len(), TEAMS_MEETING_ASKS_MAX);
    assert_eq!(s.teams_meeting_take_access(asks[3]), None);
    assert!(s.teams_meetings.access.contains_key(&asks[0]));
    done(s);
}

/// A meeting made without the choice Teams refused: its window hears why, and the meeting is kept as it is.
#[test]
fn a_choice_teams_refused_is_told_with_the_meeting() {
    let mut s = signed_in("teams-access-made");
    let chosen = TeamsMeetingFields { access: EVERYONE, ..fields() };
    s.teams_meetings.asks.insert(ASK, TeamsMeetingAsk { fields: chosen.clone(), abandoned: false });
    answer(&mut s, ASK, None, Some(TeamsMeetingError::NotAllowed));
    teams(&mut s, teams::Event::MeetingCreated { ask: ASK, meeting: Some(meeting(LINK)), error: None });
    assert_eq!(s.teams_meetings.sent.get("m1"), Some(&fields()));
    assert!(matches!(s.teams_meeting_take_answer(ASK), Some(Ok(_))));
    assert_eq!(s.teams_meeting_take_access(ASK), Some(Err(TeamsMeetingError::NotAllowed)));
    // Its window gone: nothing is kept for it.
    s.teams_meetings.asks.insert(ASK, TeamsMeetingAsk { fields: chosen, abandoned: true });
    answer(&mut s, ASK, Some(TRUSTED), None);
    assert!(s.teams_meetings.access.is_empty());
    done(s);
}

/// The meeting's conversation: by the link Graph gives it, or by its thread; only one that is listed.
#[test]
fn a_meetings_conversation_is_found_by_its_link() {
    let mut s = signed_in("teams-access-chat");
    let row = |id: &str, kind, join: Option<&str>| ChatRow { id: id.into(), kind, join_url: join.map(str::to_string), ..ChatRow::default() };
    s.teams.rows = vec![
        row("19:group@thread.v2", ChatKind::Group, Some(LINK)),
        row("19:other@thread.v2", ChatKind::Meeting, Some(OTHER_LINK)),
        row("19:theirs@thread.v2", ChatKind::Meeting, Some(LINK)),
        row("19:meeting_b@thread.v2", ChatKind::Meeting, None),
    ];
    let chat = |s: &mut Session, link: &str| s.run("teams.meetingChat", &json!({ "joinUrl": link }));
    assert_eq!(chat(&mut s, LINK), Ok(json!({"chat": "19:theirs@thread.v2"})));
    assert_eq!(chat(&mut s, NEW_LINK), Ok(json!({"chat": "19:meeting_b@thread.v2"})), "by its thread");
    assert_eq!(chat(&mut s, "https://teams.microsoft.com/l/meetup-join/19%3ameeting_z%40thread.v2/0"), Ok(json!({})));
    assert!(is_params(chat(&mut s, "https://teams.microsoft.com.evil.example/l/meetup-join/19%3ameeting_a%40thread.v2/0")));
    s.teams.rows[2].hidden = true;
    assert_eq!(chat(&mut s, LINK), Ok(json!({})), "hidden");
    assert!(teams_jobs(&mut s).is_empty(), "nothing is asked of Teams");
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
