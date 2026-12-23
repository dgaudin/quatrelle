// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What was shared and may not have gone, whatever it is: its rules, apart from any server but for
//! how far a room is looked through. How a voice message and files go by them is tried in
//! `voice_tests.rs` and `parcel_tests.rs`.

use std::sync::{Arc, Weak};

use super::super::worker_tests::{Moved, connecting, room, serving};
use super::tries::{Given, Going, Put, Sending, Spot, Tries};
use crate::fake_nextcloud::{LOGIN, Message};
use quatrelle_model::NextcloudError;

fn sending(token: &str, worker: &Weak<()>) -> Sending {
    Sending { who: "talk-0f".into(), token: token.into(), spot: Spot::default(), since: 3, worker: worker.clone(), clock: Moved::new() }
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
    let mut first = Going::begin(&tries, &s, [1; 32], Given::Anew, "already going").unwrap();
    assert!(Going::begin(&tries, &s, [1; 32], Given::Anew, "already going").is_err_and(|e| e.to_string() == "already going"));
    let other = Going::begin(&tries, &sending("def456", &s.worker), [1; 32], Given::Anew, "").unwrap();
    assert_ne!(other.made.reference, first.made.reference);
    assert!(!Going::begin(&tries, &s, [2; 32], Given::Anew, "").unwrap().sent);
    (first.made.at, first.made.shared, first.made.reference) = (put("/Talk/a.wav"), true, "0f-001".into());
    first.made.carried = Some("The plan".into());
    drop(first);
    let again = Going::begin(&tries, &s, [1; 32], Given::Anew, "").unwrap();
    assert_eq!((again.made.reference.as_str(), &again.made.at, again.made.shared), ("0f-001", &put("/Talk/a.wav"), true));
    assert_eq!((again.made.carried.as_deref(), again.sent), (Some("The plan"), false));
}

/// What went is known to have gone for as long as it is remembered. Asked for again, it is the same when
/// it was given back as not known to have gone, or when its user never heard of it, which who asks
/// without saying either is told.
#[test]
fn what_went_is_the_same_as_far_as_its_user_knows() {
    let clock = Moved::new();
    let worker = Arc::new(());
    let s = Sending { clock: clock.clone(), ..sending("abc123", &Arc::downgrade(&worker)) };
    let same = |tries: &Tries, given: Given, first: &str| {
        let going = Going::begin(tries, &s, [1; 32], given, "").unwrap();
        assert!(!going.sent, "looked for first");
        let known = going.made.reference == first && going.made.shared;
        assert_eq!(going.went_unheard(), known && given == Given::Anew);
        known
    };
    // Heard by its user, or not: its parcel wasn't told; or its worker ended soon after.
    for (heard, how) in [(true, "told"), (false, "untold"), (false, "ending"), (true, "ended later")] {
        for (given, minutes) in [(Given::Anew, 1), (Given::Anew, 60), (Given::Kept, 60), (Given::Back, 60)] {
            let tries = Tries::default();
            let mut going = Going::begin(&tries, &s, [1; 32], Given::Anew, "").unwrap();
            (going.sent, going.made.shared, going.unheard) = (true, true, how == "untold");
            let first = going.made.reference.clone();
            drop(going);
            match how {
                "ending" => tries.worker_ends(&s.who, s.clock.unix() + 20),
                "ended later" => tries.worker_ends(&s.who, s.clock.unix() + 3_600),
                _ => tries.worker_ends("talk-of-another", s.clock.unix()),
            }
            clock.advance(minutes * 60);
            let wanted = given == Given::Back || !heard;
            assert_eq!(same(&tries, given, &first), wanted, "{how}, {given:?} after {minutes} min");
        }
    }
    // Its worker had ended by the time it went.
    let tries = Tries::default();
    let mut going = Going::begin(&tries, &s, [1; 32], Given::Anew, "").unwrap();
    (going.sent, going.made.shared) = (true, true);
    let first = going.made.reference.clone();
    drop(worker);
    drop(going);
    assert!(same(&tries, Given::Anew, &first));
}

/// Only so many are remembered: the first to go are those whose user knows they went.
#[test]
fn what_may_not_have_gone_is_remembered_the_longest() {
    let (tries, worker) = (Tries::default(), Arc::new(()));
    let s = sending("abc123", &Arc::downgrade(&worker));
    let one = |n: u8, sent: bool| {
        let mut going = Going::begin(&tries, &s, [n; 32], Given::Back, "").unwrap();
        let known = going.made.shared;
        (going.sent, going.made.shared) = (sent, true);
        known
    };
    assert!(!one(0, false));
    (1..=200).for_each(|n| assert!(!one(n, true)));
    assert!(one(0, false) && one(200, true) && !one(1, true));
}

/// A room where much was written since is looked through as far as the first try, no further; one
/// that keeps its messages says nothing, and nothing is known.
#[test]
fn a_share_is_looked_for_as_far_back_as_its_first_try() {
    let server = serving(vec![room("abc123", 1..=350)]);
    let n = connecting(&server)().unwrap().with_user_id(LOGIN);
    server.data.lock().unwrap().chat.rooms[0].messages.iter_mut().for_each(|m| m.actor_id = LOGIN.into());
    let worker = Arc::new(());
    let mut going = Going::begin(&Tries::default(), &sending("abc123", &Arc::downgrade(&worker)), [1; 32], Given::Anew, "").unwrap();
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

/// Only a message of the user's own is their share, by the id the server knows them by, or by that and
/// the server's name in a conversation of another one. Who they are not being known, nothing is.
#[test]
fn a_share_is_the_users_own() {
    let server = serving(vec![room("abc123", 1..=4)]);
    let n = || connecting(&server)().unwrap();
    let here = server.base.trim_start_matches("https://").to_string();
    let going = Going::begin(&Tries::default(), &sending("abc123", &Weak::new()), [1; 32], Given::Anew, "").unwrap();
    for (kind, who, ours) in [
        ("users", LOGIN.to_string(), true),
        ("users", "bob".into(), false),
        ("users", LOGIN.to_uppercase(), false),
        ("guests", LOGIN.into(), false),
        ("bots", LOGIN.into(), false),
        ("federated_users", format!("{LOGIN}@{here}/"), true),
        ("federated_users", format!("{LOGIN}@studio.example"), false),
        ("federated_users", format!("bob@{here}"), false),
        ("", String::new(), false),
    ] {
        let theirs = Message { reference: going.made.reference.clone(), actor_type: kind.into(), ..Message::said(4, &who, "m") };
        server.data.lock().unwrap().chat.rooms[0].messages[3] = theirs;
        assert_eq!(going.is_there(&n()), Ok(ours), "{kind} {who}");
    }
    server.data.lock().unwrap().user_id = Some(String::new());
    assert!(going.is_there(&n()).is_err());
}

/// A room that never ends isn't read for ever.
#[test]
fn a_share_is_not_looked_for_without_end() {
    let long = (1..=1_500).map(|id| Message::said(id, "bob", "m")).collect();
    let server = serving(vec![crate::fake_nextcloud::ChatRoom { messages: long, ..room("abc123", 1..=1) }]);
    let going = Going::begin(&Tries::default(), &sending("abc123", &Weak::new()), [1; 32], Given::Anew, "").unwrap();
    assert_eq!(going.is_there(&connecting(&server)().unwrap().with_user_id(LOGIN)), Ok(false));
    assert_eq!(server.calls().len(), 10);
}
