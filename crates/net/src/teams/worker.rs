// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Teams worker: the one thread that talks to Teams. It owns the Graph client, the access
//! token, the limiter and the local copy, takes the engine's jobs in order and answers with
//! events.
//!
//! * Nothing runs unasked. The browser opens only for [`Job::SignIn`], through the engine and
//!   the window (`teams::Event::SignInPage`: opened only when it's Microsoft's own page); a kept
//!   sign-in is gone on with only on [`Job::Start`].
//! * One worker for the pool's life: the copy has one writer and the token one keeper. Switched
//!   off ([`Job::Stop`]) or signed out it asks nothing, holds no file and no token, and waits on
//!   its channel for the jobs after, taken in their order; the thread ends with the channel.
//! * The refresh token lives in the system keychain only ([`keyring`], [`REFRESH_KEY`]), the
//!   access token in memory. Both are renewed here and nowhere else, so two renewals never race;
//!   every request to Teams goes from this thread, so two reads of a chat are never in flight.
//! * The account is what Microsoft says it is (`signing.rs`): who by `GET /me`, of which
//!   organisation by the sign-in's own `tid`, else by the user's own entry among a chat's
//!   members, never by a chat's `tenantId`. The copy is opened for that identity only.
//! * Waits are deadlines the loop looks at, never a sleep: a job is heard at once. Each turn
//!   runs behind `fenced`: a panic costs the step in hand, and the next one waits.
//! * The log says counts, HTTP statuses with Graph's error codes and keyed hashes
//!   ([`Worker::hashed`]): never a name, an address, a topic or an id.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use quatrelle_model::Event;
use quatrelle_model::pim::teams::{self, ChatMessage, Job, Status, TeamsMeetingError, TeamsSettings};
use quatrelle_shield::{Sealed, Zeroizing};
use quatrelle_store::Store;
use sha2::{Digest, Sha256};

use super::backfill::{self, Backfill};
use super::files::{self, Transfers};
use super::graph::TeamsClient;
use super::limits::{Cadence, Limiter, Route, retry_wait};
use super::local::{self, Held};
use super::meetings::{self, Meetings};
use super::outbox::{self, Outbox};
use super::people::{self, People};
use super::pictures::{self, Pictures};
use super::search;
use super::store::Copy;
use super::sync::{self, SyncState};
use crate::oauth::{self, Tokens};
use crate::worker::Credentials;
use crate::worker::connect::{Panics, fenced};
use crate::{NetError, Result};

mod signing;

pub(crate) use signing::meetings_granted;
#[cfg(test)]
pub(crate) use signing::missing_scope;
pub(crate) use signing::{Authority, Microsoft, is_guid};
pub use signing::{REFRESH_KEY, keyring};

/// How the worker reports: the pool's sink in the app, a list in the tests.
pub(crate) type Emit = Arc<dyn Fn(Event) + Send + Sync>;

/// The least between two turns of the loop: whatever a step leaves due, the loop never spins.
pub(super) const TURN: Duration = Duration::from_millis(20);
/// How often the loop looks while a sign-in in the browser is awaited.
const AWAITING: Duration = Duration::from_millis(200);
/// After a failure (no network, a server's error): tried again then.
const RETRY: Duration = Duration::from_secs(10);

