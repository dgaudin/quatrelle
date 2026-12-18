// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The organization's token for Nextcloud: an account signed in through OpenID Connect reaches
//! its Nextcloud with the access token of that sign-in (`Authorization: Bearer`), the one its
//! mail connections use, and falls back to the app password when the server turns it down.
//!
//! What is hostile here: the token also opens the account's mail. It goes only to the account's
//! own Nextcloud address (`https`, [`Nextcloud::new`]) and only to a site the account trusts
//! (the same site as its servers or one the user allowed); another site is asked about, once, and
//! gets nothing meanwhile. It is tried once per start of a session or per connection; a refusal
//! sends the app password from then on, a token that had just expired during a long transfer is
//! no refusal, a provider that can't be reached is tried at most once a minute, and working
//! offline sends nothing. The token is never written to a log, an error or an event.

use quatrelle_model::addr::trust::{Trust, site, url_host, withdrawn};

use quatrelle_model::{NextcloudError, valid_nextcloud_base};

use crate::nextcloud::Nextcloud;
use crate::worker::*;

/// How long the token must still be good when a client takes it.
const MARGIN: Duration = Duration::from_secs(120);
/// How long a provider that couldn't be reached is left alone.
const PAUSE: Duration = Duration::from_secs(60);

/// What came of the token on an account's server.
pub(in crate::worker) enum Tried {
    /// The server took it: `user` is the user's id there; `refused` is raised by a client the
    /// server turned it down on while it was good.
    Accepted { base: String, user: String, refused: Arc<AtomicBool> },
    /// The server (or the provider) refused it: the app password serves until a new connection.
    Refused { base: String },
}

/// What [`OrgTokens::probe`] found.
pub(in crate::worker) enum Probe {
    /// The token isn't to be used (or the server turned it down).
    Unused,
    /// The server takes it: who it signs in as.
    Signed(String),
    /// The server took it before, but the provider can't be reached now: the same user, no token
    /// for the moment (nothing is forgotten or refused).
    Away(String),
}

/// The user's id where an account's app password signs in, as the server said it: on which
/// server, for which login, and when it was asked (`None` when it couldn't be read).
struct AppUser {
    base: String,
    login: String,
    id: Option<String>,
    at: Instant,
}

/// The token's side of the pool: the accounts' sign-ins, what was tried, and what it takes to
/// decide whether a token may go.
#[derive(Clone)]
pub(in crate::worker) struct OrgTokens {
    sign_ins: SignIns,
    tried: Arc<Mutex<HashMap<String, Tried>>>,
    /// Accounts whose provider couldn't be reached, and when.
    paused: Arc<Mutex<HashMap<String, Instant>>>,
    /// Each account's settings as the pool last started it (set by every start, removed with the
    /// account's threads): what a token is judged on, whatever a client was made with.
    current: Arc<Mutex<HashMap<String, AccountConfig>>>,
    /// The (account, site) pairs already asked about ([`Event::TrustAsked`]).
    asked: Arc<Mutex<HashSet<(String, String)>>>,
    /// Each account's id on its server, read once with its app password
    /// ([`OrgTokens::with_app_user_id`]).
    app_users: Arc<Mutex<HashMap<String, AppUser>>>,
    creds: Arc<dyn Credentials>,
    sink: Sink,
    /// Working offline (the pool keeps it up to date).
    pub(in crate::worker) offline: Arc<AtomicBool>,
    /// A client of a server's address, `https` only; the tests' takes the fake's `http`.
    pub(in crate::worker) make: fn(&str) -> Option<Nextcloud>,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A server's address as two names of it are compared.
fn same_site_base(base: &str) -> String {
    valid_nextcloud_base(base).unwrap_or_else(|| base.to_string())
}

/// The account's server as the sign-in state names it.
fn base_of(account: &AccountConfig) -> Option<String> {
    let base = account.nextcloud.as_deref()?.trim().trim_end_matches('/');
    (!base.is_empty()).then(|| base.to_string())
}

impl OrgTokens {
    pub(in crate::worker) fn new(sign_ins: SignIns, creds: Arc<dyn Credentials>, sink: Sink) -> OrgTokens {
        OrgTokens {
            sign_ins,
            tried: Arc::default(),
            paused: Arc::default(),
            current: Arc::default(),
            asked: Arc::default(),
            app_users: Arc::default(),
            creds,
            sink,
            offline: Arc::default(),
            make: Nextcloud::new,
        }
    }

