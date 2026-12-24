// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! Tests of the NTLM sign-in behind a proxy that pools its connections to the server (issue #342),
//! over the fake server: a right password never taken for a wrong one, and a wrong one sent once.
//! Each NTLM answer to a challenge carries the password: refused, a domain controller counts it
//! toward locking the account, so the tests count them.

use std::sync::Arc;
use std::time::{Duration, Instant};

use quatrelle_model::job::Secret;
use quatrelle_model::{AccountConfig, Event, Job, SyncStatus};

use super::*;
use crate::fakes::fake_ews::{self, DOMAIN, Data, PASSWORD, USER};
use crate::fakes::pooling::{Pooling, Started};

fn user() -> String {
    format!("{DOMAIN}\\{USER}")
}

/// The fake server with an Inbox, and the proxy `how` in front of it.
fn behind(how: Pooling) -> (fake_ews::Server, Started) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = fake_ews::serve(d);
    let port = crate::http::Url::parse(&server.url).unwrap().port;
    let proxy = how.to(port);
    (server, proxy)
}

fn refused(server: &fake_ews::Server) -> usize {
    server.data.lock().unwrap().refused_sign_ins.len()
}

/// Behind a proxy that passes each request on over whichever of its connections to the server is
/// free (Envoy's way), an account's connections signing in at once had one's NTLM answer land on
/// the connection another's challenge was given on: refused, and taken for a wrong password.
/// Signed in one at a time, every request goes through.
#[test]
fn ntlm_through_a_pooling_proxy_is_never_taken_for_a_wrong_password() {
    let (server, proxy) = behind(Pooling { slow: Duration::from_millis(20), ..Default::default() });
    let url = proxy.url();
    // Held, so the server's gate isn't let go between the rounds.
    let gate = requests::Gate::of(&url);
    let round = || {
        let workers: Vec<_> = (0..6)
            .map(|_| {
                let url = url.clone();
                std::thread::spawn(move || {
                    let mut failed = Vec::new();
                    // A connection made again each round, as one after the server closed the last.
                    for _ in 0..5 {
                        match Client::connect(&url, &user(), PASSWORD, "riley@contoso.example") {
                            Ok(c) => failed.extend((0..2).filter_map(|_| c.mailboxes().err()).map(|e| e.to_string())),
                            Err(e) => failed.push(e.to_string()),
                        }
                    }
                    failed
                })
            })
            .collect();
        let failed: Vec<String> = workers.into_iter().flat_map(|w| w.join().unwrap()).collect();
        assert!(failed.is_empty(), "{} failed: {:?}", failed.len(), failed.first());
    };
    round();
    // Until the proxy is seen pooling, nothing waits for the requests out (straight to the server,
    // nothing should): one answered between a sign-in's challenge and its answer may cost a refusal
    // the server sees, never one the account does (the sign-in is done again, above), and it shows
    // the proxy. A slow machine (macOS's runners) sees one now and then.
    let first = refused(&server);
    if first > 0 {
        assert!(gate.pooled(), "{first} refused, and the proxy not seen pooling");
        // Once seen, a sign-in waits for the requests out: none refused any more.
        round();
        assert_eq!(refused(&server), first, "refused once the proxy was seen pooling");
    }
}

/// Behind a proxy that closed its connection to the server between a challenge and its answer
/// (one that closes them after so many requests), the answer went to the server on another and
/// was refused: with the password the server took minutes before, that was taken for a wrong
/// one. Signed in again, once, it goes through.
#[test]
fn ntlm_signs_in_again_once_when_a_proxy_lost_the_challenge() {
    // The second sign-in's challenge: the one the server asks for again after its first.
    let (server, proxy) = behind(Pooling { close_after_challenges: 2..3, ..Default::default() });
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    server.data.lock().unwrap().forget_sign_in = true;
    assert_eq!(c.mailboxes().unwrap().0.len(), 1, "signed in again after the lost challenge");
    assert_eq!(server.data.lock().unwrap().handshakes, 2, "the first sign-in and the one done again");
    assert_eq!(proxy.answers(), 3, "the first, the lost one and the one done again");
}

