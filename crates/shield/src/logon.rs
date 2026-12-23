// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Signing in with the Kerberos ticket of the computer's own session, without a password: the
//! system's library makes the token for `HTTP/<host>` and checks the server's answer. The session's
//! keys never come here.
//!
//! * Under Windows, SSPI (`secur32.dll`) with the session's credentials.
//! * Under Linux and FreeBSD, MIT Kerberos's GSS-API (`libgssapi_krb5.so.2`), loaded when it's
//!   first wanted: Quatrelle starts and runs without it.
//! * Elsewhere, [`Refusal::Unsupported`].
//!
//! **Only Kerberos leaves.** Both systems negotiate, and Windows falls back to NTLM without saying
//! so: what NTLM sends for a session can be guessed offline and relayed. Every token is looked at
//! before it's given ([`kerberos_only`]), a later one too: a server may ask for NTLM in its answer.
//! No delegation is ever asked for, so the server can't act as the user elsewhere.
//!
//! [`Logon::begin`] may ask a domain controller and wait for as long as the system does: call it
//! on a thread that can be left behind. Nothing here is logged but the system's error codes.

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[path = "logon/gss.rs"]
mod imp;
#[cfg(windows)]
#[path = "logon/sspi.rs"]
mod imp;
#[cfg(not(any(windows, target_os = "linux", target_os = "freebsd")))]
#[path = "logon/none.rs"]
mod imp;

use zeroize::Zeroizing;

/// The longest token taken from the server or from the system, in bytes. Windows' own limit for a
/// ticket and what surrounds it is 65,535.
pub const LONGEST: usize = 64 * 1024;

/// Why the session's ticket didn't sign in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// This system has no Kerberos for its sessions, or its library isn't installed.
    Unsupported,
    /// The session has no ticket, or it ran out.
    NoTicket,
    /// The domain knows no `HTTP/<host>`.
    NoServiceName,
    /// No domain controller answered.
    Unreachable,
    /// This computer's clock and the domain's are too far apart.
    Skew,
    /// The server's answer doesn't verify, or asks for something other than Kerberos.
    Refused,
    /// Anything else, with the system's own code.
    Other(u32),
}

/// A sign-in under way with the session's ticket, closed when dropped.
pub struct Logon {
    context: imp::Context,
}

impl std::fmt::Debug for Logon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logon").finish_non_exhaustive()
    }
}

/// What the system answered to one step.
struct Step {
    token: Zeroizing<Vec<u8>>,
    /// The exchange is over, and the server proved who it is.
    done: bool,
}

impl Logon {
    /// The first token for `HTTP/<host>`, as `Authorization: Negotiate` takes it, and the sign-in
    /// that checks the server's answer to it. `binding` is the TLS connection's
    /// `tls-server-end-point:…` (RFC 5929), which ties the token to it.
    pub fn begin(host: &str, binding: Option<&[u8]>) -> Result<(Logon, Zeroizing<Vec<u8>>), Refusal> {
        let host = service_host(host).ok_or(Refusal::NoServiceName)?;
        if binding.is_some_and(|b| b.len() > LONGEST) {
            return Err(Refusal::Refused);
        }
        let (context, token) = imp::begin(&host, binding)?;
        Ok((Logon { context }, token))
    }

    /// The server's answer (`WWW-Authenticate: Negotiate …`). `Ok(None)`: the server proved who it
    /// is, all is done. `Ok(Some(_))`: the server wants this token next (the system corrected its
    /// clock, say). A false answer, or one that asks for NTLM, is [`Refusal::Refused`].
    pub fn answer(&mut self, token: &[u8]) -> Result<Option<Zeroizing<Vec<u8>>>, Refusal> {
        if token.is_empty() || token.len() > LONGEST {
            return Err(Refusal::Refused);
        }
        let step = self.context.step(token)?;
        if step.done {
            return Ok(None);
        }
        if !kerberos_only(&step.token) {
            log::warn!("logon: the server asked the session for something other than Kerberos; nothing is sent");
            return Err(Refusal::Refused);
        }
        Ok(Some(step.token))
    }
}