    pub(in crate::worker) fn set_offline(&self, on: bool) {
        self.offline.store(on, Ordering::Relaxed);
    }

    /// The account's settings as it starts now: a client made earlier is judged on these.
    pub(in crate::worker) fn set_current(&self, account: &AccountConfig) {
        locked(&self.current).insert(account.id.clone(), account.clone());
    }

    /// The account's threads end: its settings are no longer known, and no token goes.
    pub(in crate::worker) fn drop_current(&self, account: &str) {
        locked(&self.current).remove(account);
        self.forget_user_id(account);
    }

    /// The account signed out of its server: the id read with its app password goes too.
    pub(in crate::worker) fn forget_user_id(&self, account: &str) {
        locked(&self.app_users).remove(account);
    }

    /// `n`, a client for the user's files signed in with the account's app password, told the
    /// user's id on the server: a login may not be it (an address, a directory's own id), and
    /// the files are named by the id. Read once per account, server and login (a server that
    /// couldn't say is asked again a minute later), never while working offline; the login
    /// serves until it is known. A client signed with the token knows the id already.
    pub(in crate::worker) fn with_app_user_id(&self, account: &AccountConfig, n: Nextcloud) -> Nextcloud {
        let (Some(base), Some(login)) = (base_of(account), account.nextcloud_user.clone()) else { return n };
        if !n.signed() || n.knows_user_id() || self.offline.load(Ordering::Relaxed) {
            return n;
        }
        let known = locked(&self.app_users).get(&account.id).filter(|u| u.base == base && u.login == login).map(|u| (u.id.clone(), u.at));
        match known {
            Some((Some(id), _)) => return n.with_user_id(&id),
            Some((None, at)) if at.elapsed() < PAUSE => return n,
            _ => {}
        }
        let id = n.user_id().ok();
        if id.is_none() {
            log::info!("{}: nextcloud: the user's id isn't known; the login names the files for now", account.id);
        }
        locked(&self.app_users).insert(account.id.clone(), AppUser { base, login, id: id.clone(), at: Instant::now() });
        match id {
            Some(id) => n.with_user_id(&id),
            None => n,
        }
    }

    /// The account's server as the engine now names it (a server set after the start): the
    /// trusted and withdrawn sites stay as the start had them.
    pub(in crate::worker) fn note_server(&self, account: &AccountConfig) {
        if let Some(c) = locked(&self.current).get_mut(&account.id) {
            c.nextcloud = account.nextcloud.clone();
        }
    }

    fn current_of(&self, account: &str) -> Option<AccountConfig> {
        locked(&self.current).get(account).cloned()
    }

    /// A new connection (a password or sign-in given): the token is tried afresh, and the
    /// user's id read again.
    pub(in crate::worker) fn forget(&self, account: &str) {
        locked(&self.tried).remove(account);
        locked(&self.paused).remove(account);
        self.forget_user_id(account);
    }

    /// The user's id on the server where the token was accepted, if it was.
    pub(in crate::worker) fn accepted_user(&self, account: &AccountConfig) -> Option<String> {
        let base = base_of(account)?;
        match locked(&self.tried).get(&account.id) {
            Some(Tried::Accepted { base: b, user, .. }) if *b == base => Some(user.clone()),
            _ => None,
        }
    }

