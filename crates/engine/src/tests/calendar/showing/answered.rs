// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: a meeting the user answered from another program awaits no answer here. Exchange
//! keeps the user's own answer (`MyResponseType`) and can leave the user's line among the guests
//! waiting: the agenda said "accepted" and asked for an answer all the same.

use quatrelle_model::ical::CalEvent;
use quatrelle_model::pim::StoredEvent;

use super::super::deleting::{Server, result, session};
use super::*;

const HOUR: i64 = 3600;
const ANA: &str = "ana@contoso.example";
const ZOE: &str = "zoe@contoso.example";

/// Ana's meeting, Zoe invited, as Exchange gives it to Zoe: `answer` her own answer as the server
/// keeps it, `line` what her line among the guests says.
fn meeting(uid: &str, start: i64, answer: &str, line: &str) -> StoredEvent {
    let event = CalEvent {
        uid: uid.into(),
        summary: uid.into(),
        start,
        end: start + HOUR,
        organizer: Some(guest(ANA, "ACCEPTED")),
        attendees: vec![guest(ANA, "ACCEPTED"), guest(ZOE, line)],
        my_answer: answer.into(),
        ..Default::default()
    };
    StoredEvent { calendar: "ews:calendar".into(), href: format!("AAMk{uid}="), etag: "ck-1".into(), event, ..Default::default() }
}

#[test]
fn a_meeting_answered_from_another_program_awaits_no_answer() {
    let (mut s, id) = session("answered-elsewhere", Server::Ews);
    let read = vec![
        meeting("accepted", NOW + HOUR, "ACCEPTED", "NEEDS-ACTION"),
        meeting("tentative", NOW + 2 * HOUR, "TENTATIVE", "NEEDS-ACTION"),
        meeting("waiting", NOW + 3 * HOUR, "NEEDS-ACTION", "NEEDS-ACTION"),
        meeting("unsaid", NOW + 4 * HOUR, "", "NEEDS-ACTION"),
        meeting("unsaid-accepted", NOW + 5 * HOUR, "", "ACCEPTED"),
    ];
    s.apply(Event::DavSynced { account: id.clone(), sync: Box::new(result(Server::Ews, "state-2", read, Vec::new(), Vec::new())) });
    s.take_jobs();
    let shown: Vec<(String, Option<String>, bool)> = s.agenda(NOW, NOW + DAY).into_iter().map(|i| (i.uid, i.answer, i.needs_reply)).collect();
    let of = |uid: &str| shown.iter().find(|(u, _, _)| u == uid).map(|(_, a, n)| (a.clone(), *n));
    let said = |a: &str| Some(a.to_string());
    assert_eq!(of("accepted"), Some((said("ACCEPTED"), false)), "accepted elsewhere: {shown:?}");
    assert_eq!(of("tentative"), Some((said("TENTATIVE"), false)), "answered tentatively elsewhere: {shown:?}");
    assert_eq!(of("waiting"), Some((said("NEEDS-ACTION"), true)), "never answered: {shown:?}");
    assert_eq!(of("unsaid"), Some((said("NEEDS-ACTION"), true)), "no answer kept: the guest list says: {shown:?}");
    assert_eq!(of("unsaid-accepted"), Some((said("ACCEPTED"), false)), "{shown:?}");
    // What the CLI and the app's calendar read.
    let listed = s.run("calendar.events", &json!({"from": NOW.to_string(), "to": (NOW + DAY).to_string()})).unwrap();
    let accepted = listed.as_array().and_then(|l| l.iter().find(|e| e["summary"] == "accepted")).cloned().unwrap_or_default();
    assert_eq!((accepted["answer"].clone(), accepted["needsReply"].clone()), (json!("ACCEPTED"), json!(false)), "{accepted}");
}
