// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The answer to a digest challenge (RFC 2617, RFC 3261 section 22), in MD5 as telephone exchanges
//! ask for it, with or without `qop=auth`. Pure: the random part is given.
//!
//! MD5 protects a password poorly: this is only ever sent over a TLS connection whose server was
//! recognised ([`super::tls`]). The address signed is the one asked for, never one a challenge names.

use md5::{Digest, Md5};
use quatrelle_shield::{Sealed, Zeroizing};

use crate::http::challenge::challenges;

/// The longest realm or nonce taken: a longer one was cut as it was read.
const LONGEST: usize = 1000;

/// A challenge that can be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Challenge {
    pub realm: String,
    pub nonce: String,
    pub opaque: Option<String>,
    /// `qop=auth` is offered.
    pub qop: bool,
    /// The answer was right but for its nonce, too old.
    pub stale: bool,
}

/// Why a challenge isn't answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswerable {
    /// No digest challenge at all.
    NotDigest,
    /// Another algorithm than MD5.
    Algorithm,
    /// Only a protection of the body too (`auth-int`).
    Protection,
    /// No realm or nonce, or one that can't be said back as it is.
    Damaged,
}

/// The digest challenge of `WWW-Authenticate` headers: the first one that can be answered.
pub fn read(headers: &[String]) -> Result<Challenge, Unanswerable> {
    let mut why = Unanswerable::NotDigest;
    for c in challenges(headers).iter().filter(|c| c.scheme.eq_ignore_ascii_case("Digest")) {
        if c.param("algorithm").is_some_and(|a| !a.eq_ignore_ascii_case("MD5")) {
            why = Unanswerable::Algorithm;
            continue;
        }
        let qop = c.param("qop").map(|q| q.split(',').any(|q| q.trim().eq_ignore_ascii_case("auth")));
        if qop == Some(false) {
            why = Unanswerable::Protection;
            continue;
        }
        let repeated = |name: &str| c.params.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).count() > 1;
        // As it is: neither cut, nor with what would end the quotes it's said back in.
        let plain = |v: &str| v.len() < LONGEST && !v.contains(['"', '\\', '\u{FFFD}']) && !v.contains(char::is_control);
        let opaque = c.param("opaque");
        match (c.param("realm"), c.param("nonce")) {
            (Some(realm), Some(nonce))
                if plain(realm) && plain(nonce) && !nonce.is_empty() && opaque.is_none_or(plain) && !repeated("realm") && !repeated("nonce") =>
            {
                return Ok(Challenge {
                    realm: realm.into(),
                    nonce: nonce.into(),
                    opaque: opaque.map(str::to_string),
                    qop: qop.is_some(),
                    stale: c.param("stale").is_some_and(|s| s.eq_ignore_ascii_case("true")),
                });
            }
            _ => why = Unanswerable::Damaged,
        }
    }
    Err(why)
}

/// The `Authorization` that answers `c` for a request: `user` and `password`, the `method` and
/// address (`uri`) of the request, and a random `cnonce`, used once.
pub fn answer(c: &Challenge, user: &str, password: &Sealed, method: &str, uri: &str, cnonce: &str) -> String {
    let who = Zeroizing::new(password.open(|p| hex(&[user.as_bytes(), b":", c.realm.as_bytes(), b":", p])));
    let what = hex(&[method.as_bytes(), b":", uri.as_bytes()]);
    let nonce = c.nonce.as_bytes();
    let response = if c.qop {
        hex(&[who.as_bytes(), b":", nonce, b":00000001:", cnonce.as_bytes(), b":auth:", what.as_bytes()])
    } else {
        hex(&[who.as_bytes(), b":", nonce, b":", what.as_bytes()])
    };
    let user = user.replace('\\', "\\\\").replace('"', "\\\"");
    let mut out =
        format!("Digest username=\"{user}\", realm=\"{}\", nonce=\"{}\", uri=\"{uri}\", response=\"{response}\", algorithm=MD5", c.realm, c.nonce);
    if c.qop {
        out.push_str(&format!(", qop=auth, nc=00000001, cnonce=\"{cnonce}\""));
    }
    if let Some(opaque) = &c.opaque {
        out.push_str(&format!(", opaque=\"{opaque}\""));
    }
    out
}