    /// Tests: the token is taken on the account's server already, as `user`.
    #[cfg(test)]
    pub(in crate::worker) fn set_accepted_for_test(&self, account: &AccountConfig, user: &str, refused: Arc<AtomicBool>) {
        let base = base_of(account).unwrap_or_default();
        self.set(&account.id, Tried::Accepted { base, user: user.into(), refused });
    }

    /// Tests: the provider is no longer left alone.
    #[cfg(test)]
    pub(in crate::worker) fn forget_pause_for_test(&self, account: &AccountConfig) {
        locked(&self.paused).remove(&account.id);
    }

    fn set(&self, account: &str, state: Tried) {
        locked(&self.tried).insert(account.to_string(), state);
    }

    /// Whether the account's credentials may go to its Nextcloud: the site is the account's or
    /// one allowed, and not withdrawn.
    fn permitted(account: &AccountConfig, base: &str) -> bool {
        url_host(base).is_some_and(|host| Trust::of(account, &[]).allows(&host)) && !withdrawn(account, base)
    }

    /// An OpenID Connect account whose Nextcloud is on a site neither trusted nor withdrawn: asked
    /// about, once for each account and site.
    fn ask_if_unallowed(&self, account: &AccountConfig, base: &str) {
        let Some(host) = url_host(base) else { return };
        if Trust::of(account, &[]).allows(&host) || withdrawn(account, base) {
            return;
        }
        let site = site(&host);
        if locked(&self.asked).insert((account.id.clone(), site.clone())) {
            self.sink.emit(Event::TrustAsked { account: account.id.clone(), site });
        }
    }

    /// Whether the token is to be left alone for now: refused on this server, or the provider
    /// couldn't be reached a moment ago.
    fn resting(&self, account: &AccountConfig, base: &str) -> bool {
        if matches!(locked(&self.tried).get(&account.id), Some(Tried::Refused { base: b }) if b == base) {
            return true;
        }
        locked(&self.paused).get(&account.id).is_some_and(|at| at.elapsed() < PAUSE)
    }

    /// The token and the user to sign a client with: only on a server that took it, not refused
    /// since, and while a token can be had.
    fn signing(&self, account: &AccountConfig) -> Option<(Secret, i64, String, Arc<AtomicBool>)> {
        let base = base_of(account)?;
        let (user, refused) = match locked(&self.tried).get(&account.id) {
            Some(Tried::Accepted { base: b, user, refused }) if *b == base => (user.clone(), refused.clone()),
            _ => return None,
        };
        if refused.load(Ordering::Relaxed) {
            self.set(&account.id, Tried::Refused { base });
            return None;
        }
        let (token, expires_at) = token_for(account, self)?;
        Some((token, expires_at, user, refused))
    }

    /// Whether the token is out of reach only because the provider can't be reached (a pause),
    /// the server's acceptance standing.
    fn away(&self, account: &AccountConfig, base: &str) -> bool {
        let accepted = matches!(locked(&self.tried).get(&account.id), Some(Tried::Accepted { base: b, .. }) if b == base);
        accepted && locked(&self.paused).get(&account.id).is_some_and(|at| at.elapsed() < PAUSE)
    }

