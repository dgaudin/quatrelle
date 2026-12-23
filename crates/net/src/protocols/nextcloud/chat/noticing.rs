// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The worker's reading of Nextcloud's notifications: every [`Timing::notes`] (10 seconds), or
//! every [`Timing::notes_pushed`] (5 minutes) while Client Push holds and says when to read sooner
//! ([`Noting::hurry`], `worker/push.rs`), the list is asked for with its ETag, each notification is told what it is (a call that rings or was
//! missed, a mention, a reply, an invitation) and the whole list goes to the engine as
//! [`Event::Notices`] (an empty one too: that is how a ring ends).
//!
//! * The reading has its own wait: a server that is busy (429, 503) slows only the notifications,
//!   the rest of the worker goes on. A network cut or a sign-in gone are the worker's own trouble.
//! * A call rings when its room has a call going on, the notification is from that call (not
//!   before it started, give or take 5 seconds) and is at most a minute old. A date later than the
//!   moment the notification was first seen is taken as that moment, so a server whose clock is
//!   ahead never makes a ring that doesn't end.
//! * A message is read at the server (at most [`MAX_READS`] a turn, more is `Unreadable`), its
//!   answer kept in memory by the notification's id.
//! * A reminder due is told with the list, and the reminders due with it whole (`rooms/pins.rs`).
//! * A notification is `fresh` once: ids announced are kept (the newest [`MAX_ANNOUNCED`]) in the
//!   copy, so that a restart announces nothing twice. Nothing is ever deleted at the server, and
//!   neither the link nor a name is logged.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, NoteKind, Noticed, TalkNote, TalkNotice, TalkRoom};
use quatrelle_model::pim::teams::SetReminder;

use super::Nextcloud;
use super::notes::{NoteMessage, NotesAnswer};
use super::store::MAX_ANNOUNCED;
use super::worker::{Worker, believed, kind};

/// The most messages (and conversations) read at the server in a turn.
const MAX_READS: usize = 20;
/// A list of conversations older than this (seconds) is not trusted for a call: the room is asked for.
const ROOM_AGE: Duration = Duration::from_secs(10);
/// A call rings for this long after its notification, in seconds.
const RING: i64 = 60;
/// A notification may be from a call that began this much (seconds) after it.
const SLACK: i64 = 5;
/// A notification older than this (seconds) is not announced.
const STALE: i64 = 24 * 3_600;
/// When the `notifications` app is missing, the next look.
const MISSING_WAIT: Duration = Duration::from_secs(3_600);

/// What the worker keeps of the notifications.
pub(super) struct Noting {
    /// The login, the user's id until the server says it.
    login: String,
    /// The soonest it is read again.
    pub(super) due: Duration,
    etag: Option<String>,
    /// The wait after a failure of its own.
    delay: Duration,
    /// A list was told since the worker started.
    told: bool,
    /// The app is missing, and said so in the log.
    missing: bool,
    /// The ids announced, oldest first.
    announced: Vec<i64>,
    /// What a message or a room notification is, by id.
    said: BTreeMap<i64, Noticed>,
    /// The thread of a notification's message, by id, when the message alone says it.
    threads: BTreeMap<i64, i64>,
    /// Each notification's date, never later than when it was first seen.
    effective: BTreeMap<i64, i64>,
    /// The list as read last, and what was told of it.
    last: Vec<TalkNote>,
    sent: Vec<Noticed>,
}

impl Noting {
    pub(super) fn new(login: &str, announced: Vec<i64>) -> Noting {
        Noting {
            login: login.to_string(),
            due: Duration::ZERO,
            etag: None,
            delay: Duration::ZERO,
            told: false,
            missing: false,
            announced,
            said: BTreeMap::new(),
            threads: BTreeMap::new(),
            effective: BTreeMap::new(),
            last: Vec::new(),
            sent: Vec::new(),
        }
    }

    /// The reminders due as the list read last says them: room, message (empty when the server
    /// didn't name it) and the time they were set for, as the server writes it.
    pub(super) fn reminders_due(&self) -> Vec<SetReminder> {
        self.last
            .iter()
            .filter_map(|n| match n.kind {
                NoteKind::Reminder { message } => {
                    Some(SetReminder { room: n.token.clone(), message: if message > 0 { message.to_string() } else { String::new() }, at: n.at })
                }
                _ => None,
            })
            .collect()
    }

    /// Read by `at` at the latest, unless the reading waits for the server (busy) or the app is
    /// missing: those waits stand.
    pub(super) fn hurry(&mut self, at: Duration) {
        if self.delay.is_zero() && !self.missing {
            self.due = self.due.min(at);
        }
    }
}

