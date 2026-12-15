// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Talk worker: one thread per account that keeps the account's rooms and the messages of the
//! room open, and answers the engine's jobs ([`quatrelle_model::pim::talk::Job`]) with events.
//!
//! * It starts from its copy (`store.rs`): the rooms and the last page of the newest rooms come
//!   from the disk before any request. The first listing is not news; what comes after is.
//! * The list of rooms is read every [`Timing::list`] (what changed since the last, `modifiedSince`)
//!   and whole every [`Timing::full`] (a room not in it is gone). Between two listings, at most
//!   [`CATCH_UP`] rooms whose activity is past the copy are read for what is new.
//! * The room open is waited on (long polling), on a thread of its own so that a job is never
//!   heard late; one wait at a time, [`MAX_POLLS`] in flight at most (a room just left may still be
//!   answering). Nothing is copied in the background: the last page when a room is opened, the
//!   pages before it when the user goes up.
//! * The open room's participants (and their status) are read every [`Timing::people`], and told
//!   only when they changed; a room of more than a hundred isn't read for its dots, and one that
//!   can't be listed has none.
//! * The user's own status is read every [`Timing::beat`] and told when it changes, and the
//!   heartbeat says the user is there (never over a status they chose): see `rooms/own.rs`.
//! * Messages are sent one at a time, in order (`outbox.rs`); a send whose answer was lost is looked
//!   for by its reference before it is sent again. Only [`Job::MarkRead`] moves the read marker.
//! * Time is a deadline the loop looks at, never a sleep, and comes from an injected [`Clock`]
//!   with the cadences in [`Timing`] so that a test never waits. A server that is busy (429, 503), a
//!   network that is cut or a sign-in that is gone slows everything down: the wait doubles from 30
//!   to 300 seconds, longer if the server's `Retry-After` is, and nothing is asked before it ends.
//!   A clock that jumped (the computer slept) lists again at once, and a message is announced once
//!   whichever way it came.
//! * The log says counts and statuses, never a name, a text or a token.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, Job, MAX_ROOMS, TalkInvitation, TalkRoom, split_row_id, valid_token};
use quatrelle_model::pim::teams::Status;
use quatrelle_store::Store;

use super::files::Wanted;
use super::noticing::Noting;
use super::outbox::OutRecord;
use super::rooms::Watch;
use super::store::{Copy, Identity, Opened, RoomRecord};
use super::{Nextcloud, Page};
use crate::worker::connect::fenced;

/// The rooms of the copy whose last page is told at the start, the most recently active first.
const START_ROOMS: usize = 10;
/// The most rooms caught up between two waits.
pub(super) const CATCH_UP: usize = 4;
/// The most waits in flight: the open room's, and one of a room just left.
pub(super) const MAX_POLLS: usize = 2;
/// The most a `Retry-After` is believed, in seconds.
const MAX_RETRY_AFTER: u64 = 3_600;
/// The soonest the loop looks again.
const MIN_WAKE: Duration = Duration::from_millis(50);

/// How the worker reports: the pool's sink in the app, a list in the tests.
pub(crate) type Emit = Arc<dyn Fn(Event) + Send + Sync>;
/// What makes the client of the server, signed in with what the keychain keeps (`None`: no
/// sign-in); asked again for every request, so a sign-in made since is used.
pub(crate) type Connect = Arc<dyn Fn() -> Option<Nextcloud> + Send + Sync>;

/// The time, as the worker sees it.
pub(crate) trait Clock: Send + Sync {
    /// Since some start; only differences are used.
    fn now(&self) -> Duration;
    /// Seconds since 1970: a jump past what the loop's own turns take means the computer slept.
    fn unix(&self) -> i64;
}

/// The system's clock.
pub(crate) struct System(Instant);

impl System {
    pub(crate) fn new() -> System {
        System(Instant::now())
    }
}

impl Clock for System {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn unix(&self) -> i64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    }
}

