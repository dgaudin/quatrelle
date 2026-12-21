// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
//! Just enough DNS (RFC 1035) for account setup: MX records (who handles a domain's mail) and
//! SRV records (RFC 6186: `_imaps._tcp`, `_submission._tcp`…), asked over UDP of the system's
//! own resolvers. Answers are hostile input: every length and pointer is checked, compression
//! loops are cut off. Plain DNS proves nothing: a query's id is drawn at random and an answer is
//! taken only for the question asked, which keeps out who can't see the query; who can (the
//! network the computer is on) answers what they like, and what is found is treated so
//! (`autoconfig`, `dav`).

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::Duration;

pub const MX: u16 = 15;
pub const SRV: u16 = 33;
const CNAME: u16 = 5;

/// An answer record we understand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Mx { preference: u16, host: String },
    Srv { priority: u16, weight: u16, port: u16, target: String },
}

/// A query for `name` of type `qtype`, with transaction id `id`.
pub fn query(id: u16, name: &str, qtype: u16) -> Option<Vec<u8>> {
    let mut q = Vec::with_capacity(32 + name.len());
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00]); // recursion desired
    q.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // one question
    for label in name.trim_end_matches('.').split('.') {
        let len = u8::try_from(label.len()).ok().filter(|l| (1..=63).contains(l))?;
        if !label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return None;
        }
        q.push(len);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&[0, 1]); // class IN
    Some(q)
}

fn u16_at(m: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*m.get(i)?, *m.get(i + 1)?]))
}

/// Whether an answer's target reads as a host name: labels of letters, digits and hyphens, at
/// most 253 octets (RFC 1035 §2.3.4, RFC 2181 §11: an answer's target isn't arbitrary bytes).
fn host_name(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
}

/// A (possibly compressed) name at `pos`; returns it and the position after it.
fn name_at(m: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    // The name's length on the wire, root octet included (RFC 1035 §2.3.4).
    let mut wire = 1usize;
    for _ in 0..64 {
        let len = *m.get(pos)?;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let ptr = usize::from(u16_at(m, pos)? & 0x3FFF);
            end.get_or_insert(pos + 2);
            if ptr >= pos {
                return None; // only backwards: no loops
            }
            pos = ptr;
            continue;
        }
        let l = usize::from(len & 0x3F);
        wire = wire.checked_add(1 + l)?;
        if wire > 255 {
            return None;
        }
        let label = m.get(pos + 1..pos + 1 + l)?;
        labels.push(String::from_utf8_lossy(label).to_ascii_lowercase());
        pos += 1 + l;
    }
    None
}

/// The records answering the question `name`/`qtype` in a response to query `id`: `None` for
/// anything else (another id, no question or another one). Only records of the type asked that
/// belong to the name asked are taken, or to the name an alias (CNAME) in the same answer gives
/// it.
pub fn parse(m: &[u8], id: u16, name: &str, qtype: u16) -> Option<Vec<Record>> {
    if u16_at(m, 0)? != id || m.get(2)? & 0x80 == 0 {
        return None;
    }
    let (qd, an) = (u16_at(m, 4)?, u16_at(m, 6)?);
    if qd != 1 {
        return None;
    }
    let asked = name.trim_end_matches('.').to_ascii_lowercase();
    let (question, after) = name_at(m, 12)?;
    if question != asked || u16_at(m, after)? != qtype || u16_at(m, after + 2)? != 1 {
        return None;
    }
    let rcode = m.get(3)? & 0x0F;
    if rcode != 0 {
        return Some(Vec::new());
    }
    let mut pos = after + 4;
    let mut owner = asked;
    let mut out = Vec::new();
    for _ in 0..an.min(64) {
        let (of, after) = name_at(m, pos)?;
        let rtype = u16_at(m, after)?;
        let rdlen = usize::from(u16_at(m, after + 8)?);
        let rdata = after + 10;
        if rdata + rdlen > m.len() {
            return None;
        }
        pos = rdata + rdlen;
        if of != owner {
            continue;
        }
        match rtype {
            CNAME => owner = name_at(m, rdata)?.0,
            MX if qtype == MX => {
                let host = name_at(m, rdata + 2)?.0;
                if host_name(&host) {
                    out.push(Record::Mx { preference: u16_at(m, rdata)?, host });
                }
            }
            SRV if qtype == SRV => {
                let target = name_at(m, rdata + 6)?.0;
                if host_name(&target) {
                    out.push(Record::Srv { priority: u16_at(m, rdata)?, weight: u16_at(m, rdata + 2)?, port: u16_at(m, rdata + 4)?, target });
                }
            }
            _ => {}
        }
    }
    Some(out)
}

