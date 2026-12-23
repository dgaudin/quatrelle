// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! The local copy of an account's Talk conversations, as the Teams copy is kept: a data file
//! through the store, under a pseudo-account of its own per server and user
//! (`talk-<16 hex digits>`, [`account_name`]), so that signing out of one account forgets its copy
//! and no other. Its keys:
//!
//! * `identity.json`: whose copy it is (`base` and `user`). A file of another identity, or one
//!   that can't be read, is set aside (`talk-<..>-<short hash>.quatrelle.old`), none of its records
//!   read;
//! * `listed.json`: the first listing is over (a message after it is news);
//! * `notified.json`: the ids of the notifications already announced, the newest [`MAX_ANNOUNCED`];
//! * `rooms/<token>.json`: a room and how far its copy has come ([`RoomRecord`]);
//! * `msgs/<token>/<n>.json`: its messages, oldest page first, in pages of at most [`PAGE`], at
//!   most [`MAX_KEPT`] in all (the oldest go first);
//! * `threads/<token>.json`: the threads known of a room, and how far each was seen here
//!   (`store/threads.rs`);
//! * `outbox/<seq>.json`: a message going out, by its number in 20 digits (`outbox.rs`).
//! * `pending-settings.json`: the last value wanted of each room's settings, until the server has
//!   it (`rooms/pending.rs`).
//! * `clock.json`: how far ahead the server's clock is, in seconds (`reading/expiring.rs`).
//! * `reminders.json`: the reminders set from here, at most 500 (`rooms/pins.rs`).
//! * `avatars.json`, `avatars/<sha256>.bin`: the rooms' avatars, by what is in them
//!   (`files/avatars.rs`).
//!
//! The file is as hostile as a server: every record carries what it is for (one under another's
//! key is passed over), is read within a size cap, and a record that can't be read is left out,
//! never fatal.

use std::path::PathBuf;

use quatrelle_model::pim::talk::{MAX_KEPT, MAX_ROOMS, TalkRoom, is_over, valid_token};
use quatrelle_model::pim::teams::{ChatMessage, Requote};
use quatrelle_store::{DATA_FILE_EXTENSION, Result, Store, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod threads;

pub(crate) use threads::ThreadKept;

/// The most messages of a page.
pub(crate) const PAGE: usize = 100;
/// The most bytes of a record read back: more is a damaged or hostile file.
const MAX_RECORD: usize = 16 << 20;
/// The longest `identity.json` read.
const MAX_IDENTITY: usize = 64 << 10;
/// The longest server address and user name a copy is kept for.
const MAX_WHO: usize = 2_048;
/// The most pages a room's record may name (those in excess are a damaged record's).
const MAX_PAGES: usize = MAX_KEPT / PAGE + 2;
/// The most lines noted of a room that only say a thread changed.
const THREAD_LINES: usize = 500;
/// The record that says the first listing is over.
const LISTED: &str = "listed.json";
/// How far ahead the server's clock is, in seconds.
const CLOCK: &str = "clock.json";
/// The notifications announced, kept to not announce one twice.
const NOTIFIED: &str = "notified.json";
const NOTIFIED_DAMAGED: &str = "notified.damaged.json";
/// The most ids of announced notifications kept.
pub(crate) const MAX_ANNOUNCED: usize = 500;

/// Whose copy it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identity {
    pub(crate) base: String,
    pub(crate) user: String,
}

impl Identity {
    fn same(&self, other: &Identity) -> bool {
        self.base.eq_ignore_ascii_case(&other.base) && self.user == other.user
    }

    fn usable(&self) -> bool {
        let ok = |s: &str| !s.is_empty() && s.len() <= MAX_WHO && !s.chars().any(char::is_control);
        ok(&self.base) && ok(&self.user)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The pseudo-account a server's and user's copy is kept under: `talk-` and the first 16 hex
/// digits of the SHA-256 of the server's address, a line feed and the user.
pub(crate) fn account_name(base: &str, user: &str) -> String {
    let digest = Sha256::digest(format!("{base}\n{user}").as_bytes());
    format!("talk-{}", hex(digest.get(..8).unwrap_or_default()))
}

/// What [`Copy::open`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Opened {
    /// No copy yet: an empty one is begun.
    New,
    /// The copy made for this identity.
    Same,
    /// Another identity's copy, or one that couldn't be read, was set aside there, unread; an
    /// empty one is begun.
    SetAside(PathBuf),
}

/// Where a page of a room's messages is kept, and what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PageRef {
    pub(crate) key: u32,
    /// The id of its first (oldest) message.
    pub(crate) first: i64,
    pub(crate) count: u32,
    /// When something of it next expires ([`ChatMessage::next_expiry`]); none in a copy written
    /// before ends were read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) expires: Option<i64>,
}

