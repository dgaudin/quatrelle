// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What an account's own server that refused Quatrelle's TLS hello takes instead: asked once
//! more, with a hello that offers the older kinds of encryption too (RFC 5246's), its answer
//! says which version and cipher it chose, and for a DHE key exchange how long its key is. Only
//! to say so in the error, for the user to pass on to the server's administrator: the refusal
//! stays a refusal, and nothing here changes what a connection accepts ([`super::trust`], the
//! provider's cipher suites in [`super::kx`]).
//!
//! What it never does: complete that handshake. The second connection goes to the address the
//! refused one reached (or, for SMTP's check, the server name the account gives), carries the
//! hello and nothing else, and is closed once the server's first messages are read, before any
//! key is agreed. No certificate is read (a DHE answer's are passed over unread, to its key
//! message) and no sign-in is sent. Asked only by the connections of an account's own mail
//! servers, the ones the user typed or confirmed ([`super::tls_account_server`]): never for a
//! web address, a message's picture, or a server found by discovery.
//!
//! Hostile here: everything the server answers. Read with `get()` and checked arithmetic, at
//! most [`MOST`] bytes in records no longer than TLS allows, within [`PATIENCE`] for all of it
//! (connecting included, on the account's thread), behind `catch_unwind`; the `tls_hello` fuzz
//! target reads it.

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::Timed;

/// How long the question may take in all, connecting included: it only adds to a failure.
#[cfg(not(test))]
const PATIENCE: Duration = Duration::from_secs(8);
#[cfg(test)]
const PATIENCE: Duration = Duration::from_secs(3);
/// How much of the server's answer is read at most, records' headers included: its hello, and
/// for DHE its certificates (passed over) and its key.
pub const MOST: usize = 64 * 1024;
/// A record's body at most (RFC 5246 §6.2.3: 2^14, and what compression and a MAC may add).
const RECORD: usize = 16384 + 2048;
/// A ServerHello at most: its version, random, session, suite and extensions.
const HELLO_MOST: usize = 4096;
/// How long an answer is remembered: an account that keeps reconnecting to a server that
/// refuses it asks it again this often at most.
const REMEMBERED: Duration = Duration::from_secs(600);
/// Answers remembered at most.
const REMEMBERED_MOST: usize = 16;

/// What the server chose from the older kinds offered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The protocol version it answered with (`0x0303` is TLS 1.2).
    pub version: u16,
    /// The cipher suite it chose (one of those offered).
    pub suite: u16,
    /// For a DHE key exchange, its key's length in bits, when its key message was read.
    pub dh_bits: Option<usize>,
}

/// The cipher suites offered, with their names (RFC 5246, 5288, 5289, 4492, 7905): those
/// Quatrelle uses first, so a server that has one of them chooses it (its refusal was about
/// something else), then the older ones.
const SUITES: &[(u16, &str)] = &[
    (0xc02b, "TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256"),
    (0xc02f, "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256"),
    (0xc02c, "TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384"),
    (0xc030, "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384"),
    (0xcca9, "TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256"),
    (0xcca8, "TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256"),
    (0xc023, "TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA256"),
    (0xc027, "TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA256"),
    (0xc024, "TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA384"),
    (0xc028, "TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA384"),
    (0xc009, "TLS_ECDHE_ECDSA_WITH_AES_128_CBC_SHA"),
    (0xc013, "TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA"),
    (0xc00a, "TLS_ECDHE_ECDSA_WITH_AES_256_CBC_SHA"),
    (0xc014, "TLS_ECDHE_RSA_WITH_AES_256_CBC_SHA"),
    (0x009e, "TLS_DHE_RSA_WITH_AES_128_GCM_SHA256"),
    (0x009f, "TLS_DHE_RSA_WITH_AES_256_GCM_SHA384"),
    (0x0067, "TLS_DHE_RSA_WITH_AES_128_CBC_SHA256"),
    (0x006b, "TLS_DHE_RSA_WITH_AES_256_CBC_SHA256"),
    (0x0033, "TLS_DHE_RSA_WITH_AES_128_CBC_SHA"),
    (0x0039, "TLS_DHE_RSA_WITH_AES_256_CBC_SHA"),
    (0x009c, "TLS_RSA_WITH_AES_128_GCM_SHA256"),
    (0x009d, "TLS_RSA_WITH_AES_256_GCM_SHA384"),
    (0x003c, "TLS_RSA_WITH_AES_128_CBC_SHA256"),
    (0x003d, "TLS_RSA_WITH_AES_256_CBC_SHA256"),
    (0x002f, "TLS_RSA_WITH_AES_128_CBC_SHA"),
    (0x0035, "TLS_RSA_WITH_AES_256_CBC_SHA"),
    (0xc012, "TLS_ECDHE_RSA_WITH_3DES_EDE_CBC_SHA"),
    (0x0016, "TLS_DHE_RSA_WITH_3DES_EDE_CBC_SHA"),
    (0x000a, "TLS_RSA_WITH_3DES_EDE_CBC_SHA"),
    (0xc011, "TLS_ECDHE_RSA_WITH_RC4_128_SHA"),
    (0x0005, "TLS_RSA_WITH_RC4_128_SHA"),
    (0x0004, "TLS_RSA_WITH_RC4_128_MD5"),
];

