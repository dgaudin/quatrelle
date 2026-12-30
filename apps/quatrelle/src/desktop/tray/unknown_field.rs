// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! D-Bus messages that once cut a program off from the bus for good, replayed: one whose header has a
//! field nobody knows (RUSTSEC-2026-0724), and one of a type nobody knows (RUSTSEC-2026-0740). The
//! specification says to ignore both.

use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use futures_lite::StreamExt;

/// A call of `Ping`, as bytes, with a header field of code 42 when `unknown`.
fn call(serial: u32, unknown: bool) -> Vec<u8> {
    let mut fields = Vec::new();
    let mut field = |code: u8, kind: u8, text: &str| {
        fields.resize(fields.len().next_multiple_of(8), 0);
        fields.extend([code, 1, kind, 0]);
        fields.extend(u32::try_from(text.len()).unwrap().to_le_bytes());
        fields.extend(text.as_bytes());
        fields.push(0);
    };
    field(1, b'o', "/");
    field(2, b's', "org.example.Probe");
    field(3, b's', "Ping");
    if unknown {
        field(42, b's', "a stranger's");
    }
    // Little-endian, a call that wants no answer, protocol 1, no body.
    let mut message = vec![b'l', 1, 1, 1];
    message.extend(0u32.to_le_bytes());
    message.extend(serial.to_le_bytes());
    message.extend(u32::try_from(fields.len()).unwrap().to_le_bytes());
    message.extend(fields);
    message.resize(message.len().next_multiple_of(8), 0);
    message
}

/// Signs in to the bus at the other end, as a peer does, sends it `messages`, then hangs up.
fn send(mut peer: UnixStream, messages: &[Vec<u8>]) {
    // A socket belongs to the user who made it.
    let me = std::fs::File::from(OwnedFd::from(peer.try_clone().unwrap())).metadata().unwrap().uid().to_string();
    let mut line = |say: &str| {
        peer.write_all(say.as_bytes()).unwrap();
        let mut answer = Vec::new();
        let mut byte = [0];
        while !answer.ends_with(b"\r\n") {
            peer.read_exact(&mut byte).unwrap();
            answer.extend(byte);
        }
        String::from_utf8(answer).unwrap()
    };
    let me: String = me.bytes().map(|b| format!("{b:02x}")).collect();
    let answer = line(&format!("\0AUTH EXTERNAL {me}\r\n"));
    assert!(answer.starts_with("OK "), "{answer}");
    peer.write_all(b"BEGIN\r\n").unwrap();
    for m in messages {
        peer.write_all(m).unwrap();
    }
}

/// The serial numbers of the `messages` a program reads from a peer, until number 3 or until it's
/// cut off.
fn read_of(messages: [Vec<u8>; 3]) -> Vec<u32> {
    let (here, there) = UnixStream::pair().unwrap();
    there.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let sent = std::thread::spawn(move || send(there, &messages));
    let guid = zbus::Guid::generate();
    let read = zbus::block_on(async {
        // The stream from the start: a message read before there is one is lost.
        let mut calls = zbus::connection::Builder::unix_stream(here).server(guid).p2p().build_message_stream().await.unwrap();
        let mut read = Vec::new();
        while read.last() != Some(&3) {
            match calls.next().await {
                Some(Ok(m)) => read.push(m.primary_header().serial_num().get()),
                cut => {
                    eprintln!("cut off after {read:?}: {cut:?}");
                    break;
                }
            }
        }
        read
    });
    sent.join().unwrap();
    read
}

#[test]
fn a_header_field_nobody_knows_leaves_the_bus_connected() {
    assert_eq!(read_of([call(1, false), call(2, true), call(3, false)]), [1, 2, 3]);
}

#[test]
fn a_message_of_a_type_nobody_knows_is_passed_over() {
    let mut odd = call(2, false);
    // The second byte is the message's type: 1 to 4 are the ones there are.
    odd[1] = 42;
    assert_eq!(read_of([call(1, false), odd, call(3, false)]), [1, 3]);
}
