// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Several parcels, and several workers: whose turn it is, and what one left the next.

use std::sync::Arc;

use quatrelle_model::pim::talk::PARCELS_WAITING;

use super::super::super::worker_tests::{Moved, harness_after};
use super::super::{MAX_TRANSFERS, Tries};
use super::*;

pub(super) fn job(room: &str, ask: u64, parcel: NewParcel) -> Job {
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
pub(super) fn one_after_the_other() -> (Harness, Harness) {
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

/// Waits for `there`, a minute at most.
pub(super) fn until(there: impl Fn() -> bool) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !there() {
        assert!(std::time::Instant::now() < end, "it never came");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The parcel 1 told to have gone whole.
fn all_went(e: &Event) -> bool {
    matches!(e, Event::ParcelDone { ask: 1, left, caption_left: false, .. } if left.is_empty())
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
    until(|| events.lock().unwrap().iter().any(all_went));
    let went = pairs(&[("a.txt", ""), ("b.txt", "The plan")]);
    assert_eq!(said(&second), went);
    let again = || NewParcel { again: both().files, ..both() };
    assert_eq!(shared(&mut second, 3, again()), all_gone());
    second.settle();
    assert_eq!(said(&second), went, "said to be there, the words too");
    assert_eq!(shared(&mut second, 4, both()), all_gone());
    assert_eq!(said(&second).len(), 4);
}

/// The worker stopped while the files are shared one after the other: those shared before it did
/// are given back with the others, as the words are, so they are known to be there too.
#[test]
fn stopped_between_two_files_none_goes_twice() {
    let dir = Dir::new("between", &["a.txt", "b.txt", "c.txt"]);
    let (mut first, mut second) = one_after_the_other();
    let all = || parcel(&dir.all(&["a.txt", "b.txt", "c.txt"]), "The plan");
    let hold: Arc<_> = Arc::default();
    with(&first, |d| d.dav.attachments.hold_publish = Some((1, Arc::clone(&hold))));
    first.job(job("abc123", 1, all()));
    hold.come();
    assert!(!first.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    let events = Arc::clone(&first.events);
    drop(first);
    hold.let_go();
    until(|| events.lock().unwrap().iter().any(all_went));
    let went = pairs(&[("a.txt", ""), ("b.txt", ""), ("c.txt", "The plan")]);
    assert_eq!(said(&second), went);
    assert_eq!(shared(&mut second, 2, NewParcel { again: all().files, ..all() }), all_gone());
    second.settle();
    assert_eq!(said(&second), went);
}

/// All of them went, and the worker was told to stop before it heard so: nobody is told, and they
/// are known to be there all the same.
#[test]
fn what_a_worker_had_no_time_to_tell_does_not_go_twice() {
    let dir = Dir::new("untold", &["a.txt", "b.txt"]);
    let (mut first, mut second) = one_after_the_other();
    let both = || parcel(&dir.all(&["a.txt", "b.txt"]), "The plan");
    first.job(job("abc123", 1, both()));
    until(|| first.w.transfers.load(std::sync::atomic::Ordering::SeqCst) == 0);
    assert!(!first.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    let events = Arc::clone(&first.events);
    drop(first);
    assert!(!events.lock().unwrap().iter().any(|e| matches!(e, Event::ParcelDone { .. })));
    let went = pairs(&[("a.txt", ""), ("b.txt", "The plan")]);
    assert_eq!(said(&second), went);
    assert_eq!(shared(&mut second, 2, NewParcel { again: both().files, ..both() }), all_gone());
    second.settle();
    assert_eq!(said(&second), went);
}

/// A file whose going its user never heard of, then taken out of the box and added anew (or asked for by
/// an agent): the same share, or a second one that is wanted, nobody can tell. However long after, it
/// isn't shared again, it is given back and said to be there; asked for once more, it is.
#[test]
fn a_file_that_went_unheard_is_said_to_be_there_and_goes_again_when_asked_once_more() {
    let dir = Dir::new("unheard", &["a.txt", "b.txt"]);
    for (hours, with_other) in [(0, false), (4, false), (4, true)] {
        let (mut first, mut second) = one_after_the_other();
        let one = || parcel(&dir.all(&["a.txt"]), "The plan");
        let hold: Arc<_> = Arc::default();
        with(&first, |d| d.dav.hold_put = Some(Arc::clone(&hold)));
        first.job(job("abc123", 1, one()));
        hold.come();
        let events = Arc::clone(&first.events);
        drop(first);
        hold.let_go();
        until(|| events.lock().unwrap().iter().any(all_went));
        second.advance(hours * 3_600);
        let there = (vec![(0, PARCEL_THERE.to_string())], !with_other);
        let asked = || if with_other { parcel(&dir.all(&["a.txt", "b.txt"]), "Both") } else { one() };
        assert_eq!(shared(&mut second, 2, asked()), there, "{hours} h");
        let mut went = vec![("a.txt", "The plan")];
        went.extend(with_other.then_some(("b.txt", "Both")));
        assert_eq!(said(&second), pairs(&went), "{hours} h");
        assert_eq!(shared(&mut second, 3, one()), all_gone());
        went.push(("a (1).txt", "The plan"));
        assert_eq!(said(&second), pairs(&went), "{hours} h");
    }
}

/// Heard of, then the account stops within the minute, which may be before it was listened to: the same
/// file shared again on purpose isn't let go of in silence.
#[test]
fn a_file_shared_again_as_its_account_comes_back_is_never_dropped_in_silence() {
    let dir = Dir::new("in-silence", &["a.txt"]);
    let (mut first, mut second) = one_after_the_other();
    let one = || parcel(&dir.all(&["a.txt"]), "");
    assert_eq!(shared(&mut first, 1, one()), all_gone());
    assert!(!first.w.job(Job::Stop { account: ACCOUNT.into(), forget: false }));
    drop(first);
    assert_eq!(shared(&mut second, 2, one()), (vec![(0, PARCEL_THERE.to_string())], false));
    assert_eq!(shared(&mut second, 3, one()), all_gone());
    assert_eq!(said(&second).len(), 2);
}

/// Told to have gone as the account was stopping, and given back all the same: sent again as nobody
/// knew about, hours later too, each is there once. Asked for anew, they are others.
#[test]
fn given_back_as_nobody_knew_they_are_there_whatever_was_told() {
    let dir = Dir::new("given-back", &["a.txt", "b.txt"]);
    let mut h = budget(|_| {});
    let both = || parcel(&dir.all(&["a.txt", "b.txt"]), "The plan");
    let again = || NewParcel { again: both().files, ..both() };
    let went = pairs(&[("a.txt", ""), ("b.txt", "The plan")]);
    assert_eq!(shared(&mut h, 1, both()), all_gone());
    for ask in [2, 3] {
        h.advance(4 * 3_600);
        assert_eq!(shared(&mut h, ask, again()), all_gone());
        h.settle();
        assert_eq!(said(&h), went);
    }
    // Deleted from the conversation meanwhile, they are shared again.
    with(&h, |d| d.chat.rooms[0].messages.retain(|m| m.id < 1_000));
    assert_eq!(shared(&mut h, 4, again()), all_gone());
    assert_eq!(said(&h), pairs(&[("a (1).txt", ""), ("b (1).txt", "The plan")]));
    assert_eq!(shared(&mut h, 5, both()), all_gone());
    assert_eq!(said(&h).len(), 4);
}

/// Without `media-caption` the words are the outbox's once the files went: these sent again, the
/// words aren't said twice. Gone with the outbox (the user signed out), they are said again.
#[test]
fn words_said_beside_the_files_are_said_once() {
    let dir = Dir::new("beside", &["a.txt", "b.txt"]);
    for forget in [false, true] {
        let (mut first, mut second) = one_after_the_other();
        with(&first, |d| d.chat.features_off = vec!["media-caption"]);
        let both = || parcel(&dir.all(&["a.txt", "b.txt"]), "The plan");
        let again = || NewParcel { again: both().files, ..both() };
        assert_eq!(shared(&mut first, 1, both()), all_gone());
        // Told to stop before the words went, though the files and they were said to have.
        if !forget {
            first.settle();
        }
        assert!(!first.w.job(Job::Stop { account: ACCOUNT.into(), forget }));
        drop(first);
        assert_eq!(shared(&mut second, 2, again()), all_gone());
        second.settle();
        assert_eq!(said(&second), pairs(&[("a.txt", ""), ("b.txt", ""), ("", "The plan")]), "{forget}");
    }
}
