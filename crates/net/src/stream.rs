// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Connections: TCP with timeouts, optionally wrapped in TLS.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, StreamOwned};

use crate::{NetError, Result};
use sock::Sock;

pub(crate) mod binding;
pub mod kx;
pub mod legacy;
mod reach;
pub use reach::Reach;
#[cfg(test)]
pub(crate) use reach::resolve_in_test;
pub(crate) mod seen;
pub(crate) mod sock;
pub(crate) mod trust;
pub(crate) use trust::system_roots;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
pub const IO_TIMEOUT: Duration = Duration::from_secs(60);
/// TCP keepalive on every connection: a first probe after this long with nothing either way…
const KEEPALIVE_AFTER: Duration = Duration::from_secs(60);
/// …then one this often…
const KEEPALIVE_EVERY: Duration = Duration::from_secs(15);
/// …and the connection is given up after this many go unanswered: two minutes in all, where a
/// connection a gateway forgot waited out IDLE's ten minutes, then a minute more. The probes
/// also keep the connection fresh in a gateway's memory.
const KEEPALIVE_TRIES: u32 = 4;
/// A connection that takes longer than this is detailed in the log: where the time went.
pub const SLOW_CONNECT: Duration = Duration::from_secs(2);
/// Per-address budget while more candidates remain. With a black-holed IPv6 route each AAAA
/// record used to cost the full [`CONNECT_TIMEOUT`] before any A record was tried.
const SHORT_TRY: Duration = Duration::from_secs(3);

/// Set the first time an IPv4 address connects after an IPv6 one of the same host didn't.
static V4_LEADS: AtomicBool = AtomicBool::new(false);

/// What a connection whose deadline went by says ([`Timed`], [`tls_within`]): `TimedOut`.
pub const PAST_DEADLINE: &str = "no full answer in time";

/// A stream whose read timeout can change (IDLE waits in short slices), and its write timeout
/// (a [`Timed`] connection's writes wait no longer than its deadline).
pub trait Timeouts {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()>;
    fn set_write_timeout(&mut self, _t: Option<Duration>) -> io::Result<()> {
        Ok(())
    }
}

pub enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, Sock>>),
    /// Plain HTTP with a deadline for all of its exchange ([`Timed`]: the tests' servers).
    PlainWithin(Timed<TcpStream>),
    /// TLS spoken over a socket with a deadline ([`tls_within`]): every read and write of the
    /// socket itself, under rustls, looks at it, so a record that trickles in can't outlast it.
    TlsWithin(Box<StreamOwned<ClientConnection, Timed<TcpStream>>>),
}

impl Stream {
    /// Whether the connection is open and silent, as one kept between two requests is, without
    /// waiting: the other side hasn't closed it, nor said anything since (a goodbye, most
    /// likely). One closed a moment ago can still look open. One with a deadline is for a single
    /// exchange: never.
    pub(crate) fn quiet(&mut self) -> bool {
        let sock = match self {
            Stream::Plain(s) => s,
            Stream::Tls(s) => {
                // TLS's own goodbye may have been read with the last answer: nothing is left on
                // the socket then, which can stay open a while.
                if !s.conn.process_new_packets().is_ok_and(|io| !io.peer_has_closed() && io.plaintext_bytes_to_read() == 0) {
                    return false;
                }
                &mut s.sock.0
            }
            Stream::PlainWithin(_) | Stream::TlsWithin(_) => return false,
        };
        if sock.set_nonblocking(true).is_err() {
            return false;
        }
        let quiet = matches!(sock.peek(&mut [0u8; 1]), Err(e) if e.kind() == io::ErrorKind::WouldBlock);
        sock.set_nonblocking(false).is_ok() && quiet
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => sock::read(s, buf),
            Stream::Tls(s) => s.read(buf),
            Stream::PlainWithin(s) => s.read(buf),
            Stream::TlsWithin(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(buf),
            Stream::Tls(s) => s.write(buf),
            Stream::PlainWithin(s) => s.write(buf),
            Stream::TlsWithin(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
            Stream::PlainWithin(s) => s.flush(),
            Stream::TlsWithin(s) => s.flush(),
        }
    }
}

impl Stream {
    /// The deadline the connection was opened with, if any, no longer holds: each read and write
    /// has the usual [`IO_TIMEOUT`] from now on.
    pub fn lift_deadline(&mut self) {
        match self {
            Stream::PlainWithin(s) => s.until = None,
            Stream::TlsWithin(s) => s.sock.until = None,
            Stream::Plain(_) | Stream::Tls(_) => {}
        }
    }
}

impl Timeouts for Stream {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.set_read_timeout(t),
            Stream::Tls(s) => s.sock.0.set_read_timeout(t),
            // Each read of a connection with a deadline sets its own.
            Stream::PlainWithin(s) => s.get_ref().set_read_timeout(t),
            Stream::TlsWithin(s) => s.sock.get_ref().set_read_timeout(t),
        }
    }
    fn set_write_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        match self {
            Stream::Plain(s) => s.set_write_timeout(t),
            Stream::Tls(s) => s.sock.0.set_write_timeout(t),
            Stream::PlainWithin(s) => s.get_ref().set_write_timeout(t),
            Stream::TlsWithin(s) => s.sock.get_ref().set_write_timeout(t),
        }
    }
}

