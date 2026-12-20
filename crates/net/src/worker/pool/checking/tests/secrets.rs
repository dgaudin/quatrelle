// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What a check keeps of the password it signs in with, once the check is over.

use quatrelle_shield::Zeroizing;
use quatrelle_shield::testing::Probe;

use super::*;

/// A password made of a prefix (a freed block's first bytes are the allocator's) and a marker no
/// other test has, in a buffer that is wiped, with the probe for the marker.
fn marked_password() -> (Zeroizing<String>, Probe) {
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

/// A server that takes the connection, says nothing for `hold`, and hangs up.
fn silent_for(hold: Duration) -> (u16, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        if let Ok((socket, _)) = listener.accept() {
            std::thread::sleep(hold);
            drop(socket);
        }
    });
    (port, server)
}

/// The check's thread outlives its time limit when the server doesn't answer, with its own copy
/// of the password: that copy is wiped when the thread ends, not left in freed memory.
#[test]
fn a_check_that_got_no_answer_leaves_no_password_behind_once_its_thread_ends() {
    let (password, probe) = marked_password();
    let (port, server) = silent_for(Duration::from_millis(900));
    let a = AccountConfig { email: "me@studio.example".into(), username: "me@studio.example".into(), imap: at_port(port), ..Default::default() };
    let (incoming, _) = super::super::settings(&a, &password, None, Duration::from_millis(300));
    assert!(matches!(incoming, Checked::Failed { at: CheckedAt::Port, .. }), "{incoming:?}");
    drop(password);
    server.join().unwrap();
    // The thread saw the connection closed and ended.
    std::thread::sleep(Duration::from_millis(500));
    assert!(!probe.in_memory(), "the password is still in memory after the check's thread ended");
}
