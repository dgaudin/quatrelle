// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge sent for later on Exchange, grommunio and Microsoft 365: its messages are handed
//! to the server a few a round, each once, with their time; stopped before it, they're taken back
//! from there, and none goes; what becomes of each is written down; and offline until its time has
//! passed, they go from here, once each.

use quatrelle_store::{Batch, Left, Mailing};

use super::last_word::exchange;
use super::*;

const MERGE: u64 = 1000;

fn rigs() -> [(&'static str, Rig); 3] {
    [("Exchange", exchange("Exchange")), ("grommunio", exchange("grommunio")), ("Microsoft 365", Rig::graph(|_| {}))]
}

/// A merge of `of` messages in the Outbox, to go at `at`, as the engine puts it there: from 1.
fn enter(store: &Store, acc: &AccountConfig, of: u64, at: i64) {
    let batch = Batch { id: MERGE, row: None };
    store.outbox_mailing_begin("a1", &Mailing { id: MERGE, of: of as usize, at, messages: (1..=of).collect(), ..Default::default() }).unwrap();
    let to = |id: u64| format!("p{id}@studio.example");
    let messages: Vec<(OutboxItem, Vec<u8>)> = (1..=of)
        .map(|id| {
            let raw = String::from_utf8(message(acc, id)).unwrap().replace("zoe@studio.example", &to(id));
            let item = OutboxItem {
                id,
                from: acc.email.clone(),
                recipients: vec![to(id)],
                queued: now(),
                not_before: at,
                batch: Some(batch.clone()),
                ..Default::default()
            };
            (item, raw.into_bytes())
        })
        .collect();
    store.outbox_mailing_add("a1", MERGE, &messages).unwrap();
    assert!(store.outbox_mailing_release("a1", MERGE).unwrap());
}

/// Whom each message in the server's folder `known` is for, the one address of each.
fn for_whom(rig: &Rig, known: &str) -> Vec<String> {
    let mut all: Vec<String> = rig
        .in_folder(known)
        .iter()
        .map(|raw| {
            let p = quatrelle_mime::parse(raw).unwrap();
            assert_eq!((p.to.len(), p.cc.len(), p.bcc.len()), (1, 0, 0), "someone sees another");
            p.to[0].email.clone()
        })
        .collect();
    all.sort();
    all
}

fn people(of: u64) -> Vec<String> {
    (1..=of).map(|id| format!("p{id}@studio.example")).collect()
}

#[test]
fn a_merge_for_later_is_handed_over_a_few_a_round_each_once() {
    for (what, rig) in rigs() {
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + 2 * HOUR;
        enter(&store, &rig.acc, 7, at);
        let mut w = connected(&rig, &store, &pool);
        w.flush_outbox();
        assert_eq!((rig.held(), rig.sent()), (vec![at; 5], 0), "{what}: a round's few");
        w.merge_round();
        assert_eq!((rig.held(), rig.sent()), (vec![at; 7], 0), "{what}");
        assert_eq!(for_whom(&rig, "outbox"), people(7), "{what}");
        assert!(store.outbox("a1").is_empty(), "{what}: left here: {:?}", store.outbox("a1"));
        let told = said(&pool).iter().filter(|e| matches!(e, Event::ServerHolds { .. })).count();
        assert_eq!(told, 7, "{what}");
        // Asked again, nothing more is handed over; its time come, each goes once.
        w.merge_round();
        w.flush_outbox();
        assert_eq!(rig.held().len(), 7, "{what}");
        rig.clock(at + 1);
        assert!(w.relist(), "{what}");
        w.flush_outbox();
        assert_eq!(rig.sent(), 7, "{what}");
        assert_eq!(for_whom(&rig, "sentitems"), people(7), "{what}");
    }
}

/// Stopped once the server has some of them, before their time: those are taken back from there,
/// the others never get there, and none goes.
#[test]
fn stopped_part_way_none_goes() {
    for (what, rig) in rigs() {
        let (store, pool, mut w, at) = handed(&rig, 5);
        store.outbox_mailing_stop("a1", MERGE).unwrap();
        rounds(&mut w);
        assert!(store.outbox("a1").is_empty() && rig.in_folder("outbox").is_empty(), "{what}");
        assert_eq!(left(&store), [0, 0, 0, 0], "{what}");
        at_their_time(&rig, &mut w, at);
        assert_eq!(rig.sent(), 0, "{what}");
        assert_eq!(told(&pool), (0, vec![]), "{what}");
    }
}

#[test]
fn its_time_passed_offline_it_goes_from_here_each_once() {
    for (what, rig) in rigs() {
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        enter(&store, &rig.acc, 7, now() - 60);
        let mut w = connected(&rig, &store, &pool);
        w.flush_outbox();
        assert_eq!(rig.sent(), 5, "{what}");
        w.merge_round();
        w.merge_round();
        w.flush_outbox();
        assert_eq!((rig.sent(), rig.held().len()), (7, 0), "{what}");
        assert_eq!(for_whom(&rig, "sentitems"), people(7), "{what}");
        assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
    }
}

/// A merge of 7 whose first `n` the server has, at the time given back.
fn handed(rig: &Rig, n: usize) -> (Store, Pool, Worker, i64) {
    let store = Store::failing();
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let at = now() + 2 * HOUR;
    enter(&store, &rig.acc, 7, at);
    let mut w = connected(rig, &store, &pool);
    w.flush_outbox();
    if n > 5 {
        w.merge_round();
    }
    assert_eq!(rig.held().len(), n);
    said(&pool);
    (store, pool, w, at)
}

/// Rounds until none asks for another.
fn rounds(w: &mut Worker) {
    w.flush_outbox();
    for _ in 0..20 {
        if w.merges.left {
            w.merge_round();
        }
    }
    assert!(!w.merges.left, "it never ends");
}

/// Of those that left the Outbox: how many went, are the server's, are asked back, may still go.
fn left(store: &Store) -> [usize; 4] {
    let m = store.outbox_mailing("a1", MERGE).unwrap();
    [Left::Sent, Left::Held, Left::AskedBack, Left::MayGo].map(|l| m.count(l))
}

/// Their time come, on the server, and a moment more here.
fn at_their_time(rig: &Rig, w: &mut Worker, at: i64) {
    rig.clock(at + 1);
    assert!(w.relist());
    w.held_there.iter_mut().for_each(|h| h.at = now() - 200);
    w.late_on_server();
    w.flush_outbox();
}

/// How many times the merge was said to wait, and what was said beside it.
fn told(pool: &Pool) -> (usize, Vec<String>) {
    let events = said(pool);
    let waits = events.iter().filter(|e| matches!(e, Event::MailingWaits { mailing: MERGE, again: true, .. })).count();
    (waits, events.into_iter().filter_map(|e| if let Event::Notice { message, .. } = e { Some(message) } else { None }).collect())
}

/// Stopped once the server has them all, before their time: each is taken back from there, none
/// goes, and nothing is left there. A few a round, as they went.
#[test]
fn stopped_in_the_servers_hands_none_goes() {
    for (what, rig) in rigs() {
        let (store, pool, mut w, at) = handed(&rig, 7);
        assert_eq!(left(&store), [0, 7, 0, 0], "{what}");
        assert_eq!(store.outbox_mailing_stop("a1", MERGE).unwrap(), (0, 7), "{what}");
        w.flush_outbox();
        assert_eq!((left(&store), w.merges.left), ([0, 0, 2, 0], true), "{what}: a round's few");
        rounds(&mut w);
        assert!(rig.in_folder("outbox").is_empty(), "{what}: left on the server");
        assert_eq!(left(&store), [0, 0, 0, 0], "{what}: none went");
        at_their_time(&rig, &mut w, at);
        assert_eq!((rig.sent(), told(&pool)), (0, (0, vec![])), "{what}");
    }
}

/// Stopped too late, their time past: they went, and are counted so.
#[test]
fn stopped_after_their_time_they_went() {
    for (what, rig) in rigs() {
        let (store, _pool, mut w, at) = handed(&rig, 7);
        rig.clock(at + 1);
        assert!(w.relist(), "{what}");
        store.outbox_mailing_stop("a1", MERGE).unwrap();
        rounds(&mut w);
        assert_eq!((rig.sent(), left(&store)), (7, [7, 0, 0, 0]), "{what}");
    }
}

/// Their time come: gone, each noted; those still in the server's Outbox may yet go.
#[test]
fn at_their_time_what_went_is_noted() {
    for (what, rig) in rigs() {
        let (store, pool, mut w, at) = handed(&rig, 7);
        at_their_time(&rig, &mut w, at);
        assert_eq!((rig.sent(), left(&store)), (7, [7, 0, 0, 0]), "{what}");
        assert_eq!(told(&pool).1, Vec::<String>::new(), "{what}");
    }
    let (what, rig) = &rigs()[0];
    let (store, pool, mut w, _) = handed(rig, 7);
    w.held_there.iter_mut().for_each(|h| h.at = now() - 200);
    w.late_on_server();
    w.late_on_server();
    assert_eq!(left(&store), [0, 0, 0, 7], "{what}: the server's clock is late");
    assert_eq!(told(&pool).1, Vec::<String>::new(), "{what}: counted, for the merge to say");
}

/// The server doesn't answer as they're asked back: one is asked for, not all, they still are to
/// come back, and do once it answers. Quatrelle may have been closed meanwhile.
#[test]
fn not_answered_they_are_asked_back_again() {
    for dialect in ["Exchange", "grommunio"] {
        let rig = exchange(dialect);
        let (store, pool, mut w, _) = handed(&rig, 7);
        let status = |to: Option<(u16, usize)>| match &rig.fake {
            Fake::Ews(s) => s.data.lock().unwrap().mapi.script.status = to,
            Fake::Graph(_) => panic!("an Exchange rig"),
        };
        status(Some((503, 100)));
        store.outbox_mailing_stop("a1", MERGE).unwrap();
        rounds(&mut w);
        rounds(&mut w);
        assert_eq!((left(&store), told(&pool)), ([0, 0, 7, 0], (1, vec![])), "{dialect}");
        status(None);
        drop(w);
        let mut w = connected(&rig, &store, &pool);
        rounds(&mut w);
        assert_eq!((left(&store), rig.in_folder("outbox").len()), ([0, 0, 0, 0], 0), "{dialect}");
    }
}

/// The server won't give them back: they may still go, each counted so, nothing said for each.
#[test]
fn not_given_back_they_may_still_go() {
    let rig = exchange("Exchange");
    let (store, pool, mut w, _) = handed(&rig, 7);
    match &rig.fake {
        // `RopAbortSubmit`, answered `ecUnableToAbort`.
        Fake::Ews(s) => s.data.lock().unwrap().mapi.script.refused = Some((0x34, 0x8004_0114)),
        Fake::Graph(_) => panic!("an Exchange rig"),
    }
    store.outbox_mailing_stop("a1", MERGE).unwrap();
    rounds(&mut w);
    assert_eq!((left(&store), told(&pool)), ([0, 0, 0, 7], (0, vec![])));
    assert!(w.held_there.is_empty(), "not asked for without end");
}

/// What the Outbox kept of the merge is lost (damaged, taken off by another program): its messages
/// aren't handed to the server, where nothing here would show nor stop them. Each says why, and
/// waits for the user's word.
#[test]
fn whose_file_is_lost_none_is_handed_over() {
    for (what, rig) in rigs() {
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + 2 * HOUR;
        for id in 1..=2 {
            let item = OutboxItem {
                id,
                from: rig.acc.email.clone(),
                recipients: vec![format!("p{id}@studio.example")],
                queued: now(),
                not_before: at,
                batch: Some(Batch { id: MERGE, row: None }),
                ..Default::default()
            };
            store.outbox_add("a1", &item, &message(&rig.acc, id)).unwrap();
        }
        let mut w = connected(&rig, &store, &pool);
        w.flush_outbox();
        w.merge_round();
        assert_eq!((rig.held().len(), rig.sent()), (0, 0), "{what}");
        let left = store.outbox("a1");
        assert_eq!(left.len(), 2, "{what}");
        assert!(left.iter().all(|i| i.error.as_deref().is_some_and(|e| e.contains("mail merge is lost"))), "{what}: {left:?}");
    }
}
