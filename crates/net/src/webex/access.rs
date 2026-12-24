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
//! goes with the token of someone who signed in since ([`Shared::of`]). Whose the sign-in is, Webex says
//! ([`Access::owned_by`]), and an answer says it of the sign-in it was asked with alone: each has its
//! number, and one that came late, after someone else signed in, is let go. A sign-in the keychain has
//! that wasn't put there by this Quatrelle is another too, and is asked about before it serves anyone.
//!
//! The lock is held for a renewal and for nothing else that waits: a request is made without it, with a
//! copy of the token. Signing in and out take it too, so that a renewal under way never puts back what
//! they replaced.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use quatrelle_model::WebexError;
use quatrelle_model::pim::webex::MAX_RETRY_AFTER;
use quatrelle_shield::{Sealed, Zeroizing};

use super::{REFRESH_KEY, SECRET_KEY, SignIn, TOKEN_URL, keyring, provider};
use crate::NetError;
use crate::oauth::{self, Tokens};
use crate::worker::Credentials;

/// How long the keychain is taken for unchanged while the token held is good: it may be slow, or ask to be
/// opened, and the chat asks for the token every few seconds. What signs in or out here is heard at once.
const READ_AGAIN: Duration = Duration::from_secs(30);

/// The sign-in, as its threads hold it.
pub type SharedAccess = Arc<Mutex<Access>>;

/// The sign-in's tokens. See the module's notes.
pub struct Access {
    pub(crate) token_url: String,
    client_id: String,
    pub(super) creds: Arc<dyn Credentials>,
    /// The access token.
    pub(super) held: Option<Tokens>,
    /// The keychain's refresh token, as it was last read or written here: the access token goes with it.
    pub(super) kept: Option<Sealed>,
    /// When the keychain was last read, and how long that holds: [`READ_AGAIN`], or a test's.
    read_at: Option<Instant>,
    pub(super) read_again: Duration,
    /// The keychain gave nothing the last time: signed out, or it can't be read now.
    empty: bool,
    /// A new refresh token the keychain refused, and the value there that it replaces.
    pub(super) unsaved: Option<(Sealed, Sealed)>,
    /// How many tokens were held before this one: which one a request went with.
    renewals: u64,
    /// How many sign-ins were here before this one: which one an answer was got with.
    sign_in: u64,
    owner: Owner,
    /// Webex's last answer to a renewal was a token.
    renewed: bool,
    /// When Webex may be asked again, in Unix seconds, once it said to wait (0: it didn't).
    paused_until: i64,
}