/// What one turn has read and may still read.
#[derive(Default)]
struct Turn {
    messages: usize,
    rooms: usize,
    /// The server said it was busy: nothing more is asked.
    halted: bool,
    fetched: BTreeMap<String, Option<TalkRoom>>,
}

/// What a call notification is, `now` in seconds since 1970 and `room` the conversation as known.
fn call_of(at: i64, now: i64, room: Option<&TalkRoom>) -> Noticed {
    let going = room.is_some_and(|r| r.call && r.call_started > 0 && at >= r.call_started.saturating_sub(SLACK));
    if going && now.saturating_sub(at) <= RING { Noticed::Ringing } else { Noticed::MissedCall }
}

impl Worker {
    /// Read the notifications when it is time.
    pub(super) fn notices(&mut self) {
        let now = self.now();
        if now < self.notes.due {
            return;
        }
        let Some(n) = self.client() else { return };
        self.notes.due = now + self.notes_every();
        match n.talk_notes(self.notes.etag.as_deref()) {
            Ok(NotesAnswer::Same) => {
                self.notes.delay = Duration::ZERO;
                // A ring may have ended by the clock alone.
                if self.notes.sent.contains(&Noticed::Ringing) {
                    self.tell(&n, false);
                }
            }
            Ok(NotesAnswer::Missing) => {
                if !self.notes.missing {
                    log::info!("{}: talk: the server has no notifications app", self.account);
                }
                self.notes.missing = true;
                self.notes.due = now + MISSING_WAIT;
                (self.notes.etag, self.notes.last, self.notes.sent) = (None, Vec::new(), Vec::new());
            }
            Ok(NotesAnswer::Listed { etag, notes }) => {
                (self.notes.delay, self.notes.missing) = (Duration::ZERO, false);
                self.notes.etag = etag;
                self.notes.last = notes;
                self.tell(&n, true);
            }
            Err(NextcloudError::Busy { retry_after }) => self.notes_back_off(retry_after),
            Err(e @ (NextcloudError::Network(_) | NextcloudError::SignIn)) => self.trouble(&e),
            Err(e) => {
                log::info!("{}: talk: the notifications couldn't be read: {}", self.account, kind(&e));
                self.notes_back_off(None);
            }
        }
    }

    /// Wait before reading again: 30 seconds, then twice as long up to 300, and the server's own
    /// `Retry-After` when it is longer. Nothing else of the worker waits.
    fn notes_back_off(&mut self, retry_after: Option<u64>) {
        let t = self.d.timing;
        self.notes.delay = if self.notes.delay.is_zero() { t.back_off } else { self.notes.delay.saturating_mul(2).min(t.back_off_max) };
        self.notes.delay = self.notes.delay.max(believed(retry_after));
        self.notes.due = self.now() + self.notes.delay;
    }

    /// Tell what each notification of the list read last is; sent when the list is new (`listed`)
    /// or what it says has changed.
    fn tell(&mut self, n: &Nextcloud, listed: bool) {
        let unix = self.d.clock.unix();
        let notes = self.notes.last.clone();
        let ids: BTreeSet<i64> = notes.iter().map(|x| x.id).collect();
        self.notes.said.retain(|id, _| ids.contains(id));
        self.notes.threads.retain(|id, _| ids.contains(id));
        self.notes.effective.retain(|id, _| ids.contains(id));
        let mut turn = Turn::default();
        let mut notices = Vec::with_capacity(notes.len());
        for mut note in notes {
            note.at = *self.notes.effective.entry(note.id).or_insert(note.at.min(unix));
            let what = match note.kind {
                NoteKind::Call => self.call_note(n, &note, unix, &mut turn),
                NoteKind::Chat { message, .. } => self.chat_note(n, &note, message, &mut turn),
                NoteKind::Room => Noticed::Invitation,
                NoteKind::Reminder { message } => Noticed::Reminder { message: if message > 0 { message.to_string() } else { String::new() } },
            };
            if let NoteKind::Chat { thread: thread @ None, .. } = &mut note.kind {
                *thread = self.notes.threads.get(&note.id).copied();
            }
            let fresh = !self.notes.announced.contains(&note.id) && unix.saturating_sub(note.at) <= STALE;
            notices.push(TalkNotice { note, what, fresh });
        }
        let sent: Vec<Noticed> = notices.iter().map(|x| x.what.clone()).collect();
        if !listed && sent == self.notes.sent {
            return;
        }
        self.notes.sent = sent;
        let news: Vec<i64> = notices.iter().filter(|x| x.fresh).map(|x| x.note.id).collect();
        let first = !self.notes.told;
        self.notes.told = true;
        self.emit(Event::Notices { account: self.account.clone(), notices, first });
        // The reminders due are what this list says, whole (`rooms/pins.rs`).
        self.tell_reminders();
        if !news.is_empty() {
            self.notes.announced.extend(news);
            let extra = self.notes.announced.len().saturating_sub(MAX_ANNOUNCED);
            self.notes.announced.drain(..extra);
            if let Err(e) = self.copy.set_announced(&self.notes.announced) {
                log::warn!("{}: talk: the copy couldn't be written: {}", self.account, super::worker::short(&e));
            }
        }
    }

