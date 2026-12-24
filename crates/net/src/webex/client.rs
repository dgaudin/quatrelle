// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What everything that asks Webex shares: the signed request, and a client for listings, messages
//! and files.
//!
//! The client sends the token to Webex's API and nowhere else: an address an answer gives (the
//! next page, a file) is asked only when it is under the API's own, and no redirect is followed.
//! Answers are hostile input: their size is capped before they're read, a listing's pages are
//! counted and never read twice, and an id is checked before it goes into an address. Webex's own
//! words are never in a [`CallError`].

use std::collections::HashSet;
use std::time::{Duration, Instant};

use quatrelle_model::WebexError;
use quatrelle_model::pim::webex::assumed::CONTENTS;
use quatrelle_shield::Zeroizing;
use serde_json::Value;

use crate::NetError;
use crate::http::{self, Request, Response, Url};
use crate::oauth::unpct;

/// The longest answer read: a page of a thousand messages.
const MAX_ANSWER: usize = 4 << 20;
/// The most rows taken from a page: Webex gives a thousand at most.
const MAX_ITEMS: usize = 1000;
/// The longest address asked.
const MAX_ADDRESS: usize = 8 << 10;
/// How long a request may take in all.
const WITHIN: Duration = Duration::from_secs(60);
/// The links read in an answer's `Link` headers.
const MAX_LINKS: usize = 16;
/// The headers that tell of a rate limit, as they're said.
const LIMIT_HEADERS: [&str; 9] = [
    "Retry-After",
    "RateLimit",
    "RateLimit-Policy",
    "RateLimit-Limit",
    "RateLimit-Remaining",
    "RateLimit-Reset",
    "X-RateLimit-Limit",
    "X-RateLimit-Remaining",
    "X-RateLimit-Reset",
];

/// Where the access token of a request comes from.
pub trait SignIn {
    /// The `Authorization` header's value: the token held, or a fresh one.
    fn bearer(&mut self) -> Result<Zeroizing<String>, WebexError>;

    /// Webex refused the token held (401): the next [`SignIn::bearer`] is a fresh one, or says to
    /// sign in again.
    fn refused(&mut self);
}

/// `send` with the access token. A 401 drops the token, and it goes once more with a fresh one; a
/// second 401 means signing in again.
pub(super) fn signed<E: From<WebexError>>(sign_in: &mut dyn SignIn, mut send: impl FnMut(&str) -> Result<Response, E>) -> Result<Response, E> {
    for _ in 0..2 {
        let bearer = sign_in.bearer()?;
        let r = send(&bearer)?;
        if r.status != 401 {
            return Ok(r);
        }
        sign_in.refused();
    }
    Err(WebexError::SignIn.into())
}

/// Why a request to Webex gave nothing. Never with Webex's own words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The sign-in is gone, or its token refused.
    SignIn,
    /// Too many requests: how many seconds to wait, when Webex says.
    Limited(Option<u64>),
    /// Webex answered this status: a refusal, or a redirect (none is followed).
    Status(u16),
    /// The answer is longer than what is read.
    TooBig,
    /// The answer isn't what was asked for.
    Unreadable,
    /// The address isn't one of Webex's API: nothing was sent.
    Elsewhere,
    /// The requests allowed are all made: nothing was sent.
    Spent,
    /// What was sent may have been done: the answer didn't come.
    Unconfirmed,
    /// No answer.
    NoAnswer,
}

impl From<WebexError> for CallError {
    fn from(e: WebexError) -> CallError {
        match e {
            WebexError::SignIn => CallError::SignIn,
            _ => CallError::NoAnswer,
        }
    }
}

impl From<NetError> for CallError {
    fn from(e: NetError) -> CallError {
        match e {
            NetError::Unconfirmed(_) => CallError::Unconfirmed,
            e if http::is_too_big(&e) => CallError::TooBig,
            _ => CallError::NoAnswer,
        }
    }
}

