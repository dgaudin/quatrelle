// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared and may not have gone, whatever it is: its rules, apart from any server. How a
//! voice message goes by them is tried in `voice_tests.rs`.

use std::sync::{Arc, Weak};

use super::tries::{Going, Sending, Tries};

fn sending(token: &str, worker: &Weak<()>) -> Sending {
    Sending { who: "talk-0f".into(), token: token.into(), since: 3, worker: worker.clone() }
}

/// The same content in the same room is one try while it goes, and the next takes up where it
/// stopped; another content, or another room, is another try.
#[test]
fn a_content_has_one_try_at_a_time_in_a_room() {
    let (tries, worker) = (Tries::default(), Arc::new(()));
    let s = sending("abc123", &Arc::downgrade(&worker));
    let mut first = Going::begin(&tries, &s, [1; 32], "already going").unwrap().unwrap();
    assert!(Going::begin(&tries, &s, [1; 32], "already going").is_err_and(|e| e.to_string() == "already going"));
    let other = Going::begin(&tries, &sending("def456", &s.worker), [1; 32], "").unwrap().unwrap();
    assert_ne!(other.made.reference, first.made.reference);
    assert!(Going::begin(&tries, &s, [2; 32], "").unwrap().is_some());
    (first.made.at, first.made.shared) = (Some("/Talk/a.wav".into()), true);
    let reference = first.made.reference.clone();
    drop(first);
    let again = Going::begin(&tries, &s, [1; 32], "").unwrap().unwrap();
    assert_eq!((again.made.reference.as_str(), again.made.at.as_deref(), again.made.shared), (reference.as_str(), Some("/Talk/a.wav"), true));
}

/// One that went is forgotten once told; when its worker had stopped, the user was told it didn't
/// go: the next try says it did, once.
#[test]
fn one_that_went_unheard_is_said_the_next_time() {
    let (tries, worker) = (Tries::default(), Arc::new(()));
    let s = sending("abc123", &Arc::downgrade(&worker));
    let went = |tries: &Tries| {
        let mut going = Going::begin(tries, &s, [1; 32], "").unwrap().unwrap();
        (going.sent, going.made.shared) = (true, true);
        going.made.reference.clone()
    };
    let first = went(&tries);
    assert_ne!(went(&tries), first, "told: asked again on purpose, it goes again");
    let mut going = Going::begin(&tries, &s, [1; 32], "").unwrap().unwrap();
    drop(worker);
    (going.sent, going.made.shared) = (true, true);
    drop(going);
    assert!(Going::begin(&tries, &s, [1; 32], "").unwrap().is_none(), "said to be there");
    assert!(Going::begin(&tries, &s, [1; 32], "").unwrap().is_some(), "once");
}