/// The cadences.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// Between two listings of what changed.
    pub(crate) list: Duration,
    /// Between two whole listings.
    pub(crate) full: Duration,
    /// The first wait after a failure, and the longest.
    pub(crate) back_off: Duration,
    pub(crate) back_off_max: Duration,
    /// How long the server may hold a wait, in seconds.
    pub(crate) wait: u32,
    /// Between two readings of the open room's participants.
    pub(crate) people: Duration,
    /// Between two heartbeats, and two readings of the user's own status.
    pub(crate) beat: Duration,
    /// Between two readings of the notifications.
    pub(crate) notes: Duration,
    /// The soonest a wait that came back empty is made again.
    pub(crate) poll_gap: Duration,
    /// A turn of the loop that took longer than this by the wall clock: the computer slept.
    pub(crate) sleep_gap: Duration,
    /// The longest the loop sleeps.
    pub(crate) idle: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            list: Duration::from_secs(30),
            full: Duration::from_secs(300),
            back_off: Duration::from_secs(30),
            back_off_max: Duration::from_secs(300),
            wait: 30,
            people: Duration::from_secs(60),
            beat: Duration::from_secs(300),
            notes: Duration::from_secs(10),
            poll_gap: Duration::from_secs(1),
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
    pub(crate) connect: Connect,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) timing: Timing,
    /// Where a file opened without a place chosen is saved, when it isn't the user's folder of
    /// files handed to other apps (the tests').
    pub(crate) files_dir: Option<std::path::PathBuf>,
}

/// What the loop is handed.
pub(crate) enum Msg {
    Job(Job),
    /// Working offline: nothing is asked while it is on.
    Offline(bool),
    /// A preview's fetch ended (`files/previews.rs`).
    Previewed {
        room: String,
        file: String,
        result: Result<Vec<u8>, NextcloudError>,
    },
    /// A wait of a room ended.
    Polled {
        generation: u64,
        token: String,
        result: Result<Page, NextcloudError>,
    },
}

