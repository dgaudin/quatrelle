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
}

impl KdcClient {
    /// The confirmed controllers, as `kdc_target` read them, in their saved order.
    pub fn new(kdcs: Vec<(String, u16)>) -> Self {
        KdcClient {
            kdcs,
            state: Mutex::new(State { exchanges: 0, reached: false, error: None }),
            replies: Mutex::new(Replies::default()),
            timeouts: (CONNECT_TIMEOUT, IO_TIMEOUT),
            exchange_deadline: EXCHANGE_DEADLINE,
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
        let addr = addrs.into_iter().next().ok_or_else(|| to("its name doesn't resolve"))?;
        let mut s = TcpStream::connect_timeout(&addr, left(&to)?.min(connect_timeout)).map_err(|e| to(&format!("{e}")))?;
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
        {
            let mut st = self.lock();
            if st.exchanges >= MAX_EXCHANGES {
                return Err(Error::new(ErrorKind::NoAuthenticatingAuthority, format!("more than {MAX_EXCHANGES} KDC exchanges for this connection")));
            }
            st.exchanges += 1;
        }
        let from_tgs = request.data.get(4) == Some(&TGS_REQ_TAG);
        let send_deadline = Instant::now() + SEND_DEADLINE;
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
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex as StdMutex};

    /// A KDC of the tests: accepts `connections` connections, reads one framed message on each,
    /// answers `answer` framed the same way (or does what `mode` says).
    fn fake_kdc(answer: Vec<u8>, connections: Arc<StdMutex<usize>>) -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut s) = conn else { continue };
                *connections.lock().unwrap() += 1;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_err() {
                    continue;
                }
                let n = u32::from_be_bytes(prefix) as usize;
                let mut req = vec![0u8; n.min(MAX_ANSWER)];
                if s.read_exact(&mut req).is_err() {
                    continue;
                }
                let n = u32::try_from(answer.len()).unwrap();
                if s.write_all(&n.to_be_bytes()).is_ok() {
                    let _ = s.write_all(&answer);
                }
            }
        });
        port
    }

    /// A KDC that answers a huge length prefix, then closes.
    fn huge_length_kdc() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut s) = conn else { continue };
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_err() {
                    continue;
                }
                let n = u32::from_be_bytes(prefix) as usize;
                let mut req = vec![0u8; n.min(MAX_ANSWER)];
                if s.read_exact(&mut req).is_err() {
                    continue;
                }
                let _ = s.write_all(&0x7fff_ffffu32.to_be_bytes());
            }
        });
        port
    }

    /// A KDC that accepts and stays silent.
    fn silent_kdc() -> u16 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(s) = conn else { continue };
                std::thread::spawn(move || {
                    let mut buf = [0u8; 64];
                    let mut s = s;
                    let _ = s.read(&mut buf);
                    std::thread::sleep(Duration::from_secs(30));
                });
            }
        });
        port
    }

    /// One `KRB-ERROR` with this code, as the wire sends it.
    fn krb_error(code: u32) -> Vec<u8> {
        use picky_asn1::date::GeneralizedTime;
        use picky_asn1::restricted_string::IA5String;
        use picky_asn1::wrapper::{
            ExplicitContextTag0, ExplicitContextTag1, ExplicitContextTag4, ExplicitContextTag5, ExplicitContextTag6, ExplicitContextTag9,
            ExplicitContextTag10, ExplicitContextTag12, IntegerAsn1, OctetStringAsn1, Optional,
        };
        use picky_krb::constants::types::KRB_ERROR_MSG_TYPE;
        use picky_krb::data_types::{KerberosStringAsn1, KerberosTime, Microseconds, PrincipalName, Realm};
        use picky_krb::messages::{KrbError, KrbErrorInner};
        let now = time::OffsetDateTime::now_utc();
        let e = KrbError::from(KrbErrorInner {
            pvno: ExplicitContextTag0::from(IntegerAsn1::from(vec![5])),
            msg_type: ExplicitContextTag1::from(IntegerAsn1::from(vec![KRB_ERROR_MSG_TYPE])),
            ctime: Optional::from(None),
            cusec: Optional::from(None),
            stime: ExplicitContextTag4::from(KerberosTime::from(GeneralizedTime::from(now))),
            susec: ExplicitContextTag5::from(Microseconds::from(now.microsecond().to_be_bytes().to_vec())),
            error_code: ExplicitContextTag6::from(code),
            crealm: Optional::from(None),
            cname: Optional::from(None),
            realm: ExplicitContextTag9::from(Realm::from(IA5String::from_string("EXAMPLE.ORG".into()).unwrap())),
            sname: ExplicitContextTag10::from(PrincipalName {
                name_type: picky_asn1::wrapper::ExplicitContextTag0::from(IntegerAsn1::from(vec![1])),
                name_string: picky_asn1::wrapper::ExplicitContextTag1::from(picky_asn1::wrapper::Asn1SequenceOf::from(vec![
                    KerberosStringAsn1::from(IA5String::from_string("krbtgt".into()).unwrap()),
                ])),
            }),
            e_text: Optional::from(None),
            e_data: Optional::from(Some(ExplicitContextTag12::from(OctetStringAsn1::from(Vec::new())))),
        });
        picky_asn1_der::to_vec(&e).unwrap()
    }

    /// A KDC request as `sspi` frames it: the message with its 4-byte big-endian length prefix.
    fn request(url: &str, msg: &[u8]) -> NetworkRequest {
        framed(NetworkProtocol::Tcp, url, msg)
    }

    fn request_protocol(protocol: NetworkProtocol, url: &str) -> NetworkRequest {
        framed(protocol, url, &[0x6a, 1, 2, 3])
    }

    fn framed(protocol: NetworkProtocol, url: &str, msg: &[u8]) -> NetworkRequest {
        let mut data = (msg.len() as u32).to_be_bytes().to_vec();
        data.extend_from_slice(msg);
        NetworkRequest { protocol, url: url::Url::parse(url).unwrap(), data }
    }

    /// The answer's message, without its framing prefix.
    fn unframed(answer: &[u8]) -> &[u8] {
        answer.get(4..).unwrap_or(answer)
    }

    #[test]
    fn an_ipv6_controller_is_reached_through_brackets() {
        // The saved host is without brackets; the URL given to sspi carries them, and the
        // answer's host (with brackets) is still recognized as a confirmed controller.
        let l = TcpListener::bind("[::1]:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let answered = Arc::new(StdMutex::new(0usize));
        let counted = answered.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                use std::io::{Read, Write};
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let n = u32::from_be_bytes(prefix) as usize;
                    let mut body = vec![0u8; n];
                    if s.read_exact(&mut body).is_ok() {
                        *counted.lock().unwrap() += 1;
                        let mut answer = Vec::new();
                        answer.extend_from_slice(&prefix);
                        answer.extend_from_slice(&body);
                        let _ = s.write_all(&answer);
                    }
                }
            }
        });
        let c = KdcClient::new(vec![("::1".to_string(), port)]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
        assert_eq!(c.kdc_url(), format!("tcp://[::1]:{port}"), "the IPv6 literal is bracketed in the URL");
        c.send(&request(&c.kdc_url(), &[0x6a, 1, 2, 3])).expect("the [::1] controller is one of the confirmed list");
        assert_eq!(*answered.lock().unwrap(), 1);
        assert!(c.seen().reached);
        // An unconfirmed port on the same address is refused without a connection.
        assert!(c.send(&request(&format!("tcp://[::1]:{}", port + 1), &[0x6a, 1, 2, 3])).is_err());
    }

    #[test]
    fn a_trickling_kdc_is_cut_off_at_the_deadline() {
        // A controller that answers one byte per second: with a per-read I/O timeout alone the
        // exchange could be held for one timeout per byte; the absolute deadline cuts it.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut msg = [0u8; 64];
                let _ = s.read(&mut msg);
                for b in 0..40u8 {
                    if s.write_all(&[b]).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
            .with_timeouts(Duration::from_millis(500), Duration::from_secs(60))
            .with_exchange_deadline(Duration::from_secs(2));
        let start = std::time::Instant::now();
        let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).unwrap_err();
        let held = start.elapsed();
        assert!(held < Duration::from_secs(10), "the exchange was held {held:?} past the 2 s deadline");
        assert!(format!("{e}").contains("ran out of time"), "{e}");
        assert!(!c.seen().reached);
    }

    /// B3: a KRB-ERROR's code is kept only until an exchange succeeds — a later failure must
    /// not be read through a stale code.
    #[test]
    fn a_successful_exchange_clears_the_error_code() {
        let err = krb_error(37);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let answers = Arc::new(StdMutex::new(vec![err, vec![0x6b, 1, 2, 3]]));
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let n = u32::from_be_bytes(prefix) as usize;
                    let mut body = vec![0u8; n];
                    if s.read_exact(&mut body).is_ok() {
                        let answer = answers.lock().unwrap().remove(0);
                        let mut framed = (answer.len() as u32).to_be_bytes().to_vec();
                        framed.extend_from_slice(&answer);
                        let _ = s.write_all(&framed);
                    }
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)]).with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
        let url = format!("tcp://127.0.0.1:{port}");
        c.send(&request(&url, &[0x6a, 1])).expect("the KRB-ERROR answer");
        assert_eq!(c.seen().error.map(|e| e.code), Some(37), "the code was read");
        c.send(&request(&url, &[0x6a, 2])).expect("the second answer");
        assert_eq!(c.seen().error, None, "a successful exchange cleared the stale code");
    }

    #[test]
    fn only_the_saved_kdcs_are_reached() {
        let seen = Arc::new(StdMutex::new(0usize));
        let port = fake_kdc(krb_error(24), seen.clone());
        let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
        // Outside the list: refused, no connection opened anywhere.
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        let other_port = other.local_addr().unwrap().port();
        drop(other);
        assert!(c.send(&request(&format!("tcp://127.0.0.1:{other_port}"), &[0x6a, 9])).is_err());
        assert!(c.send(&request("tcp://kdc9.example.org:88", &[0x6a, 9])).is_err());
        // Another scheme towards a saved controller: refused too.
        assert!(c.send(&request_protocol(NetworkProtocol::Udp, &format!("udp://127.0.0.1:{port}"))).is_err());
        assert!(c.send(&request_protocol(NetworkProtocol::Http, &format!("http://127.0.0.1:{port}"))).is_err());
        assert_eq!(*seen.lock().unwrap(), 0, "no connection opened");
        // The saved one: answered.
        let answer = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 9])).unwrap();
        assert_eq!(krb_error_code(unframed(&answer)), Some(24));
        assert_eq!(*seen.lock().unwrap(), 1);
        assert_eq!(c.seen().error, Some(KrbErrorSeen { code: 24, from_tgs: false }));
    }

    #[test]
    fn the_next_kdc_is_tried_when_one_doesnt_answer() {
        let seen = Arc::new(StdMutex::new(0usize));
        let port = fake_kdc(krb_error(24), seen.clone());
        // A closed port first (nothing listens there), the answering one second.
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let closed_port = closed.local_addr().unwrap().port();
        drop(closed);
        let c = KdcClient::new(vec![("127.0.0.1".into(), closed_port), ("127.0.0.1".into(), port)]);
        let answer = c.send(&request(&format!("tcp://127.0.0.1:{closed_port}"), &[0x6a, 1])).unwrap();
        assert_eq!(krb_error_code(unframed(&answer)), Some(24), "the second KDC answered");
        let s = c.seen();
        assert!(s.reached && s.exchanges == 1);
    }

    #[test]
    fn a_huge_length_is_refused_before_allocating() {
        let port = huge_length_kdc();
        let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
        let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).unwrap_err();
        assert!(e.to_string().contains("cap"), "{e}");
        // 256 Kio + 1: also refused.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for conn in l.incoming() {
                let Ok(mut s) = conn else { continue };
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_err() {
                    continue;
                }
                let n = u32::from_be_bytes(prefix) as usize;
                let mut req = vec![0u8; n.min(MAX_ANSWER)];
                if s.read_exact(&mut req).is_err() {
                    continue;
                }
                let _ = s.write_all(&(MAX_ANSWER as u32 + 1).to_be_bytes());
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
        assert!(c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).is_err());
    }

    #[test]
    fn a_silent_kdc_times_out() {
        let port = silent_kdc();
        let c = KdcClient::new(vec![("127.0.0.1".into(), port)]).with_timeouts(Duration::from_millis(200), Duration::from_millis(300));
        let start = std::time::Instant::now();
        let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(5), "the test's short timeout was used: {:?}", start.elapsed());
        assert!(!c.seen().reached);
        assert!(e.to_string().contains("127.0.0.1"), "{e}");
    }

    #[test]
    fn no_more_than_eight_exchanges() {
        let seen = Arc::new(StdMutex::new(0usize));
        let port = fake_kdc(krb_error(0), seen.clone());
        let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
        for _ in 0..MAX_EXCHANGES {
            assert!(c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).is_ok());
        }
        let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1])).unwrap_err();
        assert!(e.to_string().contains("8"), "{e}");
        assert_eq!(c.seen().exchanges, MAX_EXCHANGES);
    }

    #[test]
    fn the_error_code_is_read_from_the_answer() {
        let seen = Arc::new(StdMutex::new(0usize));
        let port = fake_kdc(krb_error(24), seen.clone());
        let c = KdcClient::new(vec![("127.0.0.1".into(), port)]);
        // An answer to an AS-REQ (tag 10).
        c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 0, 0])).unwrap();
        assert_eq!(c.seen().error, Some(KrbErrorSeen { code: 24, from_tgs: false }));
        // An answer to a TGS-REQ (tag 12).
        c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6c, 0, 0])).unwrap();
        assert_eq!(c.seen().error, Some(KrbErrorSeen { code: 24, from_tgs: true }));
    }

    #[test]
    fn junk_is_not_an_error_code() {
        assert_eq!(krb_error_code(&[0x7e, 0xff, 0xff]), None);
        assert_eq!(krb_error_code(&[0x6a, 0x7e]), None, "not a KRB-ERROR");
        assert_eq!(krb_error_code(&[]), None);
        assert_eq!(krb_error_code(&krb_error(37)), Some(37));
    }
}

