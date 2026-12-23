// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the sign-in with this computer's session, over the fake Exchange: the system is
//! replaced by a session signed in to the fake KDC ([`fake_system::Domain`]), so the tokens are
//! real ones, checked by the server. Each test has a host name of its own. Fabricated names only.

use std::io::{Read as _, Write as _};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use quatrelle_shield::Zeroizing;
use quatrelle_shield::logon::Refusal;

use super::*;
use crate::ews::Client;
use crate::exchange::ews::requests::session::WAIT;
use crate::exchange::ews::requests::session::fake_system::{self, Answers, Domain, Refuses, System};
use crate::fakes::fake_ews::Server;

/// A password that must go nowhere.
const LEFT_BEHIND: &str = "a password left in the keychain";

fn settings() -> KerberosConfig {
    KerberosConfig { session: true, ..Default::default() }.checked()
}

/// The server's address under a name of the test's own, which reaches this computer.
fn named(server: &Server, host: &str) -> String {
    crate::stream::test_loopback(&[host]);
    server.url.replace("127.0.0.1", host)
}

fn join(url: &str) -> Result<Client> {
    Client::connect_kerberos(url, "ana", LEFT_BEHIND, "ana@example.org", None, &settings())
}

fn authorizations(server: &Server) -> Vec<String> {
    server.data.lock().unwrap().authorizations.clone()
}

/// What failed, the connection (which has no `Debug`) left out.
fn failure<T>(r: Result<T>) -> NetError {
    r.err().expect("it was let in")
}

#[test]
fn the_sessions_ticket_signs_in_and_nothing_goes_before_the_401() {
    let host = "session-signs-in.example";
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
    let domain = Domain::of(&kdc);
    fake_system::set(host, Arc::new(domain.clone()));
    let c = join(&named(&server, host)).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!(authorizations(&server), ["", "Negotiate", ""], "asked bare, then signed in, then on the same connection");
    assert_eq!((k.seen().checked, k.seen().refused), (1, 0));
    assert_eq!(domain.begun(), 1);
    assert_eq!(domain.answered.load(Ordering::SeqCst), 1, "the server's proof was given to the system");
    assert_eq!(*domain.hosts.lock().unwrap(), [host]);
    assert_eq!(kdc.tgs_snames(), [format!("HTTP/{host}")]);
    // The password given with it was let go: the client has none to send.
    assert!(c.with_password(str::is_empty).unwrap());
    // Another connection of the account's learns from its own 401, and signs in with a token of
    // its own (no ticket is kept here).
    c.sibling().call(GET_FOLDER).unwrap();
    assert_eq!(domain.begun(), 2);
    assert_eq!(authorizations(&server)[3..], ["", "Negotiate"]);
}

/// Over HTTPS, the token is tied to the server's certificate: the server checks it.
#[test]
fn over_https_the_token_carries_the_channels_binding() {
    use crate::stream::seen::test_chains::{HOST, under_p384};
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let point = crate::stream::binding::end_point(&under_p384()[0]);
    let (server, k) = kerberos_server(&kdc, |k| k.expected_binding = Some(binding_md5(&point)));
    let domain = Domain::of(&kdc);
    fake_system::set(HOST, Arc::new(domain.clone()));
    crate::stream::resolve_in_test(HOST, &["127.0.0.1".parse().unwrap()]);
    crate::stream::TEST_CA_FOR.lock().unwrap().push(HOST.to_string());
    let port = in_tls(&server);
    let c = join(&format!("https://{HOST}:{port}/EWS/Exchange.asmx")).unwrap();
    c.call(GET_FOLDER).unwrap();
    assert_eq!((k.seen().checked, k.seen().refused), (1, 0));
    assert_eq!(*domain.bindings.lock().unwrap(), [Some(point)]);
}

/// The fake Exchange behind TLS, for one connection: its port.
fn in_tls(server: &Server) -> u16 {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(crate::stream::seen::test_chains::under_p384(), crate::stream::trust::test_certs::server_key())
        .unwrap();
    let to = crate::http::Url::parse(&server.url).unwrap().port;
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (sock, _) = l.accept().unwrap();
        let mut behind = std::net::TcpStream::connect(("127.0.0.1", to)).unwrap();
        for s in [&sock, &behind] {
            s.set_read_timeout(Some(Duration::from_millis(5))).unwrap();
        }
        let mut front = rustls::StreamOwned::new(rustls::ServerConnection::new(Arc::new(config)).unwrap(), sock);
        let quiet = |e: &std::io::Error| matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut);
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match front.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => behind.write_all(&buf[..n]).unwrap(),
                Err(e) if quiet(&e) => {}
                Err(_) => return,
            }
            match behind.read(&mut buf) {
                Ok(0) => return,
                Ok(n) => front.write_all(&buf[..n]).unwrap(),
                Err(e) if quiet(&e) => {}
                Err(_) => return,
            }
        }
    });
    port
}