/// The host as a service's name has it: lower case, an IPv6 address without its brackets. `None`
/// when it can't be one: a `/` or `@` would name another service or another realm.
fn service_host(host: &str) -> Option<String> {
    let bare = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')).unwrap_or(host);
    let fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':');
    ((1..=253).contains(&bare.len()) && bare.bytes().all(fine)).then(|| bare.to_ascii_lowercase())
}

/// A Kerberos token's beginning in GSS-API's framing (RFC 4121 §4.1): the mechanism's identifier,
/// 1.2.840.113554.1.2.2, then `01 00` for a request to a service.
const AP_REQ: &[u8] = &[0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02, 0x01, 0x00];
/// How every NTLM message begins.
const NTLM: &[u8] = b"NTLMSSP\0";

/// Whether `token` carries a Kerberos ticket and no NTLM message.
fn kerberos_only(token: &[u8]) -> bool {
    let has = |what: &[u8]| token.windows(what.len()).any(|w| w == what);
    token.len() <= LONGEST && has(AP_REQ) && !has(NTLM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_kerberos_request_is_let_out() {
        let mut token = vec![0x60, 0x40, 0x06, 0x06, 0x2b, 0x06, 0x01, 0x05, 0x05, 0x02];
        assert!(!kerberos_only(&token), "SPNEGO with nothing in it");
        token.extend_from_slice(AP_REQ);
        token.extend_from_slice(&[0x6e, 0x82, 0x01, 0x00]);
        assert!(kerberos_only(&token));
        token.extend_from_slice(b"NTLMSSP\0\x01\0\0\0");
        assert!(!kerberos_only(&token), "NTLM beside Kerberos");
        assert!(!kerberos_only(b"NTLMSSP\0\x01\0\0\0"));
        assert!(!kerberos_only(&[]));
        let mut long = AP_REQ.to_vec();
        long.resize(LONGEST + 1, 0);
        assert!(!kerberos_only(&long));
    }

    #[test]
    fn a_host_names_one_service_only() {
        assert_eq!(service_host("Mail.Example.ORG").as_deref(), Some("mail.example.org"));
        assert_eq!(service_host("[2001:DB8::1]").as_deref(), Some("2001:db8::1"));
        for bad in ["", "mail.example.org@OTHER.EXAMPLE", "a/b", "a b", "a\0b", "b\u{fc}ro.example", &"a".repeat(254)] {
            assert_eq!(service_host(bad), None, "{bad:?}");
        }
    }

    /// Hostile answers and names never reach the system.
    #[test]
    fn what_cant_be_asked_is_refused_first() {
        assert_eq!(Logon::begin("a@b", None).map(|_| ()), Err(Refusal::NoServiceName));
        assert_eq!(Logon::begin("mail.example.org", Some(&vec![0; LONGEST + 1])).map(|_| ()), Err(Refusal::Refused));
    }

    /// Against a real Kerberos (a container with its own domain, never a user's): the token goes to
    /// the program `QUATRELLE_LOGON_ACCEPTOR`, in hexadecimal on a line, and its answer comes the
    /// same way. `QUATRELLE_LOGON_EXPECT` is what should come of it.
    #[test]
    #[ignore = "needs a Kerberos domain and a ticket of its own"]
    fn a_real_ticket_signs_in() {
        let env = |name: &str| std::env::var(name).unwrap_or_default();
        let came = match Logon::begin(&env("QUATRELLE_LOGON_HOST"), Some(b"tls-server-end-point:0123456789abcdef")) {
            Err(refusal) => format!("{refusal:?}"),
            Ok((mut logon, token)) => match accepted(&env("QUATRELLE_LOGON_ACCEPTOR"), &token) {
                None => "the server refused".into(),
                Some(answer) => format!("{:?}", logon.answer(&answer).map(|next| next.map(|t| t.len()))),
            },
        };
        assert_eq!(came, env("QUATRELLE_LOGON_EXPECT"));
    }

    /// What `program` answers to `token`: `None` when it refuses it.
    fn accepted(program: &str, token: &[u8]) -> Option<Vec<u8>> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let line: String = token.iter().map(|b| format!("{b:02x}")).collect();
        writeln!(child.stdin.take().unwrap(), "{line}").unwrap();
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        let said = said.trim();
        out.status.success().then(|| (0..said.len() / 2).map(|i| u8::from_str_radix(&said[i * 2..i * 2 + 2], 16).unwrap()).collect())
    }
}