/// What the answers said of Webex's limits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub requests: u32,
    /// Answers that said too many requests (429).
    pub limited: u32,
    /// The headers about a limit, and the last number each held (`None`: not a number).
    pub headers: Vec<(&'static str, Option<u64>)>,
}

impl Seen {
    fn note(&mut self, r: &Response) {
        self.limited = self.limited.saturating_add(u32::from(r.status == 429));
        for name in LIMIT_HEADERS {
            let Some(value) = r.header(name) else { continue };
            let value = number(value);
            match self.headers.iter_mut().find(|(n, _)| *n == name) {
                Some((_, v)) => *v = value,
                None => self.headers.push((name, value)),
            }
        }
    }
}

/// An answer: its headers, its JSON (`null`: it had no body), and how long it took.
#[derive(Clone, Debug)]
pub struct Answer {
    pub headers: Vec<(String, String)>,
    pub body: Value,
    pub took: Duration,
}

/// What Webex says of a file without sending it.
#[derive(Clone, Debug)]
pub struct FileHead {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub took: Duration,
}

/// A page of a listing.
#[derive(Clone, Debug)]
pub struct Page {
    pub items: Vec<Value>,
    pub took: Duration,
}

/// Why a listing's next page isn't asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OddLink {
    /// It isn't the same listing of Webex's API.
    Elsewhere,
    /// It was read already.
    Again,
}

/// A listing read page after page ([`Client::page`]).
pub struct Pages {
    next: Option<String>,
    read: HashSet<String>,
    most: usize,
    /// What Webex gave as the next page and isn't one.
    pub odd: Option<OddLink>,
}

impl Pages {
    /// The listing at `path` of the API (`rooms?max=100`), `most` pages of it at most.
    pub fn new(path: &str, most: usize) -> Pages {
        Pages { next: Some(path.to_string()), read: HashSet::new(), most, odd: None }
    }

    /// Whether Webex has a page more.
    pub fn more(&self) -> bool {
        self.next.is_some()
    }
}

/// A client of Webex's API, one request at a time.
pub struct Client<S> {
    api: String,
    sign_in: S,
    left: Option<u32>,
    seen: Seen,
    /// When Webex last answered, by its own clock.
    pub(super) date: Option<i64>,
    /// How long a request may take in all: [`WITHIN`], or a test's.
    pub(super) within: Duration,
}

impl<S: SignIn> Client<S> {
    /// A client of the API at `api` ([`super::API`], or a test's).
    pub fn new(api: &str, sign_in: S) -> Client<S> {
        Client { api: api.trim_end_matches('/').to_string(), sign_in, left: None, seen: Seen::default(), date: None, within: WITHIN }
    }

    /// This client, making this many requests at most.
    pub fn at_most(mut self, requests: u32) -> Client<S> {
        self.left = Some(requests);
        self
    }

    /// The requests it may still make.
    pub fn left(&self) -> u32 {
        self.left.unwrap_or(u32::MAX)
    }

    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    /// When Webex last answered, by its own clock, in seconds since 1970; none: it didn't say.
    pub fn date(&self) -> Option<i64> {
        self.date
    }

    pub(super) fn sign_in(&self) -> &S {
        &self.sign_in
    }

    /// Whether this address, as a message gives it, is a file's at Webex's API: no other gets the
    /// token.
    pub fn is_file(&self, address: &str) -> bool {
        own_address(&self.api, address).is_some_and(|own| own.starts_with(&format!("{}/{CONTENTS}", self.api)))
    }

    /// `path` of the API, read.
    pub fn get(&mut self, path: &str) -> Result<Answer, CallError> {
        let address = self.at(path);
        self.answer("GET", &address, None)
    }

    /// Something made: never sent twice, so an answer lost is [`CallError::Unconfirmed`].
    pub fn post(&mut self, path: &str, body: &Value) -> Result<Answer, CallError> {
        let address = self.at(path);
        self.answer("POST", &address, Some(body))
    }

