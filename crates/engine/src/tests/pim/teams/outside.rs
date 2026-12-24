// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: Teams with people of other organisations. The commands and their params, each refused
//! whole when anything in it isn't what it says; the settings; and that what isn't written yet says so and
//! asks nothing of anyone.

use super::*;
use crate::session::pim::TEAMS_NOT_YET;

/// Files sent to people outside: who couldn't be given one, and the two ways out.
mod files;
/// Who writes for the first time from outside, until they are accepted.
mod strangers;
/// A conversation begun with someone outside: met already, or by their address.
mod writing;

const LINK: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_a%40thread.v2/0";

/// The params are refused, and nothing was asked of Teams.
fn refused(s: &mut Session, id: &str, params: &[Value]) {
    for v in params {
        assert!(matches!(s.run(id, v), Err(CmdError::Params(_))), "{id} {v}: {:?}", s.run(id, v));
    }
    assert!(teams_jobs(s).is_empty(), "{id}");
}

/// The params are taken, and it says that it can't be done yet.
fn not_yet(s: &mut Session, id: &str, params: &[Value]) {
    for v in params {
        assert!(matches!(s.run(id, v), Err(CmdError::Disabled(why)) if why == TEAMS_NOT_YET), "{id} {v}: {:?}", s.run(id, v));
    }
    assert!(teams_jobs(s).is_empty() && s.take_teams_page().is_none(), "{id}");
}

#[test]
fn people_are_given_by_whole_addresses() {
    let mut s = signed_in(vec![row(1, 10)]);
    let many = |n: usize| (0..n).map(|i| format!("a{i}@client.example")).collect::<Vec<_>>();
    let long = format!("{}@client.example", "a".repeat(254));
    let bad = [
        json!({}),
        json!({"people": []}),
        json!({"people": "ana@client.example"}),
        json!({"people": [3]}),
        json!({"people": ["ana"]}),
        json!({"people": ["00000000-0000-4000-8000-0000000000a1"]}),
        json!({"people": ["ana@client.example", "x')/messages?a=("]}),
        json!({"people": ["ana@client.example&topicName=x"]}),
        json!({"people": ["ana@client.example,paul@client.example"]}),
        json!({"people": ["ana@10.0.0.1"]}),
        json!({"people": ["ana@client.example", " ANA@client.example"]}),
        json!({"people": [long]}),
        json!({"people": many(21)}),
    ];
    refused(&mut s, "teams.newInTeams", &bad);
    refused(&mut s, "teams.mailInstead", &bad);
}

#[test]
fn a_message_not_sent_is_given_by_its_number_or_its_people() {
    let mut s = signed_in(vec![row(1, 10)]);
    let bad = [json!({"seq": -1}), json!({"seq": "1"}), json!({"seq": 0, "local": ""}), json!({"seq": 0, "local": 3})];
    refused(&mut s, "teams.shareInOneDrive", &bad);
    refused(&mut s, "teams.mailInstead", &bad);
    refused(
        &mut s,
        "teams.mailInstead",
        &[
            json!({"seq": 1, "people": ["ana@client.example"]}),
            json!({"people": ["ana@client.example"], "text": 3}),
            json!({"people": ["ana@client.example"], "text": "x".repeat(teams::SEND_MAX + 1)}),
        ],
    );
    // One that isn't there (what they do: `outside/files.rs`).
    refused(&mut s, "teams.shareInOneDrive", &[json!({"seq": 1})]);
    refused(&mut s, "teams.mailInstead", &[json!({"seq": 1}), json!({"seq": 0, "local": "1-1"})]);
}

#[test]
fn only_a_listed_conversation_is_accepted() {
    let mut s = signed_in(vec![row(1, 10)]);
    let listed = s.teams.rows[0].id.clone();
    refused(&mut s, "teams.accept", &[json!({}), json!({"chat": ""}), json!({"chat": "19:unknown@thread.v2"}), json!({"chat": 3})]);
    // Listed, but nobody there waits for it.
    assert!(matches!(s.run("teams.accept", &json!({"chat": listed})), Err(CmdError::Disabled(_))));
    assert!(teams_jobs(&mut s).is_empty());
}

