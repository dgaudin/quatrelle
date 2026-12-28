// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A mail merge sent for later on Exchange, grommunio and Microsoft 365: its messages are handed
//! to the server a few a round, each once, with their time; stopped part way, the others never
//! go; and offline until its time has passed, they go from here, once each.

use quatrelle_store::{Batch, Mailing};

use super::last_word::exchange;
use super::*;

const MERGE: u64 = 1000;

fn rigs() -> [(&'static str, Rig); 3] {
    [("Exchange", exchange("Exchange")), ("grommunio", exchange("grommunio")), ("Microsoft 365", Rig::graph(|_| {}))]
}

/// A merge of `of` messages in the Outbox, to go at `at`, as the engine puts it there: from 1.
fn enter(store: &Store, acc: &AccountConfig, of: u64, at: i64) {
    let batch = Batch { id: MERGE, of: of as usize };
    store.outbox_mailing_begin("a1", &Mailing { id: MERGE, of: batch.of, messages: (1..=of).collect(), ..Default::default() }).unwrap();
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
                batch: Some(batch),
                ..Default::default()
            };
            (item, raw.into_bytes())
        })
        .collect();
    store.outbox_mailing_add("a1", &messages).unwrap();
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

#[test]
fn stopped_part_way_what_isnt_the_servers_never_goes() {
    for (what, rig) in rigs() {
        let store = Store::failing();
        let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
        let at = now() + 2 * HOUR;
        enter(&store, &rig.acc, 7, at);
        let mut w = connected(&rig, &store, &pool);
        w.flush_outbox();
        store.outbox_mailing_stop("a1", MERGE, |_| false).unwrap();
        w.merge_round();
        w.flush_outbox();
        assert_eq!((rig.held().len(), rig.sent()), (5, 0), "{what}");
        assert!(store.outbox("a1").is_empty(), "{what}: {:?}", store.outbox("a1"));
        rig.clock(at + 1);
        assert!(w.relist(), "{what}");
        w.flush_outbox();
        assert_eq!(rig.sent(), 5, "{what}: only those that were the server's");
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
