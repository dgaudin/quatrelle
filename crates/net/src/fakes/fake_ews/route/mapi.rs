// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The fake EWS server's MAPI over HTTP ([MS-OXCMAPIHTTP]), as far as a message sent for later
//! goes through it: `POST /mapi/emsmdb/` on the same port, with the same sign-in and the same
//! mailbox. Its session (`Connect`, `Execute`, `Disconnect`, its cookies and their sequence), its
//! answers' frame, what Autodiscover says of it, and what a test scripts on it. The operations
//! are in `rops.rs`. Nothing here is the client's (`exchange::mapi`): the requests are read and
//! the answers written from the specifications a second time, so a mistake in one shows.

use super::*;

pub(crate) mod nspi;
pub(crate) mod rops;

/// The account's mailbox, as the logon and its messages' EntryIDs name it.
pub const MAILBOX_GUID: [u8; 16] = *b"riley-mailbox-id";
/// `mfSubmitted` ([MS-OXCMSG] 2.2.1.6).
const SUBMITTED: u32 = 4;

/// An answer damaged on its way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// `RopSize` says more than there is.
    RopSize,
    /// A handle too many.
    Handles,
    /// More than any answer holds.
    TooLong,
    /// `PENDING` thousands of times.
    Pending,
    /// The body cut in half.
    Half,
    /// Another operation's answer first.
    OtherRop,
}

