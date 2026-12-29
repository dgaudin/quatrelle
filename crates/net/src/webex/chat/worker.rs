// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Webex worker: one thread that keeps the spaces and the messages of whoever is signed in, and
//! answers the engine's jobs ([`quatrelle_model::pim::webex::Job`]) with events.
//!
//! * One request at a time, and one thing at a turn: what the person did, then the open space, the
//!   list, what moved, the names, the first copy ([`TURNS`], in that order). Each turn makes one
//!   request at most, and the jobs that came meanwhile are heard before the next.
//! * Every request goes through [`Worker::ask`], which counts it ([`super::pace`]) and draws from a
//!   failure what it says of the connection: Webex asked to wait, it can't be reached (30 seconds, twice
//!   as long each time, up to 5 minutes), the sign-in is over. Nothing is asked before that wait ends; nor
//!   at all once Webex refused the sign-in, until a new start says that the person signed in.
//! * Time is a deadline the loop looks at, never a sleep, and comes from an injected [`Clock`] with
//!   the cadences in [`Timing`], so that a test never waits. A clock that jumped (the computer slept)
//!   asks again at once.
//! * Whose sign-in it is is asked first, once a start, and again when the keychain has another that wasn't
//!   made here: with someone else's (a crash between the two, a keychain put back), nothing of the copy goes
//!   anywhere and nothing comes in it.
//! * A file goes up or down on a thread of its own, which reports by [`Msg::File`].
//! * Every event says the start it is of ([`Job::Start`]'s `run`).
//! * The log says counts, statuses and hashes, never a name, a title, a text or an id.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use quatrelle_model::pim::talk::PreviewAnswer;
use quatrelle_model::pim::teams::{FileOutcome, FileWhy, NotCreated, Status};
use quatrelle_model::pim::webex::{COPY_UNWRITTEN, Event, Job, WHOSE_UNKNOWN, WebexMe};
use quatrelle_store::Store;

use super::api::{Api, ApiError};
use super::pace::Pace;
use super::store::{Copy, Opened, short};
use super::{files, outbox, people, sync};
pub(crate) use crate::nextcloud::chat_worker::{Clock, System};
use crate::webex::access::{SharedAccess, locked};
use crate::worker::connect::fenced;

/// The soonest the loop looks again when a turn says it has something due.
const MIN_WAKE: Duration = Duration::from_millis(50);

/// How many times in a row the copy may refuse what is going out before it is said.
const UNWRITTEN: u32 = 3;

/// How the worker reports: the start an event is of, and the event.
pub(crate) type Emit = Arc<dyn Fn(u64, Event) + Send + Sync>;

/// The cadences.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Between two readings of the list, and of the open space's last page.
    pub(crate) list: Duration,
    pub(crate) open: Duration,
    /// Between two readings of the whole list.
    pub(crate) whole: Duration,
    /// How long a space's members are taken for known.
    pub(crate) members: Duration,
    /// The first wait after a failure, and the longest.
    pub(crate) back_off: Duration,
    pub(crate) back_off_max: Duration,
    /// Between a send whose answer was lost and the look for it.
    pub(crate) check: Duration,
    /// A turn of the loop that took longer than this by the wall clock: the computer slept.
    pub(crate) sleep_gap: Duration,
    /// The longest the loop sleeps.
    pub(crate) idle: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            list: Duration::from_secs(15),
            open: Duration::from_secs(5),
            whole: Duration::from_secs(600),
            members: Duration::from_secs(3_600),
            back_off: Duration::from_secs(30),
            back_off_max: Duration::from_secs(300),
            check: Duration::from_secs(5),
            sleep_gap: Duration::from_secs(120),
            idle: Duration::from_secs(30),
        }
    }
}

/// What the worker is given.
#[derive(Clone)]
pub(crate) struct Deps {
    pub(crate) store: Store,
    pub(crate) emit: Emit,
    /// The API's address: [`crate::webex::API`], or a test's.
    pub(crate) api: String,
    /// The sign-in, shared with the meetings.
    pub(crate) access: SharedAccess,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) timing: Timing,
    /// Whether what isn't listed isn't there: `assumed::ABSENCE_IS_PROOF`, or a test's.
    pub(crate) absence_proves: bool,
    /// Where a file opened without a place chosen is saved, when it isn't the user's folder of files
    /// handed to other applications (the tests').
    pub(crate) files_dir: Option<std::path::PathBuf>,
}

