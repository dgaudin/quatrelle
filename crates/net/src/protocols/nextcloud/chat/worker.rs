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
//!   only when they changed; a room of more than a hundred is read once when it opens, and one that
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
//! * Client Push (Nextcloud's notify_push), when the server offers it, says at once that the
//!   notifications or the files changed (`worker/push.rs`): the notifications and the list are read
//!   within the second, and only every [`Timing::notes_pushed`] otherwise while it holds.
//! * A message that has expired goes from the copy when its time comes (`reading/expiring.rs`).
//! * The jobs are handed out in `worker/jobs.rs`, one arm for each.
//! * The log says counts and statuses, never a name, a text or a token.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{AvatarLook, Event, Job, TalkInvitation, split_row_id, valid_token};
use quatrelle_model::pim::teams::Status;
use quatrelle_store::Store;

pub(crate) use super::files::Tries;
use super::noticing::Noting;
use super::outbox::OutRecord;
use super::rooms::{Joining, Pending, Reminders, Watch};
use super::store::{Copy, Identity, Opened, RoomRecord};
use super::{Nextcloud, Page, ServerClock};
use crate::nextcloud::PushNews;
use crate::worker::connect::fenced;
use push::Pushing;

mod jobs;
mod listing;
mod push;
#[cfg(test)]
mod push_tests;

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
    /// Between two readings of the notifications while Client Push holds: the safety net.
    pub(crate) notes_pushed: Duration,
    /// Client Push's channel: the longest its opening takes, the slice each read waits (how soon
    /// a stop is seen), the silence after which it is opened again, and how long a server that
    /// doesn't offer it is left before it is asked again.
    pub(crate) push_open: Duration,
    pub(crate) push_slice: Duration,
    pub(crate) push_silence: Duration,
    pub(crate) push_offer_again: Duration,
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
            notes_pushed: Duration::from_secs(300),
            push_open: Duration::from_secs(20),
            push_slice: Duration::from_secs(1),
            push_silence: Duration::from_secs(600),
            push_offer_again: Duration::from_secs(3_600),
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
    /// What was shared and isn't known to have gone, whichever worker sent it (`files/tries.rs`).
    pub(crate) tries: Tries,
}

/// What the loop is handed.
pub(crate) enum Msg {
    Job(Job),
    /// Working offline: nothing is asked while it is on.
    Offline(bool),
    /// A transfer ended: its place is free.
    Transferred,
    /// Files shared together went, or didn't (`files/parcel.rs`).
    Parcel(super::files::ParcelNews),
    /// An avatar's fetch ended (`files/avatars.rs`).
    Avatar {
        room: String,
        version: String,
        /// What it is, and its bytes when it is an image.
        result: Result<(AvatarLook, Vec<u8>), NextcloudError>,
    },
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
    /// Client Push's channel said something; `generation` names the channel.
    Push {
        generation: u64,
        news: PushNews,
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
    /// How its waits stand for how far everyone has read.
    pub(super) mark: super::reading::Mark,
}

/// The wait in flight.
pub(super) struct Poll {
    pub(super) generation: u64,
    pub(super) started: Duration,
    /// It said how far everyone had read, so that another value ends it.
    pub(super) for_mark: bool,
}

pub(crate) struct Worker {
    pub(super) d: Deps,
    pub(super) account: String,
    /// Goes with the worker: how a transfer knows that nobody hears how it went.
    pub(super) alive: Arc<()>,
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
    /// Those refused as they came: told, and not in the outbox.
    pub(super) not_taken: Vec<OutRecord>,
    /// Those the server breaks on, which wait by themselves.
    pub(super) stalls: super::outbox::Stalls,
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
    /// The soonest what has expired is looked for again, after the copy couldn't be written.
    pub(super) expire_after: Duration,
    /// What time it is on the server, which dates the ends, and how far it was last said to be.
    pub(super) server_clock: Arc<ServerClock>,
    pub(super) ahead_told: i64,
    /// Client Push's channel.
    pub(super) push: Pushing,
    /// The last value wanted of each room's settings, until the server has it (`rooms/pending.rs`).
    pub(super) pending: Pending,
    /// The rooms whose pinned messages are to be read, and the reminders set from here
    /// (`rooms/pins.rs`).
    pub(super) pins_asked: BTreeSet<String>,
    pub(super) reminders: Reminders,
    /// The people waiting to be added to a room (`rooms/members.rs`).
    pub(super) joining: Joining,
    /// The polls the window shows (`gestures/polls.rs`).
    pub(super) ballots: super::gestures::Ballots,
    /// The sounds being fetched (`files/voice.rs`).
    pub(super) listening: super::files::Listening,
    /// The files shared together that wait for their turn (`files/parcel.rs`).
    pub(super) parcels: super::files::Parcels,
    /// The avatars being fetched (`files/avatars.rs`).
    pub(super) avatars: super::files::Avatars,
    /// When the messages to be sent later are read again (`outbox/later.rs`).
    pub(super) laters: super::outbox::Laters,
    /// The rooms' threads, kept apart from their messages or not (`reading/threads.rs`).
    pub(super) threads: super::reading::Threads,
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
        let pending = Pending::load(&copy);
        let reminders = Reminders::load(&copy, d.clock.unix());
        let local = d.clock.clone();
        let server_clock = Arc::new(ServerClock::new(move || local.unix(), copy.ahead()));
        let w = Worker {
            d,
            account: account.to_string(),
            alive: Arc::default(),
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
            not_taken: Vec::new(),
            stalls: Default::default(),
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
            expire_after: Duration::ZERO,
            server_clock,
            ahead_told: 0,
            push: Pushing::default(),
            pending,
            pins_asked: BTreeSet::new(),
            reminders,
            joining: Default::default(),
            ballots: Default::default(),
            listening: Default::default(),
            parcels: Default::default(),
            avatars: Default::default(),
            laters: Default::default(),
            threads: Default::default(),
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
        self.rooms = self.copy.rooms().into_iter().map(|r| (r.room.token.clone(), r)).collect();
        self.tell_ahead();
        self.expiring();
        let mut records: Vec<&RoomRecord> = self.rooms.values().collect();
        records.sort_by(|a, b| b.room.last_activity.cmp(&a.room.last_activity).then_with(|| a.room.token.cmp(&b.room.token)));
        if !records.is_empty() {
            let rooms = records.iter().map(|r| r.room.clone()).collect();
            self.emit(Event::Rooms { account: self.account.clone(), rooms, invitations: Vec::new(), full: true });
            for rec in records.iter().filter(|r| !r.pages.is_empty()).take(START_ROOMS) {
                let messages = self.listed_of_room(&rec.room.token, self.copy.newest_page(rec));
                self.emit(Event::Messages {
                    account: self.account.clone(),
                    room: rec.room.token.clone(),
                    messages,
                    older: false,
                    more_before: rec.more_before,
                });
            }
        }
        self.load_outbox();
        self.tell_reminders();
        let now = self.now();
        (self.list_due, self.full_due, self.last_unix) = (now, now, self.d.clock.unix());
    }

