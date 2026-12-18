// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Delay Delivery on Microsoft 365 (Graph): the server keeps the message, with its time, in the
//! account's Outbox; offline, it waits in Quatrelle's and goes to the server (or out, its time
//! passed) when the connection is back. Never before its time, never twice, never lost, whatever
//! the server answers. Exchange through EWS keeps it in Quatrelle's Outbox until its time (a
//! server may keep the time through EWS and still send it at once); both show the server's
//! Outbox. The fakes hold a message sent for later as the real servers do
//! (`fake_ews/route/deferred.rs`, `fake_graph/deferred.rs`). Time passing is the Outbox item's
//! time moved back ([`time_passes`]), never a wait on the clock.

use super::read_errors::{imap_account, worker};
use super::*;
use crate::exchange::delayed::{TIME_NOT_KEPT, utc};
use crate::fakes::{fake_ews, fake_graph};

const HOUR: i64 = 3600;

/// One of the two fakes, with what it was scripted with.
enum Fake {
    Ews(fake_ews::Server),
    Graph(fake_graph::Server),
}

/// An Exchange or Microsoft 365 account on its fake server.
struct Rig {
    fake: Fake,
    acc: AccountConfig,
    secret: &'static str,
}

/// The folders every mailbox has.
fn ews_data() -> fake_ews::Data {
    let mut d = fake_ews::Data::default();
    for (name, known) in
        [("Inbox", "inbox"), ("Drafts", "drafts"), ("Sent Items", "sentitems"), ("Deleted Items", "deleteditems"), ("Outbox", "outbox")]
    {
        d.folder(name, None, Some(known), "IPF.Note");
    }
    d
}

fn graph_data() -> fake_graph::Data {
    let mut d = fake_graph::Data::default();
    for (name, known) in
        [("Inbox", "inbox"), ("Drafts", "drafts"), ("Sent Items", "sentitems"), ("Deleted Items", "deleteditems"), ("Outbox", "outbox")]
    {
        d.folder(name, None, Some(known));
    }
    d
}

impl Rig {
    fn ews(script: impl FnOnce(&mut fake_ews::Data)) -> Rig {
        let mut d = ews_data();
        script(&mut d);
        let server = fake_ews::serve(d);
        let acc = AccountConfig {
            id: "a1".into(),
            email: "riley@contoso.example".into(),
            username: format!("{}\\{}", fake_ews::DOMAIN, fake_ews::USER),
            ews: Some(server.url.clone()),
            ..Default::default()
        };
        Rig { fake: Fake::Ews(server), acc, secret: fake_ews::PASSWORD }
    }

    fn graph(script: impl FnOnce(&mut fake_graph::Data)) -> Rig {
        let mut d = graph_data();
        script(&mut d);
        let server = fake_graph::serve(d);
        let acc = AccountConfig { id: "a1".into(), email: "me@contoso.example".into(), graph: Some(server.base.clone()), ..Default::default() };
        Rig { fake: Fake::Graph(server), acc, secret: fake_graph::TOKEN }
    }

    /// Both, unscripted.
    fn both() -> [Rig; 2] {
        [Rig::ews(|_| {}), Rig::graph(|_| {})]
    }

