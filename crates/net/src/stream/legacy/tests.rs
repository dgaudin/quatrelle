// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The hello, and the reader of a server's answer to it as hostile input.

use std::io::{self, Read, Write};

use super::*;
use servers::{certificate, done, key_exchange, message, records, server_hello};

mod asking;
pub(crate) mod servers;

fn read(bytes: &[u8]) -> Option<Choice> {
    answer(&mut &bytes[..])
}

/// The hello is one handshake record with every suite and the server's name, none for an
/// address or a name DNS can't carry, and no TLS 1.3 (no `supported_versions`, no key share).
#[test]
fn the_hello_offers_the_older_kinds_and_names_the_server() {
    let h = hello("pop.example.com");
    assert_eq!(&h[..3], &[0x16, 3, 1]);
    assert_eq!(usize::from(u16::from_be_bytes([h[3], h[4]])), h.len() - 5);
    assert_eq!(h[5], 1, "a ClientHello");
    let has = |h: &[u8], needle: &[u8]| h.windows(needle.len()).any(|w| w == needle);
    assert!(has(&h, b"pop.example.com"));
    for suite in [0x0035u16, 0x0039, 0x009f, 0xc014, 0xc02f, 0x000a] {
        assert!(has(&h, &suite.to_be_bytes()), "{suite:04x}");
    }
    // The extensions, after the version, random, empty session, suites and compression.
    let suites = usize::from(u16::from_be_bytes([h[44], h[45]]));
    let mut at = 46 + suites + 2 + 2;
    let mut kinds = Vec::new();
    while let Some(ext) = h.get(at..at + 4) {
        kinds.push(u16::from_be_bytes([ext[0], ext[1]]));
        at += 4 + usize::from(u16::from_be_bytes([ext[2], ext[3]]));
    }
    assert_eq!(at, h.len(), "the extensions fill the hello");
    assert_eq!(kinds, [0x0000, 0x000a, 0x000b, 0x000d, 0xff01], "no supported_versions, no key share");
    assert_eq!(&h[9..11], &[3, 3], "TLS 1.2 at most");
    assert!(!has(&hello("192.0.2.7"), b"192.0.2.7"));
    assert!(!has(&hello("pop\r\n.example.com"), b"pop\r\n"));
    assert!(!has(&hello("::1"), b"::1"));
}

/// RSA key exchange, as some hosts' POP servers still choose: named.
#[test]
fn rsa_key_exchange_is_named() {
    let c = read(&records(&server_hello(0x0303, 0x0035), 4096)).unwrap();
    assert_eq!(c, Choice { version: 0x0303, suite: 0x0035, dh_bits: None });
    assert_eq!(said(&c).unwrap(), "TLS 1.2, TLS_RSA_WITH_AES_256_CBC_SHA");
}

/// DHE: the key's length is read past the certificates, across records of any size.
#[test]
fn a_dhe_key_says_how_long_it_is() {
    let all = [server_hello(0x0303, 0x009f), certificate(5000), key_exchange(128, 0xff), done()].concat();
    for size in [1, 100, 16384] {
        let c = read(&records(&all, size)).unwrap();
        assert_eq!(c.dh_bits, Some(1024), "records of {size}");
    }
    assert_eq!(said(&read(&records(&all, 3000)).unwrap()).unwrap(), "TLS 1.2, TLS_DHE_RSA_WITH_AES_256_GCM_SHA384, DHE 1024 bits");
    // A prime whose first byte has leading zeros is counted in bits.
    let odd = [server_hello(0x0303, 0x0039), key_exchange(128, 0x01)].concat();
    assert_eq!(read(&records(&odd, 4096)).unwrap().dh_bits, Some(1017));
    // No key message before the end: the choice still stands.
    let cut = [server_hello(0x0303, 0x0039), done()].concat();
    let c = read(&records(&cut, 4096)).unwrap();
    assert_eq!(c.dh_bits, None);
    assert_eq!(said(&c).unwrap(), "TLS 1.2, TLS_DHE_RSA_WITH_AES_256_CBC_SHA");
    // A prime said longer than its message: no length.
    let mut lying = key_exchange(16, 0xff);
    lying[4] = 0xff;
    assert_eq!(read(&records(&[server_hello(0x0303, 0x0039), lying].concat(), 4096)).unwrap().dh_bits, None);
}

