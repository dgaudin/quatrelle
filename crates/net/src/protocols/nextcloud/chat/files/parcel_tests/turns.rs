// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Several parcels, and several workers: whose turn it is, and what one left the next.

use std::sync::Arc;

use quatrelle_model::pim::talk::PARCELS_WAITING;

use super::super::super::worker_tests::{Moved, harness_after};
use super::super::{MAX_TRANSFERS, Tries};
use super::*;

fn job(room: &str, ask: u64, parcel: NewParcel) -> Job {
    Job::Parcel { account: ACCOUNT.into(), room: room.into(), ask, parcel }
}

/// The rooms `abc1230`, `abc1231`…, each with three messages.
fn rooms(n: usize) -> Harness {
    let mut h = harness((0..n).map(|i| room(&format!("abc123{i}"), 1..=3)).collect());
    h.settle();
    h.take();
    with(&h, |d| d.calls.clear());
    h
}

/// The parcels of a room go one after the other, in the order they were asked: their files aren't
/// mixed.
#[test]
fn the_parcels_of_a_room_take_turns() {
    let dir = Dir::new("turns", &["a.txt", "b.txt", "c.txt"]);
    let mut h = budget(|_| {});
    let hold: Arc<_> = Arc::default();
    with(&h, |d| d.dav.hold_put = Some(Arc::clone(&hold)));
    h.job(job("abc123", 1, parcel(&dir.all(&["a.txt", "b.txt"]), "First")));
    hold.come();
    h.job(job("abc123", 2, parcel(&dir.all(&["c.txt"]), "Second")));
    h.w.parcels_turn();
    hold.let_go();
    assert_eq!(done(&mut h, 1), all_gone());
    assert!(!said(&h).iter().any(|(name, _)| name == "c.txt"));
    h.w.parcels_turn();
    assert_eq!(done(&mut h, 2), all_gone());
    assert_eq!(said(&h), pairs(&[("a.txt", ""), ("b.txt", "First"), ("c.txt", "Second")]));
}

/// A parcel is one transfer; past the transfers, a few parcels wait, one more is given back, and
/// each place that frees itself takes the next.
#[test]
fn a_few_parcels_wait_and_no_more() {
    let dir = Dir::new("queue", &["a.txt"]);
    let count = MAX_TRANSFERS + PARCELS_WAITING + 1;
    let mut h = rooms(count);
    let hold: Arc<_> = Arc::default();
    with(&h, |d| d.dav.hold_put = Some(Arc::clone(&hold)));
    for i in 0..count {
        h.job(job(&format!("abc123{i}"), u64::try_from(i).unwrap(), parcel(&dir.all(&["a.txt"]), "The plan")));
    }
    let last = count - 1;
    let (left, words) = done(&mut h, u64::try_from(last).unwrap());
    assert!(left.len() == 1 && left[0].1.contains("Too many") && words, "{left:?}");
    hold.come();
    hold.let_go();
    for i in 0..last {
        assert_eq!(done(&mut h, u64::try_from(i).unwrap()), all_gone(), "{i}");
        h.hear_all(std::time::Duration::from_millis(50));
        h.w.parcels_turn();
    }
    assert_eq!(with(&h, |d| d.dav.attachments.published.len()), last);
}

/// The network lost: what waited is given back at once, whole; what was on its way says how it went.
#[test]
fn without_the_network_no_parcel_waits() {
    let dir = Dir::new("offline", &["a.txt", "b.txt"]);
    let mut h = budget(|_| {});
    let hold: Arc<_> = Arc::default();
    with(&h, |d| d.dav.hold_put = Some(Arc::clone(&hold)));
    h.job(job("abc123", 1, parcel(&dir.all(&["a.txt"]), "")));
    hold.come();
    h.job(job("abc123", 2, parcel(&dir.all(&["b.txt"]), "The plan")));
    h.w.set_offline(true);
    h.w.work();
    let away = (vec![(0, TALK_AWAY.to_string())], true);
    assert_eq!(done(&mut h, 2), away);
    hold.let_go();
    assert_eq!(done(&mut h, 1), all_gone());
    assert_eq!(shared(&mut h, 3, parcel(&dir.all(&["b.txt"]), "The plan")), away);
    assert_eq!(said(&h), pairs(&[("a.txt", "")]));
}

/// Two workers of the same account on the same server: the second comes after the first.
fn one_after_the_other() -> (Harness, Harness) {
    let server = serving(vec![room("abc123", 1..=3)]);
    let tries = Tries::default();
    let ready = || {
        let who = (server.base.as_str(), "ana");
        let mut h = harness_after(quatrelle_store::Store::memory(), Some(server.clone()), connecting(&server), Moved::new(), who, tries.clone());
        h.settle();
        h.take();
        h
    };
    (ready(), ready())
}

/// The answer lost, then the worker stopped: the next one looks for it first, as the same worker
/// would have.
#[test]
fn a_new_worker_looks_for_what_the_last_one_shared() {
    let dir = Dir::new("next-worker", &["a.txt", "b.txt"]);
    let (mut first, mut second) = one_after_the_other();
    let both = || parcel(&dir.all(&["a.txt", "b.txt"]), "The plan");
    with(&first, |d| (d.dav.attachments.lose_next, d.chat.rooms[0].lobby) = (true, true));
    let (left, words) = shared(&mut first, 1, both());
    assert!(left.len() == 2 && words, "{left:?}");
    assert!(!first.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    drop(first);
    with(&second, |d| d.chat.rooms[0].lobby = false);
    assert_eq!(shared(&mut second, 2, both()), all_gone());
    assert_eq!(said(&second), pairs(&[("a.txt", ""), ("b.txt", "The plan")]));
    assert_eq!(puts(&second), 2);
}

/// The worker stopped while the files go up: the user is told they didn't go, and they go all the
/// same, with their words. Sent again meanwhile, nothing goes twice; after, they are said to be
/// there, words included; asked once more on purpose, they go again.
#[test]
fn sent_again_while_the_last_worker_still_sends_them_each_goes_once() {
    let dir = Dir::new("still-going", &["a.txt", "b.txt"]);
    let (mut first, mut second) = one_after_the_other();
    let both = || parcel(&dir.all(&["a.txt", "b.txt"]), "The plan");
    let hold: Arc<_> = Arc::default();
    with(&first, |d| d.dav.hold_put = Some(Arc::clone(&hold)));
    first.job(job("abc123", 1, both()));
    hold.come();
    assert!(!first.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    let events = Arc::clone(&first.events);
    drop(first);
    // `a.txt` is on its way: said so, whatever becomes of the other.
    second.job(job("abc123", 2, parcel(&dir.all(&["a.txt"]), "The plan")));
    assert_eq!(done(&mut second, 2), (vec![(0, PARCEL_TWICE.to_string())], true));
    hold.let_go();
    // Told by what sends them: no worker hears it any more.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let late = |e: &Event| matches!(e, Event::ParcelDone { ask: 1, left, caption_left: false, .. } if left.is_empty());
    while !events.lock().unwrap().iter().any(late) {
        assert!(std::time::Instant::now() < until, "the files never went");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let went = pairs(&[("a.txt", ""), ("b.txt", "The plan")]);
    assert_eq!(said(&second), went);
    assert_eq!(shared(&mut second, 3, both()), all_gone());
    second.settle();
    assert_eq!(said(&second), went, "said to be there, the words too");
    assert_eq!(shared(&mut second, 4, both()), all_gone());
    assert_eq!(said(&second).len(), 4);
}
