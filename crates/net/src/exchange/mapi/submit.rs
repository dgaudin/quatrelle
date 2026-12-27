// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A message handed to an Exchange account's server to be sent at its time: made by EWS in the
//! server's Outbox, submitted through MAPI over HTTP ([`super`]). The same for every server: one
//! that doesn't offer it, or refuses any step, is told by what it answers, never by its name.
//!
//! The rules, first first:
//! * never twice: once the submission went out whole, only the server's own word says it was
//!   taken or refused; anything else is [`NetError::Unconfirmed`], and the worker looks at the
//!   message on the server (submitted or not) before anything else is done with it;
//! * never lost, never before its time: whatever is refused before leaves nothing on the server
//!   (the message made there is deleted) and the message waits here for its time
//!   ([`TIME_NOT_KEPT`]), as before Quatrelle knew MAPI. The refusal is remembered as long as the
//!   account runs with these settings ([`Known`]): the next message waits here at once;
//! * the session is opened before the message is made: a server without MAPI has nothing made on
//!   it at all.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use super::discover::{Endpoint, endpoint};
use super::ids::EntryId;
use super::rops::{self, Mailbox, Submitted};
use super::{Fail, bodies, wire};
use crate::ews::{self, Client, EWS_NO_BEARER};
use crate::exchange::delayed::{NOT_ANY_MORE, TIME_NOT_KEPT, Word, time_not_kept};
use crate::http::Request;
use crate::{NetError, Result};

/// The most a connection to the server's MAPI lasts, whatever it answers: a submission takes
/// seconds, and an answer that trickles without end is given up then.
const LASTS: Duration = Duration::from_secs(120);

/// How many times in a row MAPI not answering (the network, HTTP 503) leaves the message for the
/// next round, while EWS answers; then the message waits here for its time.
pub(super) const STALLS: u8 = 3;

/// `ecNotFound` of a session (`X-ResponseCode` 10, [MS-OXCMAPIHTTP] 2.2.3.3.3): the server let go
/// of it meanwhile (a long message going up), which says nothing of the next.
pub(super) const SESSION_GONE: u32 = 10;

/// What the account's worker knows of its server's MAPI, as long as it runs.
#[derive(Default)]
pub(crate) struct Known {
    /// Where it is, once Autodiscover said.
    endpoint: Option<Endpoint>,
    /// It was refused: not asked again.
    refused: bool,
    /// This client, as `X-ClientInfo` names it (a GUID, drawn at the first session), and the
    /// sessions it opened.
    client: Option<String>,
    sessions: u64,
    /// The times in a row it didn't answer.
    stalls: u8,
    /// The same, asked to call a message off.
    pub(super) stalled: Option<super::abort::Stalled>,
    /// The message being handed over: the item made on the server, and whether its submission
    /// began to go out.
    made: Option<String>,
    going: bool,
    /// Tests: the step a panic comes at.
    #[cfg(test)]
    pub(crate) panics_at: Option<Step>,
}

impl Known {
    /// Whether the server's MAPI was refused, and isn't asked again.
    pub(super) fn is_off(&self) -> bool {
        self.refused
    }

    /// `X-ClientInfo` of a new session ([MS-OXCMAPIHTTP] 2.2.3.3.4): the same GUID for all this
    /// client asks, and a number no other session of it had.
    pub(super) fn client_info(&mut self) -> std::result::Result<String, Fail> {
        let client = match &self.client {
            Some(client) => client.clone(),
            None => self.client.insert(guid()?).clone(),
        };
        self.sessions = self.sessions.saturating_add(1);
        Ok(format!("{client}:{}", self.sessions))
    }

    /// Where the account's mailbox is reached, asked once.
    pub(super) fn endpoint(&mut self, c: &Client) -> std::result::Result<Endpoint, Fail> {
        if let Some(end) = &self.endpoint {
            return Ok(end.clone());
        }
        let end = endpoint(c.url(), &c.ask_mapi_address()?)?;
        Ok(self.endpoint.insert(end).clone())
    }
}

/// A step of the submission, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Autodiscover,
    Connect,
    Logon,
    Make,
    ShortIds,
    Open,
    Submit,
}

/// Why the message wasn't handed over.
enum Stop {
    /// MAPI, at this step: nothing was submitted.
    Mapi(Step, Fail),
    /// EWS, making the message in the server's Outbox: nothing was submitted.
    Ews(NetError),
    /// The submission went out, and nothing says what became of it.
    Unclear(Fail),
    /// The user had another word before that: nothing was submitted.
    NotAnyMore,
}

