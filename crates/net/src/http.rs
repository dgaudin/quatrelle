// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! A small HTTP/1.1 client (RFC 9112) for the few things mail needs from the web: pictures in a
//! message once the user asks for them, account autoconfiguration, OAuth token requests and JMAP.
//!
//! One request per connection (`Connection: close`), or several on a [`Conn`] kept open (NTLM
//! signs in a connection, not a request); TLS through the same rustls setup as IMAP,
//! `Content-Length` and `chunked` bodies, a handful of redirects. Responses are hostile input:
//! header and body sizes are capped and every number is checked.

use std::fmt;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use quatrelle_model::addr::trust::OwnHosts;
use zeroize::Zeroizing;

use crate::stream::{self, Stream};
use crate::{NetError, Result};

mod bounds;
pub(crate) mod challenge;
mod events;
pub(crate) mod multipart;
mod redirect;
mod streamed;
mod within;
use bounds::Bounds;
pub use bounds::send_private_in_clear;
pub use challenge::{Challenge, challenges};
pub use events::{BodyStream, EventStream, Opening, Sse, Streamed, open_events};
use redirect::Chain;
pub use streamed::{exchange_from, exchange_into, get_into};
pub use within::{get_public_within, send_once_within, send_within, send_within_unfollowed};

/// Longest header block accepted.
const MAX_HEAD: usize = 64 << 10;
const MAX_REDIRECTS: usize = 5;

/// A parsed `http(s)://host[:port]/path?query` URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url {
    pub https: bool,
    pub host: String,
    pub port: u16,
    /// Path and query, starting with `/`.
    pub path: String,
}

impl Url {
    pub fn parse(s: &str) -> Result<Url> {
        let s = s.trim();
        let bad = || NetError::Protocol(format!("not a web address: {}", s.chars().take(80).collect::<String>()));
        let (https, rest) = if let Some(r) = strip_prefix_ci(s, "https://") {
            (true, r)
        } else if let Some(r) = strip_prefix_ci(s, "http://") {
            (false, r)
        } else {
            return Err(bad());
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        if authority.is_empty() || authority.contains('@') || authority.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(bad());
        }
        let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
            let (h, after) = v6.split_once(']').ok_or_else(bad)?;
            let port = match after.strip_prefix(':') {
                Some(p) => p.parse().map_err(|_| bad())?,
                None if after.is_empty() => default_port(https),
                None => return Err(bad()),
            };
            (h.to_string(), port)
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) => (h.to_string(), p.parse().map_err(|_| bad())?),
                None => (authority.to_string(), default_port(https)),
            }
        };
        if host.is_empty() || port == 0 {
            return Err(bad());
        }
        let tail = tail.split('#').next().unwrap_or("");
        let path = if tail.is_empty() {
            "/".to_string()
        } else if tail.starts_with('?') {
            format!("/{tail}")
        } else {
            tail.to_string()
        };
        Ok(Url { https, host: host.to_ascii_lowercase(), port, path: spaces_escaped(path) })
    }

    /// `Location` resolved against this URL.
    pub fn join(&self, location: &str) -> Result<Url> {
        let l = location.trim();
        if strip_prefix_ci(l, "http://").is_some() || strip_prefix_ci(l, "https://").is_some() {
            return Url::parse(l);
        }
        let origin = self.origin();
        if let Some(rest) = l.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", if self.https { "https" } else { "http" }));
        }
        if l.starts_with('/') {
            return Url::parse(&format!("{origin}{l}"));
        }
        let dir = self.path.split('?').next().unwrap_or("/").rsplit_once('/').map_or("", |(d, _)| d);
        Url::parse(&format!("{origin}{dir}/{l}"))
    }

    pub fn origin(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == default_port(self.https) { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{}", self.port) }
    }
}

fn default_port(https: bool) -> u16 {
    if https { 443 } else { 80 }
}

