// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Tests of the whole account signed in with this computer's session: synced, told of changes,
//! found by Autodiscover; without a ticket it waits and starts again by itself; no password is
//! ever asked for, read from the keychain, kept or sent. Fabricated names only.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::ews::session_system::{self as fake_system, Domain};
use crate::fakes::fake_ews::Server;
use quatrelle_model::Checked;
use quatrelle_model::addr::kerberos::KerberosProblem;
use quatrelle_shield::Zeroizing;

const LEFT_BEHIND: &str = "a password left in the keychain";

/// A keychain with a password in it, which counts what it's asked and given.
#[derive(Default)]
struct Keychain {
    asked: AtomicUsize,
    given: AtomicUsize,
}

impl Credentials for Keychain {
    fn get(&self, _: &AccountConfig) -> Option<Zeroizing<String>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Some(Zeroizing::new(LEFT_BEHIND.to_string()))
    }
    fn set(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        self.given.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn delete(&self, _: &AccountConfig) {}
    fn get_smtp(&self, _: &AccountConfig) -> Option<Zeroizing<String>> {
        None
    }
    fn set_smtp(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Ok(())
    }
    fn delete_smtp(&self, _: &AccountConfig) {}
}

impl Keychain {
    fn untouched(&self) -> bool {
        self.asked.load(Ordering::SeqCst) == 0 && self.given.load(Ordering::SeqCst) == 0
    }
}

struct Bench {
    server: Server,
    domain: Arc<Domain>,
    keychain: Arc<Keychain>,
    pool: Pool,
    store: Store,
    account: AccountConfig,
    _kdc: FakeKdc,
}

fn bench(id: &str, make: impl FnOnce(&mut Data, &mut KerberosOnly)) -> Bench {
    let kdc = FakeKdc::start_serving_any_service(KdcMode::Normal);
    let mut d = Data::default();
    d.streaming = true;
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(
        &inbox,
        b"From: zoe@example.org\r\nSubject: Storyboard\r\nMessage-ID: <s1@example.org>\r\n\r\nHello\r\n",
        false,
        "2024-05-06T09:00:00Z",
    );
    let mut k = KerberosOnly::new(kdc.service_key());
    make(&mut d, &mut k);
    d.kerberos = Some(k);
    let server = serve(d);
    let host = format!("{id}.example");
    crate::stream::test_loopback(&[&host]);
    let domain = Domain::of(&kdc);
    fake_system::set(&host, Arc::new(domain.clone()));
    let mut account = account(id, &server.url.replace("127.0.0.1", &host), &kdc, LogonSecurity::Kerberos);
    account.kerberos = Some(KerberosConfig { session: true, ..Default::default() }.checked());
    let store = crate::fake::tests_store(id);
    let keychain = Arc::new(Keychain::default());
    let pool = Pool::new(store.clone(), keychain.clone());
    Bench { server, domain, keychain, pool, store, account, _kdc: kdc }
}

impl Bench {
    fn start(&mut self, password: Option<&str>) {
        self.pool.submit(Job::Start { account: self.account.clone(), password: password.map(Secret::from) });
    }

    /// The end: nothing but `Negotiate` was ever sent, and the keychain never touched.
    fn done(mut self) {
        assert!(self.keychain.untouched(), "the keychain was asked or given a password");
        let sent = self.server.data.lock().unwrap().authorizations.clone();
        assert!(sent.iter().all(|a| a.is_empty() || a == "Negotiate"), "{sent:?}");
        self.pool.shutdown();
        let _ = std::fs::remove_dir_all(self.store.root());
    }
}

fn online(e: &Event) -> bool {
    matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. })
}

fn asks(e: &Event) -> bool {
    matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })
}

fn says(e: &Event, p: KerberosProblem) -> bool {
    matches!(e, Event::Status { status: SyncStatus::Error { error }, .. } if *error == format!("session: {p:?}"))
}

/// The account syncs and is told of changes, the password in the keychain left alone; so is one
/// handed over by mistake.
#[test]
fn the_account_syncs_and_listens_without_a_password() {
    let mut b = bench("session-worker", |_, _| {});
    b.start(Some("typed by mistake"));
    let seen = until(&b.pool, "online", online);
    assert!(!seen.iter().any(asks), "{seen:?}");
    let listening = |b: &Bench| b.server.data.lock().unwrap().calls.iter().filter(|c| *c == "GetStreamingEvents").count();
    let end = Instant::now() + Duration::from_secs(30);
    while listening(&b) == 0 {
        assert!(Instant::now() < end, "never told of changes");
        let _ = b.pool.wait(Duration::from_millis(50));
    }
    let inbox = b.store.load_folders("session-worker").unwrap();
    assert!(inbox.iter().any(|f| f.total == 1), "{inbox:?}");
    assert!(b.domain.hosts.lock().unwrap().iter().all(|h| h == "session-worker.example"));
    b.done();
}

