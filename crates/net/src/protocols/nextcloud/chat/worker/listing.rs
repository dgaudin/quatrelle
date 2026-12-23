// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The Talk worker's list of rooms: what changed since the last listing, or all of them, kept in
//! the copy and told, with the settings still on their way shown as wanted (and sent after it);
//! a room the whole list no longer has is gone.

use quatrelle_model::pim::talk::{MAX_ROOMS, TalkRoom};

use super::*;

impl Worker {
    pub(crate) fn list(&mut self) {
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
                // A setting still on its way shows as wanted, whatever the server says yet.
                let mut rooms = got.rooms;
                self.pending.overlay(&mut rooms);
                self.took_list(&n, rooms, got.modified_before, got.invitations, full);
                self.send_pending();
            }
        }
    }

    pub(crate) fn took_list(&mut self, n: &Nextcloud, rooms: Vec<TalkRoom>, modified_before: Option<i64>, invitations: u32, full: bool) {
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
        let mut repin = None;
        for mut room in rooms {
            room.others_counted = others_counted(&room).or_else(|| self.rooms.get(&room.token).and_then(|r| r.room.others_counted));
            match self.rooms.get_mut(&room.token) {
                Some(rec) if rec.room == room => {}
                Some(rec) => {
                    // The room open was pinned in elsewhere: its pinned are read again.
                    if rec.room.last_pinned != room.last_pinned && self.open.as_ref().is_some_and(|o| o.token == room.token) {
                        repin = Some(room.token.clone());
                    }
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
        if let Some(token) = repin {
            self.pinned_job(&token);
        }
        self.set_status(Status::UpToDate);
    }

    /// Every room, the most recently active first.
    pub(crate) fn room_list(&self) -> Vec<TalkRoom> {
        let mut all: Vec<TalkRoom> = self.rooms.values().map(|r| r.room.clone()).collect();
        all.sort_by(|a, b| b.last_activity.cmp(&a.last_activity).then_with(|| a.token.cmp(&b.token)));
        all
    }

    /// A room that is gone: out of the copy, told, and what waited on it ended.
    pub(crate) fn gone(&mut self, token: &str) {
        self.forget_room(token);
        self.room_left(token);
    }

    pub(crate) fn forget_room(&mut self, token: &str) {
        self.rooms.remove(token);
        if let Err(e) = self.copy.remove_room(token) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.pending_read.remove(token);
        self.drop_pending(token);
        self.dirty.remove(token);
        self.unsettled.retain(|u| !u.is_in(token));
        self.older.retain(|(t, _)| t != token);
        self.threads_left(token);
        if self.open.as_ref().is_some_and(|o| o.token == token) {
            self.open = None;
            self.poll = None;
        }
        self.emit(Event::Gone { account: self.account.clone(), room: token.to_string() });
    }
}

/// Whether the mark everyone has read up to counts someone besides the user, as a listing proves
/// it: the user's own reading is one of those it is the least of, so one under it is someone
/// else's. At the user's own, it says nothing (the others may have read as far, or not be counted).
fn others_counted(room: &TalkRoom) -> Option<bool> {
    (room.last_common_read > 0 && room.last_common_read < room.last_read).then_some(true)
}