/// Where the question goes: the address the refused connection reached, or (SMTP, whose
/// connection lettre makes) the account's server name and port, resolved as it was.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Server<'a> {
    At(SocketAddr),
    Named(&'a str, u16),
}

/// What the server at `to` (`host`, as the account names it) takes, in words ([`said`]), when
/// it's older than Quatrelle uses: asked once ([`ask`]), or remembered from an answer given in
/// the last [`REMEMBERED`]. `None` when it can't be told: no answer, a refusal of this hello
/// too, junk, or a choice Quatrelle would have taken (the refusal was about something else).
pub(crate) fn asked(to: Server<'_>, host: &str) -> Option<String> {
    static ANSWERS: Mutex<Vec<(String, Instant, Option<String>)>> = Mutex::new(Vec::new());
    let key = match to {
        Server::At(at) => format!("{host} {at}"),
        Server::Named(name, port) => format!("{host} {name}:{port}"),
    };
    let now = Instant::now();
    {
        let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
        answers.retain(|(_, when, _)| now.saturating_duration_since(*when) < REMEMBERED);
        if let Some((_, _, said)) = answers.iter().find(|(k, _, _)| *k == key) {
            return said.clone();
        }
    }
    // Behind a fence: a panic reading the answer is no answer, never the account's thread's end.
    let said = std::panic::catch_unwind(|| ask(to, host)).ok().flatten().and_then(|c| said(&c));
    let mut answers = ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
    if answers.len() >= REMEMBERED_MOST {
        answers.remove(0);
    }
    answers.push((key, now, said.clone()));
    said
}

/// Ask the server at `to` what it takes: connect within [`PATIENCE`], send [`hello`], read the
/// answer ([`answer`]) by the same deadline, and close. Nothing else is sent.
pub(crate) fn ask(to: Server<'_>, host: &str) -> Option<Choice> {
    let until = Instant::now().checked_add(PATIENCE)?;
    let sock = match to {
        Server::At(at) => TcpStream::connect_timeout(&at, PATIENCE).ok()?,
        Server::Named(name, port) => super::tcp_within(name, port, until).ok()?,
    };
    let _ = sock.set_nodelay(true);
    let mut timed = Timed::new(sock, until);
    let choice = question(&mut timed, host);
    let _ = timed.get_ref().shutdown(Shutdown::Both);
    choice
}

/// The question over `conn`: the hello, written whole, then the answer read. Nothing else is
/// written, whatever comes back.
pub fn question(conn: &mut (impl Read + Write), host: &str) -> Option<Choice> {
    conn.write_all(&hello(host)).ok()?;
    conn.flush().ok()?;
    // Read only from here: `answer` is given a reader.
    answer(conn)
}

