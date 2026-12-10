// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The pool: Nextcloud's and Talk's jobs. Their calls (checking a server, a sign-in with a typed
//! password, signing out, Talk's conversations) run one after the other on a thread of their
//! own, started with the first of them: a rename never overtakes the creation it follows, and a
//! sign-out comes after the calls before it. A sign-in through the browser waits on the person,
//! twenty minutes at most: it has a thread to itself, stopped when it is cancelled, when another
//! sign-in or a sign-out of the account comes, or when the pool goes.
//!
//! The app password goes to the keychain ([`NEXTCLOUD_SECRET`]) and never into an event: a
//! sign-in is answered with the login name. A typed password is forgotten once exchanged.

use quatrelle_model::{NEXTCLOUD_SECRET, NextcloudCaps, NextcloudError, same_origin, valid_talk_token};

use crate::nextcloud::{Nextcloud, usable_login};
use crate::worker::*;

/// What a call to Nextcloud came to.
type Answer<T> = std::result::Result<T, NextcloudError>;

/// How often a sign-in through the browser asks whether it is done.
const POLL_EVERY: Duration = Duration::from_secs(2);
/// How long it is waited for: the life of Nextcloud's Login Flow token.
const SIGN_IN_WAIT: Duration = Duration::from_secs(20 * 60);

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
    client: Client,
    polling: Polling,
}

impl Default for NextcloudJobs {
    fn default() -> Self {
        NextcloudJobs {
            calls: None,
            sign_ins: HashMap::new(),
            client: Arc::new(client_of),
            polling: Polling { every: POLL_EVERY, within: SIGN_IN_WAIT },
        }
    }
}

