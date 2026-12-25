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

/// An account read here once, its worker stopped: what happens next is made offline.
struct Away {
    server: Server,
    dir: std::path::PathBuf,
    store: Store,
    account: AccountConfig,
}

impl Away {
    /// Mail read once in the folder `path`, `count` messages of it.
    fn after_reading(name: &str, d: Data, path: &str, count: usize) -> Away {
        let shared_mailboxes = d.shared.clone();
        let server = serve(d);
        let dir = std::env::temp_dir().join(format!("quatrelle-graph-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir).unwrap();
        let account = AccountConfig {
            id: "a1".into(),
            email: "me@contoso.example".into(),
            graph: Some(server.base.clone()),
            shared_mailboxes,
            ..Default::default()
        };
        let away = Away { server, dir, store, account };
        let pool = away.online();
        eventually("the folder listed", || away.listed(path).len() == count);
        // The numbers it gave them are kept a moment after the list.
        pool.shutdown_and_wait();
        away
    }

    fn online(&self) -> crate::worker::Pool {
        let mut pool = crate::worker::Pool::new(self.store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
        pool.submit(Job::Start { account: self.account.clone(), password: Some(Secret::from(TOKEN)) });
        pool
    }

    fn listed(&self, path: &str) -> Vec<quatrelle_model::MessageKey> {
        self.store.load_folder("a1", path).map(|f| f.messages.into_iter().map(|m| m.key).collect()).unwrap_or_default()
    }

    /// All of a folder's mail deleted for good here; the server learns of it later.
    fn deletes_all_of(&self, path: &str) {
        let op = Op::Expunge { keys: self.listed(path), tidy: false };
        self.store.apply_op("a1", &op).unwrap();
        self.store.add_op("a1", op).unwrap();
    }

    fn waiting(&self) -> usize {
        self.store.load_ops("a1").unwrap().len()
    }

    fn there(&self, id: &str) -> bool {
        self.server.data.lock().unwrap().messages.iter().any(|m| m.id == id)
    }

    /// What was asked with a word in it (`DELETE`…), requests in a `$batch` as well.
    fn asked(&self, what: &str) -> usize {
        self.server.data.lock().unwrap().calls.iter().filter(|c| c.contains(what)).count()
    }
}

impl Drop for Away {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Mail deleted for good while offline, and put back in the Inbox on another device in the
/// meantime: Graph keeps its id wherever it is (they're asked for immutable), so deleting by it
/// took out what was put back. It stays; the rest goes. From Deleted Items, from any other
/// folder, and from a mailbox shared with the account, where a colleague put it back.
#[test]
fn mail_moved_elsewhere_outlives_a_delete_made_offline() {
    let desk = "desk@contoso.example";
    for (name, path) in [("trash", "Deleted Items"), ("junk", "Junk Email"), ("shared", "desk@contoso.example/Deleted Items")] {
        let mut d = Data::default();
        let mut inbox = d.folder("Inbox", None, Some("inbox"));
        let trash = d.folder("Deleted Items", None, Some("deleteditems"));
        let mut from = trash;
        if name == "junk" {
            from = d.folder("Junk Email", None, Some("junkemail"));
        } else if name == "shared" {
            d.shared = vec![desk.into()];
            inbox = d.shared_folder(desk, "Inbox", None, Some("inbox"));
            from = d.shared_folder(desk, "Deleted Items", None, Some("deleteditems"));
        }
        let old = d.deliver(&from, &mail("Old", "t1"), true, "2024-05-06T09:00:00Z");
        let wanted = d.deliver(&from, &mail("Wanted after all", "t2"), true, "2024-05-07T09:00:00Z");
        let away = Away::after_reading(&format!("put-back-{name}"), d, path, 2);
        away.deletes_all_of(path);
        away.server.data.lock().unwrap().messages.iter_mut().filter(|m| m.id == wanted).for_each(|m| m.folder = inbox.clone());

        let mut pool = away.online();
        eventually("the other deleted", || !away.there(&old));
        eventually("the change done with", || away.waiting() == 0);
        assert!(away.there(&wanted), "{name}: put back, it stays");
        pool.shutdown();
    }
}

/// Graph not saying where one of them is (busy, its own trouble): none goes, and the deletion
/// waits. It went without that one, which came back, and nothing said so. Once Graph says, all
/// go; one deleted elsewhere meanwhile is passed over.
#[test]
fn a_delete_waits_while_graph_doesnt_say_where_a_message_is() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"));
    let trash = d.folder("Deleted Items", None, Some("deleteditems"));
    let ids: Vec<String> = (1..=3).map(|n| d.deliver(&trash, &mail(&format!("Old {n}"), &format!("t{n}")), true, "2024-05-06T09:00:00Z")).collect();
    let away = Away::after_reading("untold", d, "Deleted Items", 3);
    away.deletes_all_of("Deleted Items");
    away.server.data.lock().unwrap().unsaid.push((ids[1].clone(), 503));

    let mut pool = away.online();
    until(&pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(ids.iter().all(|id| away.there(id)), "none deleted");
    assert_eq!((away.asked("DELETE"), away.waiting()), (0, 1), "nothing sent, and it waits");

    {
        let mut d = away.server.data.lock().unwrap();
        d.unsaid.clear();
        d.messages.retain(|m| m.id != ids[0]);
    }
    pool.submit(Job::SyncAll { account: "a1".into() });
    eventually("the others deleted", || !ids.iter().any(|id| away.there(id)));
    eventually("the change done with", || away.waiting() == 0);
    pool.shutdown();
}

/// Where a folder's messages are is read from its list when they are many, a page for a
/// thousand: asked for one by one, the deletion took twice its time. Those the list hasn't are
/// asked for.
#[test]
fn many_messages_are_looked_for_in_their_folders_list() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let trash = d.folder("Deleted Items", None, Some("deleteditems"));
    let mut ids: Vec<String> = (0..250).map(|n| d.deliver(&trash, &mail("Old", &format!("t{n}")), true, "2024-05-06T09:00:00Z")).collect();
    let moved = d.deliver(&inbox, &mail("Wanted after all", "t-moved"), true, "2024-05-07T09:00:00Z");
    ids.extend([moved.clone(), "M-gone".into()]);
    let server = serve(d);
    let c = crate::graph::Client::connect(&server.base, TOKEN).unwrap();
    server.data.lock().unwrap().calls.clear();
    let said = crate::graph::whereabouts(&c, &trash, &ids, None).unwrap();
    assert_eq!(said.len(), ids.len(), "each one said");
    assert!(said.iter().all(|(id, at)| match at.as_deref() {
        None => id == "M-gone",
        Some(at) => at == if *id == moved { &inbox } else { &trash },
    }));
    let calls = server.data.lock().unwrap().calls.clone();
    assert_eq!(calls.iter().filter(|c| c.starts_with("GET /me/messages/")).count(), 2, "{calls:?}");
    // The folder gone: each is asked for.
    assert_eq!(crate::graph::whereabouts(&c, "F-gone", &ids, None).unwrap().len(), ids.len());
}

/// The ids of messages just listed lost as Quatrelle closed: a mark made offline finds its message by its
/// Message-ID; a deletion for good, of which nothing is left here, isn't taken for made: it's said, and the
/// message is back.
#[test]
fn a_change_whose_ids_were_lost_is_made_or_said() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let raw = |n: &str| format!("From: a@x.example\r\nSubject: {n}\r\nMessage-ID: <{n}@x.example>\r\n\r\nx\r\n").into_bytes();
    d.deliver(&inbox, &raw("first"), false, "2024-05-01T09:00:00Z");
    let away = Away::after_reading("lost-ids", d, "INBOX", 1);
    let before: Value = away.store.load_account_doc("a1", "jmap.json").unwrap();
    let ids: Vec<String> = {
        let mut d = away.server.data.lock().unwrap();
        ["marked", "deleted"].iter().map(|n| d.deliver(&inbox, &raw(n), false, "2024-05-02T09:00:00Z")).collect()
    };
    let pool = away.online();
    eventually("the folder listed", || away.listed("INBOX").len() == 3);
    pool.shutdown_and_wait();
    away.store.save_account_doc("a1", "jmap.json", &before).unwrap();
    let key = |n: &str| away.store.load_folder("a1", "INBOX").unwrap().messages.into_iter().find(|m| m.subject == n).unwrap().key;
    for op in [
        Op::SetFlag { keys: vec![key("marked")], flag: quatrelle_model::Flag::Seen, on: true, all: false },
        Op::Expunge { keys: vec![key("deleted")], tidy: false },
    ] {
        away.store.apply_op("a1", &op).unwrap();
        away.store.add_op("a1", op).unwrap();
    }
    let pool = away.online();
    let seen = until(&pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert_eq!(away.waiting(), 0);
    let said = seen.iter().filter(|e| matches!(e, Event::OpFailed { op: Op::Expunge { .. }, error, .. } if error.contains("no longer had"))).count();
    assert_eq!((said, away.asked("DELETE"), away.there(&ids[1])), (1, 0, true), "{seen:?}");
    assert!(away.server.data.lock().unwrap().messages.iter().find(|m| m.id == ids[0]).unwrap().read);
    assert_eq!(away.listed("INBOX").len(), 3, "back here");
    pool.shutdown_and_wait();
}

/// The message of a change moved out of its folder meanwhile, its id lost here, and another with its Message-ID
/// come there after it (a mailing list's): that one isn't changed. Its subject changed here, one still there is
/// found under the one it had (Graph says no size).
#[test]
fn a_message_sent_back_by_a_list_isnt_changed_for_the_one_lost() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let trash = d.folder("Deleted Items", None, Some("deleteditems"));
    let raw = |n: &str| format!("From: a@x.example\r\nSubject: {n}\r\nMessage-ID: <{n}@x.example>\r\n\r\nx\r\n").into_bytes();
    d.deliver(&inbox, &raw("first"), false, "2024-05-01T09:00:00Z");
    let away = Away::after_reading("lost-sent-back", d, "INBOX", 1);
    let before: Value = away.store.load_account_doc("a1", "jmap.json").unwrap();
    let ids: Vec<String> = {
        let mut d = away.server.data.lock().unwrap();
        ["left", "renamed"].iter().map(|n| d.deliver(&inbox, &raw(n), false, "2024-05-02T09:00:00Z")).collect()
    };
    let pool = away.online();
    eventually("the folder listed", || away.listed("INBOX").len() == 3);
    pool.shutdown_and_wait();
    away.store.save_account_doc("a1", "jmap.json", &before).unwrap();
    let key = |n: &str| away.store.load_folder("a1", "INBOX").unwrap().messages.into_iter().find(|m| m.subject == n).unwrap().key;
    let (left, renamed) = (key("left"), key("renamed"));
    let back = {
        let mut d = away.server.data.lock().unwrap();
        d.messages.iter_mut().filter(|m| m.id == ids[0]).for_each(|m| m.folder.clone_from(&trash));
        d.deliver(&inbox, &raw("left"), false, "2024-05-02T09:01:00Z")
    };
    let read = |k: &quatrelle_model::MessageKey| Op::SetFlag { keys: vec![k.clone()], flag: quatrelle_model::Flag::Seen, on: true, all: false };
    for op in [read(&left), read(&renamed), Op::SetSubject { key: renamed.clone(), subject: "New name".into(), was: "renamed".into() }] {
        away.store.apply_op("a1", &op).unwrap();
        away.store.add_op("a1", op).unwrap();
    }
    let pool = away.online();
    let seen = until(&pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    let is_read = |id: &str| away.server.data.lock().unwrap().messages.iter().any(|m| m.id == id && m.read);
    let said: Vec<&Op> = seen.iter().filter_map(|e| if let Event::OpFailed { op, .. } = e { Some(op) } else { None }).collect();
    assert_eq!((is_read(&back), is_read(&ids[1]), said), (false, true, vec![&read(&left)]), "{seen:?}");
    pool.shutdown_and_wait();
}

/// The server never answers about one message (it breaks on it: HTTP 503 each time), and answers all the rest:
/// the deletion that names it waits, and the change after it behind. After a day, over two starts here, it's
/// given up and said, its messages are back, and the one after it goes.
#[test]
fn a_delete_the_server_never_answers_about_is_given_up_after_a_day() {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"));
    let trash = d.folder("Deleted Items", None, Some("deleteditems"));
    let ids: Vec<String> = (0..3).map(|n| d.deliver(&trash, &mail("Old", &format!("t{n}")), true, "2024-05-06T09:00:00Z")).collect();
    let new = d.deliver(&inbox, &mail("New", "n1"), false, "2024-05-07T09:00:00Z");
    let away = Away::after_reading("held-a-day", d, "Deleted Items", 3);
    eventually("the Inbox listed", || away.listed("INBOX").len() == 1);
    away.deletes_all_of("Deleted Items");
    let read = Op::SetFlag { keys: away.listed("INBOX"), flag: quatrelle_model::Flag::Seen, on: true, all: false };
    away.store.apply_op("a1", &read).unwrap();
    away.store.add_op("a1", read).unwrap();
    away.server.data.lock().unwrap().unsaid.push((ids[1].clone(), 503));
    let is_read = || away.server.data.lock().unwrap().messages.iter().any(|m| m.id == new && m.read);
    let refused = |e: &Event| matches!(e, Event::OpFailed { op: Op::Expunge { .. }, error, .. } if error.contains("no clear answer"));
    let whole = |pool: &crate::worker::Pool| until(pool, "a whole sync", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));

    let mut pool = away.online();
    let mut seen = whole(&pool);
    pool.submit(Job::SyncAll { account: "a1".into() });
    seen.extend(whole(&pool));
    assert_eq!((away.waiting(), is_read(), seen.iter().filter(|e| refused(e)).count()), (2, false, 0), "it waits, and the next behind it");
    pool.shutdown_and_wait();
    // Quatrelle closed for three days (or the clock put forward): not a time it waited. Asked twice since, it isn't
    // given up (it went by when it first was, as this noted it).
    let held = || -> Value { away.store.load_account_doc("a1", "held-change.json").unwrap() };
    let mut before = held();
    before["since"] = json!(crate::worker::now() - 3 * 24 * 3600);
    away.store.save_account_doc("a1", "held-change.json", &before).unwrap();
    let mut pool = away.online();
    let mut seen = whole(&pool);
    pool.submit(Job::SyncAll { account: "a1".into() });
    seen.extend(whole(&pool));
    assert_eq!((away.waiting(), seen.iter().filter(|e| refused(e)).count()), (2, 0), "{seen:?}");
    pool.shutdown_and_wait();
    assert_eq!(held()["waited"], 0, "only what it waited, noted no more often than it's worth: {}", held());
    // It has waited a day.
    let mut day = held();
    day["waited"] = json!(24 * 3600 * 1000);
    away.store.save_account_doc("a1", "held-change.json", &day).unwrap();
    let mut pool = away.online();
    let seen = whole(&pool);
    assert_eq!((away.waiting(), seen.iter().filter(|e| refused(e)).count()), (2, 0), "not before the server is seen to answer the rest");
    pool.submit(Job::SyncAll { account: "a1".into() });
    let seen = whole(&pool);
    assert_eq!((away.waiting(), is_read(), seen.iter().filter(|e| refused(e)).count()), (0, true, 1), "{seen:?}");
    assert!(ids.iter().all(|id| away.there(id)) && away.asked("DELETE") == 0, "nothing deleted");
    assert_eq!(away.listed("Deleted Items").len(), 3, "they are back");
    pool.shutdown_and_wait();
    assert!(held()["op"].is_null(), "deleted again, they wait a day of their own");
}
