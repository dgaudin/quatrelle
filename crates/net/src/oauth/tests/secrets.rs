// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a token request keeps of the secrets it carries once it is over: the refresh token and the
//! client secret, which leave the process in the request and nowhere else.

use std::io::Write;
use std::net::TcpListener;
use std::time::Duration;

use quatrelle_shield::Zeroizing;
use quatrelle_shield::testing::Probe;

use super::*;

/// A secret made of a prefix (a freed block's first bytes are the allocator's) and a marker no
/// other test has, in a buffer that is wiped, with the probe for the marker.
fn marked_secret() -> (Zeroizing<String>, Probe) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    const PREFIX: &str = "the allocator's bookkeeping here";
    let mut raw = Zeroizing::new([0u8; 32]);
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut *raw).unwrap();
    let mut text = Zeroizing::new(String::with_capacity(PREFIX.len() + 64));
    text.push_str(PREFIX);
    for b in raw.iter() {
        text.push(char::from(HEX[usize::from(b >> 4)]));
        text.push(char::from(HEX[usize::from(b & 15)]));
    }
    let probe = Probe::of(&text.as_bytes()[PREFIX.len()..]);
    (text, probe)
}

/// A token service that refuses at once and never reads the request (it waits, the request stays
/// in the socket's buffer): the test's own process holds no other copy of what was asked with.
fn refusing() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://127.0.0.1:{}/token", l.local_addr().unwrap().port());
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = l.accept() {
            let body = br#"{"error":"invalid_grant"}"#;
            let head =
                format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(body);
            std::thread::sleep(Duration::from_millis(700));
        }
    });
    url
}

/// A refresh asked with the refresh token and the client secret leaves neither in freed memory.
#[test]
fn a_token_request_leaves_no_refresh_token_or_client_secret_behind() {
    let (refresh_token, refresh_probe) = marked_secret();
    let (client_secret, secret_probe) = marked_secret();
    let mut p = local(&refusing());
    p.client_secret = Some(client_secret);
    let (answer, _) = refresh_with_note(&p, &refresh_token);
    assert!(matches!(answer, Err(NetError::Auth(_))), "{answer:?}");
    drop((refresh_token, p));
    assert!(!refresh_probe.in_memory(), "the refresh token is still in memory after the request");
    assert!(!secret_probe.in_memory(), "the client secret is still in memory after the request");
}