/// What the loop is handed.
pub(crate) enum Msg {
    Job(Job),
    /// Working offline: nothing is asked while it is on.
    Offline(bool),
    /// What a file's thread says.
    File(files::FileNews),
}

/// The pool's hold on a worker.
pub(crate) struct Handle {
    tx: Sender<Msg>,
    pub(crate) me: WebexMe,
}

impl Handle {
    /// Hand a job over; `false` when the worker has ended.
    pub(crate) fn submit(&self, job: Job) -> bool {
        self.tx.send(Msg::Job(job)).is_ok()
    }

    pub(crate) fn work_offline(&self, on: bool) {
        let _ = self.tx.send(Msg::Offline(on));
    }
}

/// What a turn came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// It did something, a request at most: the loop begins again from the first turn.
    Worked,
    /// Nothing to do now; it has something in that long, when it says.
    Idle(Option<Duration>),
}

/// What each turn of the loop looks at, the most pressing first.
const TURNS: [fn(&mut Worker) -> Turn; 7] =
    [outbox::turn, people::turn, sync::open_turn, sync::turn, files::turn, people::names_turn, sync::first_turn];

pub(crate) struct Worker {
    pub(super) d: Deps,
    /// The start its events are of.
    pub(super) run: u64,
    pub(super) me: WebexMe,
    pub(super) api: Api,
    pub(super) copy: Copy,
    pub(super) pace: Pace,
    /// To itself, from the threads it starts.
    pub(super) tx: Sender<Msg>,
    pub(super) offline: bool,
    /// The space open, and whether the window has the focus.
    pub(super) open: Option<String>,
    pub(super) focused: bool,
    /// Whether the sign-in is `me`'s; none: not asked yet.
    pub(super) theirs: Option<bool>,
    /// Where the connection stands, and what was last said.
    stands: Option<(Status, Option<i64>)>,
    status: Option<(Status, Option<i64>)>,
    /// How many times in a row the copy didn't take what is going out, so that it doesn't go.
    unwritten: u32,
    blocked_until: Duration,
    /// Webex no longer takes the sign-in: nothing is asked until a new start.
    over: bool,
    /// The last sign-in found in the keychain that wasn't put there here, once Webex is asked whose it is.
    asked_about: Option<u64>,
    delay: Duration,
    last_unix: i64,
    /// How far Webex's clock is ahead of this computer's, in seconds, by its last answer that said the
    /// time; none: it never did.
    ahead: Option<i64>,
    /// How many requests Webex answered.
    pub(super) answers: u64,
    pub(super) sync: sync::Syncing,
    pub(super) outbox: outbox::Outbox,
    pub(super) files: files::Files,
    pub(super) people: people::People,
}

impl Worker {
    /// A worker for `me` over the copy that is theirs.
    pub(crate) fn new(d: Deps, run: u64, me: &WebexMe, tx: Sender<Msg>) -> Result<(Worker, Opened), String> {
        let (copy, opened) =
            Copy::open(d.store.clone(), me).map_err(|e| format!("The copy of the conversations couldn't be opened: {}", short(&e)))?;
        let api = Api::new(&d.api, d.access.clone(), &me.id);
        let w = Worker {
            d,
            run,
            me: me.clone(),
            api,
            copy,
            pace: Pace::default(),
            tx,
            offline: false,
            open: None,
            focused: false,
            theirs: None,
            stands: None,
            status: None,
            unwritten: 0,
            blocked_until: Duration::ZERO,
            over: false,
            asked_about: None,
            delay: Duration::ZERO,
            last_unix: 0,
            ahead: None,
            answers: 0,
            sync: Default::default(),
            outbox: Default::default(),
            files: Default::default(),
            people: Default::default(),
        };
        Ok((w, opened))
    }

    pub(super) fn emit(&self, e: Event) {
        (self.d.emit)(self.run, e);
    }