/// Hand the message whose source is `raw` to the server, to be sent to `recipients` at `at` (Unix
/// seconds). `renewed`: the account's token was just renewed, a second refusal of it is final.
///
/// `Ok`: the server said it has it. [`TIME_NOT_KEPT`]: it waits here for its time, nothing of it
/// left there. [`NetError::Unconfirmed`]: it may have it. An error to try again after
/// ([`NetError::is_retryable`]): nothing was submitted. `word`: the user's, asked before the
/// message is made there and before it's submitted; another since, nothing is ([`NOT_ANY_MORE`]).
pub(crate) fn send_at(
    c: &Client,
    known: &mut Known,
    raw: &[u8],
    recipients: &[String],
    receipt: bool,
    at: i64,
    renewed: bool,
    word: &mut dyn Word,
) -> Result<()> {
    let kept_here = || Err(NetError::No(TIME_NOT_KEPT.into()));
    if known.refused {
        log::info!("mapi: {}: refused before: the message waits here for its time", c.host());
        return kept_here();
    }
    known.made = None;
    known.going = false;
    let stop = match catch_unwind(AssertUnwindSafe(|| attempt(c, known, raw, recipients, receipt, at, word))) {
        Ok(Ok(())) => {
            known.stalls = 0;
            return Ok(());
        }
        Ok(Err(stop)) => stop,
        Err(_) if known.going => Stop::Unclear(Fail::Unreadable("reading it failed unexpectedly")),
        Err(_) => Stop::Mapi(Step::Make, Fail::Unreadable("reading it failed unexpectedly")),
    };
    if let Stop::Unclear(why) = stop {
        log::warn!("mapi: {}: {:?}: {why}: whether the server took the message isn't known", c.host(), Step::Submit);
        return Err(NetError::Unconfirmed(why.to_string()));
    }
    // Nothing was submitted: what was made there goes.
    if let Some(id) = known.made.take() {
        ews::forget(c, &id);
    }
    let (step, why) = match stop {
        Stop::Unclear(why) => (Step::Submit, why),
        Stop::NotAnyMore => return Err(NetError::No(NOT_ANY_MORE.into())),
        // The account's own sign-in, seen to as for any other request.
        Stop::Ews(e) if e.is_refused_sign_in() => return Err(e),
        Stop::Ews(e) if e.is_retryable() => (Step::Make, Fail::Net(e)),
        Stop::Ews(e) => {
            log::warn!("mapi: {}: {:?}: {e}; the message waits here for its time", c.host(), Step::Make);
            // Another message may be taken where this one was refused; a time not kept is the
            // server's way.
            known.refused = time_not_kept(&e);
            return kept_here();
        }
        Stop::Mapi(step, why) => (step, why),
    };
    // MAPI's: a token refused is renewed once, as for any other request.
    if let Fail::Net(NetError::Auth(m)) = &why
        && !renewed
        && c.signs_with_token()
        && !m.starts_with(EWS_NO_BEARER)
    {
        return Err(NetError::Auth(m.clone()));
    }
    let stalled = match &why {
        Fail::Http(503) => true,
        Fail::Net(NetError::Io(_) | NetError::Closed(_) | NetError::Tls(_) | NetError::Later(_)) => true,
        // EWS answering something else than itself; from MAPI, it's a refusal.
        Fail::Net(_) => step == Step::Make,
        _ => false,
    };
    // Autodiscover not answering, while EWS does, may never answer: the message doesn't wait for
    // it (nor do those after it in the Outbox).
    if stalled && step != Step::Autodiscover {
        known.stalls = known.stalls.saturating_add(1);
        if known.stalls < STALLS {
            log::info!("mapi: {}: {step:?}: {why}; tried again at the next round", c.host());
            return Err(match why {
                Fail::Net(e) => e,
                why => NetError::Later(why.to_string()),
            });
        }
        known.stalls = 0;
    }
    known.refused = !stalled && !matches!(why, Fail::Code(SESSION_GONE));
    if known.refused {
        known.endpoint = None;
    }
    log::warn!("mapi: {}: {step:?}: {why}; the message waits here for its time", c.host());
    kept_here()
}