    pub fn put(&mut self, path: &str, body: &Value) -> Result<Answer, CallError> {
        let address = self.at(path);
        self.answer("PUT", &address, Some(body))
    }

    pub fn delete(&mut self, path: &str) -> Result<Answer, CallError> {
        let address = self.at(path);
        self.answer("DELETE", &address, None)
    }

    /// The next page of a listing; `None` when there is none, or enough were read. A page that
    /// failed ends the listing.
    pub fn page(&mut self, pages: &mut Pages) -> Option<Result<Page, CallError>> {
        if pages.read.len() >= pages.most {
            return None;
        }
        let next = pages.next.take()?;
        let address = if pages.read.is_empty() { self.at(&next) } else { next };
        let mut answer = match self.answer("GET", &address, None) {
            Ok(answer) => answer,
            Err(e) => return Some(Err(e)),
        };
        let Some(Value::Array(mut items)) = answer.body.get_mut("items").map(Value::take) else { return Some(Err(CallError::Unreadable)) };
        items.truncate(MAX_ITEMS);
        pages.read.insert(own_address(&self.api, &address).unwrap_or(address.clone()));
        match next_link(&answer.headers).map(|link| following(&self.api, &address, &link)) {
            None => {}
            Some(None) => pages.odd = Some(OddLink::Elsewhere),
            Some(Some(next)) if pages.read.contains(&next) => pages.odd = Some(OddLink::Again),
            Some(next) => pages.next = next,
        }
        Some(Ok(Page { items, took: answer.took }))
    }

    /// What Webex says of the file at `address`, as a message gives it, without its bytes.
    pub fn file_head(&mut self, address: &str) -> Result<FileHead, CallError> {
        if !self.is_file(address) {
            return Err(CallError::Elsewhere);
        }
        let start = Instant::now();
        let r = self.send("HEAD", address, None)?;
        Ok(FileHead { status: r.status, headers: r.headers, took: start.elapsed() })
    }

    fn at(&self, path: &str) -> String {
        format!("{}/{path}", self.api)
    }

    fn answer(&mut self, method: &str, address: &str, body: Option<&Value>) -> Result<Answer, CallError> {
        let start = Instant::now();
        let r = self.send(method, address, body)?;
        let took = start.elapsed();
        if !r.ok() {
            return Err(CallError::Status(r.status));
        }
        let body = if r.body.is_empty() { Value::Null } else { serde_json::from_slice(&r.body).map_err(|_| CallError::Unreadable)? };
        Ok(Answer { headers: r.headers, body, took })
    }

    /// One request, on a connection of its own, with the token, and no redirect followed.
    fn send(&mut self, method: &str, address: &str, body: Option<&Value>) -> Result<Response, CallError> {
        let address = own_address(&self.api, address).ok_or(CallError::Elsewhere)?;
        let mut req = match body {
            Some(body) => Request::post(&address, "application/json", body.to_string().into_bytes(), MAX_ANSWER),
            None => Request::get(&address, MAX_ANSWER),
        };
        req.method = method.into();
        let (left, seen, within) = (&mut self.left, &mut self.seen, self.within);
        let r = signed(&mut self.sign_in, |bearer| {
            if let Some(left) = left {
                *left = left.checked_sub(1).ok_or(CallError::Spent)?;
            }
            seen.requests = seen.requests.saturating_add(1);
            let req = req.clone().header("Authorization", bearer);
            // What makes something goes once; the rest can be asked again.
            let r = if method == "POST" { http::send_once_within(&req, within) } else { http::send_within_unfollowed(&req, within) }?;
            seen.note(&r);
            Ok::<_, CallError>(r)
        })?;
        self.date = r.date().or(self.date);
        if r.status == 429 {
            return Err(CallError::Limited(r.header("Retry-After").and_then(number)));
        }
        Ok(r)
    }
}