/// What a test changes of a worker: a step that panics, and a shorter wait after it.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct Hooks {
    /// The next reads of the chat list panic, this many of them: a bug met in a step.
    pub(crate) trip_list: Arc<std::sync::atomic::AtomicU32>,
    /// The wait after a panic, in place of [`Panics::wait`]'s half minute.
    pub(crate) panic_wait: Option<Duration>,
    /// How many times the loop woke, for a job or for a deadline.
    pub(crate) turns: Arc<std::sync::atomic::AtomicU32>,
    /// The next openings of the copy panic, this many of them: a damaged file, a parser's bug.
    pub(crate) trip_open: Arc<std::sync::atomic::AtomicU32>,
    /// The next sign-ins panic once the browser has answered, this many of them.
    pub(crate) trip_sign_in: Arc<std::sync::atomic::AtomicU32>,
    /// The history reads of this chat panic once their page has come.
    pub(crate) trip_history: Option<String>,
    /// The incremental reads of this chat panic once their page has come.
    pub(crate) trip_read: Option<String>,
    /// This chat's work panics once its task has left the round, once: a bug met after it.
    pub(crate) trip_done: Option<String>,
    /// What fetches an outside picture within its deadline, in place of `http::get_public_within`.
    pub(crate) outside: Option<fn(&str, usize, Duration) -> Result<crate::http::Response>>,
    /// How long an outside picture is waited for, in place of the minute.
    pub(crate) outside_deadline: Option<Duration>,
    /// Where a file opened is saved, in place of the user's own folder (`files.rs`).
    pub(crate) files_dir: Option<std::path::PathBuf>,
    /// The floor a transfer keeps to (bytes a second, over a window), in place of Quatrelle's.
    pub(crate) floor: Option<(u64, Duration)>,
    /// How long a request to Graph may take in all, in place of `graph::DEADLINE`.
    pub(crate) graph_deadline: Option<Duration>,
    /// The next answers to a meeting's request panic, this many of them, before they are told.
    pub(crate) trip_meeting: Arc<std::sync::atomic::AtomicU32>,
    /// The system gives no thread for a sign-in's page.
    pub(crate) no_sign_in_thread: bool,
}

#[cfg(test)]
impl Hooks {
    fn trip(&self) {
        Hooks::trip_on(&self.trip_list);
    }

    /// The test's deadline for Graph's requests, on a client just made.
    pub(crate) fn deadline_of(&self, client: &TeamsClient) {
        if let Some(within) = self.graph_deadline {
            client.set_deadline(within);
        }
    }

    /// [`Hooks::trip_done`]'s panic, when `chat`'s task has just left the round.
    pub(crate) fn done(&mut self, chat: &str) {
        if self.trip_done.as_deref() == Some(chat) {
            self.trip_done = None;
            panic!("a panic the test asked for");
        }
    }

    fn trip_on(count: &std::sync::atomic::AtomicU32) {
        use std::sync::atomic::Ordering::SeqCst;
        // A compare-and-swap loop: `fetch_update` is deprecated in newer toolchains (renamed
        // `try_update`, which older ones don't have).
        let mut n = count.load(SeqCst);
        while let Some(less) = n.checked_sub(1) {
            match count.compare_exchange_weak(n, less, SeqCst, SeqCst) {
                Ok(_) => panic!("a panic the test asked for"),
                Err(now) => n = now,
            }
        }
    }
}

/// What the worker's channel carries: the engine's jobs, and "Work offline" from the pool.
enum Order {
    Job(Job),
    Offline(bool),
}

/// The pool's hold on the worker, for the pool's life: jobs go in, in order; dropped, the worker
/// ends.
pub(crate) struct Handle {
    tx: Sender<Order>,
    #[cfg(test)]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    pub(crate) fn submit(&self, job: Job) {
        let _ = self.tx.send(Order::Job(job));
    }

    /// "Work offline" turned on or off: nothing asked of Teams while it's on.
    pub(crate) fn work_offline(&self, on: bool) {
        let _ = self.tx.send(Order::Offline(on));
    }

    /// Whether the worker's thread ends within `wait` of its channel closing.
    #[cfg(test)]
    pub(crate) fn ends_within(self, wait: Duration) -> bool {
        let Handle { tx, thread } = self;
        drop(tx);
        let until = Instant::now() + wait;
        while Instant::now() < until && thread.as_ref().is_some_and(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(5));
        }
        thread.as_ref().is_none_or(std::thread::JoinHandle::is_finished)
    }
}