/// A query id nobody can guess: the system's randomness, or no query at all.
fn fresh_id() -> Option<u16> {
    let mut id = [0u8; 2];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id).ok()?;
    Some(u16::from_be_bytes(id))
}

/// The resolvers the system uses.
pub fn system_resolvers() -> Vec<IpAddr> {
    let mut v = Vec::new();
    #[cfg(windows)]
    if let Ok(adapters) = ipconfig::get_adapters() {
        for a in adapters.iter().filter(|a| a.oper_status() == ipconfig::OperStatus::IfOperStatusUp) {
            v.extend(a.dns_servers().iter().copied());
        }
    }
    #[cfg(not(windows))]
    if let Ok(text) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in text.lines() {
            if let Some(ip) = line.trim().strip_prefix("nameserver").and_then(|r| r.trim().parse().ok()) {
                v.push(ip);
            }
        }
    }
    kept(v)
}

/// The resolvers asked, of those listed: each once, the first four, link-local IPv6 ones left
/// out (they need a scope id we don't track).
fn kept(mut v: Vec<IpAddr>) -> Vec<IpAddr> {
    let mut seen = std::collections::HashSet::new();
    v.retain(|ip| !matches!(ip, IpAddr::V6(a) if (a.segments()[0] & 0xffc0) == 0xfe80) && seen.insert(*ip));
    v.truncate(4);
    v
}

/// An answer's response code (RFC 1035 §4.1.1) when it answers query `id`.
fn rcode(m: &[u8], id: u16) -> Option<u8> {
    let answer = u16_at(m, 0)? == id && m.get(2)? & 0x80 != 0;
    answer.then_some(m.get(3)? & 0x0F)
}

/// Ask the system's resolvers for `name`'s records of type `qtype`.
pub fn lookup(name: &str, qtype: u16) -> Vec<Record> {
    let servers: Vec<SocketAddr> = system_resolvers().into_iter().map(|ip| SocketAddr::new(ip, 53)).collect();
    lookup_at(&servers, name, qtype)
}

/// [`lookup`] of the resolvers at `servers`, in turn.
fn lookup_at(servers: &[SocketAddr], name: &str, qtype: u16) -> Vec<Record> {
    for server in servers {
        // A new id for each resolver asked.
        let Some(id) = fresh_id() else { return Vec::new() };
        let Some(q) = query(id, name, qtype) else { return Vec::new() };
        let bind: SocketAddr = if server.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { (std::net::Ipv6Addr::UNSPECIFIED, 0).into() };
        let Ok(sock) = UdpSocket::bind(bind) else { continue };
        let _ = sock.set_read_timeout(Some(Duration::from_secs(3)));
        if sock.send_to(&q, server).is_err() {
            continue;
        }
        let mut buf = [0u8; 1500];
        for _ in 0..3 {
            let Ok((n, from)) = sock.recv_from(&mut buf) else { break };
            let Some(m) = buf.get(..n).filter(|_| from == *server) else { continue };
            match rcode(m, id) {
                // Another query's, or not an answer.
                None => continue,
                // The records, or none: the name doesn't exist.
                Some(0 | 3) => {
                    if let Some(records) = parse(m, id, name, qtype) {
                        return records;
                    }
                }
                Some(_) => break,
            }
        }
    }
    Vec::new()
}

