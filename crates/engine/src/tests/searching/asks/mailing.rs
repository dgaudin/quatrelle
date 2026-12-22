// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Engine tests: what an agent's command writes to people with no message shown (an invitation,
//! a meeting moved, an answer, a vote): whom, said to the window, and asked whatever is always
//! allowed.

use quatrelle_model::ical::{Attendee, CalEvent};

use super::super::super::invites::deliver;
use super::*;

const ANA: (&str, &str) = ("Ana Exemple", "ana@soundlab.example");

/// Whether agents are asked before `id` runs with `v`, as things are.
fn asks(s: &Session, id: &str, v: &Value) -> bool {
    s.registry().get(id).unwrap_or_else(|| panic!("no such command: {id}")).asks.is_some_and(|f| f(s, v))
}

/// A meeting the user organizes, Zoe its guest and Sam an optional one: its uid.
fn meeting(s: &mut Session) -> String {
    let p = json!({"account": "sample", "summary": "Mix", "start": "2026-12-10T10:00", "attendees": "Zoe Park <zoe@studio.example>", "optional": "sam@studio.example"});
    s.run("event.create", &p).unwrap()["uid"].as_str().unwrap().to_string()
}

/// A command that writes to a meeting's guests asks, whatever its params call them, and one
/// whose params name none: a meeting moved, a move undone. Told not to, or with nobody to tell,
/// it reaches no one and doesn't.
#[test]
fn a_command_that_writes_to_a_meetings_guests_asks() {
    let mut s = sample_session("asks-guests");
    for list in ["attendees", "optional", "rooms"] {
        let p = json!({"summary": "Mix", "start": "2026-12-10T10:00", list: "zoe@studio.example"});
        assert!(asks(&s, "event.create", &p), "invited as {list}");
    }
    assert!(!asks(&s, "event.create", &json!({"summary": "Focus", "start": "2026-12-10T10:00", "attendees": " "})));
    let uid = meeting(&mut s);
    let later = json!({"uid": uid, "start": "2026-12-10T14:00"});
    assert!(asks(&s, "event.move", &later), "its guests hear of the move");
    assert!(asks(&s, "event.update", &json!({"uid": uid, "summary": "Mix, again"})), "and of any change");
    assert!(!asks(&s, "event.move", &json!({"uid": uid, "start": "2026-12-10T14:00", "send": false})), "not told");
    let alone = s.run("event.create", &json!({"account": "sample", "summary": "Focus", "start": "2026-12-11T10:00"})).unwrap();
    let alone = alone["uid"].as_str().unwrap().to_string();
    assert!(!asks(&s, "event.move", &json!({"uid": alone, "start": "2026-12-11T14:00"})), "nobody to tell");
    assert!(asks(&s, "event.update", &json!({"uid": alone, "optional": "zoe@studio.example"})), "someone invited");

    s.run("event.move", &json!({"uid": alone, "start": "2026-12-11T14:00"})).unwrap();
    assert!(!asks(&s, "edit.undo", &json!({})), "undone alone");
    s.run("event.move", &later).unwrap();
    assert!(asks(&s, "edit.undo", &json!({})), "its guests hear of the move back");
    done(s);
}

/// Whom each of these writes to, as the window says it: the organizer answered, the guests of
/// the user's own meeting, the sender of a vote's message, those a message in the Outbox waits
/// to reach; nobody when told not to.
#[test]
fn whom_a_command_writes_to_is_known_before_it_runs() {
    let mut s = sample_session("agents-writes-to");
    let whom = |s: &Session, id: &str, v: Value| s.agent_writes_to(id, &v);
    let uid = meeting(&mut s);
    let guests = ["sam@studio.example", "Zoe Park <zoe@studio.example>"];
    assert_eq!(whom(&s, "event.delete", json!({"uid": uid})), guests);
    assert_eq!(whom(&s, "event.update", json!({"uid": uid, "attendees": "Zoe Park <zoe@studio.example>, new@x.example"})).len(), 3);
    assert!(whom(&s, "event.delete", json!({"uid": uid, "notify": false})).is_empty());
    assert!(whom(&s, "event.respond", json!({"uid": uid, "answer": "accepted"})).is_empty(), "one's own meeting");

    // Ana's invitation, open: her alone, whatever address the user goes by among its guests.
    let person = |who: (&str, &str)| Attendee { name: who.0.into(), email: who.1.into(), ..Default::default() };
    let theirs = CalEvent {
        uid: "mix@soundlab.example".into(),
        summary: "Mix".into(),
        start: NOW + 86_400,
        end: NOW + 90_000,
        organizer: Some(person(ANA)),
        attendees: vec![person(("Riley", "riley@studio.example")), person(("Zoe Park", "zoe@studio.example"))],
        ..Default::default()
    };
    deliver(&mut s, 1, ANA, "REQUEST", std::slice::from_ref(&theirs), NOW);
    let ana = ["Ana Exemple <ana@soundlab.example>"];
    assert_eq!(whom(&s, "invite.respond", json!({"answer": "accepted"})), ana);
    assert_eq!(whom(&s, "invite.propose", json!({"start": NOW + 100_000})), ana);
    assert!(whom(&s, "invite.respond", json!({"answer": "accepted", "send": false})).is_empty());
    assert_eq!(whom(&s, "mail.vote", json!({"choice": "Yes"})), ana);
    s.run("invite.respond", &json!({"answer": "accepted", "send": false})).unwrap();
    assert_eq!(whom(&s, "event.respond", json!({"uid": theirs.uid, "answer": "declined"})), ana);

    // Zoe proposes another time for the user's meeting: taken, every guest hears of it.
    let own = s.find_event(&uid).unwrap().1.event.clone();
    let counter = CalEvent { start: own.start + 7200, end: own.end + 7200, attendees: vec![person(("Zoe Park", "zoe@studio.example"))], ..own };
    deliver(&mut s, 2, ("Zoe Park", "zoe@studio.example"), "COUNTER", &[counter], NOW);
    assert_eq!(whom(&s, "invite.acceptProposal", json!({})), guests);

    let item = quatrelle_store::OutboxItem { id: 71, recipients: vec!["ana@example.com".into()], queued: NOW, ..Default::default() };
    s.store.as_ref().unwrap().outbox_add("sample", &item, b"To: ana@example.com\r\n\r\nhi\r\n").unwrap();
    s.run("folder.outbox", &json!({})).unwrap();
    assert_eq!(whom(&s, "outbox.send", json!({})), ["ana@example.com"]);
    done(s);
}
