// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a Kerberos account's worker: it signs EWS in with Kerberos under `Negotiate`, and a
//! new password lifts a refused one (the guard keeps fingerprints only). Everything is the
//! fakes' fabricated data (`EXAMPLE.ORG`, `ana`, `PASSWORD_STR`); no secret is written anywhere.

use super::*;
use crate::fakes::fake_ews::{Data, FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, serve};
use quatrelle_model::addr::kerberos::{KerberosConfig, LogonSecurity};
use std::time::{Duration, Instant};

fn account(id: &str, ews: &str, kdc: &FakeKdc, security: LogonSecurity) -> AccountConfig {
    AccountConfig {
        id: id.into(),
        email: "ana@example.org".into(),
        username: "ana".into(),
        ews: Some(ews.into()),
        kerberos: Some(KerberosConfig { security, realm: "EXAMPLE.ORG".into(), kdcs: vec![format!("127.0.0.1:{}", kdc.port())] }),
        ..Default::default()
    }
}

fn kerberos_server(kdc: &FakeKdc) -> crate::fakes::fake_ews::Server {
    let mut d = Data::default();
    d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.kerberos = Some(KerberosOnly::new(kdc.service_key()));
    serve(d)
}

fn until(pool: &Pool, what: &str, f: impl Fn(&Event) -> bool) -> Vec<Event> {
    let end = Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    while Instant::now() < end {
        if let Some(e) = pool.wait(Duration::from_millis(100)) {
            let hit = f(&e);
            seen.push(e);
            if hit {
                return seen;
            }
        }
    }
    panic!("timed out waiting for {what}; saw {seen:?}");
}

/// A worker of a Kerberos account signs EWS in with Kerberos: the ticket went through the
/// fake KDC once, and the account is online.
#[test]
fn a_worker_of_a_kerberos_account_signs_in_with_kerberos() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let server = kerberos_server(&kdc);
    let store = crate::fake::tests_store("worker-kerberos");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = account("k1", &server.url, &kdc, LogonSecurity::Negotiate);
    pool.submit(Job::Start { account: acc, password: Some(Secret(PASSWORD_STR.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // Two AS pairs: the requests' client, and the Autodiscover client, which carries the
    // account's Kerberos settings too (both sign in with Kerberos now).
    assert_eq!(kdc.as_requests(), 4, "the AS pair of each client");
    assert_eq!(kdc.tgs_requests(), 2, "one service ticket per client");
    assert_eq!(kdc.tgs_snames(), vec!["HTTP/127.0.0.1".to_string(), "HTTP/127.0.0.1".to_string()]);
    pool.submit(Job::Remove { account: "k1".into() });
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}

/// A password the realm refused once is asked for again (an `Auth` status), and a new password
/// — another fingerprint — signs in.
#[test]
fn a_new_password_lifts_the_refusal() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let server = kerberos_server(&kdc);
    let store = crate::fake::tests_store("worker-kerberos-refused");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = account("k2", &server.url, &kdc, LogonSecurity::Kerberos);
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret("a wrong password".into())) });
    until(&pool, "needs the password", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    let refused = kdc.as_requests();
    assert!(refused >= 1);
    // The same wrong password again: not sent again (the guard), asked for instead.
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret("a wrong password".into())) });
    until(&pool, "needs the password again", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    assert_eq!(kdc.as_requests(), refused, "the refused password was not sent again");
    // The right one: it goes, and the account is online.
    pool.submit(Job::Start { account: acc, password: Some(Secret(PASSWORD_STR.into())) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert_eq!(kdc.tgs_requests(), 2, "the requests' and the Autodiscover client's tickets");
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}

/// `account.findKdcs`'s job: the proposal comes back, and no credential was sent to get it.
#[test]
fn find_kdcs_proposes_the_realm_and_its_controllers() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let server = kerberos_server(&kdc);
    // A dedicated address, and any leftover hook entry for it removed first: other tests push
    // into TEST_BASES/TEST_SRVS and never take their entry out, and the lookup takes the first
    // match — in a full run a leftover "ana@example.org" would shadow this test's base.
    let email = "find.kdcs@probes.example.org";
    crate::dns::TEST_SRVS.lock().unwrap().retain(|(n, _)| n != "_kerberos._tcp.probes.example.org");
    crate::dns::TEST_SRVS
        .lock()
        .unwrap()
        .push(("_kerberos._tcp.probes.example.org".to_string(), vec![("kdc1.probes.example.org".to_string(), 88u16)]));
    // The probe asks the Autodiscover candidates (the test's base for the address); the fake
    // answers 401 Negotiate. The account carries the fake's address so the trust allows it.
    let acc = account("k3", &server.url, &kdc, LogonSecurity::Negotiate);
    crate::exchange::ews::TEST_BASES.lock().unwrap().retain(|(a, _)| a != email);
    crate::exchange::ews::TEST_BASES.lock().unwrap().push((email.to_string(), vec![server.url.clone()]));
    let store = crate::fake::tests_store("worker-find-kdcs");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::FindKdcs { email: email.into(), user: "ana".into(), account: Box::new(acc) });
    let seen = until(&pool, "the proposal", |e| matches!(e, Event::KdcsProposed { .. }));
    match seen.last() {
        Some(Event::KdcsProposed { email: got, proposal }) => {
            assert_eq!(got, email);
            let p = proposal.clone().expect("the fake offers Negotiate");
            assert_eq!(p.realm, "PROBES.EXAMPLE.ORG");
            assert_eq!(p.kdcs, vec!["kdc1.probes.example.org".to_string()]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(kdc.as_requests(), 0, "nothing was sent to any KDC");
    assert!(server.data.lock().unwrap().authorizations.iter().all(|a| a.is_empty()), "no credential was sent");
    crate::exchange::ews::TEST_BASES.lock().unwrap().pop();
    crate::dns::TEST_SRVS.lock().unwrap().pop();
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}