impl Timeouts for TcpStream {
    fn set_read_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, t)
    }
    fn set_write_timeout(&mut self, t: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, t)
    }
}

/// A connection with a deadline for the whole of its exchange: every read and write looks at it
/// first, and waits no longer than what is left of it (the connection's own [`IO_TIMEOUT`] still
/// holds between two bytes). Past it, `TimedOut` ([`PAST_DEADLINE`]): a server that answers a byte
/// at a time, however steadily, can't hold the connection longer than that.
pub struct Timed<S> {
    inner: S,
    /// `None` once lifted ([`Stream::lift_deadline`]).
    until: Option<Instant>,
}

impl<S> Timed<S> {
    /// The connection under the deadline.
    pub fn get_ref(&self) -> &S {
        &self.inner
    }
}

impl<S: Timeouts> Timed<S> {
    pub fn new(inner: S, until: Instant) -> Self {
        Timed { inner, until: Some(until) }
    }

    /// What is left before the deadline, at most [`IO_TIMEOUT`]; past it, the error.
    fn left(&self) -> io::Result<Duration> {
        let Some(until) = self.until else { return Ok(IO_TIMEOUT) };
        match left_until(until) {
            Some(left) => Ok(left.min(IO_TIMEOUT)),
            None => Err(past_deadline()),
        }
    }

    /// The deadline's error in place of a wait that ran into it. A wait given all the time left
    /// (less than [`IO_TIMEOUT`]) that ran out is the deadline's even when the clock still says a
    /// few milliseconds are left: a system timer can end it a tick early (Windows' is 15.6 ms).
    fn judged(&self, e: io::Error, wait: Duration) -> io::Error {
        if (nothing_yet(&e) || still_pending(&e)) && self.until.is_some_and(|until| wait < IO_TIMEOUT || left_until(until).is_none()) {
            past_deadline()
        } else {
            e
        }
    }
}

impl<S: Read + Timeouts> Read for Timed<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let wait = self.left()?;
        self.inner.set_read_timeout(Some(wait))?;
        self.inner.read(buf).map_err(|e| self.judged(e, wait))
    }
}

impl<S: Write + Timeouts> Write for Timed<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let wait = self.left()?;
        self.inner.set_write_timeout(Some(wait))?;
        self.inner.write(buf).map_err(|e| self.judged(e, wait))
    }
    fn flush(&mut self) -> io::Result<()> {
        let wait = self.left()?;
        self.inner.set_write_timeout(Some(wait))?;
        self.inner.flush().map_err(|e| self.judged(e, wait))
    }
}

/// What is left before `until`; `None` once it has come.
fn left_until(until: Instant) -> Option<Duration> {
    Some(until.saturating_duration_since(Instant::now())).filter(|left| !left.is_zero())
}

fn past_deadline() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, PAST_DEADLINE)
}

/// What every TLS connection trusts: the bundled Mozilla roots and the system's, less what the
/// system distrusts ([`trust`]).
fn tls_config() -> Result<Arc<ClientConfig>> {
    static CONFIG: OnceLock<std::result::Result<Arc<ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = trust::root_store(system_roots(), trust::distrusted());
            trust::client_config(roots, Arc::clone(trust::distrusted()))
        })
        .clone()
        .map_err(NetError::Tls)
}

/// Interleave address families (RFC 8305 §4): sort by each address's rank among those of its
/// own family, ties going to the leading family, which is the resolver's first unless
/// `prefer_v4`. Order within a family is kept.
fn attempt_order(addrs: Vec<SocketAddr>, prefer_v4: bool) -> Vec<SocketAddr> {
    let lead_is_v6 = match addrs.first() {
        Some(a) => a.is_ipv6() && !prefer_v4,
        None => return addrs,
    };
    let mut count = [0usize; 2];
    let mut ranked: Vec<(usize, bool, SocketAddr)> = addrs
        .into_iter()
        .map(|a| {
            let fam = usize::from(a.is_ipv6());
            let rank = count[fam];
            count[fam] += 1;
            (rank, a.is_ipv6() != lead_is_v6, a)
        })
        .collect();
    ranked.sort_by_key(|(rank, trailing, _)| (*rank, *trailing));
    ranked.into_iter().map(|(_, _, a)| a).collect()
}