/// The server may ask for another token, twice; a fourth is never sent on a connection.
#[test]
fn at_most_three_tokens_go_on_a_connection() {
    for (asks, host) in [(2, "session-three.example"), (3, "session-four.example"), (50, "session-for-ever.example")] {
        let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
        let (server, k) = kerberos_server(&kdc, |_| {});
        k.ask_again.store(asks, Ordering::SeqCst);
        let domain = Domain::of(&kdc);
        domain.more.store(asks, Ordering::SeqCst);
        fake_system::set(host, Arc::new(domain.clone()));
        let r = join(&named(&server, host));
        assert_eq!(authorizations(&server), ["", "Negotiate", "Negotiate", "Negotiate"]);
        assert_eq!(domain.begun(), 1);
        if asks == 2 {
            r.unwrap();
        } else {
            let e = failure(r);
            assert!(matches!(e, NetError::Session(KerberosProblem::TicketRefused)), "{e:?}");
        }
    }
}

/// A server that takes only NTLM or Basic gets nothing, and the session isn't even asked; one
/// that offers NTLM beside and refuses the ticket gets no NTLM after it.
#[test]
fn neither_ntlm_nor_basic_is_ever_sent() {
    for (basic, host) in [(false, "session-ntlm-only.example"), (true, "session-basic-only.example")] {
        let mut d = Data::default();
        d.basic = basic;
        d.ntlm_only = !basic;
        d.folder("Inbox", None, Some("inbox"), "IPF.Note");
        let server = serve(d);
        let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
        let domain = Domain::of(&kdc);
        fake_system::set(host, Arc::new(domain.clone()));
        let e = failure(join(&named(&server, host)));
        assert!(matches!(e, NetError::Refused(_)), "{e:?}");
        assert_eq!(authorizations(&server), [""], "sent to a server that doesn't take the ticket");
        assert_eq!(domain.begun(), 0);
    }
    let host = "session-refused.example";
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _) = kerberos_server(&kdc, |k| {
        k.offer_ntlm_too = true;
        k.refuse_ticket = true;
    });
    let domain = Domain::of(&kdc);
    fake_system::set(host, Arc::new(domain.clone()));
    let e = failure(join(&named(&server, host)));
    assert!(matches!(e, NetError::Session(KerberosProblem::TicketRefused)), "{e:?}");
    assert_eq!(authorizations(&server), ["", "Negotiate"]);
    assert_eq!(domain.begun(), 1);
}

/// A server that doesn't prove who it is (another key's proof, one that isn't a token, one
/// longer than any ticket) is refused, and nothing more is said to it.
#[test]
fn a_false_proof_is_a_refusal() {
    let long = crate::imap::base64(&vec![7u8; quatrelle_shield::logon::LONGEST + 1]);
    for (i, instead) in [None, Some("%%%"), Some("YWJj"), Some(long.as_str())].into_iter().enumerate() {
        let host = format!("session-false-proof-{i}.example");
        let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
        let (server, _) = kerberos_server(&kdc, |k| k.says_instead = instead.map(str::to_string));
        let domain = Domain::of(&kdc);
        let forged = Arc::new(domain.clone());
        if instead.is_none() {
            fake_system::set(&host, Arc::new(Unconvinced(domain.clone())));
        } else {
            fake_system::set(&host, forged);
        }
        let e = failure(join(&named(&server, &host)));
        // A header longer than any answer's may be cut before it's read as one.
        let huge = instead.is_some_and(|t| t.len() > 1000);
        assert!(matches!(e, NetError::Session(KerberosProblem::TicketRefused)) || huge && matches!(e, NetError::Protocol(_)), "{i}: {e:?}");
        assert_eq!(authorizations(&server), ["", "Negotiate"], "{i}");
        if huge {
            assert_eq!(domain.answered.load(Ordering::SeqCst), 0, "a token that long was given to the system");
        }
    }
}

