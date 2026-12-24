// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the messages read and written: what a server may send, whole or in pieces, and what it
//! mustn't be able to do with it.

use proptest::prelude::*;

use super::*;

fn read(bytes: &[u8]) -> Result<Option<Message>, Unreadable> {
    let mut r = Reader::default();
    r.push(bytes);
    r.next()
}

fn refused(head: &str) -> Unreadable {
    read(format!("SIP/2.0 200 OK\r\n{head}\r\n\r\n").as_bytes()).unwrap_err()
}

#[test]
fn an_answer_is_read_with_its_short_and_folded_headers() {
    let m = read(
        b"SIP/2.0 401 Unauthorized\r\nv: SIP/2.0/TLS 192.0.2.7:49152;branch=z9hG4bKa , SIP/2.0/TLS other;branch=b\r\nf: <sip:2001@cucm.example>;tag=1\r\n\
          i: abc\r\nCSeq: 7 REGISTER\r\nWWW-Authenticate: Digest realm=\"x\",\r\n  nonce=\"n\"\r\nl: 2\r\n\r\nhiSIP/2.0 ",
    )
    .unwrap()
    .unwrap();
    assert_eq!(m.start, Start::Response { status: 401, reason: "Unauthorized".into() });
    assert_eq!((m.only("call-id"), m.branch(), m.cseq()), (Some("abc"), Some("z9hG4bKa"), Some((7, "REGISTER"))));
    assert_eq!(m.only("www-authenticate"), Some("Digest realm=\"x\", nonce=\"n\""));
    assert_eq!((m.body.as_slice(), m.only("Content-Length")), (&b"hi"[..], None));
    assert_eq!(param(m.only("From").unwrap(), "tag"), Some("1"));
}

#[test]
fn a_message_comes_whole_however_it_is_cut() {
    let wire = b"\r\n\r\nNOTIFY sip:2001@192.0.2.7 SIP/2.0\r\nCall-ID: x\r\nContent-Length: 5\r\n\r\nhello\r\nOPTIONS sip:a SIP/2.0\r\n\r\n";
    let mut r = Reader::default();
    let mut got = Vec::new();
    for b in wire {
        r.push(&[*b]);
        while let Some(m) = r.next().unwrap() {
            got.push(m);
        }
    }
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].body, b"hello");
    assert_eq!(got[1].start, Start::Request { method: "OPTIONS".into(), uri: "sip:a".into() });
}

#[test]
fn what_could_be_read_two_ways_is_refused() {
    assert_eq!(refused("Content-Length: 1\r\nContent-Length: 1"), Unreadable::Length);
    assert_eq!(refused("Content-Length: 0\r\nl: 40"), Unreadable::Length);
    for bad in ["-1", "+1", "1 2", "0x1", "", "99999999999999999999"] {
        assert_eq!(refused(&format!("Content-Length: {bad}")), Unreadable::Length, "{bad}");
    }
    assert_eq!(refused("A: b\nC: d"), Unreadable::Line);
    assert_eq!(refused("A: b\rC: d"), Unreadable::Line);
    assert_eq!(refused("no colon"), Unreadable::Line);
    assert_eq!(refused("two words: x"), Unreadable::Line);
    assert_eq!(refused(" folded: from nothing"), Unreadable::Line);
    for first in ["HTTP/1.1 200 OK", "SIP/2.0 20 OK", "SIP/2.0 700 No", "SIP/2.0 099 No", "GET / HTTP/1.1", "A B C SIP/2.0", "REGISTER  SIP/2.0", ""]
    {
        assert_eq!(read(format!("{first}\r\nA: b\r\n\r\n").as_bytes()).unwrap_err(), Unreadable::Start, "{first:?}");
    }
    // Said twice, a header says nothing.
    let m = read(b"SIP/2.0 200 OK\r\nCall-ID: a\r\ni: b\r\n\r\n").unwrap().unwrap();
    assert_eq!(m.only("Call-ID"), None);
}

