// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! How far the others have read a room, as Talk says it: one mark for all those who share how far they
//! read, the user among them (`TalkRoom::last_common_read`), and what it proves of someone else's
//! reading (`TalkRoom::{others_counted, read_by_others}`).
//!
//! * The rooms' list says it, and the answers to a message sent; and the wait of the room open, when it
//!   says what was heard last ([`Mark`]): another value ends it, so it is told within the second. Asked
//!   only of a server that says it somewhere: one that can't, or to a user who keeps how far they read
//!   to themselves, says nothing of it in any room.
//! * It never goes back here, whatever the server says; the wait says what the server said.
//! * What it proves is said in [`Worker::who_counts`]. A wait's mark comes without how far the user has
//!   read, so it proves nothing alone: the room is read, or who has it open asked, at once.
//!
//! What is hostile here: a server that ends every wait at once. Its waits are a second apart as any
//! that bring nothing, and after [`HASTY`] of them for a mark that didn't go on, the room open is no
//! longer waited on for it until it is opened again.

use std::time::Duration;

use quatrelle_model::pim::talk::{Event, TalkRoom};
use quatrelle_model::pim::teams::ChatKind;

use super::super::worker::{Poll, Worker, short};
use super::Page;

/// How many waits in a row may end at once for a mark that didn't go on.
const HASTY: u8 = 3;

/// How the waits of the room open stand for its mark.
#[derive(Default)]
pub(in super::super) struct Mark {
    /// What a wait heard last, until the list or the room says otherwise.
    heard: Option<i64>,
    /// How many ended at once, one after the other, for a mark that didn't go on.
    hasty: u8,
    /// It went on under the user's own reading: the room read says whose it is.
    unproved: bool,
}

impl Worker {
    /// What a wait of the room open says everyone had read; none when it isn't to be asked.
    pub(super) fn mark_asked(&self) -> Option<i64> {
        let open = self.open.as_ref().filter(|o| o.mark.hasty < HASTY)?;
        if self.rooms.values().all(|r| r.room.last_common_read <= 0) {
            return None;
        }
        open.mark.heard.or_else(|| self.rooms.get(&open.token).map(|r| r.room.last_common_read))
    }

    /// What `page`, the answer to the wait `poll` of room `token` (none: one no longer waited for), says
    /// of how far everyone has read.
    pub(super) fn mark_came(&mut self, token: &str, poll: Option<&Poll>, page: &Page) {
        let kept = self.rooms.get(token).map_or(0, |r| r.room.last_common_read);
        let held = Duration::from_secs(u64::from(self.d.timing.wait) / 2).max(self.d.timing.poll_gap);
        // Of a wait made for it alone: an ordinary one says nothing of how the server does with those.
        let asked = poll.filter(|p| p.for_mark).map(|p| self.now().saturating_sub(p.started) < held);
        if let Some(open) = self.open.as_mut().filter(|o| o.token == token) {
            open.mark.heard = page.common_read.or(open.mark.heard);
            if let Some(at_once) = asked {
                let for_nothing = at_once && page.given == 0 && page.common_read.is_some_and(|at| at <= kept);
                open.mark.hasty = if for_nothing { open.mark.hasty.saturating_add(1) } else { 0 };
            }
        }
        // With messages, it is noted as they are kept.
        if let Some(at) = page.common_read.filter(|_| page.given == 0) {
            self.note_common_read(token, at);
        }
    }

    /// The room open read alone, when its mark went on under the user's own reading: said together,
    /// they prove that it is someone else's.
    pub(in super::super) fn prove_mark(&mut self) {
        let Some(open) = self.open.as_mut().filter(|o| o.mark.unproved) else { return };
        open.mark.unproved = false;
        let token = open.token.clone();
        let Some(n) = self.client() else { return };
        match n.talk_room(&token) {
            Ok(Some(room)) => {
                self.succeeded();
                self.room_said(room);
            }
            Ok(None) => self.gone(&token),
            Err(e) => self.trouble_unless_refused(&e),
        }
    }

