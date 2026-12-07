// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A server that takes only older encryption, written by hand in bytes: it refuses Quatrelle's
//! own hello with an alert, as a server with no cipher in common does, then answers the second
//! connection (the one asking what it takes) as a test says, and listens on to whatever the
//! client sends after its hello, which must be nothing.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A fatal `handshake_failure` alert (RFC 5246 §7.2), as OpenSSL sends it for "no shared cipher".
pub(crate) const REFUSED: [u8; 7] = [0x15, 3, 3, 0, 2, 2, 40];

/// How the server answers the second hello.
#[derive(Clone, Debug)]
pub(crate) enum Second {
    /// With these bytes (records), then it listens.
    Says(Vec<u8>),
    /// With nothing: it listens.
    Mute,
    /// With these bytes one at a time: the first so many without a pause, the others one every
    /// so often, for as long as the client listens.
    Trickles(Vec<u8>, usize, Duration),
}

/// What the server heard.
#[derive(Debug, Default)]
pub(crate) struct Heard {
    /// Quatrelle's own hello came, and was refused.
    pub(crate) refused: bool,
    /// The second hello, its whole record: `None` when no second connection came.
    pub(crate) hello: Option<Vec<u8>>,
    /// Everything the client sent after that hello, until it closed the connection.
    pub(crate) after: Vec<u8>,
}

/// A server on this computer's loopback that refuses the first hello and answers the second as
/// `second` says: its port, and what it heard once the client is done.
pub(crate) fn old_server(second: Second) -> (u16, JoinHandle<Heard>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let mut heard = Heard::default();
        let Some(mut first) = accept_within(&l, Duration::from_secs(10)) else { return heard };
        heard.refused = read_record(&mut first).is_some() && first.write_all(&REFUSED).is_ok();
        drop(first);
        // A test run before the question was asked gets no second connection: given up on
        // rather than waited for.
        let Some(mut s) = accept_within(&l, Duration::from_secs(5)) else { return heard };
        heard.hello = read_record(&mut s);
        match second {
            Second::Says(bytes) => {
                let _ = s.write_all(&bytes);
            }
            Second::Mute => {}
            Second::Trickles(bytes, quick, every) => {
                for (i, b) in bytes.into_iter().enumerate() {
                    if s.write_all(&[b]).is_err() {
                        return heard;
                    }
                    if i >= quick {
                        std::thread::sleep(every);
                    }
                }
            }
        }
        // What comes after the hello, until the client closes (what was read before an error
        // is kept).
        let _ = s.read_to_end(&mut heard.after);
        heard
    });
    (port, h)
}

/// The next connection, if one comes within `wait`.
fn accept_within(l: &TcpListener, wait: Duration) -> Option<TcpStream> {
    l.set_nonblocking(true).ok()?;
    let until = Instant::now() + wait;
    loop {
        match l.accept() {
            Ok((s, _)) => {
                s.set_nonblocking(false).ok()?;
                s.set_read_timeout(Some(Duration::from_secs(15))).ok()?;
                return Some(s);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}

/// One TLS record, header and body.
fn read_record(s: &mut TcpStream) -> Option<Vec<u8>> {
    let mut record = vec![0u8; 5];
    s.read_exact(&mut record).ok()?;
    let length = usize::from(u16::from_be_bytes([record[3], record[4]]));
    record.resize(5 + length, 0);
    s.read_exact(&mut record[5..]).ok()?;
    Some(record)
}

/// A handshake message of `kind` with `body`.
pub(crate) fn message(kind: u8, body: &[u8]) -> Vec<u8> {
    let n = body.len();
    let mut m = vec![kind, (n >> 16) as u8, (n >> 8) as u8, n as u8];
    m.extend_from_slice(body);
    m
}

/// `bytes` in handshake records of at most `size` bytes each.
pub(crate) fn records(bytes: &[u8], size: usize) -> Vec<u8> {
    bytes.chunks(size).flat_map(|c| [&[0x16, 3, 3][..], &u16::try_from(c.len()).unwrap().to_be_bytes(), c].concat()).collect()
}

/// A ServerHello choosing `version` and `suite`, with a session id and no extension.
pub(crate) fn server_hello(version: u16, suite: u16) -> Vec<u8> {
    let mut body = version.to_be_bytes().to_vec();
    body.extend([7u8; 32]);
    body.push(32);
    body.extend([9u8; 32]);
    body.extend(suite.to_be_bytes());
    body.push(0);
    message(2, &body)
}

/// A DHE ServerKeyExchange whose prime has `bytes` bytes, the first `first`; a generator and a
/// public value follow, and a signature nobody checks.
pub(crate) fn key_exchange(bytes: usize, first: u8) -> Vec<u8> {
    let mut prime = vec![0xffu8; bytes];
    prime[0] = first;
    let mut body = u16::try_from(bytes).unwrap().to_be_bytes().to_vec();
    body.extend(prime);
    body.extend([0, 1, 2]);
    body.extend(u16::try_from(bytes).unwrap().to_be_bytes());
    body.extend(vec![5u8; bytes]);
    body.extend([4, 1, 0, 2, 0xaa, 0xbb]);
    message(12, &body)
}

/// A certificate message of `size` bytes, as nothing but filler: what Quatrelle never reads.
pub(crate) fn certificate(size: usize) -> Vec<u8> {
    message(11, &vec![0x30u8; size])
}

/// ServerHelloDone.
pub(crate) fn done() -> Vec<u8> {
    message(14, &[])
}