/// The pool's hold on a worker.
pub(crate) struct Handle {
    tx: Sender<Msg>,
    pub(crate) base: String,
    pub(crate) user: String,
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

/// The room open, and where its reading stands.
pub(super) struct OpenRoom {
    pub(super) token: String,
    /// Its messages are read up to now.
    pub(super) loaded: bool,
    /// The server keeps its messages from the user for now (412): not waited on.
    pub(super) lobby: bool,
    /// Its newest page was read once more and the copy's older versions replaced.
    pub(super) repaired: bool,
}

/// The wait in flight.
pub(super) struct Poll {
    pub(super) generation: u64,
    pub(super) started: Duration,
}

pub(crate) struct Worker {
    pub(super) d: Deps,
    pub(super) account: String,
    pub(super) copy: Copy,
    pub(super) tx: Sender<Msg>,
    pub(super) rooms: BTreeMap<String, RoomRecord>,
    pub(super) status: Option<Status>,
    /// The copy has never been listed: the first listing makes no news.
    pub(super) fresh: bool,
    /// Where `modifiedSince` goes on from; none until the first listing.
    pub(super) since: Option<i64>,
    pub(super) list_due: Duration,
    pub(super) full_due: Duration,
    pub(super) blocked_until: Duration,
    pub(super) delay: Duration,
    pub(super) last_unix: i64,
    pub(super) offline: bool,
    pub(super) open: Option<OpenRoom>,
    pub(super) pending_read: BTreeMap<String, i64>,
    pub(super) older: Vec<(String, i64)>,
    /// Rooms to read now, whatever their activity says (a message was just sent there).
    pub(super) dirty: BTreeSet<String>,
    pub(super) outbox: Vec<OutRecord>,
    pub(super) next_seq: u64,
    pub(super) invites: Vec<TalkInvitation>,
    pub(super) invite_count: u32,
    pub(super) poll: Option<Poll>,
    pub(super) polls: Arc<AtomicUsize>,
    /// The files going up or down.
    pub(super) transfers: Arc<AtomicUsize>,
    /// The previews of shared images, asked for and under way.
    pub(super) previews: super::files::Previews,
    pub(super) poll_gen: u64,
    /// The user's own id on the server, once read (the login stands in until then).
    pub(super) user_id: Option<String>,
    /// The soonest it is asked for again.
    pub(super) user_id_due: Duration,
    pub(super) poll_next: Duration,
    /// More is waiting than a turn does.
    pub(super) again: bool,
    /// The notifications of the server.
    pub(super) notes: Noting,
    /// What is watched of the open room's participants.
    pub(super) watch: Watch,
    /// Messages the server worded for the reader that may read differently later.
    pub(super) unsettled: Vec<super::reading::Unsettled>,
}

/// The token a job's room names: a token, or a row's id.
pub(super) fn token_of(room: &str) -> Option<String> {
    if valid_token(room) { Some(room.to_string()) } else { split_row_id(room).map(|(_, t)| t.to_string()) }
}

/// `retry_after` seconds, as far as they're believed.
pub(super) fn believed(retry_after: Option<u64>) -> Duration {
    Duration::from_secs(retry_after.unwrap_or(0).min(MAX_RETRY_AFTER))
}

impl Worker {
    /// A worker for `base` and `user` over the copy that is theirs.
    pub(crate) fn new(d: Deps, account: &str, base: &str, user: &str, tx: Sender<Msg>) -> Result<(Worker, Opened), String> {
        let who = Identity { base: base.to_string(), user: user.to_string() };
        let (copy, opened) =
            Copy::open(d.store.clone(), &who).map_err(|e| format!("The copy of the conversations couldn't be opened: {}", short(&e)))?;
        let notes = Noting::new(user, copy.announced());
        let w = Worker {
            d,
            account: account.to_string(),
            copy,
            tx,
            rooms: BTreeMap::new(),
            status: None,
            fresh: true,
            since: None,
            list_due: Duration::ZERO,
            full_due: Duration::ZERO,
            blocked_until: Duration::ZERO,
            delay: Duration::ZERO,
            last_unix: 0,
            offline: false,
            open: None,
            pending_read: BTreeMap::new(),
            older: Vec::new(),
            dirty: BTreeSet::new(),
            outbox: Vec::new(),
            next_seq: 1,
            invites: Vec::new(),
            invite_count: 0,
            poll: None,
            polls: Arc::new(AtomicUsize::new(0)),
            transfers: Arc::new(AtomicUsize::new(0)),
            previews: Default::default(),
            poll_gen: 0,
            user_id: None,
            user_id_due: Duration::ZERO,
            poll_next: Duration::ZERO,
            again: false,
            notes,
            watch: Watch::default(),
            unsettled: Vec::new(),
        };
        Ok((w, opened))
    }

    pub(super) fn emit(&self, e: Event) {
        (self.d.emit)(e);
    }

    pub(super) fn now(&self) -> Duration {
        self.d.clock.now()
    }

    /// Start from the copy: what the disk has is told before anything is asked.
    pub(crate) fn begin(&mut self) {
        self.fresh = !self.copy.listed();
        let mut records = self.copy.rooms();
        records.sort_by(|a, b| b.room.last_activity.cmp(&a.room.last_activity).then_with(|| a.room.token.cmp(&b.room.token)));
        if !records.is_empty() {
            let rooms = records.iter().map(|r| r.room.clone()).collect();
            self.emit(Event::Rooms { account: self.account.clone(), rooms, invitations: Vec::new(), full: true });
            for rec in records.iter().filter(|r| !r.pages.is_empty()).take(START_ROOMS) {
                let messages = self.copy.newest_page(rec);
                self.emit(Event::Messages {
                    account: self.account.clone(),
                    room: rec.room.token.clone(),
                    messages,
                    older: false,
                    more_before: rec.more_before,
                });
            }
        }
        self.rooms = records.into_iter().map(|r| (r.room.token.clone(), r)).collect();
        self.load_outbox();
        let now = self.now();
        (self.list_due, self.full_due, self.last_unix) = (now, now, self.d.clock.unix());
    }

    // ---- the loop ----

    /// What is due, now; how long until something is.
    pub(crate) fn work(&mut self) -> Duration {
        let now = self.now();
        self.woke(now);
        self.again = false;
        if !self.offline && now >= self.blocked_until {
            self.pass();
        }
        self.next_wake()
    }