/// A path with its spaces and controls percent-encoded rather than sent raw (each of their UTF-8
/// bytes: `U+0085` is `%C2%85`); the path itself, untouched, when it has none.
fn spaces_escaped(path: String) -> String {
    let raw = |c: char| c == ' ' || c.is_control();
    if !path.contains(raw) {
        return path;
    }
    let mut out = String::with_capacity(path.len() + 16);
    let mut utf8 = [0u8; 4];
    for c in path.chars() {
        if raw(c) {
            out.push_str(&pct(c.encode_utf8(&mut utf8)));
        } else {
            out.push(c);
        }
    }
    out
}

fn strip_prefix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    s.get(..p.len()).filter(|h| h.eq_ignore_ascii_case(p)).and_then(|_| s.get(p.len()..))
}

/// A response.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// When its status line and headers were in: the server had answered, and the body came
    /// after (what a slow request spent waiting for the server, told from what it spent receiving).
    pub head_at: Option<Instant>,
    /// Where it ended: the URL the answer came from once the redirects were followed (`None` on
    /// an answer read from a connection kept open, which follows none).
    pub url: Option<String>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// When the server answered by its own clock (its `Date`, `Thu, 29 Oct 2026 11:30:24 GMT`),
    /// in seconds since 1970.
    pub fn date(&self) -> Option<i64> {
        const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let mut p = self.header("Date")?.split_whitespace().skip(1);
        let day: u32 = p.next()?.parse().ok()?;
        let name = p.next()?;
        let month = MONTHS.iter().position(|m| name.eq_ignore_ascii_case(m))?;
        let year: i64 = p.next()?.parse().ok()?;
        let hms: Vec<i64> = p.next()?.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
        let &[h, m, s] = hms.as_slice() else { return None };
        if !(1970..=9999).contains(&year) || !(1..=31).contains(&day) || !(0..24).contains(&h) || !(0..60).contains(&m) || !(0..=60).contains(&s) {
            return None;
        }
        let days = quatrelle_model::dates::days_from_civil(year, u32::try_from(month).ok()?.checked_add(1)?, day);
        Some(days * 86_400 + h * 3600 + m * 60 + s)
    }
}

/// A request.
#[derive(Clone, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// The values are wiped when dropped: one may be a credential (`Authorization`).
    pub headers: Vec<(String, Zeroizing<String>)>,
    /// Wiped when dropped: it may carry a password or a token (a sign-in form).
    pub body: Zeroizing<Vec<u8>>,
    /// Largest body accepted.
    pub max: usize,
    /// The hosts a redirect may carry this request's credentials to, besides its own URL's:
    /// none, unless [`Request::trusting`] says which are the account's own.
    pub trusted: OwnHosts,
}

impl Request {
    pub fn get(url: &str, max: usize) -> Request {
        Request { method: "GET".into(), url: url.into(), headers: Vec::new(), body: Zeroizing::default(), max, trusted: OwnHosts::default() }
    }

    pub fn post(url: &str, content_type: &str, body: impl Into<Zeroizing<Vec<u8>>>, max: usize) -> Request {
        Request {
            method: "POST".into(),
            url: url.into(),
            headers: vec![("Content-Type".into(), Zeroizing::new(content_type.into()))],
            body: body.into(),
            max,
            trusted: OwnHosts::default(),
        }
    }

    /// This request, whose credentials may follow a redirect to these hosts as well (see
    /// [`Request::trusted`]).
    pub fn trusting(mut self, hosts: OwnHosts) -> Request {
        self.trusted = hosts;
        self
    }

    pub fn header(mut self, name: &str, value: &str) -> Request {
        self.headers.push((name.into(), Zeroizing::new(value.into())));
        self
    }
}