/// MX hosts of a domain, most preferred first.
pub fn mx(domain: &str) -> Vec<String> {
    let mut r: Vec<(u16, String)> = lookup(domain, MX)
        .into_iter()
        .filter_map(|r| match r {
            Record::Mx { preference, host } => Some((preference, host)),
            Record::Srv { .. } => None,
        })
        .filter(|(_, h)| host_name(h))
        .collect();
    r.sort();
    r.into_iter().map(|(_, h)| h).collect()
}

/// At most this many SRV targets are kept for one name.
pub const SRV_MAX: usize = 5;

/// The best SRV target of `name` (RFC 2782: lowest priority, then highest weight); `.` means
/// "not offered". The first of [`srv_all`] (the tests' answers too).
pub fn srv(name: &str) -> Option<(String, u16)> {
    srv_all(name).into_iter().next()
}

/// Tests: SRV answers to give instead of the system resolver's, by name (in lower case).
#[cfg(test)]
pub static TEST_SRVS: std::sync::Mutex<Vec<(String, Vec<(String, u16)>)>> = std::sync::Mutex::new(Vec::new());

/// Every SRV target of `name`, most preferred first (RFC 2782: lowest priority, then highest
/// weight), at most [`SRV_MAX`]; a `.` target means "not offered" (its port is 0) and is
/// dropped. A truncated (TC) answer's records are what is read — there is no TCP retry.
pub fn srv_all(name: &str) -> Vec<(String, u16)> {
    #[cfg(test)]
    {
        let asked = name.to_ascii_lowercase();
        let t = TEST_SRVS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((_, found)) = t.iter().find(|(n, _)| *n == asked) {
            return found.clone();
        }
    }
    srv_sorted(lookup(name, SRV))
}