    /// How far the others have read room `token`, as the server last said: kept in the copy's
    /// room and told as the room, when it moved forward (it never goes back).
    pub(super) fn note_common_read(&mut self, token: &str, at: i64) {
        let Some(rec) = self.rooms.get_mut(token).filter(|r| at > r.room.last_common_read) else { return };
        rec.room.last_common_read = at;
        let room = rec.room.clone();
        self.ask_who(&room);
        self.mark_kept(token);
    }

    /// What `room`, just said by the server, shows of who its mark counts. The user is one of those it is
    /// the least of: under their own reading, it is someone else's, who has read as far. At their own, it
    /// proves nothing (the others may have read as far, have left, or keep it to themselves by now):
    /// what was known stays, and goes no further.
    pub(in super::super) fn who_counts(&mut self, room: &mut TalkRoom) {
        let kept = self.rooms.get(&room.token).map(|r| &r.room);
        let (counted, to, mark) = kept.map_or((None, 0, 0), |k| (k.others_counted, k.read_by_others, k.last_common_read));
        if room.last_common_read != mark
            && let Some(open) = self.open.as_mut().filter(|o| o.token == room.token)
        {
            open.mark.heard = None;
        }
        if room.last_common_read > 0 && room.last_common_read < room.last_read {
            (room.others_counted, room.read_by_others) = (Some(true), to.max(room.last_common_read));
            self.watch.counted.insert(room.token.clone(), (room.last_read, self.server_clock.now()));
            return;
        }
        (room.others_counted, room.read_by_others) = (counted, to);
        if room.last_common_read > mark {
            self.ask_who(room);
        }
    }

    /// The mark of `room` went on: when the room is open and it is past what is known to be someone
    /// else's reading, what can tell whose it is is asked at once. Under the user's own reading, the room
    /// read again; at it, in a conversation of two, whether the other person has it open too.
    fn ask_who(&mut self, room: &TalkRoom) {
        let now = self.now();
        let Some(open) = self.open.as_mut().filter(|o| o.token == room.token && room.last_common_read > room.read_by_others) else { return };
        if room.last_common_read < room.last_read {
            open.mark.unproved = true;
        } else if room.kind == ChatKind::OneOnOne && room.others_counted == Some(true) {
            self.watch.people_due = now;
        }
    }

    /// The user's message `id` was just made in room `token`, and the server answered at once that
    /// everyone has read up to `common`: under the message, that is someone else's reading; when it is
    /// the message itself, nobody besides the user is counted (the others keep to themselves how far
    /// they read). Kept and told as the room.
    pub(in super::super) fn mark_answered(&mut self, token: &str, id: Option<i64>, common: Option<i64>) {
        let Some((id, common)) = id.zip(common).filter(|(_, common)| *common > 0) else { return };
        let Some(rec) = self.rooms.get_mut(token) else { return };
        let to = rec.room.read_by_others;
        let known = if common >= id { (Some(false), to) } else { (Some(true), to.max(common)) };
        if common < id {
            self.watch.counted.insert(token.to_string(), (id, self.server_clock.now()));
        }
        if known != (rec.room.others_counted, to) {
            (rec.room.others_counted, rec.room.read_by_others) = known;
            self.mark_kept(token);
        }
    }

    /// Someone besides the user had room `token` open at `there` (by the server's clock; 0: nobody). In
    /// a conversation of two, when its mark counted them since the user's last message was there and
    /// they came after that was seen, the mark that went on to the user's own reading is theirs too.
    pub(in super::super) fn seen_there(&mut self, token: &str, there: i64) {
        let Some((reading, seen)) = self.watch.counted.get(token).copied() else { return };
        let Some(rec) = self.rooms.get_mut(token).filter(|r| r.room.kind == ChatKind::OneOnOne && r.room.others_counted == Some(true)) else {
            return;
        };
        let mark = rec.room.last_common_read;
        if mark > rec.room.read_by_others && mark <= reading && there > seen {
            rec.room.read_by_others = mark;
            self.mark_kept(token);
        }
    }

    /// What is known of who has read room `token`, written in the copy and told.
    fn mark_kept(&self, token: &str) {
        let Some(rec) = self.rooms.get(token) else { return };
        if let Err(e) = self.copy.put_rooms(std::slice::from_ref(rec)) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.emit(Event::Rooms { account: self.account.clone(), rooms: vec![rec.room.clone()], invitations: self.invites.clone(), full: false });
    }
}
