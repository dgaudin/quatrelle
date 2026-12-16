// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Client Push's channel: a WebSocket to the address its server announced (on the account's own
//! server, [`push_endpoints_of`](super::push_endpoints_of)), over the account's TLS, certificates
//! checked as for every connection of the account ([`stream::tls`]). It is held by a thread of its
//! own, behind a fence: tungstenite reads what the server says, and a panic in it ends the
//! channel and is said, nothing more.
//!
//! The channel opens within a bound (its offer, its token, the connection, the upgrade, the
//! sign-in), signs in with an empty name then the token, and reads in short slices, so a stop is
//! seen at once. A message or a frame is at most [`MAX_MESSAGE`] long: past it the channel is
//! closed. Only `notify_notification` and `notify_file` count, and each only raises its flag:
//! a wake is said when the flag was down, so a burst wakes the worker once until it takes the
//! flag. A channel silent for too long is ended. The token never passes through tungstenite,
//! whose trace writes the frames it sends: its frame is written here.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use quatrelle_model::NextcloudError;
use quatrelle_model::job::Secret;
use tungstenite::client::client_with_config;
use tungstenite::protocol::{Role, WebSocket, WebSocketConfig};
use tungstenite::{HandshakeError, Message};

use super::{PushEndpoints, PushOffer, PushRefused, PushSignal, WITHIN, as_http, push_signal_of};
use crate::NetError;
use crate::http::Url;
use crate::nextcloud::Nextcloud;
use crate::stream::{self, Stream, Timeouts};
use crate::worker::connect::fenced;

/// The longest message, and frame, read: Client Push says a word or two.
const MAX_MESSAGE: usize = 64 * 1024;
/// The most signals [`push_frames_of`] reads.
const MAX_SIGNALS: usize = 64;

/// The channel's bounds in time.
pub(crate) struct PushLimits {
    /// To open it: the offer, the token, the connection, the upgrade and the sign-in.
    pub(crate) open: Duration,
    /// Each read waits no longer: how soon a stop is seen.
    pub(crate) slice: Duration,
    /// Nothing heard for this long (on the worker's clock), the channel is ended.
    pub(crate) silence: Duration,
}

/// Why a channel ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PushEnd {
    /// The server doesn't offer Client Push, or at addresses that aren't used.
    NotOffered(Option<PushRefused>),
    /// The token wasn't given: its request failed (the network, a status other than 401) or its
    /// answer can't be used.
    NoToken,
    /// The channel refused the token: its first word wasn't `authenticated`.
    Refused,
    /// The token's request alone was turned down (401), as a proxy in front of Client Push may
    /// answer: the account's own requests say whether its sign-in holds.
    Denied,
    /// The account must sign in again (its capabilities were refused, 401).
    SignIn,
    /// The connection failed, was closed, or said what isn't read.
    Lost,
    /// Nothing came for [`PushLimits::silence`].
    Silent,
    /// Stopped by the worker.
    Stopped,
    /// A panic, caught at the thread's fence.
    Panicked,
}

/// What the channel tells the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PushNews {
    /// Signed in: the channel holds.
    Connected,
    /// A flag was raised ([`PushFlags`]).
    Wake,
    Ended(PushEnd),
}

/// What changed since the worker last looked: raised by the channel, taken (put down) by the
/// worker.
#[derive(Default)]
pub(crate) struct PushFlags {
    /// The notifications (`notify_notification`).
    pub(crate) notes: AtomicBool,
    /// The files (`notify_file`).
    pub(crate) files: AtomicBool,
}

/// A channel's thread, as the worker holds it.
pub(crate) struct PushRun {
    /// Raised, the channel closes within two slices, or once the request under way has ended.
    pub(crate) stop: Arc<AtomicBool>,
    pub(crate) flags: Arc<PushFlags>,
    /// Raised by the thread as it ends, before its last news: until then it may still be opening.
    pub(crate) done: Arc<AtomicBool>,
}

