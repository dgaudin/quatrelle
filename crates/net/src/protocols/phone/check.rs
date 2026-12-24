// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Whether a CUCM takes Quatrelle as an encrypted telephone (`quatrelle-cli phone check`): the
//! server alone, then, with a certificate and a line, a registration that is taken back at once.
//!
//! It says what it finds a line at a time, made to be sent back as it is: neither a password nor
//! anything of a digest, and a word in the place of each name ([`words`]). The server is looked at
//! first, on a connection of its own that sends nothing but TLS; the password is asked for only once
//! the server was recognised, and nothing of a telephone goes to one that wasn't.

use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use quatrelle_model::Secret;
use quatrelle_shield::Sealed;

use super::assumed;
use super::certificate::Kept;
use super::register::{Found, Phone, Refusal, Registration, Request};
use super::tls::{self, Came, Connection, Lost, Shown, Trust, Verdict};
use words::Words;

mod said;
mod words;

#[doc(hidden)]
pub use words::fuzz_words;

/// The most addresses of a name tried, and how long each.
const ADDRESSES: usize = 6;
const CONNECT: Duration = Duration::from_secs(6);
/// How long a handshake may take, and how long the server is given to refuse what it was shown:
/// in TLS 1.3 it says so once the handshake is over.
const HANDSHAKE: Duration = Duration::from_secs(15);
const SECOND_THOUGHT: Duration = Duration::from_millis(1200);
/// How long a message may take to be sent.
const SEND: Duration = Duration::from_secs(10);

/// A server and its port, as they are typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub host: String,
    pub port: u16,
}

/// `HOST[:PORT]`, an IPv6 address in brackets when it has a port.
pub fn server_asked(text: &str) -> Option<Server> {
    let text = text.trim();
    let port_of = |p: &str| p.parse::<u16>().ok().filter(|p| *p != 0);
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        host.parse::<std::net::Ipv6Addr>().ok()?;
        (host, if after.is_empty() { assumed::SECURE_PORT } else { port_of(after.strip_prefix(':')?)? })
    } else if text.parse::<std::net::Ipv6Addr>().is_ok() {
        (text, assumed::SECURE_PORT)
    } else {
        match text.split_once(':') {
            Some((host, port)) => (host, port_of(port)?),
            None => (text, assumed::SECURE_PORT),
        }
    };
    rustls::pki_types::ServerName::try_from(host).ok()?;
    Some(Server { host: host.to_string(), port })
}

/// A line's number: digits, a `+` before them if there is one.
pub fn line_asked(text: &str) -> Option<String> {
    let text = text.trim();
    let digits = text.strip_prefix('+').unwrap_or(text);
    ((1..=24).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())).then(|| text.to_string())
}

/// A digest user's name.
pub fn user_asked(text: &str) -> Option<String> {
    let text = text.trim();
    // Without a letter or a digit it couldn't be kept out of what is printed.
    let named = text.chars().any(char::is_alphanumeric) && text.len() <= 128;
    (named && !text.contains(|c: char| c.is_control() || c == ':')).then(|| text.to_string())
}

/// A MAC address, with or without what separates its digits or `SEP` before it: its twelve digits.
pub fn device_asked(text: &str) -> Option<String> {
    let text = text.trim();
    let text = text.get(..3).filter(|p| p.eq_ignore_ascii_case("SEP")).and_then(|_| text.get(3..)).unwrap_or(text);
    let mac: String = text.chars().filter(|c| !matches!(c, ':' | '-' | '.')).collect();
    (mac.len() == 12 && mac.bytes().all(|b| b.is_ascii_hexdigit())).then(|| mac.to_ascii_uppercase())
}

/// The telephone to register.
pub struct Line {
    pub certificate: Kept,
    pub number: String,
    pub user: String,
    pub device: Option<String>,
}

/// What the check is asked for.
pub struct Asked {
    pub server: Server,
    pub trust: Trust,
    pub line: Option<Line>,
    /// Names said as they are.
    pub names: bool,
}

