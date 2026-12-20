// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! The settings check on the tests' own servers: the fake IMAP, POP, JMAP and EWS servers, and
//! small SMTP and TLS servers here.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use quatrelle_model::job::Secret;
use quatrelle_model::{AccountConfig, Checked, CheckedAt, Event, Job, Security, ServerConfig};

use crate::fakes::fake::{State, serve_tcp};

#[cfg(target_os = "linux")]
mod secrets;

/// Long enough for any of the tests' servers.
const CAP: Duration = Duration::from_secs(10);

fn at_port(port: u16) -> ServerConfig {
    ServerConfig { host: "127.0.0.1".into(), port, security: Security::None }
}

/// An account on the fake IMAP server at `imap_port` (any user, password `pw`), sending through
/// `smtp_port`, both without TLS.
fn account(imap_port: u16, smtp_port: u16) -> AccountConfig {
    AccountConfig {
        email: "me@studio.example".into(),
        username: "me@studio.example".into(),
        imap: at_port(imap_port),
        smtp: at_port(smtp_port),
        ..Default::default()
    }
}

fn check(a: &AccountConfig, password: &str) -> (Checked, Checked) {
    super::settings(a, password, None, CAP)
}

fn at(c: &Checked) -> Option<CheckedAt> {
    match c {
        Checked::Failed { at, .. } => Some(*at),
        _ => None,
    }
}

fn said(c: &Checked) -> String {
    match c {
        Checked::Failed { error, .. } => error.clone(),
        _ => String::new(),
    }
}

/// A port nothing listens on.
fn closed_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// An SMTP server that offers a sign-in (`offers`), takes it or not (`takes`), and reads on
/// after QUIT until the client closes the connection: every line it was sent, in order.
fn smtp_server(offers: bool, takes: bool) -> (u16, JoinHandle<Vec<String>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut w = s.try_clone().unwrap();
        let mut heard = Vec::new();
        w.write_all(b"220 smtp.studio.example ESMTP\r\n").unwrap();
        for line in BufReader::new(s).lines().map_while(Result::ok) {
            let command = line.to_ascii_uppercase();
            heard.push(line);
            let answer: &[u8] = match command.split(' ').next().unwrap_or_default() {
                "EHLO" if offers => b"250-smtp.studio.example\r\n250 AUTH PLAIN LOGIN\r\n",
                "EHLO" => b"250 smtp.studio.example\r\n",
                "AUTH" if takes => b"235 2.7.0 signed in\r\n",
                "AUTH" => b"535 5.7.8 the user name or password is wrong\r\n",
                "QUIT" => b"221 2.0.0 bye\r\n",
                _ => b"250 2.0.0 fine\r\n",
            };
            // After QUIT, nothing is answered: what still comes is only heard.
            if heard.iter().rev().skip(1).any(|l| l.eq_ignore_ascii_case("QUIT")) {
                continue;
            }
            let _ = w.write_all(answer);
        }
        heard
    });
    (port, h)
}

/// What a check may send an SMTP server: nothing that starts a message, and QUIT last.
fn nothing_after_quit(heard: &[String]) {
    assert!(heard.last().is_some_and(|l| l.eq_ignore_ascii_case("QUIT")), "QUIT is the last word: {heard:?}");
    for l in heard {
        let command = l.split(' ').next().unwrap_or_default().to_ascii_uppercase();
        assert!(!["MAIL", "RCPT", "DATA", "BDAT", "RSET", "VRFY", "EXPN"].contains(&command.as_str()), "{heard:?}");
    }
}

/// A TLS server presenting the tests' `mail.corp.test` certificate, signed by their internal CA:
/// a certificate no authority the system knows vouches for, and made out to another name.
fn tls_server() -> u16 {
    use crate::stream::trust::test_certs::{server, server_key};
    let config = rustls::ServerConfig::builder_with_provider(crate::stream::kx::provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![server()], server_key())
        .unwrap();
    let config = Arc::new(config);
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut sock in l.incoming().map_while(Result::ok) {
            let Ok(mut conn) = rustls::ServerConnection::new(Arc::clone(&config)) else { continue };
            while conn.is_handshaking() {
                if conn.complete_io(&mut sock).is_err() {
                    break;
                }
            }
        }
    });
    port
}

