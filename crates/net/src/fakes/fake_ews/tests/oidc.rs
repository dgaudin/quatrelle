// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An OpenID Connect account over EWS: the token refreshed before it runs out, the newest
//! refresh token kept, a refresh naming someone else or refused asking to sign in again.

use super::*;
use crate::fakes::fake_oidc::{CLIENT, FakeOidc, Knobs, start};
use crate::worker::Credentials as _;

/// An account signed in through the fake issuer, its EWS at `server_url`.
fn oidc_account(server_url: &str, oidc: &FakeOidc, id: &str) -> AccountConfig {
    AccountConfig {
        id: id.into(),
        email: "ana@example.org".into(),
        username: "ana@example.org".into(),
        ews: Some(server_url.to_string()),
        oauth: Some("oidc".into()),
        oidc_issuer: Some(format!("{}/realms/demo", oidc.base)),
        oidc_client_id: Some(CLIENT.into()),
        ..Default::default()
    }
}

/// A browser sign-in against the fake issuer, to get a refresh token for the keychain.
fn sign_in(oidc: &FakeOidc) -> crate::oauth::oidc::OidcSignIn {
    let acc = oidc_account("http://127.0.0.1:9/EWS/Exchange.asmx", oidc, "tmp");
    let mut open = |url: &str| -> std::result::Result<(), String> {
        let u = url.to_string();
        std::thread::spawn(move || {
            let _ = crate::http::get(&u, 64 * 1024);
        });
        Ok(())
    };
    crate::oauth::oidc::oidc_sign_in(&acc, &mut open, Duration::from_secs(10)).unwrap()
}

/// The fake EWS in bearer mode, with an Inbox holding one message.
fn bearer_server(name: &str) -> (Server, Arc<Mutex<Data>>) {
    let mut d = Data::default();
    let inbox = d.folder("Inbox", None, Some("inbox"), "IPF.Note");
    d.deliver(&inbox, &mail("Storyboard", "m1"), false, "2024-05-06T09:00:00Z");
    d.bearer = true;
    let server = serve(d);
    let data = server.data.clone();
    let _ = name;
    (server, data)
}

/// A token run out overnight is refreshed before the first request: the server sees no 401
/// and gets the new token, not the stale one.
#[test]
fn a_token_run_out_overnight_is_refreshed_before_the_first_request() {
    let oidc = start(Knobs::default());
    let s = sign_in(&oidc);
    let (server, data) = bearer_server("ews-oidc-overnight");
    let store = crate::fake::tests_store("ews-oidc-overnight");
    let pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let acc = oidc_account(&server.url, &oidc, "a1");
    let stale = crate::oauth::Tokens {
        access: "stale-token".into(),
        refresh: None,
        expires_at: crate::oauth::now_unix() - 100,
        granted: String::new(),
        user: None,
        tenant: None,
        id_token: None,
    };
    let auth = crate::worker::Auth::held(s.tokens.refresh.as_deref().unwrap(), Some(stale));
    let mut w = crate::worker::worker_on(acc, auth, store, &pool);
    crate::worker::connect_for_test(&mut w).unwrap();
    eventually("the fresh token reached the server", || data.lock().unwrap().bearer_seen.iter().any(|t| *t == oidc.access_token()));
    let d = data.lock().unwrap();
    assert!(!d.bearer_seen.iter().any(|t| t == "stale-token"), "the stale token was never sent: {:?}", d.bearer_seen);
    assert_eq!(d.bearer_refusals, 0, "no 401: refreshed before the first request");
    assert!(oidc.seen().contains(&"POST /realms/demo/token".to_string()), "{:?}", oidc.seen());
}

/// After a refresh, the keychain holds the newest refresh token (the provider hands out a new
/// one each time).
#[test]
fn the_newest_refresh_token_is_kept() {
    let oidc = start(Knobs::default());
    let s = sign_in(&oidc);
    let (server, _data) = bearer_server("ews-oidc-keep");
    let store = crate::fake::tests_store("ews-oidc-keep");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    let acc = oidc_account(&server.url, &oidc, "a1");
    let first_refresh = s.tokens.refresh.clone().unwrap();
    pool.submit(Job::Start { account: acc.clone(), password: Some(Secret(first_refresh)) });
    until(&pool, "online", |e| matches!(e, Event::Status { status: SyncStatus::Online { .. }, .. }));
    eventually("the keychain holds the newest refresh token", || creds.get(&acc).as_deref() == Some(oidc.refresh_token().as_str()));
    assert_ne!(creds.get(&acc).as_deref(), Some(s.tokens.refresh.as_deref().unwrap()));
    drop(pool);
}

/// A refresh whose ID token names another address asks to sign in again.
#[test]
fn a_refresh_naming_someone_else_asks_to_sign_in_again() {
    let oidc = start(Knobs { id_token_on_refresh: true, refresh_email: Some("bob@example.org".into()), ..Default::default() });
    let s = sign_in(&oidc);
    let (server, _data) = bearer_server("ews-oidc-else");
    let store = crate::fake::tests_store("ews-oidc-else");
    let mut pool = crate::worker::Pool::new(store.clone(), Arc::new(crate::worker::MemoryCredentials::default()));
    let acc = oidc_account(&server.url, &oidc, "a1");
    pool.submit(Job::Start { account: acc, password: Some(Secret(s.tokens.refresh.unwrap())) });
    let seen = until(
        &pool,
        "sign-in asked again",
        |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { error }, .. } if error.contains("bob@example.org")),
    );
    assert!(seen.iter().any(|e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. })), "{seen:?}");
    // The server was never asked with a token: the refresh itself was refused.
    assert_eq!(_data.lock().unwrap().bearer_seen.len(), 0, "no request went out with a token naming someone else");
    drop(pool);
}

/// A refused refresh asks to sign in again (NeedsPassword); no password is tried — an OIDC
/// account has none.
#[test]
fn a_refused_refresh_asks_to_sign_in_again() {
    let oidc = start(Knobs { refresh_refused: true, ..Default::default() });
    let s = sign_in(&oidc);
    let (server, data) = bearer_server("ews-oidc-refused");
    let store = crate::fake::tests_store("ews-oidc-refused");
    let creds = Arc::new(crate::worker::MemoryCredentials::default());
    let mut pool = crate::worker::Pool::new(store.clone(), creds.clone());
    let acc = oidc_account(&server.url, &oidc, "a1");
    pool.submit(Job::Start { account: acc, password: Some(Secret(s.tokens.refresh.unwrap())) });
    until(&pool, "sign-in asked again", |e| matches!(e, Event::Status { status: SyncStatus::NeedsPassword { .. }, .. }));
    assert_eq!(data.lock().unwrap().bearer_refusals, 0, "the EWS server was never asked: the refresh was refused first");
    assert!(data.lock().unwrap().bearer_seen.is_empty());
    // And nothing was tried as a password: no Basic, no NTLM reached the server.
    let d = data.lock().unwrap();
    assert!(d.authorizations.iter().all(|a| a.is_empty() || a == "Bearer"), "{:?}", d.authorizations);
    drop(pool);
}
