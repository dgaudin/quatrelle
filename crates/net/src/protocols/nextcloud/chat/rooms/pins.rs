// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The messages pinned in a Talk room, the reminders set on messages, and the reply in private.
//!
//! * The pinned are read with the room opened, and when asked ([`Job::Pinned`]): Talk's list of
//!   shared objects of the kind `pinned`, read as hostile, the most recently pinned first, at most
//!   [`MAX_PINNED`] kept. A room whose last pinned id is 0 (Talk's `lastPinnedId`, absent on a
//!   server without pinning) has none: told so without a request. A pin changed from here, or a
//!   new last pinned id of the room open in a listing, reads them again.
//! * A reminder is a setting of its message (`rooms/pending.rs` sends it). Talk lists none of
//!   those it keeps: one set from here is kept in the copy (`reminders.json`, at most
//!   [`MAX_SET_HERE`]) so the user can see it and take it off. When it is due, Talk forgets it
//!   and says so by a notification dated at its time: the due are those the notifications read
//!   last say. A reminder is never sent for a time past a year from now, nor asked for a time
//!   gone.
//! * A private reply makes the conversation of two only when its text is sent, and online only:
//!   the server finds the one there is or makes it, then the text goes to its outbox.
//!
//! The log says counts and outcomes, never a name, a token or a text.

use std::collections::{BTreeMap, BTreeSet};

use quatrelle_model::pim::talk::{Event, MAX_TEXT, Place};
use quatrelle_model::pim::teams::{
    ChatSetting, MAX_AHEAD, MAX_PINNED, MessageKind, Outcome, PinnedMessage, Sender, SetReminder, check_ahead, short_line,
};
use quatrelle_store::StoreError;

use super::super::outbox::{MAX_LOCAL, MAX_OUTBOX};
use super::super::store::Copy;
use super::super::worker::{Worker, kind, short, token_of};
use super::pending::passing;
use super::*;

/// The most pinned asked of the server at once (Talk's own most): the newest are kept of them.
const PINNED_ASKED: usize = 200;
/// The longest excerpt of a pinned message, in characters.
const EXCERPT: usize = 200;
/// The most rooms whose pinned wait to be read.
const MAX_ASKED: usize = 16;
/// The most reminders set from here the copy keeps.
pub(crate) const MAX_SET_HERE: usize = 500;
/// A reminder set from here that no notification said is forgotten this long after its time
/// (seconds).
const FORGET_AFTER: i64 = 86_400;
/// The record of the copy that keeps them.
const KEY: &str = "reminders.json";
/// The longest user id a private reply goes to, in characters.
const MAX_USER: usize = 255;
/// The longest message id a reminder names.
const MAX_MESSAGE_ID: usize = 20;

/// The reminders set from here, by room and message: when they are due, in seconds since 1970.
#[derive(Debug, Default)]
pub(crate) struct Reminders {
    set: BTreeMap<(String, String), i64>,
    /// What was told last: set here, and due.
    told: (Vec<SetReminder>, Vec<SetReminder>),
}

/// A message id as a number, for its order.
fn number(id: &str) -> i64 {
    id.parse().unwrap_or(0)
}

/// Whether `r` can be a reminder set from here: a room's token, a message's id, a time up to
/// `latest`.
fn sound(r: &SetReminder, latest: i64) -> bool {
    valid_token(&r.room) && r.message.len() <= MAX_MESSAGE_ID && r.message.parse::<i64>().is_ok_and(|n| n > 0) && (1..=latest).contains(&r.at)
}

impl Reminders {
    /// What the copy keeps, `unix` the time now. One that isn't sound (another room's token, a
    /// time past a year from now…) or can't be read is passed over; at most [`MAX_SET_HERE`].
    pub(crate) fn load(copy: &Copy, unix: i64) -> Reminders {
        let mut r = Reminders::default();
        let Some(bytes) = copy.read(KEY) else { return r };
        let Ok(all) = serde_json::from_slice::<Vec<Value>>(&bytes) else {
            log::warn!("Talk copy: the reminders set couldn't be read, none kept");
            return r;
        };
        let latest = if unix > 0 { unix.saturating_add(MAX_AHEAD) } else { MAX_SECS };
        let mut passed = 0usize;
        for v in all {
            match serde_json::from_value::<SetReminder>(v).ok().filter(|s| sound(s, latest)) {
                Some(s) if r.set.len() < MAX_SET_HERE => {
                    r.set.entry((s.room, s.message)).or_insert(s.at);
                }
                _ => passed += 1,
            }
        }
        if passed > 0 {
            log::warn!("Talk copy: {passed} reminders set were passed over");
        }
        r
    }

