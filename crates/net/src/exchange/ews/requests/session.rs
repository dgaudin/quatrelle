// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! EWS: the sign-in with the Kerberos ticket of this computer's own session, for an account set
//! so ([`KerberosConfig::session`]): no password, no domain controller asked by Quatrelle, no
//! ticket kept here. The system makes each token ([`quatrelle_shield::logon`]), for this
//! client's own host only and once the server's 401 has asked for `Negotiate`; it goes on the
//! connection the 401 came on, the TLS channel's binding in it, and the server's answer to it is
//! given back to the system, which checks it.
//!
//! * **HTTPS only** ([`secure_only`]), checked before anything is sent.
//! * **The system may not answer** (it asks a domain controller, and waits as long as it likes):
//!   each call runs on a thread of its own, left behind after [`WAIT`]. One call at a time for a
//!   host; while one left behind hasn't come back, no other is made for that host for
//!   [`SHUT_FOR`] ([`called`]).
//! * **A session its domain refuses isn't asked of it again** ([`DENIED_FOR`]), whatever opens a
//!   connection meanwhile (a message read, another address of Autodiscover): each time may count
//!   toward locking the account. The user asking for it lifts that ([`asked_again`]).
//! * **At most [`TOKENS`] tokens on a connection:** a server may ask for another (the clocks
//!   apart, say), not for ever.
//! * **Never a password's fault:** what goes wrong is a [`NetError::Session`] or a plain refusal
//!   ([`said`]), never the `Auth` that makes the account ask for a password.
//!
//! Neither a token nor the person's name is ever logged.
//!
//! [`KerberosConfig::session`]: quatrelle_model::addr::kerberos::KerberosConfig::session

use std::collections::HashMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Condvar, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use quatrelle_model::addr::kerberos::KerberosProblem;
use quatrelle_shield::logon::{LONGEST, Refusal};

use super::*;

#[cfg(not(test))]
use quatrelle_shield::logon::Logon;
#[cfg(test)]
pub(crate) mod fake_system;
#[cfg(test)]
use fake_system::Logon;

/// How long the system has to make a token, or to check an answer.
#[cfg(not(test))]
const WAIT: Duration = Duration::from_secs(30);
#[cfg(test)]
pub(crate) const WAIT: Duration = Duration::from_secs(4);

/// How long a host whose call was left behind is given up on: past it, another is made (the
/// computer woke up since, say, and the first never comes back).
const SHUT_FOR: Duration = Duration::from_secs(5 * 60);
/// The most calls out at once, those left behind included.
const OUT_MAX: usize = 8;
/// How long a session its domain refused isn't asked of it again by itself.
const DENIED_FOR: Duration = Duration::from_secs(15 * 60);

/// Most tokens sent on a connection.
const TOKENS: usize = 3;

/// A call to the system under way for a host.
struct Call {
    number: u64,
    /// Given up on, since then: nobody waits for it any more.
    left_behind: Option<Instant>,
}

/// The calls under way, by host: one each.
#[derive(Default)]
struct Calls {
    next: u64,
    under_way: HashMap<String, Call>,
    /// The threads that haven't come back, whatever became of their host's call.
    out: usize,
    /// The hosts the domain refused the session for, and when.
    denied: HashMap<String, Instant>,
}

static CALLS: LazyLock<(Mutex<Calls>, Condvar)> = LazyLock::new(Default::default);

fn calls() -> std::sync::MutexGuard<'static, Calls> {
    CALLS.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The call's end, however it ends (a panic in it too): the host's next one may begin.
struct Ends {
    host: String,
    number: u64,
}

impl Drop for Ends {
    fn drop(&mut self) {
        let mut c = calls();
        c.out = c.out.saturating_sub(1);
        if c.under_way.get(&self.host).is_some_and(|u| u.number == self.number) {
            c.under_way.remove(&self.host);
        }
        drop(c);
        CALLS.1.notify_all();
    }
}

