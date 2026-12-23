// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of a Kerberos account's worker: it signs EWS in with Kerberos under `Negotiate`, and a
//! password typed, new or the same, lifts a refused one (the guard keeps fingerprints only). Everything is the
//! fakes' fabricated data (`EXAMPLE.ORG`, `ana`, `PASSWORD_STR`); no secret is written anywhere.

use super::*;
use crate::fakes::fake_ews::{Data, FakeKdc, KdcMode, KerberosOnly, PASSWORD_STR, serve};
use quatrelle_model::addr::kerberos::{KerberosConfig, LogonSecurity};
use std::time::{Duration, Instant};

mod session;

fn account(id: &str, ews: &str, kdc: &FakeKdc, security: LogonSecurity) -> AccountConfig {
    AccountConfig {
        id: id.into(),
        email: "ana@example.org".into(),
        username: "ana".into(),
        ews: Some(ews.into()),
        kerberos: Some(KerberosConfig { security, realm: "EXAMPLE.ORG".into(), kdcs: vec![format!("127.0.0.1:{}", kdc.port())], session: false }),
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
    pool.submit(Job::Start { account: acc, password: Some(Secret::from(PASSWORD_STR)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    // The requests' client and the Autodiscover client both sign in with Kerberos; the second
    // one finds the service ticket the first one kept when they run on one thread (the cache is
    // per thread in the tests), and asks the controller itself otherwise: one or two full
    // exchanges, each an AS pair and a TGS.
    assert!((1..=2).contains(&kdc.tgs_requests()), "{}", kdc.tgs_requests());
    assert_eq!(kdc.as_requests(), 2 * kdc.tgs_requests(), "the AS pair of each exchange");
    assert!(kdc.tgs_snames().iter().all(|n| n == "HTTP/127.0.0.1"));
    pool.submit(Job::Remove { account: "k1".into() });
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}

/// A password the realm refused once is asked for again (an `Auth` status) and never sent again
/// on its own (a reconnection takes it from the keychain); typed again, it is sent once more;
/// a new password — another fingerprint — signs in. A name of its own: the guard is the whole
/// process's, and another test's password typed for the same name lifted it.
#[test]
fn a_new_password_lifts_the_refusal() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let server = kerberos_server(&kdc);
    let store = crate::fake::tests_store("worker-kerberos-refused");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig { username: "guard-refused".into(), ..account("k2", &server.url, &kdc, LogonSecurity::Kerberos) };
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret::from("a wrong password")) });
    until(&pool, "needs the password", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    let refused = kdc.as_requests();
    assert!(refused >= 1);
    // A reconnection, the password from the keychain: not sent again (the guard), asked for.
    pool.submit(Job::Start { account: acc.clone(), password: None });
    until(&pool, "needs the password again", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    assert_eq!(kdc.as_requests(), refused, "the refused password was sent again on its own");
    // The same wrong password typed again: the user's own try, sent once, refused again.
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret::from("a wrong password")) });
    until(&pool, "needs the password once more", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    let typed = kdc.as_requests();
    assert!(typed > refused, "the password typed again wasn't sent");
    pool.submit(Job::Start { account: acc.clone(), password: None });
    until(&pool, "needs the password after that", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    assert_eq!(kdc.as_requests(), typed, "refused again, it isn't sent again on its own");
    // The right one: it goes, and the account is online.
    pool.submit(Job::Start { account: acc, password: Some(Secret::from(PASSWORD_STR)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!((1..=2).contains(&kdc.tgs_requests()), "the requests' and the Autodiscover client's tickets: {}", kdc.tgs_requests());
    pool.shutdown();
    let _ = std::fs::remove_dir_all(store.root());
}

/// A refusal that wasn't the password's (an NTLM answer a busy server or a proxy refused, a
/// controller not up to date yet) is lifted by the user typing the password again, the same
/// one: a password typed is sent, once. A name of its own: the guard is the whole process's.
#[test]
fn the_same_password_typed_again_is_sent() {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let server = kerberos_server(&kdc);
    let store = crate::fake::tests_store("worker-kerberos-typed-again");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    let acc = AccountConfig { username: "guard-typed".into(), ..account("k5", &server.url, &kdc, LogonSecurity::Negotiate) };
    crate::exchange::kerberos::guard::refuse_ntlm("guard-typed@EXAMPLE.ORG", PASSWORD_STR);
    pool.submit(Job::Start { account: acc, password: Some(Secret::from(PASSWORD_STR)) });
    let seen = until(&pool, "online or asked for the password", |e| {
        matches!(e, Event::Status { status: SyncStatus::Online { .. } | SyncStatus::NeedsPassword { .. }, .. })
    });
    assert!(kdc.as_requests() >= 1, "the password typed again went nowhere");
    assert!(matches!(seen.last(), Some(Event::Status { status: SyncStatus::Online { .. }, .. })), "{seen:?}");
    pool.submit(Job::Remove { account: "k5".into() });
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

/// The service tickets kept in memory go with the account's removal, a password given, and a
/// clean stop. (The cache is per thread in the tests, and these jobs run on the submitting
/// thread: the test thread's own sign-ins are the ones that find, or don't find, a ticket.)
#[test]
fn removing_an_account_giving_a_password_or_stopping_forgets_the_kept_tickets() {
    use crate::exchange::kerberos::forget_tickets_of;
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let server = kerberos_server(&kdc);
    let acc = account("k3", &server.url, &kdc, LogonSecurity::Negotiate);
    let cfg = acc.kerberos.clone().unwrap();
    // A sign-in of the account's own name on this thread: whether it went to the controller.
    let asked = |_when: &str| {
        let before = kdc.tgs_requests();
        crate::ews::Client::connect_kerberos(&server.url, "ana", PASSWORD_STR, "ana@example.org", None, &cfg).unwrap();
        kdc.tgs_requests() - before == 1
    };
    let store = crate::fake::tests_store("worker-kerberos-forget");
    let mut pool = Pool::new(store.clone(), Arc::new(MemoryCredentials::default()));
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret::from(PASSWORD_STR)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(asked("first"), "nothing kept on this thread yet");
    assert!(!asked("second"), "the ticket is kept");
    // A password given again: the entry goes.
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret::from(PASSWORD_STR)) });
    until(&pool, "online again", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    assert!(asked("after the password"), "a password given forgets the kept ticket");
    assert!(!asked("kept again"));
    // The account removed: its entry goes.
    pool.submit(Job::Remove { account: "k3".into() });
    assert!(asked("after the removal"), "the removal forgets the kept ticket");
    assert!(!asked("kept once more"));
    // Directly, by the account's settings.
    forget_tickets_of(&acc);
    assert!(asked("after the forgetting"));
    assert!(!asked("and again"));
    // A clean stop clears the cache.
    pool.shutdown();
    assert!(asked("after the stop"), "the clean stop cleared the cache");
    let _ = std::fs::remove_dir_all(store.root());
}
