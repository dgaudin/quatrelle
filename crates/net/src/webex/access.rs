// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The sign-in the meetings and the chat share: one access token for every thread that asks Webex,
//! renewed once, whichever finds it refused. Webex may give a new refresh token with each renewal, the
//! one before no longer working: two clients renewing each on its own would sign each other out
//! without end.
//!
//! The client secret and the refresh token stay in the keychain, under [`keyring`] (a new refresh
//! token it refuses waits in memory, as the old one no longer works). The access token lives in
//! memory alone, sealed. None of them is ever logged.
//!
//! The chat's threads work for one person: what they kept of theirs, and what waits to be sent, never
//! goes with the token of someone who signed in since ([`Shared::of`]).
//!
//! The lock is held for a renewal and for nothing else that waits: a request is made without it, with a
//! copy of the token. Signing in and out take it too, so that a renewal under way never puts back what
//! they replaced.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use quatrelle_model::WebexError;
use quatrelle_model::pim::webex::MAX_RETRY_AFTER;
use quatrelle_shield::{Sealed, Zeroizing};

use super::{REFRESH_KEY, SECRET_KEY, SignIn, TOKEN_URL, keyring, provider};
use crate::NetError;
use crate::oauth::{self, Tokens};
use crate::worker::Credentials;

/// The sign-in, as its threads hold it.
pub type SharedAccess = Arc<Mutex<Access>>;

/// The sign-in's tokens. See the module's notes.
pub struct Access {
    pub(crate) token_url: String,
    client_id: String,
    creds: Arc<dyn Credentials>,
    /// The access token, and the keychain's refresh token it goes with.
    pub(super) held: Option<(Tokens, Sealed)>,
    /// A new refresh token the keychain refused, and the value there that it replaces.
    pub(super) unsaved: Option<(Sealed, Sealed)>,
    /// How many tokens were held before this one: which one a request went with.
    renewals: u64,
    /// Whose sign-in it is, by their id: none while nothing said it since Quatrelle started, empty from
    /// a new sign-in until Webex says who it is.
    owner: Option<String>,
    /// When Webex may be asked again, in Unix seconds, once it said to wait (0: it didn't).
    paused_until: i64,
}