    fn save(&self, copy: &Copy) -> quatrelle_store::Result<()> {
        let bytes = serde_json::to_vec(&self.list()).map_err(|source| StoreError::Json { path: KEY.into(), source })?;
        copy.write(&[(KEY.to_string(), bytes)])
    }

    /// Those set, the soonest first.
    pub(crate) fn list(&self) -> Vec<SetReminder> {
        let mut all: Vec<SetReminder> =
            self.set.iter().map(|((room, message), at)| SetReminder { room: room.clone(), message: message.clone(), at: *at }).collect();
        all.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.room.cmp(&b.room)).then_with(|| number(&a.message).cmp(&number(&b.message))));
        all
    }
}

/// The pinned messages of a list of shared objects of the kind `pinned` (an object by message id,
/// or an array): at most [`PINNED_ASKED`] read, each a comment of room `token` once, the most
/// recently pinned first, at most [`MAX_PINNED`] kept. A fuzz target.
pub fn pinned_of(body: &[u8], token: &str) -> Result<Vec<PinnedMessage>, NextcloudError> {
    let data = ocs_data(body)?;
    let listed: Vec<&Value> = match &data {
        Value::Object(o) => o.values().take(PINNED_ASKED).collect(),
        Value::Array(a) => a.iter().take(PINNED_ASKED).collect(),
        _ => Vec::new(),
    };
    let mut seen = BTreeSet::new();
    let mut out: Vec<PinnedMessage> = listed.into_iter().filter_map(|v| pinned_one(token, v)).filter(|p| seen.insert(p.id.clone())).collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| number(&b.id).cmp(&number(&a.id))));
    out.truncate(MAX_PINNED);
    Ok(out)
}

/// One pinned message: a comment, not deleted; when it was pinned (`metaData.pinnedAt`, in
/// seconds), else its own time.
fn pinned_one(token: &str, v: &Value) -> Option<PinnedMessage> {
    let m = message_of(token, v)?;
    if m.kind == MessageKind::System || m.deleted.is_some() {
        return None;
    }
    let pinned_at = millis(v.get("metaData").and_then(|d| d.get("pinnedAt")));
    Some(PinnedMessage {
        author: author_of(&m.sender),
        excerpt: short_line(&m.plain_or_files(), EXCERPT),
        at: if pinned_at > 0 { pinned_at } else { m.created },
        expires: m.expires,
        id: m.id,
    })
}

/// Who wrote a message, by name; none for a deleted account.
fn author_of(s: &Sender) -> String {
    match s {
        Sender::User { name, .. } | Sender::App { name, .. } | Sender::Guest { name, .. } | Sender::Federated { name, .. } => name.clone(),
        Sender::Deleted | Sender::Nobody => String::new(),
    }
}

/// Whether `user` can be the id of one of the server's users: on one line, without a slash or
/// spaces around it, not too long.
pub(crate) fn user_ok(user: &str) -> bool {
    !user.is_empty() && user.trim() == user && user.chars().count() <= MAX_USER && !user.chars().any(|c| c.is_control() || c == '/')
}

impl Nextcloud {
    /// The messages pinned in room `token`, the most recently pinned first, at most
    /// [`MAX_PINNED`]. A server without the list, or a lobby the user waits in: none.
    pub fn talk_pinned(&self, token: &str) -> Result<Vec<PinnedMessage>, NextcloudError> {
        let path = format!("{}/share", chat_path(token)?);
        let limit = PINNED_ASKED.to_string();
        // Read in the background: never a sign the user is there.
        let fields = [("objectType", "pinned"), ("limit", limit.as_str()), ("noStatusUpdate", "1")];
        match self.ocs("GET", &path, &fields, WITHIN) {
            Err(NextcloudError::Refused { status: 404, .. }) => Ok(Vec::new()),
            Ok(a) if a.status == 412 => Ok(Vec::new()),
            Ok(a) => pinned_of(&a.body, token),
            Err(e) => Err(e),
        }
    }