/// Open a TCP connection, trying each resolved address in turn.
pub fn tcp(host: &str, port: u16) -> Result<TcpStream> {
    connect(host, port, Reach::Anywhere, None)
}

/// [`tcp`], connected by `until` (each address tried waits no longer than what is left).
pub fn tcp_within(host: &str, port: u16, until: Instant) -> Result<TcpStream> {
    connect(host, port, Reach::Anywhere, Some(until))
}

/// [`tcp`] to the addresses `reach` lets a connection go to, by `until` when there is one: the
/// name's addresses are checked, and only those are connected to.
pub fn tcp_reaching(host: &str, port: u16, reach: Reach, until: Option<Instant>) -> Result<TcpStream> {
    connect(host, port, reach, until)
}

/// [`tcp`] to the internet only: never this computer, its network, or a link-local address,
/// whatever the name resolves to. For what a message makes Quatrelle fetch (its pictures): a
/// picture address must not reach a router's or printer's web page, or a service on this
/// computer. Checked on the addresses connected to, so a name that resolves to one is refused.
pub fn tcp_public(host: &str, port: u16) -> Result<TcpStream> {
    connect(host, port, Reach::Internet, None)
}

/// [`tcp_public`], connected by `until`.
pub fn tcp_public_within(host: &str, port: u16, until: Instant) -> Result<TcpStream> {
    connect(host, port, Reach::Internet, Some(until))
}

/// Whether an address is on the public internet: not loopback, private (RFC 1918, IPv6 unique
/// local), link-local, shared (100.64/10), unspecified, multicast or broadcast; an IPv4 address
/// written as IPv6 is judged as itself.
pub fn is_public(ip: std::net::IpAddr) -> bool {
    use std::net::IpAddr;
    match ip {
        IpAddr::V4(v4) => {
            let [first, second, third, _] = v4.octets();
            // What the standard library already knows how to recognise…
            let named = [
                v4.is_unspecified(),
                v4.is_loopback(),
                v4.is_private(),
                v4.is_link_local(),
                v4.is_broadcast(),
                v4.is_documentation(),
                v4.is_multicast(),
            ];
            // …and the blocks it doesn't: 0/8, shared 100.64/10, IETF 192.0.0/24, reserved 240/4.
            let shared = first == 100 && (second & 0xc0) == 0x40;
            let ietf = (first, second, third) == (192, 0, 0);
            !(named.contains(&true) || first == 0 || shared || ietf || first >= 240)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first & 0xffc0) == 0xfec0
                || first == 0x2001 && v6.segments()[1] == 0x0db8)
        }
    }
}

/// A server name that doesn't resolve: almost always a mistyped or guessed one. Its words start
/// with "no server called", which an account's settings check reads as the name's fault.
pub(crate) fn no_such_server(host: &str, e: &io::Error) -> NetError {
    NetError::Io(io::Error::new(
        e.kind(),
        format!("no server called {host} could be found: check the server name in Server settings, and that this computer is online ({e})"),
    ))
}

/// Tests: host names reached on this computer (`127.0.0.1`), as a resolver would answer for them:
/// two hosts of one site (`ssl0.hoster.example` and its neighbour `vps123456.hoster.example`)
/// served by the tests' own servers. Only in the tests: names resolve as usual otherwise.
#[cfg(test)]
pub(crate) static TEST_LOOPBACK: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Tests: these names reached on this computer from now on ([`TEST_LOOPBACK`]).
#[cfg(test)]
pub(crate) fn test_loopback(hosts: &[&str]) {
    let mut names = TEST_LOOPBACK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    for host in hosts {
        if !names.iter().any(|n| n == host) {
            names.push((*host).to_string());
        }
    }
}

/// Tests: whether a name is reached on this computer ([`TEST_LOOPBACK`]).
#[cfg(test)]
pub(crate) fn in_test_loopback(host: &str) -> bool {
    TEST_LOOPBACK.lock().is_ok_and(|names| names.iter().any(|n| n.eq_ignore_ascii_case(host)))
}

