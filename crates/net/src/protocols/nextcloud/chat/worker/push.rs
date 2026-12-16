// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Talk worker's hold on Client Push (Nextcloud's notify_push): its channel runs on a thread of
//! its own (`nextcloud/push/channel.rs`) and says what it hears as [`Msg::Push`], named by its
//! generation so that what an old channel says once another took its place is ignored.
//!
//! * `notify_notification` makes the notifications and the list read within [`GATHER_IN`], a burst
//!   once. Every reading the channel brings forward (its signals, its sign-in, its loss) comes at
//!   least [`GATHER`] after the last one it brought, whatever holds the notifications themselves
//!   back (their app missing, the server busy). While the channel holds, the notifications are
//!   read only every [`Timing::notes_pushed`] otherwise (the safety net).
//! * `notify_file` is told ([`Event::FilesChanged`]) at most once every [`GATHER`], a change that
//!   comes sooner told when the second is over.
//! * A channel lost, by the server or the network, makes the notifications read at once and every
//!   10 seconds again; the next channel waits 30 seconds, twice as long after each one that didn't
//!   hold five minutes, up to five minutes. A channel that refuses its token is said refused by
//!   the server, and waits as long. A server that doesn't offer it, or that refuses the token's
//!   request (401 to that request alone: the account's own requests say whether its sign-in
//!   holds, and it is said refused), is asked again after an hour or once the account is started
//!   again; capabilities refused (401) are the account's sign-in to make again.
//! * One channel at a time: a stopped one that may still be opening (a request under way) has
//!   ended before the next opens.
//! * Offline, signed out or stopped, the channel is closed and no longer said to be connected;
//!   back from sleep too, and a new one opens at once.
//! * What the engine is told is where it stands ([`Event::Push`]), when it changes. The log says why
//!   it isn't used, never an address or a token: the channel's news carry neither.

use std::sync::atomic::{AtomicBool, Ordering};

use quatrelle_model::pim::talk::PushState;

use super::*;
use crate::nextcloud::{PushEnd, PushLimits, PushRun, spawn_channel};

/// A wake is read within this: a burst of signals comes together.
pub(crate) const GATHER_IN: Duration = Duration::from_millis(200);
/// At most one reading a wake makes in this, and one change of the files told.
pub(crate) const GATHER: Duration = Duration::from_secs(1);

/// What the worker keeps of Client Push.
#[derive(Default)]
pub(crate) struct Pushing {
    /// What the engine was told last.
    pub(super) told: Option<PushState>,
    /// The channel's number: news of another is ignored.
    pub(super) generation: u64,
    /// The channel running, signed in or opening.
    pub(super) run: Option<PushRun>,
    /// The soonest the next channel opens.
    pub(super) due: Duration,
    /// The wait after the last channel was lost.
    pub(super) delay: Duration,
    /// When the channel running signed in.
    pub(super) connected_at: Option<Duration>,
    /// When the last reading the channel brought forward was set for.
    pub(super) read_at: Option<Duration>,
    /// The soonest the files' change is told again.
    pub(super) files_next: Duration,
    /// The files changed since they were last told.
    pub(super) files_waiting: bool,
    /// A stopped channel's end, raised by its thread: none other opens before.
    pub(super) ending: Option<Arc<AtomicBool>>,
}

impl Drop for Pushing {
    /// The worker ends (its account stopped or removed): so does the channel.
    fn drop(&mut self) {
        if let Some(run) = &self.run {
            run.stop.store(true, Ordering::Release);
        }
    }
}

impl Worker {
    /// How often the notifications are read: every five minutes while the channel holds, every ten
    /// seconds otherwise.
    pub(crate) fn notes_every(&self) -> Duration {
        if self.push.connected_at.is_some() { self.d.timing.notes_pushed } else { self.d.timing.notes }
    }

    /// The end of a pass (the worker neither waits nor is offline): a change of the files that
    /// waited for its second is told, and a channel opened when one is due.
    pub(crate) fn push_turn(&mut self) {
        let now = self.now();
        if self.push.files_waiting && now >= self.push.files_next {
            self.files_changed(now);
        }
        if self.push.run.is_none() && !self.push_ending() && now >= self.push.due {
            self.push_open(now);
        }
    }