#[cfg(test)]
mod tour3_tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex as StdMutex};
    use std::time::Duration;

    fn request(url: &str, msg: &[u8]) -> NetworkRequest {
        let mut data = (msg.len() as u32).to_be_bytes().to_vec();
        data.extend_from_slice(msg);
        NetworkRequest { protocol: NetworkProtocol::Tcp, url: url::Url::parse(url).unwrap(), data }
    }

    /// B8: a controller that read the whole request then closed without answering may have
    /// processed it — the next confirmed controller is not tried.
    #[test]
    fn no_second_controller_after_the_request_was_written_whole() {
        use std::io::{Read, Write};
        // KDC 1: reads one framed request, then closes without answering.
        let l1 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p1 = l1.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l1.incoming().flatten() {
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let n = u32::from_be_bytes(prefix) as usize;
                    let mut body = vec![0u8; n];
                    let _ = s.read_exact(&mut body);
                    let _ = s.write_all(&[]); // nothing; close
                }
            }
        });
        // KDC 2: a normal fake that counts its requests.
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p2 = l2.local_addr().unwrap().port();
        let seen2 = Arc::new(StdMutex::new(0usize));
        let counted = seen2.clone();
        std::thread::spawn(move || {
            for s in l2.incoming().flatten() {
                *counted.lock().unwrap() += 1;
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let n = u32::from_be_bytes(prefix) as usize;
                    let mut body = vec![0u8; n];
                    if s.read_exact(&mut body).is_ok() {
                        let mut answer = Vec::new();
                        answer.extend_from_slice(&prefix);
                        answer.extend_from_slice(&body);
                        let _ = s.write_all(&answer);
                    }
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), p1), ("127.0.0.1".to_string(), p2)])
            .with_timeouts(Duration::from_millis(500), Duration::from_millis(800));
        let e = c.send(&request(&format!("tcp://127.0.0.1:{p1}"), &[0x6a, 1, 2, 3])).unwrap_err();
        assert!(format!("{e}").contains("127.0.0.1"), "{e}");
        assert_eq!(*seen2.lock().unwrap(), 0, "the second controller was never contacted after the first read the request");
    }

    /// M1: a resolver that hangs is let go at its timeout (the thread isn't joined).
    #[test]
    fn a_hung_resolver_does_not_hold_the_exchange() {
        let c = KdcClient::new(vec![("kdc.example.invalid".to_string(), 88)]).with_resolver(
            Duration::from_millis(300),
            Arc::new(|_: &str, _: u16| {
                std::thread::sleep(Duration::from_secs(8));
                Ok(Vec::new())
            }),
        );
        let start = std::time::Instant::now();
        let e = c.send(&request("tcp://kdc.example.invalid:88", &[0x6a, 1])).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(3), "held {:?} by the resolver", start.elapsed());
        assert!(format!("{e}").contains("timed out"), "{e}");
    }

    /// M1: the body of the answer under the absolute deadline: the prefix at once, then one
    /// byte per second (a read timeout alone is re-armed by every byte).
    #[test]
    fn a_kdc_trickling_the_body_is_cut_off_at_the_deadline() {
        use std::io::{Read, Write};
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut msg = [0u8; 64];
                let _ = s.read(&mut msg);
                if s.write_all(&1000u32.to_be_bytes()).is_err() {
                    continue;
                }
                for _ in 0..40 {
                    if s.write_all(&[7]).is_err() {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
            .with_timeouts(Duration::from_millis(500), Duration::from_secs(60))
            .with_exchange_deadline(Duration::from_secs(2));
        let start = std::time::Instant::now();
        let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(8), "held {:?}", start.elapsed());
        assert!(format!("{e}").contains("ran out of time"), "{e}");
    }

    /// Two controllers: the first reads the request then says nothing (or closes, when `closes`); the second answers by
    /// echoing the request and counts its connections. What `send` of a request with this tag
    /// gives, and how many requests the second one saw.
    fn first_fails_second_answers(tag: u8, closes: bool) -> (sspi::Result<Vec<u8>>, usize) {
        use std::io::{Read, Write};
        let l1 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p1 = l1.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l1.incoming().flatten() {
                std::thread::spawn(move || {
                    let mut s = s;
                    let mut buf = [0u8; 64];
                    let _ = s.read(&mut buf);
                    if !closes {
                        std::thread::sleep(Duration::from_secs(20));
                    }
                });
            }
        });
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p2 = l2.local_addr().unwrap().port();
        let seen2 = Arc::new(StdMutex::new(0usize));
        let counted = seen2.clone();
        std::thread::spawn(move || {
            for s in l2.incoming().flatten() {
                let mut s = s;
                let mut prefix = [0u8; 4];
                if s.read_exact(&mut prefix).is_ok() {
                    let mut body = vec![0u8; u32::from_be_bytes(prefix) as usize];
                    if s.read_exact(&mut body).is_ok() {
                        *counted.lock().unwrap() += 1;
                        let _ = s.write_all(&prefix);
                        let _ = s.write_all(&body);
                    }
                }
            }
        });
        let c = KdcClient::new(vec![("127.0.0.1".to_string(), p1), ("127.0.0.1".to_string(), p2)])
            .with_timeouts(Duration::from_millis(500), Duration::from_millis(400));
        let answer = c.send(&request(&format!("tcp://127.0.0.1:{p1}"), &[tag, 1, 2, 3]));
        let reached = c.seen().reached;
        assert_eq!(answer.is_ok(), reached);
        let n = *seen2.lock().unwrap();
        (answer, n)
    }

    /// A controller silent after reading the request is let go for the next one, AS-REQ included.
    #[test]
    fn a_controller_silent_after_the_request_lets_the_next_one_answer() {
        for tag in [0x6a, TGS_REQ_TAG] {
            let (answer, seen2) = first_fails_second_answers(tag, false);
            let answer = answer.expect("the second controller answered");
            assert_eq!(answer.get(4..), Some(&[tag, 1, 2, 3][..]));
            assert_eq!(seen2, 1);
        }
    }

    /// A TGS-REQ the first controller read and then closed on goes to the next one (it carries a
    /// ticket, not a proof of the password).
    #[test]
    fn a_tgs_request_a_controller_closed_on_goes_to_the_next_one() {
        let (answer, seen2) = first_fails_second_answers(TGS_REQ_TAG, true);
        assert!(answer.is_ok());
        assert_eq!(seen2, 1);
    }

    /// An AS-REQ (it carries the pre-authentication) a controller read and closed on is never
    /// sent to a second one.
    #[test]
    fn an_as_request_a_controller_closed_on_never_goes_to_the_next_one() {
        let (answer, seen2) = first_fails_second_answers(0x6a, true);
        assert!(answer.is_err());
        assert_eq!(seen2, 0, "the second controller never saw the AS-REQ");
    }

    /// A wait cut by the absolute deadline, not by the I/O timeout, says the exchange ran out
    /// of time: the system's own words for a timed-out read differ (`EAGAIN` on Linux and
    /// macOS, `WSAETIMEDOUT` on Windows), and a trickling controller's last byte may arrive
    /// just after the deadline or just before.
    #[test]
    fn a_wait_cut_by_the_deadline_says_the_exchange_ran_out_of_time() {
        use std::io::{Read, Write};
        // Silent after the request (`prefix` false), or after the length prefix (true).
        for prefix in [false, true] {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for s in l.incoming().flatten() {
                    let mut s = s;
                    let mut msg = [0u8; 64];
                    let _ = s.read(&mut msg);
                    if prefix && s.write_all(&1000u32.to_be_bytes()).is_err() {
                        continue;
                    }
                    std::thread::sleep(Duration::from_secs(5));
                }
            });
            let c = KdcClient::new(vec![("127.0.0.1".to_string(), port)])
                .with_timeouts(Duration::from_millis(500), Duration::from_secs(60))
                .with_exchange_deadline(Duration::from_millis(700));
            let e = c.send(&request(&format!("tcp://127.0.0.1:{port}"), &[0x6a, 1, 2, 3])).unwrap_err();
            assert!(format!("{e}").contains("ran out of time"), "prefix {prefix}: {e}");
        }
    }
}
