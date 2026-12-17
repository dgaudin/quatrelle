// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The settings of a room the user changed (read, favourite, notifications, archive, name…), on
//! their way to Talk. The screen shows a change at once; the worker keeps the last value wanted per
//! room and setting ([`ChatSetting::key`]): one value, not a history (renamed twice, only the second
//! name goes). What waits is kept in the copy (`pending-settings.json`), shown as wanted in every
//! list the worker tells, and sent once the network is there: at once when it is, else after each
//! listing that went through. A refusal of the server stands: the value is dropped, said once, and
//! the room read again as the server has it. A room that is gone takes what waited for it along.
//!
//! What takes a room away (leaving, deleting, clearing its history) never waits: the confirmation
//! was for now. Without the network nothing is done, and it is said so.
//!
//! The record is as hostile as the server: one under another room's or another setting's key, one
//! whose value isn't sound and one that can't be read are passed over, and at most [`MAX_PENDING`]
//! are read. The log says counts and statuses, never a name or a token.

use std::collections::BTreeMap;

use quatrelle_model::NextcloudError;
use quatrelle_model::pim::talk::{Event, TalkRoom, valid_token};
use quatrelle_model::pim::teams::{ChatSetting, MAX_PENDING, NotifyLevel, Outcome, Removal, check_description, check_name};
use quatrelle_store::StoreError;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::Nextcloud;
use super::super::store::{Copy, RoomRecord};
use super::super::worker::{Worker, kind, short, token_of};
use super::settings::outcome_of;

/// The record of the copy that keeps them.
const KEY: &str = "pending-settings.json";
/// The most settings sent in a turn: the others go after the next listing.
const BURST: usize = 20;
/// The longest message id a setting names.
const MAX_MESSAGE_ID: usize = 20;

/// A setting waiting, as the copy keeps it: under `<token>/<key>`, with the room it is for.
#[derive(Serialize, Deserialize)]
struct Record {
    room: String,
    setting: ChatSetting,
}

/// Whether a setting can wait to be sent to Talk: a value Talk can take, of a setting it has here.
/// A sourdine (Talk 26 only, not offered) and hiding (Teams') never wait, nor the default level
/// (Talk writes 1 to 3 only); a name and a description are checked as the user's.
pub(crate) fn sound(s: &ChatSetting) -> bool {
    let message = |id: &str| id.len() <= MAX_MESSAGE_ID && id.parse::<i64>().is_ok_and(|n| n > 0);
    match s {
        ChatSetting::Read | ChatSetting::Unread | ChatSetting::Favorite(_) | ChatSetting::Calls(_) | ChatSetting::Archived(_) => true,
        ChatSetting::Notify(l) => *l != NotifyLevel::Default,
        ChatSetting::ReadUpTo { message: m, .. } | ChatSetting::Pin { message: m, .. } => message(m),
        ChatSetting::Remind { message: m, at } => message(m) && *at >= 0,
        ChatSetting::Name(n) => check_name(n).is_ok(),
        ChatSetting::Description(d) => check_description(d).is_ok(),
        ChatSetting::MuteUntil(_) | ChatSetting::Hidden(_) => false,
    }
}

/// The last value wanted of each room's settings, by room and key.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    waiting: BTreeMap<(String, String), ChatSetting>,
}

impl Pending {
    /// What the copy keeps. A record under another room's or setting's key, of a value that isn't
    /// sound, or that can't be read is passed over; at most [`MAX_PENDING`] are read.
    pub(crate) fn load(copy: &Copy) -> Pending {
        let mut p = Pending::default();
        let Some(bytes) = copy.read(KEY) else { return p };
        let Ok(all) = serde_json::from_slice::<BTreeMap<String, Value>>(&bytes) else {
            log::warn!("Talk copy: the settings waiting couldn't be read, none kept");
            return p;
        };
        let mut passed = 0usize;
        for (at, v) in all {
            let kept = at.split_once('/').and_then(|(token, key)| {
                let r = serde_json::from_value::<Record>(v).ok()?;
                (valid_token(token) && r.room == token && r.setting.key() == key && sound(&r.setting)).then_some(r)
            });
            match kept {
                Some(r) if p.waiting.len() < MAX_PENDING => {
                    let key = r.setting.key();
                    p.waiting.insert((r.room, key), r.setting);
                }
                _ => passed += 1,
            }
        }
        if passed > 0 {
            log::warn!("Talk copy: {passed} settings waiting were passed over");
        }
        if !p.waiting.is_empty() {
            log::info!("Talk copy: {} settings wait to be sent", p.waiting.len());
        }
        p
    }