/// The request's `Debug` never shows a credential or a body: a header that carries one says only
/// its length, and the body its length; the address is shown without its query and fragment (a
/// token or a key may ride there), their length said instead.
impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headers: Vec<(&str, String)> = self
            .headers
            .iter()
            .map(|(k, v)| {
                let secret = ["Authorization", "Proxy-Authorization", "Cookie"].iter().any(|n| k.eq_ignore_ascii_case(n));
                (k.as_str(), if secret { format!("<{} bytes>", v.len()) } else { v.to_string() })
            })
            .collect();
        f.debug_struct("Request")
            .field("method", &self.method)
            .field("url", &without_query(&self.url))
            .field("headers", &headers)
            .field("body", &format_args!("<{} bytes>", self.body.len()))
            .field("max", &self.max)
            .field("trusted", &self.trusted)
            .finish()
    }
}

/// `url` for a log or a `Debug`: what comes before its `?` or `#`, and the length of the rest.
fn without_query(url: &str) -> String {
    match url.find(['?', '#']) {
        Some(at) => format!("{}<{} more bytes>", url.get(..at).unwrap_or_default(), url.len() - at),
        None => url.to_string(),
    }
}

/// Send a request; GET and HEAD follow redirects, and one that leaves the request's host (and the
/// hosts it [trusts](Request::trusting)) takes no `Authorization`, `Proxy-Authorization` or
/// `Cookie` header along.
pub fn send(req: &Request) -> Result<Response> {
    send_to(req, Bounds::Anywhere, None)
}

/// [`send`] for a request that mustn't go twice (a message to send), on a connection of its own,
/// no redirect followed. Once it went out whole, an answer that doesn't come or comes cut, or a
/// gateway's (502, 504: the server behind it may have taken it), is [`NetError::Unconfirmed`]:
/// it may have been taken, and is never sent again unasked. Failing before, it never was.
pub fn send_once(req: &Request) -> Result<Response> {
    let url = Url::parse(&req.url)?;
    #[cfg(test)]
    not_the_real_webex(&url)?;
    let sock = stream::tcp(&url.host, url.port)?;
    let mut s = if url.https { stream::tls(sock, &url.host)? } else { Stream::Plain(sock) };
    exchange_once(&mut s, req, &url)
}

/// The one exchange of [`send_once`], on its connection.
fn exchange_once<S: Read + Write>(s: &mut S, req: &Request, url: &Url) -> Result<Response> {
    write_request(s, req, url, false).map_err(timed_out)?;
    let resp = read_response(s, req.max, req.method == "HEAD").map_err(|e| NetError::Unconfirmed(timed_out(e).to_string()))?;
    if gateway_lost(resp.status) {
        return Err(NetError::Unconfirmed(format!("a gateway answered HTTP {}", resp.status)));
    }
    Ok(Response { url: Some(format!("{}{}", url.origin(), url.path)), ..resp })
}

/// Whether an answer is a gateway's that never heard the server's (502, 504): what was asked
/// may or may not have been done.
pub(crate) fn gateway_lost(status: u16) -> bool {
    matches!(status, 502 | 504)
}

/// GET from the internet only ([`stream::tcp_public`]), every redirect included: what a message
/// asks for (its pictures) never reaches this computer or its network.
pub fn get_public(url: &str, max: usize) -> Result<Response> {
    send_to(&Request::get(url, max), Bounds::Internet, None)
}

/// Send a request to the internet only, as [`get_public`]: an address a message or a certificate
/// names never reaches this computer or its network.
pub fn send_public(req: &Request) -> Result<Response> {
    send_to(req, Bounds::Internet, None)
}

/// What a test gets for calling the real Webex.
#[cfg(test)]
pub(crate) const REAL_WEBEX: &str = "a test may not call the real Webex";

/// Whether a host is Webex's API. Tests call the fake (`fake_webex`), and a client left on the
/// production address, with a keychain that lets it sign in, is stopped by this alone.
#[cfg(test)]
fn is_real_webex(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "webexapis.com" || host.ends_with(".webexapis.com")
}