/// Starts the thread: offer → token → dial → auth → read. `now` is the worker's clock (silence);
/// `tell` returns false once nobody listens (the thread then ends).
pub(crate) fn spawn_channel(
    n: Nextcloud,
    limits: PushLimits,
    now: Box<dyn Fn() -> Duration + Send>,
    tell: Box<dyn Fn(PushNews) -> bool + Send>,
) -> io::Result<PushRun> {
    let run = PushRun { stop: Arc::new(AtomicBool::new(false)), flags: Arc::new(PushFlags::default()), done: Arc::new(AtomicBool::new(false)) };
    let (stop, flags, done) = (Arc::clone(&run.stop), Arc::clone(&run.flags), Arc::clone(&run.done));
    std::thread::Builder::new().name("talk-push".into()).spawn(move || {
        let channel = Channel { n: &n, limits: &limits, now: &*now, tell: &*tell, stop: &stop, flags: &flags };
        let end = fenced(|| channel.run());
        // Ended before it says so: the worker that hears it may open the next channel.
        done.store(true, Ordering::Release);
        let end = match end {
            Some(Some(end)) => end,
            // Nobody listens any more.
            Some(None) => return,
            None => PushEnd::Panicked,
        };
        // `tell` may be what panicked: said behind the fence too.
        let _ = fenced(|| tell(PushNews::Ended(end)));
    })?;
    Ok(run)
}

/// A connection to Client Push's WebSocket at `at`, made by `until`: TCP, then TLS checked as every
/// connection of the account is. Only `wss://`: `ws://` is the tests' fake's.
pub(crate) fn dial(at: &PushEndpoints, until: Instant) -> Result<Stream, NetError> {
    let http = as_http(&at.websocket).ok_or_else(|| NetError::Protocol("Client Push's address isn't a WebSocket's".into()))?;
    let url = Url::parse(&http)?;
    if !url.https {
        return plain(&url, until);
    }
    let sock = stream::tcp_within(&url.host, url.port, until)?;
    // TLS's handshake, too, waits no longer than what is left.
    let left = until.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(1), stream::IO_TIMEOUT);
    sock.set_read_timeout(Some(left))?;
    sock.set_write_timeout(Some(left))?;
    stream::tls(sock, &url.host)
}

/// A `ws://` WebSocket's connection: the tests' fake's only.
#[cfg(test)]
fn plain(url: &Url, until: Instant) -> Result<Stream, NetError> {
    Ok(Stream::Plain(stream::tcp_within(&url.host, url.port, until)?))
}

/// A `ws://` WebSocket's connection: never, the token would travel in clear text.
#[cfg(not(test))]
fn plain(_: &Url, _: Instant) -> Result<Stream, NetError> {
    Err(NetError::Protocol("Client Push's address isn't encrypted (ws://), so it isn't used".into()))
}

/// What the channel reads at most: a message, or a frame, of [`MAX_MESSAGE`] bytes. The buffers
/// stay tungstenite's own: a config it finds wrong makes `from_raw_socket` panic.
fn config() -> WebSocketConfig {
    WebSocketConfig::default().max_message_size(Some(MAX_MESSAGE)).max_frame_size(Some(MAX_MESSAGE))
}

/// The account's stream, whose read timeout (a slice) says `WouldBlock` on every system (Windows
/// says `TimedOut`): what tungstenite waits on, mid-upgrade or mid-frame, keeping what it read.
struct Sliced(Stream);

impl Read for Sliced {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf).map_err(|e| if stream::nothing_yet(&e) { io::ErrorKind::WouldBlock.into() } else { e })
    }
}

impl Write for Sliced {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

type Socket = WebSocket<Sliced>;

/// A channel's thread, its parts borrowed.
struct Channel<'a> {
    n: &'a Nextcloud,
    limits: &'a PushLimits,
    now: &'a (dyn Fn() -> Duration + Send),
    tell: &'a (dyn Fn(PushNews) -> bool + Send),
    stop: &'a AtomicBool,
    flags: &'a PushFlags,
}