/// A proxy that closed the client's connection with the challenge (each client connection with
/// its own to the server): the answer went on a new connection, to a server connection that gave
/// no challenge, and was refused as a wrong password at the first sign-in. The sign-in starts
/// again on the new connection, and the password goes once.
#[test]
fn ntlm_starts_again_when_the_connection_closed_with_the_challenge() {
    let (server, proxy) = behind(Pooling { close_client_after_challenges: 1..2, per_client: true, ..Default::default() });
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    assert_eq!(server.data.lock().unwrap().handshakes, 1, "signed in on the new connection");
    assert_eq!(proxy.answers(), 1, "the password went once");
    assert_eq!(c.mailboxes().unwrap().0.len(), 1);
}

/// A proxy that closes every client connection with its challenge: NTLM can't be done through it.
/// That's said as the connection's failure, never as a wrong password, and the password never
/// goes (the challenge isn't answered on another connection).
#[test]
fn a_proxy_closing_every_connection_with_its_challenge_never_gets_the_password() {
    let (server, proxy) = behind(Pooling { close_client_after_challenges: 1..usize::MAX, per_client: true, ..Default::default() });
    let e = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").err().unwrap();
    assert!(!matches!(e, NetError::Auth(_)), "not a wrong password: {e}");
    assert_eq!(proxy.answers(), 0, "no answer sent");
    assert_eq!(refused(&server), 0);
}

/// A wrong password, behind the proxy as straight to the server: sent once, and said so. The
/// server never took it, so it's never tried again.
#[test]
fn a_wrong_password_is_sent_once() {
    let (server, proxy) = behind(Pooling::default());
    let e = Client::connect(&proxy.url(), &user(), "not the password", "riley@contoso.example").err().unwrap();
    assert!(matches!(e, NetError::Auth(_)), "{e}");
    assert_eq!((proxy.answers(), refused(&server)), (1, 1), "sent once");
    // Straight to the server, after the right password was taken there: the wrong one still
    // goes once.
    let c = Client::connect(&server.url, &user(), PASSWORD, "riley@contoso.example").unwrap();
    assert!(c.mailboxes().is_ok());
    let before = refused(&server);
    let e = Client::connect(&server.url, &user(), "not the password either", "riley@contoso.example").err().unwrap();
    assert!(matches!(e, NetError::Auth(_)), "{e}");
    assert_eq!(refused(&server), before + 1, "sent once");
}

/// The account started with a wrong password, through the worker behind the proxy: asked for its
/// password once, the password sent once, and nothing tried after.
#[test]
fn a_wrong_password_is_sent_once_through_the_worker() {
    let (server, proxy) = behind(Pooling::default());
    let store = crate::fake::tests_store("ews-pooled-wrong");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account =
        AccountConfig { id: "a1".into(), email: "riley@contoso.example".into(), username: user(), ews: Some(proxy.url()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from("not the password")) });
    let mut asked = Vec::new();
    // Long enough for anything that would try again.
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if let Some(Event::Status { status: SyncStatus::NeedsPassword { error }, .. }) = pool.wait(Duration::from_millis(100)) {
            asked.push(error);
        }
    }
    assert_eq!(asked.len(), 1, "asked once: {asked:?}");
    assert_eq!((proxy.answers(), refused(&server)), (1, 1), "the password sent once");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// A proxy that loses every challenge after the first (or a server that refuses everything from
