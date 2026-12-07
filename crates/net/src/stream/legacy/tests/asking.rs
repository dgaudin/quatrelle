// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The question asked of an account's own server after it refused Quatrelle's hello, over the
//! connections an account makes (POP and IMAP with SSL/TLS from the start), against the
//! hand-written old server: what it chose is said, nothing but the second hello reaches it, a
//! server that answers nothing, junk or a byte at a time holds nothing up past the deadline,
//! and nothing is asked after STARTTLS or for a web address.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::time::{Duration, Instant};

use quatrelle_model::{Security, ServerConfig};

use super::super::{PATIENCE, Server, asked};
use super::servers::{Second, certificate, done, key_exchange, old_server, records, server_hello};

fn at(port: u16) -> ServerConfig {
    ServerConfig { host: "127.0.0.1".into(), port, security: Security::Tls }
}

/// A POP server that takes TLS 1.2 with RSA key exchange alone, as some hosts' still do: the
/// error names the version and the cipher, and the server hears nothing after the second hello.
#[test]
fn a_pop_server_that_takes_only_rsa_says_which() {
    let (port, server) = old_server(Second::Says(records(&server_hello(0x0303, 0x0035), 4096)));
    let e = crate::pop::Client::connect(&at(port)).err().map(|e| e.to_string()).unwrap_or_default();
    let heard = server.join().unwrap();
    assert!(heard.refused, "Quatrelle's own hello came first");
    assert!(e.contains("TLS 1.2") && e.contains("TLS_RSA_WITH_AES_256_CBC_SHA"), "{e}");
    assert!(e.starts_with(&format!("secure connection: {}: ", crate::stream::OLDER_ENCRYPTION)), "{e}");
    assert!(e.ends_with("(127.0.0.1)"), "{e}");
    let hello = heard.hello.unwrap_or_default();
    assert_eq!(hello.get(5), Some(&1), "the second connection carried a ClientHello: {hello:?}");
    assert_eq!(hello, super::super::hello("127.0.0.1"), "the hello, whole and alone");
    assert!(heard.after.is_empty(), "sent after the hello: {:?}", heard.after);
}

/// An IMAP server that takes DHE with a 1024-bit key: the key's length is read past its
/// certificate, which is passed over unread.
#[test]
fn an_imap_server_with_a_short_dhe_key_says_how_long() {
    let answer = [server_hello(0x0303, 0x009f), certificate(3000), key_exchange(128, 0xff), done()].concat();
    let (port, server) = old_server(Second::Says(records(&answer, 1000)));
    let e = crate::imap::Client::connect(&at(port)).err().map(|e| e.to_string()).unwrap_or_default();
    let heard = server.join().unwrap();
    assert!(e.contains("TLS 1.2") && e.contains("TLS_DHE_RSA_WITH_AES_256_GCM_SHA384") && e.contains("1024 bits"), "{e}");
    assert!(heard.after.is_empty(), "sent after the hello: {:?}", heard.after);
}

/// A server that takes what Quatrelle uses when it's asked again: its refusal was about
/// something else, and its own words stand.
#[test]
fn a_server_that_would_take_what_quatrelle_uses_keeps_its_words() {
    let (port, server) = old_server(Second::Says(records(&server_hello(0x0303, 0xc02f), 4096)));
    let e = crate::pop::Client::connect(&at(port)).err().map(|e| e.to_string()).unwrap_or_default();
    server.join().unwrap();
    assert!(e.contains("HandshakeFailure") && !e.contains("older encryption"), "{e}");
}