    /// Kept in the copy, all of them.
    pub(crate) fn save(&self, copy: &Copy) -> quatrelle_store::Result<()> {
        let all: BTreeMap<String, Record> =
            self.waiting.iter().map(|((t, k), s)| (format!("{t}/{k}"), Record { room: t.clone(), setting: s.clone() })).collect();
        let bytes = serde_json::to_vec(&all).map_err(|source| StoreError::Json { path: KEY.into(), source })?;
        copy.write(&[(KEY.to_string(), bytes)])
    }

    /// `s` waits for room `token`, over the value of the same setting that did; `false` (nothing
    /// kept) past [`MAX_PENDING`], or for a token or a value that can't be.
    pub(crate) fn put(&mut self, token: &str, s: ChatSetting) -> bool {
        if !valid_token(token) || !sound(&s) {
            return false;
        }
        let at = (token.to_string(), s.key());
        if !self.waiting.contains_key(&at) && self.waiting.len() >= MAX_PENDING {
            return false;
        }
        self.waiting.insert(at, s);
        true
    }

    /// The rooms as wanted: what waits for each, applied over what the server said.
    pub(crate) fn overlay(&self, rooms: &mut [TalkRoom]) {
        if self.waiting.is_empty() {
            return;
        }
        for room in rooms {
            let token = room.token.clone();
            for s in self.of(&token) {
                room.apply(s);
            }
        }
    }

    /// Nothing waits for room `token` any more.
    pub(crate) fn drop_room(&mut self, token: &str) {
        self.waiting.retain(|(t, _), _| t != token);
    }

    pub(crate) fn len(&self) -> usize {
        self.waiting.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// What waits for room `token`.
    fn of<'a>(&'a self, token: &'a str) -> impl Iterator<Item = &'a ChatSetting> + 'a {
        self.waiting.range((token.to_string(), String::new())..).take_while(move |((t, _), _)| t == token).map(|(_, s)| s)
    }

    /// The first `n` waiting, in the order of their rooms and keys.
    fn first(&self, n: usize) -> Vec<(String, ChatSetting)> {
        self.waiting.iter().take(n).map(|((t, _), s)| (t.clone(), s.clone())).collect()
    }

    /// Whether `s` is still what waits for its setting of room `token`.
    fn waits(&self, token: &str, s: &ChatSetting) -> bool {
        self.waiting.get(&(token.to_string(), s.key())) == Some(s)
    }

    /// The value of `s`'s setting for room `token` no longer waits.
    fn done(&mut self, token: &str, s: &ChatSetting) {
        self.waiting.remove(&(token.to_string(), s.key()));
    }
}

/// An error that says nothing of the setting: the network, a server busy or failing, a sign-in gone.
pub(super) fn passing(e: &NextcloudError) -> bool {
    match e {
        NextcloudError::Network(_) | NextcloudError::Busy { .. } | NextcloudError::SignIn => true,
        NextcloudError::Refused { status, .. } => *status >= 500,
        _ => false,
    }
}

impl Worker {
    /// A setting of room `token` (a token or a row's id): kept as the last value wanted, shown in
    /// the copy's room, and sent at once when the network is there. One that can't wait is
    /// answered at once, refused here.
    pub(in super::super) fn setting_job(&mut self, token: &str, s: ChatSetting) {
        let Some(t) = token_of(token) else { return self.setting_done(token, s, Outcome::Refused { code: 0 }) };
        if self.refused_here(&t, &s) {
            log::info!("{}: talk: a reminder was refused here", self.account);
            return self.setting_done(&t, s, Outcome::Refused { code: 0 });
        }
        if !self.pending.put(&t, s.clone()) {
            log::info!("{}: talk: a setting was refused here ({} waiting)", self.account, self.pending.len());
            return self.setting_done(&t, s, Outcome::Refused { code: 0 });
        }
        self.save_pending();
        if let Some(rec) = self.rooms.get_mut(&t) {
            rec.room.apply(&s);
            if let Err(e) = self.copy.put_rooms(std::slice::from_ref(rec)) {
                log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
            }
        }
        if !self.offline && !self.blocked() {
            self.send_pending();
        }
    }

    /// What takes room `token` (a token or a row's id) away: asked now or never. Gone through, the
    /// room goes from the list (a history cleared stays, its copy emptied).
    pub(in super::super) fn remove_job(&mut self, token: &str, what: Removal) {
        let Some(t) = token_of(token) else { return self.removal_done(token, what, Outcome::Refused { code: 0 }) };
        if self.offline || self.blocked() {
            log::info!("{}: talk: a removal wasn't asked: offline", self.account);
            return self.removal_done(&t, what, Outcome::Offline);
        }
        let Some(n) = self.client() else { return self.removal_done(&t, what, Outcome::Refused { code: 401 }) };
        let r = n.talk_removal(&t, what);
        let outcome = outcome_of(&r);
        match &r {
            Ok(()) => self.succeeded(),
            Err(e) if passing(e) => self.trouble(e),
            Err(e) => log::info!("{}: talk: a removal wasn't made: {}", self.account, kind(e)),
        }
        self.removal_done(&t, what, outcome);
        match outcome {
            Outcome::Done if what == Removal::ClearHistory => self.cleared(&t),
            Outcome::Done | Outcome::Gone => self.gone(&t),
            Outcome::Refused { .. } | Outcome::Offline => {}
        }
    }

