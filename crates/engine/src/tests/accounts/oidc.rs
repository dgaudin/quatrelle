// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! OpenID Connect accounts: added through the organisation's own sign-in page (issuer + client
//! ID, no password), kept as they are whatever the address's domain says, and asked to sign in
//! again when the page or the client ID changes.

use super::*;

fn session(name: &str) -> Session {
    Session::open(Some(temp(name)), quatrelle_model::dates::Clock::new(NOW, 0))
}

const ISSUER: &str = "https://auth.example.org/realms/mail";

fn oidc_params(email: &str) -> Value {
    json!({"email": email, "ews": "mail.example.org", "oidcIssuer": format!(" {ISSUER}/ "), "oidcClientId": " quatrelle "})
}

/// An OIDC account is added with no password: its issuer and client ID are checked and kept, the
/// provider is `oidc`, and what starts it is a browser sign-in, not a worker with a password.
#[test]
fn an_oidc_account_is_added_through_its_own_sign_in_page() {
    let mut s = session("oidc-add");
    let id = s.run("account.add", &oidc_params("ana@example.org")).unwrap()["account"].as_str().unwrap().to_string();
    let a = s.account(&id).unwrap();
    assert_eq!(a.config.oauth.as_deref(), Some("oidc"));
    assert_eq!(a.config.oidc(), Some((ISSUER, "quatrelle")), "one trailing slash gone, fields trimmed");
    assert_eq!(a.config.ews.as_deref(), Some("https://mail.example.org/EWS/Exchange.asmx"));
    assert!(matches!(s.take_jobs().as_slice(), [Job::SignIn { account }] if account.id == id), "signed in through the browser, no password asked");
    // A junk issuer or client ID is refused, and `oauth: oidc` alone has nothing to sign in with.
    for bad in [
        json!({"email": "ana@example.org", "ews": true, "oidcIssuer": "http://auth.example.org", "oidcClientId": "quatrelle"}),
        json!({"email": "ana@example.org", "ews": true, "oidcIssuer": ISSUER, "oidcClientId": "not a client id"}),
        json!({"email": "ana@example.org", "ews": true, "oidcIssuer": ISSUER}),
        json!({"email": "ana@example.org", "ews": true, "oauth": "oidc"}),
        json!({"email": "ana@example.org", "ews": true, "oidcIssuer": 42, "oidcClientId": "quatrelle"}),
    ] {
        let e = s.run("account.add", &bad).unwrap_err().to_string();
        assert!(e.contains("oidc") || e.contains("issuer") || e.contains("client"), "{bad} → {e}");
    }
    done(s);
}

/// An OIDC account keeps its provider whatever its address's domain (an outlook.com address
/// stays `oidc`, never reset to `microsoft`): after `account.update`, and read back from the file.
#[test]
fn an_oidc_account_keeps_its_provider_whatever_its_domain() {
    let mut s = session("oidc-keeps");
    let id = s.run("account.add", &oidc_params("ana@outlook.com")).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    s.run("account.update", &json!({"account": id, "name": "Ana"})).unwrap();
    let c = s.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (Some("oidc"), Some((ISSUER, "quatrelle"))));
    // Read back from the accounts file.
    let root = s.store.as_ref().unwrap().root().to_path_buf();
    let s2 = Session::open(Some(Store::open(&root).unwrap()), quatrelle_model::dates::Clock::new(NOW, 0));
    let c2 = s2.account(&id).unwrap().config.clone();
    assert_eq!((c2.oauth.as_deref(), c2.oidc()), (Some("oidc"), Some((ISSUER, "quatrelle"))), "not reset to microsoft on reload");
    done(s);
    done(s2);
}

/// Changing the issuer or the client ID forgets the sign-in kept for the old one and starts the
/// account again without one (asked for anew); the new pair is what's kept.
#[test]
fn changing_the_issuer_forgets_the_kept_sign_in_and_asks_again() {
    let mut s = session("oidc-change");
    let id = s.run("account.add", &oidc_params("ana@example.org")).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    s.run("account.update", &json!({"account": id, "oidcIssuer": "https://login.example.com/realms/other", "oidcClientId": "quatrelle"})).unwrap();
    let jobs = s.take_jobs();
    let mut order = jobs.iter().filter_map(|j| match j {
        Job::ForgetSignIn { account } => Some(("forget", account.id.clone())),
        Job::Start { account, password } => Some(("start", format!("{}:{}", account.id, password.is_some()))),
        _ => None,
    });
    assert_eq!(order.next(), Some(("forget", id.clone())), "the kept sign-in goes first: {jobs:?}");
    assert_eq!(order.next(), Some(("start", format!("{id}:false"))), "then a start with no password: it's asked for: {jobs:?}");
    assert_eq!(s.account(&id).unwrap().config.oidc(), Some(("https://login.example.com/realms/other", "quatrelle")));
    // Unchanged: nothing forgotten.
    s.run("account.update", &json!({"account": id, "name": "Ana"})).unwrap();
    assert!(!s.take_jobs().iter().any(|j| matches!(j, Job::ForgetSignIn { .. })), "the same issuer keeps the sign-in");
    // Cleared: forgotten too, and the account no longer has a checked pair.
    s.run("account.update", &json!({"account": id, "oidcIssuer": null, "oidcClientId": null})).unwrap();
    assert!(s.take_jobs().iter().any(|j| matches!(j, Job::ForgetSignIn { .. })));
    assert_eq!(s.account(&id).unwrap().config.oidc(), None);
    done(s);
}

/// `account.check` on an OIDC account carries the pair to the network layer, which runs the
/// discovery and the browser sign-in itself: the command only queues the check.
#[test]
fn account_check_carries_the_oidc_pair() {
    let mut s = session("oidc-check");
    let check = s.run("account.check", &oidc_params("ana@example.org")).unwrap()["check"].as_u64().unwrap();
    let jobs = s.take_jobs();
    let Some(Job::CheckAccount { check: c, account, password, .. }) = jobs.iter().find(|j| matches!(j, Job::CheckAccount { .. })) else {
        panic!("{jobs:?}")
    };
    assert_eq!(*c, check);
    assert_eq!((account.oauth.as_deref(), account.oidc()), (Some("oidc"), Some((ISSUER, "quatrelle"))));
    assert!(password.is_none(), "no password with an OIDC account");
    done(s);
}
