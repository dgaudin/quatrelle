// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! SIP messages (RFC 3261) read from a connection's bytes and written to them: neither network nor
//! clock here.
//!
//! What is read comes from a server and is hostile: a message, a line, the headers' count and the
//! body are capped, and a message whose end can't be told for sure (two `Content-Length`, a line
//! that doesn't end as lines do) ends the reading, as nothing after it can be trusted to be one.

/// The largest message, its body included.
pub const MESSAGE_MAX: usize = 64 * 1024;
/// The most headers in a message.
pub const HEADERS_MAX: usize = 100;
/// The longest line, once unfolded.
pub const LINE_MAX: usize = 8 * 1024;

/// How a message begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Request { method: String, uri: String },
    Response { status: u16, reason: String },
}

/// A message: its headers in order, by their long names; `Content-Length` is left out, the body
/// says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub start: Start,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Why what a connection sent isn't SIP that can be read on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unreadable {
    TooLong,
    TooManyHeaders,
    /// A first line that is neither a request's nor an answer's.
    Start,
    /// A header line that isn't one, or that doesn't end as it should.
    Line,
    /// A length said twice, or that isn't a number.
    Length,
}

impl Message {
    pub fn request(method: &str, uri: &str) -> Message {
        Message { start: Start::Request { method: method.into(), uri: uri.into() }, headers: Vec::new(), body: Vec::new() }
    }

    pub fn with(mut self, name: &str, value: impl Into<String>) -> Message {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// The values of a header, in order.
    pub fn all<'a, 'n>(&'a self, name: &'n str) -> impl Iterator<Item = &'a str> + use<'a, 'n> {
        self.headers.iter().filter(move |(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    /// The value of a header that is there once; `None` when it is missing or repeated, as nothing
    /// says which of two counts.
    pub fn only(&self, name: &str) -> Option<&str> {
        let mut all = self.all(name);
        all.next().filter(|_| all.next().is_none())
    }

    /// The number and method of `CSeq`.
    pub fn cseq(&self) -> Option<(u32, &str)> {
        let (number, method) = self.only("CSeq")?.split_once([' ', '\t'])?;
        Some((number.parse().ok()?, method.trim()))
    }

    /// The branch of the topmost `Via`.
    pub fn branch(&self) -> Option<&str> {
        param(elements(self.all("Via").next()?).next()?, "branch")
    }

    /// The bytes to send. A control character in a value (a line end, first of all) is left out: a
    /// value never makes a line of its own.
    pub fn write(&self) -> Vec<u8> {
        let flat = |t: &str| t.chars().filter(|c| !c.is_control()).collect::<String>();
        let mut out = match &self.start {
            Start::Request { method, uri } => format!("{} {} SIP/2.0\r\n", flat(method), flat(uri)),
            Start::Response { status, reason } => format!("SIP/2.0 {status:03} {}\r\n", flat(reason)),
        };
        for (name, value) in self.headers.iter().filter(|(n, _)| !n.eq_ignore_ascii_case("Content-Length")) {
            out.push_str(&format!("{}: {}\r\n", flat(name), flat(value)));
        }
        out.push_str(&format!("Content-Length: {}\r\n\r\n", self.body.len()));
        let mut out = out.into_bytes();
        out.extend_from_slice(&self.body);
        out
    }
}

/// A connection's bytes, cut into messages.
#[derive(Default)]
pub struct Reader {
    held: Vec<u8>,
    /// Where the headers' end is looked for from: what is before was looked at already.
    looked: usize,
    /// A message whose body isn't all there: its head, read once, and where the body begins and ends.
    begun: Option<Begun>,
}

impl Reader {
    /// What came is kept until it makes messages ([`Reader::next`], to be called until it gives none:
    /// what is held stays within a message and a piece).
    pub fn push(&mut self, bytes: &[u8]) {
        self.held.extend_from_slice(bytes);
    }

    /// The next message, if all of it is there. After an error nothing more can be read.
    #[allow(clippy::should_implement_trait)] // It isn't an iterator: `None` is "not yet".
    pub fn next(&mut self) -> Result<Option<Message>, Unreadable> {
        if self.begun.is_none() {
            self.begun = self.begin()?;
        }
        let Some((start, headers, from, to)) = self.begun.take() else { return Ok(None) };
        let Some(body) = self.held.get(from..to).map(<[u8]>::to_vec) else {
            self.begun = Some((start, headers, from, to));
            return Ok(None);
        };
        self.held.drain(..to);
        self.looked = 0;
        Ok(Some(Message { start, headers, body }))
    }

    /// The next message's head, once it is all there, and where its body begins and ends.
    fn begin(&mut self) -> Result<Option<Begun>, Unreadable> {
        // Line ends between messages keep a connection alive (RFC 5626).
        let blank = self.held.iter().take_while(|b| matches!(b, b'\r' | b'\n')).count();
        if blank > 0 {
            self.held.drain(..blank);
            self.looked = 0;
        }
        let from = self.looked.min(self.held.len());
        let Some(end) = self.held.get(from..).and_then(|h| h.windows(4).position(|w| w == b"\r\n\r\n")).map(|at| at + from) else {
            self.looked = self.held.len().saturating_sub(3);
            return if self.held.len() > MESSAGE_MAX { Err(Unreadable::TooLong) } else { Ok(None) };
        };
        let (start, headers, length) = head(self.held.get(..end).unwrap_or_default())?;
        let body = end + 4;
        let whole = body.saturating_add(length);
        if whole > MESSAGE_MAX { Err(Unreadable::TooLong) } else { Ok(Some((start, headers, body, whole))) }
    }
}

type Headers = Vec<(String, String)>;

/// A head all there, and where the body begins and ends.
type Begun = (Start, Headers, usize, usize);

/// A message's first line and headers, and its body's length.
fn head(bytes: &[u8]) -> Result<(Start, Headers, usize), Unreadable> {
    if bytes.len() > MESSAGE_MAX {
        return Err(Unreadable::TooLong);
    }
    // A line that ends otherwise (`\n` alone) is read by others as two: refused.
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or_default();
    if first.len() > LINE_MAX {
        return Err(Unreadable::TooLong);
    }
    let start = start(first).filter(|_| !first.contains(char::is_control)).ok_or(Unreadable::Start)?;
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in lines {
        if line.contains(['\r', '\n', '\0']) {
            return Err(Unreadable::Line);
        }
        if line.starts_with([' ', '\t']) {
            // The line before goes on.
            let (_, value) = headers.last_mut().ok_or(Unreadable::Line)?;
            if !value.is_empty() {
                value.push(' ');
            }
            value.push_str(line.trim_matches([' ', '\t']));
            if value.len() > LINE_MAX {
                return Err(Unreadable::TooLong);
            }
            continue;
        }
        if line.len() > LINE_MAX {
            return Err(Unreadable::TooLong);
        }
        let (name, value) = line.split_once(':').ok_or(Unreadable::Line)?;
        let name = name.trim_end_matches([' ', '\t']);
        if !token(name) {
            return Err(Unreadable::Line);
        }
        if headers.len() >= HEADERS_MAX {
            return Err(Unreadable::TooManyHeaders);
        }
        headers.push((long_name(name).to_string(), value.trim_matches([' ', '\t']).to_string()));
    }
    let mut lengths = headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("Content-Length")).map(|(_, v)| v.as_str());
    let length = match (lengths.next(), lengths.next()) {
        // Over a connection it must be said (RFC 3261, 18.3); without it, no body.
        (None, _) => 0,
        (Some(one), None) if !one.is_empty() && one.len() <= 10 && one.bytes().all(|b| b.is_ascii_digit()) => {
            one.parse::<usize>().map_err(|_| Unreadable::Length)?
        }
        _ => return Err(Unreadable::Length),
    };
    headers.retain(|(n, _)| !n.eq_ignore_ascii_case("Content-Length"));
    Ok((start, headers, length))
}

fn start(line: &str) -> Option<Start> {
    if let Some(rest) = line.strip_prefix("SIP/2.0 ") {
        let (status, reason) = rest.split_once(' ').unwrap_or((rest, ""));
        let three = status.len() == 3 && status.bytes().all(|b| b.is_ascii_digit());
        let status = status.parse().ok().filter(|s| three && (100..700).contains(s))?;
        return Some(Start::Response { status, reason: reason.trim().to_string() });
    }
    let mut parts = line.split(' ');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(method), Some(uri), Some("SIP/2.0"), None) if token(method) && !uri.is_empty() => {
            Some(Start::Request { method: method.into(), uri: uri.into() })
        }
        _ => None,
    }
}

