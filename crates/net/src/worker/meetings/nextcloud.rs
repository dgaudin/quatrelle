// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: Nextcloud's and Talk's jobs. Their calls (checking a server, a sign-in with a typed
//! password, signing out, Talk's conversations) run one after the other on a thread of their
//! own, started with the first of them: a rename never overtakes the creation it follows, and a
//! sign-out comes after the calls before it. A sign-in through the browser waits on the person,
//! twenty minutes at most: it has a thread to itself, stopped when it is cancelled, when another
//! sign-in or a sign-out of the account comes, or when the pool goes.
//!
//! The app password goes to the keychain, under the account and the server's origin
//! ([`nextcloud_secret`]), and never into an event: a sign-in is answered with the login name. A
//! typed password is forgotten once exchanged.

use quatrelle_model::{NextcloudCaps, NextcloudError, nextcloud_secret, same_origin, valid_talk_token};

use crate::nextcloud::{Nextcloud, usable_login};
use crate::worker::*;

pub(in crate::worker) use token::OrgTokens;
#[cfg(test)]
pub(in crate::worker) use token::token_for;

/// What a call to Nextcloud came to.
type Answer<T> = std::result::Result<T, NextcloudError>;

/// How often a sign-in through the browser asks whether it is done.
const POLL_EVERY: Duration = Duration::from_secs(2);
/// How long it is waited for: the life of Nextcloud's Login Flow token.
const SIGN_IN_WAIT: Duration = Duration::from_secs(20 * 60);
/// How many of its polls in a row may get no answer (the connection failed or was cut) before
/// it gives up.
const POLL_CUTS: usize = 5;

/// Makes the client of an account's Nextcloud server, signed in when the keychain keeps its app
/// password; `None` when the account has no usable server. Production's is [`client_of`]; the
/// tests' calls the fake.
pub(in crate::worker) type Client = Arc<dyn Fn(&AccountConfig, Arc<dyn Credentials>) -> Option<Nextcloud> + Send + Sync>;

/// How a sign-in through the browser waits: how often it asks whether it is done, and how long
/// at most.
#[derive(Clone, Copy)]
pub(in crate::worker) struct Polling {
    every: Duration,
    within: Duration,
}

/// Nextcloud's side of the pool.
pub(in crate::worker) struct NextcloudJobs {
    /// The thread of the calls, started with the first of them.
    calls: Option<Sender<Job>>,
    /// The sign-ins waiting on the browser, by account: set, the flag stops one at its next poll.
    sign_ins: HashMap<String, Arc<AtomicBool>>,
    /// The files going down or up, by account: at most `MAX_TRANSFERS` of each at a time.
    transfers: HashMap<String, Arc<std::sync::atomic::AtomicUsize>>,
    /// The searches through all the folders of an account: as many of each at a time.
    searches: HashMap<String, Arc<std::sync::atomic::AtomicUsize>>,
    pub(in crate::worker) client: Client,
    /// The organization's token: what the clients and the check read ([`token`]).
    pub(in crate::worker) tokens: OrgTokens,
    polling: Polling,
}

impl NextcloudJobs {
    /// Clients signed with the account's token when the server takes it, else its app password.
    pub(in crate::worker) fn new(tokens: OrgTokens) -> NextcloudJobs {
        let for_clients = tokens.clone();
        NextcloudJobs {
            calls: None,
            sign_ins: HashMap::new(),
            transfers: HashMap::new(),
            searches: HashMap::new(),
            client: Arc::new(move |account, creds| token::client_of(account, creds, &for_clients)),
            tokens,
            polling: Polling { every: POLL_EVERY, within: SIGN_IN_WAIT },
        }
    }