    /// A call: rings while its room has the call going on, else it was missed. The room is the
    /// list's, or, when the list is older than [`ROOM_AGE`], asked for.
    fn call_note(&mut self, n: &Nextcloud, note: &TalkNote, unix: i64, turn: &mut Turn) -> Noticed {
        let cached = self.rooms.get(&note.token).map(|r| r.room.clone());
        let listed_at = self.list_due.saturating_sub(self.d.timing.list);
        let stale = self.now().saturating_sub(listed_at) > ROOM_AGE || cached.is_none();
        let room = if !stale {
            cached
        } else if let Some(r) = turn.fetched.get(&note.token) {
            r.clone()
        } else if turn.halted || turn.rooms >= MAX_READS {
            cached
        } else {
            turn.rooms += 1;
            match n.talk_room(&note.token) {
                Ok(r) => {
                    turn.fetched.insert(note.token.clone(), r.clone());
                    r
                }
                Err(e) => {
                    self.read_failed(&e, turn);
                    cached
                }
            }
        };
        call_of(note.at, unix, room.as_ref())
    }

    /// A message: its mention, its reply, or neither, read at the server once per notification.
    fn chat_note(&mut self, n: &Nextcloud, note: &TalkNote, message: i64, turn: &mut Turn) -> Noticed {
        if let Some(said) = self.notes.said.get(&note.id) {
            return said.clone();
        }
        if turn.halted || turn.messages >= MAX_READS {
            return Noticed::Unreadable;
        }
        turn.messages += 1;
        let said = match n.talk_note_message(&note.token, message) {
            Ok(Some(m)) => {
                self.note_thread(note, m.thread);
                self.of_message(m)
            }
            // Gone for good: not asked again.
            Ok(None) => Noticed::Unreadable,
            Err(e) => {
                self.read_failed(&e, turn);
                return Noticed::Unreadable;
            }
        };
        self.notes.said.insert(note.id, said.clone());
        said
    }

    /// The message of `note` was read: it says it is in `thread`, or the notification does. One that
    /// isn't known of its room is asked for, once.
    fn note_thread(&mut self, note: &TalkNote, thread: Option<i64>) {
        if !self.threads.apart {
            return;
        }
        if let Some(thread) = thread {
            self.notes.threads.insert(note.id, thread);
        }
        let named = if let NoteKind::Chat { thread, .. } = note.kind { thread } else { None };
        if named.or(thread).is_some_and(|t| !self.knows_thread(&note.token, t)) {
            self.threads_moved(&note.token);
        }
    }

    /// The user's id on the server (the login until it is read).
    pub(super) fn me(&self) -> String {
        self.user_id.clone().unwrap_or_else(|| self.notes.login.clone())
    }

    fn of_message(&self, m: NoteMessage) -> Noticed {
        let me = self.user_id.as_deref().unwrap_or(&self.notes.login);
        let is_me = |u: &str| u == me;
        if m.everyone || m.mentioned.iter().any(|u| is_me(u)) {
            Noticed::Mention { text: m.text }
        } else if m.parent_actor.as_deref().is_some_and(is_me) {
            Noticed::Reply { text: m.text }
        } else {
            Noticed::Plain
        }
    }

    /// A request for a notification failed: a busy server slows the reading and stops this turn's.
    fn read_failed(&mut self, e: &NextcloudError, turn: &mut Turn) {
        match e {
            NextcloudError::Busy { retry_after } => {
                turn.halted = true;
                self.notes_back_off(*retry_after);
            }
            NextcloudError::Network(_) | NextcloudError::SignIn => {
                turn.halted = true;
                self.trouble(e);
            }
            other => log::info!("{}: talk: a notification couldn't be read: {}", self.account, kind(other)),
        }
    }
}