    /// The settings waiting, sent in turn, [`BURST`] at most: a passing trouble leaves them to the
    /// next listing; any answer of the server ends their wait.
    pub(in super::super) fn send_pending(&mut self) {
        if self.pending.is_empty() || self.offline || self.blocked() {
            return;
        }
        let Some(n) = self.client() else { return };
        let caps = match n.capabilities() {
            Ok(caps) => caps,
            Err(e) => return self.trouble(&e),
        };
        for (token, s) in self.pending.first(BURST) {
            if self.blocked() {
                break;
            }
            // Its room went with an answer of this turn.
            if !self.pending.waits(&token, &s) {
                continue;
            }
            // A reminder past a year from now (a record of the copy), or whose time has passed
            // while it waited, is never sent.
            if self.too_far(&s) {
                self.pending.done(&token, &s);
                self.save_pending();
                log::info!("{}: talk: a reminder out of its time was dropped", self.account);
                self.setting_done(&token, s, Outcome::Refused { code: 0 });
                continue;
            }
            let newest = self.rooms.get(&token).map_or(0, |r| r.newest);
            let r = n.talk_setting(&token, &s, newest, &caps);
            if let Some(e) = r.as_ref().err().filter(|e| passing(e)) {
                self.trouble(e);
                break;
            }
            self.pending.done(&token, &s);
            self.save_pending();
            let outcome = outcome_of(&r);
            match outcome {
                Outcome::Done => self.succeeded(),
                Outcome::Refused { code } => log::info!("{}: talk: a setting was refused: {code}", self.account),
                Outcome::Gone | Outcome::Offline => {}
            }
            self.setting_done(&token, s.clone(), outcome);
            match outcome {
                Outcome::Gone => self.gone(&token),
                Outcome::Refused { .. } => self.read_again(&n, &token),
                Outcome::Done => self.setting_went(&token, &s),
                Outcome::Offline => {}
            }
        }
    }

    /// Nothing waits for room `token` any more, in the copy too.
    pub(in super::super) fn drop_pending(&mut self, token: &str) {
        let before = self.pending.len();
        self.pending.drop_room(token);
        if self.pending.len() != before {
            self.save_pending();
        }
    }

    fn save_pending(&self) {
        if let Err(e) = self.pending.save(&self.copy) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
    }

    fn setting_done(&self, room: &str, setting: ChatSetting, outcome: Outcome) {
        self.emit(Event::SettingDone { account: self.account.clone(), room: room.to_string(), setting, outcome });
    }

    fn removal_done(&self, room: &str, what: Removal, outcome: Outcome) {
        self.emit(Event::RemovalDone { account: self.account.clone(), room: room.to_string(), what, outcome });
    }

    /// Room `token` as the server has it, after a refusal: with what else waits for it, kept and
    /// told. A room the server no longer has is gone.
    fn read_again(&mut self, n: &Nextcloud, token: &str) {
        let mut room = match n.talk_room(token) {
            Ok(Some(room)) => room,
            Ok(None) => return self.gone(token),
            Err(e) => return self.trouble(&e),
        };
        self.succeeded();
        self.pending.overlay(std::slice::from_mut(&mut room));
        let Some(rec) = self.rooms.get_mut(token) else { return };
        // Read alone, a room doesn't say the other person's status: the list's stays.
        if room.status.is_none() {
            room.status = rec.room.status.clone();
        }
        rec.room = room.clone();
        if let Err(e) = self.copy.put_rooms(std::slice::from_ref(rec)) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.emit(Event::Rooms { account: self.account.clone(), rooms: vec![room], invitations: self.invites.clone(), full: false });
    }

    /// Room `token`'s history cleared: the copy's messages go, and the room open is read again.
    fn cleared(&mut self, token: &str) {
        let Some(rec) = self.rooms.get_mut(token) else { return };
        let seen = rec.seen_activity.max(rec.room.last_activity);
        *rec = RoomRecord { seen_activity: seen, ..RoomRecord::new(rec.room.clone()) };
        let written = self.copy.remove_room(token).and_then(|()| self.copy.put_rooms(std::slice::from_ref(rec)));
        if let Err(e) = written {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
        self.unsettled.retain(|u| !u.is_in(token));
        self.older.retain(|(t, _)| t != token);
        self.dirty.remove(token);
        if let Some(open) = self.open.as_mut().filter(|o| o.token == token) {
            (open.loaded, open.repaired) = (false, false);
            self.poll = None;
        }
    }
}
