// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! What Webex allows someone's own account, before a chat is built on it (`quatrelle-cli webex
//! check`): the permissions its sign-in gets, the spaces and how they're listed, a space's
//! messages, members and files, and the limits met.
//!
//! It says counts, yes or no, HTTP statuses, durations, the hosts of files and photos, and names
//! Webex or HTML give to things (a permission, a tag, a header): never a name, an address, a
//! title, a text, an id or a link. It only reads; asked to ([`ChatCheck::write`]), it then posts,
//! changes and deletes two messages of its own in the one space it was given.
//!
//! Sixty requests at most, one at a time. A 429 ends it: nothing more is asked, but to take back
//! what it posted, once the time Webex asks for has passed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::client::{CallError, Client, SignIn, valid_id};
use crate::http::Url;
use crate::oauth::Lifetimes;
use crate::teams::check::ByName;
use crate::teams::graph::ms_of;

/// A space's messages, members, files and photos.
mod messages;
/// The sign-in, its tokens held in memory alone.
mod sign_in;
/// The spaces listed, and the one read.
mod spaces;
/// The names said of a message's HTML.
mod tags;
/// The messages of the check's own, posted, changed and deleted.
mod trial;

pub use sign_in::{Held, Refusal, SignInFailure, SignedIn, sign_in};
pub use spaces::{SpaceAsked, space_asked};
#[doc(hidden)]
pub use tags::tags_of;

/// The most requests in all: this many here, and the sign-in's own.
pub const REQUESTS: u32 = 60;
/// The longest wait after a 429, in seconds, to take back what was posted.
const LONGEST_WAIT: u64 = 120;

/// What the sign-in got.
#[derive(Clone, Debug, Default)]
pub struct Grant {
    /// The permissions asked for.
    pub asked: Vec<&'static str>,
    /// Those Webex says it gave, as it says them (empty: it doesn't).
    pub given: String,
    pub lasts: Lifetimes,
}

/// What the check looks at.
pub struct ChatCheck {
    pub grant: Grant,
    /// The space to read, and the only one written in; none: one of the most recently active.
    pub space: Option<SpaceAsked>,
    /// Post, change and delete two messages in [`ChatCheck::space`].
    pub write: bool,
    /// How to wait: `std::thread::sleep`, or something shorter in tests.
    pub sleep: fn(Duration),
    /// Raised when the person stops the check: nothing more is posted, and what was is taken back.
    pub stop: Arc<AtomicBool>,
}

/// What the person needs to look at in Webex afterwards: said to them alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// The spaces whose messages were read: their places among the spaces, the most recently active
    /// first (from 1; `None`: not among those listed).
    pub read: Vec<Option<usize>>,
}

struct Check<'a, S> {
    client: &'a mut Client<S>,
    asked: &'a ChatCheck,
    say: &'a mut dyn FnMut(&str),
    /// Why nothing more is asked.
    over: Option<CallError>,
    /// The signed-in person's id and organisation.
    me: Option<String>,
    organisation: Option<String>,
    checked: Checked,
}

/// Run the check, saying what it finds one line at a time. Refusals are said and it goes on.
pub fn run_chat_check<S: SignIn>(client: &mut Client<S>, asked: &ChatCheck, say: &mut dyn FnMut(&str)) -> Checked {
    let start = Instant::now();
    let mut ck = Check { client, asked, say, over: None, me: None, organisation: None, checked: Checked::default() };
    ck.sign_in();
    ck.me();
    ck.read();
    ck.in_all(start);
    ck.checked
}

