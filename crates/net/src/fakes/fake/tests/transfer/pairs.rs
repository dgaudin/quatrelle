// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Mail moved and copied between two accounts of every pair of kinds, from the first message read
//! to the carnet emptied.

use super::*;
use sha2::{Digest, Sha256};

/// Three messages: a read one, a flagged one and one as it came.
fn three(store: &Store, p: &Peer) {
    for s in ["one", "two", "three"] {
        p.deliver(store, "INBOX", &mail(s, s), s == "one");
    }
}

/// What a folder holds: each subject, read or not, and its source's SHA-256 (Graph makes a
/// message again from its fields: its Message-ID instead).
fn told(kind: Kind, held: &[Held]) -> Vec<(String, bool, String)> {
    let mut v: Vec<_> = held
        .iter()
        .map(|m| {
            let parsed = quatrelle_mime::parse(&m.raw).unwrap();
            let is = if kind == Kind::Graph { parsed.message_id } else { format!("{:x}", Sha256::digest(&m.raw)) };
            (parsed.subject, m.seen, is)
        })
        .collect();
    v.sort();
    v
}

/// The two accounts on two servers, three messages copied then moved: the target has them twice
/// with their marks, the source has them until they move, and nothing is left aside.
fn moves_and_copies(from_kind: Kind, to_kind: Kind) {
    let what = format!("{from_kind:?} to {to_kind:?}");
    let store = store(&format!("transfer-pair-{from_kind:?}-{to_kind:?}"));
    let (from, to) = (Peer::new(from_kind, "a1"), Peer::new(to_kind, "a2"));
    three(&store, &from);
    let mut pool = online(&store, &[&from, &to]);
    let was = told(to_kind, &from.held(&store, "INBOX"));
    assert_eq!(was.len(), 3, "{what}");
    let mut there = Vec::new();
    for copy in [true, false] {
        let what = format!("{what}, {}", if copy { "copied" } else { "moved" });
        lot_of(&store, "a1", &keys(&store, "a1", "INBOX"), &to.account(), "Work", copy);
        let done = drive(&mut pool, &store, &to, copy);
        assert_eq!((done.filed, done.kept.len()), (3, 0), "{what}: {:?}", done.kept);
        there.extend(was.clone());
        there.sort();
        assert_eq!(told(to_kind, &to.held(&store, "Work")), there, "{what}");
        let left = if copy { 3 } else { 0 };
        eventually(&format!("{what}: {left} left in the source"), || from.held(&store, "INBOX").len() == left);
        assert_eq!(store.transfer_lots("a1").unwrap().0.len(), 0, "{what}: the carnet is empty");
        assert_eq!(set_aside(&store, "a1"), 0, "{what}: nothing is left aside");
    }
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

// One test for each source, so that they run beside each other.
fn every_target(from: Kind) {
    for to in ALL {
        moves_and_copies(from, to);
    }
}

#[test]
fn every_pair_moves_and_copies_from_imap() {
    every_target(Kind::Imap);
}

#[test]
fn every_pair_moves_and_copies_from_jmap() {
    every_target(Kind::Jmap);
}

#[test]
fn every_pair_moves_and_copies_from_ews() {
    every_target(Kind::Ews);
}

#[test]
fn every_pair_moves_and_copies_from_graph() {
    every_target(Kind::Graph);
}

#[test]
fn every_pair_moves_and_copies_from_this_computer() {
    every_target(Kind::Local);
}