    // ---- the loop ----

    /// What is due, now; how long until something is.
    pub(crate) fn work(&mut self) -> Duration {
        let now = self.now();
        self.woke(now);
        self.again = false;
        self.expiring();
        self.adding_stalled();
        self.parcels_turn();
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
            self.prove_mark();
        }
        if !self.blocked() {
            self.watching();
        }
        if !self.blocked() {
            self.pins();
        }
        if !self.blocked() {
            self.adding();
        }
        if !self.blocked() {
            self.ballots();
        }
        if !self.blocked() {
            self.laters_turn();
        }
        if !self.blocked() {
            self.threads_turn();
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
        if !self.blocked() {
            self.push_turn();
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
            // The channel slept too: stopped, no longer said to be connected, and a new one at
            // once (once the one stopped has ended).
            self.push_lost_for_now();
            (self.push.due, self.push.delay) = (now, Duration::ZERO);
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
        if let Some(poll) = self.ballots_due() {
            due = due.min(poll);
        }
        if let Some(later) = self.laters_due() {
            due = due.min(later);
        }
        if let Some(threads) = self.threads_due() {
            due = due.min(threads);
        }
        if let Some(settle) = self.settle_due() {
            due = due.min(settle);
        }
        for other in [self.push_due(), self.stall_due()].into_iter().flatten() {
            due = due.min(other);
        }
        due = due.max(self.blocked_until);
        if let Some(end) = self.expiry_due() {
            due = due.min(end);
        }
        due.saturating_sub(now).clamp(MIN_WAKE, self.d.timing.idle)
    }

    pub(crate) fn set_offline(&mut self, on: bool) {
        self.offline = on;
        if on {
            self.poll = None;
            self.set_status(Status::Offline);
            self.push_lost_for_now();
        } else {
            let now = self.now();
            (self.list_due, self.blocked_until, self.delay, self.poll_next) = (now, Duration::ZERO, Duration::ZERO, now);
            (self.watch.own_due, self.watch.beat_due, self.watch.delay) = (now, now, Duration::ZERO);
            // Client Push's next channel keeps the wait its loss set (`push_lost_for_now`).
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
        self.stalls.answered();
        self.delay = Duration::ZERO;
        // Before what came is told: it ends by the server's time.
        self.tell_ahead();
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
            NextcloudError::SignIn => {
                self.set_status(Status::SignInAgain);
                self.push_lost_for_now();
            }
            NextcloudError::Refused { status, .. } if *status >= 500 => {}
            other => self.set_status(Status::Failed { why: other.to_string() }),
        }
        self.back_off(None);
    }

    /// The client, or why there is none (no sign-in: told, and waited on).
    pub(super) fn client(&mut self) -> Option<Nextcloud> {
        match (self.d.connect)() {
            Some(n) => {
                let n = n.with_clock(self.server_clock.clone());
                Some(match &self.user_id {
                    Some(id) => n.with_user_id(id),
                    None => n,
                })
            }
            None => {
                self.set_status(Status::SignInAgain);
                self.push_lost_for_now();
                self.back_off(None);
                None
            }
        }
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
            // What waited for its place goes at the turn that follows.
            Msg::Transferred => true,
            Msg::Parcel(news) => {
                if fenced(|| self.parcel_news(news)).is_none() {
                    self.back_off(None);
                }
                true
            }
            Msg::Avatar { room, version, result } => {
                if fenced(|| self.avatar_came(room, version, result)).is_none() {
                    self.back_off(None);
                }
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
            Msg::Push { generation, news } => {
                if fenced(|| self.pushed(generation, news)).is_none() {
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
/// starts it where it counts its threads), and the handle that feeds it. `threads`: they are kept
/// apart ([`Job::Start`]). `lock` is held for the worker's life: another worker of the same copy waits for it to end.
pub(crate) fn start(
    d: Deps,
    account: &str,
    (base, user): (&str, &str),
    threads: bool,
    lock: Arc<Mutex<()>>,
) -> (Handle, impl FnOnce() + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    let handle = Handle { tx: tx.clone(), base: base.to_string(), user: user.to_string() };
    let (account, base, user) = (account.to_string(), base.to_string(), user.to_string());
    let work = move || {
        let _own = lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let emit = d.emit.clone();
        match Worker::new(d, &account, &base, &user, tx) {
            Ok((mut w, _)) => {
                w.threads_apart(threads);
                w.run(&rx);
            }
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
