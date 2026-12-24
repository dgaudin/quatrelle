// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The TLS connection to a telephone exchange, and what it showed: the version and cipher, the
//! server's certificates, whether it wants one of ours.
//!
//! The server is recognised by the usual roots ([`crate::stream`]) or by what the person gives: the
//! authority that signed its certificate, or that certificate itself. A CUCM's is often
//! self-signed, and for another name than the one typed: it is taken when it is the one given, byte
//! for byte, and in date, and the difference of name is then said, not refused. Through an authority
//! the name must be right. The handshake's signature is always checked, so a copy of the certificate
//! isn't enough; there is no way to take any certificate.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{ResolvesClientCert, verify_server_name};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::sign::CertifiedKey;
use rustls::{AlertDescription, CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme};

use crate::stream::sock::Sock;
use crate::stream::{Timed, kx, nothing_yet, refused_hello, trust};

/// The largest file of certificates read, and the most certificates in it.
pub const TRUST_MAX: usize = 256 * 1024;
const TRUSTED_MAX: usize = 32;
/// The most certificates of the server's kept.
const SHOWN_MAX: usize = 8;
/// The most reads of what a server that hung up had said.
const LAST_WORDS: usize = 8;
/// How long a read waits before the clock is looked at again.
const SLICE: Duration = Duration::from_millis(200);

/// What a server is recognised by.
#[derive(Clone, Debug)]
pub enum Trust {
    /// The roots every connection of Quatrelle's trusts.
    Usual,
    /// These alone: the server's own certificate, or authorities.
    Given(Vec<CertificateDer<'static>>),
}

impl Trust {
    /// The certificates of a file, in PEM or DER.
    pub fn given(file: &[u8]) -> Result<Trust, &'static str> {
        const NONE: &str = "no certificate in this file (PEM or DER)";
        if file.len() > TRUST_MAX {
            return Err("too large for a file of certificates");
        }
        let found: Vec<_> = if file.windows(10).any(|w| w == b"-----BEGIN") {
            CertificateDer::pem_slice_iter(file)
                .take(TRUSTED_MAX)
                .collect::<Result<_, _>>()
                .map_err(|_| "a certificate in this file can't be read")?
        } else {
            vec![CertificateDer::from(file.to_vec())]
        };
        if found.is_empty() {
            return Err(NONE);
        }
        if found.iter().any(|c| RootCertStore::empty().add(c.clone()).is_err() || quatrelle_smime::cert::info(c).is_err()) {
            return Err("a certificate in this file can't be read");
        }
        Ok(Trust::Given(found))
    }
}

/// How the server's certificate was judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// None was shown.
    None,
    /// An authority trusted vouches for it, for this name.
    Vouched,
    /// The very certificate given; whether it is for the name typed.
    Same { named: bool },
    /// Not taken.
    Refused(Problem),
}

/// Why a certificate isn't taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Nobody trusted vouches for it.
    Unknown,
    /// For other names.
    Name,
    Expired,
    NotYet,
    /// This computer distrusts it.
    Distrusted,
    /// It can't be read, or can't be a server's.
    Unusable,
}

/// What a connection showed.
#[derive(Clone, Debug)]
pub struct Shown {
    pub version: Option<&'static str>,
    pub cipher: Option<String>,
    /// The server's certificate and those it sent with it.
    pub chain: Vec<Vec<u8>>,
    pub verdict: Verdict,
    /// It signed this very handshake with that certificate's key: a copy of a certificate is anyone's.
    pub signed: bool,
    /// The server asked for a certificate of ours.
    pub asks: bool,
}

impl Shown {
    /// Whether the server said who it is, all it says of it in a handshake, and is taken for that.
    pub fn recognised(&self) -> bool {
        self.signed && matches!(self.verdict, Verdict::Vouched | Verdict::Same { .. })
    }
}

