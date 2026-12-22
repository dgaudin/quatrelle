// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! A call that rings: what Nextcloud's notifications say of a call going on ([`Noticed::Ringing`]),
//! kept by the engine and told to the window as changes ([`RingChange`]): it shows a bar and plays
//! the call sound while a ring runs.
//!
//! One ring at a time for the whole session, whichever account it is of; the others wait their
//! turn ([`WAITING_MAX`] at most). A ring lasts [`RING_SECS`] at most, counted from the clock (a
//! computer that slept finds it over). It stops when its notification is gone from the server's
//! list, when its room has no call any more, when the user joins or ignores it, and at the end of
//! the time. When it ends by the call ending or the time, the notification still there and the user
//! having done nothing, it is a missed call, announced like one. Ignoring (or joining) is
//! remembered: the same notification never rings again.
//!
//! What is hostile here: a stranger can call a public room again and again. A conversation rings at
//! most once in [`RING_AGAIN_SECS`], the notes already rung, ignored or turned down are
//! remembered ([`DONE_MAX`] of them, the oldest forgotten), and the address handed to the browser
//! is built from the room's token and the account's own server, never taken from the notification.

use quatrelle_model::pim::talk::{NoteKind, Noticed, TalkNotice, valid_token};

use super::*;

/// A ring lasts this many seconds at most.
const RING_SECS: i64 = 45;
/// A conversation rings once in this many seconds.
const RING_AGAIN_SECS: i64 = 60;
/// The most calls waiting for the one ringing to be over.
const WAITING_MAX: usize = 5;
/// The most notifications remembered as done with.
const DONE_MAX: usize = 500;
/// The most conversations remembered as having rung.
const RUNG_MAX: usize = 200;

/// A call ringing, for the window's bar and the sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkRing {
    /// The conversation's row id.
    pub chat: String,
    pub account: String,
    /// The notification's id on the server.
    pub note: i64,
    /// Who calls, on one line (the room's name when the server doesn't say).
    pub caller: String,
    /// The caller is a guest: the window says so after the name.
    pub guest: bool,
    /// The room's name; none for a one-to-one conversation.
    pub chat_name: Option<String>,
    /// When it came, in Unix seconds.
    pub since: i64,
    /// The desktop is told (notifications on, the server asks to tell): a call under "do not
    /// disturb" shows only in the window's bar.
    pub desktop: bool,
    /// The call sound plays (the desktop is told and the sound is on).
    pub sound: bool,
}

/// What the window does about the ring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingChange {
    /// This ring begins: the call notification and the sound.
    Start(TalkRing),
    /// A second call comes while one rings: a desktop notification without the sound; its bar waits.
    Waiting(TalkRing),
    /// The ring of this conversation is over.
    Stop { chat: String },
}

/// A ring and what the missed-call announcement needs of it.
struct Ring {
    ring: TalkRing,
    /// The server asked to tell the user.
    should_notify: bool,
}

/// The rings, as the engine keeps them.
#[derive(Default)]
pub(super) struct Ringing {
    current: Option<Ring>,
    waiting: VecDeque<Ring>,
    /// What the window hasn't taken yet.
    changes: Vec<RingChange>,
    /// The notifications (account, id) rung, queued, ignored or joined: they never ring again.
    done: VecDeque<(String, i64)>,
    /// When each conversation last rang (row id, seconds).
    rung: HashMap<String, i64>,
}

impl Ringing {
    pub(super) fn is_done(&self, account: &str, note: i64) -> bool {
        self.done.iter().any(|(a, n)| a == account && *n == note)
    }

    fn close(&mut self, account: &str, note: i64) {
        if self.done.len() >= DONE_MAX {
            self.done.pop_front();
        }
        self.done.push_back((account.to_string(), note));
    }

    /// The rings now, the one ringing first.
    fn all(&self) -> impl Iterator<Item = &Ring> {
        self.current.iter().chain(self.waiting.iter())
    }