impl NextcloudJobs {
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
        let id = account.id.clone();
        let spawned = self.own_thread("nextcloud-sign-in", move || {
            let mut open = |url: &str| sink.emit(Event::OpenUrl { url: url.to_string() });
            let answer = match client(&account, creds.clone()) {
                Some(nextcloud) => by_browser(&account, &*creds, &nextcloud, &mut open, polling, &stop),
                None => Some(Err(no_server())),
            };
            match answer {
                Some(answer) => sink.emit(signed_in(account.id, answer)),
                None => log::info!("{}: nextcloud: the sign-in in the browser was stopped", account.id),
            }
        });
        if let Err(e) = spawned {
            self.nextcloud_jobs.sign_ins.remove(&id);
            self.sink.emit(signed_in(id, Err(NextcloudError::Failed(e.to_string()))));
        }
    }

    /// Hand a job to the thread of Nextcloud's calls, started the first time (again, if the one
    /// before has gone).
    fn nextcloud_in_turn(&mut self, job: Job) {
        if self.nextcloud_jobs.calls.is_none() {
            let (tx, rx) = mpsc::channel();
            let (sink, creds, client) = (self.sink.clone(), self.creds.clone(), self.nextcloud_jobs.client.clone());
            match self.own_thread("nextcloud", move || run(&rx, &sink, &creds, &client)) {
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
        let error = Some(why);
        let answer = match job {
            Job::NextcloudCheck { account } => Event::NextcloudChecked { account: account.id, caps: None, error },
            Job::NextcloudSignInPassword { account, .. } => Event::NextcloudSignedIn { account: account.id, user: None, error },
            Job::NextcloudSignOut { account } => {
                self.creds.delete_secret(&account, NEXTCLOUD_SECRET);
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

/// The client of the account's server (`https` only, [`Nextcloud::new`]), signed in with what
/// the keychain keeps.
fn client_of(account: &AccountConfig, creds: Arc<dyn Credentials>) -> Option<Nextcloud> {
    Some(with_sign_in(Nextcloud::new(account.nextcloud.as_deref()?)?, account, &*creds))
}

/// `nextcloud`, signed in with the account's login and the app password the keychain keeps,
/// when both are there.
fn with_sign_in(nextcloud: Nextcloud, account: &AccountConfig, creds: &dyn Credentials) -> Nextcloud {
    match kept_sign_in(account, creds) {
        Some((login, password)) => nextcloud.with_app_password(&login, password),
        None => nextcloud,
    }
}

/// The login and the app password the account signs in to Nextcloud with; none without both.
fn kept_sign_in(account: &AccountConfig, creds: &dyn Credentials) -> Option<(String, Secret)> {
    let login = account.nextcloud_user.as_deref().filter(|login| !login.is_empty())?;
    let password = creds.get_secret(account, NEXTCLOUD_SECRET).filter(|password| !password.is_empty())?;
    Some((login.to_string(), Secret(password)))
}

fn no_server() -> NextcloudError {
    NextcloudError::Failed("No Nextcloud server is set for this account".into())
}

/// The answer to a sign-in: who signed in, or why not.
fn signed_in(account: String, answer: Answer<String>) -> Event {
    let (user, error) = match answer {
        Ok(user) => (Some(user), None),
        Err(e) => (None, Some(e)),
    };
    Event::NextcloudSignedIn { account, user, error }
}

/// Keep an app password in the keychain, in place of the one before.
fn keep(account: &AccountConfig, creds: &dyn Credentials, password: &Secret) -> Answer<()> {
    creds
        .set_secret(account, NEXTCLOUD_SECRET, &password.0)
        .map_err(|e| NextcloudError::Failed(format!("the sign-in couldn't be kept in the keychain: {e}")))
}

/// Sign in through the browser, on the caller's thread: start Nextcloud's Login Flow, open its
/// page, then ask every `polling.every`, for `polling.within` at most, whether it is done. The
/// login name, its app password kept; `None` once `stop` is set (nothing is kept then, nor
/// answered: whoever stopped it knows).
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
    let started = Instant::now();
    loop {
        std::thread::sleep(polling.every);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        match nextcloud.login_flow_poll(&flow) {
            Ok(Some((login, password))) => return Some(keep(account, creds, &password).map(|()| login)),
            Ok(None) if started.elapsed() >= polling.within => {
                return Some(Err(NextcloudError::Failed("The sign-in wasn't finished in the browser in time; try again".into())));
            }
            Ok(None) => {}
            Err(e) => return Some(Err(e)),
        }
    }
}

/// Run jobs in the order they came, until the pool goes.
fn run(rx: &Receiver<Job>, sink: &Sink, creds: &Arc<dyn Credentials>, client: &Client) {
    for job in rx {
        if let Some(answer) = call(job, creds, client) {
            sink.emit(answer);
        }
    }
}

/// Run a job; what it came to.
fn call(job: Job, creds: &Arc<dyn Credentials>, client: &Client) -> Option<Event> {
    let make = |account: &AccountConfig| client(account, creds.clone()).ok_or_else(no_server);
    Some(match job {
        Job::NextcloudCheck { account } => {
            let (caps, error) = match make(&account) {
                Ok(nextcloud) => check(&account, &**creds, &nextcloud),
                Err(e) => (None, Some(e)),
            };
            Event::NextcloudChecked { account: account.id, caps, error }
        }
        Job::NextcloudSignInPassword { account, login, password } => {
            let answer = make(&account).and_then(|nextcloud| by_password(&account, &**creds, &nextcloud, &login, &password));
            signed_in(account.id, answer)
        }
        Job::NextcloudSignOut { account } => {
            let error = sign_out(&account, &**creds, make(&account));
            Event::NextcloudSignedOut { account: account.id, error }
        }
        Job::TalkCreate { ask, account, fields, event_room } => {
            let made = talk(&account, &**creds, make(&account)).and_then(|nextcloud| nextcloud.talk_create(&fields, event_room));
            let (meeting, error) = match made {
                Ok(meeting) => (Some(meeting), None),
                // Talk's conversations aren't there: Talk isn't installed.
                Err(NextcloudError::Refused { status: 404, .. }) => (None, Some(NextcloudError::NoTalk)),
                Err(e) => (None, Some(e)),
            };
            Event::TalkCreated { ask, meeting, error }
        }
        Job::TalkUpdate { account, link, before, after } => {
            let on = talk_on(&account, &**creds, make(&account), &link);
            let error = on.and_then(|(nextcloud, token)| nextcloud.talk_update(&token, &before, &after)).err();
            Event::TalkUpdated { link, error }
        }
        Job::TalkDelete { account, link } => {
            let error = talk_on(&account, &**creds, make(&account), &link).and_then(|(nextcloud, token)| nextcloud.talk_delete(&token)).err();
            Event::TalkDeleted { link, error }
        }
        _ => return None,
    })
}

/// Whether the server is up, and once signed in, what it offers.
fn check(account: &AccountConfig, creds: &dyn Credentials, nextcloud: &Nextcloud) -> (Option<NextcloudCaps>, Option<NextcloudError>) {
    if let Err(e) = nextcloud.status() {
        return (None, Some(e));
    }
    if kept_sign_in(account, creds).is_none() {
        return (None, None);
    }
    match nextcloud.capabilities() {
        Ok(caps) => (Some(caps), None),
        Err(e) => (None, Some(e)),
    }
}

/// Sign in with a login and the password typed: an app password for it is kept, the password
/// typed never (it goes with the job). The login, as Nextcloud takes it.
fn by_password(account: &AccountConfig, creds: &dyn Credentials, nextcloud: &Nextcloud, login: &str, password: &Secret) -> Answer<String> {
    let login = login.trim();
    if !usable_login(login) {
        return Err(NextcloudError::Failed("This login name can't be used".into()));
    }
    keep(account, creds, &nextcloud.app_password_from(login, password)?)?;
    Ok(login.to_string())
}

/// Revoke the app password at the server, then forget it here whatever the server said; why it
/// couldn't be revoked, if it couldn't. Nothing kept: nothing to revoke.
fn sign_out(account: &AccountConfig, creds: &dyn Credentials, nextcloud: Answer<Nextcloud>) -> Option<NextcloudError> {
    let error = match nextcloud {
        _ if kept_sign_in(account, creds).is_none() => None,
        Ok(nextcloud) => nextcloud.revoke().err(),
        Err(e) => Some(e),
    };
    creds.delete_secret(account, NEXTCLOUD_SECRET);
    error
}

/// The client for Talk's calls: signed in, or [`NextcloudError::SignIn`] and nothing sent.
fn talk(account: &AccountConfig, creds: &dyn Credentials, nextcloud: Answer<Nextcloud>) -> Answer<Nextcloud> {
    let nextcloud = nextcloud?;
    kept_sign_in(account, creds).map(|_| nextcloud).ok_or(NextcloudError::SignIn)
}

/// The client and the token for a call about the conversation `link` names: on the account's
/// server, signed in.
fn talk_on(account: &AccountConfig, creds: &dyn Credentials, nextcloud: Answer<Nextcloud>, link: &str) -> Answer<(Nextcloud, String)> {
    let token = conversation(account, link)?;
    Ok((talk(account, creds, nextcloud)?, token))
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

#[cfg(test)]
mod tests {
    use quatrelle_model::{NextcloudCaps, TalkFields, talk_link};

    use super::*;
    use crate::fake_nextcloud::{self, APP_PASSWORD, Data, FLOW_TOKEN, LOGIN, PASSWORD, POLL_TOKEN, Server};

    /// A poll every few milliseconds: a test doesn't wait two seconds for each.
    const QUICK: Polling = Polling { every: Duration::from_millis(5), within: Duration::from_secs(30) };
    /// Talk's conversations on the fake.
    const ROOM: &str = "/ocs/v2.php/apps/spreed/api/v4/room";

    fn fields() -> TalkFields {
        TalkFields { title: "Budget".into(), start: 1_793_610_000, end: 1_793_613_600, series: false }
    }

    /// The account, its server the fake, its login the fake's.
    fn account(server: &Server) -> AccountConfig {
        AccountConfig { id: "a1".into(), nextcloud: Some(server.base.clone()), nextcloud_user: Some(LOGIN.into()), ..Default::default() }
    }

    /// A pool whose Nextcloud clients call the fake (`http`, which `Nextcloud::new` refuses),
    /// polling [`QUICK`]; and its keychain, empty.
    fn pool(name: &str) -> (Pool, Arc<MemoryCredentials>) {
        let creds = Arc::new(MemoryCredentials::default());
        let mut pool = Pool::new(crate::fake::tests_store(name), creds.clone());
        pool.nextcloud_jobs.client = Arc::new(|account: &AccountConfig, creds: Arc<dyn Credentials>| {
            Some(with_sign_in(Nextcloud::on(account.nextcloud.as_deref()?), account, &*creds))
        });
        pool.nextcloud_jobs.polling = QUICK;
        (pool, creds)
    }

    /// [`pool`], its keychain keeping the account's app password.
    fn signed_in(name: &str, account: &AccountConfig) -> (Pool, Arc<MemoryCredentials>) {
        let (pool, creds) = pool(name);
        creds.set_secret(account, NEXTCLOUD_SECRET, APP_PASSWORD).unwrap();
        (pool, creds)
    }

    fn answers(pool: &Pool, how_many: usize) -> Vec<Event> {
        (0..how_many).filter_map(|_| pool.wait(Duration::from_secs(10))).collect()
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// No event shows a secret: an app password, the password typed, the poll's token.
    fn shows_no_secret(events: &[Event]) {
        let seen = format!("{events:?}");
        for secret in [APP_PASSWORD, PASSWORD, POLL_TOKEN] {
            assert!(!seen.contains(secret), "{secret} in {seen}");
        }
    }

    #[test]
    fn signing_in_keeps_the_app_password_and_says_who() {
        let server = fake_nextcloud::serve(Data { pending_polls: 2, ..Data::default() });
        let (mut pool, creds) = pool("nextcloud-sign-in");
        let account = account(&server);
        pool.submit(Job::NextcloudSignIn { account: account.clone() });
        let events = answers(&pool, 2);
        match &events[..] {
            [Event::OpenUrl { url }, Event::NextcloudSignedIn { account: id, user: Some(user), error: None }] => {
                assert_eq!(url, &format!("{}/login/v2/flow/{FLOW_TOKEN}", server.base));
                assert_eq!((id.as_str(), user.as_str()), ("a1", LOGIN));
            }
            other => panic!("{other:?}"),
        }
        shows_no_secret(&events);
        assert_eq!(creds.get_secret(&account, NEXTCLOUD_SECRET).as_deref(), Some(APP_PASSWORD));
        assert_eq!(server.routes(), ["POST /index.php/login/v2", "POST /login/v2/poll", "POST /login/v2/poll", "POST /login/v2/poll"]);
    }

    /// Cancelled, the sign-in stops polling and keeps nothing; it isn't answered: whoever
    /// cancelled it knows.
    #[test]
    fn cancelling_stops_the_polling() {
        let server = fake_nextcloud::serve(Data { pending_polls: usize::MAX, ..Data::default() });
        let (mut pool, creds) = pool("nextcloud-cancel");
        let account = account(&server);
        pool.submit(Job::NextcloudSignIn { account: account.clone() });
        assert!(matches!(pool.wait(Duration::from_secs(10)), Some(Event::OpenUrl { .. })));
        wait_until("polls", || server.routes().len() >= 3);
        let flag = pool.nextcloud_jobs.sign_ins.get("a1").cloned().unwrap();
        pool.submit(Job::NextcloudCancelSignIn { account: "a1".into() });
        // The sign-in's thread held the other handle on its flag: it has ended.
        wait_until("the sign-in's end", || Arc::strong_count(&flag) == 1);
        let polled = server.routes().len();
        std::thread::sleep(QUICK.every * 20);
        assert_eq!(server.routes().len(), polled, "polled after it was cancelled");
        assert_eq!(pool.wait(Duration::from_millis(50)), None);
        assert_eq!(creds.get_secret(&account, NEXTCLOUD_SECRET), None);
    }

    /// Twenty minutes in production: the sign-in left undone in the browser ends, and says so.
    #[test]
    fn a_sign_in_left_undone_ends_in_time() {
        let server = fake_nextcloud::serve(Data { pending_polls: usize::MAX, ..Data::default() });
        let (mut pool, creds) = pool("nextcloud-sign-in-late");
        pool.nextcloud_jobs.polling = Polling { within: Duration::from_millis(50), ..QUICK };
        let account = account(&server);
        pool.submit(Job::NextcloudSignIn { account: account.clone() });
        match &answers(&pool, 2)[..] {
            [Event::OpenUrl { .. }, Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Failed(why)), .. }] => {
                assert!(why.contains("in time"), "{why}")
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(creds.get_secret(&account, NEXTCLOUD_SECRET), None);
    }

    /// A sign-in whose end names another server keeps nothing.
    #[test]
    fn a_sign_in_elsewhere_keeps_nothing() {
        let login_server = fake_nextcloud::LoginServer { server: Some("https://cloud.elsewhere.example".into()), ..Default::default() };
        let server = fake_nextcloud::serve(Data { login_server, ..Data::default() });
        let (mut pool, creds) = pool("nextcloud-sign-in-elsewhere");
        let account = account(&server);
        pool.submit(Job::NextcloudSignIn { account: account.clone() });
        let events = answers(&pool, 2);
        assert!(
            matches!(&events[..], [Event::OpenUrl { .. }, Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Failed(_)), .. }]),
            "{events:?}"
        );
        shows_no_secret(&events);
        assert!(creds.0.lock().unwrap().is_empty());
    }

    /// The password typed is exchanged for an app password, and only that is kept; it shows in
    /// neither the job nor any event.
    #[test]
    fn the_typed_password_is_never_kept() {
        let server = fake_nextcloud::serve(Data::default());
        let (mut pool, creds) = pool("nextcloud-typed");
        let account = AccountConfig { nextcloud_user: None, ..account(&server) };
        let job = Job::NextcloudSignInPassword { account, login: format!(" {LOGIN} "), password: Secret(PASSWORD.into()) };
        assert!(!format!("{job:?}").contains(PASSWORD));
        pool.submit(job);
        let events = answers(&pool, 1);
        assert!(matches!(&events[..], [Event::NextcloudSignedIn { user: Some(user), error: None, .. }] if user == LOGIN), "{events:?}");
        shows_no_secret(&events);
        let kept = creds.0.lock().unwrap().clone();
        assert_eq!(kept, HashMap::from([(format!("a1|{NEXTCLOUD_SECRET}"), APP_PASSWORD.to_string())]));
        assert_eq!(server.routes(), ["GET /ocs/v2.php/core/getapppassword"]);
    }

    /// Revoked at the server, then forgotten here, whatever the server said; what it said is told.
    #[test]
    fn signing_out_revokes_then_forgets_even_if_refused() {
        for refused in [false, true] {
            let server = fake_nextcloud::serve(Data { revoked: refused, ..Data::default() });
            let account = account(&server);
            let (mut pool, creds) = signed_in(&format!("nextcloud-sign-out-{refused}"), &account);
            pool.submit(Job::NextcloudSignOut { account: account.clone() });
            let events = answers(&pool, 1);
            match &events[..] {
                [Event::NextcloudSignedOut { account: id, error }] => {
                    assert_eq!((id.as_str(), error), ("a1", &refused.then_some(NextcloudError::SignIn)))
                }
                other => panic!("{other:?}"),
            }
            shows_no_secret(&events);
            assert_eq!(server.routes(), ["DELETE /ocs/v2.php/core/apppassword"]);
            assert!(server.data.lock().unwrap().revoked);
            assert_eq!(creds.get_secret(&account, NEXTCLOUD_SECRET), None);
        }
    }

    /// The server is asked what it offers only once signed in.
    #[test]
    fn checking_asks_what_the_server_offers_once_signed_in() {
        let server = fake_nextcloud::serve(Data::default());
        let account = account(&server);
        let (mut pool, creds) = pool("nextcloud-check");
        pool.submit(Job::NextcloudCheck { account: account.clone() });
        assert_eq!(answers(&pool, 1), [Event::NextcloudChecked { account: "a1".into(), caps: None, error: None }]);
        creds.set_secret(&account, NEXTCLOUD_SECRET, APP_PASSWORD).unwrap();
        pool.submit(Job::NextcloudCheck { account });
        let caps = NextcloudCaps { talk: true, event_rooms: true };
        assert_eq!(answers(&pool, 1), [Event::NextcloudChecked { account: "a1".into(), caps: Some(caps), error: None }]);
        assert_eq!(server.routes(), ["GET /status.php", "GET /status.php", "GET /ocs/v2.php/cloud/capabilities"]);
        assert_eq!(server.calls()[2].header("Authorization"), Some("Basic <redacted>"));
    }

    /// The rename and the delete go before the creation has answered: only their order on the
    /// one thread makes the conversation there for them.
    #[test]
    fn talk_jobs_run_in_order_on_one_thread() {
        let server = fake_nextcloud::serve(Data::default());
        let account = account(&server);
        let (mut pool, _) = signed_in("nextcloud-talk-order", &account);
        let after = TalkFields { title: "Budget, moved".into(), start: fields().start + 3600, end: fields().end + 3600, series: false };
        // The fake's first conversation.
        let link = talk_link(&server.base, "r0000001");
        pool.submit(Job::TalkCreate { ask: 7, account: account.clone(), fields: fields(), event_room: true });
        pool.submit(Job::TalkUpdate { account: account.clone(), link: link.clone(), before: fields(), after });
        pool.submit(Job::TalkDelete { account, link: link.clone() });
        let events = answers(&pool, 3);
        match &events[..] {
            [
                Event::TalkCreated { ask: 7, meeting: Some(made), error: None },
                Event::TalkUpdated { link: updated, error: None },
                Event::TalkDeleted { link: deleted, error: None },
            ] => assert_eq!((&made.link, updated, deleted), (&link, &link, &link)),
            other => panic!("{other:?}"),
        }
        shows_no_secret(&events);
        let room = format!("{ROOM}/r0000001");
        assert_eq!(server.routes(), [format!("POST {ROOM}"), format!("DELETE {room}/object"), format!("PUT {room}"), format!("DELETE {room}")]);
        assert!(server.data.lock().unwrap().rooms.is_empty());
    }

    /// Talk's conversations aren't there (404): the server has no Talk, said as such.
    #[test]
    fn a_server_without_talk_says_so() {
        let server = fake_nextcloud::serve(Data { no_talk: true, ..Data::default() });
        let account = account(&server);
        let (mut pool, _) = signed_in("nextcloud-no-talk", &account);
        pool.submit(Job::TalkCreate { ask: 7, account, fields: fields(), event_room: true });
        assert_eq!(answers(&pool, 1), [Event::TalkCreated { ask: 7, meeting: None, error: Some(NextcloudError::NoTalk) }]);
    }

    /// No app password, or one without the login it goes with: nothing is sent.
    #[test]
    fn without_an_app_password_talk_jobs_answer_sign_in() {
        let server = fake_nextcloud::serve(Data::default());
        let (mut pool, creds) = pool("nextcloud-talk-signed-out");
        let link = talk_link(&server.base, "r0000001");
        let no_login = AccountConfig { id: "a2".into(), nextcloud_user: None, ..account(&server) };
        creds.set_secret(&no_login, NEXTCLOUD_SECRET, APP_PASSWORD).unwrap();
        for account in [account(&server), no_login] {
            pool.submit(Job::TalkCreate { ask: 7, account: account.clone(), fields: fields(), event_room: true });
            pool.submit(Job::TalkUpdate { account: account.clone(), link: link.clone(), before: fields(), after: fields() });
            pool.submit(Job::TalkDelete { account, link: link.clone() });
            let sign_in = Some(NextcloudError::SignIn);
            match &answers(&pool, 3)[..] {
                [
                    Event::TalkCreated { ask: 7, meeting: None, error: created },
                    Event::TalkUpdated { error: updated, .. },
                    Event::TalkDeleted { error: deleted, .. },
                ] => assert_eq!([created, updated, deleted], [&sign_in, &sign_in, &sign_in]),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(server.routes(), Vec::<String>::new());
    }

    /// A conversation on another server than the account's (a stranger's invitation, a server
    /// changed since): nothing is sent, to either.
    #[test]
    fn a_link_on_another_server_sends_nothing() {
        let server = fake_nextcloud::serve(Data::default());
        let account = account(&server);
        let (mut pool, _) = signed_in("nextcloud-talk-elsewhere", &account);
        for link in ["https://cloud.elsewhere.example/index.php/call/r0000001", "http://127.0.0.1:1/index.php/call/r0000001"] {
            pool.submit(Job::TalkDelete { account: account.clone(), link: link.into() });
            let events = answers(&pool, 1);
            assert!(matches!(&events[..], [Event::TalkDeleted { error: Some(NextcloudError::Failed(_)), .. }]), "{events:?}");
        }
        assert_eq!(server.routes(), Vec::<String>::new());
    }

    /// With no thread to run them (the system out of threads), every job is still answered, and
    /// a sign-out still forgets the app password.
    #[test]
    fn without_a_thread_every_job_is_answered() {
        let server = fake_nextcloud::serve(Data::default());
        let account = account(&server);
        let (mut pool, creds) = signed_in("nextcloud-no-thread", &account);
        pool.no_threads = true;
        pool.submit(Job::NextcloudSignIn { account: account.clone() });
        pool.submit(Job::TalkCreate { ask: 7, account: account.clone(), fields: fields(), event_room: true });
        pool.submit(Job::NextcloudSignOut { account: account.clone() });
        match &answers(&pool, 3)[..] {
            [
                Event::NextcloudSignedIn { user: None, error: Some(NextcloudError::Failed(_)), .. },
                Event::TalkCreated { ask: 7, meeting: None, error: Some(NextcloudError::Failed(_)) },
                Event::NextcloudSignedOut { error: Some(NextcloudError::Failed(_)), .. },
            ] => {}
            other => panic!("{other:?}"),
        }
        assert_eq!(creds.get_secret(&account, NEXTCLOUD_SECRET), None);
        assert_eq!(server.routes(), Vec::<String>::new());
    }
}