/// Why there is no connection, or no more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lost {
    /// The server said why, in TLS's words.
    Alert(AlertDescription),
    /// Its certificate wasn't taken ([`Shown::verdict`]).
    Certificate,
    /// Closed without a word.
    Closed,
    Late,
    /// It refused what Quatrelle offers, or takes only what Quatrelle doesn't.
    Refused,
    /// It doesn't speak TLS.
    NotTls,
    Other,
}

/// What the checks saw as the handshake went.
#[derive(Debug, Default)]
struct Seen {
    chain: Vec<Vec<u8>>,
    verdict: Option<Verdict>,
    signed: bool,
    asks: bool,
}

/// The server's certificate judged, and remembered.
#[derive(Debug)]
struct Judge {
    usual: Arc<dyn ServerCertVerifier>,
    given: Vec<CertificateDer<'static>>,
    seen: Arc<Mutex<Seen>>,
}

impl Judge {
    fn verdict(&self, own: &CertificateDer<'_>, others: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Verdict {
        if self.given.iter().any(|g| g[..] == own[..]) {
            return same(own, name, now);
        }
        match self.usual.verify_server_cert(own, others, name, ocsp, now) {
            Ok(_) => Verdict::Vouched,
            Err(e) => Verdict::Refused(problem(&e)),
        }
    }

    /// The handshake's signature, judged, and remembered when it holds.
    fn signed(&self, judged: Result<HandshakeSignatureValid, rustls::Error>) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).signed = judged.is_ok();
        judged
    }
}

/// The very certificate given: in date, and one that isn't distrusted here.
fn same(own: &CertificateDer<'_>, name: &ServerName<'_>, now: UnixTime) -> Verdict {
    if trust::distrusted().contains(&own[..]) {
        return Verdict::Refused(Problem::Distrusted);
    }
    let Ok(info) = quatrelle_smime::cert::info(own) else { return Verdict::Refused(Problem::Unusable) };
    let now = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    if now < info.not_before {
        Verdict::Refused(Problem::NotYet)
    } else if now > info.not_after {
        Verdict::Refused(Problem::Expired)
    } else {
        Verdict::Same { named: ParsedCertificate::try_from(own).is_ok_and(|c| verify_server_name(&c, name).is_ok()) }
    }
}

fn problem(e: &rustls::Error) -> Problem {
    use CertificateError as C;
    match e {
        rustls::Error::InvalidCertificate(c) => match c {
            C::Expired | C::ExpiredContext { .. } => Problem::Expired,
            C::NotValidYet | C::NotValidYetContext { .. } => Problem::NotYet,
            C::NotValidForName | C::NotValidForNameContext { .. } => Problem::Name,
            C::Revoked => Problem::Distrusted,
            C::UnknownIssuer | C::BadSignature => Problem::Unknown,
            // A self-signed authority's, shown as a server's: nobody vouches for it either.
            C::Other(_) => Problem::Unknown,
            _ => Problem::Unusable,
        },
        _ => Problem::Unusable,
    }
}

impl ServerCertVerifier for Judge {
    fn verify_server_cert(
        &self,
        own: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let verdict = self.verdict(own, others, name, ocsp, now);
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.chain = std::iter::once(own).chain(others).take(SHOWN_MAX).map(|c| c.to_vec()).collect();
        seen.verdict = Some(verdict.clone());
        match verdict {
            Verdict::Vouched | Verdict::Same { .. } => Ok(ServerCertVerified::assertion()),
            Verdict::None | Verdict::Refused(_) => Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure)),
        }
    }

    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signed(self.usual.verify_tls12_signature(m, c, d))
    }

    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.signed(self.usual.verify_tls13_signature(m, c, d))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.usual.supported_verify_schemes()
    }
}

/// Our certificate, given when it is asked for, and the asking remembered.
#[derive(Debug)]
struct Ours {
    own: Option<Arc<CertifiedKey>>,
    seen: Arc<Mutex<Seen>>,
}

