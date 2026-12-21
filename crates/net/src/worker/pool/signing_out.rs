// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! An account's sign-in given back to its OpenID Connect issuer as the account is removed
//! (`Job::RevokeSignIn`, queued before `Job::Remove`): the token is read here, before the
//! keychain loses it, and sent on a thread of its own, the removal never waiting for it.

use super::*;
use crate::oauth::oidc::revoke::{Revoked, TokenKind, revoke};
use quatrelle_shield::Zeroizing;
use std::sync::PoisonError;

impl Pool {
    /// Give `account`'s sign-in back to its issuer, then take it out of the keychain (the
    /// account is being removed). Only an OpenID Connect issuer's: Google's and Microsoft's
    /// sign-ins have no revocation endpoint of their issuer's own (Microsoft publishes none,
    /// Google's is on another host), so nothing is asked of them.
    pub(super) fn revoke_sign_in(&mut self, account: AccountConfig) {
        let token = self.token_to_give_back(&account);
        self.creds.delete(&account);
        let id = account.id.clone();
        let Some((issuer, client_id)) = account.oidc().map(|(i, c)| (i.to_string(), c.to_string())) else {
            log::info!("{id}: the sign-in wasn't given back: no revocation endpoint is used for {}", account.oauth.as_deref().unwrap_or("it"));
            return;
        };
        let Some((token, kind)) = token else {
            log::info!("{id}: the sign-in wasn't given back: none was kept");
            return;
        };
        let spawned = std::thread::Builder::new().name("oidc-revoke".into()).spawn(move || match revoke(&issuer, &client_id, &token, kind) {
            Revoked::Done => log::info!("{id}: the sign-in was given back to its issuer"),
            Revoked::NotSent(why) => log::info!("{id}: the sign-in wasn't given back: {why}"),
            Revoked::Failed(why) => log::warn!("{id}: the sign-in couldn't be given back: {why}"),
        });
        if let Err(e) = spawned {
            log::warn!("{}: the sign-in couldn't be given back: {e}", account.id);
        }
    }

    /// The token to give back, in a copy wiped when dropped: the refresh token kept in the
    /// keychain, else the one the running sign-in holds, else the access token of a sign-in
    /// that gave no lasting one, while it runs.
    fn token_to_give_back(&self, account: &AccountConfig) -> Option<(Zeroizing<String>, TokenKind)> {
        if let Some(kept) = self.creds.get(account).filter(|t| !t.is_empty()) {
            return Some((kept, TokenKind::Refresh));
        }
        let held = self.sign_ins.lock().unwrap_or_else(PoisonError::into_inner).get(&account.id).cloned()?;
        let auth = held.lock().unwrap_or_else(PoisonError::into_inner);
        if !auth.secret.is_empty() {
            return auth.secret_copy().ok().map(|t| (t, TokenKind::Refresh));
        }
        if auth.access_only_live() {
            return auth.access.as_ref().and_then(|t| crate::oauth::unsealed(&t.access).ok()).map(|t| (t, TokenKind::Access));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::fake_oidc::{CLIENT, FakeOidc, Knobs, start};
    use crate::fakes::logs::{Tap, tap};
    use std::net::TcpListener;

    /// An OpenID Connect account of the fake issuer, its refresh token kept in the keychain.
    fn account(issuer: &str, id: &str) -> (AccountConfig, Arc<MemoryCredentials>, String) {
        let mut acc = AccountConfig::guess("ana@example.org");
        acc.id = id.into();
        acc.oauth = Some("oidc".into());
        acc.oidc_issuer = Some(issuer.to_string());
        acc.oidc_client_id = Some(CLIENT.into());
        assert!(acc.oidc().is_some(), "the fake's issuer checks");
        let token = format!("refresh-token-of-{id}");
        let creds = Arc::new(MemoryCredentials::default());
        creds.set(&acc, &token).unwrap();
        (acc, creds, token)
    }

    fn issuer(f: &FakeOidc) -> String {
        format!("{}/realms/demo", f.base)
    }

    /// The account removed as the engine does it: its sign-in given back, then the account gone.
    /// Both handed over at once: the removal never waits for the issuer.
    fn remove(acc: &AccountConfig, creds: &Arc<MemoryCredentials>) -> Pool {
        let mut p = Pool::new(Store::memory(), creds.clone());
        let t0 = Instant::now();
        p.submit(Job::RevokeSignIn { account: acc.clone() });
        p.submit(Job::Remove { account: acc.id.clone() });
        assert!(t0.elapsed() < Duration::from_secs(1), "the removal waited {:?}", t0.elapsed());
        p
    }

    /// The log's word on this account's sign-in, once it's said (within 20 s).
    fn said(log: &Tap, id: &str) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until && !log.lines().iter().any(|l| l.contains(id) && l.contains("given back")) {
            std::thread::sleep(Duration::from_millis(50));
        }
        log.lines()
    }

    /// The refresh token kept goes to the issuer's own revocation endpoint, once, with its hint
    /// and the client ID, and leaves the keychain.
    #[test]
    fn a_removed_account_gives_its_sign_in_back_to_its_issuer() {
        let f = start(Knobs { revocation: true, ..Default::default() });
        let id = "oidc-revoke-ok";
        let (acc, creds, token) = account(&issuer(&f), id);
        let log = tap(move |l| l.contains(id));
        let _p = remove(&acc, &creds);
        let lines = said(&log, id);
        let forms = f.revoked();
        assert_eq!(forms.len(), 1, "one revocation: {forms:?} {lines:?}");
        let field = |k: &str| forms[0].iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(field("token"), Some(token.clone()));
        assert_eq!(field("token_type_hint").as_deref(), Some("refresh_token"));
        assert_eq!(field("client_id").as_deref(), Some(CLIENT));
        assert!(creds.get(&acc).is_none(), "the keychain no longer has it");
        assert!(lines.iter().any(|l| l.contains("was given back")), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains(&token)), "{lines:?}");
    }