/// A server that says nothing to the second hello, one that answers junk, and one that answers
/// a byte at a time: none holds the connection up past the question's deadline, and each leaves
/// the refusal's own words.
#[test]
fn a_mute_a_garbled_or_a_trickling_answer_holds_nothing_up() {
    let mut x = 0x2545_f491u32;
    let junk: Vec<u8> = (0..4000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x.to_le_bytes()[0]
        })
        .collect();
    // DHE's hello a byte at a time, then a certificate that never ends, one byte every 20 ms. The
    // hello comes without pauses: a byte every 20 ms is 1.6 s for it, and a busy machine's sleeps
    // took it past the tests' 3 s (macOS on GitHub).
    let hello = server_hello(0x0303, 0x0039);
    let quick = 5 + hello.len();
    let slow = records(&[hello, certificate(60_000)].concat(), 16384);
    for second in [
        Second::Mute,
        Second::Says(junk.clone()),
        Second::Says([&[0x16, 3, 3][..], &junk].concat()),
        Second::Trickles(slow, quick, Duration::from_millis(20)),
    ] {
        let what = format!("{second:?}").chars().take(40).collect::<String>();
        let (port, server) = old_server(second);
        let began = Instant::now();
        let e = crate::pop::Client::connect(&at(port)).err().map(|e| e.to_string()).unwrap_or_default();
        let took = began.elapsed();
        assert!(took < PATIENCE + Duration::from_secs(3), "{what}: {took:?}");
        let heard = server.join().unwrap();
        assert!(heard.hello.is_some(), "{what}: asked");
        assert!(heard.after.is_empty(), "{what}: sent after the hello: {:?}", heard.after);
        if what.starts_with("Trickles") {
            // The hello came whole before the deadline: DHE, without its key's length.
            assert!(e.contains("TLS_DHE_RSA_WITH_AES_256_CBC_SHA") && !e.contains("bits"), "{what}: {e}");
        } else {
            assert!(e.contains("HandshakeFailure") && !e.contains("older encryption"), "{what}: {e}");
        }
    }
}

/// Nothing is asked of a server that refused the hello after STARTTLS (asking would mean
/// sending its commands again), nor of a web address (`stream::tls`: a picture's host, a server
/// found by discovery).
#[test]
fn nothing_is_asked_after_starttls_or_for_a_web_address() {
    // POP with STLS: a plain greeting, STLS taken, the hello refused.
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let pop = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut w = s.try_clone().unwrap();
        let mut r = BufReader::new(s);
        w.write_all(b"+OK ready\r\n").unwrap();
        let mut line = String::new();
        while r.read_line(&mut line).is_ok_and(|n| n > 0) && !line.to_ascii_uppercase().starts_with("STLS") {
            w.write_all(b"+OK\r\n").unwrap();
            line.clear();
        }
        w.write_all(b"+OK begin TLS\r\n").unwrap();
        let mut head = [0u8; 5];
        r.read_exact(&mut head).unwrap();
        let mut body = vec![0u8; usize::from(u16::from_be_bytes([head[3], head[4]]))];
        r.read_exact(&mut body).unwrap();
        w.write_all(&super::servers::REFUSED).unwrap();
        drop((r, w));
        // No second connection.
        l.set_nonblocking(true).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        l.accept().is_err()
    });
    let cfg = ServerConfig { host: "127.0.0.1".into(), port, security: Security::StartTls };
    let e = crate::pop::Client::connect(&cfg).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(pop.join().unwrap(), "asked after STARTTLS");
    assert!(e.contains("HandshakeFailure") && !e.contains("older encryption"), "{e}");

    // A web address: the old server's second connection never comes.
    let (port, server) = old_server(Second::Says(records(&server_hello(0x0303, 0x0035), 4096)));
    let sock = crate::stream::tcp("127.0.0.1", port).unwrap();
    let e = crate::stream::tls(sock, "127.0.0.1").err().map(|e| e.to_string()).unwrap_or_default();
    let heard = server.join().unwrap();
    assert!(heard.refused && heard.hello.is_none(), "asked for a web address");
    assert!(!e.contains("older encryption"), "{e}");
}

/// An answer is remembered for a while: an account reconnecting to a server that refuses it
/// doesn't ask it again each time.
#[test]
fn an_answer_is_remembered() {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, l.local_addr().unwrap().port()));
    let once = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut head = [0u8; 5];
        s.read_exact(&mut head).unwrap();
        let mut body = vec![0u8; usize::from(u16::from_be_bytes([head[3], head[4]]))];
        s.read_exact(&mut body).unwrap();
        s.write_all(&records(&server_hello(0x0301, 0x002f), 4096)).unwrap();
        // The listener goes with this thread: a second question would find nothing there.
    });
    let first = asked(Server::At(to), "pop.example.com");
    once.join().unwrap();
    assert_eq!(first.as_deref(), Some("TLS 1.0, TLS_RSA_WITH_AES_128_CBC_SHA"));
    assert_eq!(asked(Server::At(to), "pop.example.com"), first, "asked again");
}