impl<S: SignIn> Check<'_, S> {
    fn say(&mut self, line: impl AsRef<str>) {
        (self.say)(line.as_ref());
    }

    /// Ask Webex, unless it is over: a sign-in gone, too many requests, or as many as allowed.
    fn ask<T>(&mut self, ask: impl FnOnce(&mut Client<S>) -> Result<T, CallError>) -> Result<T, CallError> {
        if let Some(over) = &self.over {
            return Err(over.clone());
        }
        let r = ask(self.client);
        if let Err(e @ (CallError::SignIn | CallError::Limited(_) | CallError::Spent)) = &r {
            self.over = Some(e.clone());
        }
        r
    }

    fn stopped(&self) -> bool {
        self.asked.stop.load(Ordering::SeqCst)
    }

    /// Whether more may be asked: neither the person nor Webex said to stop.
    fn goes_on(&self) -> bool {
        !self.stopped() && self.over.is_none()
    }

    /// The permissions, and how long the tokens last.
    fn sign_in(&mut self) {
        let Grant { asked, given, lasts } = &self.asked.grant;
        let given: Vec<&str> = given.split_whitespace().take(200).collect();
        let named = |yes: bool| {
            let names: Vec<&str> = asked.iter().copied().filter(|p| given.contains(p) == yes).collect();
            if names.is_empty() { "none".to_string() } else { names.join(", ") }
        };
        let besides = given.iter().filter(|p| !asked.contains(p)).count();
        let lines = if given.is_empty() {
            vec!["permissions granted: not said by Webex (what follows shows which work)".to_string()]
        } else {
            vec![
                format!("permissions granted: {}", named(true)),
                format!("permissions not granted: {}", named(false)),
                format!("permissions granted besides those asked for: {besides} (full access, spark:all: {})", yes(given.contains(&"spark:all"))),
            ]
        };
        let long = |s: Option<u64>| s.map_or("not said".to_string(), |s| format!("{s} s (about {} days)", s.saturating_add(43_200) / 86_400));
        let tokens = format!("the token is announced for: {}; its renewal for: {}", long(lasts.access), long(lasts.refresh));
        self.say("sign-in: yes");
        for line in lines {
            self.say(line);
        }
        self.say(tokens);
    }

    /// Who is signed in: only their organisation is of use here, to tell the others'.
    fn me(&mut self) {
        let line = match self.ask(|c| c.get("people/me")) {
            Err(e) => format!("the person signed in: no ({})", why(&e)),
            Ok(a) => {
                self.me = id_at(&a.body, "id");
                self.organisation = text_at(&a.body, "orgId").map(str::to_string);
                let photo = text_at(&a.body, "avatar").map_or("no".into(), |p| format!("yes, on {}", host_of(p)));
                format!("the person signed in: yes, in {} (organisation {}, photo {photo})", ms(a.took), yes(self.organisation.is_some()))
            }
        };
        self.say(line);
    }

    /// Everything read, then what is written, if asked.
    fn read(&mut self) {
        let listed = self.spaces();
        let Some(space) = self.space(&listed) else { return };
        let mut tally = messages::Tally::default();
        if let Some(read) = self.messages(&space, &listed, &mut tally).filter(|_| self.goes_on()) {
            let members = self.members(&read.space);
            self.files(&tally);
            self.photos(&members);
            self.last_activity(&read, &listed);
        }
        if let (true, spaces::Space::Given(id, _)) = (self.asked.write && self.goes_on(), &space) {
            self.trial(id);
        }
    }

    /// The limits met, and what the check cost.
    fn in_all(&mut self, start: Instant) {
        let seen = self.client.seen().clone();
        let headers: Vec<String> =
            seen.headers.iter().map(|(name, value)| format!("{name} {}", value.map_or("(not a number)".to_string(), |v| v.to_string()))).collect();
        self.say(format!("headers about a limit: {}", if headers.is_empty() { "none".to_string() } else { headers.join(", ") }));
        let over = match &self.over {
            Some(CallError::Limited(Some(s))) => Some(format!("Webex asks to wait {s} s (HTTP 429, Retry-After)")),
            Some(CallError::Limited(None)) => Some("Webex asks to wait (HTTP 429, no Retry-After)".into()),
            Some(CallError::SignIn) => Some("Webex refused the token (HTTP 401)".into()),
            Some(_) => Some("as many requests as the check allows itself were made".into()),
            None if self.stopped() => Some("by you".into()),
            None => None,
        };
        if let Some(over) = over {
            self.say(format!("stopped: {over}; what isn't said above was not tried"));
        }
        let requests = seen.requests.saturating_add(1);
        self.say(format!(
            "in all: requests {requests} of {REQUESTS} at most (the sign-in's own included), HTTP 429 {}, in {} s",
            seen.limited,
            start.elapsed().as_secs()
        ));
    }
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn ms(d: Duration) -> String {
    format!("{} ms", d.as_millis())
}

/// Why something couldn't be read, in the check's own words.
fn why(e: &CallError) -> String {
    match e {
        CallError::SignIn => "HTTP 401".into(),
        CallError::Limited(_) => "HTTP 429".into(),
        CallError::Status(s) => format!("HTTP {s}"),
        CallError::TooBig => "an answer over 4 MB, not read".into(),
        CallError::Unreadable => "an answer that can't be read".into(),
        CallError::Elsewhere => "an address outside Webex's API, not asked".into(),
        CallError::Spent => "no request left".into(),
        CallError::Unconfirmed | CallError::NoAnswer => "no answer".into(),
    }
}

fn text_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|t| !t.is_empty())
}

/// An id of an answer, fit for an address.
fn id_at(v: &Value, key: &str) -> Option<String> {
    text_at(v, key).filter(|id| valid_id(id)).map(str::to_string)
}

fn time_at(v: &Value, key: &str) -> Option<i64> {
    text_at(v, key).and_then(ms_of)
}

/// Whether a list is there and holds something.
fn some_at(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

/// The host an address is on, as it's said: a plain name, never an address of a computer nor what
/// isn't a host's name.
fn host_of(address: &str) -> String {
    let Ok(u) = Url::parse(address) else { return "an address that can't be read".into() };
    if u.host.parse::<std::net::IpAddr>().is_ok() {
        return "a numbered address".into();
    }
    let plain = u.host.len() <= 100 && u.host.contains('.') && u.host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    if plain { u.host } else { "an address that can't be read".into() }
}

/// Counts by name, or `none`.
fn counted(names: &ByName) -> String {
    let said = names.said();
    if said.is_empty() { "none".into() } else { said }
}

#[cfg(test)]
mod tests;