impl ResolvesClientCert for Ours {
    fn resolve(&self, _authorities: &[&[u8]], _schemes: &[SignatureScheme]) -> Option<Arc<CertifiedKey>> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).asks = true;
        self.own.clone()
    }

    fn has_certs(&self) -> bool {
        self.own.is_some()
    }
}

/// Quatrelle's own certificate and key, ready to be shown.
#[derive(Clone, Debug)]
pub struct Own(Arc<CertifiedKey>);

impl Own {
    /// `certificate` and its PKCS #8 `key`, both DER; an error if they don't go together.
    pub fn new(certificate: Vec<u8>, key: &[u8]) -> Result<Own, &'static str> {
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec()));
        CertifiedKey::from_der(vec![CertificateDer::from(certificate)], key, &kx::provider())
            .map(|c| Own(Arc::new(c)))
            .map_err(|_| "the certificate and the key can't be used together")
    }
}

/// A connection, its server recognised.
pub struct Connection {
    tls: ClientConnection,
    sock: Sock,
    /// Read already, and given back.
    early: Vec<u8>,
}

/// Speak TLS over `sock` with `host`, recognised by `trust`, showing `own` if asked: what it showed,
/// and the connection once it is recognised and the handshake over, by `until`.
pub fn open(sock: TcpStream, host: &str, trust: &Trust, own: Option<&Own>, until: Instant) -> (Shown, Result<Connection, Lost>) {
    let seen = Arc::new(Mutex::new(Seen::default()));
    let mut shown = Shown { version: None, cipher: None, chain: Vec::new(), verdict: Verdict::None, signed: false, asks: false };
    let Some(mut tls) = client(host, trust, own, &seen) else { return (shown, Err(Lost::Other)) };
    let done = sock.try_clone().and_then(|s| handshake(&mut tls, &mut Timed::new(s, until)));
    shown.version = match tls.protocol_version() {
        Some(rustls::ProtocolVersion::TLSv1_3) => Some("TLS 1.3"),
        Some(rustls::ProtocolVersion::TLSv1_2) => Some("TLS 1.2"),
        _ => None,
    };
    shown.cipher = tls.negotiated_cipher_suite().and_then(|s| s.suite().as_str().map(|n| n.replace("TLS13_", "TLS_")));
    let seen = std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner));
    shown.chain = seen.chain;
    shown.signed = seen.signed;
    shown.asks = seen.asks;
    shown.verdict = seen.verdict.unwrap_or(Verdict::None);
    let refused = matches!(shown.verdict, Verdict::Refused(_));
    let opened =
        done.map_err(|e| if refused { Lost::Certificate } else { lost(&e) }).map(|()| Connection { tls, sock: Sock(sock), early: Vec::new() });
    (shown, opened)
}

fn client(host: &str, trust: &Trust, own: Option<&Own>, seen: &Arc<Mutex<Seen>>) -> Option<ClientConnection> {
    let name = ServerName::try_from(host.to_string()).ok()?;
    let (roots, given) = match trust {
        Trust::Usual => (trust::root_store(crate::stream::system_roots(), trust::distrusted()), Vec::new()),
        Trust::Given(certs) => {
            let mut roots = RootCertStore::empty();
            roots.add_parsable_certificates(certs.iter().cloned());
            (roots, certs.clone())
        }
    };
    let usual = trust::verifier(roots, Arc::clone(trust::distrusted())).ok()?;
    let judge = Judge { usual, given, seen: Arc::clone(seen) };
    let ours = Ours { own: own.map(|o| Arc::clone(&o.0)), seen: Arc::clone(seen) };
    let mut config = ClientConfig::builder_with_provider(kx::provider())
        .with_safe_default_protocol_versions()
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(judge))
        .with_client_cert_resolver(Arc::new(ours));
    config.kx_selector = &kx::WithX25519;
    // Each connection stands alone: one resumed would show no certificate.
    config.resumption = rustls::client::Resumption::disabled();
    ClientConnection::new(Arc::new(config), name).ok()
}

