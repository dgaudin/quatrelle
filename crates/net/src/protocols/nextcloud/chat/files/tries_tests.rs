// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared and may not have gone, whatever it is: its rules, apart from any server but for
//! how far a room is looked through. How a voice message and files go by them is tried in
//! `voice_tests.rs` and `parcel_tests.rs`.

use std::sync::{Arc, Weak};

use super::super::worker_tests::{connecting, room, serving};
use super::tries::{Going, Put, Sending, Tries};
use crate::fake_nextcloud::Message;
use quatrelle_model::NextcloudError;

fn sending(token: &str, worker: &Weak<()>) -> Sending {
    Sending { who: "talk-0f".into(), token: token.into(), since: 3, worker: worker.clone() }
}

fn put(path: &str) -> Option<Put> {
    Some(Put { path: path.into(), draft: false })
}

/// The same content in the same room is one try while it goes, and the next takes up where it
/// stopped, with the reference it was given last; another content, or another room, is another try.
#[test]
fn a_content_has_one_try_at_a_time_in_a_room() {
    let (tries, worker) = (Tries::default(), Arc::new(()));
    let s = sending("abc123", &Arc::downgrade(&worker));
    let mut first = Going::begin(&tries, &s, [1; 32], "already going").unwrap();
    assert!(Going::begin(&tries, &s, [1; 32], "already going").is_err_and(|e| e.to_string() == "already going"));
    let other = Going::begin(&tries, &sending("def456", &s.worker), [1; 32], "").unwrap();
    assert_ne!(other.made.reference, first.made.reference);
    assert!(!Going::begin(&tries, &s, [2; 32], "").unwrap().sent);
    (first.made.at, first.made.shared, first.made.reference) = (put("/Talk/a.wav"), true, "0f-001".into());
    first.made.carried = Some("The plan".into());
    drop(first);
    let again = Going::begin(&tries, &s, [1; 32], "").unwrap();
    assert_eq!((again.made.reference.as_str(), &again.made.at, again.made.shared), ("0f-001", &put("/Talk/a.wav"), true));
    assert_eq!((again.made.carried.as_deref(), again.sent), (Some("The plan"), false));
}

/// One that went is forgotten once told; when its worker had stopped, the user was told it didn't
/// go: the next try says it did, once, and with what words.
#[test]
fn one_that_went_unheard_is_said_the_next_time() {
    let (tries, worker) = (Tries::default(), Arc::new(()));
    let s = sending("abc123", &Arc::downgrade(&worker));
    let went = |tries: &Tries| {
        let mut going = Going::begin(tries, &s, [1; 32], "").unwrap();
        assert!(!going.sent);
        (going.sent, going.made.shared) = (true, true);
        going.made.reference.clone()
    };
    let first = went(&tries);
    assert_ne!(went(&tries), first, "told: asked again on purpose, it goes again");
    let mut going = Going::begin(&tries, &s, [1; 32], "").unwrap();
    drop(worker);
    (going.sent, going.made.shared, going.made.carried) = (true, true, Some("The plan".into()));
    drop(going);
    // The next worker's.
    let worker = Arc::new(());
    let s = sending("abc123", &Arc::downgrade(&worker));
    let told = Going::begin(&tries, &s, [1; 32], "").unwrap();
    assert!(told.sent && told.made.carried.as_deref() == Some("The plan"), "said to be there");
    drop(told);
    assert!(!Going::begin(&tries, &s, [1; 32], "").unwrap().sent, "once");
}

/// A room where much was written since is looked through as far as the first try, no further; one
/// that keeps its messages says nothing, and nothing is known.
#[test]
fn a_share_is_looked_for_as_far_back_as_its_first_try() {
    let server = serving(vec![room("abc123", 1..=350)]);
    let n = connecting(&server)().unwrap();
    let worker = Arc::new(());
    let mut going = Going::begin(&Tries::default(), &sending("abc123", &Arc::downgrade(&worker)), [1; 32], "").unwrap();
    let name = |id: usize| server.data.lock().unwrap().chat.rooms[0].messages[id - 1].reference = going.made.reference.clone();
    assert_eq!(going.is_there(&n), Ok(false));
    assert_eq!(server.calls().len(), 4, "to the start of the room, then no more");
    name(3);
    assert_eq!(going.is_there(&n), Ok(false), "written before the first try: another's");
    name(4);
    assert_eq!(going.is_there(&n), Ok(true), "346 messages back");
    going.made.shared = true;
    server.data.lock().unwrap().chat.rooms[0].lobby = true;
    assert!(matches!(going.went_before(&n), Err(NextcloudError::Refused { status: 412, .. })));
    server.data.lock().unwrap().chat.rooms[0].lobby = false;
    assert_eq!(going.went_before(&n), Ok(true));
}

/// A room that never ends isn't read for ever.
#[test]
fn a_share_is_not_looked_for_without_end() {
    let long = (1..=1_500).map(|id| Message::said(id, "bob", "m")).collect();
    let server = serving(vec![crate::fake_nextcloud::ChatRoom { messages: long, ..room("abc123", 1..=1) }]);
    let going = Going::begin(&Tries::default(), &sending("abc123", &Weak::new()), [1; 32], "").unwrap();
    assert_eq!(going.is_there(&connecting(&server)().unwrap()), Ok(false));
    assert_eq!(server.calls().len(), 10);
}
