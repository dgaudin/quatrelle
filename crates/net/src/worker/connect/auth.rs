// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 the ArtCraft Team and the MailCraft contributors
// Copyright (c) 2026 Didier Gaudin
//! What an account signs in with: its password or refresh token, kept sealed, and its access tokens.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use quatrelle_model::{AccountConfig, Event};
use quatrelle_shield::{Sealed, Zeroizing};

use crate::oauth::Tokens;
use crate::oauth::oidc::revoke::TokenKind;
use crate::worker::pool::{Asked, give_back};
use crate::worker::{Credentials, Sink};
use crate::{NetError, Result};

/// What an account signs in with, shared by its connections: the password or refresh token
/// (sealed in memory), and the current access token (refreshed by one, used by both).
pub(crate) struct Auth {
    pub(in crate::worker) secret: Sealed,
    pub(in crate::worker) access: Option<Tokens>,
    /// An OpenID Connect account's issuer discovery, read once per background connection and
    /// kept in memory only (nothing is written): the provider is rebuilt from it for each
    /// refresh.
    pub(in crate::worker) discovery: Option<crate::oauth::oidc::Discovery>,
    /// The last refresh had to go without Microsoft To Do's permission (its organisation won't
    /// give it): keep asking without it until the next sign-in, so the account's mail goes on.
    pub(in crate::worker) without_tasks: bool,
    /// Whether the account is no more ([`Asked::is_over`]), once the pool holds this sign-in.
    /// Read without this sign-in's own lock, which a refresh keeps while the provider answers.
    pub(in crate::worker) account: Option<Arc<Mutex<Asked>>>,
}

/// Why a refresh gives nothing: said to a connection that is ending.
const ACCOUNT_GONE: &str = "the account is no longer here";

impl Auth {
    pub(crate) fn shared(secret: Zeroizing<String>) -> Arc<Mutex<Auth>> {
        Arc::new(Mutex::new(Auth { secret: Sealed::new(secret.as_bytes()), access: None, discovery: None, without_tasks: false, account: None }))
    }

    /// A sign-in by the browser that gave an access token and no refresh token (a provider that
    /// won't give a lasting one): it serves until the token runs out, then the sign-in is asked
    /// again.
    pub(crate) fn access_only(tokens: Tokens) -> Arc<Mutex<Auth>> {
        Arc::new(Mutex::new(Auth { secret: Sealed::default(), access: Some(tokens), discovery: None, without_tasks: false, account: None }))
    }

    /// Whether this is an [`access_only`](Self::access_only) sign-in whose token still runs.
    pub(crate) fn access_only_live(&self) -> bool {
        self.secret.is_empty() && self.access.as_ref().is_some_and(|t| t.expires_at > crate::oauth::now_unix())
    }

    /// A sign-in holding this refresh token and this access token already (one that ran out
    /// overnight), for tests.
    #[cfg(test)]
    pub(crate) fn held(secret: &str, access: Option<Tokens>) -> Arc<Mutex<Auth>> {
        Arc::new(Mutex::new(Auth { secret: Sealed::new(secret.as_bytes()), access, discovery: None, without_tasks: false, account: None }))
    }

    /// The password or refresh token in clear, in a copy wiped when dropped. An error if it can't
    /// be read: never an empty one.
    pub(in crate::worker) fn secret_copy(&self) -> Result<Zeroizing<String>> {
        crate::oauth::unsealed(&self.secret)
    }
}