fn connect(host: &str, port: u16, reach: Reach, until: Option<Instant>) -> Result<TcpStream> {
    #[cfg(test)]
    let host = if in_test_loopback(host) { "127.0.0.1" } else { host };
    let found = reach::resolve(host, port)?;
    let mut last = io::Error::new(io::ErrorKind::NotFound, format!("{host}: no address"));
    // Checked here, and connected to as checked: a second answer of the DNS is never asked.
    let reachable = reach::reachable(host, found, reach)?;
    let candidates = attempt_order(reachable, V4_LEADS.load(Ordering::Relaxed));
    let mut v6_missed = false;
    let mut left = candidates.len();
    for a in &candidates {
        left -= 1;
        let budget = if left == 0 { CONNECT_TIMEOUT } else { SHORT_TRY };
        let budget = match until {
            Some(until) => left_until(until).ok_or_else(past_deadline)?.min(budget),
            None => budget,
        };
        match TcpStream::connect_timeout(a, budget) {
            Ok(s) => {
                if v6_missed && a.is_ipv4() {
                    V4_LEADS.store(true, Ordering::Relaxed);
                }
                s.set_read_timeout(Some(IO_TIMEOUT))?;
                s.set_write_timeout(Some(IO_TIMEOUT))?;
                let _ = s.set_nodelay(true);
                keep_alive(&s);
                return Ok(s);
            }
            Err(e) => {
                v6_missed |= a.is_ipv6();
                // Said, for a connection that took long: an IPv6 route that goes nowhere cost
                // each first connection seconds (Gmail on one network, 29/10). Not for
                // what a message makes Quatrelle fetch.
                if left > 0 && reach != Reach::Internet {
                    log::info!("{host}:{port}: {a} didn't answer ({e}); the next address is tried");
                }
                last = e;
            }
        }
    }
    Err(NetError::Io(io::Error::new(last.kind(), format!("{host}:{port}: {last}"))))
}

/// Probe a connection gone quiet ([`KEEPALIVE_AFTER`]), so a dead one is found while IDLE waits.
/// Best effort: a system that won't take a setting keeps its own.
fn keep_alive(s: &TcpStream) {
    let probes = socket2::TcpKeepalive::new().with_time(KEEPALIVE_AFTER);
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "freebsd", target_os = "netbsd", windows))]
    let probes = probes.with_interval(KEEPALIVE_EVERY).with_retries(KEEPALIVE_TRIES);
    if let Err(e) = socket2::SockRef::from(s).set_tcp_keepalive(&probes) {
        log::debug!("TCP keepalive: {e}");
    }
}

/// Whether a read stopped for the read timeout set on the connection (nothing came yet) rather
/// than for the connection: Windows says that as `TimedOut`, the others as `WouldBlock`, and
/// there `TimedOut` (`ETIMEDOUT`) is the keepalive finding the connection dead.
pub fn nothing_yet(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::WouldBlock || (cfg!(windows) && e.kind() == io::ErrorKind::TimedOut)
}

/// Whether Windows ended a read as its timeout ran out by saying that it is still going on
/// (`WSA_IO_PENDING`, 997), as it does now and then in place of `TimedOut`. Taken for a wait that ran
/// out only where the connection is given up after it (what such a read may have taken is lost), or
/// where nothing was read ([`sock`]).
fn still_pending(e: &io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(997)
}

/// Wrap a TCP connection in TLS, verifying the certificate against `host`.
pub fn tls(sock: TcpStream, host: &str) -> Result<Stream> {
    secure(sock, host, None)
}

/// [`tls`] for a connection to an account's own mail server, the one the user typed or
/// confirmed, secured from the start (IMAP and POP with SSL/TLS): a server that refuses
/// Quatrelle's hello is asked once more what it takes ([`legacy`]), on the same address, and the
/// error says it ([`older_encryption`]). Not after STARTTLS (the second connection would meet
/// the plain greeting, and asking again would mean sending commands), and never for a web
/// address, a message's picture or a server found by discovery: those go through [`tls`].
pub fn tls_account_server(sock: TcpStream, host: &str) -> Result<Stream> {
    let peer = sock.peer_addr().ok();
    secure(sock, host, peer)
}

