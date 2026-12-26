// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A change to a server's rules is always answered, by its number, though it never went: the
//! account offline or stopped, or an error of Quatrelle's own.

use super::*;

fn set(account: &str, change: u64) -> Job {
    Job::SetServerRules { account: account.into(), rules: Vec::new(), delete: Vec::new(), categories: Vec::new(), order: Vec::new(), change }
}

/// The answers to changes come in: the number, whether it's said as a refusal is, and why.
fn answers(pool: &Pool) -> Vec<(u64, bool, String)> {
    pool.poll()
        .into_iter()
        .filter_map(|e| match e {
            Event::ServerRules { change: Some(n), read, error: Some(why), .. } => Some((n, !read, why)),
            _ => None,
        })
        .collect()
}

fn worker(pool: &Pool, store: &Store) -> Worker {
    let acc = AccountConfig { id: "a1".into(), email: "riley@studio.example".into(), ..Default::default() };
    let mut w = Worker::new(acc, Auth::held("pw", None), store.clone(), pool.sink.clone(), SyncOptions::default());
    // Waiting to be signed in: it handles jobs and connects to nothing.
    w.auth_failed = true;
    w
}

/// The account stopped (working offline, its settings changed) with changes still waiting: each
/// is answered. Dropped, they were waited for until Quatrelle closed.
#[test]
fn changes_waiting_as_the_account_stops_are_answered() {
    let store = crate::fake::tests_store("rules-lost-stopped");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let (tx, rx) = mpsc::channel();
    for change in [3, 4] {
        tx.send(set("a1", change)).unwrap();
    }
    drop(tx);
    worker(&pool, &store).run(rx);
    assert_eq!(answers(&pool), [(3, false, LOST.to_string()), (4, false, LOST.to_string())]);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A panic while a change is made: it's answered, and the next is made as ever.
#[test]
fn a_change_a_panic_stopped_is_answered() {
    let store = crate::fake::tests_store("rules-lost-panic");
    let pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let mut w = worker(&pool, &store);
    let (tx, rx) = mpsc::channel();
    tx.send(set(crate::worker::tests::TRIPS, 5)).unwrap();
    let thread = std::thread::spawn(move || {
        assert!(fenced(|| w.turn(&rx)).is_none(), "tripped");
        w.after_panic(&mut crate::worker::connect::Panics::default());
        w.rule_in_hand
    });
    assert_eq!(thread.join().unwrap(), None);
    assert_eq!(answers(&pool), [(5, false, LOST.to_string())]);
    drop(tx);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Asked for with the account not connected: answered at once, as not done.
#[test]
fn a_change_with_the_account_offline_is_answered() {
    let store = crate::fake::tests_store("rules-lost-offline");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(set("a1", 6));
    pool.submit(Job::DeleteServerRule { account: "a1".into(), id: "R1".into(), ours: Vec::new(), categories: Vec::new(), change: 7 });
    let offline = "the account is offline".to_string();
    assert_eq!(answers(&pool), [(6, true, offline.clone()), (7, true, offline)]);
    let _ = std::fs::remove_dir_all(store.root());
}