impl Auth {
    /// What to sign in with for `acc`: its password, or for an OAuth account the held access
    /// token while it runs out later than `margin` from now, otherwise one refreshed from the
    /// stored refresh token (the newest refresh token goes to `creds`). The account's
    /// connections and the pool read the token through here. An account removed while the
    /// provider was answering gets nothing: the new refresh token stays nowhere, and goes back to
    /// an OpenID Connect issuer.
    pub(crate) fn access_within(
        &mut self,
        acc: &AccountConfig,
        creds: Option<&Arc<dyn Credentials>>,
        sink: &Sink,
        margin: Duration,
    ) -> Result<Zeroizing<String>> {
        let Some(id) = acc.oauth.clone() else { return self.secret_copy() };
        if let Some(t) = &self.access
            && crate::oauth::now_unix().saturating_add(i64::try_from(margin.as_secs()).unwrap_or(i64::MAX)) < t.expires_at
        {
            return crate::oauth::unsealed(&t.access);
        }
        // Nothing new is asked for an account that is gone.
        if self.over() {
            return Err(NetError::Closed(ACCOUNT_GONE.into()));
        }
        let given = self.refreshed(acc, &id, creds, sink);
        if !self.over() {
            return given;
        }
        // Gone while the provider was answering: the removal read the token from before, or waited
        // for nothing. The newest is taken back out of the keychain, unless what's there is
        // another's by now (an account added since under the same id), and given back.
        if !self.secret.is_empty()
            && let Ok(token) = self.secret_copy()
        {
            if let Some(c) = creds
                && c.get(acc).is_some_and(|kept| *kept == *token)
            {
                c.delete(acc);
            }
            give_back(acc, vec![(token, TokenKind::Refresh)]);
        }
        (self.secret, self.access) = (Sealed::default(), None);
        Err(NetError::Closed(ACCOUNT_GONE.into()))
    }

    /// Whether the account this signs in is no more.
    fn over(&self) -> bool {
        self.account.as_ref().is_some_and(|a| Asked::is_over(a))
    }