    /// Who the user is on the server, read once signed in and told to the engine: their files and
    /// the author of their messages are named by it. A server that doesn't say (or says something
    /// unusable) leaves the login in its place; it is asked again at each listing's pace.
    fn learn_user_id(&mut self) {
        let now = self.now();
        if self.user_id.is_some() || now < self.user_id_due {
            return;
        }
        self.user_id_due = now + self.d.timing.list;
        let Some(n) = self.client() else { return };
        match n.user_id() {
            Ok(id) => {
                self.user_id = Some(id.clone());
                self.emit(Event::UserId { account: self.account.clone(), id });
            }
            // A network cut, a server busy or a sign-in gone slow everything down, as for any request.
            Err(e @ (NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn)) => self.trouble(&e),
            Err(e) => log::info!("{}: talk: the user's id isn't known: {}", self.account, kind(&e)),
        }
    }

    pub(super) fn pass(&mut self) {
        self.learn_user_id();
        if self.blocked() {
            return;
        }
        self.sends();
        if self.blocked() {
            return;
        }
        self.reads();
        if !self.blocked() {
            self.list();
        }
        if !self.blocked() {
            self.notices();
        }
        if !self.blocked() {
            self.people();
        }
        if !self.blocked() {
            self.watching();
        }
        if !self.blocked() {
            self.open_room();
        }
        if !self.blocked() {
            self.repair_open();
        }
        if !self.blocked() {
            self.history();
        }
        if !self.blocked() {
            self.catch_up();
        }
        if !self.blocked() {
            self.settling();
        }
        if !self.blocked() {
            self.start_poll();
        }
    }

    pub(super) fn blocked(&self) -> bool {
        self.now() < self.blocked_until
    }

    /// The computer slept if the wall clock went on far past what a turn takes: ask again at once.
    pub(super) fn woke(&mut self, now: Duration) {
        let unix = self.d.clock.unix();
        let gap = unix.saturating_sub(self.last_unix);
        if self.last_unix != 0 && gap > i64::try_from(self.d.timing.sleep_gap.as_secs()).unwrap_or(i64::MAX) {
            log::info!("{}: talk: back from sleep, listing again", self.account);
            (self.list_due, self.blocked_until, self.delay, self.poll_next, self.poll) = (now, Duration::ZERO, Duration::ZERO, now, None);
            // The heartbeat goes at once too, whatever the last one was.
            (self.watch.own_due, self.watch.beat_due, self.watch.delay) = (now, now, Duration::ZERO);
        }
        self.last_unix = unix;
    }

    pub(super) fn next_wake(&self) -> Duration {
        if self.again {
            return MIN_WAKE;
        }
        let now = self.now();
        let mut due = self.list_due.min(self.full_due).min(self.notes.due).min(self.watch.own_due.min(self.watch.beat_due));
        if self.open.as_ref().is_some_and(|o| o.loaded && !o.lobby) && self.poll.is_none() {
            due = due.min(self.poll_next);
        }
        if self.watched().is_some() {
            due = due.min(self.watch.people_due);
        }
        if let Some(settle) = self.settle_due() {
            due = due.min(settle);
        }
        due = due.max(self.blocked_until);
        due.saturating_sub(now).clamp(MIN_WAKE, self.d.timing.idle)
    }

    pub(crate) fn set_offline(&mut self, on: bool) {
        self.offline = on;
        if on {
            self.poll = None;
            self.set_status(Status::Offline);
        } else {
            let now = self.now();
            (self.list_due, self.blocked_until, self.delay, self.poll_next) = (now, Duration::ZERO, Duration::ZERO, now);
            (self.watch.own_due, self.watch.beat_due, self.watch.delay) = (now, now, Duration::ZERO);
            self.status = None;
        }
    }

    // ---- what the server says of itself ----

    pub(super) fn set_status(&mut self, status: Status) {
        if self.status.as_ref() != Some(&status) {
            self.status = Some(status.clone());
            self.emit(Event::Status { account: self.account.clone(), status });
        }
    }

    /// A request went through: no more waiting, and the connection is told to be up again (once
    /// the first listing has been made: the status says nothing before it).
    pub(super) fn succeeded(&mut self) {
        self.delay = Duration::ZERO;
        if self.since.is_some() && self.status.as_ref().is_some_and(|s| *s != Status::UpToDate) {
            self.set_status(Status::UpToDate);
        }
    }