/// The handshake, finished now so certificate problems surface as TLS errors, not later I/O;
/// `ask`, the address a refused hello is asked about again ([`tls_account_server`]).
fn secure(sock: TcpStream, host: &str, ask: Option<SocketAddr>) -> Result<Stream> {
    let port = sock.peer_addr().ok().map(|a| a.port());
    let mut s = StreamOwned::new(client(host)?, Sock(sock));
    while s.conn.is_handshaking() {
        if let Err(e) = s.conn.complete_io(&mut s.sock) {
            let said = handshake_failed(host, &e);
            let ask = ask.filter(|_| refused_hello(&e));
            // The refused connection is closed before the next one opens.
            drop(s);
            let told = ask.and_then(|at| older_encryption(host, &e, legacy::Server::At(at)));
            return Err(NetError::Tls(told.unwrap_or(said)));
        }
    }
    kx::note(host, &s.conn);
    seen::note(host, port, &s.conn);
    Ok(Stream::Tls(Box::new(s)))
}

/// Whether a handshake failed as a server that refuses the hello fails it: it hung up on it,
/// answered that the two sides have nothing in common (`handshake_failure`, `protocol_version`,
/// `insufficient_security`), or chose what Quatrelle doesn't take (an older version). Not a
/// certificate refused, a timeout, or a server that doesn't speak TLS at all.
pub(crate) fn refused_hello(e: &io::Error) -> bool {
    use rustls::{AlertDescription as A, Error as E};
    match e.get_ref().and_then(|inner| inner.downcast_ref::<E>()) {
        Some(inner) => matches!(inner, E::AlertReceived(A::HandshakeFailure | A::ProtocolVersion | A::InsufficientSecurity) | E::PeerIncompatible(_)),
        None => matches!(e.kind(), io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted | io::ErrorKind::UnexpectedEof),
    }
}

/// How a refusal explained by [`legacy`] starts, before what the server chose. Its wording is
/// translated in the interface (`ui-egui`'s catalogs, `secure connection: …` before it), so it
/// holds no `: `.
pub const OLDER_ENCRYPTION: &str = "the server takes only older encryption, which Quatrelle doesn't accept; its administrator can turn on TLS 1.3, or TLS 1.2 with an ECDHE key exchange and AES-GCM or ChaCha20. Asked again with the older kinds offered too, the server chose";

/// What a server that refused the hello (`e`) takes instead, asked at `to` ([`legacy::asked`]),
/// in words: [`OLDER_ENCRYPTION`], then the version, the cipher, a DHE key's length, and the
/// server's name. `None` when it can't be told, or the server would have taken what Quatrelle
/// offers: the refusal's own words stand.
pub(crate) fn older_encryption(host: &str, e: &io::Error, to: legacy::Server<'_>) -> Option<String> {
    log::warn!("{host}: the secure connection was refused as it began ({e}); asking what the server takes");
    let what = legacy::asked(to, host)?;
    log::warn!("{host} takes {what}");
    let host: String = host.chars().filter(|c| !c.is_control()).take(253).collect();
    Some(format!("{OLDER_ENCRYPTION}: {what} ({host})"))
}

/// [`tls`] with a deadline for all of the connection's exchange, its handshake included: TLS is
/// spoken over a [`Timed`] socket, so every read and write of the socket itself looks at the
/// deadline. A TLS read waits for a whole record (16 KiB at most) and a handshake for all of its
/// messages: a deadline looked at above rustls let a record that trickled in outlast it by days.
/// Past it, `TimedOut` ([`PAST_DEADLINE`]).
pub fn tls_within(sock: TcpStream, host: &str, until: Instant) -> Result<Stream> {
    let port = sock.peer_addr().ok().map(|a| a.port());
    let mut s = StreamOwned::new(client(host)?, Timed::new(sock, until));
    while s.conn.is_handshaking() {
        if let Err(e) = s.conn.complete_io(&mut s.sock) {
            // The socket's own `TimedOut` (the deadline's, or a stall) is the network's, not TLS's.
            return Err(if left_until(until).is_none() {
                past_deadline().into()
            } else if e.kind() == io::ErrorKind::TimedOut {
                e.into()
            } else {
                NetError::Tls(handshake_failed(host, &e))
            });
        }
    }
    kx::note(host, &s.conn);
    seen::note(host, port, &s.conn);
    Ok(Stream::TlsWithin(Box::new(s)))
}

/// A TLS client for `host`, verifying its certificate against it.
fn client(host: &str) -> Result<ClientConnection> {
    let name = ServerName::try_from(host.to_string()).map_err(|e| NetError::Tls(format!("{host}: {e}")))?;
    #[cfg(test)]
    if TEST_CA_FOR.lock().is_ok_and(|hosts| hosts.iter().any(|h| h == host)) {
        let roots = trust::root_store(&[trust::test_certs::internal_ca(), seen::test_chains::root()], trust::distrusted());
        let config = trust::client_config(roots, Arc::clone(trust::distrusted())).map_err(NetError::Tls)?;
        return ClientConnection::new(config, name).map_err(|e| NetError::Tls(e.to_string()));
    }
    ClientConnection::new(tls_config()?, name).map_err(|e| NetError::Tls(e.to_string()))
}