/// The ClientHello (RFC 5246 §7.4.1.2), in a record: TLS 1.2 at most (no `supported_versions`,
/// no key share), every suite of [`SUITES`], the server's name when it's a DNS name (RFC 6066
/// §3), and the curves and signatures an ECDHE suite needs (RFC 8422, RFC 5246 §7.4.1.4.1).
pub fn hello(host: &str) -> Vec<u8> {
    let mut ext = Vec::new();
    let name = host.trim_end_matches('.');
    let named = name.parse::<IpAddr>().is_err() && rustls::pki_types::DnsName::try_from(name).is_ok();
    if named {
        let mut list = vec![0];
        put16(&mut list, name.as_bytes());
        extension(&mut ext, 0x0000, &with_length(&list));
    }
    let groups: Vec<u8> = [0x001du16, 0x0017, 0x0018, 0x0019].iter().flat_map(|g| g.to_be_bytes()).collect();
    extension(&mut ext, 0x000a, &with_length(&groups));
    extension(&mut ext, 0x000b, &[1, 0]);
    let signatures: Vec<u8> =
        [0x0403u16, 0x0804, 0x0401, 0x0503, 0x0805, 0x0501, 0x0806, 0x0601, 0x0203, 0x0201].iter().flat_map(|s| s.to_be_bytes()).collect();
    extension(&mut ext, 0x000d, &with_length(&signatures));
    extension(&mut ext, 0xff01, &[0]);

    let mut body = vec![3, 3];
    // The random needn't be: no key comes of this hello.
    body.extend((0u8..32).map(|i| i.wrapping_mul(37) ^ 0x5a));
    body.push(0);
    let suites: Vec<u8> = SUITES.iter().flat_map(|(s, _)| s.to_be_bytes()).collect();
    put16(&mut body, &suites);
    body.extend([1, 0]);
    put16(&mut body, &ext);

    let mut message = vec![1];
    put24(&mut message, &body);
    let mut record = vec![0x16, 3, 1];
    put16(&mut record, &message);
    record
}

/// The server's answer to [`hello`], read from its records: what its ServerHello chose, and for
/// DHE the length of the prime in its ServerKeyExchange (RFC 5246 §7.4.3), the messages between
/// (its certificates) passed over unread. `None` for an alert, a suite or version that wasn't
/// offered, another message first, or anything malformed; a DHE choice whose key message
/// doesn't come stands without its length.
pub fn answer(from: &mut impl Read) -> Option<Choice> {
    let mut r = Records { from, read: 0, left: 0 };
    let (kind, length) = r.header()?;
    if kind != 2 || length > HELLO_MOST {
        return None;
    }
    let mut chosen = server_hello(&r.take(length)?)?;
    if !is_dhe(chosen.suite) {
        return Some(chosen);
    }
    loop {
        let Some((kind, length)) = r.header() else { return Some(chosen) };
        match kind {
            // ServerKeyExchange: its prime's length, then the prime.
            12 => {
                let prime = r.take(2).and_then(|l| Some(usize::from(u16::from_be_bytes([*l.first()?, *l.get(1)?]))));
                chosen.dh_bits = prime.filter(|p| p.saturating_add(2) <= length).and_then(|p| r.take(p)).and_then(|p| prime_bits(&p));
                return Some(chosen);
            }
            // ServerHelloDone: no key message came.
            14 => return Some(chosen),
            // A certificate, its status, anything else: passed over unread.
            _ => {
                if r.skip(length).is_none() {
                    return Some(chosen);
                }
            }
        }
    }
}

/// The handshake messages of a server's records, read as far as they go: handshake records only
/// (an alert ends them), none longer than TLS allows, [`MOST`] bytes in all.
struct Records<'a, R> {
    from: &'a mut R,
    /// Bytes read so far, headers included.
    read: usize,
    /// Bytes left in the record being read.
    left: usize,
}

impl<R: Read> Records<'_, R> {
    /// The next record's header: on to its body.
    fn next_record(&mut self) -> Option<()> {
        // Not even a header past the cap.
        self.read = self.read.checked_add(5).filter(|read| *read <= MOST)?;
        let mut header = [0u8; 5];
        self.from.read_exact(&mut header).ok()?;
        let [kind, major, _, high, low] = header;
        let length = usize::from(u16::from_be_bytes([high, low]));
        self.read = self.read.checked_add(length)?;
        if kind != 0x16 || major != 3 || length > RECORD || self.read > MOST {
            return None;
        }
        self.left = length;
        Some(())
    }

    /// `out` filled with the next bytes of handshake messages, across records.
    fn fill(&mut self, out: &mut [u8]) -> Option<()> {
        let mut at = 0usize;
        while at < out.len() {
            if self.left == 0 {
                self.next_record()?;
                continue;
            }
            let n = self.left.min(out.len().saturating_sub(at));
            let end = at.checked_add(n)?;
            self.from.read_exact(out.get_mut(at..end)?).ok()?;
            self.left = self.left.saturating_sub(n);
            at = end;
        }
        Some(())
    }

    /// A handshake message's type and length.
    fn header(&mut self) -> Option<(u8, usize)> {
        let mut h = [0u8; 4];
        self.fill(&mut h)?;
        let [kind, a, b, c] = h;
        Some((kind, usize::from(a) << 16 | usize::from(b) << 8 | usize::from(c)))
    }

    /// The next `n` bytes, kept: only ever a ServerHello or a prime, each bounded before.
    fn take(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut v = vec![0u8; n];
        self.fill(&mut v)?;
        Some(v)
    }

    /// The next `n` bytes, read and dropped a piece at a time.
    fn skip(&mut self, mut n: usize) -> Option<()> {
        let mut piece = [0u8; 4096];
        while n > 0 {
            let k = n.min(piece.len());
            self.fill(piece.get_mut(..k)?)?;
            n -= k;
        }
        Some(())
    }
}