    /// Wait before asking again: 30 seconds, then twice as long up to 300, and the server's own
    /// `Retry-After` when it is longer.
    pub(super) fn back_off(&mut self, retry_after: Option<u64>) {
        let t = self.d.timing;
        self.delay = if self.delay.is_zero() { t.back_off } else { self.delay.saturating_mul(2).min(t.back_off_max) };
        self.delay = self.delay.max(believed(retry_after));
        self.blocked_until = self.now() + self.delay;
    }

    /// What a request that failed says of the connection; waits before the next.
    pub(super) fn trouble(&mut self, e: &NextcloudError) {
        log::warn!("{}: talk: a request failed: {}", self.account, kind(e));
        match e {
            NextcloudError::Busy { retry_after } => return self.back_off(*retry_after),
            NextcloudError::Network(_) => self.set_status(Status::Offline),
            NextcloudError::SignIn => self.set_status(Status::SignInAgain),
            NextcloudError::Refused { status, .. } if *status >= 500 => {}
            other => self.set_status(Status::Failed { why: other.to_string() }),
        }
        self.back_off(None);
    }

    /// The client, or why there is none (no sign-in: told, and waited on).
    pub(super) fn client(&mut self) -> Option<Nextcloud> {
        match (self.d.connect)() {
            Some(n) => Some(match &self.user_id {
                Some(id) => n.with_user_id(id),
                None => n,
            }),
            None => {
                self.set_status(Status::SignInAgain);
                self.back_off(None);
                None
            }
        }
    }

    // ---- the jobs ----

    /// A job of the engine; `false`: the worker is to end.
    pub(crate) fn job(&mut self, job: Job) -> bool {
        match job {
            Job::Start { .. } => {
                // Gone on with: ask now.
                let now = self.now();
                (self.list_due, self.blocked_until, self.delay) = (now, Duration::ZERO, Duration::ZERO);
            }
            Job::Stop { forget, .. } => {
                if forget {
                    let _ = Copy::delete_in(&self.d.store, self.copy.account());
                }
                return false;
            }
            // Whether the window has the focus no longer matters to the server: the heartbeat says
            // the user is there.
            Job::Open { room, .. } => self.open_job(room.as_deref().and_then(token_of)),
            Job::Older { room, before, .. } => {
                if let Some(token) = token_of(&room) {
                    self.older.retain(|(t, _)| *t != token);
                    self.older.push((token, before));
                }
            }
            Job::OpenAt { room, message, .. } => self.open_at_job(&room, message),
            Job::Send { room, local, text, reply_to, .. } => self.send_job(&room, local, text, reply_to),
            Job::Change { room, local, what, text, .. } => self.change_job(&room, local, what, text),
            Job::Revise { local, text, .. } => self.revise_job(&local, text),
            Job::Reactors { room, message, ask, .. } => self.reactors_job(&room, message, ask),
            Job::Retry { local, .. } => self.retry_job(&local),
            Job::Discard { local, .. } => self.discard_job(&local),
            Job::MarkRead { room, last, .. } => {
                if let Some(token) = token_of(&room) {
                    let at = self.pending_read.entry(token).or_insert(0);
                    *at = (*at).max(last);
                }
            }
            Job::Create { ask, name, .. } => self.create_job(ask, &name),
            Job::Invitation { id, accept, .. } => self.invitation_job(id, accept),
            Job::Download { ask, room, path, name, to, size, .. } => self.download_job(Wanted { ask, room, path, name, to, size }),
            Job::Attach { room, ask, file, .. } => self.attach_job(&room, ask, file),
            Job::Preview { room, file, .. } => self.preview_job(&room, &file),
            Job::Mentions { room, ask, search, .. } => self.mentions_job(&room, ask, &search),
            Job::Own { .. } => self.own_job(),
            Job::SetStatus { ask, change, .. } => self.set_status_job(ask, change),
            Job::Predefined { ask, .. } => self.predefined_job(ask),
            Job::Idle { away, .. } => self.idle_job(away),
            Job::Search { ask, term, here, cursor, .. } => self.search_job(ask, &term, here.as_deref(), cursor.as_deref()),
        }
        true
    }