/// `work`, a call to the system about `host`, on a thread of its own: what it came to, or
/// `NoKdc` when nothing did by [`WAIT`] (the thread is left behind, and ends when the system
/// answers) or when an earlier call for that host was left behind and is still out.
fn called<T: Send + 'static>(host: &str, work: impl FnOnce() -> T + Send + 'static) -> std::result::Result<T, KerberosProblem> {
    let until = Instant::now() + WAIT;
    let number = {
        let mut c = calls();
        while let Some(call) = c.under_way.get(host) {
            let left = until.saturating_duration_since(Instant::now());
            if call.left_behind.is_some_and(|since| since.elapsed() >= SHUT_FOR) {
                break;
            }
            if call.left_behind.is_some() || left.is_zero() {
                log::info!("ews: the system hasn't answered about this computer's session yet; it isn't asked again meanwhile");
                return Err(KerberosProblem::NoKdc);
            }
            c = CALLS.1.wait_timeout(c, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        if c.out >= OUT_MAX {
            log::warn!("ews: the system answers none of the sign-ins with this computer's session; no more are begun");
            return Err(KerberosProblem::NoKdc);
        }
        c.out = c.out.saturating_add(1);
        let number = c.next;
        c.next = c.next.wrapping_add(1);
        c.under_way.insert(host.to_string(), Call { number, left_behind: None });
        number
    };
    let ends = Ends { host: host.to_string(), number };
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new().name("session-sign-in".into()).spawn(move || {
        let done = work();
        drop(ends);
        let _ = tx.send(done);
    });
    if let Err(e) = spawned {
        log::warn!("ews: the sign-in with this computer's session couldn't start: {e}");
        return Err(KerberosProblem::NoKdc);
    }
    // Its own whole wait: another's before it isn't taken from it.
    match rx.recv_timeout(WAIT) {
        Ok(done) => Ok(done),
        Err(RecvTimeoutError::Timeout) => {
            if let Some(call) = calls().under_way.get_mut(host).filter(|u| u.number == number) {
                call.left_behind = Some(Instant::now());
            }
            CALLS.1.notify_all();
            log::info!("ews: the system didn't answer about this computer's session within {} s", WAIT.as_secs());
            Err(KerberosProblem::NoKdc)
        }
        Err(RecvTimeoutError::Disconnected) => Err(KerberosProblem::BadAnswer),
    }
}

/// What the system's refusal is for the account.
fn problem(r: Refusal) -> KerberosProblem {
    match r {
        Refusal::Unsupported => KerberosProblem::Unsupported,
        Refusal::NoTicket => KerberosProblem::NoTicket,
        Refusal::NoServiceName => KerberosProblem::NoServiceName,
        Refusal::Unreachable => KerberosProblem::NoKdc,
        Refusal::Skew => KerberosProblem::Skew,
        // Waits until asked, like a password: a domain may count each try.
        Refusal::Denied => KerberosProblem::AccountLocked,
        Refusal::Refused => KerberosProblem::TicketRefused,
        Refusal::Other(code) => {
            log::info!("ews: the system can't sign in with this computer's session (its code: {code:#x})");
            KerberosProblem::BadAnswer
        }
    }
}

/// Whether the domain refused the session for `host` not long ago.
fn denied_lately(host: &str) -> bool {
    calls().denied.get(host).is_some_and(|at| at.elapsed() < DENIED_FOR)
}

/// The user asks for an account to be signed in (Send / Receive, its settings saved or checked): the
/// domain is asked again, for the hosts of its server's site and of its address's.
pub(crate) fn asked_again(account: &quatrelle_model::AccountConfig) {
    use quatrelle_model::addr::trust::site;
    let ews = account.ews.as_deref().map(|u| site(&negotiate::host_of(u))).unwrap_or_default();
    let own = account.email.rsplit_once('@').map(|(_, d)| site(d)).unwrap_or_default();
    calls().denied.retain(|host, _| {
        let of = site(host);
        of != ews && of != own
    });
}

/// A sign-in under way with the session's ticket, waiting for the server's answer.
pub(crate) struct Session {
    host: String,
    /// `None` once a call was left behind with it.
    logon: Option<Logon>,
}

impl Session {
    /// The first token for `HTTP/<host>`, tied to the TLS connection by `binding`.
    fn begin(host: &str, binding: Option<Vec<u8>>) -> std::result::Result<(Session, Zeroizing<Vec<u8>>), KerberosProblem> {
        if denied_lately(host) {
            return Err(KerberosProblem::AccountLocked);
        }
        let name = host.to_string();
        let begun = called(host, move || Logon::begin(&name, binding.as_deref()))?;
        if begun.as_ref().is_err_and(|r| *r == Refusal::Denied) {
            calls().denied.insert(host.to_string(), Instant::now());
        }
        let (logon, token) = begun.map_err(problem)?;
        Ok((Session { host: host.to_string(), logon: Some(logon) }, token))
    }

    /// The server's answer given to the system: `None` when the server proved who it is, else the
    /// token it wants next. One longer than any ticket isn't given to it.
    fn answer(&mut self, token: Vec<u8>) -> std::result::Result<Option<Zeroizing<Vec<u8>>>, KerberosProblem> {
        if token.is_empty() || token.len() > LONGEST {
            return Err(KerberosProblem::TicketRefused);
        }
        let Some(mut logon) = self.logon.take() else { return Err(KerberosProblem::NoKdc) };
        let (logon, next) = called(&self.host, move || {
            let next = logon.answer(&token);
            (logon, next)
        })?;
        self.logon = Some(logon);
        next.map_err(problem)
    }

    /// The answer that came with a success: the server's proof, when it sends one, must be good
    /// and the exchange over. One that sends none is taken (grommunio's doesn't): its certificate said
    /// who it is, and a relay would carry a proof as well.
    fn proved(&mut self, answer: Answer) -> std::result::Result<(), KerberosProblem> {
        match answer {
            Answer::None => Ok(()),
            Answer::Token(t) => match self.answer(t)? {
                None => Ok(()),
                Some(_) => Err(KerberosProblem::TicketRefused),
            },
            Answer::Unreadable => Err(KerberosProblem::TicketRefused),
        }
    }
}

/// What the server's `WWW-Authenticate: Negotiate` carries.
enum Answer {
    None,
    Token(Vec<u8>),
    /// Something that isn't a token: an answer that doesn't verify.
    Unreadable,
}

impl Answer {
    fn of(headers: &[(String, String)]) -> Answer {
        let values: Vec<String> =
            headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate")).map(|(_, v)| v.trim().to_string()).collect();
        let said = crate::http::challenges(&values)
            .iter()
            .filter(|c| c.scheme.eq_ignore_ascii_case("negotiate"))
            .find_map(|c| c.param("").filter(|t| !t.is_empty()).map(str::to_string));
        match said {
            None => Answer::None,
            Some(t) => unb64(&t).filter(|t| !t.is_empty()).map_or(Answer::Unreadable, Answer::Token),
        }
    }
}

/// The session's ticket goes over a secure connection only: said before anything is sent.
pub(in crate::exchange::ews) fn secure_only(url: &str) -> Result<()> {
    let u = crate::http::Url::parse(url)?;
    // The tests' servers under a name of their own are in plain HTTP on this computer; 127.0.0.1
    // isn't let through.
    #[cfg(test)]
    let secure = u.https || crate::stream::in_test_loopback(&u.host);
    #[cfg(not(test))]
    let secure = u.https;
    if secure { Ok(()) } else { Err(NetError::Refused("signing in with this computer's session needs an https address".into())) }
}

/// An error of such an account's, as it's told: never one that asks for a password.
pub(in crate::exchange::ews) fn said(e: NetError) -> NetError {
    match e {
        NetError::Kerberos(p) => NetError::Session(p),
        NetError::Auth(m) => NetError::Refused(m),
        e => e,
    }
}

impl Client {
    /// Whether this client signs in with this computer's session.
    pub(in crate::exchange::ews) fn with_session(&self) -> bool {
        self.kerberos.as_ref().is_some_and(|k| k.session)
    }

    /// The sign-in: `req` sent whole on the challenge's connection with the session's token, again
    /// with each token the server asks for next, [`TOKENS`] at most. A refused ticket is an error
    /// here, so nothing else is tried after it.
    pub(super) fn session(
        &self,
        req: &Request,
        signing: &mut Option<SigningIn>,
    ) -> std::result::Result<(Response, Option<Verdict>), (NetError, bool)> {
        let failed = |p| (NetError::Session(p), false);
        // The token goes with its request: nothing has to wait for this sign-in, nor for the system.
        *signing = None;
        let binding = self.conn.borrow().as_ref().and_then(|k| k.conn.channel_binding());
        let (mut session, mut token) = Session::begin(&negotiate::host_of(&self.url), binding).map_err(failed)?;
        for _ in 0..TOKENS {
            let resp = self.send_on_conn(&req.clone().header("Authorization", &scheme_header("Negotiate", &token)), false)?;
            let answer = Answer::of(&resp.headers);
            if resp.status != 401 {
                if let Err(p) = session.proved(answer) {
                    // Whoever answered didn't prove to be the server: the connection isn't kept.
                    *self.conn.borrow_mut() = None;
                    return Err(failed(p));
                }
                if (200..300).contains(&resp.status) {
                    self.set_signed_in();
                    return Ok((resp, Some(Verdict::Took)));
                }
                return Ok((resp, None));
            }
            let Answer::Token(asked) = answer else { break };
            match session.answer(asked).map_err(failed)? {
                Some(next) => token = next,
                None => break,
            }
        }
        log::info!("ews: the server refused the ticket of this computer's session (401)");
        Err(failed(KerberosProblem::TicketRefused))
    }
}

/// The token of a streaming connection's sign-in ([`super::stream_token`]).
pub(super) fn stream_token(c: &Client, conn: &crate::http::Conn) -> Result<(Zeroizing<String>, KerberosPending)> {
    let (session, token) = Session::begin(&negotiate::host_of(&c.url), conn.channel_binding()).map_err(NetError::Session)?;
    Ok((scheme_header("Negotiate", &token), KerberosPending::Session(Box::new(session))))
}

/// The stream's answer head read: the server's proof checked. A 401 (the server wants another
/// token, which a stream has no second request for, or refuses this one) ends the notifications,
/// not the account's sync: mail is looked for at intervals, and they're asked for again later.
pub(super) fn stream_answered(mut session: Session, status: u16, headers: &[(String, String)]) -> Result<()> {
    if status == 401 {
        return Err(NetError::Refused("the server didn't take this computer's session for its notifications".into()));
    }
    session.proved(Answer::of(headers)).map_err(NetError::Session)
}

#[cfg(test)]
mod tests;