/// The MD5 of the parts put together, in lower-case hexadecimal; the parts are never put together
/// in memory.
fn hex(parts: &[&[u8]]) -> String {
    let mut h = Md5::new();
    for p in parts {
        h.update(p);
    }
    let mut out = String::with_capacity(32);
    for b in h.finalize() {
        out.extend([b >> 4, b & 15].iter().filter_map(|d| char::from_digit(u32::from(*d), 16)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(header: &str) -> Result<Challenge, Unanswerable> {
        read(&[header.to_string()])
    }

    /// RFC 2617, section 3.5, but for its MD5 of a longer realm: the example's own answer.
    #[test]
    fn the_rfcs_example_is_answered() {
        let c = one(
            r#"Digest realm="testrealm@host.com", qop="auth,auth-int", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", opaque="5ccc069c403ebaf9f0171e9517f40e41""#,
        )
        .unwrap();
        let said = answer(&c, "Mufasa", &Sealed::new(b"Circle Of Life"), "GET", "/dir/index.html", "0a4f113b");
        assert!(said.contains(r#"response="6629fae49393a05397450978507c4ef1""#) && said.contains("qop=auth, nc=00000001"), "{said}");
        assert!(said.contains(r#"opaque="5ccc069c403ebaf9f0171e9517f40e41""#) && !said.contains("Circle"));
    }

    /// Without `qop`, as CUCM's guide shows it: RFC 2069's way (its example, as its erratum has it).
    #[test]
    fn a_challenge_without_qop_is_answered_the_old_way() {
        let c = one(r#"Digest realm="testrealm@host.com", nonce="dcd98b7102dd2f0e8b11d0f600bfb0c093", algorithm=MD5"#).unwrap();
        assert!(!c.qop && !c.stale);
        let said = answer(&c, "Mufasa", &Sealed::new(b"CircleOfLife"), "GET", "/dir/index.html", "unused");
        assert!(said.contains(r#"response="1949323746fe6a43ef61f9606e7febea""#), "{said}");
        assert!(!said.contains("qop") && !said.contains("cnonce"));
    }

    #[test]
    fn what_cant_be_answered_is_told_apart() {
        assert_eq!(one("Basic realm=\"x\""), Err(Unanswerable::NotDigest));
        assert_eq!(read(&[]), Err(Unanswerable::NotDigest));
        assert_eq!(one(r#"Digest realm="x", nonce="n", algorithm=SHA-256"#), Err(Unanswerable::Algorithm));
        assert_eq!(one(r#"Digest realm="x", nonce="n", algorithm=MD5-sess"#), Err(Unanswerable::Algorithm));
        assert_eq!(one(r#"Digest realm="x", nonce="n", qop="auth-int""#), Err(Unanswerable::Protection));
        for bad in [r#"Digest realm="x""#, r#"Digest nonce="n""#, r#"Digest realm="x", nonce="""#, r#"Digest realm="a\"b", nonce="n""#] {
            assert_eq!(one(bad), Err(Unanswerable::Damaged), "{bad}");
        }
        assert_eq!(one(r#"Digest realm="x", nonce="a", nonce="b""#), Err(Unanswerable::Damaged));
        assert_eq!(one(&format!("Digest realm=\"x\", nonce=\"{}\"", "n".repeat(3000))), Err(Unanswerable::Damaged));
        // The one that can be answered, among several.
        let both = [r#"Digest realm="x", nonce="1", algorithm=SHA-256"#.to_string(), r#"Digest realm="x", nonce="2", stale=TRUE"#.to_string()];
        let c = read(&both).unwrap();
        assert!(c.nonce == "2" && c.stale);
    }

    #[test]
    fn a_name_stays_in_its_quotes() {
        let c = one(r#"Digest realm="x", nonce="n""#).unwrap();
        let said = answer(&c, r#"a", uri="b\"#, &Sealed::new(b"p"), "REGISTER", "sip:cucm.example", "c");
        assert!(said.starts_with(r#"Digest username="a\", uri=\"b\\", realm="x""#), "{said}");
    }
}