/// A word of the protocol (RFC 3261, 25.1).
pub fn token(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.!%*_+`'~".contains(&b))
}

/// A header's long name, for one written short.
fn long_name(name: &str) -> &str {
    const SHORT: [(&str, &str); 15] = [
        ("v", "Via"),
        ("f", "From"),
        ("t", "To"),
        ("i", "Call-ID"),
        ("m", "Contact"),
        ("l", "Content-Length"),
        ("c", "Content-Type"),
        ("e", "Content-Encoding"),
        ("s", "Subject"),
        ("k", "Supported"),
        ("o", "Event"),
        ("u", "Allow-Events"),
        ("r", "Refer-To"),
        ("b", "Referred-By"),
        ("x", "Session-Expires"),
    ];
    SHORT.iter().find(|(short, _)| name.eq_ignore_ascii_case(short)).map_or(name, |(_, long)| long)
}

/// `text` cut at each `at` that is neither between quotes nor between `<` and `>`.
fn cut(text: &str, at: char) -> impl Iterator<Item = &str> {
    let (mut quoted, mut escaped, mut angled) = (false, false, false);
    text.split(move |c| {
        if escaped {
            escaped = false;
            return false;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '<' if !quoted => angled = true,
            '>' if !quoted => angled = false,
            c => return c == at && !quoted && !angled,
        }
        false
    })
    .map(str::trim)
}

/// The elements of a header's value that holds several, apart from one another by commas.
pub fn elements(value: &str) -> impl Iterator<Item = &str> {
    cut(value, ',')
}

/// A parameter of a header's value (`;name=value`), outside its address.
pub fn param<'a>(value: &'a str, name: &str) -> Option<&'a str> {
    let named = |p: &'a str| p.split_once('=').filter(|(n, _)| n.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().trim_matches('"'));
    cut(value, ';').skip(1).find_map(named)
}

/// The address of a header's value: between `<` and `>`, or up to its parameters.
pub fn address(value: &str) -> &str {
    match value.split_once('<') {
        Some((_, rest)) => rest.split_once('>').map_or(rest, |(address, _)| address).trim(),
        None => cut(value, ';').next().unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests;