    /// An access token refreshed from the refresh token held, the newest kept.
    fn refreshed(&mut self, acc: &AccountConfig, id: &str, creds: Option<&Arc<dyn Credentials>>, sink: &Sink) -> Result<Zeroizing<String>> {
        // Nothing to refresh with (a sign-in that gave no refresh token, run out): the provider
        // isn't asked with an empty one.
        if self.secret.is_empty() {
            return Err(NetError::Auth("the sign-in has run out: sign in again".into()));
        }
        // An OpenID Connect account's provider comes from its issuer's discovery, read once per
        // background connection and kept in memory only.
        let p = if id == "oidc" {
            let (issuer, client_id) =
                acc.oidc().ok_or_else(|| NetError::Auth("the account's OpenID Connect issuer or client ID isn't set or doesn't check".into()))?;
            if self.discovery.is_none() {
                self.discovery = Some(crate::oauth::oidc::discover(issuer)?);
            }
            let Some(d) = &self.discovery else { return Err(NetError::Protocol("no discovery held".into())) };
            crate::oauth::oidc::oidc_provider(d, client_id, true)
        } else {
            crate::oauth::provider_for_account(acc)
                .ok_or_else(|| NetError::Auth(format!("signing in with {id} isn't set up in this copy of Quatrelle")))?
        };
        // The last refresh had to go without Microsoft To Do's permission: keep asking
        // without it (until the next sign-in), so the account's mail doesn't stop on a
        // permission its organisation won't give.
        let p = if self.without_tasks { crate::oauth::without_to_do(&p).unwrap_or(p) } else { p };
        let (t, fell_back) = crate::oauth::refresh_with_note(&p, &self.secret_copy()?);
        let t = t?;
        if fell_back {
            self.without_tasks = true;
        }
        // A refresh answer that carries an ID token is re-checked without a nonce: an address
        // other than the account's means the sign-in changed hands — sign in again.
        if id == "oidc"
            && let Some(id_token) = &t.id_token
            && let Some((issuer, client_id)) = acc.oidc()
        {
            id_token
                .open_str(|id_token| {
                    crate::oauth::oidc::id_token_checked(id_token, issuer, client_id, None, acc.email.trim(), crate::oauth::now_unix())
                })
                .ok_or_else(|| NetError::Auth("the ID token isn't a readable JWT".into()))??;
        }
        // Some providers hand out a new refresh token each time: keep the newest.
        // (Read before anything is kept: one that can't be opened stops here, and the keychain
        // keeps the token it has.)
        let newest = t.refresh.as_ref().map(crate::oauth::unsealed).transpose()?;
        if let Some(r) = newest.filter(|r| !self.secret.open_str(|s| s == r.as_str()).unwrap_or(false)) {
            self.secret = Sealed::new(r.as_bytes());
            // (Not for an account that is gone; one that goes as it's kept has it taken out after.)
            if !self.over()
                && let Some(c) = creds
                && let Err(e) = c.set(acc, &r)
            {
                log::warn!("{}: the new sign-in couldn't be saved in the keychain: {e}", acc.id);
                sink.emit(Event::Notice { account: acc.id.clone(), message: format!("the new sign-in couldn't be saved in the keychain: {e}") });
            }
        }
        let access = crate::oauth::unsealed(&t.access)?;
        self.access = Some(t);
        Ok(access)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::Credentials;

    #[test]
    fn auth_keeps_its_secret_sealed() {
        let auth = Auth::held("pw-example", None);
        let auth = auth.lock().unwrap();
        assert_eq!(auth.secret.open_str(str::to_owned).as_deref(), Some("pw-example"));
        assert!(!format!("{:?}", auth.secret).contains("pw-example"));
        assert_eq!(auth.secret_copy().unwrap().as_str(), "pw-example");
    }

    /// A keychain that counts what is written to it.
    #[derive(Default)]
    struct Counting(std::sync::atomic::AtomicUsize, crate::worker::MemoryCredentials);

    impl Credentials for Counting {
        fn get(&self, a: &AccountConfig) -> Option<Zeroizing<String>> {
            self.1.get(a)
        }
        fn set(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.1.set(a, p)
        }
        fn delete(&self, a: &AccountConfig) {
            self.1.delete(a);
        }
        fn get_smtp(&self, a: &AccountConfig) -> Option<Zeroizing<String>> {
            self.1.get_smtp(a)
        }
        fn set_smtp(&self, a: &AccountConfig, p: &str) -> std::result::Result<(), String> {
            self.1.set_smtp(a, p)
        }
        fn delete_smtp(&self, a: &AccountConfig) {
            self.1.delete_smtp(a);
        }
    }

    fn sink() -> Sink {
        Sink { tx: std::sync::mpsc::channel().0, wake: Arc::default(), stored: Arc::default() }
    }

    fn unreadable(auth: &Arc<Mutex<Auth>>) -> bool {
        auth.lock().unwrap().secret.open_str(str::to_owned).is_none()
    }

    /// A secret that can't be read fails the sign-in: never an empty password to the server,
    /// never an empty refresh token to the provider, and nothing written to the keychain.
    #[test]
    fn a_secret_that_cant_be_read_is_never_used_as_an_empty_one() {
        let creds = Arc::new(Counting::default());
        let kept: Arc<dyn Credentials> = creds.clone();
        // A password account.
        let auth = Arc::new(Mutex::new(Auth { secret: Sealed::damaged(12), access: None, discovery: None, without_tasks: false, account: None }));
        assert!(unreadable(&auth));
        let acc = AccountConfig { id: "z22".into(), email: "me@studio.example".into(), ..Default::default() };
        let r = auth.lock().unwrap().access_within(&acc, Some(&kept), &sink(), Duration::ZERO);
        assert!(matches!(r, Err(NetError::No(_))), "{r:?}");
        assert!(auth.lock().unwrap().secret_copy().is_err());
        // An account that signs in in the browser: its refresh token isn't sent.
        let acc = AccountConfig { oauth: Some("microsoft".into()), oauth_client_id: Some("00000000-0000-0000-0000-000000000001".into()), ..acc };
        let r = auth.lock().unwrap().access_within(&acc, Some(&kept), &sink(), Duration::ZERO);
        assert!(matches!(r, Err(NetError::No(_))), "{r:?}");
        // An access token held, that can't be read: no empty token goes out either.
        let access = Tokens {
            access: Sealed::damaged(12),
            refresh: None,
            expires_at: crate::oauth::now_unix() + 3600,
            granted: String::new(),
            user: None,
            tenant: None,
            id_token: None,
            said: Default::default(),
        };
        let held = Auth::held("r1", Some(access));
        let r = held.lock().unwrap().access_within(&acc, Some(&kept), &sink(), Duration::ZERO);
        assert!(matches!(r, Err(NetError::No(_))), "{r:?}");
        assert_eq!(held.lock().unwrap().secret_copy().unwrap().as_str(), "r1", "the refresh token is kept");
        assert_eq!(creds.0.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing was written to the keychain");
    }
}