/// A header's number.
fn number(value: &str) -> Option<u64> {
    let value = value.trim();
    (value.len() <= 10 && value.bytes().all(|b| b.is_ascii_digit())).then(|| value.parse().ok()).flatten()
}

/// Whether an id may go into an address: an answer's, or one a person gave.
pub fn valid_id(id: &str) -> bool {
    quatrelle_model::ical::valid_webex_id(id)
}

/// `address`, when it is one of the API's at `api`: the same scheme, host and port, under its
/// path, and nothing in it that could mean another place to a server.
fn own_address(api: &str, address: &str) -> Option<String> {
    if address.len() > MAX_ADDRESS || address.contains('\\') || !address.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let (own, u) = (Url::parse(api).ok()?, Url::parse(address).ok()?);
    let same = u.https == own.https && u.host == own.host && u.port == own.port;
    let under = u.path.split('?').next()?.strip_prefix(own.path.trim_end_matches('/'))?.strip_prefix('/')?;
    let plain = under.split('/').all(|step| {
        let step = unpct(step);
        !matches!(step.as_str(), "" | "." | "..") && !step.contains(['/', '\\'])
    });
    (same && plain).then(|| format!("{}{}", u.origin(), u.path))
}

/// The page after the one at `address`, by the link its answer gave: the same listing of the API,
/// or none.
fn following(api: &str, address: &str, link: &str) -> Option<String> {
    let at = Url::parse(address).ok()?;
    let next = at.join(link).ok()?;
    let listing = |u: &Url| u.path.split('?').next().map(str::to_string);
    // The link's own text is checked too: joined, it may have been tidied.
    let own = own_address(api, &format!("{}{}", next.origin(), next.path)).filter(|_| link.bytes().all(|b| b.is_ascii_graphic()))?;
    (listing(&at) == listing(&next)).then_some(own)
}

/// The `rel="next"` link of an answer's `Link` headers (RFC 8288): `<address>; rel="next"`, one
/// among others.
fn next_link(headers: &[(String, String)]) -> Option<String> {
    let mut read = 0;
    for (_, value) in headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("Link")) {
        let mut rest = value.as_str();
        while let Some((_, after)) = rest.split_once('<') {
            read += 1;
            let (address, after) = after.split_once('>').filter(|_| read <= MAX_LINKS)?;
            let (params, others) = link_params(after);
            if params.iter().any(|(name, value)| name.eq_ignore_ascii_case("rel") && value.split_whitespace().any(|r| r.eq_ignore_ascii_case("next")))
            {
                return Some(address.trim().to_string()).filter(|a| !a.is_empty());
            }
            rest = others;
        }
    }
    None
}

/// The parameters of a link (`; rel="next"; title="a, b"`), and what follows its comma.
fn link_params(text: &str) -> (Vec<(String, String)>, &str) {
    let mut quoted = false;
    let end = text
        .find(|c| {
            quoted ^= c == '"';
            c == ',' && !quoted
        })
        .unwrap_or(text.len());
    let (own, others) = text.split_at(end);
    let mut params = vec![String::new()];
    let mut quoted = false;
    for c in own.chars() {
        quoted ^= c == '"';
        match params.last_mut() {
            Some(p) if c != ';' || quoted => p.push(c),
            _ => params.push(String::new()),
        }
    }
    // A quote never closed: nothing of it can be trusted to be a parameter.
    if quoted {
        params.clear();
    }
    let read = params.iter().filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').to_string())).collect();
    (read, others)
}

/// The next page's address, of a listing at `address` of the API, by an answer's `Link` header, as
/// hostile text. For the fuzz target.
#[doc(hidden)]
pub fn next_page_of(api: &str, address: &str, link: &str) -> Option<String> {
    following(api, address, &next_link(&[("Link".into(), link.into())])?)
}

#[cfg(test)]
mod tests;