    /// A new channel, its news sent to the loop under its own number.
    fn push_open(&mut self, now: Duration) {
        // No sign-in: the worker waits, the channel with it.
        let Some(n) = self.client() else { return };
        self.push.generation = self.push.generation.wrapping_add(1);
        let generation = self.push.generation;
        let t = self.d.timing;
        let limits = PushLimits { open: t.push_open, slice: t.push_slice, silence: t.push_silence };
        let clock = Arc::clone(&self.d.clock);
        let tx = self.tx.clone();
        let tell = Box::new(move |news| tx.send(Msg::Push { generation, news }).is_ok());
        match spawn_channel(n, limits, Box::new(move || clock.now()), tell) {
            Ok(run) => (self.push.run, self.push.connected_at) = (Some(run), None),
            Err(e) => {
                log::warn!("{}: talk: client push's thread didn't start: {:?}", self.account, e.kind());
                self.push.due = now + t.back_off;
            }
        }
    }

    /// What channel `generation` said.
    pub(crate) fn pushed(&mut self, generation: u64, news: PushNews) {
        if generation != self.push.generation {
            return;
        }
        let now = self.now();
        match news {
            PushNews::Connected => {
                self.push.connected_at = Some(now);
                self.push_tell(PushState::Connected);
                // What came before it listened is read now; then every five minutes.
                self.push_read(now, Duration::ZERO, false);
            }
            PushNews::Wake => self.woken(now),
            PushNews::Ended(end) => self.push_ended(end, now),
        }
    }

    /// The channel raised a flag: the worker takes it, and reads or tells what changed.
    fn woken(&mut self, now: Duration) {
        let Some(flags) = self.push.run.as_ref().map(|r| Arc::clone(&r.flags)) else { return };
        if flags.notes.swap(false, Ordering::AcqRel) {
            self.push_read(now, GATHER_IN, true);
        }
        if flags.files.swap(false, Ordering::AcqRel) {
            if now >= self.push.files_next {
                self.files_changed(now);
            } else {
                self.push.files_waiting = true;
            }
        }
    }

    /// The notifications, and with `list` the conversations, read by `now + lead`, though never
    /// sooner than [`GATHER`] after the last reading the channel brought forward: the pace holds
    /// whether or not the notifications themselves can be read sooner (their app missing, the
    /// server busy). A reading already due by then reads this change too, and one the server put
    /// off stays put off.
    fn push_read(&mut self, now: Duration, lead: Duration, list: bool) {
        let at = self.push.read_at.map_or(now + lead, |last| (now + lead).max(last + GATHER));
        let before = (self.notes.due, self.list_due);
        self.notes.hurry(at);
        if list {
            self.list_due = self.list_due.min(at);
        }
        if (self.notes.due, self.list_due) != before {
            self.push.read_at = Some(at);
        }
    }

    fn files_changed(&mut self, now: Duration) {
        (self.push.files_waiting, self.push.files_next) = (false, now + GATHER);
        self.emit(Event::FilesChanged { account: self.account.clone() });
    }