/// What a test scripts.
#[derive(Clone, Debug, Default)]
pub struct MapiScript {
    /// Autodiscover doesn't name it.
    pub unadvertised: bool,
    /// Another host its address is said to be on.
    pub said_host: Option<String>,
    /// There's nothing at `/mapi/` (404).
    pub missing: bool,
    /// Answered with this HTTP status, this many times.
    pub status: Option<(u16, usize)>,
    /// Requests cut off unanswered, nothing carried out, this many times.
    pub cut: usize,
    /// The sign-in is refused there (401), though EWS takes it.
    pub refuses_sign_in: bool,
    /// The `X-ResponseCode` a request type is answered with, in the header or after `DONE`.
    pub code: Option<(&'static str, u32, bool)>,
    /// So many of them carried out first.
    pub code_after: usize,
    pub compressed: bool,
    /// Masked though asked not to.
    pub masked: bool,
    /// The logon says the mailbox is on another server.
    pub wrong_server: bool,
    /// An operation refused: its `RopId` and what it returns.
    pub refused: Option<(u8, u32)>,
    /// Submissions carried out whose answer is lost, the connection cut, this many times.
    pub lost: usize,
    /// Submissions lost with their answer: the connection cut, nothing carried out.
    pub dropped: usize,
    /// How many `PENDING` an answer says before `DONE`.
    pub pending: usize,
    /// Cookies set besides the session's own.
    pub cookies: usize,
    /// Whether a message was submitted is said nowhere.
    pub hides_submitted: bool,
    /// The answers to `Execute` that carry this operation (its `RopId`) come damaged.
    pub damage: Option<(Damage, u8)>,
}

#[derive(Default)]
pub struct Mapi {
    pub script: MapiScript,
    /// The requests that came to `/mapi/`, whatever became of them.
    pub hits: usize,
    /// The X.500 name Autodiscover gave: the mailbox's user.
    dn: String,
    /// The requests carried out, by type; an `Execute` with its operations' ids.
    pub asked: Vec<String>,
    /// What each request got wrong (a header missing, a stale cookie), for the test to see none.
    pub wrongs: Vec<String>,
    /// Every cookie's value and MailboxId given out, for the test to look for in the log.
    pub given_out: Vec<String>,
    /// The `X-ClientInfo` of each session opened, in order.
    pub clients: Vec<String>,
    sessions: Vec<Session>,
    /// Messages submitted, and whether they said where their copy goes once sent.
    pub submitted: Vec<(String, bool)>,
    /// Their sources, as they were submitted.
    pub submitted_raw: Vec<(String, Vec<u8>)>,
    /// Messages called off (`RopAbortSubmit`) while they waited.
    pub aborted: Vec<String>,
    /// Run once, as the request `asked` says so is answered (carried out, its answer not gone
    /// yet): what the user does at that moment.
    #[allow(clippy::type_complexity)]
    pub on: Option<(&'static str, Box<dyn FnOnce() + Send>)>,
    /// Its address book (`nspi.rs`).
    pub book: nspi::Table,
    count: u64,
}

struct Session {
    id: String,
    sequence: String,
    /// The GUID naming the session, and its last request's number.
    guid: String,
    last: u64,
    /// `X-ClientInfo`, which is to stay the same until `Disconnect`.
    info: String,
    objects: rops::Objects,
}

/// What a request is answered with.
pub(crate) enum Answer {
    Sent {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    /// The connection closed, unanswered.
    Cut,
}

/// The digits of an item's or a folder's id, as its counter in the store.
fn counter(id: &str) -> u64 {
    id.chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// A message's EntryID ([MS-OXCDATA] 2.2.4.2).
pub(crate) fn entry_id(folder: &str, item: &str) -> Vec<u8> {
    let mut e = vec![0u8; 4];
    e.extend(MAILBOX_GUID);
    e.extend([7, 0]);
    for id in [folder, item] {
        e.extend(rops::STORE_GUID);
        e.extend(&counter(id).to_be_bytes()[2..]);
        e.extend([0, 0]);
    }
    e
}

/// An answer's body as it goes: the progress lines, header fields of its own, the binary part.
pub(crate) fn framed(pending: usize, late_code: u32, body: &[u8]) -> Vec<u8> {
    let mut out = b"PROCESSING\r\n".to_vec();
    out.extend(b"PENDING\r\n".repeat(pending));
    out.extend(format!("DONE\r\nX-ResponseCode: {late_code}\r\nX-ElapsedTime: 12\r\nX-StartTime: Tue, 22 Dec 2026 09:00:00 GMT\r\n\r\n").bytes());
    out.extend(body);
    out
}

/// `Connect`'s answer.
pub(crate) fn connect_answer(error: u32) -> Vec<u8> {
    let mut b = Vec::new();
    for n in [0, error, 60_000, 6, 10_000] {
        b.extend(u32::to_le_bytes(n));
    }
    b.extend(b"/o=Contoso\0");
    "Riley Durand\0".encode_utf16().for_each(|u| b.extend(u.to_le_bytes()));
    b.extend(5u32.to_le_bytes());
    b.extend(b"extra");
    b
}

/// `Execute`'s answer around a buffer of operations' answers.
pub(crate) fn execute_answer(held: &[u8], compressed: bool, masked: bool) -> Vec<u8> {
    let size = held.len() as u16;
    let flags = 4u16 | u16::from(compressed) | (u16::from(masked) << 1);
    let mut b = Vec::new();
    for n in [0, 0, 0, u32::from(size) + 8] {
        b.extend(u32::to_le_bytes(n));
    }
    for n in [0, flags, size, size] {
        b.extend(n.to_le_bytes());
    }
    b.extend(held.iter().map(|x| if masked { x ^ 0xA5 } else { *x }));
    b.extend([0; 4]);
    b
}

/// The operations' buffer an `Execute` request carries; `None` for one that isn't written as the
/// specifications have it.
pub(crate) fn execute_request(body: &[u8]) -> Option<Vec<u8>> {
    let long = |at: usize| Some(u32::from_le_bytes(body.get(at..at + 4)?.try_into().ok()?));
    let short = |at: usize| Some(u16::from_le_bytes(body.get(at..at + 2)?.try_into().ok()?));
    let size = long(4)? as usize;
    let held = body.get(16..8 + size)?;
    let head = (short(8)?, short(10)?, usize::from(short(12)?), usize::from(short(14)?));
    // Neither compressed nor masked, and asking for the same; the answer's bound, no auxiliary.
    let whole = head == (0, 4, held.len(), held.len()) && long(0)? == 3 && long(8 + size)? == 0x8008 && long(12 + size)? == 0;
    (whole && body.len() == 16 + size).then(|| held.to_vec())
}

impl Data {
    /// The `mapiHttp` part of Autodiscover's answer, for a client that says it knows it.
    pub(crate) fn mapi_protocol(&mut self, capable: bool, dn: String) -> String {
        self.mapi.dn = dn;
        if !capable || self.mapi.script.unadvertised {
            return String::new();
        }
        let own = self.url.split("/EWS").next().unwrap_or_default().to_string();
        let base = self.mapi.script.said_host.clone().unwrap_or(own);
        let id = "9c2f7c1e-5a0e-4a52-9d6b-0d8b1c0f7a11@contoso.example";
        self.mapi.given_out.push(id.to_string());
        format!(
            "<Protocol Type=\"mapiHttp\" Version=\"1\"><MailStore><InternalUrl>{base}/mapi/emsmdb/?MailboxId={id}</InternalUrl>\
             <ExternalUrl>{base}/mapi/emsmdb/?MailboxId={id}</ExternalUrl></MailStore>{}</Protocol>",
            self.nspi_protocol(&base, id)
        )
    }

    /// `PidTagMessageFlags` of a message in the Outbox, when the server says it.
    pub(crate) fn outbox_flags(&self, it: &It) -> Option<u32> {
        let outbox = self.folders.iter().any(|f| f.id == it.folder && f.known.as_deref() == Some("outbox"));
        let held = self.deferred.held.iter().any(|(id, _)| *id == it.id);
        (outbox && !self.mapi.script.hides_submitted).then_some(if held { SUBMITTED } else { 8 })
    }

    /// One request to `/mapi/emsmdb/`, signed in already; then what a test does as it's answered.
    pub(crate) fn mapi_answer(&mut self, headers: &[(String, String)], body: &[u8]) -> Answer {
        let before = self.mapi.asked.len();
        let answer = self.mapi_carried_out(headers, body);
        if self.mapi.asked.len() > before
            && let Some((_, act)) = self.mapi.on.take_if(|(at, _)| self.mapi.asked.last().is_some_and(|a| a == at))
        {
            act();
        }
        answer
    }

    fn mapi_carried_out(&mut self, headers: &[(String, String)], body: &[u8]) -> Answer {
        let header = |name: &str| headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.clone()).unwrap_or_default();
        let kind = header("X-RequestType");
        if let Some((status, left)) = self.mapi.script.status.as_mut()
            && *left > 0
        {
            *left -= 1;
            return Answer::Sent { status: *status, headers: Vec::new(), body: Vec::new() };
        }
        if super::super::server::take_one(&mut self.mapi.script.cut) {
            return Answer::Cut;
        }
        self.release_due();
        // What every request says of itself.
        let named = header("X-RequestId");
        let (guid, number) = named.split_once(':').map(|(g, n)| (g.to_string(), n.parse::<u64>().unwrap_or(0))).unwrap_or_default();
        let whole = guid.len() == 38 && guid.starts_with('{') && guid.ends_with('}') && number > 0;
        // A GUID and a number, which no other session had.
        let info = header("X-ClientInfo");
        let client = info.split_once(':').filter(|(g, n)| g.len() == 38 && g.starts_with('{') && n.parse::<u64>().is_ok()).map(|(g, _)| g);
        let whole =
            whole && client.is_some() && if kind == "Connect" { !self.mapi.clients.contains(&info) } else { self.mapi.clients.contains(&info) };
        if !whole || header("Content-Type") != "application/mapi-http" || !header("X-ClientApplication").starts_with("Quatrelle/") {
            return self.wrong("a header field", 7);
        }
        if let Some((k, code, late)) = self.mapi.script.code
            && k == kind
            && !super::super::server::take_one(&mut self.mapi.script.code_after)
        {
            let headers = vec![("X-ResponseCode".into(), if late { 0 } else { code }.to_string())];
            return Answer::Sent { status: 200, headers, body: framed(0, code, &[]) };
        }
        let cookies: Vec<(String, String)> =
            header("Cookie").split("; ").filter_map(|c| c.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let (sid, sequence) = if self.grommunio.mapi_cookies { ("sid", "sequence") } else { ("MapiContext", "MapiSequence") };
        let cookie = |name: &str| cookies.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        let mut set: Vec<(String, String)> = Vec::new();
        let answer = if kind == "Connect" {
            let dn = body.split(|b| *b == 0).next().unwrap_or_default().to_vec();
            if body.len() != dn.len() + 21 {
                return self.wrong("Connect's body", 12);
            }
            if !String::from_utf8_lossy(&dn).eq_ignore_ascii_case(&self.mapi.dn) {
                // `ecAccessDenied`, `ecUnknownUser`.
                connect_answer(if self.grommunio.mapi_cookies { 0x8007_0005 } else { 0x3EB })
            } else {
                self.mapi.count += 1;
                self.mapi.clients.push(info.clone());
                let id = format!("ctx-{:08x}", self.mapi.count * 7919);
                self.mapi.sessions.push(Session {
                    id: id.clone(),
                    sequence: String::new(),
                    guid: guid.clone(),
                    last: 0,
                    info: info.clone(),
                    objects: Default::default(),
                });
                set.push((sid.into(), id));
                if !self.grommunio.mapi_cookies {
                    set.push(("X-BackEndCookie".into(), "backend=abc123".into()));
                }
                set.extend((0..self.mapi.script.cookies).map(|n| (format!("c{n}"), format!("cookie-value-{n}"))));
                connect_answer(0)
            }
        } else {
            let Some(at) = cookie(sid).and_then(|c| self.mapi.sessions.iter().position(|s| s.id == c)) else {
                return self.wrong("no session", 10);
            };
            let session = &self.mapi.sessions[at];
            if session.guid != guid || number <= session.last {
                return self.wrong("X-RequestId", 4);
            }
            if session.info != info {
                return self.wrong("X-ClientInfo", 4);
            }
            if cookie(sequence).unwrap_or_default() != session.sequence {
                return self.wrong("a stale sequence", 15);
            }
            match kind.as_str() {
                "Execute" => {
                    let Some(held) = execute_request(body) else { return self.wrong("Execute's body", 12) };
                    let mut objects = std::mem::take(&mut self.mapi.sessions[at].objects);
                    let Some((ids, answered)) = self.rops(&mut objects, &held) else { return self.wrong("the operations", 12) };
                    self.mapi.sessions[at].objects = objects;
                    self.mapi.asked.push(format!("Execute {}", ids.iter().map(|i| format!("{i:02X}")).collect::<Vec<_>>().join(" ")));
                    let Some(mut answered) = answered else { return Answer::Cut };
                    let damage = self.mapi.script.damage.filter(|(_, rop)| ids.contains(rop)).map(|(d, _)| d);
                    match damage {
                        Some(Damage::RopSize) => answered[0] = answered[0].wrapping_add(200),
                        Some(Damage::Handles) => answered.extend([9, 0, 0, 0]),
                        Some(Damage::OtherRop) => answered[2] = 0xF9,
                        _ => {}
                    }
                    let mut b = execute_answer(&answered, self.mapi.script.compressed, self.mapi.script.masked);
                    match damage {
                        Some(Damage::TooLong) => b.resize(300 << 10, 0),
                        Some(Damage::Half) => b.truncate(b.len() / 2),
                        Some(Damage::Pending) => return self.sent(at, number, sequence, set, 5000, &b),
                        _ => {}
                    }
                    b
                }
                "Disconnect" => {
                    if body != [0; 4] {
                        return self.wrong("Disconnect's body", 12);
                    }
                    self.mapi.asked.push(kind);
                    self.mapi.sessions.remove(at);
                    return Answer::Sent { status: 200, headers: vec![("X-ResponseCode".into(), "0".into())], body: framed(0, 0, &[0; 12]) };
                }
                _ => return self.wrong("a request type", 5),
            }
        };
        if kind == "Connect" {
            self.mapi.asked.push(kind);
        }
        let at = self.mapi.sessions.len().saturating_sub(1);
        let pending = self.mapi.script.pending;
        self.sent(at, number, sequence, set, pending, &answer)
    }

    /// An answer of the session `at`, its next sequence set with it.
    fn sent(&mut self, at: usize, number: u64, sequence: &str, mut set: Vec<(String, String)>, pending: usize, body: &[u8]) -> Answer {
        self.mapi.count += 1;
        let next = format!("seq-{:08x}", self.mapi.count * 104_729);
        if let Some(s) = self.mapi.sessions.get_mut(at) {
            s.last = number;
            s.sequence = next.clone();
            set.push((sequence.to_string(), next));
        }
        self.mapi.given_out.extend(set.iter().map(|(_, v)| v.clone()));
        let mut headers = vec![("X-ResponseCode".to_string(), "0".to_string())];
        headers.extend(set.into_iter().map(|(k, v)| ("Set-Cookie".into(), format!("{k}={v}; path=/mapi/emsmdb; secure; HttpOnly"))));
        Answer::Sent { status: 200, headers, body: framed(pending, 0, body) }
    }

    fn wrong(&mut self, what: &str, code: u32) -> Answer {
        self.mapi.wrongs.push(what.to_string());
        Answer::Sent { status: 200, headers: vec![("X-ResponseCode".into(), code.to_string())], body: framed(0, code, &[]) }
    }
}
