// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The KDC exchanges of a Kerberos sign-in, as `sspi`'s `NetworkClient`: TCP only, to the
//! account's confirmed controllers in their order, each exchange bounded (connect 5 s, I/O
//! 10 s, answer 256 Kio at most, refused on its 4-byte length prefix before allocating, 8
//! exchanges at most per Exchange connection), and every request to an address outside the
//! confirmed list refused whatever its scheme — that is what keeps the promise "only the
//! confirmed controllers are contacted", even when `sspi` looks for another realm itself.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use sspi::network_client::{NetworkClient, NetworkProtocol};
use sspi::{Error, ErrorKind, NetworkRequest};

use super::replies::Replies;
use super::{KdcSeen, KrbErrorSeen, krb_error_code};

/// Connecting to a KDC waits at most this long.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// One exchange (write the request, read the answer) waits at most this long.
const IO_TIMEOUT: Duration = Duration::from_secs(10);
/// An answer is at most this many bytes; its 4-byte length prefix is refused past this before
/// anything is allocated for it.
const MAX_ANSWER: usize = 256 * 1024;
/// Exchanges with a KDC at most per connection to Exchange: the AS in two steps, one retry
/// after a clock skew, then the TGS.
const MAX_EXCHANGES: usize = 8;
/// Resolving a controller's name waits at most this long (it runs on its own thread, so a
/// resolver that hangs can't hold the exchange).
const RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);
/// One exchange has an absolute deadline, re-read before every read: a controller that answers
/// one byte at a time can't hold it past this.
const EXCHANGE_DEADLINE: Duration = Duration::from_secs(15);
/// One `send` (all the confirmed controllers tried in turn) has an absolute cap on top.
pub(super) const SEND_DEADLINE: Duration = Duration::from_secs(30);
/// All the exchanges of one sign-in (one client), counted from the first: a confirmed
/// controller that answers each one slowly can't hold the identity's lock for eight sends.
const OVERALL_DEADLINE: Duration = Duration::from_secs(45);
/// A controller's name resolved to several addresses is tried at this many of them at most, in
/// the resolver's order (an IPv6 address first on a machine without an IPv6 route, then its
/// IPv4 one), until one takes the connection.
const MAX_ADDRESSES: usize = 4;

/// The TGS-REQ's application tag, 12 (`0x6c`); an AS-REQ's is 10 (`0x6a`).
const TGS_REQ_TAG: u8 = 0x6c;

/// One connection's KDC client: where to reach the confirmed controllers, and what was seen.
pub struct KdcClient {
    kdcs: Vec<(String, u16)>,
    state: Mutex<State>,
    /// The raw answers of the exchange in progress, for the service ticket's cache.
    replies: Mutex<Replies>,
    timeouts: (Duration, Duration),
    exchange_deadline: Duration,
    /// [`OVERALL_DEADLINE`], or a test's.
    overall_deadline: Duration,
    resolve_timeout: Duration,
    resolver: Resolver,
}

/// How a controller's name becomes addresses (the system's, except in the tests).
type Resolver = std::sync::Arc<dyn Fn(&str, u16) -> std::io::Result<Vec<SocketAddr>> + Send + Sync>;

fn system_resolver(host: &str, port: u16) -> std::io::Result<Vec<SocketAddr>> {
    (host, port).to_socket_addrs().map(|i| i.take(64).collect())
}

struct State {
    exchanges: usize,
    reached: bool,
    error: Option<KrbErrorSeen>,
    /// When the first exchange started: all of them end by [`OVERALL_DEADLINE`] after it.
    started: Option<Instant>,
}

impl KdcClient {
    /// The confirmed controllers, as `kdc_target` read them, in their saved order.
    pub fn new(kdcs: Vec<(String, u16)>) -> Self {
        KdcClient {
            kdcs,
            state: Mutex::new(State { exchanges: 0, reached: false, error: None, started: None }),
            replies: Mutex::new(Replies::default()),
            timeouts: (CONNECT_TIMEOUT, IO_TIMEOUT),
            exchange_deadline: EXCHANGE_DEADLINE,
            overall_deadline: OVERALL_DEADLINE,
            resolve_timeout: RESOLVE_TIMEOUT,
            resolver: std::sync::Arc::new(system_resolver),
        }
    }

    /// The tests swap the resolver and its timeout, to prove a hung resolver is let go.
    #[cfg(test)]
    pub(crate) fn with_resolver(mut self, timeout: Duration, resolver: Resolver) -> Self {
        self.resolve_timeout = timeout;
        self.resolver = resolver;
        self
    }

    /// The tests set shorter timeouts, so a silent KDC doesn't hold them for 10 s.
    #[cfg(test)]
    pub(crate) fn with_timeouts(mut self, connect: Duration, io: Duration) -> Self {
        self.timeouts = (connect, io);
        self
    }

    /// The tests set a shorter absolute deadline, so a trickling KDC doesn't hold them for 15 s.
    #[cfg(test)]
    pub(crate) fn with_exchange_deadline(mut self, d: Duration) -> Self {
        self.exchange_deadline = d;
        self
    }