    pub(super) fn now(&self) -> Duration {
        self.d.clock.now()
    }

    /// Seconds since 1970.
    pub(super) fn unix(&self) -> i64 {
        self.d.clock.unix()
    }

    /// `every` as things are: longer while Webex asked to wait lately.
    pub(super) fn slowed(&self, every: Duration) -> Duration {
        every.saturating_mul(self.pace.slowdown(self.now()))
    }

    /// Start from the copy: what the disk has is told before anything is asked.
    pub(crate) fn begin(&mut self) {
        self.last_unix = self.unix();
        sync::begin(self);
        outbox::begin(self);
    }

    // ---- the loop ----

    /// What is due, now, one thing of it; how long until something is (zero: at once).
    pub(crate) fn work(&mut self) -> Duration {
        self.woke();
        let idle = self.d.timing.idle;
        if self.offline || self.theirs == Some(false) {
            return idle;
        }
        if self.theirs.is_none() {
            return match self.blocked() {
                Some(blocked) => blocked.clamp(MIN_WAKE, idle),
                None => self.know_whose(),
            };
        }
        let mut wait = idle;
        for turn in TURNS {
            if let Some(blocked) = self.blocked() {
                files::held_up(self);
                return blocked.clamp(MIN_WAKE, idle);
            }
            match turn(self) {
                Turn::Worked => return Duration::ZERO,
                Turn::Idle(Some(due)) => wait = wait.min(due),
                Turn::Idle(None) => {}
            }
        }
        wait.max(MIN_WAKE)
    }

    /// Whose sign-in it is asked, before anything else: someone else's is waited out until a new start.
    /// Nothing else is asked until it is known: whatever it failed by is said, and waited out.
    fn know_whose(&mut self) -> Duration {
        match self.asking(Api::whose) {
            Ok(id) => {
                self.answered();
                let theirs = id == self.me.id;
                self.theirs = Some(theirs);
                if !theirs {
                    log::warn!("webex: signed in as someone else than the copy is kept for: nothing is asked");
                    self.set_status(Status::SignInAgain, None);
                }
            }
            Err(e) if e == ApiError::SignIn || e.may_pass() => self.trouble(&e),
            Err(e) => {
                log::warn!("webex: it isn't known whose the sign-in is: {}", e.kind());
                self.back_off();
                let again = self.unix().saturating_add(secs(self.delay));
                match e {
                    ApiError::Forbidden => self.set_status(Status::SignInAgain, None),
                    _ => self.set_status(Status::Failed { why: WHOSE_UNKNOWN.into() }, Some(again)),
                }
            }
        }
        Duration::ZERO
    }

    /// How long nothing is asked, whatever is due; none: ask.
    pub(super) fn blocked(&self) -> Option<Duration> {
        if self.over {
            return Some(Duration::MAX);
        }
        let now = self.now();
        let told = locked(&self.api.access).paused(self.unix()).map_or(Duration::ZERO, Duration::from_secs);
        let wait = self.blocked_until.saturating_sub(now).max(told).max(self.pace.may_ask(now).unwrap_or_default());
        Some(wait).filter(|w| !w.is_zero())
    }

    /// One request, counted, and what it says of the connection.
    pub(super) fn ask<T>(&mut self, ask: impl FnOnce(&mut Api) -> Result<T, ApiError>) -> Result<T, ApiError> {
        let r = self.asking(ask);
        match &r {
            Ok(_) => self.answered(),
            Err(e) => self.trouble(e),
        }
        r
    }

    /// [`Worker::ask`], for what writes, or what one space alone may refuse (its members): an answer lost, or
    /// a server's trouble (5xx), is that request's alone. Whether Webex can be reached, the next reading says.
    pub(super) fn tell<T>(&mut self, ask: impl FnOnce(&mut Api) -> Result<T, ApiError>) -> Result<T, ApiError> {
        let r = self.asking(ask);
        match &r {
            Ok(_) => self.answered(),
            Err(e @ (ApiError::Unconfirmed | ApiError::Damaged)) => log::warn!("webex: what was written got no answer: {}", e.kind()),
            Err(e @ ApiError::Refused(_)) => log::warn!("webex: a request failed, and says nothing of the others: {}", e.kind()),
            Err(e) => self.trouble(e),
        }
        r
    }