/// No ticket: said as it is, the account waits and tries again as when the network is cut; the
/// ticket there, it goes online by itself. No password is asked for at any time.
#[test]
fn without_a_ticket_it_waits_and_starts_again_by_itself() {
    let mut b = bench("session-no-ticket", |_, _| {});
    b.domain.ticket.store(false, Ordering::SeqCst);
    b.start(None);
    let mut seen = until(&b.pool, "no ticket", |e| says(e, KerberosProblem::NoTicket));
    b.domain.ticket.store(true, Ordering::SeqCst);
    seen.extend(until(&b.pool, "online by itself", online));
    assert!(!seen.iter().any(asks), "{seen:?}");
    b.done();
}

/// The ticket runs out while the account is online, and the notifications' connection is made again
/// then: they wait for the next one, and the account, still signed in, isn't cut for it.
#[test]
fn a_ticket_gone_stops_the_notifications_and_not_the_account() {
    let mut b = bench("session-ticket-gone", |d, _| d.stream_for = Duration::from_millis(300));
    b.start(None);
    until(&b.pool, "online", online);
    let listening = |b: &Bench| b.server.data.lock().unwrap().calls.iter().filter(|c| *c == "GetStreamingEvents").count();
    let end = Instant::now() + Duration::from_secs(40);
    let mut seen = Vec::new();
    while listening(&b) == 0 {
        assert!(Instant::now() < end, "never told of changes");
        seen.extend(b.pool.wait(Duration::from_millis(20)));
    }
    b.domain.ticket.store(false, Ordering::SeqCst);
    let begun = b.domain.begun();
    while b.domain.begun() == begun {
        assert!(Instant::now() < end, "the notifications weren't asked for again");
        seen.extend(b.pool.wait(Duration::from_millis(20)));
    }
    while let Some(e) = b.pool.wait(Duration::from_millis(500)) {
        seen.push(e);
    }
    assert!(!seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::Error { .. }, .. }) || asks(e)), "{seen:?}");
    b.done();
}

/// A ticket the server refuses, or a server that takes only NTLM: said once, not a password's
/// fault, and not tried again and again.
#[test]
fn a_refusal_never_asks_for_a_password() {
    for (id, ntlm_only) in [("session-worker-refused", false), ("session-worker-ntlm", true)] {
        let mut b = bench(id, |_, k| k.refuse_ticket = true);
        if ntlm_only {
            let mut d = b.server.data.lock().unwrap();
            (d.kerberos, d.ntlm_only) = (None, true);
        }
        b.start(None);
        let mut seen = until(&b.pool, "an error", |e| matches!(e, Event::Status { status: SyncStatus::Error { .. }, .. }));
        while let Some(e) = b.pool.wait(Duration::from_millis(600)) {
            seen.push(e);
        }
        assert!(!seen.iter().any(asks), "{seen:?}");
        assert_eq!(seen.iter().any(|e| says(e, KerberosProblem::TicketRefused)), !ntlm_only, "{seen:?}");
        assert!(b.domain.begun() <= 2, "{} sign-ins", b.domain.begun());
        b.done();
    }
}

/// Found by Autodiscover, signed in to with the session there too.
#[test]
fn autodiscover_finds_the_server_with_the_session() {
    let mut b = bench("session-auto", |_, _| {});
    b.account.email = "ana@session-auto.example".into();
    crate::ews::TEST_BASES.lock().unwrap().push((b.account.email.clone(), vec![b.account.ews.clone().unwrap()]));
    // It names itself under the name it's reached by.
    b.server.data.lock().unwrap().ews_url_said = b.account.ews.clone();
    b.account.ews = Some(crate::ews::AUTODISCOVER.into());
    b.start(None);
    let seen = until(&b.pool, "online or an error", |e| online(e) || matches!(e, Event::Status { status: SyncStatus::Error { .. }, .. }));
    assert!(seen.iter().any(online), "{seen:?}");
    b.done();
}

/// Working offline, and checking the settings: the keychain is left alone too.
#[test]
fn offline_and_the_check_leave_the_keychain_alone() {
    let mut b = bench("session-check", |_, _| {});
    b.pool.submit(Job::WorkOffline { on: true });
    b.start(Some("typed by mistake"));
    until(&b.pool, "offline", |e| matches!(e, Event::Status { status: SyncStatus::Offline, .. }));
    assert!(b.keychain.untouched(), "kept for later");
    b.pool.submit(Job::WorkOffline { on: false });
    until(&b.pool, "online", online);
    b.pool.submit(Job::CheckAccount { check: 7, account: b.account.clone(), password: Some(Secret::from("typed by mistake")), smtp_password: None });
    let seen = until(&b.pool, "checked", |e| matches!(e, Event::AccountChecked { check: 7, .. }));
    assert!(matches!(seen.last(), Some(Event::AccountChecked { incoming: Checked::Ok, .. })), "{seen:?}");
    b.done();
}