#[cfg(test)]
pub(crate) fn not_the_real_webex(url: &Url) -> Result<()> {
    if is_real_webex(&url.host) { Err(NetError::Protocol(REAL_WEBEX.into())) } else { Ok(()) }
}

/// `req` sent, its redirects followed, every connection by `until` when there is one
/// ([`within`]) and where `bounds` lets it go (each redirect's judged as the first).
fn send_to(req: &Request, bounds: Bounds, until: Option<Instant>) -> Result<Response> {
    let mut url = Url::parse(&req.url)?;
    let mut chain = Chain::new(req, &url);
    for _ in 0..=MAX_REDIRECTS {
        #[cfg(test)]
        not_the_real_webex(&url)?;
        let resp = match until {
            Some(until) => within::once(chain.current(), &url, bounds.reach(&url), until)?,
            None => once(chain.current(), &url, bounds.reach(&url))?,
        };
        let follow = matches!(resp.status, 301 | 302 | 303 | 307 | 308) && (req.method == "GET" || req.method == "HEAD");
        match resp.header("Location").filter(|_| follow) {
            Some(loc) => {
                let next = url.join(loc)?;
                // Never from HTTPS down to plain HTTP.
                if url.https && !next.https {
                    return Err(NetError::Tls("redirected from https to http".into()));
                }
                chain.follow(&next);
                url = next;
            }
            None => return Ok(Response { url: Some(format!("{}{}", url.origin(), url.path)), ..resp }),
        }
    }
    Err(NetError::Protocol("too many redirects".into()))
}

pub fn get(url: &str, max: usize) -> Result<Response> {
    send(&Request::get(url, max))
}

fn once(req: &Request, url: &Url, reach: stream::Reach) -> Result<Response> {
    let sock = stream::tcp_reaching(&url.host, url.port, reach, None)?;
    let mut s = if url.https { stream::tls(sock, &url.host)? } else { Stream::Plain(sock) };
    exchange(&mut s, req, url)
}

/// Write the request and read the response on an open connection.
pub fn exchange<S: Read + Write>(s: &mut S, req: &Request, url: &Url) -> Result<Response> {
    write_request(s, req, url, false)?;
    read_response(s, req.max, req.method == "HEAD")
}

/// How long a kept connection may sit unused and still be sent a request. Servers close idle
/// connections on their side (IIS after 120 s, proxies in front of it often sooner) without
/// telling: a request sent on one is answered by a reset or nothing at all.
pub const KEEP_IDLE: Duration = Duration::from_secs(45);

/// A connection kept open for several requests to one server (no redirects followed).
pub struct Conn {
    s: Stream,
    url: Url,
    /// The server said it closes the connection after the last answer.
    closing: bool,
    /// When the last answer was read (or the connection opened).
    last: Instant,
    /// Answers read on it so far.
    answered: u32,
    /// The last request failed the way a connection the server had already closed fails: on a
    /// reused connection, before a single byte of the answer. It never reached the server, so it
    /// can be sent again on a new connection.
    unanswered: bool,
    /// The last request went out whole and its answer didn't come in full (`unanswered` or not).
    lost: bool,
    /// Its deadline holds to its end ([`Conn::open_lasting`]), not to its first answer.
    lasting: bool,
}

impl Conn {
    pub fn open(url: &str) -> Result<Conn> {
        let url = Url::parse(url)?;
        let sock = stream::tcp(&url.host, url.port)?;
        let s = if url.https { stream::tls(sock, &url.host)? } else { Stream::Plain(sock) };
        Ok(Conn { s, url, closing: false, last: Instant::now(), answered: 0, unanswered: false, lost: false, lasting: false })
    }

    /// Whether this connection reaches `url`'s server.
    pub fn reaches(&self, url: &str) -> bool {
        Url::parse(url).is_ok_and(|u| u.https == self.url.https && u.host.eq_ignore_ascii_case(&self.url.host) && u.port == self.url.port)
    }