/// What the person does as the check goes.
pub struct Person<'a> {
    /// Asks for the digest password.
    pub password: &'a mut dyn FnMut() -> Result<Secret, String>,
    /// Raised to stop: what was registered is taken back first.
    pub stop: Arc<AtomicBool>,
    /// Up while a registration may be there.
    pub registering: Arc<AtomicBool>,
}

/// Whether the CUCM takes Quatrelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    NotKnown,
}

struct Check<'a> {
    asked: &'a Asked,
    words: Words,
    say: &'a mut dyn FnMut(&str),
    /// What to do next.
    next: String,
}

/// Run the check, saying what it finds a line at a time; an error is the person's own (no password
/// typed).
pub fn run(asked: &Asked, person: &mut Person<'_>, say: &mut dyn FnMut(&str)) -> Result<Answer, String> {
    let mut words = Words::new(asked.names);
    let Server { host, .. } = &asked.server;
    words.hide(host, "<server>");
    if host.parse::<IpAddr>().is_err() {
        // A CUCM names itself without its domain.
        words.hide(host.split('.').next().unwrap_or_default(), "<server>");
    }
    if let Some(l) = &asked.line {
        words.hide(&l.number, "<line>");
        words.hide(&l.user, "<user>");
        words.hide(&l.certificate.name, "<certificate>");
        l.device.iter().for_each(|d| words.hide(d, "<device>"));
    }
    let mut ck = Check { asked, words, say, next: String::new() };
    let answer = ck.all(person);
    person.registering.store(false, Ordering::SeqCst);
    let answer = answer?;
    let said = match answer {
        Answer::Yes => "yes",
        Answer::No => "no",
        Answer::NotKnown => "not known yet",
    };
    ck.say(format!("CUCM accepts Quatrelle as an encrypted phone: {said}"));
    let next = std::mem::take(&mut ck.next);
    ck.say(format!("next step: {next}"));
    Ok(answer)
}