#[test]
fn everything_read_is_capped() {
    assert_eq!(refused(&format!("Content-Length: {}", MESSAGE_MAX)), Unreadable::TooLong);
    assert_eq!(refused(&format!("A: {}", "b".repeat(LINE_MAX))), Unreadable::TooLong);
    assert_eq!(refused(&format!("A: b{}", "\r\n cccccccc".repeat(LINE_MAX / 8))), Unreadable::TooLong);
    assert_eq!(refused(&vec!["A: b"; HEADERS_MAX + 1].join("\r\n")), Unreadable::TooManyHeaders);
    assert!(read(format!("SIP/2.0 200 OK\r\n{}\r\n\r\n", vec!["A: b"; HEADERS_MAX].join("\r\n")).as_bytes()).unwrap().is_some());
    // A head that never ends.
    let mut r = Reader::default();
    let mut pushed = 0;
    let e = loop {
        r.push(&[b'x'; 1000]);
        pushed += 1000;
        match r.next() {
            Ok(None) => assert!(pushed <= MESSAGE_MAX + 1000),
            Ok(Some(m)) => panic!("{m:?}"),
            Err(e) => break e,
        }
    };
    assert_eq!(e, Unreadable::TooLong);
}

#[test]
fn a_value_never_makes_a_line_of_its_own() {
    let m = Message::request("REGISTER", "sip:cucm.example").with("From", "a\r\nEvil: yes").with("Content-Length", "99");
    assert_eq!(String::from_utf8(m.write()).unwrap(), "REGISTER sip:cucm.example SIP/2.0\r\nFrom: aEvil: yes\r\nContent-Length: 0\r\n\r\n");
}

#[test]
fn parameters_are_told_from_what_only_looks_like_one() {
    let contact = r#""a;tag=no, \"x" <sip:2001@192.0.2.7:5061;transport=tls>;expires=120;q="0.5""#;
    assert_eq!((param(contact, "expires"), param(contact, "tag"), param(contact, "transport")), (Some("120"), None, None));
    assert_eq!((param(contact, "Q"), address(contact)), (Some("0.5"), "sip:2001@192.0.2.7:5061;transport=tls"));
    assert_eq!(elements(&format!("{contact}, <sip:b>;expires=1")).count(), 2);
    assert_eq!(address("sip:a@b;tag=1"), "sip:a@b");
}

fn word() -> impl Strategy<Value = String> {
    "[A-Za-z0-9-]{1,12}"
}

proptest! {
    /// What is written is read back the same, and leaves what follows alone.
    #[test]
    fn what_is_written_reads_back(
        request in any::<bool>(),
        method in word(),
        status in 100u16..700,
        headers in prop::collection::vec((word(), "[!-~]([ -~]{0,40}[!-~])?"), 0..12),
        body in prop::collection::vec(any::<u8>(), 0..200),
        after in 0usize..3,
    ) {
        let start = if request {
            Start::Request { method: method.clone(), uri: "sip:cucm.example".into() }
        } else {
            Start::Response { status, reason: method.clone() }
        };
        let headers = headers.into_iter()
            .map(|(n, v)| (long_name(&n).to_string(), v))
            .filter(|(n, _)| !n.eq_ignore_ascii_case("Content-Length"))
            .collect();
        let m = Message { start, headers, body };
        let mut r = Reader::default();
        r.push(&m.write());
        for _ in 0..after {
            r.push(b"\r\n");
        }
        r.push(&m.write());
        prop_assert_eq!(r.next().unwrap(), Some(m.clone()));
        prop_assert_eq!(r.next().unwrap(), Some(m));
        prop_assert_eq!(r.next().unwrap(), None);
    }

    /// Whatever comes, in whatever pieces, is read or refused, the same way.
    #[test]
    fn any_bytes_read_the_same_whole_or_cut(bytes in prop::collection::vec(prop_oneof![Just(b'\r'), Just(b'\n'), Just(b':'), Just(b' '), any::<u8>()], 0..200), piece in 1usize..20) {
        let mut wire = b"SIP/2.0 200 OK\r\n".to_vec();
        wire.extend(bytes);
        let mut whole = Reader::default();
        whole.push(&wire);
        let first = whole.next();
        let mut cut = Reader::default();
        let mut again = Ok(None);
        for p in wire.chunks(piece) {
            cut.push(p);
            again = cut.next();
            if again != Ok(None) {
                break;
            }
        }
        prop_assert_eq!(first, again);
    }
}