/// A server that takes the ticket and proves nothing by it is taken: its certificate said who it is.
#[test]
fn a_success_without_a_proof_is_taken() {
    let host = "session-no-proof.example";
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _) = kerberos_server(&kdc, |k| k.says_instead = Some(String::new()));
    let domain = Domain::of(&kdc);
    fake_system::set(host, Arc::new(domain.clone()));
    join(&named(&server, host)).unwrap();
    assert_eq!(authorizations(&server), ["", "Negotiate"]);
    assert_eq!(domain.answered.load(Ordering::SeqCst), 0, "nothing for the system to check");
}

/// A session whose system finds every proof false.
struct Unconvinced(Arc<Domain>);
struct No;

impl Answers for No {
    fn answer(&mut self, _: &[u8]) -> std::result::Result<Option<Zeroizing<Vec<u8>>>, Refusal> {
        Err(Refusal::Refused)
    }
}

impl System for Unconvinced {
    fn begin(&self, host: &str, binding: Option<&[u8]>) -> std::result::Result<(Box<dyn Answers>, Zeroizing<Vec<u8>>), Refusal> {
        self.0.begin(host, binding).map(|(_, token)| (Box::new(No) as Box<dyn Answers>, token))
    }
}

/// In plain HTTP, even to this computer, nothing is asked at all.
#[test]
fn a_plain_http_address_is_never_reached() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _) = kerberos_server(&kdc, |_| {});
    let e = failure(join(&server.url));
    assert!(matches!(&e, NetError::Refused(m) if m.contains("https")), "{e:?}");
    assert!(authorizations(&server).is_empty());
}

/// What the system refuses is said as it is, whichever it is; the server gets no token.
#[test]
fn what_the_system_refuses_is_said() {
    for (i, (r, p)) in [
        (Refusal::NoTicket, KerberosProblem::NoTicket),
        (Refusal::Unreachable, KerberosProblem::NoKdc),
        (Refusal::NoServiceName, KerberosProblem::NoServiceName),
        (Refusal::Unsupported, KerberosProblem::Unsupported),
    ]
    .into_iter()
    .enumerate()
    {
        let host = format!("session-refuses-{i}.example");
        let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
        let (server, _) = kerberos_server(&kdc, |k| k.offer_ntlm_too = true);
        fake_system::set(&host, Arc::new(Refuses(r)));
        let e = failure(join(&named(&server, &host)));
        assert!(matches!(e, NetError::Session(said) if said == p), "{e:?}");
        assert_eq!(authorizations(&server), [""]);
    }
}

/// A system that doesn't answer: given up on after a while, and not asked again meanwhile.
#[test]
fn a_silent_system_is_left_behind_and_asked_once() {
    struct Silent(std::sync::atomic::AtomicUsize, std::sync::Mutex<std::sync::mpsc::Receiver<()>>);
    impl System for Silent {
        fn begin(&self, _: &str, _: Option<&[u8]>) -> std::result::Result<(Box<dyn Answers>, Zeroizing<Vec<u8>>), Refusal> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let _ = self.1.lock().unwrap().recv();
            Err(Refusal::NoTicket)
        }
    }
    let host = "session-silent.example";
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _) = kerberos_server(&kdc, |_| {});
    let (go, wait) = std::sync::mpsc::channel();
    let silent = Arc::new(Silent(Default::default(), std::sync::Mutex::new(wait)));
    fake_system::set(host, silent.clone());
    let url = named(&server, host);
    let e = failure(join(&url));
    assert!(matches!(e, NetError::Session(KerberosProblem::NoKdc)), "{e:?}");
    let began = Instant::now();
    let e = failure(join(&url));
    assert!(matches!(e, NetError::Session(KerberosProblem::NoKdc)), "{e:?}");
    assert!(began.elapsed() < WAIT / 2, "waited for again: {:?}", began.elapsed());
    assert_eq!(silent.0.load(Ordering::SeqCst), 1);
    drop(go);
}

