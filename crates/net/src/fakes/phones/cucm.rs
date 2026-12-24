// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A telephone exchange of the tests' own, over TLS, written from what Cisco's *SIP Line Messaging
//! Guide* says of CUCM's: it knows a telephone by its certificate and its digest user, keeps one
//! contact a telephone (not `*`), sends the message waiting light as a line registers, and an
//! `INVITE` without a body. It can also refuse, fall silent, hang up or send anything at all.
//!
//! The digest is worked out here on its own, so that a mistake in Quatrelle's isn't made twice.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use md5::{Digest, Md5};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, DigitallySignedStruct, DistinguishedName, ServerConfig, ServerConnection, SignatureScheme};

use super::super::Stop;
use crate::phone::sip::{Message, Reader, Start, address, param};

/// The server's name in its certificate, and the telephone it knows.
pub(crate) const HOST: &str = "cucm.example";
pub(crate) const LINE: &str = "2001";
pub(crate) const USER: &str = "quatrelle-test";
pub(crate) const PASSWORD: &str = "s3cret-digest";
const REALM: &str = "ccmsipline";

/// How it behaves.
#[derive(Clone)]
pub(crate) struct Manners {
    /// TLS 1.2 at most, as older ones.
    pub tls12: bool,
    /// The certificate it was given for the telephone; none: it doesn't ask for one.
    pub knows: Option<Vec<u8>>,
    pub qop: bool,
    /// The first answer to a challenge is found too old.
    pub stale: bool,
    pub least: u32,
    /// The answer to a registration whose password is right: `404 Not Found`, and a warning.
    pub refuses: Option<(u16, &'static str, &'static str)>,
    /// Sent as soon as a line is registered: `METHOD`, and headers.
    pub sends: Vec<(&'static str, &'static str)>,
    /// Sent in place of an answer to the first registration.
    pub raw: Option<Vec<u8>>,
    pub silent: bool,
    /// Asks something as soon as the handshake is over, the end of it once it is spoken to.
    pub speaks_first: bool,
    /// Hangs up in the handshake, on the first registration, or once registered.
    pub hangs_up: Option<HangsUp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HangsUp {
    /// Once it has asked for a certificate, before the end of what says who it is (TLS 1.2).
    Halfway,
    /// Once it has said who it is, before the handshake is over (TLS 1.2).
    Unfinished,
    AtFirst,
    Registered,
}

impl Default for Manners {
    fn default() -> Manners {
        Manners {
            tls12: true,
            knows: None,
            qop: false,
            stale: false,
            least: 60,
            refuses: None,
            sends: vec![("NOTIFY", "Event: message-summary")],
            raw: None,
            silent: false,
            speaks_first: false,
            hangs_up: None,
        }
    }
}

/// What it was told, and who is registered.
#[derive(Default)]
pub(crate) struct Told {
    /// Every message, by its first line; an answer to its own requests is `METHOD status`.
    pub lines: Vec<String>,
    /// The bytes themselves.
    pub bytes: Vec<u8>,
    /// Each line's contact.
    pub registered: BTreeMap<String, String>,
    /// How many times a line was registered and taken back.
    pub came: usize,
    pub left: usize,
    pub connections: usize,
}

pub(crate) struct Cucm {
    pub port: u16,
    /// Its own certificate, self-signed (DER).
    pub certificate: Vec<u8>,
    pub told: Arc<Mutex<Told>>,
    _stop: Stop,
}

/// Its certificate and key: made once a run.
fn own() -> &'static (Vec<u8>, Vec<u8>) {
    static OWN: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    OWN.get_or_init(|| {
        let id = quatrelle_smime::made::self_signed(HOST, 30, crate::worker::now(), &mut rand_core::UnwrapErr(getrandom::SysRng)).unwrap();
        (id.certificate().to_vec(), id.key.clone())
    })
}

pub(crate) fn serve(manners: Manners) -> Cucm {
    let (certificate, key) = own().clone();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key));
    serve_as(manners, vec![CertificateDer::from(certificate)], key)
}