    pub(super) fn open_job(&mut self, token: Option<String>) {
        let Some(token) = token else {
            self.open = None;
            self.poll = None;
            return;
        };
        if self.open.as_ref().is_some_and(|o| o.token == token) {
            return;
        }
        self.open = Some(OpenRoom { token: token.clone(), loaded: false, lobby: false, repaired: false });
        self.poll = None;
        self.poll_next = self.now();
        // Another room's participants are read at once, and told again.
        (self.watch.people_due, self.watch.last) = (self.now(), None);
        // What the disk has, at once.
        if let Some(rec) = self.rooms.get(&token) {
            let messages = self.copy.newest_page(rec);
            if !messages.is_empty() {
                self.emit(Event::Messages { account: self.account.clone(), room: token, messages, older: false, more_before: rec.more_before });
            }
        }
    }

    // ---- the list ----

    pub(super) fn list(&mut self) {
        let now = self.now();
        if now < self.list_due && now < self.full_due {
            return;
        }
        let full = now >= self.full_due || self.since.is_none();
        let Some(n) = self.client() else { return };
        // Reading never shows the user as online: the heartbeat does (`rooms/own.rs`).
        match n.talk_rooms(if full { None } else { self.since }, false) {
            Err(e) => self.trouble(&e),
            Ok(got) => {
                self.succeeded();
                self.took_list(&n, got.rooms, got.modified_before, got.invitations, full);
            }
        }
    }

    pub(super) fn took_list(&mut self, n: &Nextcloud, rooms: Vec<TalkRoom>, modified_before: Option<i64>, invitations: u32, full: bool) {
        let now = self.now();
        self.list_due = now + self.d.timing.list;
        if full {
            self.full_due = now + self.d.timing.full;
        }
        let first = self.fresh;
        let listed: BTreeSet<String> = rooms.iter().map(|r| r.token.clone()).collect();
        let newest_activity = rooms.iter().map(|r| r.last_activity).max().unwrap_or(0);
        let cut = rooms.len() >= MAX_ROOMS;
        let (mut changed, mut records) = (Vec::new(), Vec::new());
        for room in rooms {
            match self.rooms.get_mut(&room.token) {
                Some(rec) if rec.room == room => {}
                Some(rec) => {
                    rec.room = room.clone();
                    records.push(rec.clone());
                    changed.push(room);
                }
                None => {
                    let mut rec = RoomRecord::new(room.clone());
                    if first {
                        rec.seen_activity = room.last_activity;
                    }
                    records.push(rec.clone());
                    self.rooms.insert(room.token.clone(), rec);
                    changed.push(room);
                }
            }
        }
        // A room the whole list doesn't have is gone (unless the list was cut short or empty).
        let gone: Vec<String> =
            if full && !cut && !listed.is_empty() { self.rooms.keys().filter(|t| !listed.contains(*t)).cloned().collect() } else { Vec::new() };
        if let Err(e) = self.copy.put_rooms(&records) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        if first && self.copy.set_listed().is_ok() {
            self.fresh = false;
        }
        let invites_changed = invitations != self.invite_count;
        if invites_changed || (full && invitations > 0) {
            if invitations == 0 {
                self.invites.clear();
            } else if let Ok(all) = n.talk_invitations() {
                self.invites = all;
            }
            self.invite_count = invitations;
        }
        self.since = Some(modified_before.filter(|t| *t > 0).unwrap_or_else(|| self.since.unwrap_or(0).max(newest_activity)));
        if full || !changed.is_empty() || invites_changed {
            let rooms = if full { self.room_list() } else { changed };
            self.emit(Event::Rooms { account: self.account.clone(), rooms, invitations: self.invites.clone(), full });
        }
        for token in gone {
            self.forget_room(&token);
        }
        self.set_status(Status::UpToDate);
    }