    /// The TLS channel's binding (RFC 5929 `tls-server-end-point`, from the server's
    /// certificate), which an NTLM sign-in over it carries for a server that checks it
    /// (Exchange's Extended Protection); `None` in the clear.
    pub fn channel_binding(&self) -> Option<Vec<u8>> {
        match &self.s {
            Stream::Tls(t) => t.conn.peer_certificates()?.first().map(|c| crate::stream::binding::end_point(c)),
            Stream::TlsWithin(t) => t.conn.peer_certificates()?.first().map(|c| crate::stream::binding::end_point(c)),
            Stream::Plain(_) | Stream::PlainWithin(_) => None,
        }
    }

    /// Whether another request can go on it: not closed, and not idle for so long the server
    /// has probably closed it on its side.
    pub fn usable(&self) -> bool {
        !self.closing && self.last.elapsed() < KEEP_IDLE
    }

    /// [`Conn::usable`], and the server hasn't closed it since the last answer: asked of one kept
    /// a while, before a request that can't be sent twice.
    pub fn still_open(&mut self) -> bool {
        self.usable() && self.s.quiet()
    }

    /// Whether the last request failed on a connection the server had closed, before it was
    /// read: sending it again on a new connection is safe.
    pub fn failed_unanswered(&self) -> bool {
        self.unanswered
    }

    /// Whether the last request went out whole and its answer didn't come in full: the server may
    /// have done what it asked ([`Conn::failed_unanswered`] tells the one case it can't have).
    pub fn answer_lost(&self) -> bool {
        self.lost
    }

    /// Send a request to this server and read its answer.
    pub fn send(&mut self, req: &Request) -> Result<Response> {
        self.send_then(req, || {})
    }

    /// [`Conn::send`], doing `sent` once the request is written whole, before its answer is read
    /// (an NTLM sign-in lets the server's other requests go then: [`crate::ews`]'s gate).
    pub fn send_then(&mut self, req: &Request, sent: impl FnOnce()) -> Result<Response> {
        if self.closing {
            return Err(NetError::Closed("the server closed the connection".into()));
        }
        let url = Url::parse(&req.url)?;
        if !self.reaches(&req.url) {
            return Err(NetError::Protocol("a request for another server".into()));
        }
        // Whatever fails here leaves the connection half-read: the answer that didn't come (a
        // timeout, a reset) would be read as the next request's, and a stale 401 as a refused
        // password. It's dropped rather than reused — assumed closed until a full answer is in.
        self.closing = true;
        self.unanswered = false;
        self.lost = false;
        let mut s = Counted { s: &mut self.s, read: 0 };
        let mut whole = false;
        let answered = write_request(&mut s, req, &url, true).and_then(|()| {
            whole = true;
            sent();
            read_response(&mut s, req.max, req.method == "HEAD")
        });
        let nothing_read = s.read == 0;
        let resp = match answered {
            Ok(resp) => resp,
            Err(e) => {
                self.unanswered = self.answered > 0 && nothing_read && closed_unread(&e);
                self.lost = whole;
                return Err(timed_out(e));
            }
        };
        // One opened to answer soon ([`Conn::open_answering`]) did.
        if !self.lasting {
            self.s.lift_deadline();
        }
        self.answered = self.answered.saturating_add(1);
        self.last = Instant::now();
        self.closing = resp.header("Connection").is_some_and(|c| c.eq_ignore_ascii_case("close"))
            || (resp.header("Content-Length").is_none() && resp.header("Transfer-Encoding").is_none() && resp.status != 204 && resp.status != 304);
        Ok(resp)
    }

    /// Send a request whose answer stays open (notifications sent as they happen), giving the
    /// connection up to it: the answer, its status and headers waited for a slice at a time
    /// ([`Opening::head`]), then its body read as it comes.
    pub fn stream(mut self, req: &Request) -> Result<Opening> {
        if self.closing {
            return Err(NetError::Closed("the server closed the connection".into()));
        }
        let url = Url::parse(&req.url)?;
        if !self.reaches(&req.url) {
            return Err(NetError::Protocol("a request for another server".into()));
        }
        write_request(&mut self.s, req, &url, true).map_err(timed_out)?;
        Ok(Opening::new(self.s))
    }
}