impl Check<'_> {
    fn say(&mut self, line: impl AsRef<str>) {
        (self.say)(line.as_ref());
    }

    fn explain(&mut self, why: &said::Why) {
        for line in said::lines(why) {
            self.say(line);
        }
        self.next = "do what is said above after \"what to check\", then run this again".into();
    }

    fn all(&mut self, person: &mut Person<'_>) -> Result<Answer, String> {
        let Some(at) = self.server() else { return Ok(Answer::NotKnown) };
        let Some(l) = &self.asked.line else {
            self.next = "the server is ready for the next stage: set up a test phone on the CUCM and run this again with --certificate, --line and --user (docs/phone.md)".into();
            return Ok(Answer::NotKnown);
        };
        let password = (person.password)()?;
        if person.stop.load(Ordering::SeqCst) {
            return Ok(self.stopped());
        }
        let phone = Phone {
            host: bracketed(&self.asked.server.host),
            line: l.number.clone(),
            user: l.user.clone(),
            password: Sealed::from_string(password.into_string()),
            device: l.device.clone(),
        };
        Ok(self.register(at, l, phone, person))
    }

    fn stopped(&mut self) -> Answer {
        self.say("stopped by you");
        self.next = "run this again".into();
        Answer::NotKnown
    }

    // --- the server alone ---

    /// The server alone: its address once it is reached and recognised.
    fn server(&mut self) -> Option<SocketAddr> {
        let Server { host, port } = &self.asked.server;
        self.say(format!("server: {}, port {port}", self.words.name(host, "<server>")));
        let found = resolve(host, *port);
        for a in &found {
            self.words.hide(&a.ip().to_string(), "<address>");
        }
        if found.is_empty() {
            self.say("server's name: not found");
            self.next = "check the name given with --server, and that this computer is on the company's network (or its VPN)".into();
            return None;
        }
        if host.parse::<IpAddr>().is_err() {
            let inside = found.iter().filter(|a| !crate::stream::is_public(a.ip())).count();
            let shown = found.iter().map(|a| self.words.name(&a.ip().to_string(), "<address>")).collect::<Vec<_>>().join(", ");
            self.say(format!("server's name: found, {} address(es), {inside} of them private: {shown}", found.len()));
        }
        let (at, sock) = self.port(&found, *port)?;
        self.look(at, sock).then_some(at)
    }

    /// The port opened.
    fn port(&mut self, found: &[SocketAddr], port: u16) -> Option<(SocketAddr, TcpStream)> {
        let mut last = None;
        for a in found {
            let start = Instant::now();
            match TcpStream::connect_timeout(a, CONNECT) {
                Ok(s) => {
                    let _ = s.set_nodelay(true);
                    self.say(format!("port {port}: open, in {} ms", start.elapsed().as_millis()));
                    return Some((*a, s));
                }
                Err(e) => last = Some(e.kind()),
            }
        }
        let how = match last {
            Some(std::io::ErrorKind::ConnectionRefused) => "closed (refused at once: nothing listens there)",
            Some(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => "no answer (a firewall may be dropping it)",
            _ => "can't be reached (no route, or a firewall refuses it)",
        };
        self.say(format!("port {port}: {how}"));
        self.next = format!(
            "read the node's SIP Phone Secure Port (System > Cisco Unified CM), and give it with --server if it isn't {port}; see that the Cisco CallManager service runs on this node, and that the firewall lets this computer reach it; then run this again"
        );
        if port != assumed::CLEAR_PORT {
            // Opened and closed: not a byte is sent.
            let clear = found.iter().any(|a| TcpStream::connect_timeout(&SocketAddr::new(a.ip(), assumed::CLEAR_PORT), CONNECT).is_ok());
            self.say(if clear {
                "port 5060, in clear: open (nothing was sent there: Quatrelle never telephones in clear)"
            } else {
                "port 5060, in clear: closed or no answer (nothing was sent there)"
            });
        }
        None
    }

    /// The server's TLS and certificate, on a connection that shows no certificate of ours. Whether it
    /// is recognised.
    fn look(&mut self, at: SocketAddr, sock: TcpStream) -> bool {
        let host = &self.asked.server.host;
        let opened = guarded(|| {
            let (shown, conn) = tls::open(sock, host, &self.asked.trust, None, Instant::now() + HANDSHAKE);
            let finished = conn.is_ok();
            let end = match conn {
                Ok(mut c) => {
                    let refused = second_thought(&mut c);
                    c.close();
                    refused
                }
                Err(l) => Some(l),
            };
            (shown, finished, end)
        });
        let Some((shown, finished, end)) = opened else { return self.broken() };
        let begun = shown.version.is_some();
        // Without a certificate of ours, a CUCM that wants one ends the handshake: once it has said who
        // it is, never before.
        let wants_ours = shown.asks && shown.recognised() && matches!(end, Some(Lost::Alert(_) | Lost::Closed));
        let known = shown.recognised() && (finished || wants_ours);
        if let (Some(version), Some(cipher)) = (shown.version, &shown.cipher) {
            self.say(format!("encryption: {version}, {cipher}"));
        }
        if begun {
            self.say(match shown.asks {
                false => "certificate asked of Quatrelle: no",
                true if wants_ours => "certificate asked of Quatrelle: yes, and required (without one, the connection was refused)",
                true => "certificate asked of Quatrelle: yes",
            });
        }
        self.certificate(&shown);
        self.say(format!("server recognised: {}", self.judged(&shown, known)));
        if let Verdict::Refused(p) = shown.verdict {
            let given = matches!(self.asked.trust, Trust::Given(_));
            self.explain(&said::certificate(p, given));
            self.say("nothing else was sent to this server");
            return false;
        }
        match end {
            Some(l) if !known || !wants_ours && !matches!(l, Lost::Closed) => {
                self.lost(&l, false, false);
                if !begun
                    && matches!(l, Lost::Refused | Lost::Closed | Lost::Alert(_))
                    && let Some(takes) = crate::stream::legacy::asked(crate::stream::legacy::Server::At(at), host)
                {
                    self.say(format!("  asked again with older kinds of encryption, it takes: {takes}"));
                }
                false
            }
            _ => known,
        }
    }

    /// How the server was judged: `known` once it said who it is and was taken for that.
    fn judged(&self, shown: &Shown, known: bool) -> &'static str {
        match shown.verdict {
            Verdict::Refused(_) => "no",
            Verdict::Vouched | Verdict::Same { .. } if !shown.signed => "no, it doesn't have the key of the certificate it shows",
            Verdict::None => "not known (the connection ended before it had said who it is)",
            _ if !known => "not known (the connection ended before it was made)",
            Verdict::Vouched if matches!(self.asked.trust, Trust::Given(_)) => "yes, signed by the authority given with --trust",
            Verdict::Vouched => "yes, by an authority this computer trusts",
            Verdict::Same { named: true } => "yes, it is the one given with --trust",
            Verdict::Same { named: false } => {
                "yes, it is the one given with --trust (it is for another name than the server given: said, not refused)"
            }
        }
    }

    /// The server's certificate, as it is.
    fn certificate(&mut self, shown: &Shown) {
        let Some(own) = shown.chain.first() else { return };
        let host = self.asked.server.host.clone();
        let Some((info, names)) = guarded(|| {
            let info = quatrelle_smime::cert::info(own).ok()?;
            Some((info, quatrelle_smime::cert::names(own).unwrap_or_default()))
        })
        .flatten() else {
            self.say("server's certificate: can't be read");
            return;
        };
        let hidden = guarded(|| {
            for n in names.iter().chain([&info.name]) {
                self.words.hide(n, "<server>");
                self.words.hide(n.split('.').next().filter(|l| l.len() > 2 && n.parse::<IpAddr>().is_err()).unwrap_or_default(), "<server>");
            }
            self.words.hide(&info.issuer, "<issuer>");
        });
        if hidden.is_none() {
            self.say("server's certificate: its names can't be read");
            return;
        }
        let own_issuer = quatrelle_smime::cert::self_signed(own);
        let more = match shown.chain.len().saturating_sub(1) {
            0 => "no other sent with it".to_string(),
            n => format!("{n} more sent with it"),
        };
        self.say(format!("server's certificate: {}, from {} to {}, {more}", kind(&info.key), day(info.not_before), day(info.not_after)));
        // Public authorities publish what they sign: the fingerprint finds it there, its names with it.
        self.say(if own_issuer || self.asked.names {
            format!("  SHA-256 {}", info.fingerprint)
        } else {
            "  SHA-256 <fingerprint> (an authority's public records could tell the server's name by it; --names shows it)".into()
        });
        let named = |n: &str| self.words.name(n, if n.eq_ignore_ascii_case(&host) { "<server>, the one given" } else { "<another name>" });
        let subject = if info.name.is_empty() { "none".to_string() } else { named(&info.name) };
        let issuer = if own_issuer { "itself (self-signed)".to_string() } else { self.words.name(&info.issuer, "<issuer>") };
        let others = if names.is_empty() { "none".to_string() } else { names.iter().map(|n| named(n)).collect::<Vec<_>>().join(", ") };
        self.say(format!("  subject: {subject}; issued by: {issuer}; names: {others}"));
    }

    fn lost(&mut self, l: &Lost, asks: bool, ours: bool) {
        self.say(match l {
            Lost::Alert(a) => format!("connection: refused by the server (TLS alert: {})", said::alert(*a)),
            Lost::Closed => "connection: closed by the server without a word".into(),
            Lost::Late => "connection: no answer in time".into(),
            Lost::Refused => "connection: no encryption in common".into(),
            Lost::NotTls => "connection: what answers doesn't speak TLS".into(),
            Lost::Certificate => "connection: the server's certificate changed since it was looked at".into(),
            Lost::Other => "connection: failed".into(),
        });
        self.explain(&said::lost(l, asks, ours));
    }

    fn broken(&mut self) -> bool {
        self.say("the check itself failed on what the server sent");
        self.next = "report it, with what is above".into();
        false
    }

    // --- the registration ---

    fn register(&mut self, at: SocketAddr, l: &Line, phone: Phone, person: &mut Person<'_>) -> Answer {
        let now = crate::worker::now();
        let c = &l.certificate;
        self.say(format!(
            "Quatrelle's certificate: {}, from {} to {}",
            self.words.name(&c.name, "<certificate>"),
            day(c.not_before),
            day(c.not_after)
        ));
        self.say(format!("  SHA-256 {}", c.fingerprint));
        if now > c.not_after {
            self.say("  it is out of date");
            self.next = "make a new certificate (quatrelle-cli phone certificate), load it on the CUCM, and run this again".into();
            return Answer::NotKnown;
        }
        let (shown, mut conn) = match self.connect(at, Some(l)) {
            Ok(opened) => opened,
            Err(answer) => return answer,
        };
        self.say("secure connection with Quatrelle's certificate: made");
        if !shown.asks {
            self.say("  the server didn't ask for it: it knows this phone by its digest user alone");
        }
        let Some((own_end, _)) = conn.ends() else { return Answer::NotKnown };
        self.words.hide(&own_end.ip().to_string(), "<address>");
        // From here on, stopping takes the registration back first.
        person.registering.store(true, Ordering::SeqCst);
        let start = Instant::now();
        let mut r = Registration::new(phone, &own_end.to_string(), Duration::ZERO, Box::new(fresh));
        let mut told = Told::default();
        let mut end = self.converse(&mut r, &mut conn, start, person, &mut told);
        conn.close();
        if r.held() {
            // The connection is gone, and the registration may not be.
            self.say("the registration may still be there: taking it back on another connection");
            let (answer, next) = (told.answer, std::mem::take(&mut self.next));
            if let Ok((_, mut conn)) = self.connect(at, Some(l))
                && let Some((own_end, _)) = conn.ends()
            {
                r.again(&own_end.to_string(), start.elapsed());
                self.converse(&mut r, &mut conn, start, person, &mut told);
                conn.close();
            }
            (told.answer, self.next) = (answer, next);
            // What ended the first one was said, or explains nothing any more.
            end = None;
        }
        self.tell_the_end(&r, &told, end, person)
    }

    fn tell_the_end(&mut self, r: &Registration, told: &Told, end: Option<Lost>, person: &Person<'_>) -> Answer {
        if r.held() || told.not_left {
            self.say(format!(
                "unregistered: not known; the registration ends by itself in {} at most",
                seconds(told.secs.unwrap_or(assumed::EXPIRES))
            ));
        }
        if told.registered {
            self.say(format!("message waiting light: {}", if told.asked.contains(&Request::MessageWaiting) { "announced" } else { "not announced" }));
            self.next = "send these lines back: calls can be built on this; then delete the test phone, or keep it for the calls to come".into();
            return Answer::Yes;
        }
        if person.stop.load(Ordering::SeqCst) && told.answer.is_none() {
            return self.stopped();
        }
        if told.answer.is_none()
            && let Some(l) = end
        {
            self.lost(&l, true, true);
            return if matches!(l, Lost::Alert(_)) { Answer::No } else { Answer::NotKnown };
        }
        told.answer.unwrap_or(Answer::NotKnown)
    }

    /// A connection that shows our certificate, to the server recognised before.
    fn connect(&mut self, at: SocketAddr, l: Option<&Line>) -> Result<(Shown, Connection), Answer> {
        let own = l.map(|l| &l.certificate.own);
        let host = &self.asked.server.host;
        let sock = match TcpStream::connect_timeout(&at, CONNECT) {
            Ok(s) => s,
            Err(_) => {
                self.lost(&Lost::Late, false, false);
                return Err(Answer::NotKnown);
            }
        };
        let _ = sock.set_nodelay(true);
        let opened = guarded(|| {
            let (shown, conn) = tls::open(sock, host, &self.asked.trust, own, Instant::now() + HANDSHAKE);
            let conn = conn.and_then(|mut c| match second_thought(&mut c) {
                Some(l) => Err(l),
                None => Ok(c),
            });
            (shown, conn)
        });
        match opened {
            Some((shown, Ok(c))) => Ok((shown, c)),
            Some((shown, Err(l))) => {
                self.lost(&l, shown.asks, shown.asks);
                Err(if matches!(l, Lost::Alert(_)) { Answer::No } else { Answer::NotKnown })
            }
            None => {
                self.broken();
                Err(Answer::NotKnown)
            }
        }
    }

    /// The registration and the connection, one feeding the other until it is over; why the
    /// connection ended, if the server ended it.
    fn converse(&mut self, r: &mut Registration, conn: &mut Connection, start: Instant, person: &Person<'_>, told: &mut Told) -> Option<Lost> {
        loop {
            let went = guarded(|| {
                let out = r.outgoing();
                if !out.is_empty()
                    && let Err(l) = conn.send(&out, Instant::now() + SEND)
                {
                    // Its last words may say why.
                    let l = match conn.wait() {
                        Came::End(l @ Lost::Alert(_)) => l,
                        _ => l,
                    };
                    r.closed();
                    return Some(l);
                }
                if r.over() {
                    return None;
                }
                if person.stop.load(Ordering::SeqCst) {
                    r.stop(start.elapsed());
                }
                match conn.wait() {
                    Came::Bytes(b) => r.receive(&b, start.elapsed()),
                    Came::End(l) => {
                        r.closed();
                        return Some(l);
                    }
                    Came::Nothing => {}
                }
                r.tick(start.elapsed());
                None
            });
            let Some(end) = went else {
                self.broken();
                return None;
            };
            for f in r.found() {
                self.found(f, told);
            }
            if end.is_some() || (r.over() && !r.speaks()) {
                return end;
            }
        }
    }

    /// A refusal in the server's words, or its number alone if they can't be read.
    fn refused(&self, r: &Refusal) -> String {
        guarded(|| said::refused(r, &self.words)).unwrap_or_else(|| r.status.to_string())
    }

    /// Say something found.
    fn found(&mut self, f: Found, told: &mut Told) {
        let mut refused = |ck: &mut Self, line: String, why: said::Why, answer| {
            ck.say(line);
            ck.explain(&why);
            told.answer = Some(answer);
        };
        match f {
            Found::Challenged { qop } => self.say(format!("password asked for: yes (digest, MD5{})", if qop { ", qop=auth" } else { "" })),
            Found::Registered { secs, ours, took } => {
                let secs_said = secs.map_or("a time it doesn't say".to_string(), seconds);
                self.say(format!("registered: yes, for {secs_said}, in {} ms", took.as_millis()));
                if !ours {
                    self.say("  its answer doesn't show this phone's own address, as it should");
                }
                (told.registered, told.answer, told.secs) = (true, Some(Answer::Yes), secs);
            }
            Found::Longer(secs) => {
                self.say(format!("registration time: the CUCM wants {secs} s at least; asked again"));
                told.secs = Some(secs);
            }
            Found::Refused(r) => {
                let line = format!("registered: no, refused: {}", self.refused(&r));
                refused(self, line, said::refusal(&r), Answer::No);
            }
            Found::Password(r) => {
                let line = format!("registered: no, the password was refused: {}", self.refused(&r));
                refused(self, line, said::password(), Answer::No);
            }
            Found::Unanswerable(w) => refused(self, "registered: no, the password can't be given".into(), said::unanswerable(w), Answer::NotKnown),
            Found::Realm | Found::Challenges => {
                let what = if f == Found::Realm { "it asked for the password of another realm" } else { "it asked for the password again and again" };
                let why = ("it doesn't behave as a CUCM does".into(), "that the server given is the CUCM itself, not a proxy".into(), "our reading");
                refused(self, format!("registered: no, {what}"), why, Answer::NotKnown);
            }
            Found::Elsewhere(status) => {
                let why = (
                    "the server wants the phone to go to another one, which this check doesn't follow".into(),
                    "the server given: it must be the CUCM node of the phone's Cisco Unified CM Group".into(),
                    "our reading",
                );
                refused(self, format!("registered: no, sent to another server ({status}), not followed"), why, Answer::NotKnown);
            }
            Found::Silent => {
                let why = (
                    "the CUCM took the connection and says nothing".into(),
                    "the CUCM's load and its SIP traces at the time of the check, and that no firewall inspects this connection".into(),
                    "our reading",
                );
                refused(self, "registered: no answer in time".into(), why, Answer::NotKnown);
            }
            Found::Unreadable => {
                let why =
                    ("what the server sent isn't SIP as the standard has it".into(), "that the server given is the CUCM itself".into(), "RFC 3261");
                if told.registered {
                    self.say("the server then sent something that can't be read");
                } else {
                    refused(self, "registered: not known, the answer can't be read".into(), why, Answer::NotKnown);
                }
            }
            Found::Closed if told.registered => self.say("the server then closed the connection"),
            // Said with why, once what ended it is known.
            Found::Closed => {}
            Found::Enough => self.say("the server sent more than this check reads; it stops there"),
            Found::Asked(what) => {
                if let Some(line) = match what {
                    // Said at the end, there or not.
                    Request::MessageWaiting => None,
                    Request::Options => Some("the server asked whether the phone is there (OPTIONS): answered yes"),
                    Request::Call => Some(assumed::BUSY_SAID),
                    Request::Transfer => Some("the server asked for a transfer (REFER): declined"),
                    Request::Other => Some("the server asked for something this check doesn't do: answered so"),
                } {
                    self.say(line);
                }
                told.asked.push(what);
            }
            Found::Left => {
                self.say("unregistered: yes");
                told.not_left = false;
            }
            Found::NotLeft => told.not_left = true,
        }
    }
}

