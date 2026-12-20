// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Signing in: the password and the token go through buffers wiped once the line is written.

use zeroize::Zeroizing;

use super::*;

/// `s` as an IMAP `astring` argument, quoted, in a buffer wiped when dropped. `None` when it
/// isn't printable ASCII (it goes as a literal then).
fn quoted_secret(s: &str) -> Option<Zeroizing<String>> {
    if !s.chars().all(|c| (' '..='~').contains(&c)) {
        return None;
    }
    let mut out = Zeroizing::new(String::with_capacity(s.len().saturating_mul(2).saturating_add(2)));
    out.push('"');
    for c in s.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    Some(out)
}

/// The SASL `PLAIN` initial response, base64 of `\0user\0pass`, wiped when dropped.
fn plain_response(user: &str, pass: &str) -> Zeroizing<String> {
    let mut raw = Zeroizing::new(Vec::with_capacity(user.len().saturating_add(pass.len()).saturating_add(2)));
    raw.push(0);
    raw.extend_from_slice(user.as_bytes());
    raw.push(0);
    raw.extend_from_slice(pass.as_bytes());
    base64_secret(&raw)
}

impl<S: Read + Write> Client<S> {
    /// Sign in: `AUTHENTICATE PLAIN` with SASL-IR when offered, else `LOGIN`.
    pub fn login(&mut self, user: &str, pass: &str) -> Result<()> {
        let as_auth = |e: NetError| match e {
            NetError::No(m) | NetError::Bad(m) => {
                NetError::Auth(if m.is_empty() { "the server rejected the user name or password".into() } else { m })
            }
            other => other,
        };
        let res = if self.has("AUTH=PLAIN") && self.has("SASL-IR") {
            let token = plain_response(user, pass);
            self.cmd(&[Part::Text("AUTHENTICATE PLAIN "), Part::Text(&token)])
        } else if self.has("LOGINDISABLED") {
            return Err(NetError::Auth("the server does not allow sign-in on this connection (use TLS)".into()));
        } else {
            let (u, p) = (quoted(user), quoted_secret(pass));
            let mut parts = vec![Part::Text("LOGIN ")];
            match &u {
                Some(q) => parts.push(Part::Text(q)),
                None => parts.push(Part::Literal(user.as_bytes())),
            }
            parts.push(Part::Text(" "));
            match &p {
                Some(q) => parts.push(Part::Text(q)),
                None => parts.push(Part::Literal(pass.as_bytes())),
            }
            self.cmd(&parts)
        };
        let rs = res.map_err(as_auth)?;
        self.after_login(&rs)
    }

    /// Sign in with an OAuth access token (SASL XOAUTH2, as Gmail and Microsoft 365 take it).
    pub fn login_xoauth2(&mut self, user: &str, token: &str) -> Result<()> {
        let ir = crate::oauth::xoauth2(user, token);
        let tag = self.conn.next_tag();
        let mut collected = Vec::new();
        if self.has("SASL-IR") {
            self.conn.send(joined(&[&tag, " AUTHENTICATE XOAUTH2 ", &ir, "\r\n"]).as_bytes())?;
        } else {
            self.conn.send(joined(&[&tag, " AUTHENTICATE XOAUTH2\r\n"]).as_bytes())?;
            self.conn.wait_continue(&tag, &mut collected).map_err(auth_error)?;
            self.conn.send(joined(&[&ir, "\r\n"]).as_bytes())?;
        }
        // A refused token comes back as a challenge carrying the error: answer it empty, then
        // the server says NO.
        loop {
            match self.conn.read()? {
                Ok(Response::Continue(_)) => self.conn.send(b"\r\n")?,
                Ok(Response::Done { tag: t, status, outcome }) if t.0 == tag => {
                    if status != Status::Ok {
                        return Err(NetError::Auth(if info(&outcome).is_empty() { "the sign-in token was refused".into() } else { info(&outcome) }));
                    }
                    collected.push(Response::Done { tag: t, status, outcome });
                    break;
                }
                Ok(Response::Data { status: Status::Bye, outcome }) => return Err(NetError::Closed(info(&outcome))),
                Ok(other) => collected.push(other),
                Err(raw) => check_unknown(&tag, &raw).map_err(auth_error)?,
            }
        }
        self.after_login(&collected)
    }
}

/// These pieces end to end, in a buffer wiped when dropped, sized to hold them at once.
pub(crate) fn joined(pieces: &[&str]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(pieces.iter().fold(0usize, |n, p| n.saturating_add(p.len()))));
    for p in pieces {
        out.push_str(p);
    }
    out
}