/// Start the worker on a thread named `teams`. `graph` is Graph's address
/// (`https://graph.microsoft.com/v1.0`; a fake's in tests), `authority` who signs in and renews.
/// Nothing is asked of anyone until a job says so.
pub(crate) fn start(store: Store, creds: Arc<dyn Credentials>, emit: Emit, graph: String, authority: Box<dyn Authority>) -> std::io::Result<Handle> {
    spawn(Worker::new(store, creds, emit, graph, authority)?)
}

/// [`start`], with a test's hooks.
#[cfg(test)]
pub(crate) fn start_with(
    store: Store,
    creds: Arc<dyn Credentials>,
    emit: Emit,
    graph: String,
    authority: Box<dyn Authority>,
    hooks: Hooks,
) -> std::io::Result<Handle> {
    let mut w = Worker::new(store, creds, emit, graph, authority)?;
    w.hooks = hooks;
    spawn(w)
}

fn spawn(w: Worker) -> std::io::Result<Handle> {
    let (tx, rx) = mpsc::channel();
    let thread = std::thread::Builder::new().name("teams".into()).spawn(move || w.run(&rx))?;
    #[cfg(not(test))]
    drop(thread);
    Ok(Handle {
        tx,
        #[cfg(test)]
        thread: Some(thread),
    })
}

/// The sign-in going when "Allow Teams meetings" (or the permission to leave a chat) signs in
/// anew, kept until that sign-in ends: its
/// page closed or refused, the chats go on from it as before, without another sign-in. The
/// refresh token is the one the worker held, the only one without a keychain; a [`Sealed`], it
/// never shows in a log or an event.
pub(super) struct Resume {
    pub(super) settings: TeamsSettings,
    pub(super) refresh: Option<Sealed>,
}

/// What the worker's thread owns. The synchronisation, the history, the pictures and the search
/// are functions on it (`sync.rs`, `backfill.rs`, `pictures.rs`, `search.rs`).
pub(crate) struct Worker {
    /// The Graph client, once signed in and Graph has said whose token it is; `None` while
    /// signed out, after "sign in again", or before the network is there at a start.
    pub(crate) client: Option<TeamsClient>,
    /// The local copy, opened for the account signed in (and left open to read after "sign in
    /// again").
    pub(crate) copy: Option<Copy>,
    pub(crate) limiter: Limiter,
    /// The access token and when it runs out: in memory only.
    pub(crate) tokens: Option<Tokens>,
    /// The Options: the application and directory signed in with, and who signed in. Its
    /// `object_id` and `tenant_id` are the identity the copy is bound to.
    pub(crate) settings: TeamsSettings,
    pub(crate) emit: Emit,
    /// The chat on screen.
    pub(crate) open: Option<String>,
    /// Set by a step whose route must wait ([`Worker::may`]): when it may go. The loop doesn't
    /// turn again before, however due the step's cadence is.
    pub(crate) held: Option<Instant>,
    /// The refresh token, for the renewals: the keychain's, or the session's only when there's
    /// no keychain (`no_keychain`).
    refresh: Option<Sealed>,
    no_keychain: bool,
    /// When the access token was last renewed.
    renewed: Option<Instant>,
    /// Whether Teams is asked anything: signed in and going.
    polling: bool,
    /// "Work offline" is on: nothing is asked of Teams, the copy still answers.
    offline: bool,
    /// Nothing is asked before then: after a failure, or a panic.
    not_before: Option<Instant>,
    /// The status last reported.
    said: Option<Status>,
    /// Where the synchronisation stands between two steps (`sync.rs`).
    pub(crate) sync: SyncState,
    /// The sign-in awaited from the browser (its number), and where its thread answers.
    signing: Option<u64>,
    /// What that sign-in goes on from if it doesn't end, when it asked for the meetings'
    /// permission or the one to leave while signed in and going ([`Resume`]).
    resume: Option<Resume>,
    sign_ins: u64,
    answers: (Sender<signing::Authorized>, Receiver<signing::Authorized>),
    /// What the log's hashes are keyed with: made at start, never written.
    key: Vec<u8>,
    /// The cache the copy is in (its drive is what the history looks at before it downloads).
    pub(crate) store: Store,
    creds: Arc<dyn Credentials>,
    /// Graph's address: the transfers' lanes reach this computer only when it is there too, as
    /// the tests' servers are (`files.rs`).
    pub(crate) graph: String,
    authority: Arc<dyn Authority>,
    /// Where the history stands (`backfill.rs`).
    pub(crate) backfill: Backfill,
    /// The pictures asked for and the people shown (`pictures.rs`).
    pub(crate) pictures: Pictures,
    /// What the outbox's steps look at, and the chats to mark read (`outbox.rs`).
    pub(crate) outbox: Outbox,
    /// The requests Graph answered, whatever the status: what tells a request cut while the
    /// network works from the network away (`outbox/held.rs`).
    pub(crate) answered: u64,
    /// The files opened and sent: their lanes, and the files waiting (`files.rs`).
    pub(crate) transfers: Transfers,
    /// The last directory search and the creation waiting (`people.rs`).
    pub(crate) people: People,
    /// The Teams meetings asked for, waiting for their request (`meetings.rs`).
    pub(crate) meetings: Meetings,
    /// The settings kept on this computer, their file open while the copy is (`local.rs`).
    pub(crate) local: Held,
    #[cfg(test)]
    pub(crate) hooks: Hooks,
}

