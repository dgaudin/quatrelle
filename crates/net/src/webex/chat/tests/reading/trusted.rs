// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What `lastActivity` is trusted for: the two worlds it may be of.

use super::*;
use crate::webex::chat::sync::rule::{Look, next_to_read};

fn look(id: &str, activity: i64, seen: i64, read_at: i64, lately: bool) -> Look<'_> {
    Look { id, activity, seen, read_at, lately, again: false }
}

/// It moves with every message: what moved is read, the last first, and nothing else is.
#[test]
fn if_it_moves_with_each_message_what_moved_is_read() {
    let mut all = vec![look("a", 10, 10, 5, true), look("b", 12, 10, 90, true), look("c", 15, 11, 90, true), look("d", 9, 9, 0, false)];
    assert_eq!(next_to_read(&all, 100, false), Some("c"));
    assert_eq!(next_to_read(&all, 100, true), Some("c"), "what moved goes before what may have");
    all[2].seen = 15;
    assert_eq!(next_to_read(&all, 100, false), Some("b"));
    // One read already whose messages didn't say what moved it leaves its place to the others.
    all[2] = Look { seen: 11, again: true, ..all[2] };
    assert_eq!(next_to_read(&all, 100, false), Some("b"));
    all[1].seen = 12;
    assert_eq!(next_to_read(&all, 100, false), Some("c"));
    all[2].seen = 15;
    assert_eq!(next_to_read(&all, 100, false), None);
}

/// It doesn't always: each is read in turn, those active lately more often, and none is forgotten.
#[test]
fn if_it_doesnt_always_every_space_is_read_in_turn() {
    let mut all: Vec<(String, i64, bool)> = (0..100).map(|n| (format!("s{n}"), 0, n < 30)).collect();
    let mut read = vec![0; 100];
    for turn in 1..=440i64 {
        let looks: Vec<Look> = all.iter().map(|(id, at, lately)| look(id, 7, 7, *at, *lately)).collect();
        let next = next_to_read(&looks, 1_000 + turn * 30, true).unwrap().to_string();
        let n = all.iter().position(|(id, _, _)| *id == next).unwrap();
        all[n].1 = 1_000 + turn * 30;
        read[n] += 1;
    }
    assert!(read.iter().all(|n| *n >= 1), "{read:?}");
    let of = |lately: &[i32]| lately.iter().sum::<i32>() / i32::try_from(lately.len()).unwrap();
    assert!(of(&read[..30]) >= 3 * of(&read[30..]), "{read:?}");
}

/// How long a message the activity keeps quiet about takes, at worst over thirty spaces, in seconds, and
/// how many requests a minute it costs.
fn worst(h: &mut Harness, name: &str, focused: bool) -> (u64, usize) {
    if focused {
        h.open("s0", true);
    }
    h.during(60);
    h.told();
    h.write("s17", name, "karim", 0, false);
    let (before, start) = (h.asked().len(), h.clock.now());
    while row(&h.told(), "s17").is_none_or(|r| r.unread == 0) {
        h.during(5);
        assert!((h.clock.now() - start).as_secs() < 3_600, "it never came");
    }
    let took = (h.clock.now() - start).as_secs();
    h.job(Job::Mark { chat: space_id("s17"), mark: quatrelle_model::pim::webex::Mark::All });
    (took, (h.asked().len() - before) * 60 / usize::try_from(took.max(1)).unwrap())
}

/// A message is never lost: found within a quarter of an hour the first time, then, the list known to miss
/// some, much sooner; always under the same cost.
#[test]
fn a_message_the_activity_keeps_quiet_about_arrives() {
    let mut h = harness(account(30));
    h.read_first();
    let (first, cost) = worst(&mut h, "q1", false);
    println!("not known to miss any: {first} s, {cost} a minute");
    assert!(first <= 16 * 60 && cost <= 21, "{first} s, {cost} a minute");
    // It is known to miss some, from the next list a minute later.
    h.during(75);
    let (then, cost) = worst(&mut h, "q2", false);
    println!("known to, in the background: {then} s, {cost} a minute");
    assert!(then <= 4 * 60 && cost <= 21, "{then} s, {cost} a minute");
    let (open, cost) = worst(&mut h, "q3", true);
    println!("known to, a conversation on screen: {open} s, {cost} a minute");
    assert!(open <= 8 * 60 && cost <= 21, "{open} s, {cost} a minute");
}

/// One never copied, deep in the list, isn't forgotten either.
#[test]
fn a_quiet_message_in_an_old_space_arrives_too() {
    let mut h = harness(account(60));
    h.read_first();
    h.write("s55", "deep", "karim", 0, false);
    h.during(5_400);
    assert_eq!(row(&h.told(), "s55").map(|r| r.unread), Some(1));
}