/// Right settings: both servers signed in to, and nothing sent (no `MAIL`, `RCPT` or `DATA`);
/// QUIT is the last word the outgoing server hears, and the sign-in came after EHLO offered it.
#[test]
fn right_settings_sign_in_to_both_and_send_nothing() {
    let imap = serve_tcp(&State::new());
    let (smtp, heard) = smtp_server(true, true);
    assert_eq!(check(&account(imap, smtp), "pw"), (Checked::Ok, Checked::Ok));
    let heard = heard.join().unwrap();
    nothing_after_quit(&heard);
    let first = |word: &str| heard.iter().position(|l| l.to_ascii_uppercase().starts_with(word));
    assert!(first("EHLO") < first("AUTH") && first("AUTH").is_some(), "{heard:?}");
}

/// Each failure says where its fix is: the password, the server's name, its port, the security
/// chosen; only what may not be the settings may be added anyway.
#[test]
fn each_failure_says_where_its_fix_is() {
    let imap = serve_tcp(&State::new());
    let (incoming, _) = check(&account(imap, closed_port()), "wrong");
    assert_eq!(at(&incoming), Some(CheckedAt::Password), "{incoming:?}");
    assert!(!incoming.may_be_passing(), "a refused password is never added anyway");

    let mut nowhere = account(imap, closed_port());
    nowhere.imap.host = "mail.no-such-host.invalid".into();
    nowhere.smtp.host = "smtp.no-such-host.invalid".into();
    let (incoming, outgoing) = check(&nowhere, "pw");
    assert_eq!((at(&incoming), at(&outgoing)), (Some(CheckedAt::Server), Some(CheckedAt::Server)), "{incoming:?} {outgoing:?}");
    assert!(said(&outgoing).contains("smtp.no-such-host.invalid"), "{outgoing:?}");

    // A port nothing listens on.
    let closed = closed_port();
    let (incoming, outgoing) = check(&account(closed, closed), "pw");
    assert_eq!((at(&incoming), at(&outgoing)), (Some(CheckedAt::Port), Some(CheckedAt::Port)), "{incoming:?} {outgoing:?}");
    assert!(incoming.may_be_passing() && outgoing.may_be_passing());

    // TLS from the start, to servers that speak plain IMAP and SMTP.
    let (smtp, _) = smtp_server(true, true);
    let mut tls = account(imap, smtp);
    tls.imap.security = Security::Tls;
    tls.smtp.security = Security::Tls;
    let (incoming, outgoing) = check(&tls, "pw");
    assert_eq!((at(&incoming), at(&outgoing)), (Some(CheckedAt::Security), Some(CheckedAt::Security)), "{incoming:?} {outgoing:?}");
}

/// A server that takes the connection and never says a word: said not to answer once its time
/// is up, not waited for as long as reading mail would wait.
#[test]
fn a_server_that_never_answers_is_given_so_long() {
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let began = Instant::now();
    let (incoming, outgoing) = super::settings(&account(port, port), "pw", None, Duration::from_secs(1));
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    for c in [&incoming, &outgoing] {
        assert_eq!(at(c), Some(CheckedAt::Port), "{c:?}");
        assert!(said(c).contains("didn't answer within 1 seconds") && c.may_be_passing(), "{c:?}");
    }
    drop(silent);
}

/// A refused SMTP password: said under the password, never added anyway, and QUIT still the
/// last word.
#[test]
fn a_refused_smtp_password_is_the_password_s_and_quit_is_last() {
    let imap = serve_tcp(&State::new());
    let (smtp, heard) = smtp_server(true, false);
    let (incoming, outgoing) = check(&account(imap, smtp), "pw");
    assert_eq!((incoming, at(&outgoing)), (Checked::Ok, Some(CheckedAt::Password)), "{outgoing:?}");
    assert!(!outgoing.may_be_passing());
    nothing_after_quit(&heard.join().unwrap());
}