impl Worker {
    /// A worker signed out, asking nothing. Fails only when the system gives no randomness for
    /// the log's key.
    pub(crate) fn new(
        store: Store,
        creds: Arc<dyn Credentials>,
        emit: Emit,
        graph: String,
        authority: Box<dyn Authority>,
    ) -> std::io::Result<Worker> {
        let key = oauth::secret_token().map_err(|_| std::io::Error::other("no randomness to key the log's hashes with"))?.into_bytes();
        Ok(Worker {
            client: None,
            copy: None,
            limiter: Limiter::new(Instant::now()),
            tokens: None,
            settings: TeamsSettings::default(),
            emit,
            open: None,
            held: None,
            refresh: None,
            no_keychain: false,
            renewed: None,
            polling: false,
            offline: false,
            not_before: None,
            said: None,
            sync: SyncState::default(),
            backfill: Backfill::default(),
            pictures: Pictures::default(),
            outbox: Outbox::default(),
            answered: 0,
            transfers: Transfers::default(),
            people: People::default(),
            meetings: Meetings::default(),
            local: Held::default(),
            signing: None,
            resume: None,
            sign_ins: 0,
            answers: mpsc::channel(),
            key,
            store,
            creds,
            graph: graph.trim().trim_end_matches('/').to_string(),
            authority: Arc::from(authority),
            #[cfg(test)]
            hooks: Hooks::default(),
        })
    }