impl PageRef {
    /// The page `key` holding `messages`, oldest first.
    fn of(key: u32, messages: &[ChatMessage]) -> PageRef {
        PageRef {
            key,
            first: messages.first().map_or(0, id_of),
            count: u32::try_from(messages.len()).unwrap_or(0),
            expires: messages.iter().filter_map(ChatMessage::next_expiry).min(),
        }
    }
}

/// A room in the copy, and how far its copy has come.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RoomRecord {
    pub(crate) room: TalkRoom,
    /// The id of the newest message the copy has (0: none).
    #[serde(default)]
    pub(crate) newest: i64,
    /// The room's `last_activity` the copy is caught up to (seconds): news are what came after.
    #[serde(default)]
    pub(crate) seen_activity: i64,
    /// The server has messages older than the copy's oldest.
    #[serde(default)]
    pub(crate) more_before: bool,
    /// The pages, oldest first.
    #[serde(default)]
    pub(crate) pages: Vec<PageRef>,
    #[serde(default)]
    pub(crate) next_key: u32,
    /// Its messages say their threads: they were read since that is, or read again for it
    /// (`reading/threads.rs`).
    #[serde(default)]
    pub(crate) threaded: bool,
    /// Its messages that only say a thread was begun or renamed, by number: kept as lines while its
    /// threads weren't kept apart. The newest [`THREAD_LINES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) thread_lines: Vec<i64>,
}

impl RoomRecord {
    pub(crate) fn new(room: TalkRoom) -> RoomRecord {
        RoomRecord { room, newest: 0, seen_activity: 0, more_before: false, pages: Vec::new(), next_key: 0, threaded: true, thread_lines: Vec::new() }
    }

    /// The id of the oldest message the copy has (0: none).
    pub(crate) fn oldest(&self) -> i64 {
        self.pages.first().map_or(0, |p| p.first)
    }

    /// How many messages the copy has.
    pub(crate) fn kept(&self) -> usize {
        self.pages.iter().map(|p| p.count as usize).sum()
    }

    /// When something of it next expires: of its messages, or the last one the list shows.
    pub(crate) fn next_expiry(&self) -> Option<i64> {
        self.pages.iter().filter_map(|p| p.expires).chain(self.room.preview.as_ref().and_then(|p| p.expires)).min()
    }

    /// The messages `ids` only say that a thread changed: noted, for when threads are kept apart.
    pub(crate) fn note_thread_lines(&mut self, ids: &[i64]) {
        self.thread_lines.extend(ids);
        self.thread_lines.sort_unstable();
        self.thread_lines.dedup();
        let extra = self.thread_lines.len().saturating_sub(THREAD_LINES);
        self.thread_lines.drain(..extra);
    }

    fn take_key(&mut self) -> u32 {
        let key = self.next_key;
        self.next_key = self.next_key.wrapping_add(1);
        key
    }
}

/// A message's number; 0 for one that has none.
pub(crate) fn id_of(m: &ChatMessage) -> i64 {
    m.id.parse::<i64>().unwrap_or(0).max(0)
}

/// The copy of one account's conversations.
pub(crate) struct Copy {
    store: Store,
    account: String,
}

fn refused(account: &str, what: &str) -> StoreError {
    StoreError::Io { path: account.to_string(), source: std::io::Error::new(std::io::ErrorKind::InvalidInput, what.to_string()) }
}

fn room_key(token: &str) -> String {
    format!("rooms/{token}.json")
}

fn page_key(token: &str, key: u32) -> String {
    format!("msgs/{token}/{key}.json")
}

/// A room's record as it is written: without who is online now (the status of someone else, a
/// message of theirs), which would be shown stale at the next start. The one way a record is
/// written.
fn json_room(r: &RoomRecord) -> Result<Vec<u8>> {
    let kept = RoomRecord { room: TalkRoom { status: None, ..r.room.clone() }, ..r.clone() };
    json("room", &kept)
}

fn json<T: Serialize + ?Sized>(what: &str, v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|source| StoreError::Json { path: what.into(), source })
}