    fn asking<T>(&mut self, ask: impl FnOnce(&mut Api) -> Result<T, ApiError>) -> Result<T, ApiError> {
        self.pace.asked(self.now());
        let before = self.api.client.date();
        let r = ask(&mut self.api);
        if let Some(date) = self.api.client.date().filter(|date| Some(*date) != before) {
            self.ahead = Some(date.saturating_sub(self.unix()));
        }
        r
    }

    /// Webex's time now, in milliseconds since 1970, by what its last answers said and the time gone by
    /// since; this computer's, if it never said.
    pub(super) fn server_ms(&self) -> i64 {
        self.unix().saturating_add(self.ahead.unwrap_or(0)).saturating_mul(1_000)
    }

    /// Webex's time at `ms`, a time of this computer's (both in milliseconds since 1970), by how far apart
    /// they are now.
    pub(super) fn webex_ms(&self, ms: i64) -> i64 {
        ms.saturating_add(self.ahead.unwrap_or(0).saturating_mul(1_000))
    }

    /// Whether Webex ever said its time: else [`Worker::server_ms`] may be far from it.
    pub(super) fn timed(&self) -> bool {
        self.ahead.is_some()
    }

    /// Webex answered: no more waiting, and the connection is told to be up again. Its first listing
    /// says it is, which `sync` tells.
    fn answered(&mut self) {
        self.answers = self.answers.saturating_add(1);
        self.delay = Duration::ZERO;
        let down = matches!(self.stands, Some((Status::Offline | Status::SignInAgain | Status::Failed { .. }, _) | (Status::UpToDate, Some(_))));
        if down {
            self.set_status(Status::UpToDate, None);
        }
    }

    /// What a request that failed, here or on a file's thread, says of the connection.
    pub(super) fn trouble(&mut self, e: &ApiError) {
        if matches!(e, ApiError::Forbidden | ApiError::Gone | ApiError::TooLong) {
            // Webex answered, about that thing alone.
            return self.answered();
        }
        log::warn!("webex: a request failed: {}", e.kind());
        match e {
            ApiError::Busy { retry_after } => {
                let (now, unix) = (self.now(), self.unix());
                self.pace.busy(*retry_after, now);
                let wait = self.pace.may_ask(now).unwrap_or_default();
                locked(&self.api.access).pause(wait.as_secs(), unix);
                self.set_status(Status::UpToDate, Some(unix.saturating_add(secs(wait))));
            }
            // Whose it is now is asked in a moment, before anything else; once: refused then, it is as any.
            ApiError::SignIn if self.another_found() => {
                self.theirs = None;
                self.blocked_until = self.now().saturating_add(MIN_WAKE);
            }
            ApiError::SignIn => {
                // A keychain that gives nothing may only be locked: it is read again, and Webex isn't asked. And
                // a sign-in it renews and refuses at once is its own trouble: asked again, seldom.
                let access = locked(&self.api.access);
                self.over = !access.empty() && !access.stands(&self.me.id);
                drop(access);
                self.back_off();
                self.set_status(Status::SignInAgain, None);
            }
            e if e.may_pass() => {
                self.back_off();
                self.set_status(Status::Offline, Some(self.unix().saturating_add(secs(self.delay))));
            }
            _ => self.answered(),
        }
    }

    /// Whether the keychain has a sign-in that wasn't put there here, and that Webex wasn't asked about yet.
    fn another_found(&mut self) -> bool {
        let found = locked(&self.api.access).replaced().filter(|found| self.asked_about != Some(*found));
        self.asked_about = found.or(self.asked_about);
        found.is_some()
    }

    /// Wait before asking again: 30 seconds, then twice as long, up to 5 minutes.
    fn back_off(&mut self) {
        let t = self.d.timing;
        self.delay = if self.delay.is_zero() { t.back_off } else { self.delay.saturating_mul(2).min(t.back_off_max) };
        self.blocked_until = self.now().saturating_add(self.delay);
    }