/// The SRV records sorted most preferred first and capped at [`SRV_MAX`].
fn srv_sorted(records: Vec<Record>) -> Vec<(String, u16)> {
    let mut r: Vec<(u16, u16, u16, String)> = records
        .into_iter()
        .filter_map(|r| match r {
            Record::Srv { priority, weight, port, target } => Some((priority, u16::MAX - weight, port, target)),
            Record::Mx { .. } => None,
        })
        .collect();
    r.sort();
    r.into_iter().filter(|(_, _, port, t)| host_name(t) && *port != 0).take(SRV_MAX).map(|(_, _, port, t)| (t, port)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_queries() {
        let q = query(0x1234, "_imaps._tcp.example.org", SRV).unwrap();
        assert_eq!(&q[..2], &[0x12, 0x34]);
        assert!(q.windows(7).any(|w| w == b"\x06_imaps"));
        assert_eq!(&q[q.len() - 4..], &[0, 33, 0, 1]);
        assert!(query(1, "bad name.example", MX).is_none());
        assert!(query(1, &format!("{}.example", "a".repeat(64)), MX).is_none());
    }

    #[test]
    fn parses_answers_with_compression() {
        // A response to "example.org MX": two answers, the second name compressed.
        let mut m = vec![0xAB, 0xCD, 0x81, 0x80, 0, 1, 0, 2, 0, 0, 0, 0];
        m.extend_from_slice(b"\x07example\x03org\x00\x00\x0f\x00\x01");
        let mx = |pref: u16, host: &[u8]| {
            let mut a = vec![0xC0, 12, 0, 15, 0, 1, 0, 0, 1, 0];
            let mut rdata = pref.to_be_bytes().to_vec();
            rdata.extend_from_slice(host);
            a.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
            a.extend_from_slice(&rdata);
            a
        };
        m.extend(mx(20, b"\x03alt\xC0\x0C"));
        m.extend(mx(10, b"\x04mail\x07example\x03org\x00"));
        let r = parse(&m, 0xABCD, "Example.ORG.", MX).unwrap();
        assert_eq!(
            r,
            vec![Record::Mx { preference: 20, host: "alt.example.org".into() }, Record::Mx { preference: 10, host: "mail.example.org".into() }]
        );
        assert!(parse(&m, 1, "example.org", MX).is_none(), "another query's answer");
        // Truncated, looping or forward pointers never panic.
        for cut in 0..m.len() {
            let _ = parse(&m[..cut], 0xABCD, "example.org", MX);
        }
        let mut looped = m.clone();
        let n = looped.len();
        looped[n - 2] = 0xC0;
        let _ = parse(&looped, 0xABCD, "example.org", MX);
        let srv = {
            let mut s = vec![0, 1, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
            s.extend_from_slice(b"\x06_imaps\x04_tcp\x07example\x03org\x00\x00\x21\x00\x01");
            s.extend_from_slice(&[0xC0, 12, 0, 33, 0, 1, 0, 0, 0, 60]);
            let target = b"\x04imap\x07example\x03org\x00";
            let mut rd = vec![0, 0, 0, 5, 3, 225];
            rd.extend_from_slice(target);
            s.extend_from_slice(&u16::try_from(rd.len()).unwrap().to_be_bytes());
            s.extend(rd);
            s
        };
        let found = vec![Record::Srv { priority: 0, weight: 5, port: 993, target: "imap.example.org".into() }];
        assert_eq!(parse(&srv, 1, "_imaps._tcp.example.org", SRV).unwrap(), found);
    }

    /// An answer is taken only for the question asked: same name, same type, and records that
    /// are that name's. The id alone is sixteen bits.
    #[test]
    fn an_answer_to_another_question_is_not_taken() {
        // "other.example MX" answered, with the right id, to a question about "example.org".
        let mut m = vec![0xAB, 0xCD, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
        m.extend_from_slice(b"\x05other\x07example\x00\x00\x0f\x00\x01");
        m.extend_from_slice(&[0xC0, 12, 0, 15, 0, 1, 0, 0, 1, 0, 0, 12, 0, 10]);
        m.extend_from_slice(b"\x02mx\x05other\x00");
        assert_eq!(parse(&m, 0xABCD, "example.org", MX), None, "another name");
        assert_eq!(parse(&m, 0xABCD, "other.example", SRV), None, "another type");
        assert_eq!(parse(&m, 0xABCD, "other.example", MX).map(|r| r.len()), Some(1));
        // No question at all, as the id alone used to be enough.
        let mut bare = vec![0xAB, 0xCD, 0x81, 0x80, 0, 0, 0, 1, 0, 0, 0, 0];
        bare.extend_from_slice(b"\x02mx\x05other\x00");
        bare.extend_from_slice(&[0, 15, 0, 1, 0, 0, 1, 0, 0, 5, 0, 10, 1, b'x', 0]);
        assert_eq!(parse(&bare, 0xABCD, "mx.other", MX), None);
        // A record about another name, slipped into the right question's answer, is left out;
        // one under the name an alias gives is taken.
        let record = |owner: &[u8], rtype: u16, rdata: &[u8]| {
            let mut a = owner.to_vec();
            a.extend_from_slice(&rtype.to_be_bytes());
            a.extend_from_slice(&[0, 1, 0, 0, 1, 0]);
            a.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
            a.extend_from_slice(rdata);
            a
        };
        let mut m = vec![0xAB, 0xCD, 0x81, 0x80, 0, 1, 0, 3, 0, 0, 0, 0];
        m.extend_from_slice(b"\x07example\x03org\x00\x00\x0f\x00\x01");
        m.extend(record(b"\x05other\x03org\x00", MX, b"\x00\x05\x04evil\x03org\x00"));
        m.extend(record(&[0xC0, 12], CNAME, b"\x04real\x03org\x00"));
        m.extend(record(b"\x04real\x03org\x00", MX, b"\x00\x0a\x02mx\x04real\x03org\x00"));
        assert_eq!(parse(&m, 0xABCD, "example.org", MX).unwrap(), vec![Record::Mx { preference: 10, host: "mx.real.org".into() }]);
    }

    /// Ids are drawn, not worked out from the process and the name asked.
    #[test]
    fn query_ids_are_drawn_at_random() {
        let ids: std::collections::BTreeSet<u16> = (0..64).filter_map(|_| fresh_id()).collect();
        assert!(ids.len() > 32, "{} different ids in 64", ids.len());
    }

    /// An answer's records name hosts only: a target with `/`, a space or a NUL is dropped, for
    /// MX and SRV alike.
    #[test]
    fn a_record_names_a_host_only() {
        let answer = |qtype: u16, rdata: &[u8]| {
            let mut m = vec![0xAB, 0xCD, 0x81, 0x80, 0, 1, 0, 1, 0, 0, 0, 0];
            m.extend_from_slice(b"\x07example\x03org\x00");
            m.extend_from_slice(&qtype.to_be_bytes());
            m.extend_from_slice(&[0, 1]);
            m.extend_from_slice(&[0xC0, 12]);
            m.extend_from_slice(&qtype.to_be_bytes());
            m.extend_from_slice(&[0, 1, 0, 0, 1, 0]);
            m.extend_from_slice(&u16::try_from(rdata.len()).unwrap().to_be_bytes());
            m.extend_from_slice(rdata);
            m
        };
        for host in [b"\x03a/b\x00".as_slice(), b"\x03a\0b\x00".as_slice(), b"\x03a b\x00".as_slice()] {
            let mx = [&[0, 10][..], host].concat();
            assert_eq!(parse(&answer(MX, &mx), 0xABCD, "example.org", MX).unwrap(), Vec::new(), "{host:?}");
            let srv = [&[0, 0, 0, 5, 3, 225][..], host].concat();
            assert_eq!(parse(&answer(SRV, &srv), 0xABCD, "example.org", SRV).unwrap(), Vec::new(), "{host:?}");
        }
    }

    /// RFC 1035 limits a name to 255 octets on the wire.
    #[test]
    fn a_name_is_at_most_255_octets() {
        let mut m = Vec::new();
        for _ in 0..5 {
            m.push(63);
            m.extend(std::iter::repeat_n(b'a', 63));
        }
        m.push(0);
        assert!(name_at(&m, 0).is_none());
    }

    proptest::proptest! {
        /// Any bytes at all are read without a panic, whatever was asked.
        #[test]
        fn any_answer_is_read(m in proptest::collection::vec(proptest::num::u8::ANY, 0..300), id in proptest::num::u16::ANY) {
            let _ = parse(&m, id, "example.org", MX);
            let mut answer = vec![0xAB, 0xCD, 0x81, 0x80, 0, 1, 0, 3, 0, 0, 0, 0];
            answer.extend_from_slice(b"\x07example\x03org\x00\x00\x21\x00\x01");
            answer.extend_from_slice(&m);
            let _ = parse(&answer, 0xABCD, "example.org", SRV);
        }
    }

    /// A resolver on this computer that answers one query with `rcode` (an MX record when 0).
    fn resolver(rcode: u8) -> (SocketAddr, std::thread::JoinHandle<bool>) {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
        let at = sock.local_addr().unwrap();
        let serve = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            let Ok((n, from)) = sock.recv_from(&mut buf) else { return false };
            let q = &buf[..n];
            let mut m = q[..2].to_vec();
            m.extend([0x81, 0x80 | rcode, 0, 1, 0, u8::from(rcode == 0), 0, 0, 0, 0]);
            m.extend_from_slice(&q[12..]);
            if rcode == 0 {
                m.extend([0xC0, 12, 0, 15, 0, 1, 0, 0, 1, 0, 0, 9, 0, 10]);
                m.extend(b"\x04mail\xC0\x0C");
            }
            sock.send_to(&m, from).is_ok()
        });
        (at, serve)
    }

    /// A resolver that fails (SERVFAIL, REFUSED) passes to the next: it was taken for the name
    /// having no records, and the others weren't asked. One that says the name doesn't exist is
    /// the answer.
    #[test]
    fn a_failing_resolver_passes_to_the_next() {
        let mail = vec![Record::Mx { preference: 10, host: "mail.example.org".into() }];
        for failure in [2, 5] {
            let ((failing, a), (working, b)) = (resolver(failure), resolver(0));
            assert_eq!(lookup_at(&[failing, working], "example.org", MX), mail, "rcode {failure}");
            assert!(a.join().unwrap() && b.join().unwrap());
        }
        let ((missing, a), (other, _)) = (resolver(3), resolver(0));
        assert_eq!(lookup_at(&[missing, other], "example.org", MX), []);
        assert!(a.join().unwrap());
    }

    /// A resolver on this computer that answers one SRV query with `answers` (priority, weight,
    /// port, target), with the TC bit set when `tc`.
    fn srv_resolver(answers: &[(u16, u16, u16, &str)], tc: bool) -> (SocketAddr, std::thread::JoinHandle<bool>) {
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
        let at = sock.local_addr().unwrap();
        let answers: Vec<(u16, u16, u16, String)> = answers.iter().map(|(a, b, c, t)| (*a, *b, *c, t.to_string())).collect();
        let serve = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            let Ok((n, from)) = sock.recv_from(&mut buf) else { return false };
            let q = &buf[..n];
            let mut m = q[..2].to_vec();
            let flags: u16 = 0x8180 | if tc { 0x0200 } else { 0 };
            m.extend(flags.to_be_bytes());
            m.extend([0, 1, 0, u8::try_from(answers.len()).unwrap_or(255), 0, 0, 0, 0]);
            m.extend_from_slice(&q[12..]);
            for (priority, weight, port, target) in &answers {
                let mut rdata = priority.to_be_bytes().to_vec();
                rdata.extend(weight.to_be_bytes());
                rdata.extend(port.to_be_bytes());
                for label in target.split('.') {
                    rdata.push(u8::try_from(label.len()).unwrap_or(0));
                    rdata.extend(label.as_bytes());
                }
                rdata.push(0);
                m.extend([0xC0, 12, 0, 33, 0, 1, 0, 0, 1, 0]);
                m.extend(u16::try_from(rdata.len()).unwrap_or(0).to_be_bytes());
                m.extend(rdata);
            }
            sock.send_to(&m, from).is_ok()
        });
        (at, serve)
    }

    #[test]
    fn srv_all_sorts_and_caps() {
        let (at, h) = srv_resolver(
            &[
                (10, 0, 88, "kdc-b.example.org"),
                (0, 5, 88, "kdc-c.example.org"),
                (0, 60, 88, "kdc-a.example.org"),
                (0, 1, 88, "kdc-d.example.org"),
                (0, 2, 88, "kdc-e.example.org"),
                (0, 3, 88, "kdc-f.example.org"),
                (0, 0, 0, "."),
            ],
            false,
        );
        let all = srv_sorted(lookup_at(&[at], "_kerberos._tcp.example.org", SRV));
        assert_eq!(
            all,
            vec![
                ("kdc-a.example.org".to_string(), 88),
                ("kdc-c.example.org".to_string(), 88),
                ("kdc-f.example.org".to_string(), 88),
                ("kdc-e.example.org".to_string(), 88),
                ("kdc-d.example.org".to_string(), 88),
            ],
            "lowest priority first, then highest weight, capped at {SRV_MAX}, the '.' target dropped"
        );
        assert!(h.join().unwrap());
    }

    #[test]
    fn srv_all_of_a_truncated_answer() {
        // TC set, two records in the UDP answer: they are what is read, there is no TCP retry.
        let (at, h) = srv_resolver(&[(0, 10, 88, "kdc-a.example.org"), (0, 20, 88, "kdc-b.example.org")], true);
        let all = srv_sorted(lookup_at(&[at], "_kerberos._tcp.example.org", SRV));
        assert_eq!(all, vec![("kdc-b.example.org".to_string(), 88), ("kdc-a.example.org".to_string(), 88)], "highest weight first");
        assert!(h.join().unwrap());
    }

    /// Each query has an id of its own, not one made from the process and the name: with the
    /// source port, all that tells a forged answer from the resolver's. A resolver two adapters
    /// list is asked once.
    #[test]
    fn queries_are_told_apart_and_resolvers_asked_once() {
        let ids: std::collections::HashSet<u16> = (0..32).map(|_| fresh_id().unwrap_or(0)).collect();
        assert!(ids.len() > 16, "{ids:?}");
        let ip = |n: u8| IpAddr::from([10, 0, 0, n]);
        assert_eq!(kept(vec![ip(1), ip(2), ip(1), ip(3), ip(2), ip(4), ip(5)]), [ip(1), ip(2), ip(3), ip(4)]);
    }
}