/// The tests' own servers named here are checked against the tests' internal CA and the root of
/// [`seen::test_chains`] as well as the usual roots, so a certificate they signed for other names
/// meets the name check. Only in the tests: no exception to the checks exists otherwise.
#[cfg(test)]
pub(crate) static TEST_CA_FOR: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Whether a secure connection's failure (its words, as [`handshake_failed`] or rustls gives
/// them) is the server's certificate refused: no authority vouches for it, it's out of date, or
/// it's made out to other names. The settings check says it as a certificate to check with the
/// server's administrator, never one to be added anyway.
pub(crate) fn certificate_refused(said: &str) -> bool {
    // rustls's words for `Error::InvalidCertificate`, and [`not_for_this_name`]'s.
    said.contains("invalid peer certificate") || said.contains(CERTIFICATE_SHOWN)
}

/// How [`not_for_this_name`]'s words start, after the server's name.
const CERTIFICATE_SHOWN: &str = "The certificate ";

/// What a handshake that failed says: a certificate made out to other names says which
/// ([`not_for_this_name`]); anything else, rustls's own words.
pub(crate) fn handshake_failed(host: &str, e: &io::Error) -> String {
    use rustls::{CertificateError, Error as E};
    match e.get_ref().and_then(|inner| inner.downcast_ref::<E>()) {
        Some(E::InvalidCertificate(CertificateError::NotValidForNameContext { presented, .. })) => not_for_this_name(host, presented),
        _ => e.to_string(),
    }
}

/// A certificate made out to other names than `host`, which names them as rustls gives them
/// (`DnsName("*.mailbox.org")`): said in plain words, with what to do. A domain's own `imap.`
/// name often points at its mail service's server, whose certificate has the service's names
/// (#402). Never an exception: a certificate for another name is what an attacker would show.
fn not_for_this_name(host: &str, presented: &[String]) -> String {
    /// Names said at most, and how long each: a certificate's are the server's to choose.
    const NAMES: usize = 6;
    const LONGEST: usize = 100;
    let plain = |n: &String| {
        let n = n.strip_prefix("DnsName(\"").and_then(|n| n.strip_suffix("\")")).unwrap_or(n);
        let n = n.strip_prefix("IpAddress(").and_then(|n| n.strip_suffix(')')).unwrap_or(n);
        n.chars().filter(|c| !c.is_control()).take(LONGEST).collect::<String>()
    };
    let mut names: Vec<String> = presented.iter().take(NAMES).map(plain).collect();
    if presented.len() > NAMES {
        names.push(format!("{} more", presented.len() - NAMES));
    }
    let named = match names.split_last() {
        None => {
            return format!(
                "{CERTIFICATE_SHOWN}{host} shows names no server, so it can't be checked: ask the server's administrator for one made out to {host}"
            );
        }
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    };
    format!(
        "{CERTIFICATE_SHOWN}{host} shows is for {named}, not for {host}. Put the server name your mail service gives in \
         the account's server settings (it will be one of those), or ask {host}'s administrator for a certificate made out to it"
    )
}

#[cfg(test)]
mod tests {
    /// A server saying goodbye in TLS with its last answer, its socket left open, had that
    /// connection taken for one still open, and the next request was lost on it.
    #[test]
    fn a_tls_goodbye_read_with_the_last_answer_is_seen() {
        use super::seen::test_chains;
        use super::*;
        for goodbye in [false, true] {
            let config = rustls::ServerConfig::builder_with_provider(kx::provider())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(test_chains::under_p256(), trust::test_certs::server_key());
            let config = Arc::new(config.unwrap());
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = std::thread::spawn(move || {
                let (mut sock, _) = listener.accept().unwrap();
                let mut tls = rustls::ServerConnection::new(config).unwrap();
                while tls.is_handshaking() || tls.wants_write() {
                    tls.complete_io(&mut sock).unwrap();
                }
                tls.writer().write_all(b"ok").unwrap();
                if goodbye {
                    tls.send_close_notify();
                }
                let mut wire = Vec::new();
                while tls.wants_write() {
                    tls.write_tls(&mut wire).unwrap();
                }
                sock.write_all(&wire).unwrap();
                // Left open, whatever was said on it.
                sock
            });
            let roots = trust::root_store(&[test_chains::root()], trust::distrusted());
            let config = trust::client_config(roots, Arc::clone(trust::distrusted())).unwrap();
            let name = ServerName::try_from(test_chains::HOST).unwrap();
            let sock = tcp("127.0.0.1", port).unwrap();
            let mut s = Stream::Tls(Box::new(StreamOwned::new(ClientConnection::new(config, name).unwrap(), Sock(sock))));
            let mut answer = [0u8; 2];
            s.read_exact(&mut answer).unwrap();
            let _open = server.join().unwrap();
            assert_eq!((&answer, s.quiet()), (b"ok", !goodbye));
        }
    }

