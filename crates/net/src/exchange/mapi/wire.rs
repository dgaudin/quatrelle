// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! MAPI over HTTP: the frame around each request and answer ([MS-OXCMAPIHTTP] 2.2.2, 2.2.3). The
//! header fields a request carries, the session's cookies, and an answer's body as it comes:
//! lines saying how the server gets on (`PROCESSING`, `PENDING`, `DONE`), header fields of its
//! own, an empty line, then the binary body.

use zeroize::Zeroizing;

use super::{Fail, Read};

/// The `Content-Type` of every request.
pub const CONTENT_TYPE: &str = "application/mapi-http";
/// Largest HTTP body taken: the operations asked for answer with 32 KB at most.
pub const MAX_BODY: usize = 256 << 10;
/// Most `PENDING` lines in one answer (one every 15 s or so: hours of them).
pub const MAX_PENDING: usize = 600;
/// The longest line before `DONE`, without its end.
const MAX_TAG: usize = 16;
/// Most header lines after `DONE`, and their length in all.
const MAX_LINES: usize = 32;
const MAX_HEAD: usize = 8 << 10;
/// The session's cookies: how many, each one's length, and all of them together.
pub const MAX_COOKIES: usize = 16;
const MAX_COOKIE: usize = 4 << 10;
pub const MAX_JAR: usize = 8 << 10;

/// The binary body of an answer: its HTTP `status`, header fields and body. Refused unless the
/// status is 200, every `X-ResponseCode` (the header's, and any after `DONE`) is 0, and the lines
/// before the body are those the protocol has, within their bounds.
pub fn payload<'a>(status: u16, headers: &[(String, String)], body: &'a [u8]) -> Read<&'a [u8]> {
    payload_within(MAX_BODY, status, headers, body)
}

/// [`payload`], its HTTP body `max` bytes at most.
pub(super) fn payload_within<'a>(max: usize, status: u16, headers: &[(String, String)], body: &'a [u8]) -> Read<&'a [u8]> {
    if status != 200 {
        return Err(Fail::Http(status));
    }
    if body.len() > max {
        return Err(Fail::Unreadable("a body too long"));
    }
    let mut codes = headers.iter().filter(|(k, _)| is_code(k)).peekable();
    if codes.peek().is_none() {
        return Err(Fail::Unreadable("no X-ResponseCode"));
    }
    codes.try_for_each(|(_, v)| response_code(v))?;
    let mut rest = body;
    let mut pending = 0usize;
    let mut first = true;
    loop {
        let line = line(&mut rest, MAX_TAG).ok_or(Fail::Unreadable("its progress lines"))?;
        match line {
            b"PROCESSING" if first => {}
            b"PENDING" if pending < MAX_PENDING => pending = pending.saturating_add(1),
            b"DONE" => break,
            _ => return Err(Fail::Unreadable("its progress lines")),
        }
        first = false;
    }
    let mut left = MAX_HEAD;
    for _ in 0..=MAX_LINES {
        let line = line(&mut rest, left).ok_or(Fail::Unreadable("its header fields"))?;
        if line.is_empty() {
            return Ok(rest);
        }
        left = left.saturating_sub(line.len());
        let text = std::str::from_utf8(line).map_err(|_| Fail::Unreadable("its header fields"))?;
        let (name, value) = text.split_once(':').ok_or(Fail::Unreadable("its header fields"))?;
        if is_code(name) {
            response_code(value)?;
        }
    }
    Err(Fail::Unreadable("too many header fields"))
}

/// The next line of `rest`, without its end (CR LF), `max` bytes at most.
fn line<'a>(rest: &mut &'a [u8], max: usize) -> Option<&'a [u8]> {
    let within = rest.get(..max.saturating_add(2)).unwrap_or(rest);
    let end = within.windows(2).position(|w| w == b"\r\n")?;
    let line = rest.get(..end)?;
    *rest = rest.get(end.checked_add(2)?..)?;
    Some(line)
}

fn is_code(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("X-ResponseCode")
}

/// An `X-ResponseCode`'s value: 0, or the refusal it says.
fn response_code(value: &str) -> Read<()> {
    match value.trim().parse::<u32>() {
        Ok(0) => Ok(()),
        Ok(code) => Err(Fail::Code(code)),
        Err(_) => Err(Fail::Unreadable("its X-ResponseCode")),
    }
}

/// The cookies the server gave a session, every one given back with each request (their names
/// differ from server to server). They're the session's keys: wiped when dropped, never shown.
#[derive(Default)]
pub struct Jar(Vec<(String, Zeroizing<String>)>);

impl std::fmt::Debug for Jar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Jar(<{} cookies>)", self.0.len())
    }
}

impl Jar {
    /// Take the cookies an answer sets (`Set-Cookie`); one already there is replaced, one emptied
    /// goes. Their attributes (`Path`, `Domain`…) are left aside: they go to the server that gave
    /// them only, whatever they say. One that isn't a cookie, or more than the session keeps
    /// ([`MAX_COOKIES`], [`MAX_JAR`]), is a refusal.
    pub fn take(&mut self, headers: &[(String, String)]) -> Read<()> {
        const BAD: Fail = Fail::Unreadable("a cookie");
        for (_, set) in headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("Set-Cookie")) {
            let pair = set.split(';').next().unwrap_or_default();
            let (name, value) = pair.split_once('=').ok_or(BAD)?;
            let (name, value) = (name.trim(), value.trim());
            let token = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
            if !token || !value.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
                return Err(BAD);
            }
            if name.len().saturating_add(value.len()) > MAX_COOKIE {
                return Err(Fail::Unreadable("a cookie too long"));
            }
            self.0.retain(|(n, _)| n != name);
            if !value.is_empty() {
                self.0.push((name.to_string(), Zeroizing::new(value.to_string())));
            }
            if self.0.len() > MAX_COOKIES || self.size() > MAX_JAR {
                return Err(Fail::Unreadable("too many cookies"));
            }
        }
        Ok(())
    }

    /// The length of the `Cookie` header they make.
    fn size(&self) -> usize {
        self.0.iter().fold(0usize, |n, (k, v)| n.saturating_add(k.len()).saturating_add(v.len()).saturating_add(3))
    }

    /// The `Cookie` header giving them all back; `None` with none.
    pub fn header(&self) -> Option<Zeroizing<String>> {
        if self.0.is_empty() {
            return None;
        }
        // Sized for all of it: growing would leave a copy behind unwiped.
        let mut all = Zeroizing::new(String::with_capacity(self.size()));
        for (name, value) in &self.0 {
            if !all.is_empty() {
                all.push_str("; ");
            }
            all.push_str(name);
            all.push('=');
            all.push_str(value);
        }
        Some(all)
    }
}