/// Whose sign-in it is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Owner {
    /// Nothing said it since Quatrelle started.
    Unasked,
    /// Someone signed in or out here: nobody's, until Webex says whose.
    Nobody,
    /// Something else put another in the keychain: Webex is to be asked whose it is.
    Replaced,
    /// The person's of this id.
    Of(String),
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
            kept: None,
            read_at: None,
            read_again: READ_AGAIN,
            empty: false,
            unsaved: None,
            renewals: 0,
            sign_in: 0,
            owner: Owner::Unasked,
            renewed: false,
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
        self.another(Owner::Nobody);
        self.kept = Some(Sealed::new(refresh.as_bytes()));
        Ok(())
    }

    /// Webex says that the sign-in numbered `which` ([`Shared::sign_in`]) is the person's of this id;
    /// `false`: another one is here since, of which that says nothing.
    #[must_use]
    pub(crate) fn owned_by(&mut self, which: u64, id: &str) -> bool {
        if self.sign_in == which {
            self.owner = Owner::Of(id.to_string());
        }
        self.sign_in == which
    }

    /// The sign-in here now is the person's of this id.
    #[cfg(test)]
    pub(crate) fn owned_now_by(&mut self, id: &str) {
        assert!(self.owned_by(self.sign_in, id));
    }

    /// The number of the sign-in Webex is to be asked about: the keychain has another than this Quatrelle put
    /// there.
    pub(crate) fn replaced(&self) -> Option<u64> {
        (self.owner == Owner::Replaced).then_some(self.sign_in)
    }

    /// Whether the keychain gave nothing when it was last read: it may be locked, and open later.
    pub(crate) fn empty(&self) -> bool {
        self.empty
    }

    /// Whether the sign-in, `person`'s, was renewed when it was last tried: its token refused all the same is
    /// Webex's trouble, not the person's to mend.
    pub(crate) fn stands(&self, person: &str) -> bool {
        self.renewed && self.serves(Some(person)).is_ok()
    }

    /// Another sign-in is here now, `owner`'s: nothing is held of the one before.
    fn another(&mut self, owner: Owner) {
        (self.held, self.kept, self.unsaved, self.owner, self.renewed) = (None, None, None, owner, false);
        self.sign_in = self.sign_in.wrapping_add(1);
    }

    /// Signed out: the refresh token is forgotten, and the access token.
    pub(crate) fn sign_out(&mut self) {
        self.creds.delete_secret(&keyring(), REFRESH_KEY);
        self.another(Owner::Nobody);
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

    /// Whether the sign-in serves `person` (none: whoever is signed in): not once it is known to be, or
    /// may be, someone else's.
    fn serves(&self, person: Option<&str>) -> Result<(), WebexError> {
        match (person, &self.owner) {
            (None, _) | (Some(_), Owner::Unasked) => Ok(()),
            (Some(person), Owner::Of(owner)) if person == owner => Ok(()),
            _ => Err(WebexError::SignIn),
        }
    }

    /// The `Authorization` header's value, for `person` ([`Access::serves`]): with the token held, while
    /// it hasn't run out and the keychain's refresh token, read now and then, is still the one it goes with
    /// (else the person signed out, or in as someone else), or a fresh one.
    fn bearer(&mut self, person: Option<&str>) -> Result<Zeroizing<String>, WebexError> {
        self.serves(person)?;
        let read_lately = self.read_at.is_some_and(|at| at.elapsed() < self.read_again);
        if let Some(t) = self.held.as_ref().filter(|t| read_lately && !t.expired()) {
            return t.bearer().map_err(failed);
        }
        let keyring = keyring();
        let kept = self.creds.get_secret(&keyring, REFRESH_KEY);
        // A token the keychain refused stands in for the value it replaces and no other: if
        // that has gone, the person signed out or in again, and that wins.
        self.unsaved.take_if(|(_, replaces)| !kept.as_ref().is_some_and(|k| is(replaces, k)));
        self.empty = kept.is_none();
        let kept = kept.ok_or(WebexError::SignIn)?;
        if self.kept.as_ref().is_some_and(|before| !is(before, &kept)) {
            log::warn!("webex: the keychain has another sign-in than this Quatrelle put there");
            self.another(Owner::Replaced);
        }
        if self.kept.is_none() {
            self.kept = Some(Sealed::new(kept.as_bytes()));
        }
        self.serves(person)?;
        let secret = self.creds.get_secret(&keyring, SECRET_KEY).ok_or(WebexError::SignIn)?;
        self.read_at = Some(Instant::now());
        if let Some(t) = self.held.as_ref().filter(|t| !t.expired()) {
            return t.bearer().map_err(failed);
        }
        let refresh = self.unsaved.as_ref().map_or_else(|| Ok(kept.clone()), |(new, _)| oauth::unsealed(new)).map_err(failed)?;
        let mut p = provider(&self.client_id, &secret).ok_or(WebexError::SignIn)?;
        p.token_url.clone_from(&self.token_url);
        let t = oauth::refresh(&p, &refresh);
        self.renewed = t.is_ok();
        let t = t.map_err(|e| if matches!(e, NetError::Auth(_)) { WebexError::SignIn } else { failed(e) })?;
        // A refresh may hand out a new refresh token, which replaces the old one for good. If
        // the keychain refuses it, it waits here for the next refresh, which offers it again.
        let newest = t.refresh.as_ref().map(oauth::unsealed).transpose().map_err(failed)?.filter(|r| !r.is_empty()).unwrap_or(refresh);
        self.unsaved = None;
        if *newest != *kept {
            match self.creds.set_secret(&keyring, REFRESH_KEY, &newest) {
                Ok(()) => self.kept = Some(Sealed::new(newest.as_bytes())),
                Err(e) => {
                    log::warn!("the new Webex sign-in couldn't be saved in the keychain: {e}");
                    self.unsaved = Some((Sealed::new(newest.as_bytes()), Sealed::new(kept.as_bytes())));
                }
            }
        }
        let bearer = t.bearer().map_err(failed)?;
        self.held = Some(t);
        self.renewals = self.renewals.wrapping_add(1);
        Ok(bearer)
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
    sign_in: u64,
    person: Option<String>,
}

impl Shared {
    /// For whoever is signed in.
    pub fn new(access: SharedAccess) -> Shared {
        Shared { access, used: 0, sign_in: 0, person: None }
    }

    /// The number of the sign-in its last request went with, for [`Access::owned_by`].
    pub(crate) fn sign_in(&self) -> u64 {
        self.sign_in
    }

    /// For the person of this id alone: once someone else is known to have signed in, it says to sign in
    /// again.
    pub(crate) fn of(person: &str, access: SharedAccess) -> Shared {
        Shared { access, used: 0, sign_in: 0, person: Some(person.to_string()) }
    }
}

impl SignIn for Shared {
    fn bearer(&mut self) -> Result<Zeroizing<String>, WebexError> {
        let mut access = locked(&self.access);
        let bearer = access.bearer(self.person.as_deref())?;
        (self.used, self.sign_in) = (access.renewals, access.sign_in);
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
