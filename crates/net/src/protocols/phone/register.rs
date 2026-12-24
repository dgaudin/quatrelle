// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A telephone's registration (RFC 3261, section 10), with neither network nor clock: it is given
//! the bytes that came and the time (counted from any moment), and gives the bytes to send and what
//! it found. Registered, it listens a while to what the server sends, then takes the registration
//! back, whatever happened: refused by nobody, no answer, too much said, or the person stopping.
//!
//! It never answers a call and never makes one. What a request asks is answered `200` for `OPTIONS`
//! and the message waiting light, `486` for a call (the real line rings elsewhere), `603` for a
//! transfer, and that it isn't done for the rest.
//!
//! The server was recognised before anything of this is sent; what it says is still bounded: the
//! messages in all, the challenges, the time of an answer and of everything. An answer that isn't to
//! the request waiting for one (its branch, `Call-ID` and `CSeq`) is left alone. A challenge is
//! answered on this connection, for the address asked for and the first realm named; a redirection is
//! said, never followed.

use std::time::Duration;

use quatrelle_shield::Sealed;

use super::assumed;
use super::digest::{self, Unanswerable};
use super::sip::{Message, Reader, Start, address, elements, param};

/// The most messages taken of a connection; and those taken before the registration is taken back, which
/// needs a few.
pub const MESSAGES_MAX: usize = 50;
const MESSAGES_BEFORE_LEAVING: usize = 40;
/// The most challenges in all; the last is kept for taking the registration back.
pub const CHALLENGES_MAX: usize = 5;
/// How long an answer is waited for; when leaving; and when the person stopped the check.
const ANSWER: Duration = Duration::from_secs(20);
const ANSWER_LEAVING: Duration = Duration::from_secs(8);
const ANSWER_STOPPING: Duration = Duration::from_secs(3);
/// How long everything may take before the registration is taken back.
const TOTAL: Duration = Duration::from_secs(90);

/// Who registers, and where.
pub struct Phone {
    /// The server as the address of a request has it (an IPv6 address in its brackets).
    pub host: String,
    pub line: String,
    pub user: String,
    pub password: Sealed,
    /// The MAC address, twelve hexadecimal digits.
    pub device: Option<String>,
}

/// What was found, in the order it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The server asked who it is.
    Challenged { qop: bool },
    /// Registered, for this many seconds if it said; whether it says it has this very telephone.
    Registered { secs: Option<u32>, ours: bool, took: Duration },
    /// Refused for good.
    Refused(Refusal),
    /// The password's answer was refused.
    Password(Refusal),
    /// The challenge can't be answered.
    Unanswerable(Unanswerable),
    /// Another realm than the first was named.
    Realm,
    /// Too many challenges.
    Challenges,
    /// Asked again with this many seconds, as the server wanted.
    Longer(u32),
    /// Sent elsewhere, which isn't followed.
    Elsewhere(u16),
    /// No answer in time.
    Silent,
    /// The server closed the connection.
    Closed,
    /// What it sent can't be read.
    Unreadable,
    /// As many messages as are taken.
    Enough,
    /// The server asked something.
    Asked(Request),
    /// The registration was taken back, or whatever may have been made of it.
    Left,
    /// The server refused to take it back: it ends by itself. (When it isn't known,
    /// [`Registration::held`].)
    NotLeft,
}

/// What the server asked of the telephone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Options,
    MessageWaiting,
    Call,
    Transfer,
    Other,
}

/// A refusal, in the server's own words: not fit to be shown before they are cleaned.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refusal {
    pub status: u16,
    pub reason: String,
    /// The number and text of each `Warning`, without who says it.
    pub warnings: Vec<(String, String)>,
}

/// The request waiting for its answer.
struct Waiting {
    cseq: u32,
    branch: String,
    until: Duration,
    /// The nonce answered in it.
    answered: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Registering,
    /// Registered, listening until then.
    Listening(Duration),
    Leaving,
    Over,
}

/// The registration.
pub struct Registration {
    phone: Phone,
    fresh: Box<dyn FnMut() -> String + Send>,
    /// This end of the connection, as an address has it; the contact stays the first one's.
    via: String,
    contact: String,
    call_id: String,
    tag: String,
    cseq: u32,
    expires: u32,
    began: Duration,
    step: Step,
    waiting: Option<Waiting>,
    /// A registration may be there: one was given, or a request for one, with its password, had no
    /// clear answer.
    held: bool,
    stopping: bool,
    longer: bool,
    realm: Option<String>,
    challenges: usize,
    messages: usize,
    reader: Reader,
    out: Vec<u8>,
    found: Vec<Found>,
}