    fn what(&self) -> &'static str {
        match self.fake {
            Fake::Ews(_) => "ews",
            Fake::Graph(_) => "graph",
        }
    }

    /// The messages the server sent out.
    fn sent(&self) -> usize {
        match &self.fake {
            Fake::Ews(s) => s.data.lock().unwrap().sent.len(),
            Fake::Graph(s) => s.data.lock().unwrap().sent.len(),
        }
    }

    /// The messages the server holds for later, and when each goes.
    fn held(&self) -> Vec<i64> {
        match &self.fake {
            Fake::Ews(s) => s.data.lock().unwrap().deferred.held.iter().map(|(_, at)| *at).collect(),
            Fake::Graph(s) => s.data.lock().unwrap().deferred.held.iter().map(|(_, at)| *at).collect(),
        }
    }

    /// The messages in the server's folder `known` ("outbox", "sentitems", "drafts"…), as sent.
    fn in_folder(&self, known: &str) -> Vec<Vec<u8>> {
        match &self.fake {
            Fake::Ews(s) => {
                let d = s.data.lock().unwrap();
                let Some(f) = d.folders.iter().find(|f| f.known.as_deref() == Some(known)) else { return Vec::new() };
                d.items.iter().filter(|i| i.folder == f.id).map(|i| i.raw.clone()).collect()
            }
            Fake::Graph(s) => {
                let d = s.data.lock().unwrap();
                let Some(f) = d.folders.iter().find(|f| f.known.as_deref() == Some(known)) else { return Vec::new() };
                d.messages.iter().filter(|m| m.folder == f.id).map(|m| m.raw.clone()).collect()
            }
        }
    }

    /// The times messages were given, as written.
    fn times(&self) -> Vec<String> {
        match &self.fake {
            Fake::Ews(s) => s.data.lock().unwrap().deferred.times.clone(),
            Fake::Graph(s) => s.data.lock().unwrap().deferred.times.clone(),
        }
    }

    /// The messages taken out of the server's Outbox before their time.
    fn cancelled(&self) -> usize {
        match &self.fake {
            Fake::Ews(s) => s.data.lock().unwrap().deferred.cancelled.len(),
            Fake::Graph(s) => s.data.lock().unwrap().deferred.cancelled.len(),
        }
    }

    /// The server's clock set to `t`.
    fn clock(&self, t: i64) {
        match &self.fake {
            Fake::Ews(s) => s.data.lock().unwrap().deferred.clock = Some(t),
            Fake::Graph(s) => s.data.lock().unwrap().deferred.clock = Some(t),
        }
    }

    /// A copy of the message the user had sent for later, put in the server's Outbox by hand,
    /// held until `at`: as if Quatrelle had handed it over and lost the answer.
    fn put_in_outbox(&self, raw: &[u8], at: i64) {
        match &self.fake {
            Fake::Ews(s) => {
                let mut d = s.data.lock().unwrap();
                let outbox = d.folders.iter().find(|f| f.known.as_deref() == Some("outbox")).map(|f| f.id.clone()).unwrap();
                let id = d.deliver(&outbox, raw, true, "2026-12-17T08:00:00Z");
                d.deferred.held.push((id, at));
            }
            Fake::Graph(s) => {
                let mut d = s.data.lock().unwrap();
                let outbox = d.folders.iter().find(|f| f.known.as_deref() == Some("outbox")).map(|f| f.id.clone()).unwrap();
                let id = d.deliver(&outbox, raw, true, "2026-12-17T08:00:00Z");
                d.deferred.held.push((id, at));
            }
        }
    }

    /// The same account on a server that's gone: offline.
    fn offline(&self) -> AccountConfig {
        let gone = match self.fake {
            Fake::Ews(_) => Rig::ews(|_| {}),
            Fake::Graph(_) => Rig::graph(|_| {}),
        };
        let acc = AccountConfig { ews: gone.acc.ews.clone(), graph: gone.acc.graph.clone(), ..self.acc.clone() };
        drop(gone);
        acc
    }
}

/// The message sent for later as the Outbox keeps it: from the account, to Zoe, Bcc to Max (an
/// envelope recipient only).
fn message(acc: &AccountConfig, id: u64) -> Vec<u8> {
    format!(
        "From: {}\r\nTo: zoe@studio.example\r\nSubject: Report {id}\r\nDate: Thu, 17 Dec 2026 08:00:00 +0000\r\nMessage-ID: <{id}@studio.example>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain\r\n\r\nThe report.\r\n",
        acc.email
    )
    .into_bytes()
}