/// No credentials before the server asks for them: an SMTP server that offers no sign-in gets
/// none (and the check says so), and an Exchange server's first request carries none.
#[test]
fn no_credentials_go_before_the_server_asks_for_them() {
    let imap = serve_tcp(&State::new());
    let (smtp, heard) = smtp_server(false, true);
    let (_, outgoing) = check(&account(imap, smtp), "pw");
    assert_eq!(at(&outgoing), Some(CheckedAt::Other), "{outgoing:?}");
    assert!(said(&outgoing).contains("offers no sign-in"), "{outgoing:?}");
    let heard = heard.join().unwrap();
    assert!(!heard.iter().any(|l| l.to_ascii_uppercase().starts_with("AUTH")), "{heard:?}");
    nothing_after_quit(&heard);

    use crate::fakes::fake_ews::{DOMAIN, Data, PASSWORD, USER, serve};
    let server = serve(Data::default());
    let ews = AccountConfig {
        email: "riley@contoso.example".into(),
        username: format!("{DOMAIN}\\{USER}"),
        ews: Some(server.url.clone()),
        ..Default::default()
    };
    assert_eq!(check(&ews, PASSWORD), (Checked::Ok, Checked::Skipped));
    let schemes = server.data.lock().unwrap().authorizations.clone();
    assert_eq!(schemes.first().map(String::as_str), Some(""), "the first request carries no credentials: {schemes:?}");
    let (incoming, _) = check(&ews, "wrong");
    assert_eq!(at(&incoming), Some(CheckedAt::Password), "{incoming:?}");
}

/// A certificate no authority vouches for, or one made out to other names: a certificate to
/// check, in plain words with its names, never one to go on past. No exception is made.
#[test]
fn a_refused_certificate_is_the_certificate_s_and_says_its_names() {
    let port = tls_server();
    let mut a = account(port, closed_port());
    a.imap.security = Security::Tls;
    let (incoming, _) = check(&a, "pw");
    assert_eq!(at(&incoming), Some(CheckedAt::Certificate), "{incoming:?}");
    assert!(!incoming.may_be_passing());

    // The tests' CA trusted for `localhost` alone: the certificate's name is what fails.
    if let Ok(mut hosts) = crate::stream::TEST_CA_FOR.lock() {
        hosts.push("localhost".into());
    }
    a.imap.host = "localhost".into();
    let (incoming, _) = check(&a, "pw");
    assert_eq!(at(&incoming), Some(CheckedAt::Certificate), "{incoming:?}");
    let words = said(&incoming);
    assert!(words.contains("mail.corp.test") && words.contains("not for localhost") && !words.contains("DnsName"), "{words}");
    assert!(!incoming.may_be_passing());

    // The outgoing server's over SMTP's own TLS: the same.
    let smtp = tls_server();
    let mut out = account(closed_port(), smtp);
    out.smtp.security = Security::Tls;
    let (_, outgoing) = check(&out, "pw");
    assert_eq!(at(&outgoing), Some(CheckedAt::Certificate), "{outgoing:?}");
}

/// POP and JMAP accounts check their own servers; JMAP sends through its own, so has no SMTP.
#[test]
fn pop_and_jmap_accounts_are_checked_too() {
    let pop = crate::pop::fake::serve(Vec::new());
    let (smtp, _) = smtp_server(true, true);
    // The fake POP server's own user.
    let user = "me@pop.example".to_string();
    let a = AccountConfig { email: user.clone(), username: user, pop: Some(at_port(pop.port)), ..account(closed_port(), smtp) };
    assert_eq!(check(&a, "pw"), (Checked::Ok, Checked::Ok));
    let (incoming, _) = super::settings(&AccountConfig { smtp: ServerConfig::default(), ..a }, "wrong", None, CAP);
    assert_eq!(at(&incoming), Some(CheckedAt::Password), "{incoming:?}");

    use crate::fakes::fake_jmap::{Data, PASSWORD, USER, serve};
    let mut d = Data::default();
    d.mailbox("Inbox", None, Some("inbox"));
    let server = serve(d);
    let jmap = AccountConfig { email: USER.into(), username: USER.into(), jmap: Some(server.base.clone()), ..Default::default() };
    assert_eq!(check(&jmap, PASSWORD), (Checked::Ok, Checked::Skipped));
    let (incoming, _) = check(&jmap, "wrong");
    assert_eq!(at(&incoming), Some(CheckedAt::Password), "{incoming:?}");
}

/// The outgoing server's own user name signs in with its own password.
#[test]
fn the_outgoing_server_s_own_sign_in_is_used() {
    let imap = serve_tcp(&State::new());
    let (smtp, heard) = smtp_server(true, true);
    let mut a = account(imap, smtp);
    a.smtp_username = Some("sender@studio.example".into());
    assert_eq!(super::settings(&a, "pw", Some("its-own"), CAP), (Checked::Ok, Checked::Ok));
    let heard = heard.join().unwrap();
    // PLAIN carries the user and password in base64: its own.
    let plain = crate::imap::base64(b"\0sender@studio.example\0its-own");
    assert!(heard.iter().any(|l| l.contains(&plain)), "{heard:?}");
}

