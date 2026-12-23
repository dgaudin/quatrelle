// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the calls to the system ([`called`]) and of what its refusals and the server's
//! answers are read as.

use super::*;

#[test]
fn each_refusal_of_the_system_is_said_as_itself() {
    for (r, p, passes) in [
        (Refusal::Unsupported, KerberosProblem::Unsupported, false),
        (Refusal::NoTicket, KerberosProblem::NoTicket, true),
        (Refusal::NoServiceName, KerberosProblem::NoServiceName, false),
        (Refusal::Unreachable, KerberosProblem::NoKdc, true),
        (Refusal::Skew, KerberosProblem::Skew, true),
        (Refusal::Denied, KerberosProblem::AccountLocked, false),
        (Refusal::Refused, KerberosProblem::TicketRefused, false),
        (Refusal::Other(0x8009_0304), KerberosProblem::BadAnswer, false),
    ] {
        assert_eq!(problem(r), p);
        let e = NetError::Session(p);
        assert_eq!(e.is_fatal(), passes, "tried again by itself: {p:?}");
        assert!(e.is_retryable() && e.is_refused_sign_in(), "what waits in the Outbox stays there: {p:?}");
        assert_eq!(e.to_string(), format!("session: {p:?}"));
    }
}

/// One call at a time for a host; one left behind keeps the next from being made, until it comes
/// back; another host isn't held up.
#[test]
fn a_call_left_behind_is_the_only_one_for_its_host() {
    let host = "session-left-behind.example";
    let (go, wait) = mpsc::channel::<()>();
    let began = Instant::now();
    let r = called(host, move || wait.recv().is_ok());
    assert_eq!(r, Err(KerberosProblem::NoKdc));
    assert!(began.elapsed() >= WAIT && began.elapsed() < WAIT * 3, "{:?}", began.elapsed());
    let began = Instant::now();
    assert_eq!(called(host, || panic!("a second call was made")), Err::<(), _>(KerberosProblem::NoKdc));
    assert!(began.elapsed() < WAIT / 2, "said at once: {:?}", began.elapsed());
    assert_eq!(called("session-other.example", || 7), Ok(7));
    go.send(()).unwrap();
    let end = Instant::now() + WAIT;
    while called(host, || 8) != Ok(8) {
        assert!(Instant::now() < end, "the host stays shut after its call came back");
        std::thread::sleep(Duration::from_millis(20));
    }
    // One that panics gives the host back too.
    assert_eq!(called(host, || -> u8 { panic!("a system's library gone wrong") }), Err(KerberosProblem::BadAnswer));
    assert_eq!(called(host, || 9), Ok(9));
}

/// Two calls for a host at once: the second waits for the first, then is made.
#[test]
fn a_second_call_waits_for_the_first() {
    let host = "session-in-turn.example";
    let (began, first_began) = mpsc::channel();
    let first = std::thread::spawn(move || {
        called(host, move || {
            began.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            Instant::now()
        })
    });
    first_began.recv().unwrap();
    let second = called(host, Instant::now).unwrap();
    assert!(second >= first.join().unwrap().unwrap());
}

#[test]
fn the_servers_answer_is_read_or_refused() {
    let of = |v: &str| Answer::of(&[("www-authenticate".to_string(), v.to_string())]);
    assert!(matches!(of("Negotiate"), Answer::None));
    assert!(matches!(of("NTLM"), Answer::None));
    assert!(matches!(Answer::of(&[]), Answer::None));
    assert!(matches!(of("Negotiate YWJj"), Answer::Token(t) if t == b"abc"));
    assert!(matches!(of("Negotiate %%%%"), Answer::Unreadable), "present and unreadable isn't absent");
}

#[test]
fn only_https_and_never_a_password_asked() {
    assert!(secure_only("https://mail.example.org/EWS/Exchange.asmx").is_ok());
    assert!(matches!(secure_only("http://mail.example.org/EWS/Exchange.asmx"), Err(NetError::Refused(_))));
    assert!(matches!(secure_only("http://127.0.0.1:81/EWS/Exchange.asmx"), Err(NetError::Refused(_))));
    assert!(matches!(said(NetError::Auth("no".into())), NetError::Refused(m) if m == "no"));
    assert!(matches!(said(NetError::Kerberos(KerberosProblem::Incomplete)), NetError::Session(KerberosProblem::Incomplete)));
    assert!(matches!(said(NetError::Later("busy".into())), NetError::Later(_)));
}
