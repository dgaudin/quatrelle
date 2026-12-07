// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! TLS's hybrid key exchange X25519MLKEM768: the bytes as a server's share (ML-KEM's
//! ciphertext, then an X25519 key) completing a fresh client exchange, as the X25519 share a
//! server without the hybrid answers, and as a client's share a server completes. Never a
//! panic; a share of any length but the exact one refused; one of that length gives a secret of
//! ML-KEM's 32 bytes then X25519's 32 (a ciphertext that doesn't decapsulate is rejected
//! implicitly) unless X25519 refuses its key.
#![no_main]

use libfuzzer_sys::fuzz_target;
use quatrelle_net::stream::kx::{CLIENT_SHARE_LEN, SERVER_SHARE_LEN, X25519_LEN, X25519MLKEM768};

fuzz_target!(|data: &[u8]| {
    // The client's side: a fresh key pair, the bytes as the server's answer.
    let Ok(client) = X25519MLKEM768.start() else { return };
    assert_eq!(client.pub_key().len(), CLIENT_SHARE_LEN);
    if let Ok(secret) = client.complete(data) {
        assert_eq!(data.len(), SERVER_SHARE_LEN, "a share of another length taken");
        assert_eq!(secret.secret_bytes().len(), 64);
    }
    // A server without the hybrid answers the X25519 share sent beside it.
    let Ok(client) = X25519MLKEM768.start() else { return };
    if client.complete_hybrid_component(data).is_ok() {
        assert_eq!(data.len(), X25519_LEN, "an X25519 key of another length taken");
    }
    // The server's side (Quatrelle's test servers): the bytes as a client's share.
    if let Ok(done) = X25519MLKEM768.start_and_complete(data) {
        assert_eq!(data.len(), CLIENT_SHARE_LEN, "a client share of another length taken");
        assert_eq!((done.pub_key.len(), done.secret.secret_bytes().len()), (SERVER_SHARE_LEN, 64));
    }
});