    /// The thread: a job as soon as one comes, else a turn at the next deadline, or nothing until
    /// a job when there's nothing to ask; until the channel's end (the pool's).
    fn run(mut self, rx: &Receiver<Order>) {
        let mut panics = Panics::default();
        loop {
            let now = Instant::now();
            let job = match self.wake(now) {
                Some(at) => match rx.recv_timeout(at.saturating_duration_since(now)) {
                    Ok(job) => Some(job),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                None => match rx.recv() {
                    Ok(job) => Some(job),
                    Err(_) => break,
                },
            };
            #[cfg(test)]
            self.hooks.turns.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let done = fenced(|| {
                match job {
                    Some(Order::Job(job)) => self.job(job),
                    Some(Order::Offline(on)) => self.work_offline(on),
                    None => {}
                }
                self.turn(Instant::now());
            });
            if done.is_none() {
                self.after_panic(&mut panics);
            }
        }
        log::info!("teams: the worker ended");
    }

    /// When the loop looks again, a job apart: the next cadence due, a picture, a search or a
    /// meeting's request waiting, or the next message or mark of the outbox, the time a held step
    /// may go, the end of a wait after a failure; a meeting's request out of time whatever holds
    /// the rest; never at once ([`TURN`] at least); soon while a transfer runs or a file waits.
    /// `None` when there is nothing to look at until a job comes: switched off, signed out, or
    /// waiting to be signed in again, and no sign-in on its way from the browser.
    pub(crate) fn wake(&self, now: Instant) -> Option<Instant> {
        let after = |wait: Duration| now.checked_add(wait).unwrap_or(now);
        let mut wake = None;
        if self.polling && !self.offline {
            let mut at = self.limiter.next_deadline(now);
            if pictures::waiting(self, now) || people::waiting(self) || meetings::waiting(self) {
                at = now;
            }
            if let Some(due) = outbox::due(self, now) {
                at = at.min(due);
            }
            for later in [self.held, self.not_before].into_iter().flatten() {
                at = at.max(later);
            }
            // A meeting's request is answered within its two minutes, however long Graph asks to
            // wait (`meetings::expire`).
            if let Some(due) = meetings::deadline(self) {
                at = at.min(due);
            }
            wake = Some(at.max(after(TURN)));
        }
        if self.signing.is_some() {
            wake = Some(wake.map_or(after(AWAITING), |at| at.min(after(AWAITING))));
        }
        files::wake(self, now, search::wake(self, now, wake))
    }

    /// A step panicked: what it was doing is given up, and nothing is asked for a wait that
    /// grows while panics keep coming (jobs are still heard).
    fn after_panic(&mut self, panics: &mut Panics) {
        let now = Instant::now();
        let wait = panics.wait(now);
        #[cfg(test)]
        let wait = self.hooks.panic_wait.unwrap_or(wait);
        log::error!("teams: internal error: the step in hand was given up; going on in {} s", wait.as_secs());
        self.sync.give_up();
        meetings::given_up(self);
        self.held = None;
        self.not_before = now.checked_add(wait);
    }

    /// One job of the engine's.
    pub(crate) fn job(&mut self, job: Job) {
        // What a stranger would see of it stays here.
        let Some(job) = sync::unseen(self, job) else { return };
        match job {
            Job::Start { settings } => self.start(settings),
            Job::SignIn { client_id, tenant, meetings, leave } => self.sign_in(&client_id, &tenant, meetings, leave),
            Job::SignOut { delete_copy } => self.sign_out(delete_copy),
            // Switched off: nothing asked, no file, no token; the thread stays for what comes
            // next. No status stands (what a start says after is said again).
            Job::Stop => {
                self.halt();
                self.copy = None;
                self.open = None;
                self.said = None;
                log::info!("teams: switched off");
            }
            Job::Open { chat } => sync::open(self, chat),
            Job::Page { chat, before } => sync::page(self, &chat, before),
            Job::Visible { users } => pictures::visible(self, users),
            Job::Picture { picture, .. } => pictures::picture(self, picture),
            Job::Search { query } => search::search(self, query),
            Job::DeleteSetAside { path } => self.delete_set_aside(&path),
            Job::Op { op } => outbox::queue(self, op),
            Job::Retry { seq } => outbox::retry(self, seq),
            Job::Discard { seq } => outbox::discard(self, seq),
            Job::DiscardUnnumbered { local } => outbox::discard_unnumbered(self, &local),
            Job::Find { chat, message } => sync::find(self, chat, message),
            Job::File { chat, message, created, attachment } => files::open(self, chat, message, created, attachment),
            Job::Directory { query } => people::directory(self, query),
            Job::Create { local, people: who, topic } => people::create(self, local, who, topic),
            Job::MeetingCreate { ask, fields } => meetings::create(self, ask, fields, Instant::now()),
            Job::MeetingUpdate { id, before, after } => meetings::update(self, id, before, after, Instant::now()),
            Job::MeetingDelete { id } => meetings::delete(self, id, Instant::now()),
            Job::Setting { chat, setting } => outbox::setting(self, chat, setting),
            Job::Remove { chat, what } => outbox::remove(self, chat, what),
            Job::Pinned { chat } => outbox::pinned(self, chat),
            Job::Local { chat, setting } => local::change(self, chat, setting),
            Job::Vet { chat } => sync::vet(self, &chat),
            Job::MeetingAccess { ask, meeting, set } => meetings::access(self, ask, meeting, set, Instant::now()),
        }
    }

    /// One turn of the loop at `now`: the meetings' requests out of time answered, a sign-in's
    /// answer taken, a slice of the search's index read back, the transfers' words, then, when
    /// Teams may be asked, one step of what is due. Working offline, nothing is asked: the copy
    /// still answers the jobs.
    pub(crate) fn turn(&mut self, now: Instant) {
        meetings::expire(self, now);
        self.authorized(now);
        local::follow(self);
        search::load(self);
        files::done(self, now);
        if self.offline {
            if self.polling {
                self.status(Status::Offline);
            }
            return;
        }
        if !self.polling || self.not_before.is_some_and(|at| now < at) {
            return;
        }
        self.not_before = None;
        self.held = None;
        if self.ready(now) {
            self.tick(now);
        }
    }

    /// One step, a request at most: a meeting's (`meetings.rs`), the outbox (`outbox.rs`), a file
    /// to open (`files.rs`), the presence's minute, then a picture for the screen (unless the open
    /// chat's read is due), then whatever cadence is due (`sync.rs`), else the history
    /// (`backfill.rs`).
    pub(crate) fn tick(&mut self, now: Instant) {
        if meetings::step(self, now) || outbox::step(self, now) || files::step(self, now) || people::step(self, now) {
            return;
        }
        if pictures::presence(self, now) || (!self.limiter.due(Cadence::Open, now) && pictures::step(self, now)) {
            return;
        }
        if !sync::tick(self, now) {
            backfill::step(self, now);
        }
    }

    /// The list is read: the first copy's progress while it runs, then up to date. Without a
    /// keychain, that the sign-in won't be remembered was said at the sign-in or the start (the
    /// engine keeps it), and the status goes on from there as for anyone. Neither hides "Offline"
    /// or "sign in again" when they come.
    pub(crate) fn up_to_date(&mut self) {
        let status = backfill::progress(self).unwrap_or(Status::UpToDate);
        self.status(status);
    }

    /// "Work offline" turned on or off. On: nothing more is asked of Teams (a sign-in awaited from
    /// the browser is let go), what was under way is given up (the transfers too: the files asked
    /// for said "Offline", the messages whose files went up waiting again; the meetings' requests
    /// waiting answered "no connection"), and "Offline" is said; the copy stays open to answer.
    /// Off: the cadences go on afresh.
    pub(crate) fn work_offline(&mut self, on: bool) {
        if self.offline == on {
            return;
        }
        self.offline = on;
        if on {
            log::info!("teams: working offline");
            let signing = self.signing.take().is_some();
            self.resume = None;
            self.sync.give_up();
            people::stop(self);
            files::stop(self);
            meetings::stop(self, TeamsMeetingError::Offline);
            self.held = None;
            if self.polling || signing {
                self.status(Status::Offline);
            }
        } else {
            log::info!("teams: working online again");
            self.limiter = Limiter::new(Instant::now());
            self.not_before = None;
        }
        outbox::offline_changed(self);
    }

    /// Whether "Work offline" is on.
    pub(crate) fn offline(&self) -> bool {
        self.offline
    }

    /// Whether Teams is asked anything: signed in and going.
    pub(crate) fn polling(&self) -> bool {
        self.polling
    }

    /// A test's panic in the list pass, when it asked for one.
    #[cfg(test)]
    pub(crate) fn trip_list(&self) {
        self.hooks.trip();
    }

    /// Whether a sign-in is kept to go on from, for one asking for the meetings' permission.
    #[cfg(test)]
    pub(crate) fn holds_a_resume(&self) -> bool {
        self.resume.is_some()
    }

    /// A test's panic once a meeting's request is answered, when it asked for one.
    #[cfg(test)]
    pub(crate) fn trip_meeting(&self) {
        Hooks::trip_on(&self.hooks.trip_meeting);
    }

    /// Whether a request of `route` may go at `now`, by the limiter. When it may not, the loop is
    /// told when ([`Worker::held`]) and the step is left for a later turn: nothing here sleeps.
    pub(crate) fn may(&mut self, route: Route, now: Instant) -> bool {
        let wait = self.limiter.wait(route, now);
        if wait.is_zero() {
            return true;
        }
        let at = now.checked_add(wait).unwrap_or(now);
        self.held = Some(self.held.map_or(at, |held| held.min(at)));
        false
    }

    /// A request to Graph on `route`, counted by the limiter. Refused for its token (401), the
    /// token is renewed and the request made once more; refused again, or the renewal refused,
    /// it is "sign in again" and nothing more is asked.
    pub(crate) fn request<T>(&mut self, route: Route, now: Instant, call: impl Fn(&TeamsClient) -> Result<T>) -> Result<T> {
        let first = self.ask(route, now, &call);
        let Err(NetError::Auth(_)) = first else { return first };
        log::info!("teams: the access token was refused; renewing it");
        self.renew(now)?;
        let again = self.ask(route, now, &call);
        if let Err(NetError::Auth(_)) = again {
            log::warn!("teams: the renewed token was refused too");
            self.sign_in_again();
        }
        again
    }

    /// One request, counted by the limiter, and in [`Worker::answered`] when Graph answered it.
    fn ask<T>(&mut self, route: Route, now: Instant, call: &impl Fn(&TeamsClient) -> Result<T>) -> Result<T> {
        self.limiter.took(route, now);
        let result = match &self.client {
            Some(client) => call(client),
            None => Err(NetError::Refused("Teams isn't signed in".into())),
        };
        if result.as_ref().err().is_none_or(answer) {
            self.answered = self.answered.saturating_add(1);
        }
        result
    }

    /// A step of `cadence` failed. Busy (429, 503): nothing at all is asked of Teams while its
    /// `Retry-After` runs, then that cadence goes at a slower pace. Anything else: said by its
    /// kind, "Offline" when it's the network, and tried again in a while. A refused token was
    /// dealt with where it was met.
    pub(crate) fn failed(&mut self, cadence: Cadence, what: &str, e: &NetError, now: Instant) {
        if !self.polling {
            return;
        }
        log::warn!("teams: {what} failed: {}", kind(e));
        if busy(e) {
            let wait = self.busy_wait(now);
            self.limiter.throttled(cadence, wait, now);
            return;
        }
        self.pause(e, now);
    }

    /// Graph asked to wait (a 429 or a 503): nothing at all is asked of Teams while its
    /// `Retry-After` runs (an hour at most, 10 s when it says none). That `Retry-After`, for the
    /// cadence that heard it to slow down by.
    pub(crate) fn busy_wait(&mut self, now: Instant) -> Option<u64> {
        let wait = self.client.as_ref().and_then(TeamsClient::retry_after);
        if let Some(until) = now.checked_add(retry_wait(wait)) {
            self.limiter.pause_all(until);
        }
        wait
    }

    /// Nothing is asked for a while after `e`; "Offline" when it's the network.
    pub(crate) fn pause(&mut self, e: &NetError, now: Instant) {
        if of_the_network(e) {
            self.status(Status::Offline);
        }
        self.not_before = now.checked_add(RETRY);
    }

    /// Report where the connection stands, when that changed.
    pub(crate) fn status(&mut self, status: Status) {
        if self.said.as_ref() != Some(&status) {
            self.said = Some(status.clone());
            self.say(teams::Event::Status { status });
        }
    }

    pub(crate) fn say(&self, event: teams::Event) {
        (self.emit)(Event::Teams { event });
    }

    /// Nothing more is asked of Teams: the tokens leave memory, the transfers stop, the meetings'
    /// requests waiting are answered "signed out", the copy stays as it is.
    fn halt(&mut self) {
        self.polling = false;
        self.client = None;
        self.tokens = None;
        self.refresh = None;
        self.renewed = None;
        self.sync = SyncState::default();
        self.backfill.reset();
        self.pictures.halt();
        files::stop(self);
        people::stop(self);
        meetings::stop(self, TeamsMeetingError::NotSignedIn);
        self.signing = None;
        self.resume = None;
        self.held = None;
        self.not_before = None;
    }

    /// An id as the log may say it: 8 hex digits of the SHA-256 of this run's key and the id.
    /// The key is random, made at start and never written, so a hash says nothing to who
    /// doesn't have it, nor from one run to the next.
    pub(crate) fn hashed(&self, id: &str) -> String {
        self.digest(id).iter().take(4).map(|b| format!("{b:02x}")).collect()
    }

    /// The same hash as a number: what the limiter knows a chat by ([`Route::Messages`]).
    pub(crate) fn key_of(&self, id: &str) -> u64 {
        self.digest(id).iter().take(8).fold(0, |n, b| (n << 8) | u64::from(*b))
    }

    fn digest(&self, id: &str) -> [u8; 32] {
        Sha256::new().chain_update(&self.key).chain_update(id.as_bytes()).finalize().into()
    }
}

/// The messages of a read that may be kept, shown and indexed: those with an id. One whose id
/// couldn't be read comes from the reader with an empty one (and can't be shown): nothing is
/// ever kept, listed or indexed under an empty id. Counted in the log, with those that have
/// their id but can't be shown.
pub(crate) fn with_ids(messages: Vec<ChatMessage>) -> Vec<ChatMessage> {
    let read = messages.len();
    let kept: Vec<ChatMessage> = messages.into_iter().filter(|m| !m.id.is_empty()).collect();
    let (nameless, unshowable) = (read.saturating_sub(kept.len()), kept.iter().filter(|m| m.unshowable).count());
    if nameless > 0 || unshowable > 0 {
        log::warn!("teams: of {read} messages read, {nameless} had no id and were left out, {unshowable} can't be shown");
    }
    kept
}

/// A failure as the log may say it: the HTTP status and Graph's error code when that is all it
/// is, else its kind alone. Never an error's own words: they can carry an address, or what a
/// server wrote.
pub(super) fn kind(e: &NetError) -> String {
    match e {
        NetError::Protocol(m) | NetError::Closed(m) if http_status(m) => m.clone(),
        NetError::Io(e) => format!("the network ({:?})", e.kind()),
        NetError::Tls(_) => "the secure connection".into(),
        NetError::Auth(_) => "the sign-in refused".into(),
        NetError::Closed(_) => "the connection closed".into(),
        NetError::Protocol(_) => "an answer that couldn't be read".into(),
        NetError::Store(_) => "the local copy".into(),
        _ => "refused".into(),
    }
}

/// Whether a failure is Graph's answer all the same: an HTTP status (a refusal, read by
/// `http_code`; a 5xx or a 429, which the client makes a `Closed`), or the sign-in refused (401).
fn answer(e: &NetError) -> bool {
    matches!(e, NetError::Auth(_)) || sync::http_code(e).is_some() || matches!(e, NetError::Closed(m) if http_status(m))
}

/// Whether a failure is Graph asking to wait: a 429 or a 503.
pub(super) fn busy(e: &NetError) -> bool {
    matches!(e, NetError::Closed(m) if m.starts_with("HTTP 429") || m.starts_with("HTTP 503"))
}

/// Whether a failure is the network's (no connection, the secure connection, a connection that
/// closed): nothing of Teams can be asked, whatever is asked.
pub(super) fn of_the_network(e: &NetError) -> bool {
    matches!(e, NetError::Io(_) | NetError::Tls(_)) || matches!(e, NetError::Closed(m) if !http_status(m))
}

/// Whether an error's text is only `HTTP <status>` and an error code, as the client writes them.
fn http_status(m: &str) -> bool {
    m.len() <= 80
        && m.strip_prefix("HTTP ").is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'_' | b'-' | b'.')))
}