    /// Takes out the rings `gone` says are over: those the user has no more to answer, with the
    /// time the ring ended.
    fn take_out(&mut self, mut gone: impl FnMut(&Ring) -> bool) -> Vec<Ring> {
        let mut out = Vec::new();
        if self.current.as_ref().is_some_and(&mut gone)
            && let Some(r) = self.current.take()
        {
            self.changes.push(RingChange::Stop { chat: r.ring.chat.clone() });
            out.push(r);
        }
        let mut kept = VecDeque::new();
        for r in std::mem::take(&mut self.waiting) {
            if gone(&r) {
                out.push(r);
            } else {
                kept.push_back(r);
            }
        }
        self.waiting = kept;
        out
    }
}

impl Session {
    /// The call ringing now, for the window's bar.
    pub fn talk_ringing(&self) -> Option<&TalkRing> {
        self.talk_chats.ringing.current.as_ref().map(|r| &r.ring)
    }

    /// The call of the conversation `chat` ringing, or waiting to.
    pub(super) fn talk_ring_of(&self, chat: &str) -> Option<&TalkRing> {
        self.talk_chats.ringing.all().map(|r| &r.ring).find(|r| r.chat == chat)
    }

    /// What the window does about the rings, taken each frame; the time a ring has is applied
    /// first (a missed call is announced).
    pub fn take_talk_ring_changes(&mut self) -> Vec<RingChange> {
        let now = self.clock.now;
        let over = self.talk_chats.ringing.take_out(|r| now.saturating_sub(r.ring.since) >= RING_SECS || r.ring.since > now);
        self.talk_ring_ended(over);
        self.talk_ring_next();
        std::mem::take(&mut self.talk_chats.ringing.changes)
    }

    /// When a ring runs out, in Unix seconds (the window looks again then).
    pub fn talk_next_ring_check(&self) -> Option<i64> {
        self.talk_chats.ringing.all().map(|r| r.ring.since.saturating_add(RING_SECS)).min()
    }

    /// The call of this conversation joined: it stops ringing, never rings again, and the
    /// address of its room on its server is given (built from its token and the account's own
    /// server). `None` when it isn't ringing or the address can't be built.
    pub(crate) fn talk_join_ringing(&mut self, chat: &str) -> Option<String> {
        let ring = self.talk_chats.ringing.all().find(|r| r.ring.chat == chat)?.ring.clone();
        let (account, token) = talk::split_row_id(chat)?;
        let base = self.account(account)?.config.nextcloud.as_deref()?;
        if !valid_token(token) {
            return None;
        }
        let link = talk::call_link(base, token);
        self.talk_stop_ringing(&ring);
        Some(link)
    }

    /// The call of this conversation ignored here: it stops ringing and never rings again; the
    /// server and the other devices aren't told. Whether it was ringing.
    pub(crate) fn talk_ignore_ringing(&mut self, chat: &str) -> bool {
        let Some(ring) = self.talk_chats.ringing.all().find(|r| r.ring.chat == chat).map(|r| r.ring.clone()) else { return false };
        self.talk_stop_ringing(&ring);
        true
    }

    fn talk_stop_ringing(&mut self, ring: &TalkRing) {
        let r = &mut self.talk_chats.ringing;
        r.close(&ring.account, ring.note);
        r.take_out(|x| x.ring.chat == ring.chat && x.ring.note == ring.note);
        self.talk_ring_next();
    }

    /// The first waiting call whose time isn't up takes the place when none rings; those whose
    /// time is up are missed.
    fn talk_ring_next(&mut self) {
        let now = self.clock.now;
        while self.talk_chats.ringing.current.is_none() {
            let Some(next) = self.talk_chats.ringing.waiting.pop_front() else { break };
            if now.saturating_sub(next.ring.since) >= RING_SECS || next.ring.since > now {
                self.talk_ring_ended(vec![next]);
                continue;
            }
            self.talk_chats.ringing.changes.push(RingChange::Start(next.ring.clone()));
            self.talk_chats.ringing.current = Some(next);
        }
    }

    /// Rings over without the user's answer: each a missed call, when the notification is there
    /// still (it is, or it wouldn't have been kept).
    fn talk_ring_ended(&mut self, rings: Vec<Ring>) {
        for r in rings {
            self.talk_missed_call(&r.ring, r.should_notify);
        }
    }

