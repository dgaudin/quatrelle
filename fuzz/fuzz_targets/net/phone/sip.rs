// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! SIP, as a telephone exchange sends it: messages read whole or in pieces the same, within their
//! caps, and written back the same; and a registration that is told the input a piece at a time
//! (`~` parts them), its answers made to fit what was asked (`$v`, `$f`, `$t`, `$i`, `$c`, `$m`: the
//! request's own `Via`, `From`, `To`, `Call-ID`, `CSeq` and `Contact`). It always ends, says no more
//! than its caps, never says the password, and leaves nothing registered it was told of unless the
//! server wouldn't take it back. The same bytes as names known and a server's words about them, parted
//! by `~` (`fuzz_words`): nothing of a name is left in what is said. And as the file of certificates
//! given with `--trust`: read within its caps, or not at all.
#![no_main]

use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use quatrelle_net::phone::check::fuzz_words;
use quatrelle_net::phone::register::{CHALLENGES_MAX, MESSAGES_MAX, Phone, Registration};
use quatrelle_net::phone::sip::{HEADERS_MAX, LINE_MAX, MESSAGE_MAX, Message, Reader, Start, Unreadable, address, elements, param};
use quatrelle_net::phone::tls::{TRUST_MAX, Trust};
use quatrelle_shield::Sealed;

const PASSWORD: &str = "zqpassword";

fn all(bytes: &[u8], piece: usize) -> (Vec<Message>, Option<Unreadable>) {
    let mut reader = Reader::default();
    let mut read = Vec::new();
    for part in bytes.chunks(piece.max(1)) {
        reader.push(part);
        loop {
            match reader.next() {
                Ok(Some(m)) => read.push(m),
                Ok(None) => break,
                Err(e) => return (read, Some(e)),
            }
        }
    }
    (read, None)
}

fn messages(data: &[u8], piece: usize) {
    let (read, ended) = all(data, usize::MAX);
    let (cut, ended_cut) = all(data, piece);
    assert_eq!((&read, &ended), (&cut, &ended_cut));
    for m in &read {
        assert!(m.headers.len() <= HEADERS_MAX && m.body.len() <= MESSAGE_MAX);
        for (name, value) in &m.headers {
            // A byte that isn't text is three once read.
            assert!(name.len() <= LINE_MAX * 3 && value.len() <= LINE_MAX * 3);
            assert!(!value.contains(['\r', '\n', '\0']));
            let _ = (address(value), param(value, "tag"), elements(value).count());
        }
        let _ = (m.cseq(), m.branch());
        // What it is written as holds one message, the same but for its control characters.
        let (again, ended) = all(&m.write(), 7);
        if ended.is_none() {
            assert_eq!(again.len(), 1);
            assert_eq!(again[0].body, m.body);
            assert_eq!(again[0].headers.len(), m.headers.len());
        }
    }
}

fn holds(bytes: &[u8]) -> bool {
    bytes.windows(PASSWORD.len()).any(|w| w == PASSWORD.as_bytes())
}

fn registration(data: &[u8]) {
    let phone =
        Phone { host: "cucm.example".into(), line: "2001".into(), user: "riley".into(), password: Sealed::new(PASSWORD.as_bytes()), device: None };
    let mut n = 0u32;
    let fresh = move || {
        n += 1;
        format!("w{n}")
    };
    let mut r = Registration::new(phone, "192.0.2.7:49152", Duration::ZERO, Box::new(fresh));
    let (mut asked, mut registers, mut answers, mut found) = (None::<Message>, 0usize, 0usize, 0usize);
    let mut now = Duration::ZERO;
    let guessed = holds(data);
    let mut sent = |r: &mut Registration, asked: &mut Option<Message>| {
        let out = r.outgoing();
        // A realm is said back: one that holds the password was guessed by the fuzzer.
        assert!(guessed || !holds(&out));
        let (messages, _) = all(&out, usize::MAX);
        for m in messages {
            match &m.start {
                Start::Request { method, uri } => {
                    assert!(method == "REGISTER" && uri == "sip:cucm.example", "nothing else is ever asked");
                    registers += 1;
                    *asked = Some(m);
                }
                Start::Response { .. } => answers += 1,
            }
        }
        // One, its longer one, a challenge each, and the leaving.
        assert!(registers <= CHALLENGES_MAX + 4 && answers <= MESSAGES_MAX);
        found += r.found().len();
        assert!(found <= MESSAGES_MAX + 10);
    };
    sent(&mut r, &mut asked);
    for part in data.split(|b| *b == b'~').take(80) {
        let mut said = Vec::with_capacity(part.len());
        let mut bytes = part.iter().copied();
        while let Some(b) = bytes.next() {
            let name = match (b == b'$').then(|| bytes.next()).flatten() {
                Some(b'v') => "Via",
                Some(b'f') => "From",
                Some(b't') => "To",
                Some(b'i') => "Call-ID",
                Some(b'c') => "CSeq",
                Some(b'm') => "Contact",
                Some(_) => continue,
                None => {
                    said.push(b);
                    continue;
                }
            };
            said.extend(asked.as_ref().and_then(|m| m.only(name)).unwrap_or_default().bytes());
        }
        r.receive(&said, now);
        now += Duration::from_secs(1);
        r.tick(now);
        sent(&mut r, &mut asked);
        if r.over() {
            break;
        }
    }
    // Nothing more comes: it ends by itself.
    for _ in 0..200 {
        if r.over() {
            break;
        }
        now += Duration::from_secs(1);
        r.tick(now);
        sent(&mut r, &mut asked);
    }
    assert!(r.over(), "it always ends");
}

fn trust(file: &[u8]) {
    if let Ok(Trust::Given(read)) = Trust::given(file) {
        assert!(file.len() <= TRUST_MAX && (1..=32).contains(&read.len()));
        assert!(read.iter().all(|c| quatrelle_smime::cert::info(c).is_ok()));
    }
}

fuzz_target!(|data: &[u8]| {
    let piece = usize::from(data.first().copied().unwrap_or(1)) + 1;
    messages(data, piece);
    registration(data);
    if let Err(e) = fuzz_words(data) {
        panic!("{e}");
    }
    trust(data);
});
