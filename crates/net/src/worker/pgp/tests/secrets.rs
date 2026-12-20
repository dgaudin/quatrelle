// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The copies of an OpenPGP key that pass through the pool's work: its hexadecimal text when it
//! is kept, its bytes when it is read back. All are wiped when they are let go.

use quatrelle_shield::Zeroizing;
use quatrelle_shield::testing::Probe;

use super::*;

/// Keeping a key makes the hexadecimal text of its secret part for the keychain: no copy of that
/// text is left in memory once it is kept (the keychain's own copy is sealed).
#[test]
fn a_key_kept_leaves_no_copy_of_its_hexadecimal_text() {
    let creds = MemoryCredentials::default();
    let a = account("z24");
    let key = ana();
    let at = key.secret.len() / 2;
    // A window of the text, of the secret part's middle: the probe keeps it masked.
    let probe = Probe::of(hex_secret(key.secret.get(at..at + 32).unwrap()).as_bytes());
    take(&creds, &a, &key).unwrap();
    assert!(!probe.in_memory(), "the key's hexadecimal text is left in memory after it was kept");
    // It is the key that was kept.
    assert_eq!(list(&creds, &a).len(), 1);
}

/// A key read back from the keychain is in a buffer of its size, wiped when dropped (not a
/// buffer that grew, which left its earlier copies behind).
#[test]
fn a_key_the_keychain_holds_in_text_is_read_in_a_wiped_buffer_of_its_size() {
    let creds = MemoryCredentials::default();
    let a = account("z24b");
    let key = ana();
    take(&creds, &a, &key).unwrap();
    let fp = list(&creds, &a).remove(0);
    let read: Zeroizing<Vec<u8>> = secret(&creds, &a, &fp).unwrap();
    assert_eq!(read.as_slice(), key.secret.as_slice());
    assert_eq!(read.capacity(), key.secret.len(), "no copy is left behind by a buffer that grew");
}

/// A message or key file handed to the pool (`Private`) is wiped when it is let go.
#[test]
fn a_private_text_let_go_is_wiped() {
    let mut text = Zeroizing::new(String::from("the allocator's bookkeeping here"));
    let mut raw = Zeroizing::new(vec![0u8; 32]);
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut raw[..]).unwrap();
    for b in raw.iter() {
        text.push_str(&format!("{b:02x}"));
    }
    let probe = Probe::of(&text.as_bytes()[32..]);
    let private = quatrelle_model::Private(text.as_bytes().to_vec());
    assert!(probe.in_memory(), "baseline: the probe sees the copy the text is made of");
    drop(private);
    drop(text);
    assert!(!probe.in_memory(), "the text a Private held is left in memory");
}