    /// Every room, the most recently active first.
    pub(super) fn room_list(&self) -> Vec<TalkRoom> {
        let mut all: Vec<TalkRoom> = self.rooms.values().map(|r| r.room.clone()).collect();
        all.sort_by(|a, b| b.last_activity.cmp(&a.last_activity).then_with(|| a.token.cmp(&b.token)));
        all
    }

    /// A room that is gone: out of the copy, told, and what waited on it ended.
    pub(super) fn gone(&mut self, token: &str) {
        self.forget_room(token);
        self.room_left(token);
    }

    pub(super) fn forget_room(&mut self, token: &str) {
        self.rooms.remove(token);
        if let Err(e) = self.copy.remove_room(token) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.pending_read.remove(token);
        self.dirty.remove(token);
        self.unsettled.retain(|u| !u.is_in(token));
        self.older.retain(|(t, _)| t != token);
        if self.open.as_ref().is_some_and(|o| o.token == token) {
            self.open = None;
            self.poll = None;
        }
        self.emit(Event::Gone { account: self.account.clone(), room: token.to_string() });
    }

    /// Whether a wait is in flight (tests wait for it).
    #[cfg(test)]
    pub(crate) fn waiting(&self) -> bool {
        self.polls.load(std::sync::atomic::Ordering::SeqCst) > 0
    }

    /// The loop of the worker's thread.
    pub(crate) fn run(mut self, rx: &Receiver<Msg>) {
        self.begin();
        loop {
            let wait = fenced(|| self.work()).unwrap_or_else(|| {
                log::error!("{}: talk: a turn failed unexpectedly", self.account);
                self.back_off(None);
                self.d.timing.back_off
            });
            let msg = match rx.recv_timeout(wait) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            if !self.hear(msg) {
                return;
            }
        }
    }

    /// One thing the loop was handed; `false`: the worker is to end.
    pub(crate) fn hear(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Job(job) => fenced(|| self.job(job)).unwrap_or(true),
            Msg::Offline(on) => {
                self.set_offline(on);
                true
            }
            Msg::Previewed { room, file, result } => {
                if fenced(|| self.previewed(room, file, result)).is_none() {
                    self.back_off(None);
                }
                true
            }
            Msg::Polled { generation, token, result } => {
                if fenced(|| self.polled(generation, &token, result)).is_none() {
                    self.back_off(None);
                }
                true
            }
        }
    }
}

/// How an error of the copy reads in the log: no path.
pub(super) fn short(e: &quatrelle_store::StoreError) -> String {
    match e {
        quatrelle_store::StoreError::Io { source, .. } => format!("{:?}", source.kind()),
        _ => "damaged".to_string(),
    }
}

/// How an error of the server reads in the log: no word of its own.
pub(super) fn kind(e: &NextcloudError) -> String {
    match e {
        NextcloudError::Refused { status, .. } => format!("refused {status}"),
        NextcloudError::Busy { .. } => "busy".into(),
        NextcloudError::Network(_) => "network".into(),
        NextcloudError::SignIn => "sign-in".into(),
        _ => "failed".into(),
    }
}

/// A worker's thread and its hold: the work to run on a thread named `talk` (so that the pool
/// starts it where it counts its threads), and the handle that feeds it. `lock` is held for the
/// worker's life: another worker of the same copy waits for it to end.
pub(crate) fn start(d: Deps, account: &str, base: &str, user: &str, lock: Arc<Mutex<()>>) -> (Handle, impl FnOnce() + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    let handle = Handle { tx: tx.clone(), base: base.to_string(), user: user.to_string() };
    let (account, base, user) = (account.to_string(), base.to_string(), user.to_string());
    let work = move || {
        let _own = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let emit = d.emit.clone();
        match Worker::new(d, &account, &base, &user, tx) {
            Ok((w, _)) => w.run(&rx),
            Err(why) => emit(Event::Status { account, status: Status::Failed { why } }),
        }
    };
    (handle, work)
}

/// The copy of `base` and `user` deleted, when no worker has it open.
pub(crate) fn forget(store: &Store, base: &str, user: &str) {
    if let Err(e) = Copy::delete_in(store, &super::store::account_name(base, user)) {
        log::warn!("talk: a copy couldn't be deleted: {}", short(&e));
    }
}