    /// An issuer that publishes no revocation endpoint (as Microsoft's): nothing is sent, the
    /// account goes all the same, and the log says why.
    #[test]
    fn without_a_revocation_endpoint_nothing_is_sent() {
        let f = start(Knobs::default());
        let id = "oidc-revoke-none";
        let (acc, creds, _) = account(&issuer(&f), id);
        let log = tap(move |l| l.contains(id));
        let _p = remove(&acc, &creds);
        let lines = said(&log, id);
        assert!(lines.iter().any(|l| l.contains("wasn't given back") && l.contains("no revocation endpoint")), "{lines:?}");
        assert!(f.revoked().is_empty());
        assert!(f.seen().iter().all(|l| !l.starts_with("POST")), "{:?}", f.seen());
        assert!(creds.get(&acc).is_none(), "the keychain no longer has it");
    }

    /// A revocation endpoint on another host than the issuer (as Google's): the token isn't sent
    /// there, nor anywhere.
    #[test]
    fn a_revocation_endpoint_on_another_host_is_not_sent_the_token() {
        let f = start(Knobs { revocation_host: Some("revoke.example.com".into()), ..Default::default() });
        let id = "oidc-revoke-elsewhere";
        let (acc, creds, token) = account(&issuer(&f), id);
        let log = tap(move |l| l.contains(id));
        let _p = remove(&acc, &creds);
        let lines = said(&log, id);
        assert!(lines.iter().any(|l| l.contains("wasn't given back") && l.contains("no revocation endpoint")), "{lines:?}");
        assert!(f.revoked().is_empty());
        assert!(f.seen().iter().all(|l| !l.starts_with("POST")), "{:?}", f.seen());
        assert!(!lines.iter().any(|l| l.contains(&token)), "{lines:?}");
    }

    /// An issuer failing (500, its answer saying the token back): the account is gone all the
    /// same, and the log says it failed, without the token.
    #[test]
    fn an_issuer_failing_is_logged_without_the_token() {
        let f = start(Knobs { revocation: true, revoke_status: 500, ..Default::default() });
        let id = "oidc-revoke-500";
        let (acc, creds, token) = account(&issuer(&f), id);
        let t = token.clone();
        let log = tap(move |l| l.contains(id) || l.contains(&t));
        let _p = remove(&acc, &creds);
        let lines = said(&log, id);
        assert_eq!(f.revoked().len(), 1, "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("couldn't be given back") && l.contains("500")), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains(&token)), "the token never reaches the log: {lines:?}");
        assert!(creds.get(&acc).is_none(), "the keychain no longer has it");
    }

    /// A sign-in that gave no lasting token (nothing in the keychain): its access token goes
    /// back while it runs, said to be one.
    #[test]
    fn a_sign_in_without_a_lasting_token_gives_its_access_token_back() {
        let f = start(Knobs { revocation: true, ..Default::default() });
        let id = "oidc-revoke-access";
        let (acc, _, _) = account(&issuer(&f), id);
        let creds = Arc::new(MemoryCredentials::default());
        let access = "access-token-of-oidc-revoke-access";
        let tokens = crate::oauth::Tokens {
            access: quatrelle_shield::Sealed::new(access.as_bytes()),
            refresh: None,
            expires_at: crate::oauth::now_unix() + 3600,
            granted: String::new(),
            user: None,
            tenant: None,
            id_token: None,
        };
        let log = tap(move |l| l.contains(id));
        let mut p = Pool::new(Store::memory(), creds.clone());
        p.sign_ins.lock().unwrap().insert(acc.id.clone(), Auth::access_only(tokens));
        p.submit(Job::RevokeSignIn { account: acc.clone() });
        p.submit(Job::Remove { account: acc.id.clone() });
        let lines = said(&log, id);
        let forms = f.revoked();
        assert_eq!(forms.len(), 1, "{forms:?} {lines:?}");
        let field = |k: &str| forms[0].iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(field("token").as_deref(), Some(access));
        assert_eq!(field("token_type_hint").as_deref(), Some("access_token"));
        assert_eq!(field("client_id").as_deref(), Some(CLIENT));
        assert!(!lines.iter().any(|l| l.contains(access)), "{lines:?}");
    }

    /// An issuer that takes the connection and never answers: the removal doesn't wait for it
    /// (the time is checked in `remove`).
    #[test]
    fn an_issuer_never_answering_doesnt_hold_the_removal() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for conn in l.incoming().flatten() {
                held.push(conn);
            }
        });
        let (acc, creds, _) = account(&format!("{base}/realms/demo"), "oidc-revoke-silent");
        let _p = remove(&acc, &creds);
        assert!(creds.get(&acc).is_none(), "the keychain no longer has it");
    }
}