/// One that signs in in the browser, through Graph, or has no server isn't checked here.
#[test]
fn browser_sign_ins_and_local_accounts_are_not_checked() {
    let oauth = AccountConfig { oauth: Some("google".into()), ..account(1, 1) };
    let graph = AccountConfig { graph: Some(quatrelle_model::GRAPH_URL.into()), ..account(1, 1) };
    let local = AccountConfig { email: "me@studio.example".into(), ..Default::default() };
    for a in [oauth, graph, local] {
        assert_eq!(check(&a, "pw"), (Checked::Skipped, Checked::Skipped));
    }
}

/// Through the pool: the answer carries the check's number, the kept password is used when none
/// is typed, and offline both say so.
#[test]
fn the_pool_answers_each_check_by_its_number() {
    let imap = serve_tcp(&State::new());
    let store = crate::fakes::fake::store("account-check");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    let answer = |pool: &crate::worker::Pool, check: u64| {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if let Some(Event::AccountChecked { check: c, incoming, outgoing }) = pool.wait(Duration::from_millis(100))
                && c == check
            {
                return (incoming, outgoing);
            }
        }
        panic!("no answer to check {check}");
    };
    pool.submit(Job::CheckAccount { check: 7, account: account(imap, closed_port()), password: Some(Secret::from("pw")), smtp_password: None });
    let (incoming, outgoing) = answer(&pool, 7);
    assert_eq!(incoming, Checked::Ok);
    assert_eq!(at(&outgoing), Some(CheckedAt::Port), "{outgoing:?}");

    // An account kept, its servers changed: the password kept for it.
    let kept = AccountConfig { id: "a1".into(), ..account(imap, closed_port()) };
    crate::worker::Credentials::set(creds.as_ref(), &kept, "pw").unwrap();
    pool.submit(Job::CheckAccount { check: 8, account: kept, password: None, smtp_password: None });
    assert_eq!(answer(&pool, 8).0, Checked::Ok);

    pool.submit(Job::WorkOffline { on: true });
    pool.submit(Job::CheckAccount { check: 9, account: account(imap, 1), password: Some(Secret::from("pw")), smtp_password: None });
    let (incoming, _) = answer(&pool, 9);
    assert!(matches!(&incoming, Checked::Failed { at: CheckedAt::Other, error } if error.contains("offline")), "{incoming:?}");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A POP server and an SMTP server (465) that take only older encryption: the check says, under
/// each, what it chose and that Quatrelle doesn't accept it, as the security's to change; each
/// heard the second hello and nothing after it, and no password reached either.
#[test]
fn servers_with_only_older_encryption_say_what_they_take() {
    use crate::stream::legacy::tests::servers::{Second, certificate, done, key_exchange, old_server, records, server_hello};
    let (pop, pop_heard) = old_server(Second::Says(records(&server_hello(0x0303, 0x0035), 4096)));
    let dhe = [server_hello(0x0303, 0x009f), certificate(2000), key_exchange(128, 0xff), done()].concat();
    let (smtp, smtp_heard) = old_server(Second::Says(records(&dhe, 4096)));
    let secured = |port| ServerConfig { security: Security::Tls, ..at_port(port) };
    let a = AccountConfig { pop: Some(secured(pop)), smtp: secured(smtp), ..account(closed_port(), smtp) };
    let (incoming, outgoing) = check(&a, "pw");
    assert_eq!((at(&incoming), at(&outgoing)), (Some(CheckedAt::Security), Some(CheckedAt::Security)), "{incoming:?} {outgoing:?}");
    let (incoming, outgoing) = (said(&incoming), said(&outgoing));
    assert!(incoming.contains("Quatrelle doesn't accept") && incoming.contains("TLS 1.2, TLS_RSA_WITH_AES_256_CBC_SHA (127.0.0.1)"), "{incoming}");
    assert!(outgoing.contains("TLS 1.2, TLS_DHE_RSA_WITH_AES_256_GCM_SHA384, DHE 1024 bits (127.0.0.1)"), "{outgoing}");
    for heard in [pop_heard.join().unwrap(), smtp_heard.join().unwrap()] {
        assert!(heard.refused && heard.hello.is_some(), "{heard:?}");
        assert!(heard.after.is_empty(), "sent after the hello: {:?}", heard.after);
    }
}