/// A stream that counts the bytes read from it.
struct Counted<'a, S> {
    s: &'a mut S,
    read: usize,
}

impl<S: Read> Read for Counted<'_, S> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.s.read(buf)?;
        self.read = self.read.saturating_add(n);
        Ok(n)
    }
}

impl<S: Write> Write for Counted<'_, S> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.s.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.s.flush()
    }
}

/// Whether an error is how a connection the server already closed fails: a reset, a broken
/// pipe, or the end of the stream. A timeout isn't: the server may be working on the request.
fn closed_unread(e: &NetError) -> bool {
    use std::io::ErrorKind as K;
    match e {
        NetError::Io(e) => matches!(e.kind(), K::BrokenPipe | K::ConnectionReset | K::ConnectionAborted | K::UnexpectedEof | K::NotConnected),
        NetError::Closed(_) => true,
        _ => false,
    }
}

/// A read that timed out says so ("Resource temporarily unavailable (os error 11)" didn't).
fn timed_out(e: NetError) -> NetError {
    match e {
        NetError::Io(io) if matches!(io.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => NetError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("the server didn't answer within {} s", stream::IO_TIMEOUT.as_secs()),
        )),
        e => e,
    }
}

fn write_request<S: Write>(s: &mut S, req: &Request, url: &Url, keep: bool) -> Result<()> {
    let length = (!req.body.is_empty() || req.method == "POST").then(|| u64::try_from(req.body.len()).unwrap_or(u64::MAX));
    let head = request_head(req, url, keep, length)?;
    s.write_all(head.as_bytes())?;
    s.write_all(&req.body)?;
    s.flush()?;
    Ok(())
}

/// The request's head, its blank line included, saying `length` as its body's when given.
///
/// It's built in a buffer wiped when dropped (an `Authorization` header is in it); a string
/// grown by `push_str` leaves its old copies behind, so it starts with room for the whole head.
fn request_head(req: &Request, url: &Url, keep: bool, length: Option<u64>) -> Result<Zeroizing<String>> {
    let host = if url.port == default_port(url.https) { url.host.clone() } else { format!("{}:{}", url.host, url.port) };
    let room = req
        .headers
        .iter()
        .fold(512 + req.method.len() + url.path.len() + host.len(), |n, (k, v)| n.saturating_add(k.len()).saturating_add(v.len()).saturating_add(4));
    let mut head = Zeroizing::new(String::with_capacity(room));
    head.push_str(&format!("{} {} HTTP/1.1\r\nHost: {host}\r\nConnection: {}\r\n", req.method, url.path, if keep { "keep-alive" } else { "close" }));
    // Quatrelle's own name, unless the request gives another (an account's own User-Agent).
    if !req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("User-Agent")) {
        head.push_str(&format!("User-Agent: Quatrelle/{}\r\n", env!("CARGO_PKG_VERSION")));
    }
    if !req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("Accept")) {
        head.push_str("Accept: */*\r\n");
    }
    for (k, v) in &req.headers {
        if k.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
            return Err(NetError::Protocol("bad request header".into()));
        }
        head.push_str(k);
        head.push_str(": ");
        head.push_str(v);
        head.push_str("\r\n");
    }
    if let Some(length) = length {
        head.push_str(&format!("Content-Length: {length}\r\n"));
    }
    head.push_str("\r\n");
    Ok(head)
}