impl Registration {
    /// The registration of `phone` over a connection whose own end is `local` (`192.0.2.7:49152`),
    /// begun at `now`. `fresh` gives a new random word, of letters and digits, at each call.
    pub fn new(phone: Phone, local: &str, now: Duration, mut fresh: Box<dyn FnMut() -> String + Send>) -> Registration {
        let (call_id, tag) = (fresh(), fresh());
        let mut contact = format!("<{}>", assumed::contact(&phone.line, local));
        if let Some(mac) = &phone.device {
            contact.push_str(&format!(";{}", assumed::instance(mac)));
        }
        let mut r = Registration {
            phone,
            fresh,
            via: local.to_string(),
            contact,
            call_id,
            tag,
            cseq: 0,
            expires: assumed::EXPIRES,
            began: now,
            step: Step::Registering,
            waiting: None,
            held: false,
            stopping: false,
            longer: false,
            realm: None,
            challenges: 0,
            messages: 0,
            reader: Reader::default(),
            out: Vec::new(),
            found: Vec::new(),
        };
        r.send(None, now);
        r
    }

    /// What is to be sent now.
    pub fn outgoing(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    /// What was found since last asked.
    pub fn found(&mut self) -> Vec<Found> {
        std::mem::take(&mut self.found)
    }

    /// Whether nothing more is to be sent or waited for on this connection.
    pub fn over(&self) -> bool {
        self.step == Step::Over
    }

    /// Whether there is something left to send ([`Registration::outgoing`]).
    pub fn speaks(&self) -> bool {
        !self.out.is_empty()
    }

    /// Whether a registration may be there. When the connection ended so, another one may take it
    /// back ([`Registration::again`]).
    pub fn held(&self) -> bool {
        self.held
    }

    /// Bytes came.
    pub fn receive(&mut self, bytes: &[u8], now: Duration) {
        if self.over() {
            return;
        }
        self.reader.push(bytes);
        while !self.over() {
            match self.reader.next() {
                Ok(None) => return,
                Ok(Some(m)) => self.message(&m, now),
                Err(_) => {
                    self.found.push(Found::Unreadable);
                    self.step = Step::Over;
                }
            }
        }
    }

    /// Time passed.
    pub fn tick(&mut self, now: Duration) {
        match self.step {
            Step::Over => {}
            Step::Listening(until) if now >= until => self.leave(now),
            Step::Listening(_) => {}
            Step::Registering | Step::Leaving => {
                let late = self.waiting.as_ref().is_none_or(|w| now >= w.until);
                if self.step == Step::Leaving {
                    if late {
                        self.step = Step::Over;
                    }
                } else if late || now.saturating_sub(self.began) >= TOTAL {
                    if !self.stopping {
                        self.found.push(Found::Silent);
                    }
                    // It may have been heard all the same.
                    self.leave(now);
                }
            }
        }
    }

    /// The server closed the connection, or it was lost.
    pub fn closed(&mut self) {
        if !self.over() {
            self.found.push(Found::Closed);
            self.step = Step::Over;
        }
    }

    /// The person stops the check: what was registered is taken back first.
    pub fn stop(&mut self, now: Duration) {
        if self.stopping {
            return;
        }
        self.stopping = true;
        match self.step {
            Step::Listening(_) => self.leave(now),
            // The answer on its way first: two registrations at once aren't allowed (RFC 3261, 10.2).
            Step::Registering => {
                if let Some(w) = &mut self.waiting {
                    w.until = w.until.min(now.saturating_add(ANSWER_STOPPING));
                }
            }
            Step::Leaving | Step::Over => {}
        }
    }

    /// Take back, over a new connection whose own end is `local`, the registration that was lost
    /// with the one before. The contact is the first one's: that is what names it. What the first
    /// connection was ended by isn't counted against this one: messages are counted anew, and one
    /// challenge at least can be answered.
    pub fn again(&mut self, local: &str, now: Duration) {
        self.via = local.to_string();
        self.reader = Reader::default();
        self.out.clear();
        self.messages = 0;
        self.challenges = self.challenges.min(CHALLENGES_MAX - 1);
        self.leave(now);
    }

    fn leave(&mut self, now: Duration) {
        self.step = Step::Leaving;
        self.expires = 0;
        self.send(None, now);
    }

    /// Send the registration, or its end, with the answer to a challenge if there is one.
    fn send(&mut self, challenge: Option<&digest::Challenge>, now: Duration) {
        self.cseq = self.cseq.saturating_add(1);
        let branch = format!("z9hG4bK{}", (self.fresh)());
        let uri = assumed::registrar(&self.phone.host);
        let line = assumed::line(&self.phone.line, &self.phone.host);
        let mut m = Message::request("REGISTER", &uri)
            .with("Via", format!("SIP/2.0/TLS {};branch={branch}", self.via))
            .with("Max-Forwards", "70")
            .with("From", format!("<{line}>;tag={}", self.tag))
            .with("To", format!("<{line}>"))
            .with("Call-ID", self.call_id.clone())
            .with("CSeq", format!("{} REGISTER", self.cseq))
            .with("Contact", self.contact.clone())
            .with("Expires", self.expires.to_string())
            .with("Allow", ALLOW)
            .with("User-Agent", concat!("Quatrelle/", env!("CARGO_PKG_VERSION")));
        if let Some(c) = challenge {
            let cnonce = (self.fresh)();
            m = m.with("Authorization", digest::answer(c, &self.phone.user, &self.phone.password, "REGISTER", &uri, &cnonce));
        }
        self.out.extend(m.write());
        // Without the password, CUCM registers nobody.
        self.held |= challenge.is_some();
        let wait = match self.step {
            Step::Leaving => ANSWER_LEAVING,
            _ => ANSWER,
        };
        self.waiting = Some(Waiting { cseq: self.cseq, branch, until: now.saturating_add(wait), answered: challenge.map(|c| c.nonce.clone()) });
    }

    fn message(&mut self, m: &Message, now: Duration) {
        self.messages = self.messages.saturating_add(1);
        match &m.start {
            Start::Request { method, .. } => self.request(m, method),
            Start::Response { status, reason } => {
                if self.is_ours(m) {
                    self.answer(m, *status, reason, now);
                }
            }
        }
        if self.over() {
            return;
        }
        if self.messages >= MESSAGES_MAX {
            self.found.push(Found::Enough);
            self.step = Step::Over;
        } else if self.messages >= MESSAGES_BEFORE_LEAVING && self.step != Step::Leaving {
            self.found.push(Found::Enough);
            self.leave(now);
        }
    }

    /// Whether an answer is to the request waiting for one.
    fn is_ours(&self, m: &Message) -> bool {
        self.waiting.as_ref().is_some_and(|w| {
            m.branch() == Some(w.branch.as_str()) && m.only("Call-ID") == Some(self.call_id.as_str()) && m.cseq() == Some((w.cseq, "REGISTER"))
        })
    }

    fn answer(&mut self, m: &Message, status: u16, reason: &str, now: Duration) {
        if status < 200 {
            return;
        }
        let Some(asked) = self.waiting.take() else { return };
        let leaving = self.step == Step::Leaving;
        // A clear answer: there is a registration, or there is none but the one being taken back.
        self.held = status < 300 || (leaving && self.held);
        match status {
            200..=299 if leaving => {
                self.held = false;
                self.found.push(Found::Left);
                self.step = Step::Over;
            }
            200..=299 => self.registered(m, now),
            // Stopped before it was registered: nothing to take back.
            401 if self.stopping && !leaving => self.step = Step::Over,
            401 => self.challenged(m, &asked, now),
            423 if !leaving && !self.stopping && !self.longer => {
                self.longer = true;
                let least = m.only("Min-Expires").and_then(|v| v.parse::<u32>().ok());
                match least.filter(|s| *s > self.expires && *s <= assumed::EXPIRES_MAX) {
                    Some(secs) => {
                        self.expires = secs;
                        self.found.push(Found::Longer(secs));
                        self.send(None, now);
                    }
                    None => self.give_up(Found::Refused(refusal(m, status, reason))),
                }
            }
            300..=399 => self.give_up(Found::Elsewhere(status)),
            _ => self.give_up(Found::Refused(refusal(m, status, reason))),
        }
    }

    /// Nothing more to try. While leaving, what was found isn't what matters: it couldn't be done.
    fn give_up(&mut self, why: Found) {
        self.found.push(if self.step == Step::Leaving { Found::NotLeft } else { why });
        self.step = Step::Over;
        // On this connection nor on another: the server answered.
        self.held = false;
    }

    fn registered(&mut self, m: &Message, now: Duration) {
        let mine = address(&self.contact);
        let contact = m.all("Contact").flat_map(elements).find(|c| address(c).eq_ignore_ascii_case(mine));
        let secs = contact.and_then(|c| param(c, "expires")).or(m.only("Expires")).and_then(|s| s.parse::<u32>().ok());
        self.found.push(Found::Registered { secs, ours: contact.is_some(), took: now.saturating_sub(self.began) });
        if self.stopping {
            return self.leave(now);
        }
        // Never past half of what was given: nothing is renewed here.
        let half = secs.map_or(assumed::LISTEN, |s| Duration::from_secs(u64::from(s / 2)));
        self.step = Step::Listening(now.saturating_add(assumed::LISTEN.min(half)));
    }

    fn challenged(&mut self, m: &Message, asked: &Waiting, now: Duration) {
        self.challenges = self.challenges.saturating_add(1);
        let most = if self.step == Step::Leaving { CHALLENGES_MAX } else { CHALLENGES_MAX - 1 };
        if self.challenges > most {
            return self.give_up(Found::Challenges);
        }
        let headers: Vec<String> = m.all("WWW-Authenticate").map(str::to_string).collect();
        let c = match digest::read(&headers) {
            Ok(c) => c,
            Err(why) => return self.give_up(Found::Unanswerable(why)),
        };
        // Answered, and not for the age of its nonce: the name or the password.
        if asked.answered.as_ref().is_some_and(|nonce| !c.stale || *nonce == c.nonce) {
            let Start::Response { status, reason } = &m.start else { return };
            return self.give_up(Found::Password(refusal(m, *status, reason)));
        }
        if *self.realm.get_or_insert_with(|| c.realm.clone()) != c.realm {
            return self.give_up(Found::Realm);
        }
        if self.challenges == 1 {
            self.found.push(Found::Challenged { qop: c.qop });
        }
        self.send(Some(&c), now);
    }

    /// A request of the server's: answered, and nothing done of it.
    fn request(&mut self, m: &Message, method: &str) {
        let (status, reason, asked) = match method {
            // The end of a call refused.
            "ACK" => return,
            "OPTIONS" => (200, "OK", Request::Options),
            "NOTIFY"
                if m.only("Event").is_some_and(|e| e.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case(assumed::MESSAGE_WAITING)) =>
            {
                (200, "OK", Request::MessageWaiting)
            }
            // An event nobody asked for (RFC 6665).
            "NOTIFY" => (489, "Bad Event", Request::Other),
            "INVITE" => (assumed::BUSY.0, assumed::BUSY.1, Request::Call),
            "REFER" => (603, "Decline", Request::Transfer),
            "BYE" | "CANCEL" | "INFO" | "MESSAGE" | "PRACK" | "PUBLISH" | "REGISTER" | "SUBSCRIBE" | "UPDATE" => {
                (405, "Method Not Allowed", Request::Other)
            }
            _ => (501, "Not Implemented", Request::Other),
        };
        let (Some(from), Some(to), Some(call), Some(cseq), true) =
            (m.only("From"), m.only("To"), m.only("Call-ID"), m.only("CSeq"), m.branch().is_some())
        else {
            // Nobody to answer.
            return;
        };
        let mut r = Message { start: Start::Response { status, reason: reason.into() }, headers: Vec::new(), body: Vec::new() };
        for via in m.all("Via") {
            r = r.with("Via", via);
        }
        let to = if param(to, "tag").is_some() { to.to_string() } else { format!("{to};tag={}", self.tag) };
        r = r.with("From", from).with("To", to).with("Call-ID", call).with("CSeq", cseq);
        if matches!(status, 200 | 405) {
            r = r.with("Allow", ALLOW);
        }
        if status == 489 {
            r = r.with("Allow-Events", assumed::MESSAGE_WAITING);
        }
        self.out.extend(r.write());
        if !self.found.contains(&Found::Asked(asked)) {
            self.found.push(Found::Asked(asked));
        }
    }
}

/// What is answered otherwise than by saying that it isn't known.
const ALLOW: &str = "INVITE, ACK, OPTIONS, NOTIFY, REFER";

/// The most warnings kept.
const WARNINGS_MAX: usize = 3;

fn refusal(m: &Message, status: u16, reason: &str) -> Refusal {
    // `399 name "text"`: the name is the server's own, left out.
    let warning = |w: &str| {
        let (code, rest) = w.split_once(' ')?;
        let text = rest.split_once('"').and_then(|(_, t)| t.rsplit_once('"')).map(|(t, _)| t)?;
        (code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit())).then(|| (code.to_string(), text.replace('\\', "")))
    };
    let warnings = m.all("Warning").flat_map(elements).filter_map(warning).take(WARNINGS_MAX).collect();
    Refusal { status, reason: reason.to_string(), warnings }
}

#[cfg(test)]
mod tests;
