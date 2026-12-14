// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A ticket whose sign-in began before an erasure never comes back, and the sweep wipes what is
//! stale without a lookup. The clock is given, never waited for.

use super::*;

fn keep_at(c: &mut Cache, st: Stamp, now: Now, name: &str, t: CachedTicket) -> bool {
    c.deposit(st, now, name, HOST, 1, t)
}

fn serves(c: &mut Cache, now: Now, name: &str) -> bool {
    c.with_ticket(now, name, HOST, 1, |_| ()).is_some()
}

#[test]
fn a_deposit_from_before_a_forget_is_refused() {
    let now = Now::real();
    let mut c = Cache::new();
    let before = c.stamp("a", HOST);
    c.forget("a", "MAIL.example.org");
    assert!(!keep_at(&mut c, before, now, "a", ticket(3600)), "the sign-in began before the forget");
    assert!(c.entries.is_empty());
    // A sign-in that began after is kept, and a forget of another host or name changes nothing.
    let after = c.stamp("a", HOST);
    c.forget("a", "other.example.org");
    c.forget("b", HOST);
    assert!(keep_at(&mut c, after, now, "a", ticket(3600)));
    assert!(serves(&mut c, now, "a"));
}

#[test]
fn a_deposit_from_before_a_forget_of_the_name_is_refused() {
    let now = Now::real();
    let mut c = Cache::new();
    let before = c.stamp("a", HOST);
    let other = c.stamp("b", HOST);
    c.forget_name("a");
    assert!(!keep_at(&mut c, before, now, "a", ticket(3600)));
    assert!(keep_at(&mut c, other, now, "b", ticket(3600)), "another name is not touched");
    let after = c.stamp("a", HOST);
    assert!(keep_at(&mut c, after, now, "a", ticket(3600)));
}

#[test]
fn a_deposit_from_before_a_clear_is_refused() {
    let name = "clear-test@EXAMPLE.ORG";
    let before = stamp(name, HOST);
    clear();
    assert!(!store(name, HOST, "pw", before, ticket(3600)), "the global cache, cleared while signing in");
    assert_eq!(with_ticket(name, HOST, "pw", |_| ()), None);
    assert!(store(name, HOST, "pw", stamp(name, HOST), ticket(3600)));
    assert_eq!(with_ticket(name, HOST, "pw", |_| ()), Some(()));
}

#[test]
fn too_many_counts_void_every_stamp_instead_of_growing() {
    let now = Now::real();
    let mut c = Cache::new();
    let before = c.stamp("a", HOST);
    for i in 0..MAX_MARKS * 2 {
        c.forget(&format!("user{i}"), HOST);
    }
    assert!(c.names.len() + c.keys.len() <= MAX_MARKS);
    assert!(!keep_at(&mut c, before, now, "a", ticket(3600)), "the old stamp is void, not forged");
    let after = c.stamp("a", HOST);
    assert!(keep_at(&mut c, after, now, "a", ticket(3600)));
}

#[test]
fn the_sweep_wipes_what_did_not_serve_for_an_hour_and_what_ends_soon() {
    let now = Now::real();
    let mut c = Cache::new();
    for (n, lives) in [("idle", 8 * 3600), ("ends", 6 * 60), ("fresh", 8 * 3600)] {
        let st = c.stamp(n, HOST);
        assert!(keep_at(&mut c, st, now, n, ticket(lives)));
    }
    assert_eq!(c.entries.len(), 3);
    c.sweep(later(now, 20));
    assert_eq!(c.entries.len(), 3, "nothing is stale yet");
    c.sweep(later(now, 61));
    assert_eq!(c.entries.len(), 2, "the ticket under 5 minutes from its end went, with no lookup");
    assert!(c.entries.iter().all(|e| e.name != "ends"));
    // "fresh" serves at 40 minutes; an hour and a second in, "idle" has not served for that long.
    assert!(serves(&mut c, later(now, 40 * 60), "fresh"));
    c.sweep(later(now, 3600 + 1));
    assert_eq!(c.entries.len(), 1, "an hour without serving");
    assert_eq!(c.entries[0].name, "fresh");
}

#[test]
fn the_global_sweep_serves_the_calling_threads_cache() {
    let name = "sweep-test@EXAMPLE.ORG";
    let now = Now::real();
    assert!(store(name, HOST, "pw", stamp(name, HOST), ticket(3600)));
    sweep_at(later(now, 3601));
    assert!(locked().entries.is_empty(), "wiped by the sweep, not by a lookup");
}

#[test]
fn hostile_bytes_are_never_an_accepted_server_answer() {
    for junk in [&[][..], &[0xa1][..], &[0xa1, 0x03, 0x0a, 0x01, 0x02][..], &[0x60, 0x82, 0xff, 0xff][..], &[0xff; 64][..]] {
        assert!(!server_answer_is_accepted(junk), "{junk:?}");
    }
}