    /// Stop the account's sign-in waiting on the browser, if one is.
    fn stop_sign_in(&mut self, account: &str) {
        if let Some(stop) = self.sign_ins.remove(account) {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

/// The pool gone, no sign-in polls on for twenty minutes.
impl Drop for NextcloudJobs {
    fn drop(&mut self) {
        for stop in self.sign_ins.values() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Pool {
    pub(in crate::worker) fn nextcloud(&mut self, job: Job) {
        match job {
            Job::NextcloudSignIn { account } => self.nextcloud_sign_in(account),
            Job::NextcloudCancelSignIn { account } => self.nextcloud_jobs.stop_sign_in(&account),
            job => {
                // Another way of signing in, or signing out, ends the one in the browser: nothing
                // it brings later is kept over it.
                if let Job::NextcloudSignInPassword { account, .. } | Job::NextcloudSignOut { account } = &job {
                    self.nextcloud_jobs.stop_sign_in(&account.id);
                }
                self.nextcloud_in_turn(job);
            }
        }
    }

    /// Sign in through the browser, on a thread of its own: the page opens through the UI
    /// (`Event::OpenUrl`), the app password goes to the keychain. A sign-in of the account
    /// already waiting is stopped: this one replaces it.
    fn nextcloud_sign_in(&mut self, account: AccountConfig) {
        let stop = Arc::new(AtomicBool::new(false));
        // Those whose thread has ended hold the last handle on their flag.
        self.nextcloud_jobs.sign_ins.retain(|_, flag| Arc::strong_count(flag) > 1);
        self.nextcloud_jobs.stop_sign_in(&account.id);
        self.nextcloud_jobs.sign_ins.insert(account.id.clone(), stop.clone());
        let (sink, creds, client, polling) = (self.sink.clone(), self.creds.clone(), self.nextcloud_jobs.client.clone(), self.nextcloud_jobs.polling);
        let (id, server) = (account.id.clone(), account.nextcloud.clone().unwrap_or_default());
        let spawned = self.own_thread("nextcloud-sign-in", move || {
            let mut open = |url: &str| sink.emit(Event::OpenUrl { url: url.to_string() });
            let answer = match client(&account, creds.clone()) {
                Some(nextcloud) => by_browser(&account, &*creds, &nextcloud, &mut open, polling, &stop),
                None => Some(Err(no_server())),
            };
            match answer {
                Some(answer) => sink.emit(signed_in(account, answer)),
                None => log::info!("{}: nextcloud: the sign-in in the browser was stopped", account.id),
            }
        });
        if let Err(e) = spawned {
            self.nextcloud_jobs.sign_ins.remove(&id);
            self.sink.emit(Event::NextcloudSignedIn { account: id, server, user: None, error: Some(NextcloudError::Failed(e.to_string())) });
        }
    }

    /// Hand a job to the thread of Nextcloud's calls, started the first time (again, if the one
    /// before has gone).
    fn nextcloud_in_turn(&mut self, job: Job) {
        if self.nextcloud_jobs.calls.is_none() {
            let (tx, rx) = mpsc::channel();
            let (sink, creds, client) = (self.sink.clone(), self.creds.clone(), self.nextcloud_jobs.client.clone());
            let tokens = self.nextcloud_jobs.tokens.clone();
            match self.own_thread("nextcloud", move || run(&rx, &sink, &creds, &client, &tokens)) {
                Ok(()) => self.nextcloud_jobs.calls = Some(tx),
                Err(e) => return self.nextcloud_not_run(job, NextcloudError::Failed(e.to_string())),
            }
        }
        if let Some(tx) = &self.nextcloud_jobs.calls
            && let Err(mpsc::SendError(job)) = tx.send(job)
        {
            self.nextcloud_jobs.calls = None;
            self.nextcloud_not_run(job, NextcloudError::Failed("Nextcloud's calls stopped; try again".into()));
        }
    }

    /// A job no thread can run: answered with why. A sign-out still forgets the app password
    /// here (it couldn't be revoked: that is what is told).
    fn nextcloud_not_run(&mut self, job: Job, why: NextcloudError) {
        if let Job::Cloud { job } = job {
            self.sink.emit(Event::Cloud { event: job.refused(why) });
            return;
        }
        let error = Some(why);
        let answer = match job {
            Job::NextcloudCheck { account } => Event::NextcloudChecked { account: account.id, caps: None, error, token_user: None },
            Job::NextcloudSignInPassword { account, .. } => {
                Event::NextcloudSignedIn { server: account.nextcloud.unwrap_or_default(), account: account.id, user: None, error }
            }
            Job::NextcloudSignOut { account } => {
                self.creds.delete_secret(&account, &secret_name(&account));
                Event::NextcloudSignedOut { account: account.id, error }
            }
            Job::TalkCreate { ask, .. } => Event::TalkCreated { ask, meeting: None, error },
            Job::TalkUpdate { link, .. } => Event::TalkUpdated { link, error },
            Job::TalkDelete { link, .. } => Event::TalkDeleted { link, error },
            _ => return,
        };
        self.sink.emit(answer);
    }
}

/// `nextcloud`, signed in with the account's login and the app password the keychain keeps,
/// when both are there.
fn with_sign_in(nextcloud: Nextcloud, account: &AccountConfig, creds: &dyn Credentials) -> Nextcloud {
    match kept_sign_in(account, creds) {
        Some((login, password)) => nextcloud.with_app_password(&login, password),
        None => nextcloud,
    }
}

/// The keychain's name of the app password for the server the job names (`account.nextcloud`):
/// each server's is its own, so a job about one server (a sign-out undoing a sign-in made on a
/// server the account has left) never reads, replaces or forgets another's.
fn secret_name(account: &AccountConfig) -> String {
    nextcloud_secret(account.nextcloud.as_deref().unwrap_or_default())
}

/// The login and the app password the account signs in to the job's server with; none without
/// both.
fn kept_sign_in(account: &AccountConfig, creds: &dyn Credentials) -> Option<(String, Secret)> {
    let login = account.nextcloud_user.as_deref().filter(|login| !login.is_empty())?;
    let password = creds.get_secret(account, &secret_name(account)).filter(|password| !password.is_empty())?;
    Some((login.to_string(), Secret(password)))
}

fn no_server() -> NextcloudError {
    NextcloudError::Failed("No Nextcloud server is set for this account".into())
}

/// The answer to a sign-in on the account's server as the job named it: who signed in, or why not.
fn signed_in(account: AccountConfig, answer: Answer<String>) -> Event {
    let (user, error) = match answer {
        Ok(user) => (Some(user), None),
        Err(e) => (None, Some(e)),
    };
    Event::NextcloudSignedIn { account: account.id, server: account.nextcloud.unwrap_or_default(), user, error }
}

/// Keep an app password in the keychain, in place of the one before, which is then revoked at
/// the server. One the server gave (`received`) that the keychain can't keep is revoked too:
/// nothing stays there that nobody holds. A password the user typed is theirs, never revoked.
fn keep(account: &AccountConfig, creds: &dyn Credentials, nextcloud: &Nextcloud, login: &str, password: &Secret, received: bool) -> Answer<()> {
    let before = kept_sign_in(account, creds);
    if let Err(e) = creds.set_secret(account, &secret_name(account), &password.0) {
        if received {
            revoke_unheld(account, nextcloud, login, password, "the app password the keychain couldn't keep");
        }
        return Err(NextcloudError::Failed(format!("the sign-in couldn't be kept in the keychain: {e}")));
    }
    if let Some((login, old)) = before.filter(|(_, old)| old.0 != password.0) {
        revoke_unheld(account, nextcloud, &login, &old, "the app password replaced");
    }
    Ok(())
}

/// Revoke at the server an app password nobody holds any more, at best: a refusal (one the
/// server no longer knows) is only noted.
fn revoke_unheld(account: &AccountConfig, nextcloud: &Nextcloud, login: &str, password: &Secret, which: &str) {
    if let Err(e) = nextcloud.revoke_app_password(login, password) {
        log::info!("{}: nextcloud: {which} couldn't be revoked: {e}", account.id);
    }
}

/// Sign in through the browser, on the caller's thread: start Nextcloud's Login Flow, open its
/// page, then ask every `polling.every`, for `polling.within` at most, whether it is done, waiting
/// through [`POLL_CUTS`] polls in a row without an answer. The login name, its app password kept;
/// `None` once `stop` is set, even as the answer comes (nothing is kept then, nor answered:
/// whoever stopped it knows; an app password brought is revoked).
fn by_browser(
    account: &AccountConfig,
    creds: &dyn Credentials,
    nextcloud: &Nextcloud,
    open: &mut dyn FnMut(&str),
    polling: Polling,
    stop: &AtomicBool,
) -> Option<Answer<String>> {
    let flow = match nextcloud.login_flow_start() {
        Ok(flow) => flow,
        Err(e) => return Some(Err(e)),
    };
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    open(&flow.login);
    let (started, mut cuts) = (Instant::now(), 0);
    loop {
        std::thread::sleep(polling.every);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match nextcloud.login_flow_poll(&flow) {
            // Stopped while the answer was on its way (cancelled, another sign-in, a sign-out,
            // the server changed): it is the stopper's to say, and its app password goes.
            Ok(Some((login, password))) if stop.load(Ordering::Relaxed) => {
                revoke_unheld(account, nextcloud, &login, &password, "the app password of a sign-in stopped");
                return None;
            }
            Ok(Some((login, password))) => return Some(keep(account, creds, nextcloud, &login, &password, true).map(|()| login)),
            Ok(None) if started.elapsed() >= polling.within => {
                return Some(Err(NextcloudError::Failed("The sign-in wasn't finished in the browser in time; try again".into())));
            }
            Ok(None) => cuts = 0,
            Err(NextcloudError::Network(_)) if cuts < POLL_CUTS && started.elapsed() < polling.within => cuts += 1,
            Err(e) => return Some(Err(e)),
        }
    }
}

/// Run jobs in the order they came, until the pool goes.
fn run(rx: &Receiver<Job>, sink: &Sink, creds: &Arc<dyn Credentials>, client: &Client, tokens: &OrgTokens) {
    for job in rx {
        if let Some(answer) = call(job, creds, client, tokens) {
            sink.emit(answer);
        }
    }
}

/// Run a job; what it came to.
fn call(job: Job, creds: &Arc<dyn Credentials>, client: &Client, tokens: &OrgTokens) -> Option<Event> {
    let make = |account: &AccountConfig| client(account, creds.clone()).ok_or_else(no_server);
    Some(match job {
        Job::NextcloudCheck { account } => {
            let (caps, error, token_user) = check(&account, &**creds, tokens, &make);
            Event::NextcloudChecked { account: account.id, caps, error, token_user }
        }
        Job::NextcloudSignInPassword { account, login, password } => {
            let answer = make(&account).and_then(|nextcloud| by_password(&account, &**creds, &nextcloud, &login, &password));
            signed_in(account, answer)
        }
        Job::NextcloudSignOut { account } => {
            let error = sign_out(&account, &**creds, make(&account));
            tokens.forget_user_id(&account.id);
            Event::NextcloudSignedOut { account: account.id, error }
        }
        Job::TalkCreate { ask, account, fields, event_room } => {
            let made = talk(make(&account)).and_then(|nextcloud| nextcloud.talk_create(&fields, event_room));
            let (meeting, error) = match made {
                Ok(meeting) => (Some(meeting), None),
                // Talk's conversations aren't there: Talk isn't installed.
                Err(NextcloudError::Refused { status: 404, .. }) => (None, Some(NextcloudError::NoTalk)),
                Err(e) => (None, Some(e)),
            };
            Event::TalkCreated { ask, meeting, error }
        }
        Job::TalkUpdate { account, link, before, after } => {
            let on = talk_on(&account, make(&account), &link);
            let error = on.and_then(|(nextcloud, token)| nextcloud.talk_update(&token, &before, &after)).err();
            Event::TalkUpdated { link, error }
        }
        Job::TalkDelete { account, link } => {
            let error = talk_on(&account, make(&account), &link).and_then(|(nextcloud, token)| nextcloud.talk_delete(&token)).err();
            Event::TalkDeleted { link, error }
        }
        Job::Cloud { job } => cloud::cloud_call(job, creds, client, tokens),
        _ => return None,
    })
}

/// Whether the server is up, and once signed in, what it offers. An account of OpenID Connect
/// tries its token first (once for each connection): the answer says who it signed in as
/// (`token_user`), and what the server offers is read with it; refused, the app password goes on.
fn check(
    account: &AccountConfig,
    creds: &dyn Credentials,
    tokens: &OrgTokens,
    make: &dyn Fn(&AccountConfig) -> Answer<Nextcloud>,
) -> (Option<NextcloudCaps>, Option<NextcloudError>, Option<String>) {
    tokens.note_server(account);
    let status = make(account).and_then(|nextcloud| nextcloud.status());
    if let Err(e) = status {
        return (None, Some(e), None);
    }
    let (token_user, away) = match tokens.probe(account) {
        Ok(Probe::Signed(user)) => (Some(user), false),
        Ok(Probe::Away(user)) => (Some(user), true),
        Ok(Probe::Unused) => (None, false),
        // Neither a refusal nor an acceptance: nothing is noted, and the app password, if the
        // account has one, goes on; without one, the error is the answer.
        Err(e) if kept_sign_in(account, creds).is_none() => return (None, Some(e), None),
        Err(_) => (None, false),
    };
    // Made again: the token's answer decides what signs it.
    let nextcloud = match make(account) {
        Ok(nextcloud) => nextcloud,
        Err(e) => return (None, Some(e), None),
    };
    if away && kept_sign_in(account, creds).is_none() {
        // The token took the account in, and the provider can't be reached for the next one: the
        // user stays (what is kept of the conversations with it), and the answer says why.
        let why = NextcloudError::Network("The organization's sign-in can't be reached for now".into());
        return (None, Some(why), token_user);
    }
    if token_user.is_none() && kept_sign_in(account, creds).is_none() {
        return (None, None, None);
    }
    match nextcloud.capabilities() {
        Ok(caps) => (Some(caps), None, token_user),
        Err(e) => (None, Some(e), None),
    }
}

/// Sign in with a login and the password typed: an app password for it is kept, the password
/// typed never (it goes with the job). The login, as Nextcloud takes it.
fn by_password(account: &AccountConfig, creds: &dyn Credentials, nextcloud: &Nextcloud, login: &str, password: &Secret) -> Answer<String> {
    let login = login.trim();
    if !usable_login(login) {
        return Err(NextcloudError::Failed("This login name can't be used".into()));
    }
    let got = nextcloud.app_password_from(login, password)?;
    // Nextcloud's own app password, or the one typed, which is the user's.
    let received = got.0 != password.0;
    keep(account, creds, nextcloud, login, &got, received)?;
    Ok(login.to_string())
}

/// Revoke the app password at the server, then forget it here whatever the server said; why it
/// couldn't be revoked, if it couldn't. Nothing kept: nothing to revoke. Always signed with the
/// app password, never with the organization's token.
fn sign_out(account: &AccountConfig, creds: &dyn Credentials, nextcloud: Answer<Nextcloud>) -> Option<NextcloudError> {
    let error = match nextcloud {
        _ if kept_sign_in(account, creds).is_none() => None,
        Ok(nextcloud) => with_sign_in(nextcloud, account, creds).revoke().err(),
        Err(e) => Some(e),
    };
    creds.delete_secret(account, &secret_name(account));
    error
}

/// The client for Talk's calls: signed in (with the token or the app password), or
/// [`NextcloudError::SignIn`] and nothing sent.
fn talk(nextcloud: Answer<Nextcloud>) -> Answer<Nextcloud> {
    let nextcloud = nextcloud?;
    nextcloud.signed().then_some(nextcloud).ok_or(NextcloudError::SignIn)
}

/// The client and the token for a call about the conversation `link` names: on the account's
/// server, signed in.
fn talk_on(account: &AccountConfig, nextcloud: Answer<Nextcloud>, link: &str) -> Answer<(Nextcloud, String)> {
    let token = conversation(account, link)?;
    Ok((talk(nextcloud)?, token))
}

/// The token of a conversation `link` names on the account's server; one elsewhere (a stranger's
/// invitation, a server changed since) is refused, and nothing is sent about it.
fn conversation(account: &AccountConfig, link: &str) -> Answer<String> {
    let base = account.nextcloud.as_deref().ok_or_else(no_server)?;
    token_on(base, link)
        .ok_or_else(|| NextcloudError::Failed("This Talk conversation isn't on the account's Nextcloud server; nothing was sent".into()))
}

/// The token of a Talk link (`…/call/<token>`) of `base`'s origin; `None` for one of another, or
/// that isn't a conversation's. The token alone goes into a request.
fn token_on(base: &str, link: &str) -> Option<String> {
    let (_, token) = link.rsplit_once("/call/")?;
    (same_origin(link, base) && valid_talk_token(token)).then(|| token.to_string())
}

mod cloud;
mod token;
use token::Probe;

#[cfg(test)]
mod cloud_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod token_tests;