    /// What a message's pictures may reach: the internet, never this computer or its network.
    #[test]
    fn only_internet_addresses_are_public() {
        for ip in ["93.184.216.34", "8.8.8.8", "2606:4700::1111", "1.1.1.1"] {
            assert!(super::is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.1.1",
            "::ffff:127.0.0.1",
            "192.0.0.8",
            "240.0.0.1",
        ] {
            assert!(!super::is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    /// A picture address on this computer is refused, even with a server listening there.
    #[test]
    fn a_picture_on_this_computer_is_not_fetched() {
        let local = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = local.local_addr().unwrap();
        let port = address.port();
        let why = |host: &str| match super::tcp_public(host, port) {
            Ok(_) => String::from("connected"),
            Err(e) => e.to_string(),
        };
        let by_address = why("127.0.0.1");
        assert!(by_address.contains("only addresses on the internet"), "{by_address}");
        let by_name = why("localhost");
        assert!(by_name.contains("only addresses on the internet"), "a name resolving to it too: {by_name}");
        assert!(super::tcp("127.0.0.1", port).is_ok(), "the account's own servers may be anywhere");
    }

    /// A connection a gateway forgot (the office's changed over, 02/11) is found dead within two
    /// minutes: Gmail's IDLE only found out when it ended, eleven minutes on.
    #[test]
    fn connections_are_kept_alive() {
        let server = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let s = super::tcp("127.0.0.1", server.local_addr().unwrap().port()).unwrap();
        let sock = socket2::SockRef::from(&s);
        assert!(sock.keepalive().unwrap());
        #[cfg(not(windows))]
        assert_eq!(sock.tcp_keepalive_time().unwrap(), super::KEEPALIVE_AFTER);
        #[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
        {
            assert_eq!(sock.tcp_keepalive_interval().unwrap(), super::KEEPALIVE_EVERY);
            assert_eq!(sock.tcp_keepalive_retries().unwrap(), super::KEEPALIVE_TRIES);
        }
    }

    /// A certificate for other names (a domain's own `imap.` name pointing at its mail service's
    /// server, #402) says which names it's for, in plain words, and what to do; not rustls's
    /// `DnsName("*.mailbox.org")`.
    #[test]
    fn a_certificate_for_another_name_says_which_names_it_is_for() {
        use rustls::{CertificateError, Error, pki_types::ServerName};
        let wrong = |presented: Vec<String>| {
            let e = Error::InvalidCertificate(CertificateError::NotValidForNameContext {
                expected: ServerName::try_from("imap.example.org").unwrap().to_owned(),
                presented,
            });
            super::handshake_failed("imap.example.org", &std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        };
        let e = wrong(vec![r#"DnsName("*.mail.example")"#.into(), r#"DnsName("mail.example")"#.into()]);
        assert!(!e.contains("DnsName"), "{e}");
        assert!(e.contains("imap.example.org") && e.contains("*.mail.example") && e.contains("mail.example or") && e.contains("server name"), "{e}");
        assert!(wrong(Vec::new()).contains("imap.example.org"));
        // A hostile certificate's names: only so many, only so long.
        let e = wrong((0..100).map(|i| format!(r#"DnsName("{}{i}.example")"#, "a".repeat(500))).collect());
        assert!(e.len() < 2000, "{}", e.len());
    }

    /// A certificate refused is told from the other ways a secure connection fails, by rustls's
    /// words and the plain ones above: the settings check never offers to go on past one.
    #[test]
    fn a_certificate_refused_is_told_from_other_tls_failures() {
        use rustls::{CertificateError, Error, pki_types::ServerName};
        let io = |e: Error| std::io::Error::new(std::io::ErrorKind::InvalidData, e);
        let other_names = Error::InvalidCertificate(CertificateError::NotValidForNameContext {
            expected: ServerName::try_from("imap.example.org").unwrap().to_owned(),
            presented: vec![r#"DnsName("mail.example")"#.into()],
        });
        for refused in [other_names, Error::InvalidCertificate(CertificateError::UnknownIssuer), Error::InvalidCertificate(CertificateError::Expired)]
        {
            let said = super::handshake_failed("imap.example.org", &io(refused));
            assert!(super::certificate_refused(&said), "{said}");
            assert!(super::certificate_refused(&crate::NetError::Tls(said).to_string()));
        }
        let corrupt = super::handshake_failed("imap.example.org", &io(Error::InvalidMessage(rustls::InvalidMessage::InvalidContentType)));
        assert!(!super::certificate_refused(&corrupt), "{corrupt}");
        assert!(!super::certificate_refused("the server does not offer STARTTLS"));
    }

    #[test]
    fn a_server_name_that_does_not_exist_says_what_to_check() {
        // `.invalid` never resolves (RFC 2606).
        let e = super::tcp("mail.no-such-host.invalid", 995).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(e.contains("no server called mail.no-such-host.invalid") && e.contains("Server settings"), "{e}");
    }
}

#[cfg(test)]
mod attempt_order_tests {
    use super::*;

    #[test]
    fn connection_attempts_alternate_ip_versions() {
        let p = |s: &str| -> SocketAddr { s.parse().unwrap() };
        let (x1, x2, x3) = (p("198.51.100.7:993"), p("198.51.100.8:993"), p("198.51.100.9:993"));
        let (y1, y2) = (p("[2001:db8:0:1::7]:993"), p("[2001:db8:0:1::8]:993"));
        // Resolver led with AAAA: v6, v4, v6, v4, then the spare v4.
        assert_eq!(attempt_order(vec![y1, y2, x1, x2, x3], false), vec![y1, x1, y2, x2, x3]);
        // After a v6 miss, A records lead.
        assert_eq!(attempt_order(vec![y1, y2, x1, x2, x3], true), vec![x1, y1, x2, y2, x3]);
        // Resolver led with A: unchanged lead.
        assert_eq!(attempt_order(vec![x1, y1, y2], false), vec![x1, y1, y2]);
        assert_eq!(attempt_order(vec![], true), Vec::<SocketAddr>::new());
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;

    /// A socket whose read timeout always runs out at once: a system timer that lets a wait end
    /// before the time it was given, as Windows' does on its 15.6 ms tick.
    struct EarlyTimer;

    impl Read for EarlyTimer {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::WouldBlock.into())
        }
    }

    /// One that says instead that the read is still going on, as Windows' does at times.
    struct PendingTimer;

    impl Read for PendingTimer {
        fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from_raw_os_error(997))
        }
    }

    impl Timeouts for PendingTimer {
        fn set_read_timeout(&mut self, _t: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
        fn set_write_timeout(&mut self, _t: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    /// The deadline's all the same, and only on Windows, where 997 means that.
    #[test]
    fn a_wait_windows_says_is_still_going_on_is_the_deadlines() {
        let mut s = Timed::new(PendingTimer, Instant::now() + Duration::from_secs(30));
        let e = s.read(&mut [0u8; 8]).unwrap_err();
        assert_eq!(e.kind() == io::ErrorKind::TimedOut && e.to_string() == PAST_DEADLINE, cfg!(windows), "{e}");
        // One that had the connection's own time, not the deadline's, is said as it came.
        let mut s = Timed::new(PendingTimer, Instant::now() + IO_TIMEOUT * 10);
        assert_eq!(s.read(&mut [0u8; 8]).unwrap_err().raw_os_error(), Some(997));
    }

    impl Timeouts for EarlyTimer {
        fn set_read_timeout(&mut self, _t: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    /// A read given all the time left before the deadline that runs out is the deadline's, even
    /// when the clock still says a few milliseconds are left: Windows failed the handshake test
    /// with a TLS error, the read's own `TimedOut`, in place of the deadline's.
    #[test]
    fn a_wait_cut_short_by_the_timer_is_still_the_deadline() {
        let mut s = Timed::new(EarlyTimer, Instant::now() + Duration::from_secs(30));
        let e = s.read(&mut [0u8; 8]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
        assert_eq!(e.to_string(), PAST_DEADLINE);
    }

    /// A deadline further off than [`IO_TIMEOUT`]: a read that waits that long for nothing is a
    /// stalled connection, said as the system says it, not the deadline.
    #[test]
    fn a_wait_shorter_than_the_deadline_is_the_connections_own() {
        let mut s = Timed::new(EarlyTimer, Instant::now() + IO_TIMEOUT * 10);
        let e = s.read(&mut [0u8; 8]).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::WouldBlock, "{e}");
    }
}