impl Copy {
    /// The copy in `store` for `who`.
    pub(crate) fn open(store: Store, who: &Identity) -> Result<(Copy, Opened)> {
        let account = account_name(&who.base, &who.user);
        if !who.usable() {
            return Err(refused(&account, "no identity to keep the copy for"));
        }
        let copy = Copy { store, account };
        // One past its cap is refused as it is read: damaged, whose it is can't be told.
        let kept = match copy.store.account_file_within(&copy.account, "identity.json", MAX_IDENTITY) {
            Err(e) if e.too_large() => Some(Vec::new()),
            kept => kept?,
        };
        let whose = match &kept {
            Some(bytes) => match serde_json::from_slice::<Identity>(bytes) {
                Ok(id) if id.same(who) => return Ok((copy, Opened::Same)),
                Ok(id) => Some(hex(&Sha256::digest(format!("{}\n{}", id.base, id.user).as_bytes()))),
                Err(_) => Some(hex(&Sha256::digest(bytes))),
            },
            // Nothing says whose it is: kept aside only when it holds rooms.
            None if !copy.store.account_files(&copy.account, "rooms")?.is_empty() => Some(hex(&Sha256::digest(b""))),
            None => None,
        };
        let opened = match whose {
            Some(h) => {
                let name = format!("{}-{}.{DATA_FILE_EXTENSION}.old", copy.account, h.get(..8).unwrap_or(&h));
                match copy.store.set_aside_data_file(&copy.account, &name)? {
                    Some(to) => Opened::SetAside(to),
                    None => {
                        copy.store.delete_account(&copy.account)?;
                        Opened::New
                    }
                }
            }
            None => {
                copy.store.delete_account(&copy.account)?;
                Opened::New
            }
        };
        copy.write(&[("identity.json".to_string(), json("identity.json", who)?)])?;
        Ok((copy, opened))
    }

    /// The copy in `store` of `account` ([`account_name`]) deleted, open or not: its data file and
    /// the copy of it set aside as damaged. What was set aside for the user (`.old`) stays.
    pub(crate) fn delete_in(store: &Store, account: &str) -> Result<()> {
        let beside = store.data_file(account).map(|f| f.with_extension(format!("{DATA_FILE_EXTENSION}.damaged")));
        store.delete_account(account)?;
        match beside.map(std::fs::remove_file) {
            Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => Err(StoreError::Io { path: account.to_string(), source: e }),
            _ => Ok(()),
        }
    }

    pub(crate) fn account(&self) -> &str {
        &self.account
    }

    pub(super) fn write(&self, files: &[(String, Vec<u8>)]) -> Result<()> {
        self.store.write_account_files(&self.account, files)
    }

    /// A record's bytes, when there are some and not too many; a record that can't be read is
    /// passed over (its path names a room: not logged).
    pub(super) fn read(&self, key: &str) -> Option<Vec<u8>> {
        match self.store.account_file_within(&self.account, key, MAX_RECORD) {
            Ok(bytes) => bytes,
            Err(e) => {
                let why = match &e {
                    StoreError::Io { source, .. } | StoreError::NamesUnreadable { source, .. } => format!("{:?}", source.kind()),
                    _ if e.too_large() => "too large".to_string(),
                    _ => "damaged".to_string(),
                };
                log::warn!("Talk copy: a record couldn't be read: {why}");
                None
            }
        }
    }

    pub(super) fn remove(&self, key: &str) -> Result<()> {
        self.store.remove_account_files(&self.account, key)
    }

    pub(super) fn names(&self, folder: &str) -> Vec<String> {
        self.store.account_files(&self.account, folder).unwrap_or_else(|_| {
            log::warn!("Talk copy: a folder couldn't be listed");
            Vec::new()
        })
    }

    /// Whether the first listing is over.
    pub(crate) fn listed(&self) -> bool {
        self.read(LISTED).is_some_and(|b| b == b"true")
    }

    pub(crate) fn set_listed(&self) -> Result<()> {
        self.write(&[(LISTED.to_string(), b"true".to_vec())])
    }

    /// How far ahead the server's clock was last known to be, in seconds; 0 when nothing says.
    pub(crate) fn ahead(&self) -> i64 {
        self.read(CLOCK).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(0)
    }

    pub(crate) fn set_ahead(&self, ahead: i64) -> Result<()> {
        self.write(&[(CLOCK.to_string(), json(CLOCK, &ahead)?)])
    }