    /// Nothing holds the next request back but the pace and the wait Webex asked for.
    fn ask_at_once(&mut self) {
        (self.blocked_until, self.delay) = (Duration::ZERO, Duration::ZERO);
        sync::ask_at_once(self);
    }

    /// The computer slept if the wall clock went on far past what a turn takes: ask again at once.
    fn woke(&mut self) {
        let unix = self.unix();
        let gap = unix.saturating_sub(self.last_unix);
        if self.last_unix != 0 && gap > secs(self.d.timing.sleep_gap) {
            log::info!("webex: back from sleep, asking again");
            self.ask_at_once();
        }
        self.last_unix = unix;
    }

    /// Where the connection stands, said when it changes; `again`: when Webex is asked next, in Unix
    /// seconds, when that is waited for.
    pub(super) fn set_status(&mut self, status: Status, again: Option<i64>) {
        self.stands = Some((status, again));
        self.say_status();
    }

    /// The copy took what is going out as it was to be written (`done`), or didn't: that it doesn't, time
    /// after time, is said in the connection's stead, as nothing goes until it does.
    pub(super) fn wrote(&mut self, done: bool) {
        self.unwritten = if done { 0 } else { self.unwritten.saturating_add(1) };
        self.say_status();
    }

    fn say_status(&mut self) {
        let now = match &self.stands {
            _ if self.unwritten >= UNWRITTEN => (Status::Failed { why: COPY_UNWRITTEN.into() }, None),
            Some(stands) => stands.clone(),
            // Only the copy's trouble was said so far, and it is over.
            None if self.status.is_some() => (Status::UpToDate, None),
            None => return,
        };
        if self.status.as_ref() != Some(&now) {
            self.status = Some(now.clone());
            self.emit(Event::Status { status: now.0, again: now.1 });
        }
    }

    fn set_offline(&mut self, on: bool) {
        self.offline = on;
        if on {
            self.set_status(Status::Offline, None);
        } else {
            (self.stands, self.status) = (None, None);
            self.ask_at_once();
            if self.over || self.theirs == Some(false) {
                self.set_status(Status::SignInAgain, None);
            }
        }
    }

    // ---- what it is handed ----

    /// One thing the loop was handed; `false`: the worker is to end.
    pub(crate) fn hear(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Job(Job::Stop { forget, .. }) => {
                if forget {
                    delete_copy(&self.d.store, &self.me);
                }
                return false;
            }
            Msg::Job(job) => fenced(|| self.job(job)),
            Msg::Offline(on) => fenced(|| self.set_offline(on)),
            Msg::File(news) => fenced(|| files::heard(self, news)),
        };
        true
    }

    fn job(&mut self, job: Job) {
        match job {
            // Signed in again, or the settings read anew: the same person's (the pool sees to it).
            Job::Start { run, client_id, me } => {
                locked(&self.api.access).integration(&client_id);
                (self.run, self.me, self.theirs, self.over) = (run, me, None, false);
                (self.stands, self.status) = (None, None);
                self.ask_at_once();
                self.begin();
            }
            Job::Stop { .. } => {}
            Job::Open { chat, focused } => {
                (self.open, self.focused) = (chat, focused);
                sync::opened(self);
            }
            Job::Shown { chats } => sync::shown(self, chats),
            Job::Older { chat, before } => sync::older(self, &chat, before),
            Job::Mark { chat, mark } => sync::mark(self, &chat, mark),
            Job::Keep { chat, setting } => sync::keep(self, &chat, &setting),
            Job::People { ask, query } => people::search(self, ask, query),
            Job::File { chat, message, attachment, to, unscanned } => files::fetch(self, files::Wanted { chat, message, attachment, to, unscanned }),
            Job::Preview { chat, message, attachment } => files::show(self, chat, &message, attachment),
            job @ (Job::Send { .. } | Job::Edit { .. } | Job::Delete { .. } | Job::Retry { .. } | Job::Discard { .. } | Job::StartDirect { .. }) => {
                outbox::job(self, job);
            }
        }
    }

    /// The loop of the worker's thread.
    pub(crate) fn run(mut self, rx: &Receiver<Msg>) {
        self.begin();
        loop {
            let wait = fenced(|| self.work()).unwrap_or_else(|| {
                log::error!("webex: a turn failed unexpectedly");
                self.back_off();
                self.d.timing.back_off
            });
            let mut next = match rx.recv_timeout(wait) {
                Ok(msg) => Some(msg),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            while let Some(msg) = next {
                if !self.hear(msg) {
                    return;
                }
                next = rx.try_recv().ok();
            }
        }
    }
}