    /// The tests set a shorter deadline for all the exchanges, so a slow KDC doesn't hold them
    /// for 45 s.
    #[cfg(test)]
    pub(crate) fn with_overall_deadline(mut self, d: Duration) -> Self {
        self.overall_deadline = d;
        self
    }

    /// The first confirmed controller as a `tcp://host:port` URL, for `sspi`'s
    /// `KdcResolution::KdcUrl`, which stops it looking for the account's realm itself.
    pub fn kdc_url(&self) -> String {
        match self.kdcs.first() {
            // An IPv6 literal is written in brackets in a URL (`tcp://[2001:db8::1]:88`); the
            // saved host is without them.
            Some((h, p)) => {
                if h.contains(':') {
                    format!("tcp://[{h}]:{p}")
                } else {
                    format!("tcp://{h}:{p}")
                }
            }
            None => String::new(),
        }
    }

    /// What this connection saw of its KDC exchanges so far.
    pub fn seen(&self) -> KdcSeen {
        let st = self.lock();
        KdcSeen { exchanges: st.exchanges, reached: st.reached, error: st.error }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The raw answers noted since the last call (or the start), which are no longer kept
    /// here: whatever the sign-in's outcome, the caller takes them, so nothing stays behind.
    pub(crate) fn take_replies(&self) -> Replies {
        std::mem::take(&mut *self.replies.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// One exchange with the next confirmed controller that answers. `sspi` frames the KDC
    /// messages itself (a 4-byte big-endian length prefix), so the request is written as it is
    /// and the answer is returned with its prefix, as `sspi` reads it; the prefix is refused
    /// before allocating when it announces more than [`MAX_ANSWER`].
    fn exchange(&self, host: &str, port: u16, data: &[u8], deadline: Instant, wrote: &mut bool) -> sspi::Result<Vec<u8>> {
        let (connect_timeout, io_timeout) = self.timeouts;
        let to = |e: &str| Error::new(ErrorKind::NoAuthenticatingAuthority, format!("KDC {host}:{port}: {e}"));
        // The absolute deadline, re-read before every step: what's left of it caps each wait.
        let left = |to: &dyn Fn(&str) -> Error| -> sspi::Result<Duration> {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(to("the exchange ran out of time"));
            }
            Ok(left)
        };
        // A wait the deadline cut (its time was what was left, under the I/O timeout) is said
        // as such: the system's own words for a timed-out read differ (`EAGAIN` on Linux and
        // macOS, `WSAETIMEDOUT` on Windows).
        let timed_out = |e: &std::io::Error| matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
        let failed = |e: &std::io::Error, cut: bool| if cut && timed_out(e) { to("the exchange ran out of time") } else { to(&format!("{e}")) };
        // The name resolution runs on a detached thread (owned values, the result back through
        // a channel), so a resolver that hangs is let go at its timeout: the thread isn't joined.
        let addrs: Vec<SocketAddr> = match host.parse::<std::net::IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => {
                let (tx, rx) = std::sync::mpsc::channel();
                let (name, resolver) = (host.to_string(), self.resolver.clone());
                std::thread::spawn(move || {
                    let _ = tx.send(resolver(&name, port));
                });
                let wait = left(&to)?.min(self.resolve_timeout);
                rx.recv_timeout(wait).map_err(|_| to("resolving its name timed out"))?.map_err(|e| to(&format!("its name doesn't resolve: {e}")))?
            }
        };
        // Each address in turn until one takes the connection: nothing is written before, so
        // a request (an AS-REQ included) is still sent once at most.
        let mut connected: Option<TcpStream> = None;
        let mut refused: Option<Error> = None;
        for addr in addrs.iter().take(MAX_ADDRESSES) {
            match TcpStream::connect_timeout(addr, left(&to)?.min(connect_timeout)) {
                Ok(s) => {
                    connected = Some(s);
                    break;
                }
                Err(e) => refused = Some(to(&format!("{e}"))),
            }
        }
        let Some(mut s) = connected else {
            return Err(refused.unwrap_or_else(|| to("its name doesn't resolve")));
        };
        s.set_write_timeout(Some(left(&to)?.min(io_timeout))).map_err(|e| to(&format!("{e}")))?;
        s.write_all(data).map_err(|e| to(&format!("{e}")))?;
        *wrote = true;
        let mut prefix = [0u8; 4];
        let mut got = 0;
        while got < prefix.len() {
            let wait = left(&to)?;
            s.set_read_timeout(Some(wait.min(io_timeout))).map_err(|e| to(&format!("{e}")))?;
            match s.read(&mut prefix[got..]) {
                Ok(0) => return Err(to("closed before answering")),
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    // A controller that read the request and then said nothing until the
                    // timeout is let go: the next one may be tried (within the send's
                    // deadline), as Windows and MIT do — an AS-REQ included. One that closed
                    // on us may have processed it, so `wrote` stays set.
                    if got == 0 && timed_out(&e) {
                        *wrote = false;
                    }
                    return Err(failed(&e, wait < io_timeout));
                }
            }
        }
        let n = u32::from_be_bytes(prefix) as usize;
        if n > MAX_ANSWER {
            return Err(to(&format!("answers {n} bytes, over the {MAX_ANSWER} cap")));
        }
        let mut answer = Vec::with_capacity(n + 4);
        answer.extend_from_slice(&prefix);
        answer.resize(n + 4, 0);
        // The body is read in pieces, the absolute deadline re-read before each: a controller
        // sending one byte every few seconds is cut off at the deadline, not held for a read
        // timeout per byte.
        let mut got = 4;
        while got < answer.len() {
            let wait = left(&to)?;
            s.set_read_timeout(Some(wait.min(io_timeout))).map_err(|e| to(&format!("{e}")))?;
            match s.read(&mut answer[got..]) {
                Ok(0) => return Err(to("closed in the middle of its answer")),
                Ok(k) => got += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(failed(&e, wait < io_timeout)),
            }
        }
        Ok(answer)
    }
}