/// Only Teams' own link names a meeting.
#[test]
fn a_meetings_conversation_is_asked_for_by_teams_own_link() {
    let mut s = signed_in(vec![row(1, 10)]);
    let bad = ["", "https://teams.microsoft.com.evil.example/l/meetup-join/x", "http://teams.microsoft.com/l/meetup-join/x", "javascript:alert(1)"];
    refused(&mut s, "teams.meetingChat", &bad.map(|u| json!({"joinUrl": u})));
    refused(&mut s, "teams.meetingChat", &[json!({})]);
    assert_eq!(s.run("teams.meetingChat", &json!({"joinUrl": LINK})), Ok(json!({})), "none is listed");
}

/// Who comes in and who presents: one of each list, or what the organisation decides. What isn't
/// understood is refused, never taken for something else.
#[test]
fn who_comes_in_is_one_of_the_choices_or_nothing() {
    let mut s = signed_in(vec![row(1, 10)]);
    let bad = [
        json!({"meeting": "m1", "lobby": "Everyone"}),
        json!({"meeting": "m1", "lobby": "invited"}),
        json!({"meeting": "m1", "lobby": true}),
        json!({"meeting": "m1", "presenters": "trusted"}),
        json!({"meeting": "m1", "presenters": ["everyone"]}),
        json!({"lobby": "everyone"}),
        json!({"meeting": "m1", "joinUrl": LINK}),
        json!({"meeting": "m 1"}),
        json!({"joinUrl": "https://evil.example/l/meetup-join/x"}),
        json!("everyone"),
    ];
    refused(&mut s, "event.teamsMeeting", &bad.map(|a| json!({"access": a})));
    refused(&mut s, "event.teamsMeeting", &[json!({"access": {"meeting": "m1"}, "remove": {"id": "m1"}})]);
    let good = [
        json!({"meeting": "m1"}),
        json!({"joinUrl": LINK, "lobby": "trusted", "presenters": null}),
        json!({"meeting": "m1", "presenters": "onlyMe"}),
    ];
    // Understood; but of no appointment of the user's (the calendar's tests have those).
    s.prefs.teams.meetings = true;
    refused(&mut s, "event.teamsMeeting", &good.clone().map(|a| json!({"access": a})));
    s.teams_meetings.sent.insert("m1".into(), Default::default());
    assert!(s.run("event.teamsMeeting", &json!({"access": good[0]})).is_ok());
    assert!(s.run("event.teamsMeeting", &json!({"access": good[2]})).is_ok());
    s.take_jobs();

    // For the meetings to come: kept, none at first, and nothing asked of Teams.
    assert!(s.prefs.teams_meeting_access.is_unset());
    refused(&mut s, "calendar.teamsMeetingAccess", &[json!({"lobby": "all"}), json!({"presenters": 1}), json!([])]);
    assert!(s.prefs.teams_meeting_access.is_unset());
    assert_eq!(s.run("calendar.teamsMeetingAccess", &json!({"lobby": "trusted"})).unwrap(), json!({"lobby": "trusted", "presenters": null}));
    let written = serde_json::to_value(&s.prefs).unwrap();
    let back: crate::Prefs = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(back.teams_meeting_access, s.prefs.teams_meeting_access);
    assert_eq!(s.run("calendar.teamsMeetingAccess", &json!({})).unwrap(), json!({"lobby": null, "presenters": null}));
    // A settings file that says something else: nobody is let in by it, and the rest of it is read.
    for odd in [json!({"lobby": "Everyone"}), json!({"lobby": ["everyone"], "presenters": "all"}), json!("everyone"), json!(null), json!(3)] {
        let mut prefs = written.clone();
        prefs["teamsMeetingAccess"] = odd.clone();
        let read: crate::Prefs = serde_json::from_value(prefs).unwrap_or_else(|e| panic!("{odd}: {e}"));
        assert!(read.teams_meeting_access.is_unset() && read.teams.on, "{odd}");
    }
}

/// Files go outside unless the user says not; kept through a sign-out as the other options are, and only an
/// agent is asked first.
#[test]
fn files_go_outside_until_switched_off() {
    let mut s = signed_in(vec![row(1, 10)]);
    assert_eq!(s.run("teams.settings", &json!({})).unwrap()["filesOutside"], json!(true));
    assert_eq!(s.run("teams.settings", &json!({"filesOutside": false})).unwrap()["filesOutside"], json!(false));
    s.run("teams.signOut", &json!({})).unwrap();
    assert!(!s.prefs.teams.files_outside && !s.prefs.teams.signed_in);
}