/// then on): the sign-in done again for a password the server took is done once in the whole run,
/// never once at each request, and nothing loops.
#[test]
fn signing_in_again_is_bounded_when_every_challenge_is_lost() {
    let (server, proxy) = behind(Pooling { close_after_challenges: 2..usize::MAX, ..Default::default() });
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    assert_eq!(proxy.answers(), 1);
    server.data.lock().unwrap().forget_sign_in = true;
    let e = c.mailboxes().err().unwrap();
    assert!(matches!(e, NetError::Auth(_)), "{e}");
    assert_eq!(proxy.answers(), 3, "the refused answer and the one done again");
    // The next request, and another connection of the account's: once each, not again.
    assert!(c.mailboxes().is_err());
    assert_eq!(proxy.answers(), 4, "the sign-in done again is spent");
    assert!(Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").is_err());
    assert_eq!(proxy.answers(), 5);
}

/// A password changed on the server while the account is open (Active Directory keeps the
/// connections signed in, refuses new sign-ins): the sign-in done again costs one more refusal in
/// the whole run, not one at each connection or request.
#[test]
fn a_password_changed_on_the_server_costs_one_more_refusal_in_the_run() {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = fake_ews::serve(d);
    let c = Client::connect(&server.url, &user(), PASSWORD, "riley@contoso.example").unwrap();
    {
        let mut d = server.data.lock().unwrap();
        d.password_changed = true;
        d.forget_sign_in = true;
    }
    assert!(matches!(c.mailboxes().err(), Some(NetError::Auth(_))));
    assert_eq!(refused(&server), 2, "refused, and refused again once");
    assert!(matches!(Client::connect(&server.url, &user(), PASSWORD, "riley@contoso.example").err(), Some(NetError::Auth(_))));
    assert_eq!(refused(&server), 3, "another connection: once");
    assert!(c.mailboxes().is_err());
    assert_eq!(refused(&server), 4, "another request: once");
}

/// The grommunio dialect through the proxy: signed in one at a time, every request goes through,
/// as with Exchange.
#[test]
fn grommunio_through_a_pooling_proxy_signs_in() {
    let mut d = Data::default();
    d.grommunio = fake_ews::Grommunio::all();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = fake_ews::serve(d);
    let port = crate::http::Url::parse(&server.url).unwrap().port;
    let proxy = Pooling { slow: Duration::from_millis(10), ..Default::default() }.to(port);
    // Held, so the server's gate isn't let go before it's asked whether it saw the proxy.
    let gate = requests::Gate::of(&proxy.url());
    let workers: Vec<_> = (0..3)
        .map(|_| {
            let url = proxy.url();
            std::thread::spawn(move || {
                (0..3)
                    .filter_map(|_| Client::connect(&url, &user(), PASSWORD, "riley@contoso.example").and_then(|c| c.mailboxes().map(|_| ())).err())
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let failed: Vec<String> = workers.into_iter().flat_map(|w| w.join().unwrap()).collect();
    assert!(failed.is_empty(), "{failed:?}");
    // As with Exchange: until the proxy is seen pooling, a request answered between a sign-in's
    // challenge and its answer may cost a refusal the server sees (never one the account does:
    // nothing failed, above), and it shows the proxy. macOS's slow runners see one now and then.
    let refusals = refused(&server);
    assert!(refusals == 0 || gate.pooled(), "{refusals} refused, and the proxy not seen pooling");
}

/// Found in review: behind a proxy seen pooling its connections, the notifications' answer was
/// asked for again on a new connection signed in each time (every minute when the answers are
/// held, as a proxy that keeps them till their end does), each sign-in holding the server's other
/// requests back until those out were answered: a long search out held them all up to 30 s. It's
/// asked for again without a sign-in: the proxy passes it on over one of the server's connections
/// signed in already (one not signed in says so, and the next is signed in).
#[test]
fn behind_a_pooling_proxy_the_notifications_are_asked_for_again_without_signing_in() {
    let mut d = Data::default();
    (d.streaming, d.stream_for) = (true, Duration::from_millis(1000));
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = fake_ews::serve(d);
    let proxy = Pooling::default().to(crate::http::Url::parse(&server.url).unwrap().port);
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    c.gate.pooling();
    let mut ear = c.listen(None, &[]).unwrap();
    let asked = || server.data.lock().unwrap().stream_timeouts.len();
    let began = Instant::now();
    while asked() < 1 {
        ear.heard(&c, Duration::from_millis(20)).unwrap();
    }
    // A search the server takes long over (a big folder's sync), out on another connection.
    server.data.lock().unwrap().sync_gate = Some(Duration::from_secs(8));
    let syncing = {
        let url = proxy.url();
        std::thread::spawn(move || {
            let other = Client::connect(&url, &user(), PASSWORD, "riley@contoso.example").unwrap();
            let _ = other.call(
                "<m:FindItem Traversal=\"Shallow\"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape>\
                 <m:ParentFolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:ParentFolderIds></m:FindItem>",
            );
        })
    };
    while server.data.lock().unwrap().held_searches == 0 && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    let signed = server.data.lock().unwrap().handshakes;
    // Asked for again three times.
    while asked() < 4 && began.elapsed() < Duration::from_secs(20) {
        ear.heard(&c, Duration::from_millis(50)).unwrap();
    }
    let took = began.elapsed();
    let again = server.data.lock().unwrap().handshakes - signed;
    server.data.lock().unwrap().sync_gate = None;
    syncing.join().unwrap();
    assert_eq!(asked(), 4);
    assert_eq!(again, 0, "signed in again to ask for the notifications");
    assert!(took < Duration::from_secs(7), "waited for the search out: {took:?}");
}

/// The notifications' answer asked for without a sign-in, passed on over a connection of the
/// server's not signed in (each client connection with its own): told to sign in, the next one
/// signs in, and listening goes on; never taken for a refused password.
#[test]
fn notifications_asked_for_without_a_sign_in_sign_in_when_told_to() {
    let mut d = Data::default();
    // Well past the shortest answer taken (300 ms here): the server's clock starts when the
    // request comes, the listener's once it's sent, the proxy and a sign-in between (a slow
    // runner took 400 ms for an answer ended at once).
    (d.streaming, d.stream_for) = (true, Duration::from_millis(1000));
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = fake_ews::serve(d);
    let proxy = Pooling { per_client: true, ..Default::default() }.to(crate::http::Url::parse(&server.url).unwrap().port);
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    c.gate.pooling();
    let mut ear = c.listen(None, &[]).unwrap();
    let began = Instant::now();
    while server.data.lock().unwrap().stream_timeouts.len() < 3 && began.elapsed() < Duration::from_secs(10) {
        ear.heard(&c, Duration::from_millis(50)).unwrap();
    }
    assert_eq!(server.data.lock().unwrap().stream_timeouts.len(), 3);
    assert_eq!(refused(&server), 0);
}

/// Issue #372: a proxy that passed a sign-in's answer to another of Exchange's servers than the
/// one that gave its challenge (each names itself in `X-FEServer`) had it refused, and that was
/// taken for a wrong password: the account asked for its password, which was right. Signed in
/// again on a new connection, it goes through once the proxy keeps the two halves together; and
/// the proxy isn't taken for one that pools its connections (a sign-in doesn't wait for the
/// requests out from then on).
#[test]
fn ntlm_signs_in_again_when_a_proxy_split_the_sign_in() {
    let (server, proxy) = behind(Pooling { split_answers: 1..3, ..Default::default() });
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    assert_eq!(c.mailboxes().unwrap().0.len(), 1);
    assert_eq!((refused(&server), server.data.lock().unwrap().handshakes), (2, 1), "two answers split, then signed in");
    assert_eq!(proxy.answers(), 3);
    assert!(!c.gate.pooled(), "a split sign-in isn't a proxy pooling its connections");
}

/// Issue #372: a proxy that always splits a sign-in between two of Exchange's servers is said to,
/// after two tries more, and the account doesn't ask for its password, which stays the one the
/// server took. The account then waits until asked: tried again by itself, as a connection lost
/// is, each round would be three answers more, which a proxy sharing its connections to the
/// server may count against the password. A message sent meanwhile stays in the Outbox.
#[test]
fn a_proxy_that_always_splits_the_sign_in_is_said_to() {
    let split = |e: &NetError| matches!(e, NetError::Split(m) if m.starts_with(quatrelle_model::PROXY_SPLIT) && m.ends_with(": EX01, EX02"));
    let (server, proxy) = behind(Pooling { split_answers: 1..usize::MAX, ..Default::default() });
    let e = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").err().unwrap();
    assert!(split(&e), "{e}");
    assert_eq!((proxy.answers(), refused(&server)), (3, 3), "the first answer and two more");

    let store = crate::fake::tests_store("ews-pooled-split");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let account =
        AccountConfig { id: "a1".into(), email: "riley@contoso.example".into(), username: user(), ews: Some(proxy.url()), ..Default::default() };
    pool.submit(Job::Start { account, password: Some(Secret::from(PASSWORD)) });
    // Past the first wait of an account tried again by itself (five seconds).
    let mut seen = Vec::new();
    let end = Instant::now() + Duration::from_secs(7);
    while Instant::now() < end {
        seen.extend(pool.wait(Duration::from_millis(100)));
    }
    let said = |e: &Event| matches!(e, Event::Status { status: SyncStatus::Error { error }, .. } if error.starts_with(quatrelle_model::PROXY_SPLIT));
    assert!(seen.iter().any(said), "{seen:?}");
    assert!(!seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })), "the password asked for: {seen:?}");
    assert_eq!(refused(&server), 6, "one more round, the account's, and no other");
    // A message sent meanwhile stays in the Outbox for the next sign-in: it isn't refused for good.
    let raw = b"From: riley@contoso.example\r\nTo: zoe@contoso.example\r\nSubject: Rota\r\nMessage-ID: <r1@x>\r\n\r\nx\r\n".to_vec();
    let recipients = vec!["zoe@contoso.example".to_string()];
    pool.submit(Job::Send {
        account: "a1".into(),
        id: 7,
        raw,
        from: "riley@contoso.example".into(),
        recipients,
        sent_folder: None,
        options: Default::default(),
    });
    let end = Instant::now() + Duration::from_secs(20);
    let fate = loop {
        match pool.wait(Duration::from_millis(100)) {
            Some(e @ (Event::Queued { id: 7, .. } | Event::SendFailed { id: 7, .. })) => break e,
            _ if Instant::now() > end => panic!("the message's fate never told"),
            _ => {}
        }
    };
    assert!(matches!(&fate, Event::Queued { error, .. } if error.starts_with(quatrelle_model::PROXY_SPLIT)), "{fate:?}");
    drop(pool);
    let _ = std::fs::remove_dir_all(store.root());
}

/// Issue #372: the notifications' own sign-in, on a connection of its own, split by the proxy
/// between two of Exchange's servers: signed in again twice, then said, never taken for a wrong
/// password (which would ask for it); the password the server took stays taken, and the proxy
/// isn't taken for one that pools its connections.
#[test]
fn the_notifications_sign_in_a_proxy_split_is_said_to() {
    let mut d = Data::default();
    (d.streaming, d.stream_for) = (true, Duration::from_millis(1000));
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    let server = fake_ews::serve(d);
    // The account's own sign-in goes through; every answer after it is split.
    let proxy = Pooling { split_answers: 2..usize::MAX, ..Default::default() }.to(crate::http::Url::parse(&server.url).unwrap().port);
    let c = Client::connect(&proxy.url(), &user(), PASSWORD, "riley@contoso.example").unwrap();
    let mut ear = c.listen(None, &[]).unwrap();
    let began = Instant::now();
    let e = loop {
        match ear.heard(&c, Duration::from_millis(50)) {
            Ok(_) if began.elapsed() < Duration::from_secs(10) => {}
            Ok(_) => panic!("never said"),
            Err(e) => break e,
        }
    };
    assert!(matches!(&e, NetError::Split(m) if m.starts_with(quatrelle_model::PROXY_SPLIT)), "{e}");
    assert_eq!((proxy.answers(), refused(&server)), (4, 3), "the account's, then the notifications' and two more");
    assert!(!c.gate.pooled());
    assert!(c.retry_sign_in().is_some(), "the password the server took stays taken");
}
