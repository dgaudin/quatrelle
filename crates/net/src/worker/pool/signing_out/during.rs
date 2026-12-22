// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account removed while its sign-in is being refreshed (a token server that is slow, often
//! why the account goes): the new refresh token its answer brings stays nowhere, and an OpenID
//! Connect issuer is given back the newest one. The refresh is held by the test until the account
//! is gone.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::sync::MutexGuard;

use super::tests::{account, issuer};
use super::*;
use crate::fakes::fake_oidc::{Knobs, start};

/// Wait until `done`, 20 s at most: whether it came.
fn within_20_s(done: impl Fn() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(20);
    while !done() {
        if Instant::now() > until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// The tokens the issuer was given back.
fn given_back(f: &crate::fakes::fake_oidc::FakeOidc) -> Vec<String> {
    f.revoked().iter().flat_map(|form| form.iter().filter(|(k, _)| k == "token").map(|(_, v)| v.clone())).collect()
}

/// The account removed as the engine does it.
fn remove(pool: &mut Pool, acc: &AccountConfig) {
    pool.submit(Job::RevokeSignIn { account: acc.clone() });
    pool.submit(Job::Remove { account: acc.id.clone() });
}

/// The lock a refresh waits for, and the test's hold of it.
fn held(lock: &Mutex<()>) -> MutexGuard<'_, ()> {
    lock.lock().unwrap()
}

/// An OpenID Connect account removed as its connection refreshes its token: what the refresh
/// brings (`refresh-1`) goes back to the issuer, and the keychain keeps nothing.
#[test]
fn a_token_refreshed_as_its_account_goes_is_given_back_and_not_kept() {
    let lock = Arc::new(Mutex::new(()));
    let holding = held(&lock);
    let f = start(Knobs { revocation: true, refresh_held: Some(lock.clone()), ..Default::default() });
    let (mut acc, creds, token) = account(&issuer(&f), "oidc-refresh-removed");
    acc.ews = Some("https://127.0.0.1:9/EWS/Exchange.asmx".into());
    f.takes_refresh(&token);
    let mut p = Pool::new(Store::memory(), creds.clone());
    p.submit(Job::Start { account: acc.clone(), password: None });
    assert!(within_20_s(|| f.refreshes() == 1), "the refresh didn't come");
    let auth = sign_in_of(&p.sign_ins, &acc.id).unwrap();

    remove(&mut p, &acc);
    assert!(creds.get(&acc).is_none(), "gone from the keychain at once");
    drop(holding);
    // The connection has its answer once the sign-in is free again.
    drop(auth.lock().unwrap());
    assert!(creds.get(&acc).is_none(), "the new token is back in the keychain");
    assert!(within_20_s(|| given_back(&f).contains(&"refresh-1".to_string())), "given back: {:?}", given_back(&f));
}

/// The same refresh made for the account's Nextcloud, which signs in with the same token.
#[test]
fn a_token_refreshed_for_nextcloud_as_its_account_goes_is_given_back_and_not_kept() {
    let lock = Arc::new(Mutex::new(()));
    let holding = held(&lock);
    let f = start(Knobs { revocation: true, refresh_held: Some(lock.clone()), ..Default::default() });
    let (mut acc, creds, token) = account(&issuer(&f), "oidc-refresh-nextcloud");
    acc.nextcloud = Some("https://cloud.example.org".into());
    f.takes_refresh(&token);
    let mut p = Pool::new(Store::memory(), creds.clone());
    p.hold_sign_in(&acc.id, Auth::held(&token, None));
    let tokens = p.nextcloud_jobs.tokens.clone();
    tokens.set_current(&acc);
    let asked = std::thread::spawn({
        let acc = acc.clone();
        move || crate::worker::meetings::token_for(&acc, &tokens).is_some()
    });
    assert!(within_20_s(|| f.refreshes() == 1), "the refresh didn't come");

    remove(&mut p, &acc);
    drop(holding);
    assert!(!asked.join().unwrap(), "no token for an account that is gone");
    assert!(creds.get(&acc).is_none(), "the new token is back in the keychain");
    assert!(within_20_s(|| given_back(&f).contains(&"refresh-1".to_string())), "given back: {:?}", given_back(&f));
}

/// A Microsoft Graph account's token refreshed as it goes: no issuer to give it back to, and the
/// keychain keeps nothing. The same when the account is moved to another (its Outbox handed over).
#[test]
fn a_graph_token_refreshed_as_its_account_goes_is_not_kept() {
    for (id, moved) in [("graph-refresh-removed", false), ("graph-refresh-moved", true)] {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut provider = crate::oauth::tests::local(&format!("http://127.0.0.1:{}/token", l.local_addr().unwrap().port()));
        provider.id = id.into();
        crate::oauth::TEST_PROVIDERS.lock().unwrap().push(provider);
        let ((came, wait_came), (answer, wait_answer)) = (mpsc::channel(), mpsc::channel::<()>());
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let (mut line, mut len) = (String::new(), 0usize);
            while reader.read_line(&mut line).unwrap_or(0) > 0 && line != "\r\n" {
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap();
                }
                line.clear();
            }
            reader.read_exact(&mut vec![0u8; len]).unwrap();
            came.send(()).unwrap();
            let _ = wait_answer.recv();
            let body = r#"{"access_token":"a2","refresh_token":"r2","expires_in":3600}"#;
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len());
        });
        let acc = AccountConfig {
            id: id.into(),
            email: "ana@studio.example".into(),
            oauth: Some(id.into()),
            graph: Some("http://127.0.0.1:9/v1.0".into()),
            ..Default::default()
        };
        let creds = Arc::new(MemoryCredentials::default());
        creds.set(&acc, "r1").unwrap();
        let mut p = Pool::new(Store::memory(), creds.clone());
        p.submit(Job::Start { account: acc.clone(), password: None });
        wait_came.recv_timeout(Duration::from_secs(20)).expect("the refresh didn't come");
        let auth = sign_in_of(&p.sign_ins, &acc.id).unwrap();

        if moved {
            p.submit(Job::HandOverOutbox { from: acc.id.clone(), to: "a2".into() });
        } else {
            remove(&mut p, &acc);
        }
        answer.send(()).unwrap();
        drop(auth.lock().unwrap());
        assert!(creds.get(&acc).is_none(), "{id}: the new token is back in the keychain");
    }
}

