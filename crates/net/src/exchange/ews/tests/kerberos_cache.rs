// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Kerberos sign-in from the service ticket kept in memory, over the fake EWS and the fake
//! KDC: a later token needs no controller, a ticket the server refuses is dropped and the full
//! exchange follows without the guard hearing of a refusal, a short-lived ticket is never kept.
//! Each test has a cache of its own (the cache is per thread in the tests) and a user name of
//! its own (the guard is per process). Everything is fabricated: `EXAMPLE.ORG`, `PASSWORD_STR`.

use super::*;
use crate::exchange::kerberos::guard;
use crate::fakes::fake_ews::{Data, FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, Server, serve};
use quatrelle_model::addr::kerberos::{KerberosConfig, KerberosProblem, LogonSecurity};
use std::time::{Duration, Instant};

const GET_FOLDER: &str = "<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id=\"inbox\"/></m:FolderIds></m:GetFolder>";

fn cfg(kdc: &FakeKdc, security: LogonSecurity) -> KerberosConfig {
    KerberosConfig { security, realm: "EXAMPLE.ORG".into(), kdcs: vec![format!("127.0.0.1:{}", kdc.port())], session: false }
}

fn server_for(kdc: &FakeKdc, streaming: bool, make: impl FnOnce(&mut KerberosOnly)) -> (Server, KerberosOnly) {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    (d.streaming, d.stream_for) = (streaming, Duration::from_millis(1000));
    let mut k = KerberosOnly::new(kdc.service_key());
    make(&mut k);
    d.kerberos = Some(k.clone());
    (serve(d), k)
}

fn connect(server: &Server, kdc: &FakeKdc, user: &str, security: LogonSecurity) -> Result<Client> {
    Client::connect_kerberos(&server.url, user, PASSWORD_STR, &format!("{user}@example.org"), None, &cfg(kdc, security))
}

fn name(user: &str) -> String {
    format!("{user}@EXAMPLE.ORG")
}

#[test]
fn behind_a_gateway_that_forgets_the_sign_in_the_controller_is_asked_once() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = server_for(&kdc, false, |k| k.forget_each = true);
    let c = connect(&server, &kdc, "kept1", LogonSecurity::Negotiate).unwrap();
    for _ in 0..3 {
        c.call(GET_FOLDER).unwrap();
    }
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (2, 1), "one full exchange for four tokens");
    assert_eq!(k.seen().checked, 4, "four tokens, each taken by the acceptor");
    assert_eq!(k.seen().refused, 0);
    // A second connection of the account (a sibling, a pool's) goes on without the controller.
    let s = connect(&server, &kdc, "kept1", LogonSecurity::Negotiate).unwrap();
    s.call(GET_FOLDER).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (2, 1));
    assert_eq!(k.seen().checked, 6);
}

#[test]
fn a_new_connection_signs_in_without_the_controller() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = server_for(&kdc, false, |_| {});
    let first = connect(&server, &kdc, "kept2", LogonSecurity::Kerberos).unwrap();
    first.call(GET_FOLDER).unwrap();
    let second = connect(&server, &kdc, "kept2", LogonSecurity::Kerberos).unwrap();
    second.call(GET_FOLDER).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (2, 1));
    assert_eq!(k.seen().checked, 2);
    assert_eq!(server.data.lock().unwrap().handshakes, 2);
    // One connection a token, the second after its own 401, as the first.
    let d = server.data.lock().unwrap();
    assert_eq!(d.authorizations, vec!["", "Negotiate", "", "", "Negotiate", ""], "a call on a connection signed in goes without a header");
}

#[test]
fn a_ticket_the_server_refuses_once_is_dropped_and_the_full_exchange_follows() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = server_for(&kdc, false, |_| {});
    let first = connect(&server, &kdc, "kept3", LogonSecurity::Negotiate).unwrap();
    first.call(GET_FOLDER).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (2, 1));
    k.refuse_next(1);
    // In Négocier too: the refused kept ticket is no refused password, and no NTLM follows.
    let second = connect(&server, &kdc, "kept3", LogonSecurity::Negotiate).unwrap();
    second.call(GET_FOLDER).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (4, 2), "the entry was dropped, the full exchange made");
    assert_eq!(k.seen().refused, 1);
    assert_eq!(k.seen().checked, 2, "the first token, and the second connection's new one");
    assert!(!guard::refused(&name("kept3"), PASSWORD_STR), "the guard heard of no refusal");
    assert_eq!(server.data.lock().unwrap().handshakes, 2, "no NTLM sign-in");
    // The new ticket was kept in its place.
    let third = connect(&server, &kdc, "kept3", LogonSecurity::Negotiate).unwrap();
    third.call(GET_FOLDER).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (4, 2));
}

#[test]
fn a_ticket_refused_on_a_cut_connection_goes_again_on_a_new_one() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = server_for(&kdc, false, |_| {});
    connect(&server, &kdc, "kept4", LogonSecurity::Kerberos).unwrap();
    k.refuse_next(1);
    let second = Client::new(&server.url, "kept4", PASSWORD_STR, "kept4@example.org").unwrap().with_kerberos(&cfg(&kdc, LogonSecurity::Kerberos));
    second.call(GET_FOLDER).expect("signed in at last, with the controller");
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (4, 2));
}