/// A message `id` put in Quatrelle's Outbox to go at `at`, as Send leaves it.
fn queue(store: &Store, acc: &AccountConfig, id: u64, at: i64) -> Vec<u8> {
    let raw = message(acc, id);
    let item = OutboxItem {
        id,
        from: acc.email.clone(),
        recipients: vec!["zoe@studio.example".into(), "max@studio.example".into()],
        sent_folder: None,
        queued: now(),
        not_before: at,
        ..Default::default()
    };
    store.outbox_add("a1", &item, &raw).unwrap();
    raw
}

/// Its time passed, for the Outbox's message `id` (what it was marked with kept).
fn time_passes(store: &Store, id: u64) {
    let mut item = store.outbox("a1").into_iter().find(|i| i.id == id).unwrap();
    item.not_before = now() - 1;
    store.outbox_update("a1", &item).unwrap();
}

/// What the worker said, until it says nothing for a moment.
fn said(pool: &Pool) -> Vec<Event> {
    let mut v = Vec::new();
    while let Some(e) = pool.wait(Duration::from_millis(150)) {
        v.push(e);
    }
    v
}

/// A worker for the rig's account, connected and its folders listed.
fn connected(rig: &Rig, store: &Store, pool: &Pool) -> Worker {
    let mut w = worker(rig.acc.clone(), rig.secret, store, pool);
    w.connect().unwrap();
    assert!(w.relist(), "{}", rig.what());
    w
}