    /// The conversation of two with user `user`: the one there is, or one made now. Its token,
    /// once the answer is seen to be that conversation (of two, named by `user`): a private reply
    /// never goes to a group.
    pub fn talk_one_to_one(&self, user: &str) -> Result<String, NextcloudError> {
        if !user_ok(user) {
            return Err(NextcloudError::Failed("not a user to write to".into()));
        }
        let a = self.ocs("POST", "apps/spreed/api/v4/room", &[("roomType", "1"), ("invite", user)], WITHIN)?;
        match room_of(&ocs_data(&a.body)?) {
            Some(room) if room.kind == ChatKind::OneOnOne && room.peer.as_deref() == Some(user) => Ok(room.token),
            _ => Err(NextcloudError::Failed("Talk's answer isn't the conversation of two asked for".into())),
        }
    }
}

impl Worker {
    /// Room `room`'s pinned (a token or a row's id) to be read; at most [`MAX_ASKED`] rooms wait.
    pub(in super::super) fn pinned_job(&mut self, room: &str) {
        let Some(token) = token_of(room) else { return };
        if self.pins_asked.len() < MAX_ASKED {
            self.pins_asked.insert(token);
        }
    }

    /// The pinned of the rooms asked for, read and told; a room known to have none is told so
    /// without a request. A passing trouble leaves them to the next turn.
    pub(in super::super) fn pins(&mut self) {
        let none: Vec<String> = self.pins_asked.iter().filter(|t| self.rooms.get(*t).is_some_and(|r| r.room.last_pinned == 0)).cloned().collect();
        for token in none {
            self.pins_asked.remove(&token);
            self.emit(Event::Pinned { account: self.account.clone(), room: token, messages: Vec::new() });
        }
        if self.pins_asked.is_empty() || self.offline {
            return;
        }
        let Some(n) = self.client() else { return };
        while let Some(token) = self.pins_asked.first().cloned() {
            if self.blocked() {
                return;
            }
            match n.talk_pinned(&token) {
                Ok(messages) => {
                    self.succeeded();
                    self.pins_asked.remove(&token);
                    self.emit(Event::Pinned { account: self.account.clone(), room: token, messages });
                }
                Err(e) if passing(&e) => return self.trouble(&e),
                Err(e) => {
                    log::info!("{}: talk: the pinned messages couldn't be read: {}", self.account, kind(&e));
                    self.pins_asked.remove(&token);
                }
            }
        }
    }

    /// A reply in private to `user`. Refused here when it can't go (no text or too long, a user
    /// who can't be or the user themself, no local id, the outbox full); offline without the
    /// network; else the conversation of two is found or made now, and the text goes to its
    /// outbox. Nothing is made before that, nor kept when it fails.
    pub(in super::super) fn send_privately_job(&mut self, user: &str, local: String, text: String) {
        let me = self.me();
        let sound = !text.trim().is_empty()
            && text.chars().count() <= MAX_TEXT
            && user_ok(user)
            && user != me
            && !local.is_empty()
            && local.chars().count() <= MAX_LOCAL
            && !self.outbox.iter().any(|r| r.local == local)
            && self.outbox.len() < MAX_OUTBOX;
        if !sound {
            log::info!("{}: talk: a private reply was refused here", self.account);
            return self.private_done(local, None, Outcome::Refused { code: 0 });
        }
        if self.offline || self.blocked() {
            log::info!("{}: talk: a private reply wasn't sent: offline", self.account);
            return self.private_done(local, None, Outcome::Offline);
        }
        let Some(n) = self.client() else { return self.private_done(local, None, Outcome::Refused { code: 401 }) };
        match n.talk_one_to_one(user) {
            Ok(token) => {
                self.succeeded();
                self.send_job(&token, local.clone(), text, Place::default());
                // The conversation, new or not, is listed at once.
                self.list_due = self.now();
                log::info!("{}: talk: a private reply goes", self.account);
                self.private_done(local, Some(token), Outcome::Done);
            }
            Err(e) => {
                let outcome = match &e {
                    NextcloudError::Network(_) | NextcloudError::Busy { .. } => Outcome::Offline,
                    NextcloudError::SignIn => Outcome::Refused { code: 401 },
                    NextcloudError::Refused { status, .. } => Outcome::Refused { code: *status },
                    _ => Outcome::Refused { code: 0 },
                };
                if passing(&e) {
                    self.trouble(&e);
                } else {
                    log::info!("{}: talk: a private reply wasn't sent: {}", self.account, kind(&e));
                }
                self.private_done(local, None, outcome);
            }
        }
    }