    /// An account's notifications as the server lists them now: a ring whose notification is gone
    /// is over (said nothing of), one whose notification isn't a ringing call any more is missed,
    /// and a ringing call not heard of rings.
    pub(super) fn talk_rings_from(&mut self, account: &str, notices: &[TalkNotice]) {
        let gone = self.talk_chats.ringing.take_out(|r| r.ring.account == account && !notices.iter().any(|n| n.note.id == r.ring.note));
        drop(gone);
        let over = self
            .talk_chats
            .ringing
            .take_out(|r| r.ring.account == account && notices.iter().any(|n| n.note.id == r.ring.note && !matches!(n.what, Noticed::Ringing)));
        self.talk_ring_ended(over);
        for n in notices.iter().filter(|n| n.fresh && matches!(n.what, Noticed::Ringing) && matches!(n.note.kind, NoteKind::Call)) {
            self.talk_ring_may_begin(account, n);
        }
        self.talk_ring_next();
    }

    fn talk_ring_may_begin(&mut self, account: &str, n: &TalkNotice) {
        let now = self.clock.now;
        let row = talk::row_id(account, &n.note.token);
        let rg = &self.talk_chats.ringing;
        if rg.is_done(account, n.note.id) || rg.all().any(|r| r.ring.chat == row) {
            return;
        }
        let rung = rg.rung.get(&row).is_some_and(|t| *t <= now && now.saturating_sub(*t) < RING_AGAIN_SECS);
        if rung || (rg.current.is_some() && rg.waiting.len() >= WAITING_MAX) {
            if rung {
                self.talk_chats.ringing.close(account, n.note.id);
            }
            return;
        }
        let room = self.talk_chats.room(&row).map(|r| (r.name.clone(), r.kind.clone()));
        let (name, kind) = room.unzip();
        let room_name = bounded_name(&n.note.room_name);
        let chat_name = name.map(|n| bounded_name(&n)).filter(|n| !n.is_empty()).or_else(|| Some(room_name.clone()).filter(|n| !n.is_empty()));
        let chat_name = chat_name.filter(|_| !matches!(kind, Some(ChatKind::OneOnOne)));
        let (caller, guest) = match &n.note.actor {
            Some(a) if !bounded_name(&a.name).is_empty() => (actor_name(a), a.guest),
            _ => (chat_name.clone().unwrap_or(room_name), false),
        };
        let desktop = self.prefs.teams.notify && n.note.should_notify;
        let sound = desktop && self.prefs.notify_sound;
        let ring =
            TalkRing { chat: row.clone(), account: account.to_string(), note: n.note.id, caller, guest, chat_name, since: now, desktop, sound };
        let rg = &mut self.talk_chats.ringing;
        if rg.rung.len() >= RUNG_MAX {
            rg.rung.retain(|_, t| now.saturating_sub(*t) < RING_AGAIN_SECS);
            // Still full: the oldest gives way, not all (the ones that rang just now keep their minute).
            while rg.rung.len() >= RUNG_MAX {
                let Some(oldest) = rg.rung.iter().min_by_key(|(_, t)| **t).map(|(k, _)| k.clone()) else { break };
                rg.rung.remove(&oldest);
            }
        }
        rg.rung.insert(row, now);
        rg.close(account, n.note.id);
        let ring = Ring { ring, should_notify: n.note.should_notify };
        if rg.current.is_none() {
            rg.changes.push(RingChange::Start(ring.ring.clone()));
            rg.current = Some(ring);
        } else {
            rg.changes.push(RingChange::Waiting(ring.ring.clone()));
            rg.waiting.push_back(ring);
        }
    }

    /// The rooms of an account as listed: the ring of one with no call now is over (missed).
    pub(super) fn talk_ring_rooms(&mut self, account: &str) {
        let Some(a) = self.talk_chats.accounts.get(account) else { return };
        let over = self.talk_chats.ringing.take_out(|r| {
            r.ring.account == account && talk::split_row_id(&r.ring.chat).is_some_and(|(_, t)| a.rooms.get(t).is_some_and(|room| !room.call))
        });
        self.talk_ring_ended(over);
        self.talk_ring_next();
    }
}
