// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A sign-in page looked for and confirmed, as the window asks for it: what the page's own host
//! hears before and after the click, a wait for the browser left, and accounts that are set
//! already, whatever their server announces.

use std::net::TcpStream;

use quatrelle_model::{Checked, SyncStatus};

use super::*;
use crate::ews::TEST_BASES;
use crate::fakes::fake_oidc::announcing::{Announced, BASIC, Front, bearer, document};
use crate::fakes::fake_oidc::{CLIENT, EMAIL, FakeOidc, Knobs, start};
use crate::worker::MemoryCredentials;

const MAIL: &str = "mail.pool.example.org";

fn issuer(oidc: &FakeOidc) -> String {
    format!("{}/realms/demo", oidc.base)
}

/// A mail server that announces the page `issuer`.
fn announces(issuer: &str) -> Front {
    crate::stream::test_loopback(&[MAIL]);
    Front::start(|port| Announced::new(vec![bearer(&format!("http://{MAIL}:{port}/adfs/oauth2/authorize")), BASIC.into()], document(issuer)))
}

fn asks_at(email: &str, front: &Front) {
    TEST_BASES.lock().unwrap().push((email.into(), vec![front.autodiscover(MAIL)]));
}

fn pool() -> Pool {
    Pool::new(Store::memory(), Arc::new(MemoryCredentials::default()))
}

/// The events up to the one `f` takes.
fn until(pool: &Pool, what: &str, f: impl Fn(&Event) -> bool) -> Vec<Event> {
    let end = Instant::now() + Duration::from_secs(60);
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
    panic!("timed out waiting for {what} after {} events", seen.len());
}

fn account(oidc: &FakeOidc, ews: &str) -> AccountConfig {
    AccountConfig {
        id: "p1".into(),
        email: EMAIL.into(),
        username: EMAIL.into(),
        ews: Some(ews.into()),
        oauth: Some("oidc".into()),
        oidc_issuer: Some(issuer(oidc)),
        oidc_client_id: Some(CLIENT.into()),
        ..Default::default()
    }
}

/// Until the user confirms, the page's host hears nothing and no browser opens; once
/// confirmed (the account's check, with the issuer found), its document is read, then its page
/// opens as for one typed by hand.
#[test]
fn the_pages_host_hears_nothing_before_the_click() {
    let oidc = start(Knobs::default());
    let front = announces(&issuer(&oidc));
    let email = "before@pool.example.org";
    asks_at(email, &front);
    let mut p = pool();
    p.submit(Job::FindSignInPage { find: 7, email: email.into() });
    let seen = until(&p, "the page", |e| matches!(e, Event::SignInPageFound { .. }));
    assert!(
        matches!(seen.as_slice(), [Event::SignInPageFound { find: 7, email: m, issuer: Some(i), .. }] if m == email && *i == issuer(&oidc)),
        "one event, the page"
    );
    std::thread::sleep(Duration::from_millis(300));
    assert!(oidc.seen().is_empty(), "asked before the click: {:?}", oidc.seen());
    assert!(p.wait(Duration::from_millis(200)).is_none(), "nothing more, and no page opened");

    p.submit(Job::CheckAccount { check: 1, account: account(&oidc, &front.ews(MAIL)), password: None, smtp_password: None });
    let seen = until(&p, "the browser", |e| matches!(e, Event::OpenUrl { .. }));
    let Some(Event::OpenUrl { url }) = seen.last() else { panic!("no page") };
    assert!(url.starts_with(&format!("{}/auth?", issuer(&oidc))), "the page's own address");
    assert_eq!(oidc.seen(), ["GET /realms/demo/.well-known/openid-configuration"]);
    p.submit(Job::StopCheck { check: 1 });
}

/// The port a sign-in page answers to on this computer, from the address opened.
fn answers_to(url: &str) -> u16 {
    let back = url.split("redirect_uri=").nth(1).and_then(|r| r.split('&').next()).unwrap_or_default();
    crate::oauth::unpct(back).trim_end_matches('/').rsplit(':').next().and_then(|p| p.parse().ok()).unwrap_or(0)
}

