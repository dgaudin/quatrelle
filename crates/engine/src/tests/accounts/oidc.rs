// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! OpenID Connect accounts: added through the organisation's own sign-in page (issuer + client
//! ID, no password), kept as they are whatever the address's domain says, and asked to sign in
//! again when the page or the client ID changes.

use super::*;

mod finding;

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

/// An OIDC account keeps its provider after `account.update` and after a reload from the accounts
/// file, and `account.signIn` sends it to its own page (a `Job::SignIn`), never switches it to
/// Microsoft: `microsoft_password_account` is false for any account with `oauth` set.
#[test]
fn an_oidc_account_keeps_its_provider_whatever_its_domain() {
    let mut s = session("oidc-keeps");
    let id = s.run("account.add", &oidc_params("ana@example.org")).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    s.run("account.update", &json!({"account": id, "name": "Ana"})).unwrap();
    let c = s.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (Some("oidc"), Some((ISSUER, "quatrelle"))));
    assert!(!quatrelle_model::microsoft_password_account(&c), "an account with oauth set is no password account");
    // Signing in again goes to its own page, not to Microsoft.
    s.run("account.signIn", &json!({"account": id})).unwrap();
    assert!(matches!(s.take_jobs().as_slice(), [Job::SignIn { account }] if account.id == id && account.oauth.as_deref() == Some("oidc")));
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

/// The review's probe, reproduced: a password EWS account updated with the pair becomes OIDC
/// (`oauth == Some("oidc")`, `oidc()` live) — never `oauth == None` with a forgotten password —
/// and the jobs forget the kept sign-in and start again without one. And back: both fields null
/// returns the account to its password, pair cleared, same jobs, asked for a password.
#[test]
fn an_ews_account_switches_from_password_to_oidc_and_back() {
    let mut s = session("oidc-switch");
    let id = s.run("account.add", &json!({"email": "ana@example.org", "ews": "mail.example.org", "password": "pw"})).unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(matches!(s.take_jobs().as_slice(), [Job::Start { password: Some(_), .. }]), "started with its password");
    // Password -> OIDC: the pair sets the mode.
    s.run("account.update", &json!({"account": id, "oidcIssuer": format!(" {ISSUER}/ "), "oidcClientId": " quatrelle "})).unwrap();
    let c = s.account(&id).unwrap().config.clone();
    assert_eq!(c.oauth.as_deref(), Some("oidc"), "the pair sets the mode, not just the fields");
    assert_eq!(c.oidc(), Some((ISSUER, "quatrelle")));
    let jobs = s.take_jobs();
    let kinds: Vec<&str> = jobs
        .iter()
        .map(|j| match j {
            Job::ForgetSignIn { .. } => "forget",
            Job::Start { password, .. } => {
                if password.is_some() {
                    "start+pw"
                } else {
                    "start"
                }
            }
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["forget", "start"], "the kept password goes, then a start with none: {jobs:?}");
    // OIDC -> password: both null clears the pair and the mode.
    s.run("account.update", &json!({"account": id, "oidcIssuer": null, "oidcClientId": null})).unwrap();
    let c = s.account(&id).unwrap().config.clone();
    assert_eq!((c.oauth.as_deref(), c.oidc()), (None, None), "both null: back to the password, pair cleared");
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::ForgetSignIn { .. })), "the kept sign-in goes: {jobs:?}");
    assert!(jobs.iter().any(|j| matches!(j, Job::Start { password: None, .. })), "a start with no password: it's asked for: {jobs:?}");
    done(s);
}