/// The status, headers and whatever of the body came with them.
#[allow(clippy::type_complexity)]
fn read_head<S: Read>(s: &mut S) -> Result<(u16, Vec<(String, String)>, Vec<u8>)> {
    let mut buf: Vec<u8> = Vec::with_capacity(8 << 10);
    let mut tmp = [0u8; 16 << 10];
    loop {
        if let Some(head) = parsed_head(&mut buf)? {
            return Ok(head);
        }
        let n = s.read(&mut tmp)?;
        if n == 0 {
            return Err(NetError::Closed("the server closed the connection before answering".into()));
        }
        buf.extend_from_slice(tmp.get(..n).unwrap_or_default());
    }
}

/// The status, headers and the rest of `buf`, once `buf` holds a whole head; `None` while it
/// doesn't.
#[allow(clippy::type_complexity)]
fn parsed_head(buf: &mut Vec<u8>) -> Result<Option<(u16, Vec<(String, String)>, Vec<u8>)>> {
    // Empty lines before the status line are skipped (RFC 9112 §2.2): the end of an earlier
    // answer's chunked body, left on a kept connection, read as "bad status line" here.
    let blank = buf.iter().take_while(|b| matches!(b, b'\r' | b'\n')).count();
    if blank > 0 {
        buf.drain(..blank);
    }
    let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
        if buf.len() > MAX_HEAD {
            return Err(NetError::Protocol("response headers too long".into()));
        }
        return Ok(None);
    };
    let head = String::from_utf8_lossy(buf.get(..head_end).unwrap_or_default()).to_string();
    let mut rest: Vec<u8> = buf.get(head_end + 4..).map(<[u8]>::to_vec).unwrap_or_default();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    let status: u16 = parts
        .next()
        .and_then(|c| c.parse().ok())
        .filter(|c| (100..600).contains(c))
        .ok_or_else(|| NetError::Protocol(format!("bad status line: {}", status_line.chars().take(60).collect::<String>())))?;
    if !version.starts_with("HTTP/1.") {
        return Err(NetError::Protocol(format!("not HTTP/1.x: {version}")));
    }
    let headers: Vec<(String, String)> =
        lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).take(200).collect();
    buf.clear();
    Ok(Some((status, headers, std::mem::take(&mut rest))))
}

/// How an answer longer than the most a request reads begins: one too long to be what was
/// asked for (a hostile server's, or one that went wrong), whole as far as it was read.
const TOO_BIG: &str = "the response is larger than";

/// Whether `e` is an answer longer than its request reads ([`TOO_BIG`]).
pub(crate) fn is_too_big(e: &NetError) -> bool {
    matches!(e, NetError::Protocol(m) if m.starts_with(TOO_BIG))
}