    /// Try the token on the account's server once: who it signs in as; [`Probe::Unused`] when it
    /// isn't to be used (not an OpenID Connect account, a site not allowed, offline, refused,
    /// unavailable), [`Probe::Away`] when the server took it and the provider can't be reached
    /// now. An error other than a refusal is returned as it is.
    pub(in crate::worker) fn probe(&self, account: &AccountConfig) -> std::result::Result<Probe, NextcloudError> {
        if account.oidc().is_none() {
            return Ok(Probe::Unused);
        }
        let Some(base) = base_of(account) else { return Ok(Probe::Unused) };
        self.ask_if_unallowed(account, &base);
        let state = match locked(&self.tried).get(&account.id) {
            Some(Tried::Accepted { base: b, user, refused }) if *b == base => Some((user.clone(), refused.load(Ordering::Relaxed))),
            Some(Tried::Refused { base: b }) if *b == base => return Ok(Probe::Unused),
            _ => None,
        };
        match state {
            Some((_, true)) => {
                self.set(&account.id, Tried::Refused { base });
                return Ok(Probe::Unused);
            }
            Some((user, false)) => {
                return Ok(match token_for(account, self) {
                    Some(_) => Probe::Signed(user),
                    None if self.away(account, &base) => Probe::Away(user),
                    None => Probe::Unused,
                });
            }
            None => {}
        }
        let Some((token, expires_at)) = token_for(account, self) else { return Ok(Probe::Unused) };
        let Some(bare) = (self.make)(&base) else { return Ok(Probe::Unused) };
        let refused = Arc::new(AtomicBool::new(false));
        let login = account.nextcloud_user.as_deref().unwrap_or_default();
        match bare.with_token(token, login, expires_at, refused.clone()).user_id() {
            Ok(user) => {
                self.set(&account.id, Tried::Accepted { base, user: user.clone(), refused });
                Ok(Probe::Signed(user))
            }
            Err(NextcloudError::SignIn) => {
                log::info!("{}: nextcloud: the organization's sign-in was turned down; the app password serves", account.id);
                self.set(&account.id, Tried::Refused { base });
                Ok(Probe::Unused)
            }
            Err(e) => Err(e),
        }
    }
}

/// The access token of the account's sign-in and when it runs out (Unix seconds), when it may
/// go to its Nextcloud: an OpenID Connect account, a site allowed and not withdrawn, not working
/// offline, not refused on this server, the provider not unreachable a moment ago. A token
/// refused by the provider rests until the next connection; one that couldn't be had for want of
/// a network, a minute.
pub(in crate::worker) fn token_for(account: &AccountConfig, tokens: &OrgTokens) -> Option<(Secret, i64)> {
    account.oidc()?;
    let base = base_of(account)?;
    // Judged on the account's settings as they are now, not as the client was made with: a site
    // withdrawn since gets nothing, and neither does an account that isn't started.
    let current = tokens.current_of(&account.id)?;
    current.oidc()?;
    if base_of(&current).as_deref().map(same_site_base) != Some(same_site_base(&base)) {
        return None;
    }
    if tokens.offline.load(Ordering::Relaxed) || !OrgTokens::permitted(&current, &base) || tokens.resting(account, &base) {
        return None;
    }
    let auth = sign_in_of(&tokens.sign_ins, &account.id)?;
    let mut auth = locked(&auth);
    // Another call may have found the provider away while this one waited for the sign-in.
    if tokens.resting(account, &base) {
        return None;
    }
    match auth.access_within(account, Some(&tokens.creds), &tokens.sink, MARGIN) {
        Ok(token) => {
            let expires_at = auth.access.as_ref().map(|t| t.expires_at)?;
            Some((Secret::from(token), expires_at))
        }
        Err(NetError::Auth(_)) => {
            log::info!("{}: nextcloud: the organization's sign-in can't be renewed; the app password serves", account.id);
            tokens.set(&account.id, Tried::Refused { base });
            None
        }
        Err(_) => {
            log::info!("{}: nextcloud: the sign-in provider couldn't be reached; the app password serves for now", account.id);
            locked(&tokens.paused).insert(account.id.clone(), Instant::now());
            None
        }
    }
}

/// The client of the account's server (`https` only): signed with the account's token when the
/// server took it, else with the app password the keychain keeps.
pub(in crate::worker) fn client_of(account: &AccountConfig, creds: Arc<dyn Credentials>, tokens: &OrgTokens) -> Option<Nextcloud> {
    let bare = (tokens.make)(account.nextcloud.as_deref()?)?;
    Some(match tokens.signing(account) {
        Some((token, expires_at, user, refused)) => bare.with_token(token, &user, expires_at, refused),
        None => super::with_sign_in(bare, account, &*creds),
    })
}