/// The whole way, from Autodiscover to the server's word on the submission.
fn attempt(
    c: &Client,
    known: &mut Known,
    raw: &[u8],
    recipients: &[String],
    receipt: bool,
    at: i64,
    word: &mut dyn Word,
) -> std::result::Result<(), Stop> {
    let at_step = |step: Step| move |why: Fail| Stop::Mapi(step, why);
    let end = known.endpoint(c).map_err(at_step(Step::Autodiscover))?;
    let mut s = Session::connect(c, &end, known).map_err(at_step(Step::Connect))?;
    let done = hand_over(c, &mut s, &end, known, raw, recipients, receipt, at, word);
    // Its connection lost, there's nothing to say goodbye on.
    if !matches!(&done, Err(Stop::Mapi(_, Fail::Net(_)) | Stop::Unclear(Fail::Net(_)))) {
        s.disconnect();
    }
    done
}

/// The session open: the mailbox opened, the message made in its Outbox and submitted.
#[allow(clippy::too_many_arguments)]
fn hand_over(
    c: &Client,
    s: &mut Session,
    end: &Endpoint,
    known: &mut Known,
    raw: &[u8],
    recipients: &[String],
    receipt: bool,
    at: i64,
    word: &mut dyn Word,
) -> std::result::Result<(), Stop> {
    let at_step = |step: Step| move |why: Fail| Stop::Mapi(step, why);
    let too_long = || Fail::Unreadable("ids too long to ask with");
    let mailbox = open_mailbox(s, end).map_err(at_step(Step::Logon))?;
    if !word.still() {
        return Err(Stop::NotAnyMore);
    }
    let entry = ews::make_in_outbox(c, raw, recipients, receipt, at, &mut known.made).map_err(Stop::Ews)?;
    #[cfg(test)]
    known.panic_at(Step::Make);
    // The very message EWS made, in the very mailbox opened, in its Outbox.
    let ids = EntryId::read(&entry).ok_or(Fail::Unreadable("the EntryID EWS gives")).map_err(at_step(Step::Make))?;
    if ids.mailbox != mailbox.guid {
        return Err(Stop::Mapi(Step::Make, Fail::Unreadable("a message of another mailbox")));
    }
    let (folder, message) = s
        .execute(rops::short_ids(&mailbox, &ids.folder, &ids.message).ok_or_else(too_long))
        .and_then(|held| rops::short_ids_read(&held))
        .map_err(at_step(Step::ShortIds))?;
    if folder != mailbox.outbox {
        return Err(Stop::Mapi(Step::ShortIds, Fail::Unreadable("a message outside the Outbox")));
    }
    let opened =
        s.execute(rops::open(&mailbox, folder, message).ok_or_else(too_long)).and_then(|held| rops::opened(&held)).map_err(at_step(Step::Open))?;
    let ops = rops::submit(&mailbox, opened).ok_or_else(too_long).map_err(at_step(Step::Submit))?;
    if !word.going() {
        return Err(Stop::NotAnyMore);
    }
    known.going = true;
    let answer = s.execute_once(ops);
    #[cfg(test)]
    known.panic_at(Step::Submit);
    match answer {
        Err(Sent::Never(why)) => {
            known.going = false;
            Err(Stop::Mapi(Step::Submit, why))
        }
        Err(Sent::Maybe(why)) => Err(Stop::Unclear(why)),
        Ok(held) => match rops::submitted(&held) {
            Submitted::Taken => Ok(()),
            Submitted::Refused(why) => Err(Stop::Mapi(Step::Submit, why)),
            Submitted::Unclear(why) => Err(Stop::Unclear(why)),
        },
    }
}

/// The account's mailbox opened, in the session `s`.
pub(super) fn open_mailbox(s: &mut Session, end: &Endpoint) -> std::result::Result<Mailbox, Fail> {
    s.execute(rops::logon(&end.dn).ok_or(Fail::Unreadable("ids too long to ask with"))).and_then(|held| rops::logged_on(&held))
}

/// A submission without an answer that tells.
enum Sent {
    /// It didn't go out whole, or the sign-in refused it unread: it wasn't submitted.
    Never(Fail),
    Maybe(Fail),
}

/// A MAPI session: its own connection (NTLM signs in a connection), its cookies, and what names
/// it to the server, drawn for it alone. One request at a time.
pub(super) struct Session {
    client: Client,
    jar: wire::Jar,
    /// `X-ClientInfo`, the same for the whole session.
    info: String,
    /// `X-RequestId`'s GUID, `{…}`, and the number of the last request.
    id: String,
    count: u64,
    /// The longest answer taken.
    max: usize,
}