fn handshake(tls: &mut ClientConnection, sock: &mut (impl Read + Write)) -> io::Result<()> {
    let Err(ended) = shaken(tls, sock) else { return Ok(()) };
    // A server that refuses our certificate says so and closes, while the rest is still being sent.
    for _ in 0..LAST_WORDS {
        if lost(&ended) != Lost::Closed || tls.read_tls(sock).unwrap_or_default() == 0 {
            break;
        }
        tls.process_new_packets().map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    }
    Err(ended)
}

fn shaken(tls: &mut ClientConnection, sock: &mut (impl Read + Write)) -> io::Result<()> {
    while tls.is_handshaking() {
        tls.complete_io(sock)?;
    }
    // Ours may be left to send, the last of the handshake.
    while tls.wants_write() {
        tls.write_tls(sock)?;
    }
    Ok(())
}

/// Why a connection ended.
pub fn lost(e: &io::Error) -> Lost {
    use rustls::Error as E;
    match e.get_ref().and_then(|inner| inner.downcast_ref::<E>()) {
        Some(E::AlertReceived(a)) => Lost::Alert(*a),
        Some(E::PeerIncompatible(_)) => Lost::Refused,
        Some(E::InvalidMessage(_)) => Lost::NotTls,
        Some(_) => Lost::Other,
        None if e.kind() == io::ErrorKind::TimedOut || nothing_yet(e) => Lost::Late,
        None if refused_hello(e) || e.kind() == io::ErrorKind::BrokenPipe => Lost::Closed,
        None => Lost::Other,
    }
}

/// What a wait on the connection gave.
#[derive(Debug, PartialEq, Eq)]
pub enum Came {
    Nothing,
    Bytes(Vec<u8>),
    /// The server's proper goodbye, or the end of the connection.
    End(Lost),
}

impl Connection {
    /// What the server sent, waited for no longer than a moment: the socket is read once, so a
    /// record that trickles in doesn't hold it.
    pub fn wait(&mut self) -> Came {
        if !self.early.is_empty() {
            return Came::Bytes(std::mem::take(&mut self.early));
        }
        match self.read() {
            Ok(came) => came,
            Err(e) if nothing_yet(&e) || matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => Came::Nothing,
            Err(e) => Came::End(lost(&e)),
        }
    }

    /// Bytes [`Connection::wait`] gave, for it to give again.
    pub fn give_back(&mut self, bytes: Vec<u8>) {
        self.early = bytes;
    }

    fn read(&mut self) -> io::Result<Came> {
        self.sock.0.set_read_timeout(Some(SLICE))?;
        let n = self.tls.read_tls(&mut self.sock)?;
        let state = self.tls.process_new_packets().map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let mut bytes = vec![0; state.plaintext_bytes_to_read()];
        if !bytes.is_empty() {
            io::Read::read_exact(&mut self.tls.reader(), &mut bytes)?;
        }
        Ok(if !bytes.is_empty() {
            Came::Bytes(bytes)
        } else if n == 0 || state.peer_has_closed() {
            Came::End(Lost::Closed)
        } else {
            Came::Nothing
        })
    }

    /// Send bytes, by `until`.
    pub fn send(&mut self, bytes: &[u8], until: Instant) -> Result<(), Lost> {
        let mut send = || -> io::Result<()> {
            let mut timed = Timed::new(self.sock.0.try_clone()?, until);
            self.tls.writer().write_all(bytes)?;
            while self.tls.wants_write() {
                self.tls.write_tls(&mut timed)?;
            }
            Ok(())
        };
        send().map_err(|e| lost(&e))
    }

    /// Say goodbye and close.
    pub fn close(mut self) {
        self.tls.send_close_notify();
        let _ = self.send(&[], Instant::now() + Duration::from_secs(2));
    }

    /// This end's address, and the server's.
    pub fn ends(&self) -> Option<(std::net::SocketAddr, std::net::SocketAddr)> {
        Some((self.sock.0.local_addr().ok()?, self.sock.0.peer_addr().ok()?))
    }
}

#[cfg(test)]
mod tests;