/// A keychain that keeps what it has and takes nothing new.
struct ReadOnly(Arc<MemoryCredentials>);

impl Credentials for ReadOnly {
    fn get(&self, a: &AccountConfig) -> Option<Zeroizing<String>> {
        self.0.get(a)
    }
    fn set(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Err("locked".into())
    }
    fn delete(&self, a: &AccountConfig) {
        self.0.delete(a);
    }
    fn get_smtp(&self, a: &AccountConfig) -> Option<Zeroizing<String>> {
        self.0.get_smtp(a)
    }
    fn set_smtp(&self, _: &AccountConfig, _: &str) -> std::result::Result<(), String> {
        Err("locked".into())
    }
    fn delete_smtp(&self, a: &AccountConfig) {
        self.0.delete_smtp(a);
    }
}

/// The keychain wouldn't take the new refresh token: the running sign-in holds it, and the
/// keychain the one before, which the issuer no longer takes. Both go back, the live one first.
#[test]
fn a_token_the_keychain_wouldnt_take_is_given_back_too() {
    let f = start(Knobs { revocation: true, ..Default::default() });
    let (acc, creds, token) = account(&issuer(&f), "oidc-refresh-unsaved");
    let mut p = Pool::new(Store::memory(), Arc::new(ReadOnly(creds.clone())));
    p.hold_sign_in(&acc.id, Auth::held("the-newer-token", None));
    remove(&mut p, &acc);
    assert!(within_20_s(|| given_back(&f).len() == 2), "given back: {:?}", given_back(&f));
    assert_eq!(given_back(&f), ["the-newer-token".to_string(), token]);
    assert!(creds.get(&acc).is_none());
}

/// Quatrelle closed just after the account was removed: the token still goes back, as it is
/// already gone from here, for a while at most.
#[test]
fn closing_waits_a_little_for_a_token_going_back() {
    let f = start(Knobs { revocation: true, revoke_after: Duration::from_millis(400), ..Default::default() });
    let (acc, creds, token) = account(&issuer(&f), "oidc-revoke-closing");
    let mut p = Pool::new(Store::memory(), creds);
    remove(&mut p, &acc);
    drop(p);
    assert_eq!(given_back(&f), [token]);
}