    fn private_done(&self, local: String, room: Option<String>, outcome: Outcome) {
        self.emit(Event::PrivateDone { account: self.account.clone(), local, room, outcome });
    }

    /// Whether setting `s` of room `token` is refused here, before it waits: a reminder for a
    /// time gone or past a year, or one more than can be kept set here.
    pub(in super::super) fn refused_here(&self, token: &str, s: &ChatSetting) -> bool {
        let ChatSetting::Remind { message, at } = s else { return false };
        if *at == 0 {
            return false;
        }
        let full = self.reminders.set.len() >= MAX_SET_HERE && !self.reminders.set.contains_key(&(token.to_string(), message.clone()));
        check_ahead(*at, self.d.clock.unix()).is_err() || full
    }

    /// Whether setting `s` can't be sent any more: a reminder past a year from now (as a record
    /// of the copy may say), or whose time has passed while it waited to be sent (the server would
    /// ring it at once). One taken off (at 0) still goes.
    pub(in super::super) fn too_far(&self, s: &ChatSetting) -> bool {
        matches!(s, ChatSetting::Remind { at, .. } if *at > 0 && check_ahead(*at, self.d.clock.unix()).is_err())
    }

    /// What a setting that went through changes beside: a reminder is kept set here (or taken
    /// off) and the notifications read again soon; a room's pinned are read again.
    pub(in super::super) fn setting_went(&mut self, token: &str, s: &ChatSetting) {
        match s {
            ChatSetting::Remind { message, at } => {
                let key = (token.to_string(), message.clone());
                if *at == 0 {
                    self.reminders.set.remove(&key);
                } else if self.reminders.set.len() < MAX_SET_HERE || self.reminders.set.contains_key(&key) {
                    self.reminders.set.insert(key, *at);
                } else {
                    log::info!("{}: talk: a reminder set isn't kept here: {MAX_SET_HERE} are", self.account);
                }
                self.save_reminders();
                let now = self.now();
                self.notes.hurry(now);
                self.tell_reminders();
            }
            ChatSetting::Pin { .. } => self.pinned_job(token),
            _ => {}
        }
    }

    /// Tell the reminders when they changed: those set here, and those due as the notifications
    /// read last say. One set here goes once a notification says it (dated at its time or
    /// later), or a day past its time; one due that was set again from here, for later, is no
    /// longer due.
    pub(in super::super) fn tell_reminders(&mut self) {
        let said = self.notes.reminders_due();
        let unix = self.d.clock.unix();
        let before = self.reminders.set.len();
        self.reminders.set.retain(|(room, message), at| {
            let came = said.iter().any(|d| d.room == *room && d.message == *message && d.at >= *at);
            !came && at.saturating_add(FORGET_AFTER) > unix
        });
        if self.reminders.set.len() != before {
            self.save_reminders();
        }
        let due: Vec<SetReminder> = said.into_iter().filter(|d| !self.reminders.set.contains_key(&(d.room.clone(), d.message.clone()))).collect();
        let now = (self.reminders.list(), due);
        if now != self.reminders.told {
            self.reminders.told = now.clone();
            let (set_here, due) = now;
            self.emit(Event::Reminders { account: self.account.clone(), set_here, due });
        }
    }

    fn save_reminders(&self) {
        if let Err(e) = self.reminders.save(&self.copy) {
            log::warn!("{}: talk: the copy couldn't be written: {}", self.account, short(&e));
        }
    }
}
