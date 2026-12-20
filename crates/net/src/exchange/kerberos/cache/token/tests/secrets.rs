// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a token made from a kept ticket keeps while it waits for the server's answer.

use quatrelle_shield::Zeroizing;
use quatrelle_shield::testing::Probe;

use super::super::super::{KeySuite, SessionKey};
use super::*;

/// The state kept to check the server's AP-REP doesn't hold the session key in clear: the key
/// is open only while the answer is checked. The ticket's bytes come from the fake controller; its
/// key is a random one of the test's own, which no other copy in this process shares.
#[test]
fn the_state_kept_to_check_an_ap_rep_holds_the_session_key_sealed() {
    let (_kdc, _sspi_token, ticket) = exchanged_fresh(None);
    let mut key = Zeroizing::new(vec![0u8; 32]);
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut key).unwrap();
    let probe = Probe::of(&key);
    // Made in place from the buffer: no copy of the key by value is left on the stack.
    let sealed = quatrelle_shield::Sealed::new(&key);
    let ticket = CachedTicket { key: SessionKey { suite: KeySuite::Aes256, sealed }, ..ticket };
    drop(key);
    assert!(!probe.in_memory(), "the test's own key is in memory before the token is made");
    let (token, ap) = cached_token(&ticket, REALM, None).expect("a token");
    assert!(!probe.in_memory(), "the session key is in clear in memory while the token waits for its answer");
    // The state still checks an answer (here, one that isn't an AP-REP), opening its key to do so.
    assert!(finish_cached(&ap, &[0x30, 0x00]).is_err());
    assert!(!probe.in_memory(), "the session key is in memory after the answer was checked");
    drop((token, ap));
}