    /// The ids of the notifications announced, oldest first, at most [`MAX_ANNOUNCED`]; a record
    /// that can't be parsed is set aside (`notified.damaged.json`, in the copy) and none is
    /// known: it starts again from an empty set.
    pub(crate) fn announced(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = match self.read(NOTIFIED) {
            Some(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                log::warn!("Talk copy: the announced notifications couldn't be read, set aside");
                if self.write(&[(NOTIFIED_DAMAGED.to_string(), bytes)]).and_then(|()| self.remove(NOTIFIED)).is_err() {
                    log::warn!("Talk copy: the damaged record couldn't be set aside");
                }
                Vec::new()
            }),
            None => Vec::new(),
        };
        ids.retain(|i| *i > 0);
        let extra = ids.len().saturating_sub(MAX_ANNOUNCED);
        ids.drain(..extra);
        ids
    }

    pub(crate) fn set_announced(&self, ids: &[i64]) -> Result<()> {
        self.write(&[(NOTIFIED.to_string(), json(NOTIFIED, ids)?)])
    }

    /// Every room in the copy, at most [`MAX_ROOMS`].
    pub(crate) fn rooms(&self) -> Vec<RoomRecord> {
        let mut names = self.names("rooms");
        names.sort();
        names.iter().filter_map(|n| n.strip_suffix(".json").filter(|t| valid_token(t))).filter_map(|t| self.room(t)).take(MAX_ROOMS).collect()
    }

    /// A room's record, when the copy has it and it is the room's.
    pub(crate) fn room(&self, token: &str) -> Option<RoomRecord> {
        if !valid_token(token) {
            return None;
        }
        let mut r: RoomRecord = serde_json::from_slice(&self.read(&room_key(token))?).ok()?;
        if r.room.token != token {
            return None;
        }
        r.pages.truncate(MAX_PAGES);
        r.note_thread_lines(&[]);
        // A copy written before the status was left out keeps none.
        r.room.status = None;
        Some(r)
    }

    /// Rooms' records written, in one go.
    pub(crate) fn put_rooms(&self, records: &[RoomRecord]) -> Result<()> {
        let mut files = Vec::with_capacity(records.len());
        for r in records {
            if !valid_token(&r.room.token) {
                return Err(refused(&self.account, "a room without a usable token"));
            }
            files.push((room_key(&r.room.token), json_room(r)?));
        }
        if files.is_empty() { Ok(()) } else { self.write(&files) }
    }

    /// A room's record and messages deleted.
    pub(crate) fn remove_room(&self, token: &str) -> Result<()> {
        if !valid_token(token) {
            return Ok(());
        }
        self.remove(&room_key(token))?;
        self.remove(&threads::threads_key(token))?;
        self.remove(&format!("msgs/{token}"))
    }

    /// The messages of the copy of a room gone, all of them: it is as one new to the copy, from now on
    /// with messages that say their threads (`seen_activity` stays: nothing read is news again).
    /// `rec` is changed only when it is all written.
    pub(crate) fn restart(&self, rec: &mut RoomRecord) -> Result<()> {
        let r = RoomRecord { seen_activity: rec.seen_activity, ..RoomRecord::new(rec.room.clone()) };
        self.put_rooms(std::slice::from_ref(&r))?;
        *rec = r;
        self.remove(&format!("msgs/{}", rec.room.token))
    }

    /// A page's messages: those that are the room's and numbered, oldest first, at most [`PAGE`].
    fn page(&self, token: &str, key: u32) -> Vec<ChatMessage> {
        let Some(bytes) = self.read(&page_key(token, key)) else { return Vec::new() };
        let mut all: Vec<ChatMessage> = serde_json::from_slice(&bytes).unwrap_or_default();
        all.retain(|m| m.chat == token && id_of(m) > 0);
        all.sort_by_key(id_of);
        all.dedup_by_key(|m| id_of(m));
        all.truncate(PAGE);
        all
    }

    /// The newest page of a room.
    pub(crate) fn newest_page(&self, rec: &RoomRecord) -> Vec<ChatMessage> {
        rec.pages.last().map(|p| self.page(&rec.room.token, p.key)).unwrap_or_default()
    }

    /// The `max` newest messages of the copy before the message `before`, oldest first.
    pub(crate) fn before(&self, rec: &RoomRecord, before: i64, max: usize) -> Vec<ChatMessage> {
        let mut out: Vec<ChatMessage> = Vec::new();
        for p in rec.pages.iter().rev().filter(|p| p.first < before) {
            let mut page = self.page(&rec.room.token, p.key);
            page.retain(|m| id_of(m) < before);
            page.append(&mut out);
            out = page;
            if out.len() >= max {
                break;
            }
        }
        let extra = out.len().saturating_sub(max);
        out.drain(..extra);
        out
    }

    /// The message `id` of the copy with the ones around it, at most `max` in all (about half of
    /// them before it), oldest first; none when the copy doesn't have the message.
    pub(crate) fn around(&self, rec: &RoomRecord, id: i64, max: usize) -> Vec<ChatMessage> {
        if id <= 0 || max == 0 {
            return Vec::new();
        }
        let Some(at) = self.before(rec, id.saturating_add(1), 1).pop().filter(|m| id_of(m) == id) else { return Vec::new() };
        let mut out = self.before(rec, id, max / 2);
        out.push(at);
        // After it: the pages that can hold a message above it, read until there are enough.
        let want = max.saturating_sub(out.len());
        let from = rec.pages.iter().rposition(|p| p.first <= id).unwrap_or(0);
        let mut after: Vec<ChatMessage> = Vec::new();
        for p in rec.pages.iter().skip(from) {
            if after.len() >= want {
                break;
            }
            after.extend(self.page(&rec.room.token, p.key).into_iter().filter(|m| id_of(m) > id));
        }
        after.truncate(want);
        out.extend(after);
        out
    }

    /// `new` put after what the copy has: those numbered above `rec.newest` only, the rest ignored
    /// (a message already there stays as it is). `rec` is changed only when it is all written.
    /// The messages kept, oldest first.
    pub(crate) fn append(&self, rec: &mut RoomRecord, new: Vec<ChatMessage>) -> Result<Vec<ChatMessage>> {
        let mut new = new;
        new.retain(|m| id_of(m) > rec.newest && m.chat == rec.room.token);
        new.sort_by_key(id_of);
        new.dedup_by_key(|m| id_of(m));
        let (Some(last), true) = (new.last().map(id_of), valid_token(&rec.room.token)) else { return Ok(Vec::new()) };
        let mut r = rec.clone();
        let token = r.room.token.clone();
        let reuse = r.pages.last().filter(|p| (p.count as usize) < PAGE).copied();
        let mut combined = match reuse {
            Some(p) => {
                r.pages.pop();
                self.page(&token, p.key)
            }
            None => Vec::new(),
        };
        combined.extend(new.iter().cloned());
        let mut files = Vec::new();
        let mut reuse_key = reuse.map(|p| p.key);
        for chunk in combined.chunks(PAGE) {
            let key = reuse_key.take().unwrap_or_else(|| r.take_key());
            files.push((page_key(&token, key), json("page", chunk)?));
            r.pages.push(PageRef::of(key, chunk));
        }
        r.newest = last;
        let mut gone = Vec::new();
        // Pages left nearly empty by what expired count too: past MAX_PAGES they aren't read back.
        while (r.kept() > MAX_KEPT || r.pages.len() > MAX_PAGES) && r.pages.len() > 1 {
            gone.push(r.pages.remove(0).key);
            r.more_before = true;
        }
        files.push((room_key(&token), json_room(&r)?));
        self.write(&files)?;
        for key in gone {
            // A page left behind is an orphan, never read again.
            let _ = self.remove(&page_key(&token, key));
        }
        *rec = r;
        Ok(new)
    }

    /// The messages of `changed` that the copy already has (same id, the room's), rewritten where
    /// they are, and rendered; with the messages whose quote of a deleted or edited one was brought
    /// up to date (they are told as changed too). Never an addition: one the copy doesn't have is left out, and the
    /// order and the pages stay as they were. The messages replaced, by id.
    pub(crate) fn replace(&self, rec: &mut RoomRecord, changed: &[ChatMessage]) -> Result<Vec<ChatMessage>> {
        let mut r = rec.clone();
        let token = &rec.room.token;
        let mut wanted: std::collections::BTreeMap<i64, &ChatMessage> = std::collections::BTreeMap::new();
        for m in changed.iter().filter(|m| m.chat == *token && id_of(m) > 0) {
            wanted.insert(id_of(m), m);
        }
        if wanted.is_empty() || !valid_token(token) {
            return Ok(Vec::new());
        }
        // A deletion or an edit also reaches the quotes of the message in the copy's other messages.
        let requote = Requote::of(changed.iter().filter(|m| m.chat == *token && id_of(m) > 0));
        let (mut files, mut done) = (Vec::new(), Vec::new());
        for p in r.pages.iter_mut().filter(|p| !requote.is_empty() || wanted.range(p.first..).next().is_some()) {
            let mut page = self.page(token, p.key);
            let mut touched = false;
            for kept in page.iter_mut() {
                let mut now = false;
                if let Some(new) = wanted.get(&id_of(kept)) {
                    // An end and a thread never change: a change that doesn't say them leaves those known.
                    *kept = (*new).clone().in_place_of(kept);
                    now = true;
                }
                now |= requote.apply(kept);
                if now {
                    done.push(kept.clone());
                    touched = true;
                }
            }
            if touched {
                files.push((page_key(token, p.key), json("page", &page)?));
                *p = PageRef::of(p.key, &page);
            }
        }
        if r.pages != rec.pages {
            files.push((room_key(token), json_room(&r)?));
        }
        if !files.is_empty() {
            self.write(&files)?;
        }
        *rec = r;
        done.sort_by_key(id_of);
        Ok(done)
    }

    /// What has expired at `now` (seconds) taken out: the messages, what others quote of them, the
    /// last message the list shows. A room left without any message is as one new to the copy
    /// (`seen_activity` stays: nothing read is news again). `rec` is changed only when it is all
    /// written.
    pub(crate) fn expire(&self, rec: &mut RoomRecord, now: i64) -> Result<()> {
        let mut r = rec.clone();
        let token = &rec.room.token;
        r.room.drop_expired_preview(now);
        let (mut files, mut pages) = (Vec::new(), Vec::new());
        for p in &rec.pages {
            if !is_over(p.expires, now) {
                pages.push(*p);
                continue;
            }
            let mut page = self.page(token, p.key);
            page.retain_mut(|m| {
                m.drop_expired_quote(now);
                !m.expired(now)
            });
            if page.is_empty() {
                self.remove(&page_key(token, p.key))?;
            } else {
                files.push((page_key(token, p.key), json("page", &page)?));
                pages.push(PageRef::of(p.key, &page));
            }
        }
        if pages.is_empty() && !rec.pages.is_empty() {
            (r.newest, r.more_before) = (0, false);
        }
        r.pages = pages;
        files.push((room_key(token), json_room(&r)?));
        self.write(&files)?;
        *rec = r;
        Ok(())
    }

    /// `older` put before what the copy has: those numbered below its oldest only. Nothing once the
    /// copy is at [`MAX_KEPT`] or has all the pages its record can name. `rec` is changed only when
    /// it is all written. The messages kept.
    pub(crate) fn prepend(&self, rec: &mut RoomRecord, older: Vec<ChatMessage>) -> Result<Vec<ChatMessage>> {
        let mut older = older;
        let oldest = if rec.pages.is_empty() { i64::MAX } else { rec.oldest() };
        older.retain(|m| (1..oldest).contains(&id_of(m)) && m.chat == rec.room.token);
        older.sort_by_key(id_of);
        older.dedup_by_key(|m| id_of(m));
        let room = MAX_KEPT.saturating_sub(rec.kept()).min(MAX_PAGES.saturating_sub(rec.pages.len()) * PAGE);
        if older.is_empty() || room == 0 || !valid_token(&rec.room.token) {
            return Ok(Vec::new());
        }
        let extra = older.len().saturating_sub(room);
        older.drain(..extra);
        let mut r = rec.clone();
        let token = r.room.token.clone();
        let reuse = r.pages.first().filter(|p| (p.count as usize) < PAGE).copied();
        let mut combined = older.clone();
        if let Some(p) = reuse {
            r.pages.remove(0);
            combined.extend(self.page(&token, p.key));
        }
        // From the end, so that the page next to the copy's is the one that is full.
        let mut chunks: Vec<&[ChatMessage]> = combined.rchunks(PAGE).collect();
        chunks.reverse();
        let mut reuse_key = reuse.map(|p| p.key);
        let last = chunks.len().saturating_sub(1);
        let mut files = Vec::new();
        let mut fresh = Vec::new();
        for (i, chunk) in chunks.iter().enumerate() {
            let key = if i == last { reuse_key.take().unwrap_or_else(|| r.take_key()) } else { r.take_key() };
            files.push((page_key(&token, key), json("page", chunk)?));
            fresh.push(PageRef::of(key, chunk));
        }
        if r.pages.is_empty() {
            r.newest = combined.last().map_or(0, id_of);
        }
        fresh.append(&mut r.pages);
        r.pages = fresh;
        files.push((room_key(&token), json_room(&r)?));
        self.write(&files)?;
        *rec = r;
        Ok(older)
    }
}
