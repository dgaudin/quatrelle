// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Microsoft 365 says to a delete or a reminder answer: only "it isn't there" is done; a
//! refusal (access denied) is said and the change stays for the next sync.

use quatrelle_model::Op;
use quatrelle_model::pim::{Pim, ReminderAnswer, Tombstone};
use serde_json::json;

use super::*;

fn contact_deleted(href: &str) -> Pim {
    Pim { deleted: vec![Tombstone { href: format!("contact:{href}"), ..Default::default() }], ..Default::default() }
}

fn account() -> Data {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    d.calendars.push(("CAL1".into(), "Calendar".into()));
    d.calendars.push(("CAL2".into(), "Trips".into()));
    d
}

/// A delete Graph refuses (403) isn't taken for done: it is said, kept to be asked again, and
/// the contact is still on the server.
#[test]
fn a_refused_delete_is_said_and_kept() {
    let mut d = account();
    d.contacts.push(json!({"id": "CT1", "displayName": "Zoe Park"}));
    d.forbid.push("DELETE /me/contacts".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let pim = contact_deleted("CT1");
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_000).unwrap();
    assert!(sync.deleted.is_empty(), "still to delete: {:?}", sync.deleted);
    assert_eq!(sync.errors.len(), 1, "{:?}", sync.errors);
    assert_eq!(server.data.lock().unwrap().contacts.len(), 1);
    // Allowed again: it goes.
    server.data.lock().unwrap().forbid.clear();
    let sync = crate::graph_pim::sync(&c, &pim, 1_792_000_060).unwrap();
    assert_eq!(sync.deleted.len(), 1, "{:?} {:?}", sync.deleted, sync.errors);
}

/// A delete of what Graph no longer has (404) is done.
#[test]
fn a_delete_of_what_is_not_there_is_done() {
    let server = serve(account());
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let sync = crate::graph_pim::sync(&c, &contact_deleted("CT9"), 1_792_000_000).unwrap();
    assert_eq!(sync.deleted.len(), 1, "{:?}", sync.deleted);
    assert!(sync.errors.is_empty(), "{:?}", sync.errors);
}

/// A calendar already deleted on the server (404 to the `DELETE`) is done, not a change
/// that "wasn't kept"; one the server refuses (403) is said.
#[test]
fn a_calendar_already_deleted_on_the_server_is_done() {
    let server = serve(account());
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let st = crate::jmap::State::on_its_own();
    let gone = Op::DeleteCalendar { calendar: "NOPE".into() };
    assert!(crate::graph::apply_remote(&c, &st, &gone).is_ok(), "deleted already: done");
    server.data.lock().unwrap().forbid.push("DELETE /me/calendars".into());
    let refused = crate::graph::apply_remote(&c, &st, &Op::DeleteCalendar { calendar: "CAL2".into() });
    assert!(refused.is_err(), "refused: said");
    assert_eq!(server.data.lock().unwrap().calendars.len(), 2);
}

/// A reminder answer Graph refuses (403) isn't taken for given: it is said and kept; one for an
/// event that is gone (404) is let go.
#[test]
fn a_reminder_answer_graph_refuses_is_kept() {
    let mut d = account();
    d.events.push(json!({"id": "EV-one", "calendar": "CAL1", "subject": "Dentist"}));
    d.forbid.push("POST /me/events/EV-one/".into());
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    let answer = |href: &str| ReminderAnswer {
        calendar: "CAL1".into(),
        href: href.into(),
        uid: href.into(),
        occurrence: 1_793_782_800,
        series: false,
        all_day: false,
        snooze_until: None,
    };
    let kept = Pim { reminder_answers: vec![answer("EV-one")], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &kept, 1_793_782_000).unwrap();
    assert!(sync.answered.is_empty(), "kept: {:?}", sync.answered);
    assert!(sync.errors.iter().any(|e| e.starts_with("a reminder")), "{:?}", sync.errors);
    let gone = Pim { reminder_answers: vec![answer("EV-gone")], ..Default::default() };
    let sync = crate::graph_pim::sync(&c, &gone, 1_793_782_000).unwrap();
    assert_eq!(sync.answered, gone.reminder_answers, "gone: let go");
}

/// Mail deleted for good from Deleted Items while offline, and put back in the Inbox on another
/// device in the meantime: Graph keeps its id wherever it is (they're asked for immutable), so
/// deleting by it took out what was put back. It stays; the rest goes.
#[test]
fn mail_put_back_from_deleted_items_outlives_a_delete_made_offline() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let trash = d.folder("Deleted Items", None, Some("deleteditems"));
    let old = d.deliver(&trash, &mail("Old", "t1"), true, "2024-05-06T09:00:00Z");
    let wanted = d.deliver(&trash, &mail("Wanted after all", "t2"), true, "2024-05-07T09:00:00Z");
    let server = serve(d);
    let data = server.data.clone();
    let dir = std::env::temp_dir().join(format!("quatrelle-graph-put-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir).unwrap();
    let account = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
    let listed = |folder: &str| store.load_folder("a1", folder).map(|f| f.messages).unwrap_or_default();

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account: account.clone(), password: Some(Secret::from(TOKEN)) });
    eventually("Deleted Items listed", || listed("Deleted Items").len() == 2);
    pool.shutdown();
    let op = Op::Expunge { keys: listed("Deleted Items").into_iter().map(|m| m.key).collect(), tidy: false };
    store.apply_op("a1", &op).unwrap();
    store.add_op("a1", op).unwrap();
    data.lock().unwrap().messages.iter_mut().filter(|m| m.id == wanted).for_each(|m| m.folder = inbox.clone());

    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    pool.submit(Job::Start { account, password: Some(Secret::from(TOKEN)) });
    let there = |id: &str| data.lock().unwrap().messages.iter().any(|m| m.id == id);
    eventually("the other deleted", || !there(&old));
    eventually("the change done with", || store.load_ops("a1").is_ok_and(|ops| ops.is_empty()));
    assert!(there(&wanted), "put back, it stays");
    pool.shutdown();
    let _ = std::fs::remove_dir_all(&dir);
}