#[test]
fn a_ticket_ending_in_four_minutes_is_never_kept() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal).with_ticket_lifetime(Duration::from_secs(4 * 60));
    let (server, _k) = server_for(&kdc, false, |_| {});
    let first = connect(&server, &kdc, "kept5", LogonSecurity::Kerberos).unwrap();
    first.call(GET_FOLDER).unwrap();
    let second = connect(&server, &kdc, "kept5", LogonSecurity::Kerberos).unwrap();
    second.call(GET_FOLDER).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (4, 2), "each connection asks the controller");
}

#[test]
fn a_false_ap_rep_to_a_kept_ticket_is_a_refusal_and_the_entry_goes() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = server_for(&kdc, false, |_| {});
    connect(&server, &kdc, "kept6", LogonSecurity::Kerberos).unwrap();
    server.data.lock().unwrap().kerberos.as_mut().unwrap().replay_ap_rep = true;
    let e = connect(&server, &kdc, "kept6", LogonSecurity::Kerberos).err();
    assert!(matches!(e, Some(NetError::Kerberos(KerberosProblem::TicketRefused))), "{e:?}");
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (2, 1), "the controller wasn't asked for it");
    server.data.lock().unwrap().kerberos.as_mut().unwrap().replay_ap_rep = false;
    connect(&server, &kdc, "kept6", LogonSecurity::Kerberos).unwrap();
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (4, 2), "the false AP-REP dropped the entry");
}

#[test]
fn another_password_or_host_or_name_finds_no_ticket() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = server_for(&kdc, false, |_| {});
    connect(&server, &kdc, "kept7", LogonSecurity::Kerberos).unwrap();
    // Another name: its own exchange.
    connect(&server, &kdc, "kept7b", LogonSecurity::Kerberos).unwrap();
    assert_eq!(kdc.tgs_requests(), 2);
    // Another host (the same server by its name): its own ticket too.
    let by_name = server.url.replace("127.0.0.1", "localhost");
    Client::connect_kerberos(&by_name, "kept7", PASSWORD_STR, "kept7@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos)).unwrap();
    assert_eq!(kdc.tgs_requests(), 3);
    assert_eq!(kdc.tgs_snames().last().map(String::as_str), Some("HTTP/localhost"));
    // Another password: refused by the fake KDC, the old entry wiped, never a ticket of the old one.
    let wrong = Client::connect_kerberos(&server.url, "kept7", "another password", "kept7@example.org", None, &cfg(&kdc, LogonSecurity::Kerberos));
    assert!(matches!(wrong.err(), Some(NetError::Auth(_))));
    assert!(kdc.as_requests() >= 7, "the new password went to the controller: {}", kdc.as_requests());
}

#[test]
fn the_notifications_use_the_kept_ticket_too() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = server_for(&kdc, true, |_| {});
    let c = connect(&server, &kdc, "kept8", LogonSecurity::Kerberos).unwrap();
    let mut ear = c.listen(None, &[]).unwrap();
    let began = Instant::now();
    while server.data.lock().unwrap().stream_timeouts.is_empty() && began.elapsed() < Duration::from_secs(10) {
        ear.heard(&c, Duration::from_millis(20)).unwrap();
    }
    assert!(!server.data.lock().unwrap().stream_timeouts.is_empty(), "the stream was asked for");
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (2, 1), "the stream's token came from the kept ticket");
    assert!(k.seen().checked >= 2);
}

#[test]
fn a_kept_ticket_the_server_refuses_on_the_stream_opens_it_again_with_the_controller() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, k) = server_for(&kdc, true, |_| {});
    let c = connect(&server, &kdc, "kept9", LogonSecurity::Kerberos).unwrap();
    let mut ear = c.listen(None, &[]).unwrap();
    k.refuse_next(1);
    let began = Instant::now();
    while server.data.lock().unwrap().stream_timeouts.is_empty() && began.elapsed() < Duration::from_secs(10) {
        ear.heard(&c, Duration::from_millis(20)).expect("no refused password");
    }
    assert!(!server.data.lock().unwrap().stream_timeouts.is_empty(), "the stream was opened at last");
    assert_eq!((kdc.as_requests(), kdc.tgs_requests()), (4, 2), "after the refusal, the controller's exchange");
    assert_eq!(k.seen().refused, 1);
    assert!(!guard::refused(&name("kept9"), PASSWORD_STR));
}

/// The stream's Kerberos sign-in waits for its answer's head, which a server may keep for
/// minutes: it doesn't outlast the answer asked for, so one let go leaves nothing of it in the
/// client (here the kept ticket's key; a full exchange's context is held the same way).
#[test]
fn a_stream_let_go_before_its_head_takes_its_kerberos_sign_in_with_it() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let (server, _k) = server_for(&kdc, true, |_| {});
    let c = connect(&server, &kdc, "kept10", LogonSecurity::Kerberos).unwrap();
    server.data.lock().unwrap().stream_head_held = true;
    let mut ear = c.listen(None, &[]).unwrap();
    ear.heard(&c, Duration::from_millis(20)).unwrap();
    assert!(ear.kerberos_waits(), "the sign-in waits for the head");
    ear.ask_shorter();
    assert!(!ear.kerberos_waits(), "the answer was let go, and its sign-in with it");
}