impl Session {
    /// A session at `url` nothing was asked in yet, its answers `max` bytes at most.
    pub(super) fn open(c: &Client, url: &str, known: &mut Known, max: usize) -> std::result::Result<Session, Fail> {
        let client = c.beside(url).map_err(Fail::Net)?.lasting(LASTS);
        Ok(Session { client, jar: wire::Jar::default(), info: known.client_info()?, id: guid()?, count: 0, max })
    }

    pub(super) fn connect(c: &Client, end: &Endpoint, known: &mut Known) -> std::result::Result<Session, Fail> {
        let mut s = Session::open(c, &end.url, known, wire::MAX_BODY)?;
        let answer = s.ask("Connect", bodies::connect(&end.dn))?;
        bodies::connected(&answer)?;
        Ok(s)
    }

    /// The next request of the session.
    fn request(&mut self, kind: &str, body: Vec<u8>) -> Request {
        self.count = self.count.saturating_add(1);
        let named = format!("{}:{}", self.id, self.count);
        let req = Request::post(self.client.url(), wire::CONTENT_TYPE, body, self.max)
            .header("X-RequestType", kind)
            .header("X-RequestId", &named)
            .header("X-ClientInfo", &self.info)
            .header("X-ClientApplication", concat!("Quatrelle/", env!("CARGO_PKG_VERSION")));
        match self.jar.header() {
            Some(cookies) => req.header("Cookie", &cookies),
            None => req,
        }
    }

    /// The binary body of an answer, its cookies kept.
    fn read(&mut self, resp: &crate::http::Response) -> std::result::Result<Vec<u8>, Fail> {
        self.jar.take(&resp.headers)?;
        wire::payload_within(self.max, resp.status, &resp.headers, &resp.body).map(<[u8]>::to_vec)
    }

    pub(super) fn ask(&mut self, kind: &str, body: Vec<u8>) -> std::result::Result<Vec<u8>, Fail> {
        let req = self.request(kind, body);
        let resp = self.client.signed(req).map_err(Fail::Net)?;
        self.read(&resp)
    }

    /// Operations that may be asked again: what they answer.
    pub(super) fn execute(&mut self, ops: std::result::Result<Vec<u8>, Fail>) -> std::result::Result<Vec<u8>, Fail> {
        let body = bodies::execute(&ops?).ok_or(Fail::Unreadable("ids too long to ask with"))?;
        let answer = self.ask("Execute", body)?;
        bodies::executed(&answer)
    }

    /// The submission, up once: with no answer that can be read once it went out whole, it may
    /// have been taken.
    fn execute_once(&mut self, ops: Vec<u8>) -> std::result::Result<Vec<u8>, Sent> {
        let body = bodies::execute(&ops).ok_or(Sent::Never(Fail::Unreadable("ids too long to ask with")))?;
        let req = self.request("Execute", body);
        let resp = self.client.signed_once(req).map_err(|(e, went)| if went { Sent::Maybe(Fail::Net(e)) } else { Sent::Never(Fail::Net(e)) })?;
        let answer = self.read(&resp).map_err(Sent::Maybe)?;
        bodies::executed(&answer).map_err(Sent::Maybe)
    }

    /// Told it's over, as well as can be: the server lets go of it by itself otherwise.
    pub(super) fn disconnect(mut self) {
        let said = self.ask("Disconnect", bodies::disconnect()).and_then(|answer| bodies::disconnected(&answer));
        if let Err(why) = said {
            log::info!("mapi: Disconnect: {why}");
        }
    }
}

/// A GUID drawn at random, as the header fields write it: nothing in it follows the computer.
fn guid() -> std::result::Result<String, Fail> {
    let mut b = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b).map_err(|_| Fail::Net(NetError::Protocol("no randomness".into())))?;
    let n = u128::from_be_bytes(b);
    let part = |shift: u32, digits: u32| (n >> shift) & ((1u128 << (digits * 4)) - 1);
    Ok(format!("{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}", part(96, 8), part(80, 4), part(64, 4), part(48, 4), part(0, 12)))
}

#[cfg(test)]
impl Known {
    /// Whether the server's MAPI was refused and isn't asked again.
    pub(crate) fn is_refused(&self) -> bool {
        self.refused
    }

    #[allow(clippy::panic)]
    fn panic_at(&self, step: Step) {
        if self.panics_at == Some(step) {
            panic!("a test's panic at {step:?}");
        }
    }
}