/// `access`, for as long as it is looked at or renewed. A thread that panicked with it left it whole:
/// every change to it is made at once.
pub(crate) fn locked(access: &SharedAccess) -> MutexGuard<'_, Access> {
    access.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Access {
    /// The sign-in kept in `creds`, for the integration `client_id`.
    pub fn shared(client_id: &str, creds: Arc<dyn Credentials>) -> SharedAccess {
        Arc::new(Mutex::new(Access {
            token_url: TOKEN_URL.into(),
            client_id: client_id.into(),
            creds,
            held: None,
            unsaved: None,
            renewals: 0,
            owner: None,
            paused_until: 0,
        }))
    }

    /// What is asked next is for the integration `client_id`: a token is an integration's, so another
    /// one's is dropped.
    pub(crate) fn integration(&mut self, client_id: &str) {
        if self.client_id != client_id {
            self.client_id = client_id.into();
            self.held = None;
        }
    }

    /// Someone signed in: `refresh` is kept in place of the one before. Nobody's until
    /// [`Access::owned_by`] says whose.
    pub(crate) fn signed_in(&mut self, refresh: &str) -> Result<(), String> {
        self.creds.set_secret(&keyring(), REFRESH_KEY, refresh)?;
        (self.held, self.unsaved, self.owner) = (None, None, Some(String::new()));
        Ok(())
    }

    /// Webex says that the sign-in is the person's of this id.
    pub(crate) fn owned_by(&mut self, id: &str) {
        self.owner = Some(id.to_string());
    }

    /// Signed out: the refresh token is forgotten, and the access token.
    pub(crate) fn sign_out(&mut self) {
        self.creds.delete_secret(&keyring(), REFRESH_KEY);
        (self.held, self.unsaved, self.owner) = (None, None, Some(String::new()));
    }

    /// Webex says to ask nothing for `seconds` from `now` (Unix seconds), as far as it is believed: what
    /// the chat's threads each look at before a request. A shorter wait leaves a longer one.
    pub(crate) fn pause(&mut self, seconds: u64, now: i64) {
        let until = now.saturating_add(i64::try_from(seconds.min(MAX_RETRY_AFTER)).unwrap_or(0));
        self.paused_until = self.paused_until.max(until);
    }

    /// How many seconds are left to wait at `now`; none: ask. Never longer than Webex is believed,
    /// though this computer's clock was put back.
    pub(crate) fn paused(&self, now: i64) -> Option<u64> {
        let left = u64::try_from(self.paused_until.saturating_sub(now)).ok().filter(|left| *left > 0)?;
        Some(left.min(MAX_RETRY_AFTER))
    }

    /// The `Authorization` header's value, and which token it is: the one held, while it hasn't run
    /// out and the keychain's refresh token is still the one it goes with (else the person signed
    /// out, or in as someone else), or a fresh one.
    fn bearer(&mut self) -> Result<(Zeroizing<String>, u64), WebexError> {
        let keyring = keyring();
        let kept = self.creds.get_secret(&keyring, REFRESH_KEY);
        // A token the keychain refused stands in for the value it replaces and no other: if
        // that has gone, the person signed out or in again, and that wins.
        self.unsaved.take_if(|(_, replaces)| !kept.as_ref().is_some_and(|k| is(replaces, k)));
        let kept = kept.ok_or(WebexError::SignIn)?;
        let secret = self.creds.get_secret(&keyring, SECRET_KEY).ok_or(WebexError::SignIn)?;
        if let Some((t, from)) = &self.held
            && is(from, &kept)
            && !t.expired()
        {
            return Ok((t.bearer().map_err(failed)?, self.renewals));
        }
        let refresh = self.unsaved.as_ref().map_or_else(|| Ok(kept.clone()), |(new, _)| oauth::unsealed(new)).map_err(failed)?;
        let mut p = provider(&self.client_id, &secret).ok_or(WebexError::SignIn)?;
        p.token_url.clone_from(&self.token_url);
        let t = oauth::refresh(&p, &refresh).map_err(|e| if matches!(e, NetError::Auth(_)) { WebexError::SignIn } else { failed(e) })?;
        // A refresh may hand out a new refresh token, which replaces the old one for good. If
        // the keychain refuses it, it waits here for the next refresh, which offers it again.
        let newest = t.refresh.as_ref().map(oauth::unsealed).transpose().map_err(failed)?.filter(|r| !r.is_empty()).unwrap_or(refresh);
        self.unsaved = None;
        let mut from = kept;
        if *newest != *from {
            match self.creds.set_secret(&keyring, REFRESH_KEY, &newest) {
                Ok(()) => from = newest,
                Err(e) => {
                    log::warn!("the new Webex sign-in couldn't be saved in the keychain: {e}");
                    self.unsaved = Some((Sealed::new(newest.as_bytes()), Sealed::new(from.as_bytes())));
                }
            }
        }
        let bearer = t.bearer().map_err(failed)?;
        self.held = Some((t, Sealed::new(from.as_bytes())));
        self.renewals = self.renewals.wrapping_add(1);
        Ok((bearer, self.renewals))
    }

    /// The token numbered `which` was refused: dropped, unless another thread renewed it since.
    fn refused(&mut self, which: u64) {
        if self.renewals == which {
            self.held = None;
        }
    }
}

/// One thread's hold on the sign-in: it knows which token its request went with, and whom it works for.
pub struct Shared {
    pub(super) access: SharedAccess,
    used: u64,
    person: Option<String>,
}

impl Shared {
    /// For whoever is signed in.
    pub fn new(access: SharedAccess) -> Shared {
        Shared { access, used: 0, person: None }
    }

    /// For the person of this id alone: once someone else is known to have signed in, it says to sign in
    /// again.
    pub(crate) fn of(person: &str, access: SharedAccess) -> Shared {
        Shared { access, used: 0, person: Some(person.to_string()) }
    }
}

impl SignIn for Shared {
    fn bearer(&mut self) -> Result<Zeroizing<String>, WebexError> {
        let mut access = locked(&self.access);
        if let (Some(person), Some(owner)) = (&self.person, &access.owner)
            && person != owner
        {
            return Err(WebexError::SignIn);
        }
        let (bearer, which) = access.bearer()?;
        drop(access);
        self.used = which;
        Ok(bearer)
    }

    fn refused(&mut self) {
        locked(&self.access).refused(self.used);
    }
}

/// Whether a sealed token is this text.
pub(super) fn is(sealed: &Sealed, text: &str) -> bool {
    sealed.open_str(|s| s == text).unwrap_or(false)
}

fn failed(e: NetError) -> WebexError {
    WebexError::Failed(e.to_string())
}

#[cfg(test)]
mod tests;