impl NetworkClient for KdcClient {
    fn send(&self, request: &NetworkRequest) -> sspi::Result<Vec<u8>> {
        // TCP only, and only to an address of the confirmed list: whatever scheme `sspi` asks
        // for (its own realm discovery may propose `udp`, `http`…), anything outside the list
        // is refused without a connection opened.
        if request.protocol != NetworkProtocol::Tcp {
            return Err(Error::new(ErrorKind::InvalidParameter, "the KDC is reached over TCP only"));
        }
        // `url`'s `host_str` keeps an IPv6 literal's brackets; the saved host has none.
        let host = request.url.host_str().unwrap_or_default().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        let port = request.url.port_or_known_default().unwrap_or(88);
        if !self.kdcs.iter().any(|(h, p)| *h == host && *p == port) {
            return Err(Error::new(ErrorKind::NoAuthenticatingAuthority, format!("the KDC {host}:{port} is not one the account confirmed")));
        }
        let overall = {
            let mut st = self.lock();
            if st.exchanges >= MAX_EXCHANGES {
                return Err(Error::new(ErrorKind::NoAuthenticatingAuthority, format!("more than {MAX_EXCHANGES} KDC exchanges for this connection")));
            }
            let started = *st.started.get_or_insert_with(Instant::now);
            let overall = started.checked_add(self.overall_deadline);
            if overall.is_some_and(|o| Instant::now() >= o) {
                return Err(Error::new(ErrorKind::NoAuthenticatingAuthority, "the KDC exchanges ran out of time"));
            }
            st.exchanges += 1;
            overall
        };
        let from_tgs = request.data.get(4) == Some(&TGS_REQ_TAG);
        // A send has its own cap, within what is left of the sign-in's.
        let send_deadline = overall.map_or(Instant::now() + SEND_DEADLINE, |o| o.min(Instant::now() + SEND_DEADLINE));
        let mut last: Option<Error> = None;
        for (host, port) in &self.kdcs {
            if Instant::now() >= send_deadline {
                last = Some(Error::new(ErrorKind::NoAuthenticatingAuthority, "the KDC exchanges ran out of time"));
                break;
            }
            let mut wrote = false;
            match self.exchange(host, *port, &request.data, send_deadline.min(Instant::now() + self.exchange_deadline), &mut wrote) {
                Ok(answer) => {
                    let mut st = self.lock();
                    st.reached = true;
                    // A KRB-ERROR's code is kept only until an exchange succeeds: a later
                    // failure (say the AP-REP check) must not be read through a stale code
                    // (e.g. a skew the client already corrected).
                    let body = answer.get(4..).unwrap_or(&answer);
                    let code = krb_error_code(body);
                    match code {
                        Some(code) => st.error = Some(KrbErrorSeen { code, from_tgs }),
                        None => st.error = None,
                    }
                    drop(st);
                    // The answer is noted (its size is already capped above) for the ticket's
                    // cache; the AS-REP and TGS-REP come back wiped when taken.
                    self.replies.lock().unwrap_or_else(PoisonError::into_inner).note(body, code);
                    return Ok(answer);
                }
                Err(e) => {
                    last = Some(e);
                    // Two cases, said as they are. A controller that stayed silent until the
                    // timeout after reading the request is let go (`wrote` reset in
                    // `exchange`) and the next one is tried, AS-REQ included — as Windows does,
                    // which Outlook relies on; the proof it carries may count as one failed
                    // pre-authentication at each. A request written whole whose controller
                    // then closed or cut its answer goes to the next one only if it is a
                    // TGS-REQ (a ticket, not a proof of the password, counting for no
                    // lockout): an AS-REQ there may have been processed, and each failed
                    // pre-authentication counts toward locking the account, so it never goes
                    // to a second controller.
                    if wrote && !from_tgs {
                        break;
                    }
                }
            }
        }
        // `reached` is not reset: a controller that answered earlier (even with a KRB-ERROR)
        // keeps it set, so the failure is mapped from the error code, not read as unreachable.
        Err(last.unwrap_or_else(|| Error::new(ErrorKind::NoAuthenticatingAuthority, "no confirmed KDC answered")))
    }
}

#[cfg(test)]
mod tests;