fn read_response<S: Read>(s: &mut S, max: usize, head_only: bool) -> Result<Response> {
    let mut tmp = [0u8; 16 << 10];
    let (status, headers, mut rest) = read_head(s)?;
    let head_at = Some(Instant::now());
    let resp = |body| Response { status, headers: headers.clone(), body, head_at, url: None };
    let get = |n: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, v)| v.to_ascii_lowercase());
    if head_only || status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(resp(Vec::new()));
    }
    let too_big = || NetError::Protocol(format!("{TOO_BIG} {} KB", max / 1024));
    let mut fill = |rest: &mut Vec<u8>, want: usize| -> Result<bool> {
        while rest.len() < want {
            let n = s.read(&mut tmp)?;
            if n == 0 {
                return Ok(false);
            }
            rest.extend_from_slice(tmp.get(..n).unwrap_or_default());
            if rest.len() > max.saturating_add(MAX_HEAD) {
                return Err(too_big());
            }
        }
        Ok(true)
    };
    if get("transfer-encoding").is_some_and(|t| t.contains("chunked")) {
        let mut body = Vec::new();
        let mut pos = 0usize;
        loop {
            // A size line.
            let line_end = loop {
                if let Some(p) = rest.get(pos..).and_then(|r| r.windows(2).position(|w| w == b"\r\n")) {
                    break pos + p;
                }
                if rest.len() - pos > 1024 {
                    return Err(NetError::Protocol("bad chunk size line".into()));
                }
                rest.drain(..pos.min(rest.len()));
                pos = 0;
                let want = rest.len() + 1;
                if !fill(&mut rest, want)? {
                    return Err(NetError::Closed("the response ended early".into()));
                }
            };
            let size_text = String::from_utf8_lossy(rest.get(pos..line_end).unwrap_or_default()).to_string();
            let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| NetError::Protocol("bad chunk size".into()))?;
            pos = line_end + 2;
            if size == 0 {
                // The trailer: header lines (ignored), then an empty line, which belongs to this
                // answer — left unread on a kept connection, it began the next one.
                for _ in 0..64 {
                    let end = loop {
                        if let Some(p) = rest.get(pos..).and_then(|r| r.windows(2).position(|w| w == b"\r\n")) {
                            break Some(pos + p);
                        }
                        if rest.len() - pos > MAX_HEAD {
                            return Err(NetError::Protocol("bad chunked trailer".into()));
                        }
                        rest.drain(..pos.min(rest.len()));
                        pos = 0;
                        let want = rest.len() + 1;
                        if !fill(&mut rest, want)? {
                            break None;
                        }
                    };
                    let Some(end) = end else { break };
                    let empty = end == pos;
                    pos = end + 2;
                    if empty {
                        break;
                    }
                }
                return Ok(resp(body));
            }
            if body.len().saturating_add(size) > max {
                return Err(too_big());
            }
            // The buffer is moved only when a read follows: what was used is cut off then, not
            // for each chunk (a server's one-byte chunks moved all the rest each time).
            if rest.len() < pos.saturating_add(size).saturating_add(2) {
                rest.drain(..pos.min(rest.len()));
                pos = 0;
            }
            let want = pos.saturating_add(size).saturating_add(2);
            if !fill(&mut rest, want)? {
                return Err(NetError::Closed("the response ended early".into()));
            }
            body.extend_from_slice(rest.get(pos..pos + size).unwrap_or_default());
            pos += size + 2;
        }
    }
    if let Some(len) = get("content-length") {
        let len: usize = len.trim().parse().map_err(|_| NetError::Protocol("bad Content-Length".into()))?;
        if len > max {
            return Err(too_big());
        }
        if !fill(&mut rest, len)? {
            return Err(NetError::Closed("the response ended early".into()));
        }
        rest.truncate(len);
        return Ok(resp(rest));
    }
    // No length: the body runs to the end of the connection.
    fill(&mut rest, usize::MAX)?;
    if rest.len() > max {
        return Err(too_big());
    }
    Ok(resp(rest))
}

/// `application/x-www-form-urlencoded` (for OAuth token requests), in a buffer wiped when dropped
/// (a refresh token or a password may be in it). It's sized for the worst case first, so it never
/// grows, and no earlier copy of it is left behind.
pub fn form(pairs: &[(&str, &str)]) -> Zeroizing<Vec<u8>> {
    let room = pairs.iter().fold(0usize, |n, (k, v)| n.saturating_add(k.len().saturating_add(v.len()).saturating_mul(3)).saturating_add(2));
    let mut out = Zeroizing::new(Vec::with_capacity(room));
    for (i, (k, v)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push(b'&');
        }
        pct_into(&mut out, k);
        out.push(b'=');
        pct_into(&mut out, v);
    }
    out
}

/// Percent-encode everything but the unreserved characters (RFC 3986 §2.3).
pub fn pct(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len().saturating_mul(3));
    pct_into(&mut out, s);
    String::from_utf8(out).unwrap_or_default()
}

/// [`pct`], appended to `out` byte by byte (no intermediate copy).
fn pct_into(out: &mut Vec<u8>, s: &str) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b);
        } else {
            let digit = |n: u8| HEX.get(usize::from(n)).copied().unwrap_or(b'0');
            out.extend_from_slice(&[b'%', digit(b >> 4), digit(b & 15)]);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