/// A connection the server no longer has signed in: signed in again on a new one, once, the
/// session asked for a new token.
#[test]
fn a_connection_signed_out_is_signed_in_again_on_a_new_one() {
    let host = "session-signed-out.example";
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |_| {});
    let domain = Domain::of(&kdc);
    fake_system::set(host, Arc::new(domain.clone()));
    let c = join(&named(&server, host)).unwrap();
    server.data.lock().unwrap().forget_sign_in = true;
    c.call(GET_FOLDER).unwrap();
    assert_eq!(domain.begun(), 2);
    assert_eq!(k.seen().checked, 2);
    assert_eq!(authorizations(&server), ["", "Negotiate", "", "", "Negotiate"]);
}

/// Autodiscover signs in with the session at the address it asks, whose name alone the ticket is for.
/// Without a ticket, that's what is said.
#[test]
fn autodiscover_signs_in_with_the_session() {
    let host = "autodiscover.session-found.example";
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _) = kerberos_server(&kdc, |_| {});
    let domain = Domain::of(&kdc);
    fake_system::set(host, Arc::new(domain.clone()));
    let email = "ana@session-found.example";
    let url = named(&server, host);
    let found = |url: &str| crate::ews::autodiscover_kerberos(email, "ana", LEFT_BEHIND, Some(url), None, &settings(), &trust_for(&server, email));
    let ews = found(&url).unwrap();
    assert!(ews.ends_with("/EWS/Exchange.asmx"), "{ews}");
    assert_eq!(authorizations(&server), ["", "Negotiate"]);
    assert_eq!(*domain.hosts.lock().unwrap(), [host]);
    domain.ticket.store(false, Ordering::SeqCst);
    let e = failure(found(&url));
    assert!(matches!(e, NetError::Session(KerberosProblem::NoTicket)), "{e:?}");
}

/// Neither a token nor the person's name is written in the log.
#[test]
fn the_log_has_neither_token_nor_name() {
    let host = "session-logged.example";
    let tap = crate::fakes::logs::tap(|l| l.contains("ews:") || l.contains("session"));
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = kerberos_server(&kdc, |k| k.refuse_ticket = true);
    fake_system::set(host, Arc::new(Domain::of(&kdc)));
    let url = named(&server, host);
    failure(Client::connect_kerberos(&url, "wilhelmina", LEFT_BEHIND, "wilhelmina@example.org", None, &settings()));
    let lines = tap.lines();
    assert!(lines.iter().any(|l| l.contains("refused the ticket of this computer's session")), "{lines:?}");
    let tokens = k.seen().tokens;
    assert!(!tokens.is_empty());
    for l in &lines {
        assert!(!l.contains("wilhelmina") && !l.contains(LEFT_BEHIND) && !tokens.iter().any(|t| l.contains(t)), "{l}");
    }
}

/// The notifications' own connection signs in with the session too. Refused there (or asked for
/// another token, which a stream can't give), they stop, and nothing says a password is wrong; a
/// false proof there is a refusal as anywhere.
#[test]
fn the_notifications_sign_in_with_the_session() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let host = "session-stream.example";
    let (server, k) = kerberos_server(&kdc, |_| {});
    server.data.lock().unwrap().streaming = true;
    let domain = Domain::of(&kdc);
    fake_system::set(host, Arc::new(domain.clone()));
    let c = join(&named(&server, host)).unwrap();
    // Listens until the answer is asked for, or (`fails`) until it goes wrong.
    let heard = |c: &Client, fails: bool| {
        let mut l = c.listen(None, &[]).unwrap();
        let end = Instant::now() + Duration::from_secs(3);
        while Instant::now() < end {
            l.heard(c, Duration::from_millis(100))?;
            if !fails && server.data.lock().unwrap().calls.iter().any(|c| c == "GetStreamingEvents") {
                l.heard(c, Duration::from_millis(100))?;
                break;
            }
        }
        Ok(())
    };
    heard(&c, false).unwrap();
    assert_eq!(domain.begun(), 2, "the stream's connection has a token of its own");
    k.refuse_next(1);
    let e = failure(heard(&c, true));
    assert!(matches!(e, NetError::Refused(_)), "{e:?}");
    k.ask_again.store(1, Ordering::SeqCst);
    let e = failure(heard(&c, true));
    assert!(matches!(e, NetError::Refused(_)), "{e:?}");
    fake_system::set(host, Arc::new(Unconvinced(domain)));
    let e = failure(heard(&c, true));
    assert!(matches!(e, NetError::Session(KerberosProblem::TicketRefused)), "{e:?}");
    assert!(authorizations(&server).iter().all(|a| a.is_empty() || a == "Negotiate"));
}