pub(crate) fn serve_as(manners: Manners, chain: Vec<CertificateDer<'static>>, key: PrivateKeyDer<'static>) -> Cucm {
    let versions: &[&rustls::SupportedProtocolVersion] = if manners.tls12 { &[&rustls::version::TLS12] } else { &[&rustls::version::TLS13] };
    let builder = ServerConfig::builder_with_provider(crate::stream::kx::provider()).with_protocol_versions(versions).unwrap();
    let builder = match &manners.knows {
        Some(known) => builder.with_client_cert_verifier(Arc::new(Knows(known.clone()))),
        None => builder.with_no_client_auth(),
    };
    let certificate = chain[0].to_vec();
    let config = Arc::new(builder.with_single_cert(chain, key).unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Stop::new(&listener);
    let (done, told) = (stop.flag(), Arc::new(Mutex::new(Told::default())));
    let shared = told.clone();
    std::thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            if done.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            let (config, manners, told) = (config.clone(), manners.clone(), shared.clone());
            std::thread::spawn(move || {
                let last = sock.try_clone();
                let _ = session(sock, config, &manners, &told);
                if let Ok(sock) = last {
                    leave(sock);
                }
            });
        }
    });
    Cucm { port, certificate, told, _stop: stop }
}

/// The one certificate it takes.
#[derive(Debug)]
struct Knows(Vec<u8>);

impl ClientCertVerifier for Knows {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(&self, own: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: UnixTime) -> Result<ClientCertVerified, rustls::Error> {
        if own[..] == self.0[..] {
            Ok(ClientCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer))
        }
    }

    fn verify_tls12_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &crate::stream::kx::provider().signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &crate::stream::kx::provider().signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        crate::stream::kx::provider().signature_verification_algorithms.supported_schemes()
    }
}

/// Nothing more to say, and what still comes read to its end: a connection closed on words not read is
/// broken off, and Windows then drops what the other side had been told and hadn't read, such as why its
/// certificate was refused.
fn leave(mut sock: TcpStream) {
    let _ = sock.shutdown(std::net::Shutdown::Write);
    let _ = sock.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = io::copy(&mut sock, &mut io::sink());
}

fn session(sock: TcpStream, config: Arc<ServerConfig>, manners: &Manners, told: &Mutex<Told>) -> io::Result<()> {
    sock.set_read_timeout(Some(Duration::from_secs(60)))?;
    told.lock().unwrap().connections += 1;
    let mut tls = rustls::StreamOwned::new(ServerConnection::new(config).map_err(io::Error::other)?, sock);
    if let Some(when @ (HangsUp::Halfway | HangsUp::Unfinished)) = manners.hangs_up {
        return first_words(&mut tls.conn, &mut tls.sock, when == HangsUp::Halfway);
    }
    let mut owed = Vec::new();
    if manners.speaks_first {
        while tls.conn.is_handshaking() {
            tls.conn.complete_io(&mut tls.sock)?;
        }
        let phone = Message::request("REGISTER", "sip:x").with("Contact", "<sip:2001@192.0.2.7>");
        owed = request("OPTIONS", "Accept: application/sdp", &phone).write();
        let rest = owed.split_off(owed.len() / 2);
        tls.write_all(&std::mem::replace(&mut owed, rest))?;
    }
    let mut reader = Reader::default();
    let mut nonces = 0;
    let mut buf = [0u8; 4096];
    loop {
        let n = tls.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        told.lock().unwrap().bytes.extend_from_slice(&buf[..n]);
        tls.write_all(&std::mem::take(&mut owed))?;
        reader.push(&buf[..n]);
        while let Some(m) = reader.next().map_err(|e| io::Error::other(format!("{e:?}")))? {
            let first = match &m.start {
                Start::Request { method, uri } => format!("{method} {uri} expires {}", m.only("Expires").unwrap_or("-")),
                Start::Response { status, .. } => format!("{} {status}", m.cseq().map_or("?", |(_, method)| method)),
            };
            let before = {
                let mut told = told.lock().unwrap();
                told.lines.push(first);
                told.lines.len()
            };
            let Start::Request { method, .. } = &m.start else { continue };
            if manners.silent {
                continue;
            }
            if manners.hangs_up == Some(HangsUp::AtFirst) {
                return Ok(());
            }
            if let Some(raw) = manners.raw.as_ref().filter(|_| before == 1) {
                tls.write_all(raw)?;
                continue;
            }
            assert_eq!(method, "REGISTER", "a check only registers");
            let (answer, registered) = register(&m, manners, &mut nonces, told);
            tls.write_all(&answer.write())?;
            if registered {
                for (method, header) in &manners.sends {
                    tls.write_all(&request(method, header, &m).write())?;
                }
                if manners.hangs_up == Some(HangsUp::Registered) {
                    return Ok(());
                }
            }
        }
    }
}