/// Whole seconds, as a date counts them.
fn secs(d: Duration) -> i64 {
    i64::try_from(d.as_secs()).unwrap_or(i64::MAX)
}

/// The copy kept for `me` deleted.
pub(crate) fn delete_copy(store: &Store, me: &WebexMe) {
    if let Err(e) = Copy::delete_in(store, me) {
        log::warn!("webex: a copy couldn't be deleted: {}", short(&e));
    }
}

/// The answer to a job that nothing here will make: what waits for one is told "not now", and what was
/// written that it wasn't kept, so that its writer has it still.
pub(crate) fn unanswered(job: &Job) -> Option<Event> {
    match job {
        Job::Send { .. } | Job::Edit { .. } | Job::Delete { .. } => Some(outbox::unkept(job)),
        Job::People { ask, .. } => Some(Event::People { ask: *ask, people: Vec::new(), failed: true }),
        // Nothing was made: what was typed stays to be sent again.
        Job::StartDirect { local, .. } => Some(Event::Started { local: local.clone(), result: Err(NotCreated::Offline) }),
        Job::File { chat, message, attachment, .. } => {
            let outcome = FileOutcome::Failed { why: FileWhy::Offline, code: None };
            Some(Event::File { chat: chat.clone(), message: message.clone(), attachment: attachment.clone(), outcome })
        }
        Job::Preview { chat, attachment, .. } => {
            Some(Event::Preview { chat: chat.clone(), attachment: attachment.clone(), answer: PreviewAnswer::Later })
        }
        _ => None,
    }
}

/// A worker's thread and its hold: the work to run on a thread named `webex-chat` (so that the pool
/// starts it where it counts its threads), and the handle that feeds it. `lock` is held for the worker's
/// life: another one waits for it to end. `offline`: nothing is asked until told otherwise, the first
/// question of all included. The sign-in is left to that thread: whoever renews it holds it, for minutes
/// when Webex doesn't answer, and this is called on the window's.
pub(crate) fn start(
    d: Deps,
    run: u64,
    client_id: String,
    me: WebexMe,
    lock: Arc<Mutex<()>>,
    offline: bool,
) -> (Handle, impl FnOnce() + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    let handle = Handle { tx: tx.clone(), me: me.clone() };
    let work = move || {
        let _own = lock.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut run, mut client_id, mut offline) = (run, client_id, offline);
        loop {
            locked(&d.access).integration(&client_id);
            match Worker::new(d.clone(), run, &me, tx.clone()) {
                Ok((mut w, _)) => {
                    if offline {
                        w.set_offline(true);
                    }
                    return w.run(&rx);
                }
                Err(why) => (d.emit)(run, Event::Status { status: Status::Failed { why }, again: None }),
            }
            match without_a_copy(&d, run, &me, &mut offline, &rx) {
                Some(next) => (run, client_id) = next,
                None => return,
            }
        }
    };
    (handle, work)
}

/// The copy can't be opened: nothing is asked of Webex nor kept, and whoever hands something over is told
/// so, until a new start (its number, and its integration), which tries again; none: the worker is to end.
fn without_a_copy(d: &Deps, run: u64, me: &WebexMe, offline: &mut bool, rx: &Receiver<Msg>) -> Option<(u64, String)> {
    loop {
        match rx.recv().ok()? {
            Msg::Job(Job::Start { run, client_id, .. }) => return Some((run, client_id)),
            Msg::Job(Job::Stop { forget, .. }) => {
                if forget {
                    delete_copy(&d.store, me);
                }
                return None;
            }
            Msg::Job(job) => {
                if let Some(event) = unanswered(&job) {
                    (d.emit)(run, event);
                }
            }
            Msg::Offline(on) => *offline = on,
            Msg::File(_) => {}
        }
    }
}