/// Cancel while the browser is waited for: the wait ends, so what the page answers later goes
/// nowhere, and no page opens again.
#[test]
fn a_check_left_waits_for_no_page_and_opens_none() {
    // A page that refuses the lasting scope is opened a second time: not once left.
    let oidc = start(Knobs { refuse_offline: Some("invalid_scope"), ..Default::default() });
    let mut p = pool();
    p.submit(Job::CheckAccount { check: 4, account: account(&oidc, "http://127.0.0.1:9/EWS/Exchange.asmx"), password: None, smtp_password: None });
    let seen = until(&p, "the browser", |e| matches!(e, Event::OpenUrl { .. }));
    let Some(Event::OpenUrl { url }) = seen.last() else { panic!("no page") };
    let port = answers_to(url);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok(), "waited for");
    p.submit(Job::StopCheck { check: 4 });
    let end = Instant::now() + Duration::from_secs(15);
    while TcpStream::connect(("127.0.0.1", port)).is_ok() {
        assert!(Instant::now() < end, "still waited for");
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = crate::http::get(url, 64 * 1024);
    while let Some(e) = p.wait(Duration::from_millis(500)) {
        assert!(!matches!(e, Event::OpenUrl { .. } | Event::AccountChecked { incoming: Checked::Ok, .. }), "a page opened again, or a check passed");
    }
    assert!(!oidc.seen().iter().any(|l| l.contains("/token")), "{:?}", oidc.seen());
}

/// Working offline, no page is looked for.
#[test]
fn offline_no_page_is_looked_for() {
    let front = announces("https://auth.example.org/realms/exemple");
    let email = "offline@pool.example.org";
    asks_at(email, &front);
    let mut p = pool();
    p.submit(Job::WorkOffline { on: true });
    p.submit(Job::FindSignInPage { find: 1, email: email.into() });
    until(&p, "the answer", |e| matches!(e, Event::SignInPageFound { find: 1, issuer: None, .. }));
    assert!(front.seen().is_empty());
}

/// An account that signs in on a page already, its server announcing something else.
fn started_with(challenges: impl FnOnce(u16) -> Vec<String>) -> (FakeOidc, Front, Vec<Event>) {
    crate::stream::test_loopback(&[MAIL]);
    let oidc = start(Knobs::default());
    oidc.takes_refresh("kept-before");
    let front = Front::start(|port| Announced::new(challenges(port), document("https://auth.example.org/realms/other")));
    let mut p = pool();
    p.submit(Job::Start { account: account(&oidc, &front.ews(MAIL)), password: Some(Secret::from("kept-before")) });
    let seen = until(&p, "the refusal", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. } | SyncStatus::Error { .. }, .. }));
    p.submit(Job::Remove { account: "p1".into() });
    (oidc, front, seen)
}

/// An account that signs in on a page keeps it: its server announcing another isn't
/// followed, neither its authority nor the page it names is asked anything, and no page opens.
#[test]
fn an_account_on_a_page_never_follows_another_announced() {
    let (oidc, front, seen) = started_with(|port| vec![bearer(&format!("http://{MAIL}:{port}/adfs/oauth2/authorize")), BASIC.into()]);
    assert!(!front.seen().is_empty(), "the server was asked");
    assert_eq!(front.documents(), [""; 0], "its authority was asked");
    assert!(oidc.seen().iter().any(|l| l.contains("/token")), "its own page is the one it signs in on");
    assert!(!seen.iter().any(|e| matches!(e, Event::OpenUrl { .. } | Event::SignInPageFound { .. })));
    assert!(front.seen().iter().all(|r| !r.contains("Authorization: Basic")), "never the password");
}

/// The server announcing `Basic` alone doesn't bring it back to a password.
#[test]
fn an_account_on_a_page_never_goes_back_to_a_password() {
    let (_, front, seen) = started_with(|_| vec![BASIC.into()]);
    assert!(!front.seen().is_empty(), "the server was asked");
    assert!(front.seen().iter().all(|r| !r.contains("Authorization: Basic") && !r.contains("Authorization: NTLM")), "a password went");
    assert!(
        seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { error } | SyncStatus::Error { error }, .. } if error.contains("organisation's sign-in"))),
        "said for what it is"
    );
}