/// Its first words in TLS 1.2, and no more: `cut`, without the last of them, `ServerHelloDone`, which a
/// client waits for to look at the certificate.
fn first_words(tls: &mut ServerConnection, sock: &mut TcpStream, cut: bool) -> io::Result<()> {
    while !tls.wants_write() {
        tls.read_tls(sock)?;
        tls.process_new_packets().map_err(io::Error::other)?;
    }
    let (mut flight, mut said) = (Vec::new(), Vec::new());
    while tls.wants_write() {
        tls.write_tls(&mut flight)?;
    }
    if !cut {
        return sock.write_all(&flight);
    }
    // Records of the handshake: their kind, a version, a length, and what they carry.
    let mut rest = &flight[..];
    while let [22, _, _, a, b, after @ ..] = rest {
        let (carried, next) = after.split_at(usize::from(u16::from_be_bytes([*a, *b])));
        said.extend_from_slice(carried);
        rest = next;
    }
    let said = said.strip_suffix(&[14, 0, 0, 0]).expect("ServerHelloDone ends it");
    let mut record = vec![22, 3, 3];
    record.extend(u16::try_from(said.len()).unwrap().to_be_bytes());
    record.extend_from_slice(said);
    sock.write_all(&record)
}

fn answer(m: &Message, status: u16, reason: &str) -> Message {
    let mut a = Message { start: Start::Response { status, reason: reason.into() }, headers: Vec::new(), body: Vec::new() };
    for name in ["Via", "From", "To", "Call-ID", "CSeq"] {
        a = a.with(name, m.only(name).unwrap());
    }
    a.with("Server", "Cisco-CUCM15.0")
}

/// Its answer to a registration, and whether a line was just registered.
fn register(m: &Message, manners: &Manners, nonces: &mut u32, told: &Mutex<Told>) -> (Message, bool) {
    let challenge = |nonces: &mut u32, stale: &str| {
        *nonces += 1;
        let qop = if manners.qop { ",qop=\"auth\"" } else { "" };
        answer(m, 401, "Unauthorized")
            .with("WWW-Authenticate", format!("Digest realm=\"{REALM}\",nonce=\"nonce-{nonces}\"{qop}{stale},algorithm=MD5"))
    };
    let Some(auth) = m.only("Authorization") else { return (challenge(nonces, ""), false) };
    if manners.stale && *nonces == 1 {
        return (challenge(nonces, ",stale=true"), false);
    }
    if !right(auth, *nonces, manners.qop) {
        return (challenge(nonces, ""), false);
    }
    if let Some((status, reason, warning)) = manners.refuses {
        return (answer(m, status, reason).with("Warning", format!("399 {HOST} \"{warning}\"")), false);
    }
    let contact = m.only("Contact").unwrap();
    let line = address(m.only("To").unwrap()).to_string();
    let Ok(expires) = m.only("Expires").unwrap().parse::<u32>() else { return (answer(m, 400, "Bad Request"), false) };
    if contact == "*" {
        return (answer(m, 400, "Bad Request").with("Warning", format!("399 {HOST} \"Invalid Contact\"")), false);
    }
    let mut told = told.lock().unwrap();
    if expires == 0 {
        // The same contact as the registration's, or nothing is taken back.
        if told.registered.get(&line).is_some_and(|c| c == contact) {
            told.registered.remove(&line);
            told.left += 1;
        }
        return (answer(m, 200, "OK"), false);
    }
    if expires < manners.least {
        return (answer(m, 423, "Interval Too Brief").with("Min-Expires", manners.least.to_string()), false);
    }
    told.registered.insert(line, contact.to_string());
    told.came += 1;
    let ok = answer(m, 200, "OK").with("Contact", format!("{contact};expires={expires}")).with("Expires", expires.to_string());
    (ok, true)
}