impl Channel<'_> {
    /// The channel's life, from the offer to its end; `None` once nobody listens.
    fn run(&self) -> Option<PushEnd> {
        let until = Instant::now().checked_add(self.limits.open).unwrap_or_else(Instant::now);
        let mut ws = match self.open(until) {
            Ok(ws) => ws,
            Err(end) => return Some(end),
        };
        // Heard from now on: the sign-in's answer.
        let heard = (self.now)();
        if !(self.tell)(PushNews::Connected) {
            close(&mut ws);
            return None;
        }
        self.listen(&mut ws, heard)
    }

    /// Whether the opening goes on: not once stopped, nor past `until`.
    fn going_on(&self, until: Instant) -> Result<(), PushEnd> {
        if self.stop.load(Ordering::Acquire) {
            return Err(PushEnd::Stopped);
        }
        if Instant::now() >= until {
            return Err(PushEnd::Lost);
        }
        Ok(())
    }

    /// The channel signed in, by `until`: each request is given what is left, so a server that
    /// takes one and never answers holds the opening no longer than its bound.
    fn open(&self, until: Instant) -> Result<Socket, PushEnd> {
        let left = || until.saturating_duration_since(Instant::now()).clamp(Duration::from_millis(1), WITHIN);
        let at = match self.n.push_offer_in(left()) {
            Ok(PushOffer::Offered(at)) => at,
            Ok(PushOffer::NotOffered) => return Err(PushEnd::NotOffered(None)),
            Ok(PushOffer::Refused(why)) => return Err(PushEnd::NotOffered(Some(why))),
            Err(NextcloudError::SignIn) => return Err(PushEnd::SignIn),
            // The network's: tried again after the usual wait.
            Err(_) => return Err(PushEnd::Lost),
        };
        self.going_on(until)?;
        let token = match self.n.push_token_in(&at, left()) {
            Ok(token) => token,
            Err(NextcloudError::SignIn) => return Err(PushEnd::Denied),
            Err(_) => return Err(PushEnd::NoToken),
        };
        self.going_on(until)?;
        let s = dial(&at, until).map_err(|e| self.failed("couldn't be reached", &e.to_string()))?;
        let mut ws = self.upgrade(&at, s, until)?;
        self.sign_in(&mut ws, &token, until)?;
        Ok(ws)
    }

    /// A failure to open, in the log with the account's origin (never an address or the token):
    /// the connection is lost.
    fn failed(&self, what: &str, why: &str) -> PushEnd {
        let origin = Url::parse(&self.n.base).map(|u| u.origin()).unwrap_or_default();
        log::info!("nextcloud: client push at {origin} {what}: {why}");
        PushEnd::Lost
    }

    /// The WebSocket's upgrade over `s`, by `until`.
    fn upgrade(&self, at: &PushEndpoints, mut s: Stream, until: Instant) -> Result<Socket, PushEnd> {
        let timed = s.set_read_timeout(Some(self.limits.slice)).and_then(|()| s.set_write_timeout(Some(stream::IO_TIMEOUT)));
        timed.map_err(|e| self.failed("couldn't be reached", &e.to_string()))?;
        let mut step = client_with_config(at.websocket.as_str(), Sliced(s), Some(config()));
        loop {
            match step {
                Ok((ws, _)) => return Ok(ws),
                Err(HandshakeError::Interrupted(mid)) => {
                    self.going_on(until)?;
                    step = mid.handshake();
                }
                Err(HandshakeError::Failure(e)) => return Err(self.failed("didn't open its channel", &e.to_string())),
            }
        }
    }

    /// The sign-in: an empty name, the token, then the server's first word, by `until`.
    fn sign_in(&self, ws: &mut Socket, token: &Secret, until: Instant) -> Result<(), PushEnd> {
        ws.send(Message::text("")).map_err(|_| PushEnd::Lost)?;
        send_secret(ws, &token.0).map_err(|_| PushEnd::Lost)?;
        loop {
            self.going_on(until)?;
            match ws.read() {
                Ok(Message::Text(t)) if push_signal_of(&t) == PushSignal::Authenticated => return Ok(()),
                Ok(Message::Text(_)) => return Err(PushEnd::Refused),
                Ok(Message::Close(_)) => return Err(PushEnd::Lost),
                // Pings, before the word.
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if stream::nothing_yet(&e) => {}
                Err(_) => return Err(PushEnd::Lost),
            }
        }
    }

    /// Read the channel until it ends; `None` once nobody listens.
    fn listen(&self, ws: &mut Socket, mut heard: Duration) -> Option<PushEnd> {
        loop {
            if self.stop.load(Ordering::Acquire) {
                close(ws);
                return Some(PushEnd::Stopped);
            }
            if (self.now)().saturating_sub(heard) >= self.limits.silence {
                close(ws);
                return Some(PushEnd::Silent);
            }
            match ws.read() {
                Ok(Message::Text(t)) => {
                    heard = (self.now)();
                    let flag = match push_signal_of(&t) {
                        PushSignal::Notifications => Some(&self.flags.notes),
                        PushSignal::Files => Some(&self.flags.files),
                        PushSignal::Authenticated | PushSignal::Other => None,
                    };
                    if let Some(flag) = flag
                        && !flag.swap(true, Ordering::AcqRel)
                        && !(self.tell)(PushNews::Wake)
                    {
                        close(ws);
                        return None;
                    }
                }
                Ok(Message::Close(_)) => return Some(PushEnd::Lost),
                // Binary, ping, pong: heard, nothing more.
                Ok(_) => heard = (self.now)(),
                // The slice ran out: tungstenite keeps a frame begun.
                Err(tungstenite::Error::Io(e)) if stream::nothing_yet(&e) => {}
                // Too long, against the protocol, or the connection gone.
                Err(_) => return Some(PushEnd::Lost),
            }
        }
    }
}