/// A ServerHello's version and suite, when both are among those offered.
fn server_hello(body: &[u8]) -> Option<Choice> {
    let version = u16::from_be_bytes([*body.first()?, *body.get(1)?]);
    let session = usize::from(*body.get(34)?);
    let at = 35usize.checked_add(session)?;
    let suite = u16::from_be_bytes([*body.get(at)?, *body.get(at.checked_add(1)?)?]);
    (version_name(version).is_some() && name(suite).is_some()).then_some(Choice { version, suite, dh_bits: None })
}

/// A DHE prime's length in bits, its leading zeros not counted.
fn prime_bits(prime: &[u8]) -> Option<usize> {
    let first = prime.iter().position(|b| *b != 0)?;
    let lead = usize::try_from(prime.get(first)?.leading_zeros()).ok()?;
    prime.len().checked_sub(first)?.checked_mul(8)?.checked_sub(lead)
}

fn is_dhe(suite: u16) -> bool {
    name(suite).is_some_and(|n| n.starts_with("TLS_DHE_"))
}

/// A suite's name, when it was offered.
pub fn name(suite: u16) -> Option<&'static str> {
    SUITES.iter().find(|(s, _)| *s == suite).map(|(_, n)| *n)
}

fn version_name(version: u16) -> Option<&'static str> {
    match version {
        0x0300 => Some("SSL 3.0"),
        0x0301 => Some("TLS 1.0"),
        0x0302 => Some("TLS 1.1"),
        0x0303 => Some("TLS 1.2"),
        _ => None,
    }
}

/// What the server chose, as the error says it after its words: the version, the suite's name,
/// and a DHE key's length (`TLS 1.2, TLS_DHE_RSA_WITH_AES_256_GCM_SHA384, DHE 1024 bits`).
/// `None` when it's what Quatrelle uses (TLS 1.2 with ECDHE and AES-GCM or ChaCha20): then the
/// refusal was about something else, and its own words stand.
pub fn said(c: &Choice) -> Option<String> {
    let version = version_name(c.version)?;
    let suite = name(c.suite)?;
    let modern = suite.starts_with("TLS_ECDHE_") && (suite.contains("_GCM_") || suite.contains("CHACHA20"));
    if c.version == 0x0303 && modern {
        return None;
    }
    Some(match c.dh_bits.filter(|_| is_dhe(c.suite)) {
        Some(bits) => format!("{version}, {suite}, DHE {bits} bits"),
        None => format!("{version}, {suite}"),
    })
}

fn put16(to: &mut Vec<u8>, bytes: &[u8]) {
    let length = u16::try_from(bytes.len()).unwrap_or(u16::MAX);
    to.extend(length.to_be_bytes());
    to.extend(bytes.get(..usize::from(length)).unwrap_or(bytes));
}

fn put24(to: &mut Vec<u8>, bytes: &[u8]) {
    let length = bytes.len().min(0xff_ffff);
    let [_, a, b, c] = u32::try_from(length).unwrap_or(0xff_ffff).to_be_bytes();
    to.extend([a, b, c]);
    to.extend(bytes.get(..length).unwrap_or(bytes));
}

fn with_length(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    put16(&mut out, bytes);
    out
}

fn extension(to: &mut Vec<u8>, kind: u16, body: &[u8]) {
    to.extend(kind.to_be_bytes());
    put16(to, body);
}

#[cfg(test)]
pub(crate) mod tests;