/// What was said of the registration.
#[derive(Default)]
struct Told {
    registered: bool,
    not_left: bool,
    secs: Option<u32>,
    asked: Vec<Request>,
    answer: Option<Answer>,
}

/// `f`, or nothing if it panics: it reads what a server sent.
fn guarded<T>(f: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(f)).ok()
}

/// What the server says once the handshake is over, if it refuses the connection then.
fn second_thought(c: &mut Connection) -> Option<Lost> {
    let until = Instant::now() + SECOND_THOUGHT;
    while Instant::now() < until {
        match c.wait() {
            Came::Nothing => {}
            Came::End(l) => return Some(l),
            // It speaks before it's spoken to: nothing of a refusal, and for whoever listens next.
            Came::Bytes(b) => {
                c.give_back(b);
                return None;
            }
        }
    }
    None
}

fn resolve(host: &str, port: u16) -> Vec<SocketAddr> {
    #[cfg(test)]
    let host = if crate::stream::in_test_loopback(host) { "127.0.0.1" } else { host };
    let mut found: Vec<SocketAddr> = Vec::new();
    for a in (host, port).to_socket_addrs().into_iter().flatten() {
        if found.len() < ADDRESSES && !found.contains(&a) {
            found.push(a);
        }
    }
    found
}

/// A host as an address of SIP has it.
fn bracketed(host: &str) -> String {
    if host.contains(':') { format!("[{host}]") } else { host.to_string() }
}

/// A day, as `2026-12-24`.
fn day(t: i64) -> String {
    let (y, m, d) = quatrelle_model::dates::civil_from_days(t.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

/// A key's kind; one that isn't known is a row of numbers of the server's own.
fn kind(key: &str) -> &str {
    if key.starts_with(|c: char| c.is_ascii_digit()) { "a key of another kind" } else { key }
}

/// A time the server gives: a number of six digits is said of nothing.
fn seconds(secs: u32) -> String {
    if secs < 100_000 { format!("{secs} s") } else { "more than a day".into() }
}

/// A new random word.
fn fresh() -> String {
    let mut bytes = [0u8; 12];
    rand_core::Rng::fill_bytes(&mut rand_core::UnwrapErr(getrandom::SysRng), &mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests;