fn right(auth: &str, nonce: u32, qop: bool) -> bool {
    let md5 = |t: String| Md5::digest(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect::<String>();
    // Its parameters read as a contact's: after a first element, each from `;`.
    let auth = format!("x;{}", auth.trim_start_matches("Digest ").replace(", ", ";"));
    let get = |name: &str| param(&auth, name).unwrap_or_default().to_string();
    let (a1, a2) = (md5(format!("{USER}:{REALM}:{PASSWORD}")), md5(format!("REGISTER:{}", get("uri"))));
    let nonce = format!("nonce-{nonce}");
    let response = if qop { md5(format!("{a1}:{nonce}:{}:{}:auth:{a2}", get("nc"), get("cnonce"))) } else { md5(format!("{a1}:{nonce}:{a2}")) };
    get("username") == USER && get("nonce") == nonce && get("response") == response && get("uri").starts_with("sip:")
}

/// A request of its own to the telephone just registered.
fn request(method: &str, header: &str, registered: &Message) -> Message {
    let to = address(registered.only("Contact").unwrap());
    let (name, value) = header.split_once(": ").unwrap();
    let mut m = Message::request(method, to)
        .with("Via", "SIP/2.0/TLS 192.0.2.1:5061;branch=z9hG4bKcucm1")
        .with("From", format!("\"Zoe\" <sip:2002@{HOST}>;tag=77"))
        .with("To", format!("<{to}>"))
        .with("Call-ID", "cucm-1")
        .with("CSeq", format!("101 {method}"))
        .with("Max-Forwards", "70")
        .with(name, value);
    if value == "message-summary" {
        m = m.with("Content-Type", "application/simple-message-summary");
        m.body = b"Messages-Waiting: no\r\n".to_vec();
    }
    m
}

/// A CUCM with one line, for other crates' tests.
#[cfg_attr(test, allow(dead_code))]
pub struct CucmSample {
    pub port: u16,
    /// Its own certificate, self-signed (DER).
    pub certificate: Vec<u8>,
    pub line: &'static str,
    pub user: &'static str,
    pub password: &'static str,
    /// What nothing said about it may carry.
    pub private: Vec<&'static str>,
    told: Arc<Mutex<Told>>,
    _stop: Stop,
}

impl CucmSample {
    /// How many times a line was registered, and taken back.
    // Asked by other crates' tests only (the CLI's), which build this with `fakes`.
    #[cfg_attr(not(feature = "fakes"), allow(dead_code))]
    pub fn registered(&self) -> (usize, usize) {
        let told = self.told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (told.came, told.left)
    }
}

/// Start a CUCM that knows the telephone holding the certificate `phone` (DER).
#[cfg_attr(test, allow(dead_code))]
pub fn cucm_sample(phone: Vec<u8>) -> CucmSample {
    let Cucm { port, certificate, told, _stop } = serve(Manners { knows: Some(phone), ..Manners::default() });
    CucmSample {
        port,
        certificate,
        line: LINE,
        user: USER,
        password: PASSWORD,
        private: vec![HOST, LINE, USER, PASSWORD, "127.0.0.1", "nonce", "Authorization", "response="],
        told,
        _stop,
    }
}