/// `secret` as a masked frame of text (RFC 6455 §5.2), written straight to the stream: tungstenite
/// would write it in its trace with every frame it sends.
fn send_secret(ws: &mut Socket, secret: &str) -> io::Result<()> {
    let mut mask = [0u8; 4];
    getrandom::fill(&mut mask).map_err(|_| io::Error::other("no randomness for the frame's mask"))?;
    let frame = masked_text(secret.as_bytes(), mask);
    let s = ws.get_mut();
    s.write_all(&frame)?;
    s.flush()
}

/// A client's whole frame of text: its header, its length, `mask`, then `payload` masked.
fn masked_text(payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(payload.len().saturating_add(14));
    // FIN, text; then the mask's bit with the length, in 7 bits, 16 or 64.
    frame.push(0x81);
    match (u8::try_from(payload.len()), u16::try_from(payload.len())) {
        (Ok(n), _) if n < 126 => frame.push(0x80 | n),
        (_, Ok(n)) => {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&n.to_be_bytes());
        }
        _ => {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&u64::try_from(payload.len()).unwrap_or(u64::MAX).to_be_bytes());
        }
    }
    frame.extend_from_slice(&mask);
    frame.extend(payload.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
    frame
}

/// Close the channel, as best it can.
fn close(ws: &mut Socket) {
    let _ = ws.close(None);
    let _ = ws.flush();
}

/// The bytes a channel reads, replayed; what is written to it is dropped.
struct Replay<'a>(&'a [u8]);

impl Read for Replay<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Replay<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The signals `bytes` say when a channel reads them, within the channel's bounds: at most
/// [`MAX_SIGNALS`], up to the first error. For the fuzz target.
#[doc(hidden)]
pub fn push_frames_of(bytes: &[u8]) -> Vec<PushSignal> {
    let mut ws = WebSocket::from_raw_socket(Replay(bytes), Role::Client, Some(config()));
    let mut signals = Vec::new();
    while signals.len() < MAX_SIGNALS {
        match ws.read() {
            Ok(Message::Text(t)) => signals.push(push_signal_of(&t)),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    signals
}

#[cfg(test)]
mod tests;