/// The guards: OIDC needs an Exchange server (`ews`) and the whole pair — on add and on update;
/// removing one field of the pair alone is refused.
#[test]
fn oidc_accounts_need_ews_and_a_whole_pair() {
    let mut s = session("oidc-guards");
    // Add without ews: refused (an IMAP account has no Bearer to carry).
    let e = s.run("account.add", &json!({"email": "ana@example.org", "oidcIssuer": ISSUER, "oidcClientId": "quatrelle"})).unwrap_err().to_string();
    assert!(e.contains("ews"), "{e}");
    // Update an IMAP account to OIDC: refused.
    let id = s.run("account.add", &json!({"email": "ana@example.org", "password": "pw"})).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let e = s.run("account.update", &json!({"account": id, "oidcIssuer": ISSUER, "oidcClientId": "quatrelle"})).unwrap_err().to_string();
    assert!(e.contains("ews"), "{e}");
    // An OIDC account with one field removed: refused, the pair is left as it was.
    let oidc_id = s.run("account.add", &oidc_params("riley@example.org")).unwrap()["account"].as_str().unwrap().to_string();
    s.take_jobs();
    let e = s.run("account.update", &json!({"account": oidc_id, "oidcIssuer": null})).unwrap_err().to_string();
    assert!(e.contains("go together"), "{e}");
    assert_eq!(s.account(&oidc_id).unwrap().config.oidc(), Some((ISSUER, "quatrelle")), "unchanged after the refusal");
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

/// A client ID without an issuer is refused on add, like an issuer without a client ID: the
/// pair is both or neither.
#[test]
fn a_client_id_without_an_issuer_is_refused_on_add() {
    let mut s = session("oidc-client-alone");
    let e = s
        .run("account.add", &json!({"email": "ana@example.org", "ews": "mail.example.org", "password": "pw", "oidcClientId": "quatrelle"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("oidcIssuer"), "{e}");
    assert!(s.accounts.iter().all(|a| a.config.email != "ana@example.org"), "not added");
    done(s);
}

/// Two nulls on `account.update` switch an OIDC account back to its password, but leave any
/// other provider alone: a script sending the two fields to a Microsoft or Google account
/// must not turn it into a password account that can no longer sign in.
#[test]
fn nulls_only_clear_an_oidc_mode_not_any_other_provider() {
    let mut s = session("oidc-nulls-keep-other-providers");
    s.oauth_available = vec!["microsoft".into(), "google".into()];
    for provider in ["microsoft", "google"] {
        let id = s
            .run("account.add", &json!({"email": format!("ana@{provider}.example.org"), "oauth": provider, "imapHost": "imap.example.org", "smtpHost": "smtp.example.org", "password": "pw"}))
            .unwrap()["account"]
            .as_str()
            .unwrap()
            .to_string();
        s.take_jobs();
        assert_eq!(s.account(&id).unwrap().config.oauth.as_deref(), Some(provider));
        s.run("account.update", &json!({"account": id, "oidcIssuer": null, "oidcClientId": null, "name": "Ana"})).unwrap();
        let c = s.account(&id).unwrap().config.clone();
        assert_eq!(c.oauth.as_deref(), Some(provider), "{provider} kept through nulls: {c:?}");
        assert_eq!(c.oidc(), None, "no OIDC pair either way");
    }
    done(s);
}

/// Removing an account with a sign-in (OpenID Connect, or Google's or Microsoft's) hands its
/// sign-in to the network side to give back before the account's own removal, which wipes the
/// token from the keychain; the account is gone from here at once, never waiting for the issuer.
/// An account with a password has nothing to give back.
#[test]
fn removing_an_account_gives_its_sign_in_back_first() {
    let mut s = session("oidc-remove-revokes");
    s.oauth_available = vec!["microsoft".into()];
    let id = s.run("account.add", &oidc_params("ana@example.org")).unwrap()["account"].as_str().unwrap().to_string();
    let ms = s
        .run(
            "account.add",
            &json!({"email": "zoe@example.com", "oauth": "microsoft", "imapHost": "imap.example.com", "smtpHost": "smtp.example.com"}),
        )
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    let pw = s
        .run("account.add", &json!({"email": "max@example.net", "imapHost": "imap.example.net", "smtpHost": "smtp.example.net", "password": "pw"}))
        .unwrap()["account"]
        .as_str()
        .unwrap()
        .to_string();
    s.take_jobs();
    for signed in [&id, &ms] {
        s.run("account.remove", &json!({"account": signed})).unwrap();
        assert!(s.account(signed).is_none(), "gone at once");
        let jobs = s.take_jobs();
        let at = |f: &dyn Fn(&Job) -> bool| jobs.iter().position(f);
        let revoke = at(&|j| matches!(j, Job::RevokeSignIn { account } if account.id == *signed && account.oauth.is_some()));
        let remove = at(&|j| matches!(j, Job::Remove { account } if account == signed));
        assert!(revoke.is_some() && remove.is_some() && revoke < remove, "given back, then removed: {jobs:?}");
        assert_eq!(jobs.iter().filter(|j| matches!(j, Job::RevokeSignIn { .. })).count(), 1, "{jobs:?}");
    }
    s.run("account.remove", &json!({"account": pw})).unwrap();
    let jobs = s.take_jobs();
    assert!(jobs.iter().any(|j| matches!(j, Job::Remove { account } if *account == pw)), "{jobs:?}");
    assert!(!jobs.iter().any(|j| matches!(j, Job::RevokeSignIn { .. })), "a password has no sign-in to give back: {jobs:?}");
    done(s);
}