/// Point 1: Send hands the message to the server with its time; nothing stays in Quatrelle's
/// Outbox, the engine is told when it goes, and the server sends it then, not before, once.
#[test]
fn a_delayed_message_is_handed_to_the_server_with_its_time() {
    let rig = Rig::graph(|_| {});
    let what = rig.what();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + 2 * HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert!(store.outbox("a1").is_empty(), "{what}: left in Quatrelle's Outbox: {:?}", store.outbox("a1"));
    let events = said(&pool);
    assert!(events.iter().any(|e| matches!(e, Event::ServerHolds { id: 7, at: t, .. } if *t == at)), "{what}: {events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::Sent { .. } | Event::SendFailed { .. })), "{what}: {events:?}");
    assert_eq!(rig.times(), [utc(at)], "{what}: the time given");
    assert_eq!(rig.held(), [at], "{what}");
    assert_eq!(rig.sent(), 0, "{what}: sent before its time");
    // In the server's Outbox, dated when it goes, the Bcc recipient kept.
    let waiting = rig.in_folder("outbox");
    assert_eq!(waiting.len(), 1, "{what}");
    let p = quatrelle_mime::parse(&waiting[0]).unwrap();
    assert_eq!(p.date, at, "{what}: dated when it goes");
    assert!(p.bcc.iter().any(|a| a.email == "max@studio.example"), "{what}: the Bcc lost: {:?}", p.bcc);
    assert!(rig.in_folder("drafts").is_empty(), "{what}: a draft left behind");
    // A minute before: still waiting; the server's clock past it: sent, once, into Sent Items.
    rig.clock(at - 60);
    w.flush_outbox();
    assert!(w.relist(), "{what}");
    assert_eq!(rig.sent(), 0, "{what}: sent before its time");
    rig.clock(at + 1);
    assert!(w.relist(), "{what}");
    w.flush_outbox();
    assert_eq!(rig.sent(), 1, "{what}");
    assert!(rig.in_folder("outbox").is_empty(), "{what}");
    assert_eq!(rig.in_folder("sentitems").len(), 1, "{what}");
    assert!(w.relist(), "{what}");
    assert_eq!(rig.sent(), 1, "{what}: sent twice");
}

/// Point 2: the server's Outbox is in the account's folder list, with what waits in it (sent for
/// later by Quatrelle, or by another client); the message deleted there before its time is never
/// sent.
#[test]
fn deleting_it_from_the_servers_outbox_cancels_it() {
    for rig in Rig::both() {
        let what = rig.what();
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + HOUR;
        rig.put_in_outbox(&quatrelle_mime::with_date(&message(&rig.acc, 7), at), at);
        let mut w = connected(&rig, &store, &pool);
        let folders = store.load_folders("a1").unwrap();
        let outbox = folders.iter().find(|f| f.role == FolderRole::Outbox).unwrap_or_else(|| panic!("{what}: no Outbox: {folders:?}"));
        assert!(outbox.mailbox.is_none() && outbox.selectable, "{what}: {outbox:?}");
        let trash = folders.iter().find(|f| f.role == FolderRole::Trash).unwrap().path.clone();
        // Read when shown: the user sees it waiting there.
        w.sync_one(&outbox.path);
        let cached = store.load_folder("a1", &outbox.path).unwrap();
        assert_eq!(cached.messages.len(), 1, "{what}: not shown in the Outbox");
        assert_eq!(cached.messages[0].subject, "Report 7", "{what}");
        // Delete (to Deleted Items), as the Delete button does.
        let keys = vec![cached.messages[0].key.clone()];
        store.apply_op("a1", &Op::Move { keys: keys.clone(), to: trash.clone() }).unwrap();
        store.add_op("a1", Op::Move { keys, to: trash }).unwrap();
        w.replay();
        assert!(store.load_ops("a1").unwrap().is_empty(), "{what}: the delete not made");
        assert!(rig.in_folder("outbox").is_empty(), "{what}");
        rig.clock(at + 60);
        assert!(w.relist(), "{what}");
        assert_eq!(rig.sent(), 0, "{what}: sent though deleted");
        assert_eq!(rig.cancelled(), 1, "{what}");
        // And Quatrelle doesn't send it either: nothing of it was kept here.
        w.flush_outbox();
        assert_eq!(rig.sent(), 0, "{what}");
    }
}

/// Point 3: offline at Send, it waits in Quatrelle's Outbox, its time shown; the connection back
/// before its time, it's handed over with its time; after, it's sent at once.
#[test]
fn offline_it_waits_here_then_goes_to_the_server_or_out() {
    let rig = Rig::graph(|_| {});
    let what = rig.what();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let later = now() + HOUR;
    queue(&store, &rig.acc, 7, later);
    queue(&store, &rig.acc, 8, later + HOUR);
    let mut away = worker(rig.offline(), rig.secret, &store, &pool);
    away.flush_outbox();
    let kept = store.outbox("a1");
    assert_eq!(kept.len(), 2, "{what}: {kept:?}");
    // Not marked refused nor maybe gone: it goes when the connection is back.
    let marked = |i: &OutboxItem| i.error.as_deref().is_some_and(|e| e.starts_with("refused:") || e.starts_with("unconfirmed:"));
    assert!(!kept.iter().any(marked), "{what}: {kept:?}");
    let events = said(&pool);
    assert!(events.iter().any(|e| matches!(e, Event::Queued { id: 7, .. })), "{what}: {events:?}");
    assert!(!events.iter().any(|e| matches!(e, Event::ServerHolds { .. })), "{what}: {events:?}");
    // Back, the second one's time passed meanwhile.
    time_passes(&store, 8);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
    let events = said(&pool);
    assert!(events.iter().any(|e| matches!(e, Event::ServerHolds { id: 7, at, .. } if *at == later)), "{what}: {events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Sent { id: 8, .. })), "{what}: {events:?}");
    assert_eq!(rig.held(), [later], "{what}");
    assert_eq!(rig.sent(), 1, "{what}: the one whose time passed, sent at once");
    assert_eq!(rig.times(), [utc(later)], "{what}: a time given to the one that went");
}

/// Point 4: an IMAP account keeps it in Quatrelle's Outbox until its time, as before; the
/// account has no server Outbox.
#[test]
fn an_imap_account_keeps_it_here() {
    let st = crate::fake::State::new();
    let port = crate::fake::serve_tcp(&st);
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = imap_account(port);
    assert!(!acc.server_holds_delayed());
    queue(&store, &acc, 7, now() + HOUR);
    let mut w = worker(acc, "pw", &store, &pool);
    w.connect().unwrap();
    w.flush_outbox();
    assert_eq!(store.outbox("a1").len(), 1);
    assert!(store.outbox("a1")[0].error.is_none());
    assert!(!said(&pool).iter().any(|e| matches!(e, Event::ServerHolds { .. } | Event::Sent { .. })));
}

/// Refused by the server (Exchange refuses the time; Microsoft 365 refuses it to be set): never
/// sent, kept in Quatrelle's Outbox marked so, and not handed again by itself, its time come or
/// not.
#[test]
fn refused_it_stays_here_and_never_goes_by_itself() {
    let rig = Rig::graph(|d| d.forbid = vec!["PATCH /me/messages/".into()]);
    let what = rig.what();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    let kept = store.outbox("a1");
    assert_eq!(kept.len(), 1, "{what}");
    assert!(kept[0].error.as_deref().is_some_and(|e| e.starts_with("refused:")), "{what}: {kept:?}");
    let events = said(&pool);
    assert!(events.iter().any(|e| matches!(e, Event::SendFailed { id: 7, unconfirmed: false, .. })), "{what}: {events:?}");
    assert!(rig.held().is_empty() && rig.in_folder("outbox").is_empty(), "{what}");
    // Graph: the draft it made is gone.
    assert!(rig.in_folder("drafts").is_empty(), "{what}: a draft left behind");
    time_passes(&store, 7);
    rig.clock(at + 60);
    w.flush_outbox();
    assert!(w.relist(), "{what}");
    assert_eq!(rig.sent(), 0, "{what}: sent though refused");
    assert_eq!(store.outbox("a1").len(), 1, "{what}: lost");
}

/// A server that takes the time but doesn't keep it (read back, the draft hasn't it): never asked
/// to send it, which would send it at once. It waits for its time in Quatrelle's Outbox, as on
/// any other account, not handed again meanwhile, and goes from here at its time.
#[test]
fn a_server_that_does_not_keep_the_time_never_sends_it_early() {
    let rig = Rig::graph(|d| d.deferred.ignored = true);
    let what = rig.what();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert_eq!(rig.sent(), 0, "{what}: sent before its time");
    assert!(rig.held().is_empty() && rig.in_folder("outbox").is_empty(), "{what}");
    assert!(rig.in_folder("drafts").is_empty(), "{what}: a draft left behind");
    let kept = store.outbox("a1");
    // Not a refusal: only that the server didn't keep the time.
    assert!(kept.len() == 1 && kept[0].error == Some(format!("kept here: {TIME_NOT_KEPT}")), "{what}: {kept:?}");
    let events = said(&pool);
    assert!(!events.iter().any(|e| matches!(e, Event::ServerHolds { .. } | Event::SendFailed { .. })), "{what}: {events:?}");
    assert!(events.iter().any(|e| matches!(e, Event::Queued { id: 7, error, .. } if error == TIME_NOT_KEPT)), "{what}: {events:?}");
    // Not handed again while it waits.
    w.flush_outbox();
    assert_eq!(rig.times().len(), 1, "{what}: handed again");
    // Its time: sent from here, once.
    time_passes(&store, 7);
    w.flush_outbox();
    assert_eq!(rig.sent(), 1, "{what}");
    assert!(store.outbox("a1").is_empty(), "{what}");
    assert!(said(&pool).iter().any(|e| matches!(e, Event::Sent { id: 7, .. })), "{what}");
}

/// The answer lost on the way (the connection cut once the server took it), or one that can't
/// be read: Quatrelle finds it in the server's Outbox, takes it out of its own, and never hands
/// it again; it goes once, at its time.
#[test]
fn an_answer_lost_is_looked_for_and_never_sends_it_twice() {
    let rigs = [Rig::graph(|d| d.sends_cut = 1), Rig::graph(|d| d.deferred.send_status = Some((500, 1)))];
    for (n, rig) in rigs.into_iter().enumerate() {
        let what = format!("{} {n}", rig.what());
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + HOUR;
        queue(&store, &rig.acc, 7, at);
        let mut w = connected(&rig, &store, &pool);
        w.flush_outbox();
        assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
        let events = said(&pool);
        assert!(events.iter().any(|e| matches!(e, Event::ServerHolds { id: 7, .. })), "{what}: {events:?}");
        assert_eq!(rig.held(), [at], "{what}");
        w.flush_outbox();
        // Quatrelle started again with the message still in its Outbox (its leaving not written).
        queue(&store, &rig.acc, 7, at);
        let mut again = connected(&rig, &store, &pool);
        again.flush_outbox();
        assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
        assert_eq!(rig.held(), [at], "{what}: handed twice");
        assert_eq!(rig.times().len(), 1, "{what}: handed twice");
        assert_eq!(rig.sent(), 0, "{what}: sent before its time");
        rig.clock(at + 1);
        assert!(again.relist(), "{what}");
        assert_eq!(rig.sent(), 1, "{what}");
    }
}

/// The answer lost, and the message not (yet) seen on the server: kept in Quatrelle's Outbox as
/// one that may have gone, never handed again by itself, sent before its time even less; found
/// in the server's Outbox later, it's taken out of Quatrelle's.
#[test]
fn a_message_that_may_be_the_servers_is_only_looked_for() {
    let rig = Rig::graph(|_| {});
    let what = rig.what();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    let raw = queue(&store, &rig.acc, 7, at);
    let mut item = store.outbox("a1").remove(0);
    item.error = Some("unconfirmed: the connection closed before the server answered".into());
    store.outbox_update("a1", &item).unwrap();
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    time_passes(&store, 7);
    w.flush_outbox();
    assert!(rig.times().is_empty() && rig.held().is_empty(), "{what}: handed again");
    assert_eq!(rig.sent(), 0, "{what}: sent again");
    assert_eq!(store.outbox("a1").len(), 1, "{what}: lost");
    assert!(!said(&pool).iter().any(|e| matches!(e, Event::ServerHolds { .. } | Event::Sent { .. })), "{what}");
    // There after all (its answer was only late): out of Quatrelle's Outbox.
    rig.put_in_outbox(&quatrelle_mime::with_date(&raw, now() + HOUR), now() + HOUR);
    w.flush_outbox();
    assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
    assert!(said(&pool).iter().any(|e| matches!(e, Event::ServerHolds { id: 7, .. })), "{what}");
    assert_eq!(rig.sent(), 0, "{what}");
}

/// Handed over, but Quatrelle's Outbox couldn't be told (the disk), and Quatrelle started again:
/// still there with nothing to say it went. Found on the server, it's never handed twice.
#[test]
fn handed_over_but_still_here_it_isnt_handed_twice() {
    let rig = Rig::graph(|_| {});
    let what = rig.what();
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert_eq!(rig.held(), [at], "{what}");
    // As it was before it was handed over.
    queue(&store, &rig.acc, 7, at);
    let mut again = connected(&rig, &store, &pool);
    again.flush_outbox();
    assert_eq!(rig.held(), [at], "{what}: handed twice");
    assert_eq!(rig.times().len(), 1, "{what}: handed twice");
    assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
    rig.clock(at + 1);
    assert!(again.relist(), "{what}");
    assert_eq!(rig.sent(), 1, "{what}");
}

/// The same, Quatrelle started again only after its time: the server sent it then, and the copy
/// still here is found in Sent Items, never sent a second time from here.
#[test]
fn handed_over_and_its_time_passed_it_isnt_sent_twice() {
    let rig = Rig::graph(|_| {});
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert_eq!(rig.held(), [at]);
    rig.clock(at + 1);
    assert!(w.relist());
    assert_eq!(rig.sent(), 1);
    queue(&store, &rig.acc, 7, at);
    time_passes(&store, 7);
    let mut again = connected(&rig, &store, &pool);
    again.flush_outbox();
    assert_eq!(rig.sent(), 1, "sent twice");
    assert!(store.outbox("a1").is_empty(), "{:?}", store.outbox("a1"));
}

/// Microsoft 365 unavailable (HTTP 503) when asked to send it, as busy past the client's waits
/// (HTTP 429): nothing was done, so its draft is taken out and it waits here, not marked as maybe
/// gone; handed over at the next round, once.
#[test]
fn busy_when_asked_it_is_handed_over_later() {
    let status = 503;
    let rig = Rig::graph(|d| d.deferred.send_status = Some((status, 1)));
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + HOUR;
    queue(&store, &rig.acc, 7, at);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    let kept = store.outbox("a1");
    assert_eq!(kept.len(), 1, "{status}");
    assert!(!kept[0].error.as_deref().is_some_and(|e| e.starts_with("unconfirmed:") || e.starts_with("refused:")), "{status}: {kept:?}");
    assert!(rig.held().is_empty() && rig.in_folder("drafts").is_empty(), "{status}: a draft left behind");
    assert!(said(&pool).iter().any(|e| matches!(e, Event::Queued { id: 7, .. })), "{status}");
    w.flush_outbox();
    assert!(store.outbox("a1").is_empty(), "{status}: {:?}", store.outbox("a1"));
    assert_eq!(rig.held(), [at], "{status}");
    assert_eq!(rig.sent(), 0, "{status}: sent before its time");
}

/// Exchange through EWS: kept in Quatrelle's Outbox until its time, never handed to the server
/// with it (a server may keep the time through EWS and send it at once); sent from here then.
#[test]
fn an_exchange_account_through_ews_keeps_it_here() {
    let rig = Rig::ews(|_| {});
    assert!(!rig.acc.server_holds_delayed());
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    queue(&store, &rig.acc, 7, now() + HOUR);
    let mut w = connected(&rig, &store, &pool);
    w.flush_outbox();
    assert!(rig.times().is_empty() && rig.held().is_empty());
    assert_eq!(rig.sent(), 0, "sent before its time");
    let kept = store.outbox("a1");
    assert!(kept.len() == 1 && kept[0].error.is_none(), "{kept:?}");
    assert!(!said(&pool).iter().any(|e| matches!(e, Event::ServerHolds { .. } | Event::Sent { .. })));
    time_passes(&store, 7);
    w.flush_outbox();
    assert_eq!(rig.sent(), 1);
    assert!(store.outbox("a1").is_empty());
    assert!(said(&pool).iter().any(|e| matches!(e, Event::Sent { id: 7, .. })));
}

/// The EWS half, kept for a MAPI submission (the worker doesn't ask it): the draft made with its
/// time and read back, held by the fake until then; one whose time isn't kept is never sent and
/// leaves no draft; one refused leaves none either.
#[test]
fn the_ews_half_keeps_its_rules() {
    let c = |rig: &Rig| crate::ews::Client::connect(rig.acc.ews.as_deref().unwrap(), &rig.acc.username, rig.secret, &rig.acc.email).unwrap();
    let to = ["zoe@studio.example".to_string(), "max@studio.example".to_string()];
    let at = now() + HOUR;
    let rig = Rig::ews(|_| {});
    let raw = quatrelle_mime::with_date(&message(&rig.acc, 7), at);
    crate::ews::send_at(&c(&rig), &raw, &to, at).unwrap();
    assert_eq!((rig.held(), rig.times(), rig.sent()), (vec![at], vec![utc(at)], 0));
    assert_eq!(crate::ews::found_on_server(&c(&rig), &raw).unwrap(), Some(crate::exchange::delayed::Found::Waiting));
    for (rig, what) in [(Rig::ews(|d| d.deferred.ignored = true), "ignored"), (Rig::ews(|d| d.deferred.refused = true), "refused")] {
        let e = crate::ews::send_at(&c(&rig), &raw, &to, at);
        assert!(e.is_err(), "{what}");
        assert_eq!(crate::exchange::delayed::time_not_kept(&e.unwrap_err()), what == "ignored", "{what}");
        assert!(rig.held().is_empty() && rig.in_folder("outbox").is_empty() && rig.in_folder("drafts").is_empty(), "{what}");
        assert_eq!(rig.sent(), 0, "{what}: sent");
    }
}