    /// The channel ended: when the next one opens, and what is read meanwhile.
    fn push_ended(&mut self, end: PushEnd, now: Duration) {
        let held = self.push.connected_at.take().map(|at| now.saturating_sub(at));
        self.push.run = None;
        let t = self.d.timing;
        match end {
            PushEnd::NotOffered(why) => {
                if let Some(why) = why {
                    log::info!("{}: talk: client push isn't used: the addresses its server announced are refused ({why:?})", self.account);
                }
                self.push_tell(PushState::NotOffered);
                self.push.due = now + t.push_offer_again;
            }
            PushEnd::Denied => {
                log::info!("{}: talk: client push isn't used for now: its token was refused (401)", self.account);
                self.push_tell(PushState::Refused);
                self.push.due = now + t.push_offer_again;
            }
            PushEnd::SignIn => {
                self.trouble(&NextcloudError::SignIn);
                // Not asked again before the hour, unless the account is started again.
                self.push.due = now + t.push_offer_again;
            }
            PushEnd::Refused | PushEnd::NoToken | PushEnd::Lost | PushEnd::Silent | PushEnd::Stopped | PushEnd::Panicked => {
                if end == PushEnd::Panicked {
                    log::warn!("{}: talk: client push's channel failed unexpectedly", self.account);
                }
                if held.is_some() {
                    self.push_read(now, Duration::ZERO, false);
                }
                self.push_wait(held, now);
                // A channel that turned its token down says so: what is wrong is the server's.
                self.push_tell(if end == PushEnd::Refused { PushState::Refused } else { PushState::Reconnecting });
            }
        }
    }

    /// The next channel's wait, the last one lost (after holding for `held`, if it signed in):
    /// 30 seconds, twice as long after each one that didn't hold five minutes, up to five minutes.
    fn push_wait(&mut self, held: Option<Duration>, now: Duration) {
        let t = self.d.timing;
        self.push.delay = if held.is_some_and(|h| h >= t.notes_pushed) || self.push.delay.is_zero() {
            t.back_off
        } else {
            self.push.delay.saturating_mul(2).min(t.back_off_max)
        };
        self.push.due = now + self.push.delay;
    }

    /// Stop the channel, if one runs: what it says from now on is ignored, and no other opens
    /// before its thread has ended (it may be in a request that has yet to end). One that held
    /// leaves the notifications to be read at once, as they were before it.
    pub(crate) fn push_stop(&mut self) {
        if self.push.connected_at.take().is_some() {
            let now = self.now();
            self.notes.hurry(now);
        }
        if let Some(run) = self.push.run.take() {
            run.stop.store(true, Ordering::Release);
            self.push.ending = Some(run.done);
        }
        self.push.generation = self.push.generation.wrapping_add(1);
    }

    /// A stopped channel's thread hasn't ended yet. Its last news, ignored, wakes the loop.
    fn push_ending(&self) -> bool {
        self.push.ending.as_ref().is_some_and(|done| !done.load(Ordering::Acquire))
    }

    /// Offline, signed out or back from sleep: the channel is stopped, and no longer said to be
    /// connected. One that ran (signed in or opening) is lost: the next waits as after any loss.
    pub(super) fn push_lost_for_now(&mut self) {
        if self.push.run.is_some() {
            let now = self.now();
            let held = self.push.connected_at.map(|at| now.saturating_sub(at));
            self.push_wait(held, now);
        }
        self.push_stop();
        if self.push.told == Some(PushState::Connected) {
            self.push_tell(PushState::Reconnecting);
        }
    }

    /// The engine started the account again: it forgot where the channel stands, and a channel
    /// that waited opens at once.
    pub(super) fn push_started(&mut self, now: Duration) {
        if let Some(state) = self.push.told {
            self.emit(Event::Push { account: self.account.clone(), state });
        }
        if self.push.run.is_none() {
            (self.push.due, self.push.delay) = (now, Duration::ZERO);
        }
    }

    /// When the loop looks at the channel next, if it has to.
    pub(super) fn push_due(&self) -> Option<Duration> {
        // A stopped channel that hasn't ended wakes the loop when it does.
        let open = (self.push.run.is_none() && !self.offline && !self.push_ending()).then_some(self.push.due);
        let files = self.push.files_waiting.then_some(self.push.files_next);
        match (open, files) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn push_tell(&mut self, state: PushState) {
        if self.push.told != Some(state) {
            self.push.told = Some(state);
            self.emit(Event::Push { account: self.account.clone(), state });
        }
    }

    /// A channel is opening, and hasn't said yet whether it holds, or a stopped one hasn't ended:
    /// news are to come (tests wait for them).
    #[cfg(test)]
    pub(crate) fn push_opening(&self) -> bool {
        (self.push.run.is_some() && self.push.connected_at.is_none()) || self.push_ending()
    }
}