/// An old version, an older cipher, and what Quatrelle uses (said as nothing: the refusal was
/// about something else).
#[test]
fn versions_and_ciphers_are_said_as_what_they_are() {
    assert_eq!(said(&Choice { version: 0x0301, suite: 0x0035, dh_bits: None }).unwrap(), "TLS 1.0, TLS_RSA_WITH_AES_256_CBC_SHA");
    assert_eq!(said(&Choice { version: 0x0303, suite: 0xc014, dh_bits: None }).unwrap(), "TLS 1.2, TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA");
    assert_eq!(said(&Choice { version: 0x0303, suite: 0xc02f, dh_bits: None }), None);
    assert_eq!(said(&Choice { version: 0x0303, suite: 0xcca8, dh_bits: None }), None);
    // TLS 1.1 with what Quatrelle would take in TLS 1.2: still the version's refusal.
    assert!(said(&Choice { version: 0x0302, suite: 0xc02f, dh_bits: None }).unwrap().starts_with("TLS 1.1"));
}

/// An alert, a suite or version not offered, another message first, or junk: nothing.
#[test]
fn anything_but_a_hello_is_nothing() {
    assert_eq!(read(&servers::REFUSED), None);
    assert_eq!(read(&records(&server_hello(0x0303, 0x1301), 4096)), None);
    assert_eq!(read(&records(&server_hello(0x0304, 0x0035), 4096)), None);
    assert_eq!(read(&records(&certificate(10), 4096)), None);
    assert_eq!(read(b"+OK POP3 ready\r\n"), None);
    assert_eq!(read(b"* OK [CAPABILITY IMAP4rev1] ready\r\n"), None);
    assert_eq!(read(&[]), None);
    // A record longer than any may be, or a hello longer than one is.
    assert_eq!(read(&[0x16, 3, 3, 0xff, 0xff]), None);
    assert_eq!(read(&records(&message(2, &[3; 5000]), 4096)), None);
}

/// An answer that goes on past [`MOST`] (a certificate of megabytes before DHE's key) is read
/// no further: the choice stands without the key's length, and no more than that was read.
#[test]
fn an_endless_answer_is_read_no_further_than_the_cap() {
    let endless = records(&[server_hello(0x0303, 0x0039), certificate(0x50_0000)].concat(), 16384);
    let mut counted = Counted { inner: &endless[..], read: 0 };
    assert_eq!(answer(&mut counted).unwrap().dh_bits, None);
    assert!(counted.read <= MOST, "{} bytes read", counted.read);
    // Empty records, one after another for ever, end at the cap too.
    let empty: Vec<u8> = std::iter::repeat_n([0x16u8, 3, 3, 0, 0], 100_000).flatten().collect();
    let mut counted = Counted { inner: &empty[..], read: 0 };
    assert_eq!(answer(&mut counted), None);
    assert!(counted.read <= MOST, "{} bytes read", counted.read);
}

/// A reader that counts what's read from it.
struct Counted<'a> {
    inner: &'a [u8],
    read: usize,
}

impl Read for Counted<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n;
        Ok(n)
    }
}

/// The question writes the hello and nothing else, whatever the server answers: a whole answer,
/// an alert, junk, or nothing.
#[test]
fn the_question_writes_the_hello_and_nothing_more() {
    let answers = [
        records(&server_hello(0x0303, 0x0035), 4096),
        records(&[server_hello(0x0303, 0x009f), certificate(300), key_exchange(256, 0xff), done()].concat(), 200),
        servers::REFUSED.to_vec(),
        b"garbage, then more garbage".to_vec(),
        Vec::new(),
    ];
    for answer in answers {
        let mut conn = Conn { answer: &answer[..], written: Vec::new() };
        let _ = question(&mut conn, "pop.example.com");
        assert_eq!(conn.written, hello("pop.example.com"), "for {answer:?}");
    }
}

/// A connection that answers with set bytes and keeps what's written to it.
struct Conn<'a> {
    answer: &'a [u8],
    written: Vec<u8>,
}

impl Read for Conn<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.answer.read(buf)
    }
}

impl Write for Conn<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Every cut of a good answer, and every byte of it changed, reads without a panic.
#[test]
fn a_damaged_answer_never_panics() {
    let all = records(&[server_hello(0x0303, 0x009f), certificate(300), key_exchange(256, 0xff), done()].concat(), 200);
    for cut in 0..all.len() {
        let _ = read(&all[..cut]);
    }
    for at in 0..all.len() {
        for b in [0u8, 1, 0x7f, 0xff] {
            let mut bent = all.clone();
            bent[at] = b;
            if let Some(c) = read(&bent) {
                let _ = said(&c);
            }
        }
    }
}
